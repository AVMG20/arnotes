// Profile settings for the signed-in member: name, avatar colour, availability status
// (`active` | `away` | `busy` + short custom text + optional auto-clear time) and password change.
// Status columns live on `members` and are included in every `Member` JSON (workspace snapshot).
use argon2::{password_hash::{PasswordHash, PasswordVerifier}, Argon2};
use axum::{extract::State, http::{HeaderMap, StatusCode}, Json};
use rusqlite::{params, Connection, OptionalExtension};
use serde::Deserialize;
use std::time::Duration;

use crate::{bad_request, security, session_member, ApiError, ApiResult, AppState, Member};

pub const STATUSES: [&str; 3] = ["active", "away", "busy"];
const MAX_STATUS_TEXT: usize = 80;

pub fn init_schema(db: &Connection) -> rusqlite::Result<()> {
    let has = |col: &str| -> rusqlite::Result<bool> {
        db.prepare("SELECT name FROM pragma_table_info('members')")?
            .query_map([], |r| r.get::<_, String>(0))?
            .collect::<rusqlite::Result<Vec<_>>>()
            .map(|cols| cols.iter().any(|c| c == col))
    };
    if !has("status")? { db.execute("ALTER TABLE members ADD COLUMN status TEXT NOT NULL DEFAULT 'active'", [])?; }
    if !has("status_text")? { db.execute("ALTER TABLE members ADD COLUMN status_text TEXT NOT NULL DEFAULT ''", [])?; }
    if !has("status_until")? { db.execute("ALTER TABLE members ADD COLUMN status_until TEXT", [])?; }
    Ok(())
}

/// Clears statuses whose `status_until` passed, every minute, and tells their workspaces.
pub fn spawn_status_expiry(state: AppState) {
    tokio::spawn(async move {
        let mut tick = tokio::time::interval(Duration::from_secs(60));
        loop {
            tick.tick().await;
            let st = state.clone();
            let _ = state.write(move |db| {
                let expired: Vec<i64> = db.prepare("SELECT id FROM members WHERE status_until IS NOT NULL AND status_until<=datetime('now')")
                    .and_then(|mut s| s.query_map([], |r| r.get(0))?.collect()).unwrap_or_default();
                for id in expired {
                    if db.execute("UPDATE members SET status='active',status_text='',status_until=NULL WHERE id=?", [id]).is_ok() {
                        emit_member_changed(&st, db, id);
                    }
                }
                Ok(())
            }).await;
        }
    });
}

fn emit_member_changed(state: &AppState, db: &Connection, member_id: i64) {
    let groups: Vec<i64> = db.prepare("SELECT group_id FROM group_members WHERE member_id=?")
        .and_then(|mut s| s.query_map([member_id], |r| r.get(0))?.collect()).unwrap_or_default();
    for group_id in groups {
        state.emit(serde_json::json!({"type":"member_changed","group_id":group_id,"member_id":member_id,"actor_id":member_id}));
    }
}

/// The member with its role in the active workspace (falls back to the stored global role).
fn me_with_role(state: &AppState, headers: &HeaderMap) -> Result<Member, ApiError> {
    let member = session_member(state, headers)?;
    if let Ok((_, _, role)) = crate::active_group(state, headers) { return Ok(Member { role, ..member }); }
    Ok(member)
}

/// `GET /me` → Member
pub async fn get_me(State(state): State<AppState>, headers: HeaderMap) -> ApiResult<Member> {
    Ok(Json(me_with_role(&state, &headers)?))
}

#[derive(Deserialize)]
pub struct ProfileInput {
    #[serde(default)] name: Option<String>,
    #[serde(default)] color: Option<String>,
    #[serde(default)] status: Option<String>,
    #[serde(default)] status_text: Option<String>,
    /// `null` = never clears; otherwise any SQLite-parsable UTC datetime (ISO 8601 incl. `Z` is fine).
    #[serde(default, deserialize_with = "double_option")] status_until: Option<Option<String>>,
}
fn double_option<'de, D: serde::Deserializer<'de>>(d: D) -> Result<Option<Option<String>>, D::Error> {
    Option::<String>::deserialize(d).map(Some)
}

