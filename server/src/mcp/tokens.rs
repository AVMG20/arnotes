//! Personal MCP tokens (`/api/mcp/tokens`, cookie session + CSRF like the rest of `/api`).
//!
//! A token belongs to one member *and* the workspace (group) that was active when it was made.
//! Only `SHA-256(token)` is stored; the token itself (`arnotes_mcp_<43 base64url chars>`, 256 random
//! bits) is returned once by `POST`. Scopes narrow what the token may do; the effective right is
//! always the intersection with the owner's *current* rights (membership, project roles, Client
//! clamp, archived projects), re-checked on every MCP request.
use axum::{extract::{Path, State}, http::{HeaderMap, StatusCode}, routing::{delete, get}, Json, Router};
use rand_core::{OsRng, RngCore};
use rusqlite::{params, Connection, OptionalExtension};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::HashSet;

use crate::{access, active_group, bad_request, not_found, security, ApiError, ApiResult, AppState};

pub const TOKEN_PREFIX: &str = "arnotes_mcp_";
const MAX_ACTIVE_TOKENS: i64 = 20;
const MAX_SCOPE_IDS: usize = 200;
/// `last_used_at` is written at most this often per token.
pub const TOUCH_SECS: i64 = 60;

pub fn init_schema(db: &Connection) -> rusqlite::Result<()> {
    db.execute_batch(
        "CREATE TABLE IF NOT EXISTS mcp_tokens (
           id INTEGER PRIMARY KEY,
           member_id INTEGER NOT NULL REFERENCES members(id) ON DELETE CASCADE,
           group_id INTEGER NOT NULL REFERENCES groups(id) ON DELETE CASCADE,
           name TEXT NOT NULL,
           token_hash TEXT NOT NULL UNIQUE,
           prefix TEXT NOT NULL,
           scopes TEXT NOT NULL,
           created_at TEXT NOT NULL DEFAULT (datetime('now')),
           last_used_at TEXT,
           expires_at TEXT,
           revoked_at TEXT
         );
         CREATE INDEX IF NOT EXISTS idx_mcp_tokens_member ON mcp_tokens(member_id, group_id);",
    )
}

// ---------------------------------------------------------------------------------------------
// Scopes
// ---------------------------------------------------------------------------------------------

#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum Access { Read, Write }

/// `"all"` or a list of ids.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq)]
#[serde(untagged)]
pub enum ProjectScope { Named(AllWord), Ids(Vec<i64>) }
#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum AllWord { All }

/// `"none"`, `"all"` or a list of note ids.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq)]
#[serde(untagged)]
pub enum NoteScope { Named(NoteWord), Ids(Vec<i64>) }
#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum NoteWord { None, All }

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq)]
pub struct Scopes {
    pub projects: ProjectScope,
    pub project_access: Access,
    pub notes: NoteScope,
    pub notes_access: Access,
}

impl Scopes {
    pub fn project_allowed(&self, project_id: i64) -> bool {
        match &self.projects { ProjectScope::Named(AllWord::All) => true, ProjectScope::Ids(ids) => ids.contains(&project_id) }
    }
    pub fn project_write(&self) -> bool { self.project_access == Access::Write }
    pub fn projects_all(&self) -> bool { self.projects == ProjectScope::Named(AllWord::All) }
    pub fn notes_any(&self) -> bool { self.notes != NoteScope::Named(NoteWord::None) }
    pub fn notes_all(&self) -> bool { self.notes == NoteScope::Named(NoteWord::All) }
    pub fn notes_write(&self) -> bool { self.notes_any() && self.notes_access == Access::Write }
    /// Note scope check on top of the member's own visibility: with "all notes", project notes
    /// also need their project in the token's project scope; explicitly listed notes always pass.
    pub fn note_allowed(&self, note_id: i64, visibility: &str, project_id: Option<i64>) -> bool {
        match &self.notes {
            NoteScope::Named(NoteWord::None) => false,
            NoteScope::Named(NoteWord::All) => visibility != "project" || project_id.is_some_and(|p| self.project_allowed(p)),
            NoteScope::Ids(ids) => ids.contains(&note_id),
        }
    }
}

// ---------------------------------------------------------------------------------------------
// Token strings
// ---------------------------------------------------------------------------------------------

