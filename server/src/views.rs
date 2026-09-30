// Saved views: per-user named view configs (filters, grouping, layout, display toggles) of a
// project, optionally shared with everyone who can access the project. The `config` JSON is opaque
// to the server (validated as an object ≤ 16 KB); the frontend owns its shape.
// Permissions: create = project viewer+ (sharing needs editor+); update/delete = the owner, or a
// project admin for shared views. Snapshot (`GET /workspace`) includes the views visible to me.
use axum::{extract::{Path, State}, http::{HeaderMap, StatusCode}, Json};
use rusqlite::{params, Connection, OptionalExtension};
use serde::{Deserialize, Serialize};
use std::collections::HashSet;

use crate::{access::{self, ProjectRole}, active_group, bad_request, not_found, ApiError, ApiResult, AppState};

const MAX_CONFIG: usize = 16 * 1024;
const MAX_VIEWS_PER_OWNER: i64 = 100;

pub fn init_schema(db: &Connection) -> rusqlite::Result<()> {
    db.execute_batch(
        "CREATE TABLE IF NOT EXISTS saved_views (
           id INTEGER PRIMARY KEY,
           project_id INTEGER NOT NULL REFERENCES projects(id) ON DELETE CASCADE,
           owner_id INTEGER NOT NULL REFERENCES members(id) ON DELETE CASCADE,
           name TEXT NOT NULL,
           config TEXT NOT NULL DEFAULT '{}',
           shared INTEGER NOT NULL DEFAULT 0,
           position REAL NOT NULL DEFAULT 0,
           created_at TEXT NOT NULL DEFAULT (datetime('now')),
           updated_at TEXT NOT NULL DEFAULT (datetime('now'))
         );
         CREATE INDEX IF NOT EXISTS idx_saved_views_project ON saved_views(project_id, position);",
    )
}

#[derive(Debug, Serialize, Clone)]
pub struct SavedView {
    pub id: i64, pub project_id: i64, pub owner_id: i64, pub name: String,
    pub config: serde_json::Value, pub shared: bool, pub position: f64,
    pub created_at: String, pub updated_at: String,
}

const COLUMNS: &str = "id,project_id,owner_id,name,config,shared,position,created_at,updated_at";
fn row(r: &rusqlite::Row) -> rusqlite::Result<SavedView> {
    let config: String = r.get(4)?;
    Ok(SavedView {
        id: r.get(0)?, project_id: r.get(1)?, owner_id: r.get(2)?, name: r.get(3)?,
        config: serde_json::from_str(&config).unwrap_or_else(|_| serde_json::json!({})),
        shared: r.get(5)?, position: r.get(6)?, created_at: r.get(7)?, updated_at: r.get(8)?,
    })
}
fn get(db: &Connection, id: i64) -> Result<SavedView, ApiError> {
    db.query_row(&format!("SELECT {COLUMNS} FROM saved_views WHERE id=?"), [id], row).optional()?.ok_or_else(not_found)
}

/// Views visible to a member: their own plus shared ones, in projects they can access.
pub fn visible(db: &Connection, member_id: i64, projects: &HashSet<i64>) -> rusqlite::Result<Vec<SavedView>> {
    let mut views = db.prepare(&format!("SELECT {COLUMNS} FROM saved_views WHERE owner_id=? OR shared=1 ORDER BY project_id,position,id"))?
        .query_map([member_id], row)?.collect::<rusqlite::Result<Vec<_>>>()?;
    views.retain(|v| projects.contains(&v.project_id));
    Ok(views)
}

fn clean_config(config: &serde_json::Value) -> Result<String, ApiError> {
    if !config.is_object() { return Err(bad_request("View config must be an object")); }
    let text = config.to_string();
    if text.len() > MAX_CONFIG { return Err(bad_request("View config is too large")); }
    Ok(text)
}

/// Private views only reach their owner's sockets; shared ones (and a view that just stopped
/// being shared, so others drop it) go to everyone with project access.
fn emit(state: &AppState, group_id: i64, actor_id: i64, view: &SavedView, was_shared: bool, deleted: bool) {
    let mut event = serde_json::json!({"type":"view_changed","group_id":group_id,"project_id":view.project_id,"view_id":view.id,"owner_id":view.owner_id,"actor_id":actor_id});
    if deleted { event["deleted"] = true.into(); } else { event["view"] = serde_json::to_value(view).unwrap_or_default(); }
    if !view.shared && !was_shared { event["target_member_id"] = view.owner_id.into(); }
    state.emit(event);
}

