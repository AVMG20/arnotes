// Task trash: `DELETE /tasks/{id}` soft-deletes (sets `tasks.deleted_at` on the task and its
// live sub-tasks with one shared timestamp). Soft-deleted tasks are invisible everywhere
// (snapshot, `access::require_task` → 404, inbox) but keep their rows — and therefore their
// attachment files, which are only removed when attachment rows are deleted (attachments.rs
// trigger + sweeper). Restoring brings back the whole batch; a background purge deletes rows for
// real after `ARNOTES_TRASH_DAYS` (default 30), which cascades to attachments → files.
use axum::{extract::{Path, State}, http::{HeaderMap, StatusCode}, Json};
use rusqlite::{params, Connection, OptionalExtension};
use serde::Serialize;
use std::time::Duration;

use crate::{access::{self, ProjectRole}, active_group, bad_request, not_found, tasks, ApiError, ApiResult, AppState, Db};

pub fn init_schema(db: &Connection) -> rusqlite::Result<()> {
    if !crate::db::has_column(db, "tasks", "deleted_at")? {
        db.execute("ALTER TABLE tasks ADD COLUMN deleted_at TEXT", [])?;
    }
    if !crate::db::has_column(db, "tasks", "deleted_by")? {
        db.execute("ALTER TABLE tasks ADD COLUMN deleted_by INTEGER", [])?;
    }
    db.execute("CREATE INDEX IF NOT EXISTS idx_tasks_deleted ON tasks(deleted_at) WHERE deleted_at IS NOT NULL", [])?;
    Ok(())
}

fn retention_days() -> i64 {
    std::env::var("ARNOTES_TRASH_DAYS").ok().and_then(|v| v.trim().parse().ok()).filter(|d: &i64| *d >= 1).unwrap_or(30)
}

pub fn is_deleted(db: &Connection, task_id: i64) -> rusqlite::Result<bool> {
    Ok(db.query_row("SELECT deleted_at IS NOT NULL FROM tasks WHERE id=?", [task_id], |r| r.get::<_, bool>(0)).optional()?.unwrap_or(false))
}

fn deleted_at(db: &Connection, task_id: i64) -> Result<Option<String>, ApiError> {
    Ok(db.query_row("SELECT deleted_at FROM tasks WHERE id=?", [task_id], |r| r.get(0)).optional()?.ok_or_else(not_found)?)
}

/// Loads a trashed task and checks the caller's project role (404 when not in the trash).
fn trashed_task(db: &Connection, member_id: i64, group_id: i64, role: &str, id: i64, min: ProjectRole) -> Result<(tasks::Task, String), ApiError> {
    let stamp = deleted_at(db, id)?.ok_or_else(not_found)?;
    let task = tasks::get_task(db, id)?;
    access::require_project(db, member_id, group_id, role, task.project_id, min)?;
    Ok((task, stamp))
}

fn emit_trash(state: &AppState, group_id: i64, project_id: i64, actor_id: i64) {
    state.emit(serde_json::json!({"type":"trash_changed","group_id":group_id,"project_id":project_id,"actor_id":actor_id}));
}

/// `DELETE /tasks/{id}` (project editor+): moves the task and its live sub-tasks to the trash.
pub async fn soft_delete(State(state): State<AppState>, headers: HeaderMap, Path(id): Path<i64>) -> Result<StatusCode, ApiError> {
    let (actor, group_id, role) = active_group(&state, &headers)?;
    soft_delete_as(&state, actor.id, group_id, role, id).await?;
    Ok(StatusCode::NO_CONTENT)
}

