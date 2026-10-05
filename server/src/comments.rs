// Task comments: create (optionally as a one-level reply), edit own comment, delete, emoji
// reactions. Every change emits a `comment` websocket event carrying the full updated comment
// (or `comment_id` + `deleted:true`), so clients upsert by id.
// Private comments (`private`, employees only): workspace Clients never get them — not in the
// activity list, websocket events, inbox, search or MCP. Replies inherit their thread's flag.
use axum::{extract::{Path, State}, http::{HeaderMap, StatusCode}, Json};
use rusqlite::{params, Connection, OptionalExtension};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

use crate::{access::{self, ProjectRole}, active_group, bad_request, not_found, ApiError, ApiResult, AppState};

const MAX_COMMENT: usize = 65_536;
const MAX_REACTION_KINDS: i64 = 20;

pub fn init_schema(db: &Connection) -> rusqlite::Result<()> {
    if !crate::db::has_column(db, "comments", "parent_id")? {
        db.execute("ALTER TABLE comments ADD COLUMN parent_id INTEGER REFERENCES comments(id) ON DELETE CASCADE", [])?;
    }
    if !crate::db::has_column(db, "comments", "edited_at")? {
        db.execute("ALTER TABLE comments ADD COLUMN edited_at TEXT", [])?;
    }
    if !crate::db::has_column(db, "comments", "private")? {
        db.execute("ALTER TABLE comments ADD COLUMN private INTEGER NOT NULL DEFAULT 0", [])?;
    }
    // The single private-notes text per task was replaced by private comments (dropped, not migrated).
    db.execute("DROP TABLE IF EXISTS task_private_descriptions", [])?;
    db.execute_batch(
        "CREATE INDEX IF NOT EXISTS idx_comments_parent ON comments(parent_id);
         CREATE TABLE IF NOT EXISTS comment_reactions (
           comment_id INTEGER NOT NULL REFERENCES comments(id) ON DELETE CASCADE,
           member_id INTEGER NOT NULL REFERENCES members(id) ON DELETE CASCADE,
           emoji TEXT NOT NULL,
           created_at TEXT NOT NULL DEFAULT (datetime('now')),
           PRIMARY KEY(comment_id, member_id, emoji)
         );",
    )
}

#[derive(Debug, Serialize, Clone)]
pub struct Reaction { pub emoji: String, pub member_ids: Vec<i64> }

/// A comment as the API returns it (`kind` is always "comment", matching `ActivityItem`).
#[derive(Debug, Serialize, Clone)]
pub struct Comment {
    pub id: i64,
    pub task_id: i64,
    pub member_id: Option<i64>,
    pub content: String,
    pub kind: &'static str,
    pub created_at: String,
    /// Top-level comment this is a reply to (replies are one level deep).
    pub parent_id: Option<i64>,
    /// Set when the author edited the content.
    pub edited_at: Option<String>,
    /// Employees only: never shown to workspace Clients.
    pub private: bool,
    /// In order of first use.
    pub reactions: Vec<Reaction>,
}

const COMMENT_COLUMNS: &str = "id,task_id,member_id,content,created_at,parent_id,edited_at,private";
fn comment_row(r: &rusqlite::Row) -> rusqlite::Result<Comment> {
    Ok(Comment {
        id: r.get(0)?, task_id: r.get(1)?, member_id: r.get(2)?, content: r.get(3)?, kind: "comment",
        created_at: r.get(4)?, parent_id: r.get(5)?, edited_at: r.get(6)?, private: r.get(7)?, reactions: Vec::new(),
    })
}

fn reactions_for(db: &Connection, ids: &[i64]) -> rusqlite::Result<BTreeMap<i64, Vec<Reaction>>> {
    let mut out: BTreeMap<i64, Vec<Reaction>> = BTreeMap::new();
    if ids.is_empty() { return Ok(out); }
    let placeholders = vec!["?"; ids.len()].join(",");
    let mut stmt = db.prepare(&format!("SELECT comment_id,emoji,member_id FROM comment_reactions WHERE comment_id IN ({placeholders}) ORDER BY created_at,rowid"))?;
    for row in stmt.query_map(rusqlite::params_from_iter(ids), |r| Ok((r.get::<_, i64>(0)?, r.get::<_, String>(1)?, r.get::<_, i64>(2)?)))? {
        let (cid, emoji, mid) = row?;
        let list = out.entry(cid).or_default();
        match list.iter_mut().find(|x| x.emoji == emoji) {
            Some(x) => x.member_ids.push(mid),
            None => list.push(Reaction { emoji, member_ids: vec![mid] }),
        }
    }
    Ok(out)
}

/// Workspace roles that see private comments.
pub fn is_employee(role: &str) -> bool { role == "Admin" || role == "Member" }

