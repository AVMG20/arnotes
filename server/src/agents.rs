//! Workspace connections (`/api/agents`, workspace Admins), Workspace settings → API & MCP: MCP
//! connections (an AI assistant such as Claude or Codex, `kind = mcp`) and API keys (a script,
//! `kind = api`), each a named identity with its own key.
//!
//! * An agent is a member account that can't sign in (no password) and belongs to one workspace,
//!   with workspace role Member. Everything it does is attributed to it by name.
//! * Its project access is ordinary `project_members` rows (editor, or viewer when read-only), so
//!   the whole permission system applies unchanged. "All projects" agents are also added to every
//!   new project ([`grant_new_project`]).
//! * `listed = 0` keeps it out of the people lists (members page, assignee / mention / watcher
//!   pickers, enforced by `access::require_member_access`); it still shows as the author of its work.
//! * Its key is an ordinary token (mcp/tokens.rs) owned by the agent member: it works on `/mcp` and
//!   on the REST API. One active key per agent; a new key revokes the old one.
use axum::{extract::{Path, State}, http::{HeaderMap, StatusCode}, routing::{get, post, put}, Json, Router};
use rusqlite::{params, Connection, OptionalExtension};
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet};

use crate::mcp::tokens::{self, Access, AllWord, NoteScope, NoteWord, ProjectScope, Scopes};
use crate::{active_group, bad_request, forbidden, not_found, security, workspace_admin, ApiError, ApiResult, AppState};

const MAX_AGENTS: i64 = 20;
const MAX_PROJECT_IDS: usize = 200;

pub fn init_schema(db: &Connection) -> rusqlite::Result<()> {
    db.execute_batch(
        "CREATE TABLE IF NOT EXISTS agents (
           member_id INTEGER PRIMARY KEY REFERENCES members(id) ON DELETE CASCADE,
           group_id INTEGER NOT NULL REFERENCES groups(id) ON DELETE CASCADE,
           listed INTEGER NOT NULL DEFAULT 1,
           all_projects INTEGER NOT NULL DEFAULT 1,
           access TEXT NOT NULL DEFAULT 'write' CHECK(access IN ('read','write')),
           notes TEXT NOT NULL DEFAULT 'none' CHECK(notes IN ('none','all')),
           notes_access TEXT NOT NULL DEFAULT 'read' CHECK(notes_access IN ('read','write')),
           created_by INTEGER REFERENCES members(id) ON DELETE SET NULL,
           created_at TEXT NOT NULL DEFAULT (datetime('now'))
         );
         CREATE INDEX IF NOT EXISTS idx_agents_group ON agents(group_id);",
    )?;
    // What the connection is for (presentation only; every key works on /mcp and the REST API):
    // `mcp` + client (claude / codex / other), or `api` (a script: never listed as a member).
    if !crate::db::has_column(db, "agents", "kind")? {
        db.execute("ALTER TABLE agents ADD COLUMN kind TEXT NOT NULL DEFAULT 'mcp'", [])?;
    }
    if !crate::db::has_column(db, "agents", "manage_properties")? {
        db.execute("ALTER TABLE agents ADD COLUMN manage_properties INTEGER NOT NULL DEFAULT 0", [])?;
    }
    if !crate::db::has_column(db, "agents", "client")? {
        db.execute("ALTER TABLE agents ADD COLUMN client TEXT NOT NULL DEFAULT 'other'", [])?;
        // Agents made before the column existed: guess the client from the name.
        db.execute_batch(
            "UPDATE agents SET client='claude' WHERE member_id IN (SELECT id FROM members WHERE lower(name) LIKE '%claude%');
             UPDATE agents SET client='codex' WHERE member_id IN (SELECT id FROM members WHERE lower(name) LIKE '%codex%');")?;
    }
    Ok(())
}

// ---------------------------------------------------------------------------------------------
// Helpers for the rest of the app
// ---------------------------------------------------------------------------------------------

/// Agents of a workspace: member id → listed.
pub fn listed_by_member(db: &Connection, group_id: i64) -> rusqlite::Result<HashMap<i64, bool>> {
    db.prepare("SELECT member_id, listed FROM agents WHERE group_id=?")?
        .query_map([group_id], |r| Ok((r.get(0)?, r.get(1)?)))?.collect()
}

/// An agent allowed to create / edit custom properties (with editor access, see tasks.rs).
pub fn manages_properties(db: &Connection, group_id: i64, member_id: i64) -> rusqlite::Result<bool> {
    db.query_row("SELECT EXISTS(SELECT 1 FROM agents WHERE group_id=? AND member_id=? AND manage_properties=1 AND access='write')", params![group_id, member_id], |r| r.get(0))
}

