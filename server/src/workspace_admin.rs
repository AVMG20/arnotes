// Workspace administration beyond CRUD: pending invites (list / revoke), leaving a workspace and
// deleting one. Workspace roles are only Admin / Member / Client (no separate "owner"), so there is
// no ownership transfer: the last Admin simply cannot leave (promote someone else first, or delete).
use axum::{extract::{Path, State}, http::{HeaderMap, StatusCode}, Json};
use rusqlite::{params, Connection, OptionalExtension};
use serde::{Deserialize, Serialize};

use crate::{attachments, bad_request, forbidden, not_found, security, session_member, ApiError, ApiResult, AppState};

/// Idempotent schema step (every start, after `db::init`): `group_invites.created_at` (rows from
/// before it existed read as "expires_at minus the 7 day lifetime").
pub fn init_schema(db: &Connection) -> rusqlite::Result<()> {
    if !crate::db::has_column(db, "group_invites", "created_at")? {
        db.execute("ALTER TABLE group_invites ADD COLUMN created_at TEXT", [])?;
    }
    Ok(())
}

/// Refuses to leave a workspace without an Admin: errors when `member_id` is the only Admin left.
/// Used by role changes (demotion) and by every way a member stops belonging (leave / removal).
pub(crate) fn ensure_admin_remains(db: &Connection, group_id: i64, member_id: i64) -> Result<(), ApiError> {
    let current: Option<String> = db.query_row("SELECT role FROM group_members WHERE group_id=? AND member_id=?", params![group_id, member_id], |r| r.get(0)).optional()?;
    if current.as_deref() == Some("Admin") {
        let admins: i64 = db.query_row("SELECT COUNT(*) FROM group_members WHERE group_id=? AND role='Admin'", [group_id], |r| r.get(0))?;
        if admins <= 1 { return Err(bad_request("A workspace needs at least one Admin")); }
    }
    Ok(())
}

/// Removes `member_id` from the workspace (404 when they are not a member): workspace + project
/// access, their personal inbox rows and API keys for it (and the agent, for agents), and any of their sessions that had it
/// active are switched to another workspace of theirs (or none). Never removes the last Admin.
/// Call inside a transaction.
pub(crate) fn remove_member(db: &Connection, group_id: i64, member_id: i64) -> Result<(), ApiError> {
    ensure_admin_remains(db, group_id, member_id)?;
    if db.execute("DELETE FROM group_members WHERE group_id=? AND member_id=?", params![group_id, member_id])? == 0 { return Err(not_found()); }
    crate::access::revoke_all(db, group_id, member_id)?; // leaving the workspace also drops all project access
    db.execute("DELETE FROM notifications WHERE group_id=? AND member_id=?", params![group_id, member_id])?;
    db.execute("UPDATE mcp_tokens SET revoked_at=datetime('now') WHERE group_id=? AND member_id=? AND revoked_at IS NULL", params![group_id, member_id])?;
    db.execute("DELETE FROM agents WHERE group_id=? AND member_id=?", params![group_id, member_id])?; // a removed agent is gone for good
    db.execute(
        "UPDATE sessions SET group_id=(SELECT MIN(group_id) FROM group_members WHERE member_id=sessions.member_id) WHERE member_id=?1 AND group_id=?2",
        params![member_id, group_id])?;
    Ok(())
}

/// The active workspace of the caller's current session (after a switch), if any.
fn active_of(db: &Connection, headers: &HeaderMap) -> Result<Option<i64>, ApiError> {
    let token = security::cookie_token(headers).ok_or_else(crate::unauthorized)?;
    Ok(security::peek_session(db, token)?.and_then(|(s, _)| s.group_id))
}

// --- Pending invites -------------------------------------------------------------------------

#[derive(Serialize)]
pub struct PendingInvite { id: i64, email: Option<String>, created_at: String, expires_at: String, created_by: Option<i64>, created_by_name: Option<String> }

fn admin_of(db: &Connection, group_id: i64, member_id: i64) -> Result<(), ApiError> {
    let role: Option<String> = db.query_row("SELECT role FROM group_members WHERE group_id=? AND member_id=?", params![group_id, member_id], |r| r.get(0)).optional()?;
    if role.as_deref() == Some("Admin") { Ok(()) } else { Err(forbidden()) }
}