/// All comments of a task the role may see (private ones for employees only), oldest first, with reactions.
pub fn list(db: &Connection, task_id: i64, role: &str) -> rusqlite::Result<Vec<Comment>> {
    let mut comments = db.prepare(&format!("SELECT {COMMENT_COLUMNS} FROM comments WHERE task_id=?1 AND (?2 OR private=0) ORDER BY id"))?
        .query_map(params![task_id, is_employee(role)], comment_row)?.collect::<rusqlite::Result<Vec<_>>>()?;
    let ids: Vec<i64> = comments.iter().map(|c| c.id).collect();
    let mut reactions = reactions_for(db, &ids)?;
    for c in &mut comments { c.reactions = reactions.remove(&c.id).unwrap_or_default(); }
    Ok(comments)
}

pub fn get(db: &Connection, id: i64) -> Result<Comment, ApiError> {
    let mut c = db.query_row(&format!("SELECT {COMMENT_COLUMNS} FROM comments WHERE id=?"), [id], comment_row).optional()?.ok_or_else(not_found)?;
    c.reactions = reactions_for(db, &[id])?.remove(&id).unwrap_or_default();
    Ok(c)
}

fn validate_content(content: &str) -> Result<&str, ApiError> {
    let content = content.trim();
    if content.is_empty() { return Err(bad_request("Comment cannot be empty")); }
    // Comments are TipTap JSON (rich text, mentions) or legacy plain text.
    if content.len() > MAX_COMMENT { return Err(bad_request("Comment is too long")); }
    Ok(content)
}

/// Loads a comment's task + project and checks the caller can see it (viewer+). 404 for comments
/// on tasks in the trash, and for private comments when the caller is a Client.
fn comment_access(db: &Connection, member_id: i64, group_id: i64, role: &str, id: i64) -> Result<(Comment, crate::tasks::Task, ProjectRole), ApiError> {
    let comment = get(db, id)?;
    if comment.private && !is_employee(role) { return Err(not_found()); }
    let (task, project_role) = access::require_task(db, member_id, group_id, role, comment.task_id, ProjectRole::Viewer)?;
    Ok((comment, task, project_role))
}

/// `audience: employees` keeps private comments' events away from Clients' sockets (realtime.rs).
fn emit_comment(state: &AppState, group_id: i64, project_id: i64, actor_id: i64, comment: &Comment) {
    state.emit(serde_json::json!({"type":"comment","group_id":group_id,"task_id":comment.task_id,"project_id":project_id,"comment":comment,"actor_id":actor_id,
        "audience": if comment.private { "employees" } else { "" }}));
}

