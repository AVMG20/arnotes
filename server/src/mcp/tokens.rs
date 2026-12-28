//! API keys (`/api/mcp/tokens`, cookie session + CSRF like the rest of `/api`): personal keys, and
//! the keys of workspace agents (agents.rs). One key works on `/mcp` and on the REST API (`/api`,
//! see [`rest_gate`]).
//!
//! A token belongs to one member *and* the workspace (group) that was active when it was made.
//! Only `SHA-256(token)` is stored; the token itself (`arnotes_mcp_<43 base64url chars>`, 256 random
//! bits) is returned once by `POST`. Scopes narrow what the token may do; the effective right is
//! always the intersection with the owner's *current* rights (membership, project roles, Client
//! clamp, archived projects), re-checked on every MCP request.
use axum::{extract::{Path, State}, http::{header, HeaderMap, Method, StatusCode}, routing::{delete, get}, Json, Router};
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
    /// May create and edit custom properties (fields) of its projects; off unless asked for, and
    /// only with project write access. Deleting properties stays in the app.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub manage_properties: bool,
}

impl Scopes {
    pub fn project_allowed(&self, project_id: i64) -> bool {
        match &self.projects { ProjectScope::Named(AllWord::All) => true, ProjectScope::Ids(ids) => ids.contains(&project_id) }
    }
    pub fn project_write(&self) -> bool { self.project_access == Access::Write }
    pub fn properties_write(&self) -> bool { self.project_write() && self.manage_properties }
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

/// `Authorization: Bearer <token>` → the token (not yet validated).
pub fn bearer(headers: &HeaderMap) -> Option<&str> {
    let value = headers.get(header::AUTHORIZATION)?.to_str().ok()?.trim();
    let (scheme, token) = value.split_once(' ')?;
    scheme.eq_ignore_ascii_case("bearer").then(|| token.trim())
}

/// An Arnotes key on an `/api` request (`arnotes_…`, valid or not). Other bearer tokens, e.g. one
/// injected by an SSO proxy, are not ours and leave the cookie session alone.
pub fn api_key(headers: &HeaderMap) -> Option<&str> {
    bearer(headers).filter(|t| t.starts_with("arnotes_"))
}

/// Stores a new token for `member_id` in `group_id` and returns it with its id (the caller shows it
/// once). `expires` is an SQLite modifier such as `+30 days`; None = never.
pub fn issue(db: &Connection, member_id: i64, group_id: i64, name: &str, scopes: &Scopes, expires: Option<String>) -> rusqlite::Result<(String, i64)> {
    let token = generate();
    let prefix: String = token.chars().take(TOKEN_PREFIX.len() + 6).collect();
    db.execute(
        "INSERT INTO mcp_tokens(member_id, group_id, name, token_hash, prefix, scopes, expires_at)
         VALUES(?, ?, ?, ?, ?, ?, CASE WHEN ?7 IS NULL THEN NULL ELSE datetime('now', ?7) END)",
        params![member_id, group_id, name, security::sha256_hex(&token), prefix, serde_json::to_string(scopes).unwrap_or_default(), expires],
    )?;
    Ok((token, db.last_insert_rowid()))
}

// ---------------------------------------------------------------------------------------------
// REST API access (`Authorization: Bearer arnotes_mcp_…` on /api)
// ---------------------------------------------------------------------------------------------

/// Per key: 300 requests burst, refilled at 5/s (on top of the per-member write limit).
const REST_BURST: f64 = 300.0;
const REST_PER_SEC: f64 = 5.0;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Area { Projects, Notes, Search }

/// Which part of the REST API a path belongs to; None = not available with a key (sign-in,
/// workspaces, invites, members, keys, agents, AI, system/admin, websocket, profile changes).
fn rest_area(path: &str, read: bool) -> Option<Area> {
    let first = path.trim_start_matches('/').split('/').next().unwrap_or("");
    match first {
        "workspace" if path == "/workspace" && read => Some(Area::Projects),
        "me" if path == "/me" && read => Some(Area::Projects),
        "projects" | "tasks" | "fields" | "states" | "relations" | "cycles" | "labels" | "comments" | "attachments" | "views" | "templates" | "inbox" => Some(Area::Projects),
        "notes" | "note-attachments" | "note-comments" => Some(Area::Notes),
        "search" if read => Some(Area::Search),
        _ => None,
    }
}

fn key_forbidden(message: &str) -> ApiError { ApiError(StatusCode::FORBIDDEN, message.into()) }

/// Authorises an `/api` request made with an API key (security::require_session calls this for
/// every request carrying a bearer token). The handlers then run as the key's owner in the key's
/// workspace (`session_info`), so project roles still apply; this adds the key's own limits:
/// endpoint allowlist, read-only keys, note scope, and a per-key rate limit. Keys limited to
/// specific projects or notes only work over MCP, where every tool checks that scope.
pub fn rest_gate(state: &AppState, method: &Method, path: &str, headers: &HeaderMap) -> Result<(), ApiError> {
    let token = api_key(headers).unwrap_or_default();
    let auth = {
        let db = state.db.reader().map_err(|_| ApiError(StatusCode::SERVICE_UNAVAILABLE, "Database busy".into()))?;
        authenticate(&db, token)?
    }.ok_or_else(|| ApiError(StatusCode::UNAUTHORIZED, "Invalid, expired or revoked API key".into()))?;
    let read = matches!(*method, Method::GET | Method::HEAD);
    let area = rest_area(path, read).ok_or_else(|| key_forbidden("This endpoint is not available with an API key"))?;
    if !auth.scopes.projects_all() {
        return Err(key_forbidden("This key is limited to specific projects, which only works over MCP. Use a key with all projects (or an agent) for the REST API."));
    }
    // Custom property definitions (`POST /projects/{id}/fields`, `PUT|DELETE /fields/{id}`) need the
    // key's "custom properties" permission; deleting one (and every value it holds) is app-only.
    let first = path.trim_start_matches('/').split('/').next().unwrap_or("");
    if !read && (first == "fields" || (first == "projects" && path.ends_with("/fields"))) {
        if *method == Method::DELETE { return Err(key_forbidden("Custom properties can only be deleted in the app")); }
        if !auth.scopes.properties_write() { return Err(key_forbidden("This key may not create or change custom properties (enable it in the key's settings)")); }
    }
    match area {
        Area::Projects => if !read && !auth.scopes.project_write() { return Err(key_forbidden("This API key is read-only")); },
        Area::Notes => {
            if !auth.scopes.notes_all() { return Err(key_forbidden("This key has no access to notes over the REST API")); }
            if !read && !auth.scopes.notes_write() { return Err(key_forbidden("This API key can only read notes")); }
        }
        // Search also returns notes, so it needs the note scope too.
        Area::Search => if !auth.scopes.notes_all() { return Err(key_forbidden("Search needs a key with access to all notes")); },
    }
    let key = format!("api:{}:{}", state.db.path().display(), auth.token_id);
    security::limiter().hit(&key, REST_BURST, REST_PER_SEC)
        .map_err(|retry| ApiError(StatusCode::TOO_MANY_REQUESTS, format!("Too many requests. Try again in {retry} seconds.")))?;
    if auth.stale {
        let (db, id) = (state.db.clone(), auth.token_id);
        tokio::task::spawn_blocking(move || { let _ = touch(&db.writer(), id); });
    }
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
        scopes: serde_json::from_str(&scopes).unwrap_or(Scopes { projects: ProjectScope::Ids(Vec::new()), project_access: Access::Read, notes: NoteScope::Named(NoteWord::None), notes_access: Access::Read, manage_properties: false }),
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
        manage_properties: scopes.manage_properties && scopes.project_access == Access::Write,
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
        let (token, id) = issue(db, member.id, group_id, &name, &scopes, input.expires_in_days.map(|d| format!("+{d} days")))?;
        let info = load_info(db, id)?;
        Ok(Json(Created { info, token }))
    }).await
}

/// `DELETE /mcp/tokens/{id}` → 204. Own tokens only; takes effect on the next MCP request.
pub async fn revoke(State(state): State<AppState>, headers: HeaderMap, Path(id): Path<i64>) -> Result<StatusCode, ApiError> {
    let (member, _, _) = active_group(&state, &headers)?;
    state.clone().write_tx(move |db| {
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
