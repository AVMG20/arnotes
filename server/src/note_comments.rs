//! Inline note comments (API in `docs/openapi.yml` → "Note comments").
//!
//! * A comment belongs to a note and usually to an **anchor**: the id of a `commentAnchor` mark
//!   (`<span data-comment-id>`) that wraps the commented text inside the note's TipTap JSON. The
//!   editor adds the mark (a normal content save) and posts the comment with the same id. People
//!   who can view but not edit a note still comment; their comments carry only the `quote`.
//!   The server never parses the document: a comment whose mark is gone shows as "orphaned".
//! * Access follows the note (notes.rs `access_as`): list + create = anyone who can view the live
//!   note (so private note → its author only; trashed notes and notes of archived projects are
//!   404). Edit body = the comment's author. Resolve / reopen = anyone who can edit the note, or
//!   the comment's author. Delete = the comment's author, the note's author, or a workspace Admin
//!   for non-private notes.
//! * Rows cascade with the note (purge / trash job / workspace deletion).
//! * Realtime: `note_comment` `{note_id, comment}` / `{note_id, id, deleted: true}`, addressed to
//!   the note's audience exactly like `note` events.
use axum::{
    extract::{Path, State},
    http::{HeaderMap, StatusCode},
    Json,
};
use regex::Regex;
use rusqlite::{params, Connection, OptionalExtension};
use serde::{Deserialize, Serialize};
use serde_json::json;
use std::sync::LazyLock;

use crate::{active_group, bad_request, not_found, notes, security, ApiError, ApiResult, AppState};

const MAX_BODY: usize = 5_000;
const MAX_QUOTE: usize = 500;
/// Per note, a sanity cap (the per-member write rate limit applies as well).
const MAX_PER_NOTE: i64 = 2_000;
const EVENT: &str = "note_comment";

/// Same rule as the editor mark (`src/lib/editor/comments.ts`).
static ANCHOR_RE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^[A-Za-z0-9_-]{6,40}$").expect("anchor regex"));

pub fn init_schema(db: &Connection) -> rusqlite::Result<()> {
    db.execute_batch(
        r#"
        CREATE TABLE IF NOT EXISTS note_comments (
          id INTEGER PRIMARY KEY,
          note_id INTEGER NOT NULL REFERENCES notes(id) ON DELETE CASCADE,
          author_id INTEGER REFERENCES members(id) ON DELETE SET NULL,
          anchor TEXT,
          quote TEXT NOT NULL DEFAULT '',
          body TEXT NOT NULL,
          resolved_at TEXT,
          resolved_by INTEGER REFERENCES members(id) ON DELETE SET NULL,
          created_at TEXT NOT NULL DEFAULT (datetime('now')),
          updated_at TEXT NOT NULL DEFAULT (datetime('now'))
        );
        CREATE INDEX IF NOT EXISTS idx_note_comments_note ON note_comments(note_id, id);
        "#,
    )
}

#[derive(Debug, Serialize)]
pub struct NoteComment {
    pub id: i64,
    pub note_id: i64,
    pub author_id: Option<i64>,
    pub anchor: Option<String>,
    pub quote: String,
    pub body: String,
    pub resolved_at: Option<String>,
    pub resolved_by: Option<i64>,
    pub created_at: String,
    pub updated_at: String,
}

const COLS: &str = "id,note_id,author_id,anchor,quote,body,resolved_at,resolved_by,created_at,updated_at";

fn row(r: &rusqlite::Row) -> rusqlite::Result<NoteComment> {
    Ok(NoteComment {
        id: r.get(0)?, note_id: r.get(1)?, author_id: r.get(2)?, anchor: r.get(3)?, quote: r.get(4)?, body: r.get(5)?,
        resolved_at: r.get(6)?, resolved_by: r.get(7)?, created_at: r.get(8)?, updated_at: r.get(9)?,
    })
}

fn get_comment(db: &Connection, id: i64) -> Result<NoteComment, ApiError> {
    db.query_row(&format!("SELECT {COLS} FROM note_comments WHERE id=?"), [id], row).optional()?.ok_or_else(not_found)
}

/// The caller: member id, active group, workspace role.
struct Caller { id: i64, group_id: i64, role: String }

fn caller(state: &AppState, headers: &HeaderMap) -> Result<Caller, ApiError> {
    let (member, group_id, role) = active_group(state, headers)?;
    Ok(Caller { id: member.id, group_id, role })
}

