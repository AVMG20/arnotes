// Personal scratchpad (Home → Notes card): one TipTap JSON document per member *and* workspace,
// private to its owner (Clients too: it is only their own text). No realtime event: other tabs
// load it when Home opens.
use axum::{extract::State, http::HeaderMap, Json};
use rusqlite::{params, Connection, OptionalExtension};
use serde::{Deserialize, Serialize};

use crate::{active_group, bad_request, ApiResult, AppState};

/// Stored content cap (bytes of the JSON document).
pub const MAX_BYTES: usize = 100 * 1024;

pub fn init_schema(db: &Connection) -> rusqlite::Result<()> {
    db.execute_batch(
        "CREATE TABLE IF NOT EXISTS member_scratchpads(
           member_id INTEGER NOT NULL REFERENCES members(id) ON DELETE CASCADE,
           group_id INTEGER NOT NULL REFERENCES groups(id) ON DELETE CASCADE,
           content TEXT NOT NULL DEFAULT '',
           updated_at TEXT,
           PRIMARY KEY(member_id, group_id)
         );",
    )
}

#[derive(Serialize)]
pub struct ScratchpadOutput { content: String, updated_at: Option<String> }

#[derive(Deserialize)]
pub struct ScratchpadInput { content: String }

/// `GET /me/scratchpad` → `{content, updated_at}` for the active workspace (empty when never saved).
pub async fn get(State(state): State<AppState>, headers: HeaderMap) -> ApiResult<ScratchpadOutput> {
    let (member, group_id, _) = active_group(&state, &headers)?;
    let out = state.read(move |db| {
        let row = db.query_row("SELECT content, updated_at FROM member_scratchpads WHERE member_id=? AND group_id=?",
            params![member.id, group_id], |r| Ok(ScratchpadOutput { content: r.get(0)?, updated_at: r.get(1)? })).optional()?;
        Ok(row.unwrap_or(ScratchpadOutput { content: String::new(), updated_at: None }))
    }).await?;
    Ok(Json(out))
}

/// `PUT /me/scratchpad {content}` → the saved `{content, updated_at}`; over 100 KB → 400.
pub async fn put(State(state): State<AppState>, headers: HeaderMap, Json(input): Json<ScratchpadInput>) -> ApiResult<ScratchpadOutput> {
    let (member, group_id, _) = active_group(&state, &headers)?;
    if input.content.len() > MAX_BYTES { return Err(bad_request("The scratchpad is too long (max 100 KB)")); }
    let out = state.write_tx(move |db| {
        let updated_at: String = db.query_row(
            "INSERT INTO member_scratchpads(member_id, group_id, content, updated_at) VALUES(?,?,?,datetime('now'))
             ON CONFLICT(member_id, group_id) DO UPDATE SET content=excluded.content, updated_at=excluded.updated_at
             RETURNING updated_at",
            params![member.id, group_id, input.content], |r| r.get(0))?;
        Ok(ScratchpadOutput { content: input.content, updated_at: Some(updated_at) })
    }).await?;
    Ok(Json(out))
}