fn base64url(bytes: &[u8]) -> String {
    const ALPHABET: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789-_";
    let mut out = String::with_capacity(bytes.len() * 4 / 3 + 2);
    for chunk in bytes.chunks(3) {
        let n = (chunk[0] as u32) << 16 | (*chunk.get(1).unwrap_or(&0) as u32) << 8 | *chunk.get(2).unwrap_or(&0) as u32;
        for i in 0..=chunk.len() { out.push(ALPHABET[(n >> (18 - 6 * i) & 63) as usize] as char); }
    }
    out
}

/// A fresh `arnotes_mcp_…` token (256 random bits).
pub fn generate() -> String {
    let mut bytes = [0u8; 32];
    OsRng.fill_bytes(&mut bytes);
    format!("{TOKEN_PREFIX}{}", base64url(&bytes))
}

/// Shape check before touching the database.
pub fn well_formed(token: &str) -> bool {
    token.strip_prefix(TOKEN_PREFIX).is_some_and(|s| s.len() == 43 && s.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_'))
}

// ---------------------------------------------------------------------------------------------
// Lookup (used by the MCP endpoint)
// ---------------------------------------------------------------------------------------------

/// A valid token and its owner's current standing in the token's workspace.
#[derive(Clone, Debug)]
pub struct TokenAuth {
    pub token_id: i64,
    pub member_id: i64,
    pub member_name: String,
    pub group_id: i64,
    /// The owner's current workspace role (Admin / Member / Client).
    pub role: String,
    pub scopes: Scopes,
    /// `last_used_at` is older than a minute (or unset): the caller should touch it.
    pub stale: bool,
}

/// Resolves a bearer token: not revoked, not expired, owner still in the workspace. None = 401.
pub fn authenticate(db: &Connection, token: &str) -> rusqlite::Result<Option<TokenAuth>> {
    if !well_formed(token) { return Ok(None); }
    let row: Option<(i64, i64, i64, String, String, bool)> = db.query_row(
        "SELECT t.id, t.member_id, t.group_id, t.scopes, t.token_hash,
                t.last_used_at IS NULL OR t.last_used_at < datetime('now', ?2)
         FROM mcp_tokens t WHERE t.token_hash = ?1 AND t.revoked_at IS NULL AND (t.expires_at IS NULL OR t.expires_at > datetime('now'))",
        params![security::sha256_hex(token), format!("-{TOUCH_SECS} seconds")],
        |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?, r.get(5)?)),
    ).optional()?;
    let Some((token_id, member_id, group_id, scopes, hash, stale)) = row else { return Ok(None) };
    if !security::digest_eq(&security::sha256_hex(token), &hash) { return Ok(None); }
    let Ok(scopes) = serde_json::from_str::<Scopes>(&scopes) else { return Ok(None) };
    let owner: Option<(String, String)> = db.query_row(
        "SELECT gm.role, m.name FROM group_members gm JOIN members m ON m.id = gm.member_id WHERE gm.group_id = ? AND gm.member_id = ?",
        params![group_id, member_id], |r| Ok((r.get(0)?, r.get(1)?))).optional()?;
    let Some((role, member_name)) = owner else { return Ok(None) };
    Ok(Some(TokenAuth { token_id, member_id, member_name, group_id, role, scopes, stale }))
}

pub fn touch(db: &Connection, token_id: i64) -> rusqlite::Result<()> {
    db.execute("UPDATE mcp_tokens SET last_used_at = datetime('now') WHERE id = ?", [token_id])?;
    Ok(())
}

// ---------------------------------------------------------------------------------------------
// API
// ---------------------------------------------------------------------------------------------

pub fn routes() -> Router<AppState> {
    Router::new()
        .route("/mcp/tokens", get(list).post(create))
        .route("/mcp/tokens/{id}", delete(revoke))
}

#[derive(Serialize)]
pub struct TokenInfo {
    pub id: i64,
    pub name: String,
    /// First characters of the token, for recognising it (`arnotes_mcp_AbC123…`).
    pub prefix: String,
    pub scopes: Scopes,
    pub created_at: String,
    pub last_used_at: Option<String>,
    pub expires_at: Option<String>,
    pub expired: bool,
    /// Workspace the token is bound to (tokens of every workspace are listed, so none stays hidden).
    pub group_id: i64,
    pub group_name: String,
}

