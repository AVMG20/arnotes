// Task watchers (subscribers). `task_watchers.subscribed`: 1 = watching, 0 = explicitly
// unsubscribed (kept so the implicit rules below don't silently re-add them).
// Auto-subscribe (inbox.rs calls `auto_subscribe`): the creator on create, the assignee when
// assigned, commenters, and people mentioned in a comment or description — a new involvement
// re-subscribes someone who unsubscribed earlier (GitHub-style). Only members with access to the
// task's project are subscribed. `commented` / `status_changed` notifications go to the watchers.
use axum::{extract::{Path, State}, http::HeaderMap, Json};
use rusqlite::{params, Connection};
use serde::Serialize;
use std::collections::HashSet;

use crate::{access::{self, ProjectRole}, active_group, tasks::Task, ApiResult, AppState};

pub fn init_schema(db: &Connection) -> rusqlite::Result<()> {
    let existed: bool = db.query_row("SELECT EXISTS(SELECT 1 FROM sqlite_master WHERE type='table' AND name='task_watchers')", [], |r| r.get(0))?;
    db.execute_batch(
        "CREATE TABLE IF NOT EXISTS task_watchers (
           task_id INTEGER NOT NULL REFERENCES tasks(id) ON DELETE CASCADE,
           member_id INTEGER NOT NULL REFERENCES members(id) ON DELETE CASCADE,
           subscribed INTEGER NOT NULL DEFAULT 1,
           created_at TEXT NOT NULL DEFAULT (datetime('now')),
           PRIMARY KEY(task_id, member_id)
         );
         CREATE INDEX IF NOT EXISTS idx_task_watchers_member ON task_watchers(member_id);",
    )?;
    if !existed {
        // Upgrade: the old implicit subscribers (creator, assignee, commenters) become watchers.
        db.execute_batch(
            "INSERT OR IGNORE INTO task_watchers(task_id,member_id) SELECT id,created_by FROM tasks WHERE created_by IS NOT NULL;
             INSERT OR IGNORE INTO task_watchers(task_id,member_id) SELECT id,assignee_id FROM tasks WHERE assignee_id IS NOT NULL;
             INSERT OR IGNORE INTO task_watchers(task_id,member_id) SELECT DISTINCT task_id,member_id FROM comments WHERE member_id IS NOT NULL;",
        )?;
    }
    Ok(())
}

/// Members currently watching a task.
pub fn watcher_ids(db: &Connection, task_id: i64) -> rusqlite::Result<Vec<i64>> {
    db.prepare("SELECT member_id FROM task_watchers WHERE task_id=? AND subscribed=1 ORDER BY created_at,member_id")?
        .query_map([task_id], |r| r.get(0))?.collect()
}

/// Members who explicitly unsubscribed from a task.
pub fn unsubscribed_ids(db: &Connection, task_id: i64) -> rusqlite::Result<HashSet<i64>> {
    db.prepare("SELECT member_id FROM task_watchers WHERE task_id=? AND subscribed=0")?
        .query_map([task_id], |r| r.get(0))?.collect()
}

fn set(db: &Connection, task_id: i64, member_id: i64, subscribed: bool) -> rusqlite::Result<bool> {
    let changed = db.execute(
        "INSERT INTO task_watchers(task_id,member_id,subscribed) VALUES(?1,?2,?3)
         ON CONFLICT(task_id,member_id) DO UPDATE SET subscribed=excluded.subscribed WHERE subscribed<>excluded.subscribed",
        params![task_id, member_id, subscribed as i64],
    )?;
    Ok(changed > 0)
}

fn emit(state: &AppState, db: &Connection, group_id: i64, task: &Task, actor_id: i64) {
    let ids = watcher_ids(db, task.id).unwrap_or_default();
    state.emit(serde_json::json!({"type":"watchers_changed","group_id":group_id,"project_id":task.project_id,"task_id":task.id,"member_ids":ids,"actor_id":actor_id}));
}

/// Subscribes `members` (skipping `None`, people without project access and current watchers).
/// Emits one `watchers_changed` when anything changed. Never fails the request.
pub fn auto_subscribe(state: &AppState, db: &Connection, group_id: i64, task: &Task, actor_id: i64, members: impl IntoIterator<Item = Option<i64>>) {
    let mut changed = false;
    let mut seen = HashSet::new();
    for id in members.into_iter().flatten() {
        if !seen.insert(id) { continue; }
        if !access::member_has_project_access(db, id, group_id, task.project_id).unwrap_or(false) { continue; }
        match set(db, task.id, id, true) { Ok(c) => changed |= c, Err(e) => tracing::error!(error = %e, "watchers error") }
    }
    if changed { emit(state, db, group_id, task, actor_id); }
}

#[derive(Serialize)]
pub struct WatchersOutput { member_ids: Vec<i64> }

/// `GET /tasks/{id}/watchers` → `{member_ids}` (project viewer+)
pub async fn list(State(state): State<AppState>, headers: HeaderMap, Path(task_id): Path<i64>) -> ApiResult<WatchersOutput> {
    let (member, group_id, role) = active_group(&state, &headers)?;
    state.read(move |db| {
        access::require_task(db, member.id, group_id, &role, task_id, ProjectRole::Viewer)?;
        Ok(Json(WatchersOutput { member_ids: watcher_ids(db, task_id)? }))
    }).await
}

/// Yourself: project viewer+. Someone else: project editor+, and they need project access.
async fn change(state: &AppState, headers: &HeaderMap, task_id: i64, target: i64, subscribed: bool) -> ApiResult<WatchersOutput> {
    let (member, group_id, role) = active_group(state, headers)?;
    let state = state.clone();
    state.clone().write_tx(move |db| {
        let min = if target == member.id { ProjectRole::Viewer } else { ProjectRole::Editor };
        let (task, _) = access::require_task(db, member.id, group_id, &role, task_id, min)?;
        // Both directions: never write a row for someone outside the project (or the workspace).
        if target != member.id { access::require_assignable(db, target, group_id, task.project_id, member.id)?; }
        if set(db, task_id, target, subscribed)? { emit(&state, db, group_id, &task, member.id); }
        Ok(Json(WatchersOutput { member_ids: watcher_ids(db, task_id)? }))
    }).await
}

/// `PUT /tasks/{id}/watchers/{member_id}` — subscribe.
pub async fn watch(State(state): State<AppState>, headers: HeaderMap, Path((task_id, member_id)): Path<(i64, i64)>) -> ApiResult<WatchersOutput> {
    change(&state, &headers, task_id, member_id, true).await
}
/// `DELETE /tasks/{id}/watchers/{member_id}` — unsubscribe (remembered: no auto re-subscribe
/// until a new involvement).
pub async fn unwatch(State(state): State<AppState>, headers: HeaderMap, Path((task_id, member_id)): Path<(i64, i64)>) -> ApiResult<WatchersOutput> {
    change(&state, &headers, task_id, member_id, false).await
}
