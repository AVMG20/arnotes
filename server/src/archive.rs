// Project archive: `projects.archived_at` soft-archives a project instead of deleting it.
//
// An archived project (with all its tasks, comments, files, states, …) stays in the database but is
// invisible everywhere: `access::project_role` / `accessible_project_ids` skip it, so the workspace
// snapshot, the inbox, the websocket filter and every project/task endpoint behave as if it did not
// exist (404). Only project admins (workspace Admins hold admin on every project) can archive a
// project, list the archived ones, restore them or delete them for good (`DELETE /projects/{id}`
// accepts archived projects, see `main::delete_project`).
use axum::{extract::{Path, State}, http::HeaderMap, Json};
use rusqlite::{params, Connection};
use serde::Serialize;

use crate::{access::{self, ProjectRole}, active_group, bad_request, ApiError, ApiResult, AppState, Project};

pub fn init_schema(db: &Connection) -> rusqlite::Result<()> {
    if !crate::db::has_column(db, "projects", "archived_at")? {
        db.execute("ALTER TABLE projects ADD COLUMN archived_at TEXT", [])?;
    }
    if !crate::db::has_column(db, "projects", "archived_by")? {
        db.execute("ALTER TABLE projects ADD COLUMN archived_by INTEGER", [])?;
    }
    db.execute("CREATE INDEX IF NOT EXISTS idx_projects_archived ON projects(group_id) WHERE archived_at IS NOT NULL", [])?;
    Ok(())
}

#[derive(Serialize)]
pub struct ArchivedProject {
    pub id: i64, pub name: String, pub description: String, pub color: String, pub icon: String, pub identifier: String,
    pub archived_at: String, pub archived_by: Option<i64>, pub task_count: i64,
}

const ARCHIVED_COLUMNS: &str = "p.id,p.name,p.description,p.color,p.icon,p.identifier,p.archived_at,p.archived_by,
    (SELECT COUNT(*) FROM tasks t WHERE t.project_id=p.id AND t.deleted_at IS NULL)";

fn archived_row(r: &rusqlite::Row) -> rusqlite::Result<ArchivedProject> {
    Ok(ArchivedProject { id: r.get(0)?, name: r.get(1)?, description: r.get(2)?, color: r.get(3)?, icon: r.get(4)?, identifier: r.get(5)?,
        archived_at: r.get(6)?, archived_by: r.get(7)?, task_count: r.get(8)? })
}

fn get_archived(db: &Connection, id: i64) -> Result<ArchivedProject, ApiError> {
    Ok(db.query_row(&format!("SELECT {ARCHIVED_COLUMNS} FROM projects p WHERE p.id=?"), [id], archived_row)?)
}

/// `GET /projects/archived` → ArchivedProject[] — the archived projects of the active workspace the
/// caller administers (all of them for workspace Admins), most recently archived first.
pub async fn list(State(state): State<AppState>, headers: HeaderMap) -> ApiResult<Vec<ArchivedProject>> {
    let (member, group_id, role) = active_group(&state, &headers)?;
    state.read(move |db| {
        let all = db.prepare(&format!("SELECT {ARCHIVED_COLUMNS} FROM projects p WHERE p.group_id=? AND p.archived_at IS NOT NULL ORDER BY p.archived_at DESC, p.id DESC"))?
            .query_map([group_id], archived_row)?.collect::<rusqlite::Result<Vec<_>>>()?;
        let mut out = Vec::with_capacity(all.len());
        for p in all {
            if access::project_role_any(db, member.id, group_id, &role, p.id)? == Some(ProjectRole::Admin) { out.push(p); }
        }
        Ok(Json(out))
    }).await
}

/// `POST /projects/{id}/archive` (project admin) → ArchivedProject. Event `project_archived`.
pub async fn archive(State(state): State<AppState>, headers: HeaderMap, Path(id): Path<i64>) -> ApiResult<ArchivedProject> {
    let (actor, group_id, role) = active_group(&state, &headers)?;
    state.clone().write_tx(move |db| {
        access::require_project(db, actor.id, group_id, &role, id, ProjectRole::Admin)?; // archived → 404
        db.execute("UPDATE projects SET archived_at=datetime('now'),archived_by=? WHERE id=? AND archived_at IS NULL", params![actor.id, id])?;
        let out = get_archived(db, id)?;
        state.emit(serde_json::json!({"type":"project_archived","group_id":group_id,"project_id":id,"actor_id":actor.id}));
        Ok(Json(out))
    }).await
}

/// `POST /projects/{id}/restore` (project admin) → Project. Event `project_restored`.
pub async fn restore(State(state): State<AppState>, headers: HeaderMap, Path(id): Path<i64>) -> ApiResult<Project> {
    let (actor, group_id, role) = active_group(&state, &headers)?;
    state.clone().write_tx(move |db| {
        access::require_project_any(db, actor.id, group_id, &role, id, ProjectRole::Admin)?;
        if db.execute("UPDATE projects SET archived_at=NULL,archived_by=NULL WHERE id=? AND archived_at IS NOT NULL", [id])? == 0 {
            return Err(bad_request("Project is not archived"));
        }
        let project = crate::get_project(db, id)?;
        state.emit(serde_json::json!({"type":"project_restored","group_id":group_id,"project_id":id,"actor_id":actor.id}));
        Ok(Json(project))
    }).await
}