impl Caller {
    fn note(&self, db: &Connection, note_id: i64) -> Result<notes::NoteAccess, ApiError> {
        notes::access_as(db, self.id, self.group_id, &self.role, note_id)
    }
}

fn clean_body(body: &str) -> Result<String, ApiError> {
    let body = body.trim();
    if body.is_empty() { return Err(bad_request("Write a comment first")); }
    security::clean_text(body, "Comment", MAX_BODY)?;
    Ok(body.to_string())
}

/// Selected text as shown on the card: control characters become spaces, whitespace collapsed,
/// at most 500 characters (it is derived from the document, so longer input is cut, not refused).
fn clean_quote(quote: &str) -> String {
    let spaced: String = quote.chars().map(|c| if c.is_control() { ' ' } else { c }).collect();
    spaced.split_whitespace().collect::<Vec<_>>().join(" ").chars().take(MAX_QUOTE).collect()
}

fn clean_anchor(anchor: Option<&str>) -> Result<Option<String>, ApiError> {
    match anchor.map(str::trim).filter(|a| !a.is_empty()) {
        None => Ok(None),
        Some(a) if ANCHOR_RE.is_match(a) => Ok(Some(a.to_string())),
        Some(_) => Err(bad_request("Invalid comment anchor")),
    }
}

fn forbidden(message: &str) -> ApiError { ApiError(StatusCode::FORBIDDEN, message.into()) }

/// `GET /notes/{id}/comments` → NoteComment[] (oldest first).
pub async fn list(State(state): State<AppState>, headers: HeaderMap, Path(note_id): Path<i64>) -> ApiResult<Vec<NoteComment>> {
    let c = caller(&state, &headers)?;
    state.read(move |db| {
        c.note(db, note_id)?;
        Ok(Json(list_for(db, note_id)?))
    }).await
}

#[derive(Deserialize)]
pub struct CreateInput {
    #[serde(default)] pub anchor: Option<String>,
    #[serde(default)] pub quote: Option<String>,
    pub body: String,
}

/// `POST /notes/{id}/comments {anchor?, quote?, body}` → NoteComment.
pub async fn create(State(state): State<AppState>, headers: HeaderMap, Path(note_id): Path<i64>, Json(input): Json<CreateInput>) -> ApiResult<NoteComment> {
    let (member, group_id, role) = active_group(&state, &headers)?;
    create_as(&state, member.id, group_id, role, note_id, input).await.map(Json)
}

/// `create` for an already authenticated member (also used by the MCP tools, mcp/tools.rs).
pub async fn create_as(state: &AppState, member_id: i64, group_id: i64, role: String, note_id: i64, input: CreateInput) -> Result<NoteComment, ApiError> {
    let c = Caller { id: member_id, group_id, role };
    let body = clean_body(&input.body)?;
    let quote = clean_quote(input.quote.as_deref().unwrap_or_default());
    let anchor = clean_anchor(input.anchor.as_deref())?;
    let st = state.clone();
    state.write_tx(move |db| {
        let note = c.note(db, note_id)?;
        let count: i64 = db.query_row("SELECT COUNT(*) FROM note_comments WHERE note_id=?", [note_id], |r| r.get(0))?;
        if count >= MAX_PER_NOTE { return Err(bad_request("This note has too many comments")); }
        if let Some(a) = &anchor {
            let taken: bool = db.query_row("SELECT EXISTS(SELECT 1 FROM note_comments WHERE note_id=? AND anchor=?)", params![note_id, a], |r| r.get(0))?;
            if taken { return Err(ApiError(StatusCode::CONFLICT, "This anchor already has a comment".into())); }
        }
        db.execute("INSERT INTO note_comments(note_id,author_id,anchor,quote,body) VALUES(?,?,?,?,?)", params![note_id, c.id, anchor, quote, body])?;
        let comment = get_comment(db, db.last_insert_rowid())?;
        note.emit(&st, EVENT, c.id, json!({ "note_id": note_id, "comment": comment }));
        Ok(comment)
    }).await
}

#[derive(Deserialize)]
pub struct PatchInput {
    #[serde(default)] pub body: Option<String>,
    #[serde(default)] pub resolved: Option<bool>,
}

/// `PATCH /note-comments/{id} {body?, resolved?}` → NoteComment.
pub async fn patch(State(state): State<AppState>, headers: HeaderMap, Path(id): Path<i64>, Json(input): Json<PatchInput>) -> ApiResult<NoteComment> {
    let (member, group_id, role) = active_group(&state, &headers)?;
    patch_as(&state, member.id, group_id, role, id, input).await.map(Json)
}