/// Trashes a task and its live sub-tasks as `actor_id` → the trashed ids (task first). Shared by
/// `DELETE /tasks/{id}` and the MCP `delete_task` tool.
pub async fn soft_delete_as(state: &AppState, actor_id: i64, group_id: i64, role: String, id: i64) -> Result<Vec<i64>, ApiError> {
    let (project_id, ids) = state.write_tx(move |db| {
        let (task, _) = access::require_task(db, actor_id, group_id, &role, id, ProjectRole::Editor)?;
        let now: String = db.query_row("SELECT datetime('now')", [], |r| r.get(0))?;
        let ids: Vec<i64> = db.prepare(
            "WITH RECURSIVE sub(id) AS (SELECT ?1 UNION SELECT t.id FROM tasks t JOIN sub ON t.parent_id=sub.id WHERE t.deleted_at IS NULL)
             SELECT id FROM sub")?.query_map([id], |r| r.get(0))?.collect::<rusqlite::Result<_>>()?;
        for tid in &ids {
            db.execute("UPDATE tasks SET deleted_at=?,deleted_by=? WHERE id=? AND deleted_at IS NULL", params![now, actor_id, tid])?;
        }
        Ok((task.project_id, ids))
    }).await?;
    for tid in ids.iter().rev() {
        state.emit(serde_json::json!({"type":"task_deleted","group_id":group_id,"task_id":tid,"project_id":project_id,"actor_id":actor_id}));
    }
    emit_trash(state, group_id, project_id, actor_id);
    Ok(ids)
}

/// `POST /tasks/{id}/restore` (project editor+) → Task. Restores the task and the sub-tasks that
/// were deleted together with it. A sub-task whose parent is still in the trash is detached.
pub async fn restore(State(state): State<AppState>, headers: HeaderMap, Path(id): Path<i64>) -> ApiResult<tasks::Task> {
    let (actor, group_id, role) = active_group(&state, &headers)?;
    Ok(Json(restore_as(&state, actor.id, group_id, role, id).await?))
}

/// Restores a trashed task (and its batch) as `actor_id`. Shared with the MCP `restore_task` tool.
pub async fn restore_as(state: &AppState, actor_id: i64, group_id: i64, role: String, id: i64) -> Result<tasks::Task, ApiError> {
    let (project_id, restored, result) = state.write_tx(move |db| {
        let (task, stamp) = trashed_task(db, actor_id, group_id, &role, id, ProjectRole::Editor)?;
        let ids: Vec<i64> = db.prepare(
            "WITH RECURSIVE sub(id) AS (SELECT ?1 UNION SELECT t.id FROM tasks t JOIN sub ON t.parent_id=sub.id WHERE t.deleted_at=?2)
             SELECT id FROM sub")?.query_map(params![id, stamp], |r| r.get(0))?.collect::<rusqlite::Result<_>>()?;
        for tid in &ids { db.execute("UPDATE tasks SET deleted_at=NULL,deleted_by=NULL,updated_at=datetime('now') WHERE id=?", [tid])?; }
        if let Some(pid) = task.parent_id {
            if is_deleted(db, pid)? { db.execute("UPDATE tasks SET parent_id=NULL WHERE id=?", [id])?; }
        }
        db.execute("INSERT INTO task_updates(task_id,member_id,kind,content) VALUES(?,?,'event','restored the task')", params![id, actor_id])?;
        // Parents first so clients can attach sub-tasks.
        let mut restored = Vec::with_capacity(ids.len());
        for tid in &ids { restored.push(tasks::get_task(db, *tid)?); }
        Ok((task.project_id, restored, tasks::get_task(db, id)?))
    }).await?;
    for t in restored {
        state.emit(serde_json::json!({"type":"task_changed","group_id":group_id,"task_id":t.id,"project_id":t.project_id,"task":t,"actor_id":actor_id}));
    }
    emit_trash(state, group_id, project_id, actor_id);
    Ok(result)
}

/// `DELETE /tasks/{id}/permanent` (project admin): deletes a trashed task for good (sub-tasks,
/// comments, attachments cascade; files are swept by attachments.rs).
pub async fn purge(State(state): State<AppState>, headers: HeaderMap, Path(id): Path<i64>) -> Result<StatusCode, ApiError> {
    let (actor, group_id, role) = active_group(&state, &headers)?;
    let project_id = state.write_tx(move |db| {
        let task = tasks::get_task(db, id)?;
        access::require_project(db, actor.id, group_id, &role, task.project_id, ProjectRole::Admin)?;
        if deleted_at(db, id)?.is_none() { return Err(bad_request("Move the task to the trash first")); }
        db.execute("DELETE FROM tasks WHERE id=?", [id])?;
        Ok(task.project_id)
    }).await?;
    sweep_files(state.db.clone());
    emit_trash(&state, group_id, project_id, actor.id);
    Ok(StatusCode::NO_CONTENT)
}

#[derive(Serialize)]
pub struct TrashItem { pub task: tasks::Task, pub deleted_at: String, pub deleted_by: Option<i64>, pub subtasks: i64 }

/// `GET /projects/{id}/trash` (project editor+) → TrashItem[] — roots of each deletion
/// (tasks whose parent was not deleted in the same batch), newest first. Max 500.
pub async fn list(State(state): State<AppState>, headers: HeaderMap, Path(project_id): Path<i64>) -> ApiResult<Vec<TrashItem>> {
    let (actor, group_id, role) = active_group(&state, &headers)?;
    state.read(move |db| {
        access::require_project(db, actor.id, group_id, &role, project_id, ProjectRole::Editor)?;
        let rows: Vec<(i64, String, Option<i64>)> = db.prepare(
            "SELECT t.id,t.deleted_at,t.deleted_by FROM tasks t LEFT JOIN tasks p ON p.id=t.parent_id
             WHERE t.project_id=? AND t.deleted_at IS NOT NULL AND (p.id IS NULL OR p.deleted_at IS NULL OR p.deleted_at<>t.deleted_at)
             ORDER BY t.deleted_at DESC, t.id DESC LIMIT 500")?
            .query_map([project_id], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))?.collect::<rusqlite::Result<_>>()?;
        let mut out = Vec::with_capacity(rows.len());
        for (id, deleted_at, deleted_by) in rows {
            let subtasks: i64 = db.query_row("SELECT COUNT(*) FROM tasks WHERE parent_id=? AND deleted_at=?", params![id, deleted_at], |r| r.get(0))?;
            out.push(TrashItem { task: tasks::get_task(db, id)?, deleted_at, deleted_by, subtasks });
        }
        Ok(Json(out))
    }).await
}

fn sweep_files(db: Db) {
    tokio::task::spawn_blocking(move || crate::attachments::drain_trash(&db.writer()));
}

/// Hourly: permanently deletes tasks (and notes) that have been in the trash longer than the retention.
pub fn spawn_purge(db: Db) {
    tokio::spawn(async move {
        let mut tick = tokio::time::interval(Duration::from_secs(3600));
        loop {
            tick.tick().await;
            let db2 = db.clone();
            let _ = tokio::task::spawn_blocking(move || {
                let conn = db2.writer();
                let cutoff = format!("-{} days", retention_days());
                match conn.execute("DELETE FROM tasks WHERE deleted_at IS NOT NULL AND deleted_at < datetime('now', ?)", [cutoff]) {
                    Ok(n) if n > 0 => { tracing::info!(tasks = n, "trash purged"); crate::attachments::drain_trash(&conn); }
                    Ok(_) => {}
                    Err(e) => tracing::error!(error = %e, "trash purge error"),
                }
                // Notes trash (notes.rs), same retention.
                match crate::notes::purge_expired(&conn, retention_days()) {
                    Ok(n) if n > 0 => { tracing::info!(notes = n, "notes trash purged"); crate::attachments::drain_trash(&conn); }
                    Ok(_) => {}
                    Err(e) => tracing::error!(error = %e, "notes trash purge error"),
                }
            }).await;
        }
    });
}