/// `PUT /me {name?, color?, status?, status_text?, status_until?}` — partial update → Member.
/// Setting `status:'active'` without text clears text and expiry.
pub async fn update_me(State(state): State<AppState>, headers: HeaderMap, Json(input): Json<ProfileInput>) -> ApiResult<Member> {
    let member = session_member(&state, &headers)?;
    let st = state.clone();
    state.write_tx(move |db| {
            if let Some(name) = &input.name {
                let name = security::clean_line(name, "Name", 1, 100)?;
                db.execute("UPDATE members SET name=? WHERE id=?", params![name, member.id])?;
            }
            if let Some(color) = &input.color {
                db.execute("UPDATE members SET color=? WHERE id=?", params![security::clean_color(color)?, member.id])?;
            }
            if let Some(status) = &input.status {
                if !STATUSES.contains(&status.as_str()) { return Err(bad_request("Status must be active, away or busy")); }
                db.execute("UPDATE members SET status=? WHERE id=?", params![status, member.id])?;
            }
            if let Some(text) = &input.status_text {
                let text = security::clean_line(text, "Status text", 0, MAX_STATUS_TEXT)?;
                db.execute("UPDATE members SET status_text=? WHERE id=?", params![text, member.id])?;
            }
            if let Some(until) = &input.status_until {
                let normalized: Option<String> = match until {
                    None => None,
                    Some(s) if s.len() <= 40 => {
                        let v: Option<String> = db.query_row("SELECT datetime(?)", [s], |r| r.get(0))?;
                        Some(v.ok_or_else(|| bad_request("Invalid status_until"))?)
                    }
                    Some(_) => return Err(bad_request("Invalid status_until")),
                };
                db.execute("UPDATE members SET status_until=? WHERE id=?", params![normalized, member.id])?;
            }
            emit_member_changed(&st, db, member.id);
        Ok(())
    }).await?;
    Ok(Json(me_with_role(&state, &headers)?))
}

#[derive(Deserialize)]
pub struct PasswordInput { current: String, new: String }

/// `PUT /me/password {current, new}` → 204. Verifies the current password, min 8 chars, signs
/// the member out of every *other* session and revokes all of their MCP tokens.
pub async fn change_password(State(state): State<AppState>, headers: HeaderMap, Json(input): Json<PasswordInput>) -> Result<StatusCode, ApiError> {
    let member = session_member(&state, &headers)?;
    security::check_password_change_rate(&state.db, member.id)?;
    security::check_password(&input.new)?;
    if input.current.len() > security::MAX_PASSWORD { return Err(bad_request("Current password is incorrect")); }
    let member_id = member.id;
    let hash: String = state.read(move |db| Ok(db.query_row("SELECT password_hash FROM members WHERE id=?", [member_id], |r| r.get(0)).optional()?.ok_or_else(crate::not_found)?)).await?;
    // Argon2 (verify + hash) runs on a blocking thread without holding the DB writer.
    let (current, new) = (input.current, input.new);
    let new_hash = tokio::task::spawn_blocking(move || {
        let parsed = PasswordHash::new(&hash).map_err(|_| bad_request("Current password is incorrect"))?;
        if Argon2::default().verify_password(current.as_bytes(), &parsed).is_err() {
            return Err(bad_request("Current password is incorrect"));
        }
        crate::password_hash(&new)
    }).await.map_err(|_| ApiError(StatusCode::INTERNAL_SERVER_ERROR, "Password hashing failed".into()))??;
    let token = security::cookie_token(&headers).map(str::to_string);
    state.write_tx(move |db| {
        db.execute("UPDATE members SET password_hash=? WHERE id=?", params![new_hash, member_id])?;
        // Sign out everywhere else; the current session stays valid. Personal MCP tokens are bearer
        // credentials just like a session cookie, so a stolen one must not survive the change either.
        security::revoke_member_sessions(db, member_id, token.as_deref())?;
        crate::mcp::tokens::revoke_all(db, member_id)?;
        Ok(())
    }).await?;
    Ok(StatusCode::NO_CONTENT)
}