pub fn is_agent(db: &Connection, group_id: i64, member_id: i64) -> rusqlite::Result<bool> {
    db.query_row("SELECT EXISTS(SELECT 1 FROM agents WHERE group_id=? AND member_id=?)", params![group_id, member_id], |r| r.get(0))
}

pub fn is_hidden(db: &Connection, group_id: i64, member_id: i64) -> rusqlite::Result<bool> {
    db.query_row("SELECT EXISTS(SELECT 1 FROM agents WHERE group_id=? AND member_id=? AND listed=0)", params![group_id, member_id], |r| r.get(0))
}

/// A new project: every "all projects" agent of the workspace gets access (editor / viewer).
pub fn grant_new_project(db: &Connection, group_id: i64, project_id: i64) -> rusqlite::Result<()> {
    db.execute(
        "INSERT OR IGNORE INTO project_members(project_id, member_id, role)
         SELECT ?1, a.member_id, CASE a.access WHEN 'write' THEN 'editor' ELSE 'viewer' END
         FROM agents a JOIN group_members gm ON gm.group_id=a.group_id AND gm.member_id=a.member_id
         WHERE a.group_id=?2 AND a.all_projects=1",
        params![project_id, group_id],
    )?;
    Ok(())
}

// ---------------------------------------------------------------------------------------------
// API
// ---------------------------------------------------------------------------------------------

pub fn routes() -> Router<AppState> {
    Router::new()
        .route("/agents", get(list).post(create))
        .route("/agents/{id}", put(update).delete(remove))
        .route("/agents/{id}/key", post(new_key))
}

#[derive(Serialize)]
pub struct AgentKey { prefix: String, created_at: String, last_used_at: Option<String> }

#[derive(Serialize)]
pub struct Agent {
    id: i64,
    name: String,
    color: String,
    /// `mcp` (an AI assistant) or `api` (a script).
    kind: String,
    /// MCP client the setup is shown for: claude | codex | other ("" for API keys).
    client: String,
    listed: bool,
    all_projects: bool,
    /// Live projects the agent can access now (its `project_members` rows).
    project_ids: Vec<i64>,
    access: Access,
    notes: NoteWord,
    notes_access: Access,
    /// May create / edit custom properties in its projects (needs `access: write`).
    manage_properties: bool,
    /// The active key (never the key itself), None after it was revoked.
    key: Option<AgentKey>,
    created_at: String,
}

#[derive(Serialize)]
pub struct WithKey {
    #[serde(flatten)] agent: Agent,
    /// The new key. Shown once: only its hash is stored.
    token: String,
}

#[derive(Deserialize)]
pub struct AgentInput {
    name: String,
    color: String,
    /// mcp | api; missing on update = keep the stored one (missing on create = mcp).
    #[serde(default)] kind: Option<String>,
    #[serde(default)] client: Option<String>,
    #[serde(default = "yes")] listed: bool,
    /// `"all"` or a list of project ids.
    projects: ProjectScope,
    access: Access,
    #[serde(default = "no_notes")] notes: NoteWord,
    #[serde(default = "read_only")] notes_access: Access,
    /// Missing on update = keep the stored value (missing on create = off).
    #[serde(default)] manage_properties: Option<bool>,
}
fn yes() -> bool { true }
fn no_notes() -> NoteWord { NoteWord::None }
fn read_only() -> Access { Access::Read }

fn access_str(a: Access) -> &'static str { if a == Access::Write { "write" } else { "read" } }
fn parse_access(s: &str) -> Access { if s == "write" { Access::Write } else { Access::Read } }

/// The validated input: clean name/colour, deduped project ids.
struct Settings { name: String, color: String, kind: String, client: String, listed: bool, all_projects: bool, project_ids: Vec<i64>, access: Access, notes: NoteWord, notes_access: Access, manage_properties: bool }