fn token_info(r: &rusqlite::Row) -> rusqlite::Result<TokenInfo> {
    let scopes: String = r.get(3)?;
    Ok(TokenInfo {
        id: r.get(0)?, name: r.get(1)?, prefix: r.get(2)?,
        scopes: serde_json::from_str(&scopes).unwrap_or(Scopes { projects: ProjectScope::Ids(Vec::new()), project_access: Access::Read, notes: NoteScope::Named(NoteWord::None), notes_access: Access::Read }),
        created_at: r.get(4)?, last_used_at: r.get(5)?, expires_at: r.get(6)?, expired: r.get(7)?,
        group_id: r.get(8)?, group_name: r.get(9)?,
    })
}
const INFO_COLS: &str = "t.id, t.name, t.prefix, t.scopes, t.created_at, t.last_used_at, t.expires_at, t.expires_at IS NOT NULL AND t.expires_at <= datetime('now'), t.group_id, g.name";
const INFO_FROM: &str = "mcp_tokens t JOIN groups g ON g.id = t.group_id";

fn load_info(db: &Connection, id: i64) -> Result<TokenInfo, ApiError> {
    db.query_row(&format!("SELECT {INFO_COLS} FROM {INFO_FROM} WHERE t.id = ?"), [id], token_info).optional()?.ok_or_else(not_found)
}

/// Revokes every active token of a member (password change).
pub fn revoke_all(db: &Connection, member_id: i64) -> rusqlite::Result<usize> {
    db.execute("UPDATE mcp_tokens SET revoked_at = datetime('now') WHERE member_id = ? AND revoked_at IS NULL", [member_id])
}

/// `GET /mcp/tokens` → all of the caller's tokens, every workspace (revoked ones omitted), so a
/// token made while another workspace was active can always be found and revoked.
pub async fn list(State(state): State<AppState>, headers: HeaderMap) -> ApiResult<Vec<TokenInfo>> {
    let (member, _, _) = active_group(&state, &headers)?;
    state.read(move |db| {
        let rows = db.prepare(&format!("SELECT {INFO_COLS} FROM {INFO_FROM} WHERE t.member_id = ? AND t.revoked_at IS NULL ORDER BY t.id DESC"))?
            .query_map(params![member.id], token_info)?.collect::<rusqlite::Result<Vec<_>>>()?;
        Ok(Json(rows))
    }).await
}

#[derive(Deserialize)]
pub struct CreateInput {
    pub name: String,
    pub scopes: Value,
    /// Days until the token stops working (1–365); null / missing = never.
    #[serde(default)] pub expires_in_days: Option<i64>,
}

#[derive(Serialize)]
pub struct Created {
    #[serde(flatten)] pub info: TokenInfo,
    /// The token itself. Shown once: only its hash is stored.
    pub token: String,
}

fn parse_scopes(raw: Value) -> Result<Scopes, ApiError> {
    let scopes: Scopes = serde_json::from_value(raw).map_err(|_| bad_request(
        "scopes must be {projects: 'all' | number[], project_access: 'read' | 'write', notes: 'none' | 'all' | number[], notes_access: 'read' | 'write'}"))?;
    let dedupe = |ids: &[i64]| -> Result<Vec<i64>, ApiError> {
        let mut seen = HashSet::new();
        let ids: Vec<i64> = ids.iter().copied().filter(|id| seen.insert(*id)).collect();
        if ids.is_empty() { return Err(bad_request("Pick at least one project / note, or choose all")); }
        if ids.len() > MAX_SCOPE_IDS { return Err(bad_request("Too many projects or notes in one token")); }
        Ok(ids)
    };
    Ok(Scopes {
        projects: match &scopes.projects { ProjectScope::Ids(ids) => ProjectScope::Ids(dedupe(ids)?), s => s.clone() },
        notes: match &scopes.notes { NoteScope::Ids(ids) => NoteScope::Ids(dedupe(ids)?), s => s.clone() },
        ..scopes
    })
}