#[derive(Deserialize)]
pub struct CreateInput { pub name: String, #[serde(default)] pub config: Option<serde_json::Value>, #[serde(default)] pub shared: bool }

/// `POST /projects/{id}/views {name, config, shared?}` → SavedView
pub async fn create(State(state): State<AppState>, headers: HeaderMap, Path(project_id): Path<i64>, Json(input): Json<CreateInput>) -> ApiResult<SavedView> {
    let (member, group_id, role) = active_group(&state, &headers)?;
    let name = crate::security::clean_line(&input.name, "View name", 1, 100)?;
    let config = clean_config(&input.config.unwrap_or_else(|| serde_json::json!({})))?;
    let shared = input.shared;
    state.clone().write_tx(move |db| {
        access::require_project(db, member.id, group_id, &role, project_id, if shared { ProjectRole::Editor } else { ProjectRole::Viewer })?;
        let count: i64 = db.query_row("SELECT COUNT(*) FROM saved_views WHERE project_id=? AND owner_id=?", params![project_id, member.id], |r| r.get(0))?;
        if count >= MAX_VIEWS_PER_OWNER { return Err(bad_request("Too many saved views in this project")); }
        let position: f64 = db.query_row("SELECT COALESCE(MAX(position),0)+1024 FROM saved_views WHERE project_id=?", [project_id], |r| r.get(0))?;
        db.execute("INSERT INTO saved_views(project_id,owner_id,name,config,shared,position) VALUES(?,?,?,?,?,?)",
            params![project_id, member.id, name, config, shared, position])?;
        let view = get(db, db.last_insert_rowid())?;
        emit(&state, group_id, member.id, &view, false, false);
        Ok(Json(view))
    }).await
}

/// Loads a view the caller may modify: owner (with project access) or, for shared views, a
/// project admin. Views the caller cannot even see → 404.
fn editable(db: &Connection, member_id: i64, group_id: i64, role: &str, id: i64) -> Result<SavedView, ApiError> {
    let view = get(db, id)?;
    if view.owner_id != member_id && !view.shared { return Err(not_found()); }
    let project_role = access::require_project(db, member_id, group_id, role, view.project_id, ProjectRole::Viewer)?;
    if view.owner_id != member_id && project_role != ProjectRole::Admin {
        return Err(ApiError(StatusCode::FORBIDDEN, "Only the owner or a project admin can change this view".into()));
    }
    Ok(view)
}

#[derive(Deserialize)]
pub struct UpdateInput {
    #[serde(default)] pub name: Option<String>,
    #[serde(default)] pub config: Option<serde_json::Value>,
    #[serde(default)] pub shared: Option<bool>,
    #[serde(default)] pub position: Option<f64>,
}

/// `PUT /views/{id} {name?, config?, shared?, position?}` → SavedView
pub async fn update(State(state): State<AppState>, headers: HeaderMap, Path(id): Path<i64>, Json(input): Json<UpdateInput>) -> ApiResult<SavedView> {
    let (member, group_id, role) = active_group(&state, &headers)?;
    state.clone().write_tx(move |db| {
        let old = editable(db, member.id, group_id, &role, id)?;
        let name = match &input.name { Some(n) => crate::security::clean_line(n, "View name", 1, 100)?, None => old.name.clone() };
        let config = match &input.config { Some(c) => clean_config(c)?, None => old.config.to_string() };
        let shared = input.shared.unwrap_or(old.shared);
        if shared && !old.shared { access::require_project(db, member.id, group_id, &role, old.project_id, ProjectRole::Editor)?; }
        let position = input.position.unwrap_or(old.position);
        if !position.is_finite() { return Err(bad_request("Invalid position")); }
        db.execute("UPDATE saved_views SET name=?,config=?,shared=?,position=?,updated_at=datetime('now') WHERE id=?", params![name, config, shared, position, id])?;
        let view = get(db, id)?;
        emit(&state, group_id, member.id, &view, old.shared, false);
        Ok(Json(view))
    }).await
}

/// `DELETE /views/{id}` → 204
pub async fn delete(State(state): State<AppState>, headers: HeaderMap, Path(id): Path<i64>) -> Result<StatusCode, ApiError> {
    let (member, group_id, role) = active_group(&state, &headers)?;
    state.clone().write_tx(move |db| {
        let view = editable(db, member.id, group_id, &role, id)?;
        db.execute("DELETE FROM saved_views WHERE id=?", [id])?;
        emit(&state, group_id, member.id, &view, view.shared, true);
        Ok(StatusCode::NO_CONTENT)
    }).await
}