/// `GET /groups/{id}/invites` — Admins. Unused, unexpired invites (newest first). The link cannot
/// be shown again: invite tokens are stored hashed.
pub async fn list_invites(State(state): State<AppState>, headers: HeaderMap, Path(id): Path<i64>) -> ApiResult<Vec<PendingInvite>> {
    let member = session_member(&state, &headers)?;
    state.read(move |db| {
        admin_of(db, id, member.id)?;
        let rows = db.prepare(
            "SELECT i.id,i.email,COALESCE(i.created_at,datetime(i.expires_at,'-7 days')),i.expires_at,i.created_by,m.name FROM group_invites i LEFT JOIN members m ON m.id=i.created_by
             WHERE i.group_id=? AND i.used_at IS NULL AND i.expires_at>datetime('now') ORDER BY i.id DESC")?
            .query_map([id], |r| Ok(PendingInvite { id: r.get(0)?, email: r.get(1)?, created_at: r.get(2)?, expires_at: r.get(3)?, created_by: r.get(4)?, created_by_name: r.get(5)? }))?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        Ok(Json(rows))
    }).await
}

/// `DELETE /groups/{id}/invites/{invite_id}` — Admins. Deletes the invite, so its link stops working.
pub async fn revoke_invite(State(state): State<AppState>, headers: HeaderMap, Path((id, invite_id)): Path<(i64, i64)>) -> Result<StatusCode, ApiError> {
    let member = session_member(&state, &headers)?;
    state.write_tx(move |db| {
        admin_of(db, id, member.id)?;
        if db.execute("DELETE FROM group_invites WHERE id=? AND group_id=? AND used_at IS NULL", params![invite_id, id])? == 0 { return Err(not_found()); }
        Ok(StatusCode::NO_CONTENT)
    }).await
}

// --- Leave / delete --------------------------------------------------------------------------

#[derive(Serialize)]
pub struct ActiveOutput { active_group_id: Option<i64> }

/// `POST /groups/{id}/leave` — any member except the last Admin. Drops workspace + project
/// membership; the caller's session moves to another workspace of theirs (or none).
pub async fn leave(State(state): State<AppState>, headers: HeaderMap, Path(id): Path<i64>) -> ApiResult<ActiveOutput> {
    let member = session_member(&state, &headers)?;
    state.clone().write_tx(move |db| {
        remove_member(db, id, member.id)?;
        state.emit(serde_json::json!({"type":"member_changed","group_id":id,"actor_id":member.id}));
        Ok(Json(ActiveOutput { active_group_id: active_of(db, &headers)? }))
    }).await
}

#[derive(Deserialize)]
pub struct DeleteGroupInput { name: String }

/// `DELETE /groups/{id} {name}` — Admins; `name` must equal the workspace name exactly. Everything
/// in the workspace goes in one transaction (see `delete_everything`); attachment files are
/// removed after the commit. Members whose active workspace it was switch to another (or none).
pub async fn delete_group(State(state): State<AppState>, headers: HeaderMap, Path(id): Path<i64>, Json(input): Json<DeleteGroupInput>) -> ApiResult<ActiveOutput> {
    let member = session_member(&state, &headers)?;
    let out = state.write_tx({
        let headers = headers.clone();
        move |db| {
            admin_of(db, id, member.id)?;
            let name: String = db.query_row("SELECT name FROM groups WHERE id=?", [id], |r| r.get(0)).optional()?.ok_or_else(not_found)?;
            if input.name != name { return Err(bad_request("Type the exact workspace name to delete it")); }
            delete_everything(db, id)?;
            Ok(ActiveOutput { active_group_id: active_of(db, &headers)? })
        }
    }).await?;
    // Files of the removed attachments (the `attachments_trash` / `note_attachments_trash` triggers
    // queued their keys inside the transaction): best effort, failures are logged and retried by
    // the periodic sweeper.
    let files = state.db.clone();
    let _ = tokio::task::spawn_blocking(move || attachments::drain_trash(&files)).await;
    state.emit(serde_json::json!({"type":"group_deleted","group_id":id,"actor_id":member.id}));
    tracing::info!(group_id = id, actor = member.id, "workspace deleted");
    Ok(Json(out))
}

/// Removes every row that belongs to the workspace. With `PRAGMA foreign_keys=ON` (every connection,
/// `security::configure_connection`) `DELETE FROM groups` cascades through: group_members,
/// group_invites, labels (→ task_labels), group_ai_settings, mcp_tokens (scopes are a JSON column),
/// notifications, notes (→ note_comments, note_attachments; `notes_fts` by trigger) and projects
/// (→ fields → task_field_values, project_members, project_states, cycles, saved_views,
/// task_templates, tasks → subtasks, task_labels, task_updates,
/// comments → comment_reactions, attachments, task_watchers, task_relations). Tasks and notes are
/// deleted explicitly first so the bulk work is not spread over SET NULL updates (tasks.state_id /
/// cycle_id, notes.project_id). Sessions pointing at the workspace are moved to another workspace of
/// the member (they would only be nulled by the FK otherwise).
fn delete_everything(db: &Connection, id: i64) -> Result<(), ApiError> {
    db.execute(
        "UPDATE sessions SET group_id=(SELECT MIN(gm.group_id) FROM group_members gm WHERE gm.member_id=sessions.member_id AND gm.group_id<>?1) WHERE group_id=?1",
        [id])?;
    db.execute("DELETE FROM tasks WHERE project_id IN (SELECT id FROM projects WHERE group_id=?)", [id])?;
    db.execute("DELETE FROM notes WHERE group_id=?", [id])?;
    // Explicit: databases migrated from the pre-groups schema have `projects.group_id` without
    // ON DELETE CASCADE (db.rs legacy ALTER), so the group delete below would hit the FK.
    db.execute("DELETE FROM projects WHERE group_id=?", [id])?;
    if db.execute("DELETE FROM groups WHERE id=?", [id])? == 0 { return Err(not_found()); }
    Ok(())
}