/// `POST /mcp/tokens {name, scopes, expires_in_days?}` → token info + the token (once).
pub async fn create(State(state): State<AppState>, headers: HeaderMap, Json(input): Json<CreateInput>) -> ApiResult<Created> {
    let (member, group_id, role) = active_group(&state, &headers)?;
    let name = security::clean_line(&input.name, "Token name", 1, 80)?;
    let scopes = parse_scopes(input.scopes)?;
    if input.expires_in_days.is_some_and(|d| !(1..=365).contains(&d)) { return Err(bad_request("Expiry must be 1–365 days")); }
    state.clone().write_tx(move |db| {
        let active: i64 = db.query_row(
            "SELECT COUNT(*) FROM mcp_tokens WHERE member_id = ? AND revoked_at IS NULL AND (expires_at IS NULL OR expires_at > datetime('now'))",
            [member.id], |r| r.get(0))?;
        if active >= MAX_ACTIVE_TOKENS { return Err(bad_request("You have 20 active MCP tokens already. Revoke one first.")); }
        // Listed projects / notes must be ones the member can see now.
        if let ProjectScope::Ids(ids) = &scopes.projects {
            let visible = access::accessible_project_ids(db, member.id, group_id, &role)?;
            if ids.iter().any(|id| !visible.contains(id)) { return Err(bad_request("One of the selected projects is not available to you")); }
        }
        if let NoteScope::Ids(ids) = &scopes.notes {
            for id in ids {
                if crate::notes::get_as(db, member.id, group_id, &role, *id).is_err() { return Err(bad_request("One of the selected notes is not available to you")); }
            }
        }
        let token = generate();
        let prefix: String = token.chars().take(TOKEN_PREFIX.len() + 6).collect();
        let expires = input.expires_in_days.map(|d| format!("+{d} days"));
        db.execute(
            "INSERT INTO mcp_tokens(member_id, group_id, name, token_hash, prefix, scopes, expires_at)
             VALUES(?, ?, ?, ?, ?, ?, CASE WHEN ?7 IS NULL THEN NULL ELSE datetime('now', ?7) END)",
            params![member.id, group_id, name, security::sha256_hex(&token), prefix, serde_json::to_string(&scopes).unwrap_or_default(), expires],
        )?;
        let info = load_info(db, db.last_insert_rowid())?;
        Ok(Json(Created { info, token }))
    }).await
}

/// `DELETE /mcp/tokens/{id}` → 204. Own tokens only; takes effect on the next MCP request.
pub async fn revoke(State(state): State<AppState>, headers: HeaderMap, Path(id): Path<i64>) -> Result<StatusCode, ApiError> {
    let (member, _, _) = active_group(&state, &headers)?;
    state.clone().write(move |db| {
        if db.execute("UPDATE mcp_tokens SET revoked_at = datetime('now') WHERE id = ? AND member_id = ? AND revoked_at IS NULL", params![id, member.id])? == 0 {
            return Err(not_found());
        }
        Ok(StatusCode::NO_CONTENT)
    }).await
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn token_shape_and_scopes() {
        let t = generate();
        assert!(well_formed(&t), "{t}");
        assert_ne!(generate(), t);
        assert!(!well_formed("arnotes_mcp_short") && !well_formed(&t.replace("arnotes_mcp_", "arnotes_xxx_")));
        assert_eq!(base64url(b"\xff\xff\xff"), "____");
        assert_eq!(base64url(b"ab"), "YWI");
        let s = parse_scopes(json!({"projects":[3,3,4],"project_access":"read","notes":"all","notes_access":"write"})).unwrap();
        assert_eq!(s.projects, ProjectScope::Ids(vec![3, 4]));
        assert!(s.project_allowed(3) && !s.project_allowed(5) && !s.project_write() && s.notes_write());
        assert!(s.note_allowed(1, "workspace", None) && s.note_allowed(1, "project", Some(4)) && !s.note_allowed(1, "project", Some(9)));
        assert_eq!(serde_json::to_value(&s).unwrap(), json!({"projects":[3,4],"project_access":"read","notes":"all","notes_access":"write"}));
        assert!(parse_scopes(json!({"projects":"some","project_access":"read","notes":"all","notes_access":"read"})).is_err());
        assert!(parse_scopes(json!({"projects":[],"project_access":"read","notes":"none","notes_access":"read"})).is_err());
        let none = parse_scopes(json!({"projects":"all","project_access":"write","notes":"none","notes_access":"write"})).unwrap();
        assert!(!none.notes_any() && !none.notes_write() && !none.note_allowed(1, "private", None));
    }
}