/// `stored`: the agent's current kind / client, used when an update leaves them out.
fn validate(input: AgentInput, stored: Option<(String, String, bool)>) -> Result<Settings, ApiError> {
    let name = security::clean_line(&input.name, "Name", 1, 60)?;
    let color = security::clean_color(&input.color)?;
    let (stored_kind, stored_client, stored_props) = stored.unwrap_or_else(|| ("mcp".into(), "other".into(), false));
    let manage_properties = input.manage_properties.unwrap_or(stored_props) && input.access == Access::Write;
    let input_kind = input.kind.clone().unwrap_or(stored_kind);
    let input_client = input.client.clone().unwrap_or(stored_client);
    let (kind, client) = match (input_kind.as_str(), input_client.as_str()) {
        ("api", _) => ("api", ""),
        ("mcp", c @ ("claude" | "codex" | "other")) => ("mcp", c),
        ("mcp", "") => ("mcp", "other"),
        _ => return Err(bad_request("kind must be mcp (client claude | codex | other) or api")),
    };
    let (all_projects, project_ids) = match input.projects {
        ProjectScope::Named(AllWord::All) => (true, Vec::new()),
        ProjectScope::Ids(ids) => {
            let mut seen = HashSet::new();
            let ids: Vec<i64> = ids.into_iter().filter(|id| seen.insert(*id)).collect();
            if ids.is_empty() { return Err(bad_request("Pick at least one project, or choose all projects")); }
            if ids.len() > MAX_PROJECT_IDS { return Err(bad_request("Too many projects")); }
            (false, ids)
        }
    };
    let notes_access = if input.notes == NoteWord::None { Access::Read } else { input.notes_access };
    // An API key belongs to a script: never a member in the people lists.
    let listed = input.listed && kind == "mcp";
    let (kind, client) = (kind.to_string(), client.to_string());
    Ok(Settings { name, color, kind, client, listed, all_projects, project_ids, access: input.access, notes: input.notes, notes_access, manage_properties })
}

/// The key's scopes: project access is decided by the agent's project membership (so "all" here),
/// read-only / notes come from the settings.
fn scopes_of(s: &Settings) -> Scopes {
    Scopes {
        projects: ProjectScope::Named(AllWord::All),
        project_access: s.access,
        notes: NoteScope::Named(s.notes),
        notes_access: s.notes_access,
        manage_properties: s.manage_properties,
    }
}

fn require_admin(state: &AppState, headers: &HeaderMap) -> Result<(i64, i64), ApiError> {
    let (member, group_id, role) = active_group(state, headers)?;
    if role != "Admin" { return Err(forbidden()); }
    Ok((member.id, group_id))
}

/// 404 unless `id` is an agent of this workspace (and still in it).
fn require_agent(db: &Connection, group_id: i64, id: i64) -> Result<(), ApiError> {
    let found: bool = db.query_row(
        "SELECT EXISTS(SELECT 1 FROM agents a JOIN group_members gm ON gm.group_id=a.group_id AND gm.member_id=a.member_id WHERE a.group_id=? AND a.member_id=?)",
        params![group_id, id], |r| r.get(0))?;
    if found { Ok(()) } else { Err(not_found()) }
}

/// Makes the agent's access match the settings: every project of the workspace ("all", archived
/// ones too, so a restore can't widen or narrow it) or exactly the listed live ones, as editor (or
/// viewer when read-only). A project admin row (a project the agent created) stays admin while the
/// agent may make changes.
fn sync_projects(db: &Connection, group_id: i64, member_id: i64, s: &Settings) -> Result<(), ApiError> {
    let ids = |sql: &str| -> rusqlite::Result<HashSet<i64>> { db.prepare(sql)?.query_map([group_id], |r| r.get(0))?.collect() };
    let every = ids("SELECT id FROM projects WHERE group_id=?")?;
    let target: HashSet<i64> = if s.all_projects { every.clone() } else {
        let live = ids("SELECT id FROM projects WHERE group_id=? AND archived_at IS NULL")?;
        if s.project_ids.iter().any(|id| !live.contains(id)) { return Err(bad_request("One of the selected projects does not exist")); }
        s.project_ids.iter().copied().collect()
    };
    for id in every.difference(&target) {
        db.execute("DELETE FROM project_members WHERE project_id=? AND member_id=?", params![id, member_id])?;
    }
    let role = if s.access == Access::Write { "editor" } else { "viewer" };
    for id in &target {
        db.execute(
            "INSERT INTO project_members(project_id, member_id, role) VALUES(?1, ?2, ?3)
             ON CONFLICT(project_id, member_id) DO UPDATE SET role = CASE WHEN ?3='editor' AND project_members.role='admin' THEN 'admin' ELSE ?3 END",
            params![id, member_id, role])?;
    }
    Ok(())
}

/// Agents limited to specific projects stay inside them: no new projects, no workspace-wide label
/// changes (a label edit touches tasks of every project). Called by those handlers for any actor.
pub fn require_workspace_wide(db: &Connection, group_id: i64, member_id: i64) -> Result<(), ApiError> {
    let limited: bool = db.query_row("SELECT EXISTS(SELECT 1 FROM agents WHERE group_id=? AND member_id=? AND all_projects=0)", params![group_id, member_id], |r| r.get(0))?;
    if limited { Err(ApiError(StatusCode::FORBIDDEN, "This agent is limited to specific projects".into())) } else { Ok(()) }
}