#[derive(Deserialize)]
pub struct CreateInput { pub content: String, #[serde(default)] pub parent_id: Option<i64>, #[serde(default)] pub private: bool }

/// `POST /tasks/{id}/comments {content, parent_id?, private?}` (project viewer+; `private` employees
/// only). Replying to a reply attaches to that reply's top-level comment (one level of threading);
/// a reply is private exactly when its thread is.
pub async fn create(State(state): State<AppState>, headers: HeaderMap, Path(task_id): Path<i64>, Json(input): Json<CreateInput>) -> ApiResult<Comment> {
    let (member, group_id, role) = active_group(&state, &headers)?;
    create_as(&state, member.id, group_id, role, task_id, input).await.map(Json)
}

/// `create` for an already authenticated member (also used by the MCP tools, mcp/tools.rs).
pub async fn create_as(state: &AppState, member_id: i64, group_id: i64, role: String, task_id: i64, input: CreateInput) -> Result<Comment, ApiError> {
    let state = state.clone();
    let content = validate_content(&input.content)?.to_string();
    if input.private && !is_employee(&role) { return Err(crate::forbidden()); }
    state.clone().write(move |db| {
        let (task, _) = access::require_task(&db, member_id, group_id, &role, task_id, ProjectRole::Viewer)?;
        let mut parent: Option<(i64, Option<i64>)> = None; // (top-level comment id, its author)
        let mut private = input.private;
        if let Some(pid) = input.parent_id {
            let p = get(&db, pid).ok().filter(|p| p.task_id == task_id && (!p.private || is_employee(&role)))
                .ok_or_else(|| bad_request("The comment you replied to no longer exists"))?;
            let top = match p.parent_id { Some(top) => get(&db, top)?, None => p };
            private = top.private;
            parent = Some((top.id, top.member_id));
        }
        db.execute("INSERT INTO comments(task_id,member_id,content,parent_id,private) VALUES(?,?,?,?,?)", params![task_id, member_id, content, parent.map(|p| p.0), private])?;
        let comment = get(&db, db.last_insert_rowid())?;
        emit_comment(&state, group_id, task.project_id, member_id, &comment);
        crate::inbox::on_comment(&state, &db, group_id, member_id, &task, comment.id, &comment.content, parent.and_then(|p| p.1), comment.private);
        Ok(comment)
    }).await
}

#[derive(Deserialize)]
pub struct EditInput { pub content: String }

/// `PATCH /comments/{id} {content}` — only the author may edit. Sets `edited_at`.
pub async fn edit(State(state): State<AppState>, headers: HeaderMap, Path(id): Path<i64>, Json(input): Json<EditInput>) -> ApiResult<Comment> {
    let (member, group_id, role) = active_group(&state, &headers)?;
    let content = validate_content(&input.content)?.to_string();
    state.clone().write(move |db| {
        let (old, task, _) = comment_access(&db, member.id, group_id, &role, id)?;
        if old.member_id != Some(member.id) { return Err(ApiError(StatusCode::FORBIDDEN, "You can only edit your own comments".into())); }
        if old.content == content { return Ok(Json(old)); }
        db.execute("UPDATE comments SET content=?,edited_at=datetime('now') WHERE id=?", params![content, id])?;
        let comment = get(&db, id)?;
        emit_comment(&state, group_id, task.project_id, member.id, &comment);
        crate::inbox::on_comment_edited(&state, &db, group_id, member.id, &task, id, &old.content, &comment.content, comment.private);
        Ok(Json(comment))
    }).await
}

/// `DELETE /comments/{id}` — author, project admin or workspace Admin. Replies go with it.
pub async fn delete(State(state): State<AppState>, headers: HeaderMap, Path(id): Path<i64>) -> Result<StatusCode, ApiError> {
    let (actor, group_id, role) = active_group(&state, &headers)?;
    state.clone().write(move |db| {
        let (comment, task, project_role) = comment_access(&db, actor.id, group_id, &role, id)?;
        // Author, workspace Admin (implicit project admin) or project admin.
        if comment.member_id != Some(actor.id) && project_role != ProjectRole::Admin { return Err(crate::forbidden()); }
        let replies: Vec<i64> = db.prepare("SELECT id FROM comments WHERE parent_id=?")?.query_map([id], |r| r.get(0))?.collect::<rusqlite::Result<_>>()?;
        for rid in &replies { crate::inbox::on_comment_deleted(&db, *rid); }
        db.execute("DELETE FROM comments WHERE parent_id=?", [id])?;
        db.execute("DELETE FROM comments WHERE id=?", [id])?;
        crate::inbox::on_comment_deleted(&db, id);
        for cid in replies.iter().chain(std::iter::once(&id)) {
            state.emit(serde_json::json!({"type":"comment","group_id":group_id,"task_id":task.id,"project_id":task.project_id,"comment_id":cid,"deleted":true,"actor_id":actor.id,
                "audience": if comment.private { "employees" } else { "" }}));
        }
        Ok(StatusCode::NO_CONTENT)
    }).await
}

/// Emoji only: short, no letters/markup/whitespace/control characters, at least one non-ASCII char.
fn valid_emoji(s: &str) -> bool {
    !s.is_empty() && s.len() <= 32
        && s.chars().any(|c| !c.is_ascii())
        && !s.chars().any(|c| c.is_control() || c.is_whitespace() || c.is_ascii_alphabetic() || "<>&\"'`\\/".contains(c)
            || matches!(c, '\u{200E}' | '\u{200F}' | '\u{202A}'..='\u{202E}' | '\u{2066}'..='\u{2069}'))
}

#[derive(Deserialize)]
pub struct ReactionInput { pub emoji: String }

/// `POST /comments/{id}/reactions {emoji}` — toggles the caller's reaction (project viewer+).
pub async fn toggle_reaction(State(state): State<AppState>, headers: HeaderMap, Path(id): Path<i64>, Json(input): Json<ReactionInput>) -> ApiResult<Comment> {
    let (member, group_id, role) = active_group(&state, &headers)?;
    let emoji = input.emoji.trim().to_string();
    if !valid_emoji(&emoji) { return Err(bad_request("Invalid emoji")); }
    state.clone().write(move |db| {
        let (_, task, _) = comment_access(&db, member.id, group_id, &role, id)?;
        let removed = db.execute("DELETE FROM comment_reactions WHERE comment_id=? AND member_id=? AND emoji=?", params![id, member.id, emoji])?;
        if removed == 0 {
            let kinds: i64 = db.query_row("SELECT COUNT(DISTINCT emoji) FROM comment_reactions WHERE comment_id=? AND emoji<>?", params![id, emoji], |r| r.get(0))?;
            if kinds >= MAX_REACTION_KINDS { return Err(bad_request("Too many different reactions on this comment")); }
            db.execute("INSERT INTO comment_reactions(comment_id,member_id,emoji) VALUES(?,?,?)", params![id, member.id, emoji])?;
        }
        let comment = get(&db, id)?;
        emit_comment(&state, group_id, task.project_id, member.id, &comment);
        Ok(Json(comment))
    }).await
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn emoji_validation() {
        for ok in ["👍", "❤️", "🎉", "👩‍💻", "🇳🇱", "#️⃣"] { assert!(valid_emoji(ok), "{ok}"); }
        for bad in ["", "a", "<b>", "👍 ", ":)", "x👍", "\u{202e}"] { assert!(!valid_emoji(bad), "{bad}"); }
    }
}
