// Home "Pinned" (was "Today"; the routes keep their `/me/today` names): tasks a member pinned,
// private to them, until they unpin.
//
// `member_today(member_id, task_id, day, position)`, one row per (member, task). `day` is the
// member's *local* calendar day the task was pinned on, as sent by the client (the server never
// guesses time zones); the UI no longer expires pins by day. The workspace is implied by the task's
// project; reads re-check project access, so a pin on a task the member can no longer see is hidden
// (not deleted) and comes back with the access. Deleting the task or the account cascades; trashed
// tasks are hidden.
// Realtime: `today_changed` targeted at the member (their other tabs refetch), never broadcast.
use axum::{extract::{Path, State}, http::HeaderMap, Json};
use rusqlite::{params, Connection, OptionalExtension};
use serde::{Deserialize, Serialize};

use crate::{access, active_group, bad_request, ApiResult, AppState};

const MAX_IDS: usize = 200;

pub fn init_schema(db: &Connection) -> rusqlite::Result<()> {
    db.execute_batch(
        "CREATE TABLE IF NOT EXISTS member_today (
           member_id INTEGER NOT NULL REFERENCES members(id) ON DELETE CASCADE,
           task_id INTEGER NOT NULL REFERENCES tasks(id) ON DELETE CASCADE,
           day TEXT NOT NULL,
           position INTEGER NOT NULL DEFAULT 0,
           created_at TEXT NOT NULL DEFAULT (datetime('now')),
           PRIMARY KEY(member_id, task_id)
         );
         CREATE INDEX IF NOT EXISTS idx_member_today_task ON member_today(task_id);",
    )
}

#[derive(Serialize)]
pub struct TodayItem { task_id: i64, day: String, position: i64 }

#[derive(Serialize)]
pub struct TodayOutput { items: Vec<TodayItem> }

#[derive(Deserialize)]
pub struct DayInput { day: String }

#[derive(Deserialize)]
pub struct BulkInput { day: String, task_ids: Vec<i64> }

/// `YYYY-MM-DD` that SQLite agrees is a real date.
fn valid_day(db: &Connection, day: &str) -> rusqlite::Result<bool> {
    if day.len() != 10 { return Ok(false); }
    Ok(db.query_row("SELECT date(?1) IS ?1", [day], |r| r.get(0))?)
}

/// The member's pins in the active workspace on live tasks they can see, oldest day first.
fn list_for(db: &Connection, member_id: i64, group_id: i64, role: &str) -> rusqlite::Result<Vec<TodayItem>> {
    let visible = access::accessible_project_ids(db, member_id, group_id, role)?;
    let sql = format!(
        "SELECT x.task_id,x.day,x.position FROM member_today x JOIN tasks t ON t.id=x.task_id
         WHERE x.member_id=? AND t.deleted_at IS NULL AND t.project_id IN ({}) ORDER BY x.day, x.position, x.task_id",
        crate::db::id_list(visible.into_iter()));
    let rows = db.prepare(&sql)?.query_map([member_id], |r| Ok(TodayItem { task_id: r.get(0)?, day: r.get(1)?, position: r.get(2)? }))?.collect();
    rows
}

/// Upserts a pin: a new one goes to the end of the list, an existing one keeps its place and moves to `day`.
fn pin(db: &Connection, member_id: i64, task_id: i64, day: &str) -> rusqlite::Result<()> {
    db.execute(
        "INSERT INTO member_today(member_id,task_id,day,position)
         VALUES(?1,?2,?3,(SELECT COALESCE(MAX(position),0)+1 FROM member_today WHERE member_id=?1))
         ON CONFLICT(member_id,task_id) DO UPDATE SET day=excluded.day",
        params![member_id, task_id, day])?;
    Ok(())
}

fn emit(state: &AppState, group_id: i64, member_id: i64) {
    state.emit(serde_json::json!({"type":"today_changed","group_id":group_id,"target_member_id":member_id,"actor_id":member_id}));
}

/// `GET /me/today` → `{items: [{task_id, day, position}]}`
pub async fn list(State(state): State<AppState>, headers: HeaderMap) -> ApiResult<TodayOutput> {
    let (member, group_id, role) = active_group(&state, &headers)?;
    let items = state.read(move |db| Ok(list_for(db, member.id, group_id, &role)?)).await?;
    Ok(Json(TodayOutput { items }))
}

/// `PUT /me/today/{task_id} {day}` → the member's list. 404 for tasks they can't see.
pub async fn put(State(state): State<AppState>, headers: HeaderMap, Path(task_id): Path<i64>, Json(input): Json<DayInput>) -> ApiResult<TodayOutput> {
    let (member, group_id, role) = active_group(&state, &headers)?;
    let st = state.clone();
    let items = state.write_tx(move |db| {
        if !valid_day(db, &input.day)? { return Err(bad_request("day must be YYYY-MM-DD")); }
        access::require_task(db, member.id, group_id, &role, task_id, access::ProjectRole::Viewer)?;
        pin(db, member.id, task_id, &input.day)?;
        emit(&st, group_id, member.id);
        Ok(list_for(db, member.id, group_id, &role)?)
    }).await?;
    Ok(Json(TodayOutput { items }))
}

/// `PUT /me/today {day, task_ids}` (carry over): pins / moves every given task to `day` (max 200).
/// Tasks the member can't see are skipped.
pub async fn put_many(State(state): State<AppState>, headers: HeaderMap, Json(input): Json<BulkInput>) -> ApiResult<TodayOutput> {
    let (member, group_id, role) = active_group(&state, &headers)?;
    if input.task_ids.len() > MAX_IDS { return Err(bad_request("Too many tasks")); }
    let st = state.clone();
    let items = state.write_tx(move |db| {
        if !valid_day(db, &input.day)? { return Err(bad_request("day must be YYYY-MM-DD")); }
        for id in &input.task_ids {
            if access::require_task(db, member.id, group_id, &role, *id, access::ProjectRole::Viewer).is_ok() { pin(db, member.id, *id, &input.day)?; }
        }
        emit(&st, group_id, member.id);
        Ok(list_for(db, member.id, group_id, &role)?)
    }).await?;
    Ok(Json(TodayOutput { items }))
}

/// `DELETE /me/today/{task_id}` → the member's list (removing a pin that isn't there is a no-op).
pub async fn delete(State(state): State<AppState>, headers: HeaderMap, Path(task_id): Path<i64>) -> ApiResult<TodayOutput> {
    let (member, group_id, role) = active_group(&state, &headers)?;
    let st = state.clone();
    let items = state.write_tx(move |db| {
        // Only pins in this workspace: the task id must belong to it.
        let here: Option<i64> = db.query_row("SELECT t.id FROM tasks t JOIN projects p ON p.id=t.project_id WHERE t.id=? AND p.group_id=?",
            params![task_id, group_id], |r| r.get(0)).optional()?;
        if here.is_some() && db.execute("DELETE FROM member_today WHERE member_id=? AND task_id=?", params![member.id, task_id])? > 0 {
            emit(&st, group_id, member.id);
        }
        Ok(list_for(db, member.id, group_id, &role)?)
    }).await?;
    Ok(Json(TodayOutput { items }))
}