fn load(db: &Connection, group_id: i64, id: i64) -> Result<Agent, ApiError> {
    let row = db.query_row(
        "SELECT m.id, m.name, m.color, a.listed, a.all_projects, a.access, a.notes, a.notes_access, a.created_at, a.kind, a.client, a.manage_properties
         FROM agents a JOIN members m ON m.id=a.member_id JOIN group_members gm ON gm.group_id=a.group_id AND gm.member_id=a.member_id
         WHERE a.group_id=? AND a.member_id=?",
        params![group_id, id],
        |r| Ok((r.get::<_, i64>(0)?, r.get::<_, String>(1)?, r.get::<_, String>(2)?, r.get::<_, bool>(3)?, r.get::<_, bool>(4)?,
                r.get::<_, String>(5)?, r.get::<_, String>(6)?, r.get::<_, String>(7)?, r.get::<_, String>(8)?, r.get::<_, String>(9)?, r.get::<_, String>(10)?, r.get::<_, bool>(11)?)),
    ).optional()?.ok_or_else(not_found)?;
    let (id, name, color, listed, all_projects, access, notes, notes_access, created_at, kind, client, manage_properties) = row;
    let project_ids = db.prepare(
        "SELECT pm.project_id FROM project_members pm JOIN projects p ON p.id=pm.project_id
         WHERE pm.member_id=? AND p.group_id=? AND p.archived_at IS NULL ORDER BY pm.project_id")?
        .query_map(params![id, group_id], |r| r.get(0))?.collect::<rusqlite::Result<Vec<i64>>>()?;
    let key = db.query_row(
        "SELECT prefix, created_at, last_used_at FROM mcp_tokens WHERE member_id=? AND group_id=? AND revoked_at IS NULL ORDER BY id DESC LIMIT 1",
        params![id, group_id], |r| Ok(AgentKey { prefix: r.get(0)?, created_at: r.get(1)?, last_used_at: r.get(2)? })).optional()?;
    Ok(Agent {
        id, name, color, client: if kind == "api" { String::new() } else { client }, kind, listed, all_projects, project_ids, access: parse_access(&access),
        notes: if notes == "all" { NoteWord::All } else { NoteWord::None }, notes_access: parse_access(&notes_access), manage_properties, key, created_at,
    })
}

/// Revokes the agent's keys and issues a new one with the current settings.
fn rotate_key(db: &Connection, group_id: i64, id: i64, s: &Settings) -> Result<String, ApiError> {
    db.execute("UPDATE mcp_tokens SET revoked_at=datetime('now') WHERE member_id=? AND revoked_at IS NULL", [id])?;
    let (token, _) = tokens::issue(db, id, group_id, &s.name, &scopes_of(s), None)?;
    Ok(token)
}

fn settings_of(a: &Agent) -> Settings {
    Settings {
        name: a.name.clone(), color: a.color.clone(), kind: a.kind.clone(), client: a.client.clone(), listed: a.listed, all_projects: a.all_projects, project_ids: a.project_ids.clone(),
        access: a.access, notes: a.notes, notes_access: a.notes_access, manage_properties: a.manage_properties,
    }
}

/// `GET /agents` → the workspace's agents (Admins).
pub async fn list(State(state): State<AppState>, headers: HeaderMap) -> ApiResult<Vec<Agent>> {
    let (_, group_id) = require_admin(&state, &headers)?;
    state.read(move |db| {
        let ids = db.prepare(
            "SELECT a.member_id FROM agents a JOIN members m ON m.id=a.member_id JOIN group_members gm ON gm.group_id=a.group_id AND gm.member_id=a.member_id
             WHERE a.group_id=? ORDER BY m.name COLLATE NOCASE, m.id")?
            .query_map([group_id], |r| r.get(0))?.collect::<rusqlite::Result<Vec<i64>>>()?;
        Ok(Json(ids.into_iter().map(|id| load(db, group_id, id)).collect::<Result<Vec<_>, _>>()?))
    }).await
}

/// `POST /agents {name, color, kind: mcp|api, client: claude|codex|other, listed, projects, access, notes, notes_access}` → the agent + its key (once).
pub async fn create(State(state): State<AppState>, headers: HeaderMap, Json(input): Json<AgentInput>) -> ApiResult<WithKey> {
    let (actor, group_id) = require_admin(&state, &headers)?;
    let s = validate(input, None)?;
    state.clone().write_tx(move |db| {
        let count: i64 = db.query_row("SELECT COUNT(*) FROM agents WHERE group_id=?", [group_id], |r| r.get(0))?;
        if count >= MAX_AGENTS { return Err(bad_request("A workspace can have up to 20 MCP connections and API keys")); }
        // Agents never sign in: an unguessable address on the reserved `.invalid` TLD and a password
        // hash that matches nothing ('!' is not a PHC string, so login always fails).
        let email = format!("agent-{}@agents.arnotes.invalid", &security::random_token()[..24]);
        db.execute("INSERT INTO members(name, email, color, role, password_hash) VALUES(?, ?, ?, 'Member', '!')", params![s.name, email, s.color])?;
        let id = db.last_insert_rowid();
        db.execute("INSERT INTO group_members(group_id, member_id, role) VALUES(?, ?, 'Member')", params![group_id, id])?;
        db.execute(
            "INSERT INTO agents(member_id, group_id, kind, client, listed, all_projects, access, notes, notes_access, created_by, manage_properties) VALUES(?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?)",
            params![id, group_id, s.kind, s.client, s.listed, s.all_projects, access_str(s.access), if s.notes == NoteWord::All { "all" } else { "none" }, access_str(s.notes_access), actor, s.manage_properties])?;
        sync_projects(db, group_id, id, &s)?;
        let token = rotate_key(db, group_id, id, &s)?;
        state.emit(serde_json::json!({"type":"member_changed","group_id":group_id,"actor_id":actor}));
        Ok(Json(WithKey { agent: load(db, group_id, id)?, token }))
    }).await
}

/// `PUT /agents/{id}` (same body as create) → the agent. The key keeps working with the new scope.
pub async fn update(State(state): State<AppState>, headers: HeaderMap, Path(id): Path<i64>, Json(input): Json<AgentInput>) -> ApiResult<Agent> {
    let (actor, group_id) = require_admin(&state, &headers)?;
    state.clone().write_tx(move |db| {
        require_agent(db, group_id, id)?;
        let stored = db.query_row("SELECT kind, client, manage_properties FROM agents WHERE member_id=? AND group_id=?", params![id, group_id], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))?;
        let s = validate(input, Some(stored))?;
        db.execute("UPDATE members SET name=?, color=? WHERE id=?", params![s.name, s.color, id])?;
        db.execute(
            "UPDATE agents SET kind=?, client=?, listed=?, all_projects=?, access=?, notes=?, notes_access=?, manage_properties=? WHERE member_id=? AND group_id=?",
            params![s.kind, s.client, s.listed, s.all_projects, access_str(s.access), if s.notes == NoteWord::All { "all" } else { "none" }, access_str(s.notes_access), s.manage_properties, id, group_id])?;
        sync_projects(db, group_id, id, &s)?;
        db.execute("UPDATE mcp_tokens SET name=?, scopes=? WHERE member_id=? AND revoked_at IS NULL",
            params![s.name, serde_json::to_string(&scopes_of(&s)).unwrap_or_default(), id])?;
        state.emit(serde_json::json!({"type":"member_changed","group_id":group_id,"actor_id":actor}));
        Ok(Json(load(db, group_id, id)?))
    }).await
}

/// `POST /agents/{id}/key` → a new key (once); the old one stops working immediately.
pub async fn new_key(State(state): State<AppState>, headers: HeaderMap, Path(id): Path<i64>) -> ApiResult<WithKey> {
    let (_, group_id) = require_admin(&state, &headers)?;
    state.clone().write_tx(move |db| {
        require_agent(db, group_id, id)?;
        let token = rotate_key(db, group_id, id, &settings_of(&load(db, group_id, id)?))?;
        Ok(Json(WithKey { agent: load(db, group_id, id)?, token }))
    }).await
}

/// `DELETE /agents/{id}` → 204. Removes it from the workspace like a member (keys revoked, project
/// access dropped); its tasks stay assigned and its comments keep their author.
pub async fn remove(State(state): State<AppState>, headers: HeaderMap, Path(id): Path<i64>) -> Result<StatusCode, ApiError> {
    let (actor, group_id) = require_admin(&state, &headers)?;
    state.clone().write_tx(move |db| {
        require_agent(db, group_id, id)?;
        workspace_admin::remove_member(db, group_id, id)?;
        state.emit(serde_json::json!({"type":"member_changed","group_id":group_id,"actor_id":actor}));
        Ok(StatusCode::NO_CONTENT)
    }).await
}