/// `patch` for an already authenticated member (also used by the MCP tools, mcp/tools.rs).
pub async fn patch_as(state: &AppState, member_id: i64, group_id: i64, role: String, id: i64, input: PatchInput) -> Result<NoteComment, ApiError> {
    let c = Caller { id: member_id, group_id, role };
    let body = input.body.as_deref().map(clean_body).transpose()?;
    let st = state.clone();
    state.write_tx(move |db| {
        let cur = get_comment(db, id)?;
        let note = c.note(db, cur.note_id)?;
        let own = cur.author_id == Some(c.id);
        let mut changed = false;
        if let Some(body) = body.filter(|b| *b != cur.body) {
            if !own { return Err(forbidden("Only the author can edit a comment")); }
            db.execute("UPDATE note_comments SET body=? WHERE id=?", params![body, id])?;
            changed = true;
        }
        if let Some(resolved) = input.resolved.filter(|r| *r != cur.resolved_at.is_some()) {
            if !(own || note.can_edit) { return Err(forbidden("Only people who can edit the note can resolve comments")); }
            if resolved {
                db.execute("UPDATE note_comments SET resolved_at=datetime('now'), resolved_by=? WHERE id=?", params![c.id, id])?;
            } else {
                db.execute("UPDATE note_comments SET resolved_at=NULL, resolved_by=NULL WHERE id=?", [id])?;
            }
            changed = true;
        }
        if !changed { return Ok(cur); }
        db.execute("UPDATE note_comments SET updated_at=datetime('now') WHERE id=?", [id])?;
        let comment = get_comment(db, id)?;
        note.emit(&st, EVENT, c.id, json!({ "note_id": comment.note_id, "comment": comment }));
        Ok(comment)
    }).await
}

/// Comments of a note, oldest first. The caller checks access to the note.
pub fn list_for(db: &Connection, note_id: i64) -> Result<Vec<NoteComment>, ApiError> {
    Ok(db.prepare(&format!("SELECT {COLS} FROM note_comments WHERE note_id=? ORDER BY id"))?
        .query_map([note_id], row)?.collect::<rusqlite::Result<Vec<_>>>()?)
}

/// The note a comment belongs to (None for an unknown comment). The caller checks access to the note.
pub fn note_of(db: &Connection, id: i64) -> Result<Option<i64>, ApiError> {
    Ok(db.query_row("SELECT note_id FROM note_comments WHERE id=?", [id], |r| r.get(0)).optional()?)
}

/// `DELETE /note-comments/{id}` → 204.
pub async fn delete(State(state): State<AppState>, headers: HeaderMap, Path(id): Path<i64>) -> Result<StatusCode, ApiError> {
    let c = caller(&state, &headers)?;
    state.clone().write_tx(move |db| {
        let cur = get_comment(db, id)?;
        let note = c.note(db, cur.note_id)?;
        let allowed = cur.author_id == Some(c.id) || note.author_id == Some(c.id) || (c.role == "Admin" && !note.private);
        if !allowed { return Err(forbidden("Only the comment's author, the note's author or an Admin can delete it")); }
        db.execute("DELETE FROM note_comments WHERE id=?", [id])?;
        note.emit(&state, EVENT, c.id, json!({ "note_id": cur.note_id, "id": id, "deleted": true }));
        Ok(StatusCode::NO_CONTENT)
    }).await
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cleans_quotes_and_anchors() {
        assert_eq!(clean_quote("  two\n\tlines \u{7} here "), "two lines here");
        assert_eq!(clean_quote(&"x".repeat(900)).chars().count(), 500);
        assert_eq!(clean_anchor(Some("c_ab-12")).unwrap().as_deref(), Some("c_ab-12"));
        assert_eq!(clean_anchor(Some("  ")).unwrap(), None);
        assert_eq!(clean_anchor(None).unwrap(), None);
        assert!(clean_anchor(Some("short")).is_err());
        assert!(clean_anchor(Some("has space!")).is_err());
        assert!(clean_anchor(Some(&"a".repeat(41))).is_err());
        assert!(clean_body("   ").is_err());
        assert!(clean_body(&"y".repeat(5001)).is_err());
        assert_eq!(clean_body("  ok \n").unwrap(), "ok");
    }
}
