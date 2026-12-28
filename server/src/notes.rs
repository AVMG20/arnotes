//! Notes (knowledge base): `docs/NOTES_SPEC.md` §2, API in `docs/openapi.yml` → "Notes".
//!
//! * Content is a TipTap JSON string (legacy plain text accepted). On every write the server
//!   recomputes `tags` (`#tag` in title + text nodes, not inside `code` marks / `codeBlock`), the
//!   plain-text `excerpt` and the FTS5 row (`notes_fts`: title, body, tags; rowid = note id).
//! * Notes are for the team: Clients never see, create or touch any note (every endpoint answers
//!   403, `*_as` helpers and search find nothing, realtime events are employees-only).
//! * Visibility: `private` (author only), `workspace` (Admin/Member of the group), `project`
//!   (employees with access to `project_id`). The author always sees and edits their own notes.
//! * Edit: author; workspace notes: any Admin/Member; project notes: project editor+.
//!   Delete / restore / purge: the author, or a workspace Admin for any non-private note.
//!   Visibility changes (who it is shared with): the author only — someone who can see a note
//!   because it was shared with them must not be able to unshare it (they would lose it too);
//!   a workspace Admin only when the author is gone.
//! * Soft delete (`deleted_at`); trashed notes are purged after `ARNOTES_TRASH_DAYS` (default 30) by
//!   the trash job (trash.rs). Deleting a project turns its project notes into private notes of
//!   their author (trigger), so nothing leaks and nothing is lost.
//! * Attachments: `note_attachments`, stored like task attachments (attachments.rs helpers, same
//!   trash queue + sweeper, same hardened download headers); files go when the note is purged.
//! * Realtime: `note` `{note: NoteSummary}` / `{id, deleted: true}` only to the note's audience —
//!   private → `target_member_id` (author), workspace → `"audience":"employees"`, project →
//!   `project_id` (per-socket project ACL in realtime.rs).
use axum::{
    extract::{Multipart, Path, Query, State},
    http::{HeaderMap, StatusCode},
    response::Response,
    Json,
};
use regex::Regex;
use rusqlite::{params, Connection, OptionalExtension};
use serde::{Deserialize, Deserializer, Serialize};
use serde_json::{json, Value};
use std::sync::LazyLock;

use crate::{
    access::{self, ProjectRole},
    active_group, attachments, bad_request, not_found, security, ApiError, ApiResult, AppState,
};

const MAX_TITLE: usize = 200;
/// Characters of TipTap JSON per note (the JSON body limit of 1 MB applies as well).
const MAX_CONTENT: usize = 500_000;
const EXCERPT_CHARS: usize = 200;
const MAX_TAGS_PER_NOTE: usize = 100;
const SEARCH_LIMIT: usize = 50;
const MAX_SEARCH_TERMS: usize = 16;
const LIST_LIMIT: usize = 5_000;
const TRASH_LIMIT: usize = 500;

/// Same pattern as the frontend (`src/lib/tags.ts`, NOTES_SPEC §1). Group 1 is the tag.
static TAG_RE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?i)(?:^|[^\p{L}\p{N}_/#&])#([\p{L}\p{N}_][\p{L}\p{N}_\-/]{0,62})").expect("tag regex")
});
/// A complete, valid tag (used to sanitize AI tag suggestions too).
static TAG_ONLY_RE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^[\p{L}\p{N}_][\p{L}\p{N}_\-/]{0,62}$").expect("tag regex"));

// ---------------------------------------------------------------------------------------------
// Schema
// ---------------------------------------------------------------------------------------------

pub fn init_schema(db: &Connection) -> rusqlite::Result<()> {
    db.execute_batch(
        r#"
        CREATE TABLE IF NOT EXISTS notes (
          id INTEGER PRIMARY KEY,
          group_id INTEGER NOT NULL REFERENCES groups(id) ON DELETE CASCADE,
          author_id INTEGER REFERENCES members(id) ON DELETE SET NULL,
          title TEXT NOT NULL DEFAULT '',
          content TEXT NOT NULL DEFAULT '',
          tags TEXT NOT NULL DEFAULT '[]',
          excerpt TEXT NOT NULL DEFAULT '',
          pinned INTEGER NOT NULL DEFAULT 0,
          visibility TEXT NOT NULL DEFAULT 'private' CHECK(visibility IN ('private','workspace','project')),
          project_id INTEGER REFERENCES projects(id) ON DELETE SET NULL,
          created_at TEXT NOT NULL DEFAULT (datetime('now')),
          updated_at TEXT NOT NULL DEFAULT (datetime('now')),
          deleted_at TEXT,
          deleted_by INTEGER
        );
        CREATE INDEX IF NOT EXISTS idx_notes_group ON notes(group_id, updated_at);
        CREATE INDEX IF NOT EXISTS idx_notes_project ON notes(project_id) WHERE project_id IS NOT NULL;
        CREATE INDEX IF NOT EXISTS idx_notes_deleted ON notes(deleted_at) WHERE deleted_at IS NOT NULL;
        CREATE VIRTUAL TABLE IF NOT EXISTS notes_fts USING fts5(title, body, tags, tokenize = 'unicode61 remove_diacritics 2');
        CREATE TRIGGER IF NOT EXISTS notes_fts_delete AFTER DELETE ON notes BEGIN
          DELETE FROM notes_fts WHERE rowid = old.id;
        END;
        -- A deleted project's notes become private notes of their author (before the FK SET NULL).
        CREATE TRIGGER IF NOT EXISTS notes_project_deleted BEFORE DELETE ON projects BEGIN
          UPDATE notes SET visibility = 'private', project_id = NULL WHERE project_id = old.id;
        END;
        CREATE TABLE IF NOT EXISTS note_attachments (
          id INTEGER PRIMARY KEY,
          note_id INTEGER NOT NULL REFERENCES notes(id) ON DELETE CASCADE,
          member_id INTEGER REFERENCES members(id) ON DELETE SET NULL,
          filename TEXT NOT NULL, mime TEXT NOT NULL, size INTEGER NOT NULL,
          storage_key TEXT NOT NULL UNIQUE,
          created_at TEXT NOT NULL DEFAULT (datetime('now'))
        );
        CREATE INDEX IF NOT EXISTS idx_note_attachments_note ON note_attachments(note_id);
        CREATE TRIGGER IF NOT EXISTS note_attachments_trash AFTER DELETE ON note_attachments BEGIN
          INSERT OR IGNORE INTO attachment_trash(storage_key) VALUES(old.storage_key);
        END;
        "#,
    )?;
    // Orphan tracking (see `purge_orphaned_attachments`): when the hourly job first saw the file unreferenced.
    if !crate::db::has_column(db, "note_attachments", "unreferenced_since")? {
        db.execute("ALTER TABLE note_attachments ADD COLUMN unreferenced_since TEXT", [])?;
    }
    // Keep the index in sync with the table (e.g. after restoring an old backup or a crash
    // between statements): rebuild when the row counts differ.
    let notes: i64 = db.query_row("SELECT COUNT(*) FROM notes", [], |r| r.get(0))?;
    let indexed: i64 = db.query_row("SELECT COUNT(*) FROM notes_fts", [], |r| r.get(0))?;
    if notes != indexed {
        db.execute("DELETE FROM notes_fts", [])?;
        let rows: Vec<(i64, String, String)> = db.prepare("SELECT id,title,content FROM notes")?
            .query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))?.collect::<rusqlite::Result<_>>()?;
        for (id, title, content) in rows {
            let derived = derive(&title, &content);
            index(db, id, &title, &derived)?;
        }
    }
    Ok(())
}

/// Hourly (from trash.rs): permanently deletes notes trashed more than `days` ago. Attachment
/// rows cascade and their files are queued (`attachments::drain_trash`, by the caller). Also runs
/// the orphaned attachment cleanup.
pub fn purge_expired(db: &Connection, days: i64) -> rusqlite::Result<usize> {
    match purge_orphaned_attachments(db) {
        Ok(n) if n > 0 => { tracing::info!(note_attachments = n, "orphaned note attachments deleted"); }
        Ok(_) => {}
        Err(e) => tracing::error!(error = %e, "orphaned note attachment cleanup error"),
    }
    db.execute("DELETE FROM notes WHERE deleted_at IS NOT NULL AND deleted_at < datetime('now', ?)", [format!("-{days} days")])
}

/// `/api/note-attachments/{id}` inside stored rich text.
static NOTE_ATTACHMENT_REF: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"/api/note-attachments/(\d+)").expect("ref regex"));
/// How long a file must be unreferenced (and at least how old) before it goes: covers unsaved
/// edits, undo within a session and restoring an older copy of the text.
const ORPHAN_GRACE: &str = "-24 hours";

/// Deletes attachments of live notes that no stored text has referenced for more than a day.
/// Two-phase, so a file is never deleted on a single observation: a pass marks unreferenced files
/// (`unreferenced_since`), clears the mark when a reference is back, and deletes files marked
/// more than 24 h ago. "Referenced" is checked everywhere a note image may have been pasted: every note
/// (incl. trashed ones), task descriptions, comments, task updates, note comments, task templates
/// and Home scratchpads. New rich-text columns belong in this list.
/// Runs on the writer connection, so no write can slip in between the scan and the delete.
/// Attachments of trashed notes are left to the trash purge.
pub fn purge_orphaned_attachments(db: &Connection) -> rusqlite::Result<usize> {
    let candidates: Vec<i64> = db.prepare(&format!(
        "SELECT a.id FROM note_attachments a JOIN notes n ON n.id=a.note_id
         WHERE n.deleted_at IS NULL AND a.created_at < datetime('now','{ORPHAN_GRACE}')"))?
        .query_map([], |r| r.get(0))?.collect::<rusqlite::Result<_>>()?;
    if candidates.is_empty() { return Ok(0); }
    let mut referenced = std::collections::HashSet::new();
    for (table, column) in [("notes", "content"), ("tasks", "description"), ("comments", "content"), ("task_updates", "content"),
        ("note_comments", "body"), ("task_templates", "payload"), ("member_scratchpads", "content")] {
        let mut stmt = db.prepare(&format!("SELECT {column} FROM {table} WHERE instr({column}, '/api/note-attachments/') > 0"))?;
        let mut rows = stmt.query([])?;
        while let Some(row) = rows.next()? {
            let text: String = row.get(0)?;
            referenced.extend(NOTE_ATTACHMENT_REF.captures_iter(&text).filter_map(|c| c[1].parse::<i64>().ok()));
        }
    }
    let mut deleted = 0;
    for id in candidates {
        if referenced.contains(&id) {
            db.execute("UPDATE note_attachments SET unreferenced_since=NULL WHERE id=? AND unreferenced_since IS NOT NULL", [id])?;
        } else {
            deleted += db.execute(&format!("DELETE FROM note_attachments WHERE id=? AND unreferenced_since < datetime('now','{ORPHAN_GRACE}')"), [id])?;
            db.execute("UPDATE note_attachments SET unreferenced_since=datetime('now') WHERE id=? AND unreferenced_since IS NULL", [id])?;
        }
    }
    Ok(deleted)
}

// ---------------------------------------------------------------------------------------------
// Derived data: tags, plain text, excerpt
// ---------------------------------------------------------------------------------------------

/// Everything recomputed from title + content on every write.
struct Derived { tags: Vec<String>, plain: String, excerpt: String }

fn derive(title: &str, content: &str) -> Derived {
    let mut tags = Vec::new();
    collect_tags(title, &mut tags);
    let mut plain = String::new();
    match serde_json::from_str::<Value>(content) {
        Ok(doc) if doc.is_object() => walk(&doc, false, &mut plain, &mut tags),
        _ => { plain.push_str(content); collect_tags(content, &mut tags); }
    }
    tags.truncate(MAX_TAGS_PER_NOTE);
    let excerpt = excerpt(&plain);
    Derived { tags, plain, excerpt }
}

/// Unique lowercase `#tags` of `text`, in order of appearance (trailing `/`/`-` trimmed, like the
/// frontend's `extractTags`).
fn collect_tags(text: &str, out: &mut Vec<String>) {
    for cap in TAG_RE.captures_iter(text) {
        let tag = cap[1].to_lowercase();
        let tag = tag.trim_end_matches(['/', '-']);
        if !tag.is_empty() && !out.iter().any(|t| t == tag) { out.push(tag.to_string()); }
    }
}

/// Walks a TipTap node: appends its plain text (blocks separated by newlines) and collects tags
/// from text nodes outside `code` marks and `codeBlock` nodes.
fn walk(node: &Value, in_code_block: bool, plain: &mut String, tags: &mut Vec<String>) {
    let kind = node.get("type").and_then(Value::as_str).unwrap_or_default();
    let attr = |name: &str| node.get("attrs").and_then(|a| a.get(name)).and_then(Value::as_str).unwrap_or_default();
    match kind {
        "text" => {
            let text = node.get("text").and_then(Value::as_str).unwrap_or_default();
            plain.push_str(text);
            let code_mark = node.get("marks").and_then(Value::as_array)
                .is_some_and(|marks| marks.iter().any(|m| m.get("type").and_then(Value::as_str) == Some("code")));
            if !in_code_block && !code_mark { collect_tags(text, tags); }
            return;
        }
        "mention" => { plain.push('@'); plain.push_str(attr("label")); return; }
        "hardBreak" => { plain.push('\n'); return; }
        "image" => { if !attr("alt").is_empty() { plain.push_str(attr("alt")); plain.push('\n'); } return; }
        "fileAttachment" => { plain.push_str(attr("name")); plain.push('\n'); return; }
        _ => {}
    }
    let in_code_block = in_code_block || kind == "codeBlock";
    if let Some(children) = node.get("content").and_then(Value::as_array) {
        // Tags are matched over runs of adjacent text nodes, so a mark boundary inside a word
        // (bold, a comment anchor, …) neither splits a tag nor makes `a#b` look like one.
        let mut run = String::new();
        for child in children {
            let is_text = child.get("type").and_then(Value::as_str) == Some("text");
            let code_mark = child.get("marks").and_then(Value::as_array)
                .is_some_and(|marks| marks.iter().any(|m| m.get("type").and_then(Value::as_str) == Some("code")));
            if is_text && !in_code_block && !code_mark {
                let text = child.get("text").and_then(Value::as_str).unwrap_or_default();
                run.push_str(text);
                plain.push_str(text);
                continue;
            }
            if !run.is_empty() { collect_tags(&run, tags); run.clear(); }
            walk(child, in_code_block, plain, tags);
        }
        if !run.is_empty() { collect_tags(&run, tags); }
    }
    if !plain.is_empty() && !plain.ends_with('\n') && kind != "doc" { plain.push('\n'); }
}

/// Whitespace-collapsed plain text, at most 200 characters (ellipsis included).
fn excerpt(plain: &str) -> String {
    let collapsed = plain.split_whitespace().collect::<Vec<_>>().join(" ");
    if collapsed.chars().count() <= EXCERPT_CHARS { return collapsed; }
    let mut s: String = collapsed.chars().take(EXCERPT_CHARS - 1).collect::<String>().trim_end().to_string();
    s.push('…');
    s
}

/// Lowercase, `#`-less, valid tag or None (for AI suggestions).
pub fn clean_tag(raw: &str) -> Option<String> {
    let t = raw.trim().trim_start_matches('#').trim().to_lowercase().replace(char::is_whitespace, "-");
    let t = t.trim_end_matches(['/', '-']);
    TAG_ONLY_RE.is_match(t).then(|| t.to_string())
}

fn index(db: &Connection, id: i64, title: &str, derived: &Derived) -> rusqlite::Result<()> {
    db.execute("DELETE FROM notes_fts WHERE rowid=?", [id])?;
    db.execute("INSERT INTO notes_fts(rowid,title,body,tags) VALUES(?,?,?,?)", params![id, title, derived.plain, derived.tags.join(" ")])?;
    Ok(())
}

// ---------------------------------------------------------------------------------------------
// Model + access rules
// ---------------------------------------------------------------------------------------------

#[derive(Debug, Serialize, Clone)]
pub struct NoteSummary {
    pub id: i64,
    pub title: String,
    pub excerpt: String,
    pub tags: Vec<String>,
    pub pinned: bool,
    pub visibility: String,
    pub project_id: Option<i64>,
    pub author_id: Option<i64>,
    pub created_at: String,
    pub updated_at: String,
}

#[derive(Debug, Serialize)]
pub struct Note {
    #[serde(flatten)]
    pub summary: NoteSummary,
    pub content: String,
    pub can_edit: bool,
}

#[derive(Debug, Serialize)]
pub struct TrashedNote {
    #[serde(flatten)]
    pub summary: NoteSummary,
    pub deleted_at: String,
    pub deleted_by: Option<i64>,
}

const SUMMARY_COLS: &str = "n.id,n.title,n.excerpt,n.tags,n.pinned,n.visibility,n.project_id,n.author_id,n.created_at,n.updated_at";

fn summary_row(r: &rusqlite::Row) -> rusqlite::Result<NoteSummary> {
    let tags: String = r.get(3)?;
    Ok(NoteSummary {
        id: r.get(0)?, title: r.get(1)?, excerpt: r.get(2)?,
        tags: serde_json::from_str(&tags).unwrap_or_default(),
        pinned: r.get(4)?, visibility: r.get(5)?, project_id: r.get(6)?, author_id: r.get(7)?,
        created_at: r.get(8)?, updated_at: r.get(9)?,
    })
}

/// A note row with everything the permission checks need.
struct Row { summary: NoteSummary, content: String, group_id: i64, deleted_at: Option<String> }

/// SQL condition (alias `n`): false for a project note whose project is archived (archive.rs).
/// Such notes are invisible to everyone, their author included, like the project's tasks
/// (`access::project_role` treats archived projects as missing); restoring the project brings
/// them back.
const NOT_ARCHIVED: &str = "NOT EXISTS(SELECT 1 FROM projects ap WHERE n.visibility='project' AND ap.id=n.project_id AND ap.archived_at IS NOT NULL)";

/// Loads a note (live or trashed); project notes of archived projects are 404 (`NOT_ARCHIVED`).
fn load(db: &Connection, id: i64) -> Result<Row, ApiError> {
    db.query_row(&format!("SELECT {SUMMARY_COLS},n.content,n.group_id,n.deleted_at FROM notes n WHERE n.id=? AND {NOT_ARCHIVED}"), [id], |r| {
        Ok(Row { summary: summary_row(r)?, content: r.get(10)?, group_id: r.get(11)?, deleted_at: r.get(12)? })
    }).optional()?.ok_or_else(not_found)
}

/// The caller: member, active group and workspace role.
#[derive(Clone)]
struct Viewer { id: i64, group_id: i64, role: String }

impl Viewer {
    fn employee(&self) -> bool { self.role == "Admin" || self.role == "Member" }
    fn admin(&self) -> bool { self.role == "Admin" }

    fn project_role(&self, db: &Connection, project_id: Option<i64>) -> Result<Option<ProjectRole>, ApiError> {
        match project_id { Some(pid) => access::project_role(db, self.id, self.group_id, &self.role, pid), None => Ok(None) }
    }

    fn can_view(&self, db: &Connection, note: &Row) -> Result<bool, ApiError> {
        if note.group_id != self.group_id || !self.employee() { return Ok(false); }
        if note.summary.author_id == Some(self.id) { return Ok(true); }
        Ok(match note.summary.visibility.as_str() {
            "workspace" => self.employee(),
            "project" => self.project_role(db, note.summary.project_id)?.is_some(),
            _ => false,
        })
    }

    fn can_edit(&self, db: &Connection, note: &Row) -> Result<bool, ApiError> {
        if note.group_id != self.group_id || !self.employee() { return Ok(false); }
        if note.summary.author_id == Some(self.id) { return Ok(true); }
        Ok(match note.summary.visibility.as_str() {
            "workspace" => self.employee(),
            "project" => self.project_role(db, note.summary.project_id)?.is_some_and(|r| r >= ProjectRole::Editor),
            _ => false,
        })
    }

    /// Delete / restore / purge.
    fn can_manage(&self, note: &Row) -> bool {
        note.group_id == self.group_id && self.employee()
            && (note.summary.author_id == Some(self.id) || (self.admin() && note.summary.visibility != "private"))
    }

    /// Change who the note is shared with: the author, or an Admin when the author's account is gone.
    fn can_share(&self, note: &Row) -> bool {
        note.group_id == self.group_id && self.employee()
            && (note.summary.author_id == Some(self.id) || (self.admin() && note.summary.author_id.is_none()))
    }

    /// SQL condition (alias `n`) selecting the notes of the group this viewer can see; uses the
    /// named parameters from [`Viewer::sql_params`]. Project notes of archived projects are
    /// excluded (same condition as [`NOT_ARCHIVED`]).
    const VISIBLE: &'static str = "n.group_id=:group AND :employee
        AND NOT EXISTS(SELECT 1 FROM projects ap WHERE n.visibility='project' AND ap.id=n.project_id AND ap.archived_at IS NOT NULL)
        AND (n.author_id=:me
        OR (n.visibility='workspace' AND :employee)
        OR (n.visibility='project' AND n.project_id IS NOT NULL AND (:admin
            OR EXISTS(SELECT 1 FROM project_members pm WHERE pm.project_id=n.project_id AND pm.member_id=:me))))";
}

/// Live, visible note or 404 (existence is never leaked).
fn visible_note(db: &Connection, viewer: &Viewer, id: i64) -> Result<Row, ApiError> {
    let note = load(db, id)?;
    if note.deleted_at.is_some() || !viewer.can_view(db, &note)? { return Err(not_found()); }
    Ok(note)
}

/// The caller of a notes endpoint; Clients are refused outright (notes are for the team).
fn viewer(state: &AppState, headers: &HeaderMap) -> Result<Viewer, ApiError> {
    let (member, group_id, role) = active_group(state, headers)?;
    let v = Viewer { id: member.id, group_id, role };
    if !v.employee() { return Err(ApiError(StatusCode::FORBIDDEN, "Notes are only available to workspace admins and members".into())); }
    Ok(v)
}
fn viewer_of(member_id: i64, group_id: i64, role: &str) -> Viewer { Viewer { id: member_id, group_id, role: role.to_string() } }

fn no_edit() -> ApiError { ApiError(StatusCode::FORBIDDEN, "You can view this note but not edit it".into()) }
fn no_manage() -> ApiError { ApiError(StatusCode::FORBIDDEN, "Only the author or a workspace Admin can do this".into()) }

/// Validates a requested visibility for the caller: workspace notes need an Admin/Member, project
/// notes a project the caller can edit. Returns the normalized project id (only kept for
/// `project` visibility).
fn check_target(db: &Connection, viewer: &Viewer, visibility: &str, project_id: Option<i64>) -> Result<Option<i64>, ApiError> {
    if !viewer.employee() { return Err(ApiError(StatusCode::FORBIDDEN, "Notes are only available to workspace admins and members".into())); }
    match visibility {
        "private" | "workspace" => Ok(None),
        "project" => {
            let pid = project_id.ok_or_else(|| bad_request("Choose a project for a project note"))?;
            access::require_project(db, viewer.id, viewer.group_id, &viewer.role, pid, ProjectRole::Editor)?;
            Ok(Some(pid))
        }
        _ => Err(bad_request("Visibility must be private, workspace or project")),
    }
}

// ---------------------------------------------------------------------------------------------
// Realtime
// ---------------------------------------------------------------------------------------------

#[derive(PartialEq, Clone, Copy)]
enum Audience { Author(Option<i64>), Employees, Project(i64) }

fn audience(s: &NoteSummary) -> Audience {
    match (s.visibility.as_str(), s.project_id) {
        ("workspace", _) => Audience::Employees,
        ("project", Some(pid)) => Audience::Project(pid),
        _ => Audience::Author(s.author_id),
    }
}

/// Adds the routing fields of `audience` to an event object; false when nobody can see the note.
fn address(value: &mut Value, audience: Audience) -> bool {
    let obj = value.as_object_mut().expect("event object");
    // Clients never get note events, whoever the audience is (realtime.rs checks all filters).
    obj.insert("audience".into(), json!("employees"));
    match audience {
        Audience::Author(Some(author)) => { obj.insert("target_member_id".into(), json!(author)); }
        Audience::Author(None) => return false, // orphaned private note: nobody can see it
        Audience::Employees => {}
        Audience::Project(pid) => { obj.insert("project_id".into(), json!(pid)); }
    }
    true
}

fn emit_to(state: &AppState, group_id: i64, actor_id: i64, audience: Audience, value: Value) {
    emit_kind(state, "note", group_id, actor_id, audience, value);
}

fn emit_kind(state: &AppState, kind: &str, group_id: i64, actor_id: i64, audience: Audience, mut value: Value) {
    let obj = value.as_object_mut().expect("event object");
    obj.insert("type".into(), json!(kind));
    obj.insert("group_id".into(), json!(group_id));
    obj.insert("actor_id".into(), json!(actor_id));
    if address(&mut value, audience) { state.emit(value); }
}

/// Live "X is editing" signal (websocket client message `note_editing`, relayed by realtime.rs to
/// the note's audience, never back to the sending socket). `None` unless the member may edit this
/// live, shared note (private notes have nobody else to tell).
pub fn editing_event(db: &Connection, member_id: i64, group_id: i64, role: &str, note_id: i64, active: bool) -> Option<Value> {
    let viewer = Viewer { id: member_id, group_id, role: role.to_string() };
    let note = load(db, note_id).ok()?;
    if note.deleted_at.is_some() || note.summary.visibility == "private" || !viewer.can_edit(db, &note).ok()? { return None; }
    let mut value = json!({"type": "note_editing", "group_id": group_id, "actor_id": member_id, "note_id": note_id, "active": active});
    address(&mut value, audience(&note.summary)).then_some(value)
}

/// What note_comments.rs needs to know about a live note the caller can see.
pub(crate) struct NoteAccess {
    pub group_id: i64,
    pub author_id: Option<i64>,
    pub private: bool,
    pub can_edit: bool,
    audience: Audience,
}

impl NoteAccess {
    /// Publishes `{type: kind, ...value}` to everyone who can see the note (same routing as `note`).
    pub fn emit(&self, state: &AppState, kind: &str, actor_id: i64, value: Value) {
        emit_kind(state, kind, self.group_id, actor_id, self.audience, value);
    }
}

/// Access of a member to a live, visible note (404 when trashed, of an archived project, in
/// another workspace or not visible — existence is never leaked).
pub(crate) fn access_as(db: &Connection, member_id: i64, group_id: i64, role: &str, note_id: i64) -> Result<NoteAccess, ApiError> {
    let v = viewer_of(member_id, group_id, role);
    let note = visible_note(db, &v, note_id)?;
    Ok(NoteAccess {
        group_id: note.group_id,
        author_id: note.summary.author_id,
        private: note.summary.visibility == "private",
        can_edit: v.can_edit(db, &note)?,
        audience: audience(&note.summary),
    })
}

fn emit_note(state: &AppState, group_id: i64, actor_id: i64, note: &NoteSummary) {
    emit_to(state, group_id, actor_id, audience(note), json!({ "note": note }));
}

fn emit_gone(state: &AppState, group_id: i64, actor_id: i64, id: i64, audience: Audience) {
    emit_to(state, group_id, actor_id, audience, json!({ "id": id, "deleted": true }));
}

// ---------------------------------------------------------------------------------------------
// Handlers
// ---------------------------------------------------------------------------------------------

/// Named parameters for [`Viewer::VISIBLE`].
fn sql_params(v: &Viewer) -> [(&'static str, &dyn rusqlite::ToSql); 4] {
    [(":group", &v.group_id as &dyn rusqlite::ToSql), (":me", &v.id), (":employee", if v.employee() { &true } else { &false }), (":admin", if v.admin() { &true } else { &false })]
}

/// `GET /notes` → NoteSummary[] (visible, not deleted, newest `updated_at` first).
pub async fn list(State(state): State<AppState>, headers: HeaderMap) -> ApiResult<Vec<NoteSummary>> {
    let v = viewer(&state, &headers)?;
    state.read(move |db| list_visible(db, &v).map(Json)).await
}

fn list_visible(db: &Connection, v: &Viewer) -> Result<Vec<NoteSummary>, ApiError> {
    let sql = format!("SELECT {SUMMARY_COLS} FROM notes n WHERE n.deleted_at IS NULL AND {} ORDER BY n.updated_at DESC, n.id DESC LIMIT {LIST_LIMIT}", Viewer::VISIBLE);
    Ok(db.prepare(&sql)?.query_map(&sql_params(v)[..], summary_row)?.collect::<rusqlite::Result<Vec<_>>>()?)
}

/// The live notes among `ids` the member can see (inbox.rs: note notifications), any order.
pub fn visible_among(db: &Connection, member_id: i64, group_id: i64, role: &str, ids: impl IntoIterator<Item = i64>) -> Result<Vec<NoteSummary>, ApiError> {
    let list = crate::db::id_list(ids);
    if list == "NULL" { return Ok(Vec::new()); }
    let v = viewer_of(member_id, group_id, role);
    let sql = format!("SELECT {SUMMARY_COLS} FROM notes n WHERE n.id IN ({list}) AND n.deleted_at IS NULL AND {}", Viewer::VISIBLE);
    Ok(db.prepare(&sql)?.query_map(&sql_params(&v)[..], summary_row)?.collect::<rusqlite::Result<Vec<_>>>()?)
}

/// `GET /notes` for an authenticated member (MCP tools, mcp/tools.rs).
pub fn list_as(db: &Connection, member_id: i64, group_id: i64, role: &str) -> Result<Vec<NoteSummary>, ApiError> {
    list_visible(db, &viewer_of(member_id, group_id, role))
}

#[derive(Serialize)]
pub struct TagCount { tag: String, count: i64 }

/// `GET /notes/tags` → `{tag, count}[]` over visible notes (most used first).
pub async fn tags(State(state): State<AppState>, headers: HeaderMap) -> ApiResult<Vec<TagCount>> {
    let v = viewer(&state, &headers)?;
    state.read(move |db| {
        let sql = format!("SELECT j.value, COUNT(*) FROM notes n, json_each(n.tags) j WHERE n.deleted_at IS NULL AND {} GROUP BY j.value ORDER BY 2 DESC, 1", Viewer::VISIBLE);
        let rows = db.prepare(&sql)?.query_map(&sql_params(&v)[..], |r| Ok(TagCount { tag: r.get(0)?, count: r.get(1)? }))?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        Ok(Json(rows))
    }).await
}

#[derive(Deserialize)]
pub struct SearchQuery { #[serde(default)] q: String }

#[derive(Serialize)]
pub struct SearchHit { id: i64, title: String, snippet: String, tags: Vec<String>, updated_at: String }

/// FTS5 query: every word (letters/digits) as a quoted prefix term, all required.
fn fts_query(q: &str) -> Option<String> {
    let terms: Vec<String> = q.split(|c: char| !c.is_alphanumeric()).filter(|w| !w.is_empty())
        .take(MAX_SEARCH_TERMS).map(|w| format!("\"{w}\"*")).collect();
    (!terms.is_empty()).then(|| terms.join(" "))
}

/// `GET /notes/search?q=` → up to 50 hits, best first; `snippet` marks matches with \u{1}…\u{2}.
pub async fn search(State(state): State<AppState>, headers: HeaderMap, Query(query): Query<SearchQuery>) -> ApiResult<Vec<SearchHit>> {
    let v = viewer(&state, &headers)?;
    let q: String = query.q.chars().take(200).collect();
    let Some(fts) = fts_query(&q) else { return Ok(Json(Vec::new())) };
    state.read(move |db| {
        let sql = format!(
            "SELECT n.id, n.title, snippet(notes_fts, -1, char(1), char(2), '…', 16), n.tags, n.updated_at
             FROM notes_fts JOIN notes n ON n.id = notes_fts.rowid
             WHERE notes_fts MATCH :q AND n.deleted_at IS NULL AND {}
             ORDER BY bm25(notes_fts, 5.0, 1.0, 3.0), n.updated_at DESC LIMIT {SEARCH_LIMIT}", Viewer::VISIBLE);
        let mut params: Vec<(&str, &dyn rusqlite::ToSql)> = sql_params(&v).to_vec();
        params.push((":q", &fts));
        let rows = db.prepare(&sql)?.query_map(&params[..], |r| {
            let tags: String = r.get(3)?;
            Ok(SearchHit { id: r.get(0)?, title: r.get(1)?, snippet: r.get(2)?, tags: serde_json::from_str(&tags).unwrap_or_default(), updated_at: r.get(4)? })
        })?.collect::<rusqlite::Result<Vec<_>>>()?;
        Ok(Json(rows))
    }).await
}

/// Ids of the visible live notes matching `q` (FTS5, best first, ≤ 50) — MCP `list_notes`.
pub fn search_ids_as(db: &Connection, member_id: i64, group_id: i64, role: &str, q: &str) -> Result<Vec<i64>, ApiError> {
    let v = viewer_of(member_id, group_id, role);
    let q: String = q.chars().take(200).collect();
    let Some(fts) = fts_query(&q) else { return Ok(Vec::new()) };
    let sql = format!("SELECT n.id FROM notes_fts JOIN notes n ON n.id = notes_fts.rowid WHERE notes_fts MATCH :q AND n.deleted_at IS NULL AND {}
         ORDER BY bm25(notes_fts, 5.0, 1.0, 3.0), n.updated_at DESC LIMIT {SEARCH_LIMIT}", Viewer::VISIBLE);
    let mut params: Vec<(&str, &dyn rusqlite::ToSql)> = sql_params(&v).to_vec();
    params.push((":q", &fts));
    Ok(db.prepare(&sql)?.query_map(&params[..], |r| r.get(0))?.collect::<rusqlite::Result<Vec<i64>>>()?)
}

#[derive(Deserialize)]
pub struct CreateInput {
    #[serde(default)] pub title: Option<String>,
    #[serde(default)] pub content: Option<String>,
    #[serde(default)] pub visibility: Option<String>,
    #[serde(default)] pub project_id: Option<i64>,
}

fn clean_title(title: &str) -> Result<String, ApiError> { security::clean_line(title, "Title", 0, MAX_TITLE) }
fn check_content(content: &str) -> Result<(), ApiError> { security::clean_text(content, "Note content", MAX_CONTENT) }

fn note_out(db: &Connection, viewer: &Viewer, id: i64) -> Result<Note, ApiError> {
    let row = load(db, id)?;
    let can_edit = viewer.can_edit(db, &row)?;
    Ok(Note { summary: row.summary, content: row.content, can_edit })
}

/// `POST /notes {title?, content?, visibility?='private', project_id?}` → Note.
pub async fn create(State(state): State<AppState>, headers: HeaderMap, Json(input): Json<CreateInput>) -> ApiResult<Note> {
    let v = viewer(&state, &headers)?;
    create_by(&state, v, input).await.map(Json)
}

/// `POST /notes` for an authenticated member (MCP tools, mcp/tools.rs).
pub async fn create_as(state: &AppState, member_id: i64, group_id: i64, role: &str, input: CreateInput) -> Result<Note, ApiError> {
    create_by(state, viewer_of(member_id, group_id, role), input).await
}

async fn create_by(state: &AppState, v: Viewer, input: CreateInput) -> Result<Note, ApiError> {
    let state = state.clone();
    let title = clean_title(input.title.as_deref().unwrap_or_default())?;
    let content = input.content.unwrap_or_default();
    check_content(&content)?;
    let visibility = input.visibility.unwrap_or_else(|| if input.project_id.is_some() { "project".into() } else { "private".into() });
    state.clone().write_tx(move |db| {
        let project_id = check_target(db, &v, &visibility, input.project_id)?;
        let derived = derive(&title, &content);
        db.execute(
            "INSERT INTO notes(group_id,author_id,title,content,tags,excerpt,visibility,project_id) VALUES(?,?,?,?,?,?,?,?)",
            params![v.group_id, v.id, title, content, serde_json::to_string(&derived.tags).unwrap_or_else(|_| "[]".into()), derived.excerpt, visibility, project_id],
        )?;
        let id = db.last_insert_rowid();
        index(db, id, &title, &derived)?;
        let note = note_out(db, &v, id)?;
        emit_note(&state, v.group_id, v.id, &note.summary);
        Ok(note)
    }).await
}

/// `GET /notes/{id}` → Note.
pub async fn get(State(state): State<AppState>, headers: HeaderMap, Path(id): Path<i64>) -> ApiResult<Note> {
    let v = viewer(&state, &headers)?;
    state.read(move |db| {
        visible_note(db, &v, id)?;
        Ok(Json(note_out(db, &v, id)?))
    }).await
}

/// `GET /notes/{id}` for an authenticated member (MCP tools, token scope checks).
pub fn get_as(db: &Connection, member_id: i64, group_id: i64, role: &str, id: i64) -> Result<Note, ApiError> {
    let v = viewer_of(member_id, group_id, role);
    visible_note(db, &v, id)?;
    note_out(db, &v, id)
}

/// `Some(None)` for an explicit JSON null, `None` when the key is missing.
fn double_option<'de, D: Deserializer<'de>, T: Deserialize<'de>>(d: D) -> Result<Option<Option<T>>, D::Error> {
    Option::<T>::deserialize(d).map(Some)
}

#[derive(Deserialize, Default)]
pub struct PatchInput {
    #[serde(default)] pub title: Option<String>,
    #[serde(default)] pub content: Option<String>,
    #[serde(default)] pub pinned: Option<bool>,
    #[serde(default)] pub visibility: Option<String>,
    #[serde(default, deserialize_with = "double_option")] pub project_id: Option<Option<i64>>,
    /// Blocks to add at the end of the current text (MCP `append_markdown`), merged inside the
    /// write so a save that lands in between is not overwritten.
    #[serde(skip)] pub append: Option<Vec<Value>>,
}

/// Adds TipTap blocks at the end of stored rich text (legacy plain text is converted first).
fn append_blocks(stored: &str, blocks: Vec<Value>) -> String {
    let mut doc = serde_json::from_str::<Value>(stored).ok().filter(Value::is_object)
        .or_else(|| serde_json::from_str(&crate::transfer::text_to_doc(stored)).ok())
        .unwrap_or_else(|| json!({"type": "doc"}));
    let mut content = doc.get("content").and_then(Value::as_array).cloned().unwrap_or_default();
    // Drop a single trailing empty paragraph (a fresh editor document).
    if content.last().is_some_and(|b| b.get("type").and_then(Value::as_str) == Some("paragraph") && b.get("content").is_none()) { content.pop(); }
    content.extend(blocks);
    doc["content"] = Value::Array(content);
    doc.to_string()
}

/// `PATCH /notes/{id} {title?, content?, pinned?, visibility?, project_id?}` → Note.
/// A non-null `project_id` without `visibility` implies `visibility: 'project'`.
pub async fn patch(State(state): State<AppState>, headers: HeaderMap, Path(id): Path<i64>, Json(input): Json<PatchInput>) -> ApiResult<Note> {
    let v = viewer(&state, &headers)?;
    patch_by(&state, v, id, input).await.map(Json)
}

/// `PATCH /notes/{id}` for an authenticated member (MCP tools, mcp/tools.rs).
pub async fn patch_as(state: &AppState, member_id: i64, group_id: i64, role: &str, id: i64, input: PatchInput) -> Result<Note, ApiError> {
    patch_by(state, viewer_of(member_id, group_id, role), id, input).await
}

async fn patch_by(state: &AppState, v: Viewer, id: i64, mut input: PatchInput) -> Result<Note, ApiError> {
    let state = state.clone();
    let title = input.title.as_deref().map(clean_title).transpose()?;
    if let Some(c) = &input.content { check_content(c)?; }
    state.clone().write_tx(move |db| {
        let cur = visible_note(db, &v, id)?;
        if !v.can_edit(db, &cur)? { return Err(no_edit()); }
        if let Some(blocks) = input.append.take() {
            let content = append_blocks(&cur.content, blocks);
            check_content(&content)?;
            input.content = Some(content);
        }
        let before = audience(&cur.summary);

        // Visibility / project move.
        let wants_move = input.visibility.is_some() || input.project_id.is_some();
        let (mut visibility, mut project_id) = (cur.summary.visibility.clone(), cur.summary.project_id);
        if wants_move {
            let target_vis = input.visibility.clone().unwrap_or_else(|| match input.project_id {
                Some(Some(_)) => "project".into(),
                _ => cur.summary.visibility.clone(),
            });
            let target_project = match input.project_id { Some(p) => p, None => cur.summary.project_id };
            let target_project = if target_vis == "project" { target_project } else { None };
            if (target_vis.as_str(), target_project) != (cur.summary.visibility.as_str(), cur.summary.project_id) {
                if !v.can_share(&cur) { return Err(ApiError(StatusCode::FORBIDDEN, "Only the author can change who this note is shared with".into())); }
                project_id = check_target(db, &v, &target_vis, target_project)?;
                visibility = target_vis;
            }
        }

        let text_changed = title.as_ref().is_some_and(|t| *t != cur.summary.title) || input.content.as_ref().is_some_and(|c| *c != cur.content);
        let moved = visibility != cur.summary.visibility || project_id != cur.summary.project_id;
        let title = title.clone().unwrap_or_else(|| cur.summary.title.clone());
        let content = input.content.clone().unwrap_or_else(|| cur.content.clone());
        if text_changed {
            let derived = derive(&title, &content);
            db.execute("UPDATE notes SET title=?,content=?,tags=?,excerpt=? WHERE id=?",
                params![title, content, serde_json::to_string(&derived.tags).unwrap_or_else(|_| "[]".into()), derived.excerpt, id])?;
            index(db, id, &title, &derived)?;
        }
        if moved { db.execute("UPDATE notes SET visibility=?,project_id=? WHERE id=?", params![visibility, project_id, id])?; }
        if text_changed || moved { db.execute("UPDATE notes SET updated_at=datetime('now') WHERE id=?", [id])?; }
        let pin_changed = input.pinned.is_some_and(|p| p != cur.summary.pinned);
        if pin_changed { db.execute("UPDATE notes SET pinned=? WHERE id=?", params![input.pinned, id])?; }

        let note = note_out(db, &v, id)?;
        if !(text_changed || moved || pin_changed) { return Ok(note); }
        let after = audience(&note.summary);
        if after != before { emit_gone(&state, v.group_id, v.id, id, before); }
        emit_note(&state, v.group_id, v.id, &note.summary);
        Ok(note)
    }).await
}

/// `DELETE /notes/{id}` → 204 (moves the note to the trash).
pub async fn soft_delete(State(state): State<AppState>, headers: HeaderMap, Path(id): Path<i64>) -> Result<StatusCode, ApiError> {
    let v = viewer(&state, &headers)?;
    state.clone().write_tx(move |db| {
        let note = visible_note(db, &v, id)?;
        if !v.can_manage(&note) { return Err(no_manage()); }
        db.execute("UPDATE notes SET deleted_at=datetime('now'), deleted_by=? WHERE id=? AND deleted_at IS NULL", params![v.id, id])?;
        emit_gone(&state, v.group_id, v.id, id, audience(&note.summary));
        Ok(StatusCode::NO_CONTENT)
    }).await
}

/// Trashed note the caller may manage, or 404.
fn trashed_note(db: &Connection, v: &Viewer, id: i64) -> Result<Row, ApiError> {
    let note = load(db, id)?;
    if note.deleted_at.is_none() || !v.can_manage(&note) { return Err(not_found()); }
    Ok(note)
}

/// `POST /notes/{id}/restore` → Note.
pub async fn restore(State(state): State<AppState>, headers: HeaderMap, Path(id): Path<i64>) -> ApiResult<Note> {
    let v = viewer(&state, &headers)?;
    state.clone().write_tx(move |db| {
        trashed_note(db, &v, id)?;
        db.execute("UPDATE notes SET deleted_at=NULL, deleted_by=NULL WHERE id=?", [id])?;
        let note = note_out(db, &v, id)?;
        emit_note(&state, v.group_id, v.id, &note.summary);
        Ok(Json(note))
    }).await
}

/// `GET /notes/trash` → TrashedNote[] the caller may restore (own notes, and for workspace Admins
/// every non-private note), most recently deleted first. Max 500.
pub async fn trash(State(state): State<AppState>, headers: HeaderMap) -> ApiResult<Vec<TrashedNote>> {
    let v = viewer(&state, &headers)?;
    state.read(move |db| {
        let sql = format!("SELECT {SUMMARY_COLS},n.deleted_at,n.deleted_by FROM notes n
            WHERE n.group_id=:group AND :employee AND n.deleted_at IS NOT NULL AND {NOT_ARCHIVED} AND (n.author_id=:me OR (:admin AND n.visibility<>'private'))
            ORDER BY n.deleted_at DESC, n.id DESC LIMIT {TRASH_LIMIT}");
        let rows = db.prepare(&sql)?.query_map(&sql_params(&v)[..], |r| Ok(TrashedNote { summary: summary_row(r)?, deleted_at: r.get(10)?, deleted_by: r.get(11)? }))?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        Ok(Json(rows))
    }).await
}

/// `DELETE /notes/{id}/permanent` → 204. Only for notes in the trash; attachment files are
/// deleted right away.
pub async fn purge(State(state): State<AppState>, headers: HeaderMap, Path(id): Path<i64>) -> Result<StatusCode, ApiError> {
    let v = viewer(&state, &headers)?;
    let (st, files) = (state.clone(), state.db.clone());
    state.write_tx(move |db| {
        let note = load(db, id)?;
        if !v.can_manage(&note) {
            return Err(if note.deleted_at.is_none() && v.can_view(db, &note)? { no_manage() } else { not_found() });
        }
        if note.deleted_at.is_none() { return Err(bad_request("Move the note to the trash first")); }
        db.execute("DELETE FROM notes WHERE id=?", [id])?;
        emit_gone(&st, v.group_id, v.id, id, audience(&note.summary));
        Ok(())
    }).await?;
    let _ = tokio::task::spawn_blocking(move || attachments::drain_trash(&files)).await;
    Ok(StatusCode::NO_CONTENT)
}

// ---------------------------------------------------------------------------------------------
// Attachments
// ---------------------------------------------------------------------------------------------

#[derive(Serialize)]
pub struct NoteAttachment { id: i64, name: String, mime: String, size: i64, url: String }

/// `POST /notes/{id}/attachments` (multipart, one file; editors of the note) →
/// `{id, name, mime, size, url}`.
pub async fn upload(State(state): State<AppState>, headers: HeaderMap, Path(id): Path<i64>, mut multipart: Multipart) -> ApiResult<NoteAttachment> {
    let v = viewer(&state, &headers)?;
    let check = move |db: &Connection, v: &Viewer| -> Result<(), ApiError> {
        let note = visible_note(db, v, id)?;
        if v.can_edit(db, &note)? { Ok(()) } else { Err(no_edit()) }
    };
    { let v = v.clone(); state.read(move |db| check(db, &v)).await?; }
    let mut staged = attachments::Staged { paths: Vec::new(), armed: true };
    let mut file = None;
    while let Some(mut field) = multipart.next_field().await.map_err(attachments::multipart_error)? {
        let Some(raw_name) = field.file_name().map(str::to_owned) else { continue };
        if file.is_some() { return Err(bad_request("Upload one file at a time")); }
        file = Some(attachments::receive_field(&mut field, &raw_name, &mut staged).await?);
    }
    let file = file.ok_or_else(|| bad_request("No file in upload"))?;
    state.clone().write_tx(move |db| {
        check(db, &v)?; // the note may have been deleted or access revoked while streaming
        attachments::commit_file(&file.key, &mut staged)?;
        db.execute("INSERT INTO note_attachments(note_id,member_id,filename,mime,size,storage_key) VALUES(?,?,?,?,?,?)",
            params![id, v.id, file.filename, file.mime, file.size as i64, file.key])?;
        staged.paths.clear(); // committed: keep the file
        let att_id = db.last_insert_rowid();
        Ok(Json(NoteAttachment { id: att_id, name: file.filename, mime: file.mime, size: file.size as i64, url: format!("/api/note-attachments/{att_id}") }))
    }).await
}

/// `GET /note-attachments/{id}[?download=1]` — anyone who can see the note (or manage it in the
/// trash); served like task attachments.
pub async fn download(State(state): State<AppState>, headers: HeaderMap, Path(id): Path<i64>, Query(q): Query<attachments::DownloadQuery>) -> Result<Response, ApiError> {
    let v = viewer(&state, &headers)?;
    let (key, filename, mime, size) = state.read(move |db| {
        let row: (i64, String, String, String, i64) = db.query_row(
            "SELECT note_id,storage_key,filename,mime,size FROM note_attachments WHERE id=?", [id],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?))).optional()?.ok_or_else(not_found)?;
        let note = load(db, row.0)?;
        let allowed = if note.deleted_at.is_some() { v.can_manage(&note) } else { v.can_view(db, &note)? };
        if !allowed { return Err(not_found()); }
        Ok((row.1, row.2, row.3, row.4))
    }).await?;
    attachments::serve_file(&key, &filename, &mime, size, q.wants_download()).await
}

#[cfg(test)]
mod tests {
    use super::*;

    fn doc(content: Value) -> String { json!({"type":"doc","content":content}).to_string() }
    fn p(nodes: Value) -> Value { json!({"type":"paragraph","content":nodes}) }
    fn t(text: &str) -> Value { json!({"type":"text","text":text}) }

    #[test]
    fn extracts_tags_like_the_frontend() {
        let content = doc(json!([
            p(json!([t("Plan #Design and #café, #work/client/ #q3-"), json!({"type":"text","text":"#inline","marks":[{"type":"code"}]})])),
            {"type":"codeBlock","content":[t("#fenced")]},
            p(json!([t("not a#b, url http://x.io/#frag, &#39; ##double, #_ok #日本語 #Design")])),
        ]));
        let d = derive("Title #Roadmap", &content);
        assert_eq!(d.tags, vec!["roadmap", "design", "café", "work/client", "q3", "_ok", "日本語"]);
        assert!(d.plain.contains("#fenced") && d.plain.contains("#inline"), "code is searchable text, just not tags");
    }

    #[test]
    fn tags_span_mark_boundaries() {
        let anchor = |text: &str| json!({"type":"text","text":text,"marks":[{"type":"commentAnchor","attrs":{"id":"abc123"}}]});
        let content = doc(json!([p(json!([t("see #des"), anchor("ign and"), t(" a"), anchor("#b"), t(" x")]))]));
        let d = derive("", &content);
        assert_eq!(d.tags, vec!["design"], "a mark inside a word neither splits a tag nor starts one");
        assert_eq!(d.plain, "see #design and a#b x\n");
    }

    #[test]
    fn legacy_plain_text_and_excerpt() {
        let d = derive("", "hello #World\nsecond line");
        assert_eq!(d.tags, vec!["world"]);
        assert_eq!(d.excerpt, "hello #World second line");
        let long = "word ".repeat(100);
        let d = derive("", &long);
        assert!(d.excerpt.chars().count() <= 200 && d.excerpt.ends_with('…'));
        let d = derive("", &doc(json!([p(json!([t("a"), {"type":"mention","attrs":{"id":"1","label":"Ann"}}])), p(json!([t("b")]))])));
        assert_eq!(d.excerpt, "a@Ann b");
    }

    #[test]
    fn cleans_tags_and_builds_fts_queries() {
        assert_eq!(clean_tag("#Design System"), Some("design-system".into()));
        assert_eq!(clean_tag("bad!tag"), None);
        assert_eq!(clean_tag(""), None);
        assert_eq!(fts_query(r#"road "map" #tag"#).as_deref(), Some(r#""road"* "map"* "tag"*"#));
        assert_eq!(fts_query("  ,, "), None);
    }

    #[test]
    fn editing_signal_needs_edit_rights_and_follows_the_audience() {
        let db = Connection::open_in_memory().unwrap();
        crate::db::init(&db).unwrap();
        crate::archive::init_schema(&db).unwrap();
        init_schema(&db).unwrap();
        db.execute_batch("
            INSERT INTO members(id,name,email) VALUES(1,'Ann','a@x'),(2,'Bob','b@x'),(3,'Cy','c@x'),(4,'Vi','v@x');
            INSERT INTO groups(id,name) VALUES(1,'G'),(2,'Other');
            INSERT INTO group_members VALUES(1,1,'Member'),(1,2,'Member'),(1,3,'Client'),(1,4,'Member');
            INSERT INTO projects(id,group_id,name) VALUES(7,1,'P');
            INSERT INTO project_members VALUES(7,1,'editor'),(7,3,'viewer'),(7,4,'viewer');
            INSERT INTO notes(id,group_id,author_id,visibility,project_id) VALUES(10,1,1,'private',NULL),(11,1,1,'workspace',NULL),(12,1,1,'project',7);
            INSERT INTO notes(id,group_id,author_id,visibility,deleted_at) VALUES(13,1,1,'workspace',datetime('now'));
        ").unwrap();
        let ev = |member: i64, role: &str, note: i64| editing_event(&db, member, 1, role, note, true);
        assert!(ev(1, "Member", 10).is_none(), "private notes have no one else to tell");
        let workspace = ev(2, "Member", 11).expect("any employee edits workspace notes");
        assert_eq!((workspace["type"].as_str(), workspace["audience"].as_str(), workspace["note_id"].as_i64()), (Some("note_editing"), Some("employees"), Some(11)));
        assert!(ev(3, "Client", 11).is_none(), "clients can't see workspace notes");
        assert_eq!(ev(1, "Member", 12).unwrap()["project_id"].as_i64(), Some(7));
        assert!(ev(4, "Member", 12).is_none() && ev(3, "Client", 12).is_none(), "project viewers only read");
        assert!(ev(2, "Member", 13).is_none(), "trashed notes are not edited");
        assert!(editing_event(&db, 2, 2, "Admin", 11, true).is_none(), "other workspaces never see it");
        assert!(ev(2, "Member", 999).is_none());
        db.execute("UPDATE projects SET archived_at=datetime('now') WHERE id=7", []).unwrap();
        assert!(ev(1, "Member", 12).is_none(), "notes of archived projects are hidden");
    }

    #[test]
    fn orphaned_attachments_go_after_a_day_unreferenced() {
        let db = Connection::open_in_memory().unwrap();
        crate::db::init(&db).unwrap();
        crate::archive::init_schema(&db).unwrap();
        init_schema(&db).unwrap();
        crate::inbox::init_schema(&db).unwrap();
        crate::note_comments::init_schema(&db).unwrap();
        crate::templates::init_schema(&db).unwrap();
        crate::scratchpad::init_schema(&db).unwrap();
        let old = "datetime('now','-3 days')";
        db.execute_batch(&format!("
            INSERT INTO members(id,name,email) VALUES(1,'Ann','a@x');
            INSERT INTO groups(id,name) VALUES(1,'G');
            INSERT INTO projects(id,group_id,name) VALUES(7,1,'P');
            INSERT INTO tasks(id,project_id,title,description) VALUES(5,7,'T','{{\"src\":\"/api/note-attachments/4\"}}');
            INSERT INTO notes(id,group_id,author_id,content) VALUES(10,1,1,'{{\"src\":\"/api/note-attachments/1\"}}');
            INSERT INTO notes(id,group_id,author_id,deleted_at) VALUES(11,1,1,datetime('now'));
            INSERT INTO note_attachments(id,note_id,filename,mime,size,storage_key,created_at) VALUES
              (1,10,'used.png','image/png',1,'k1',{old}),   -- referenced by its note
              (2,10,'gone.png','image/png',1,'k2',{old}),   -- unreferenced
              (3,10,'new.png','image/png',1,'k3',datetime('now')), -- too young to judge
              (4,10,'task.png','image/png',1,'k4',{old}),   -- pasted into a task description
              (5,11,'trashed.png','image/png',1,'k5',{old}), -- note in the trash: left to the trash purge
              (6,10,'comment.png','image/png',1,'k6',{old}),  -- in a note comment
              (7,10,'template.png','image/png',1,'k7',{old}), -- in a task template
              (8,10,'pad.png','image/png',1,'k8',{old});      -- in a scratchpad
            INSERT INTO note_comments(note_id,body) VALUES(10,'{{\"src\":\"/api/note-attachments/6\"}}');
            INSERT INTO member_scratchpads(member_id,group_id,content) VALUES(1,1,'{{\"src\":\"/api/note-attachments/8\"}}');
        ")).unwrap();
        // Templates hold the description as a JSON string inside their JSON payload.
        let payload = json!({"description": json!({"src": "/api/note-attachments/7"}).to_string()}).to_string();
        db.execute("INSERT INTO task_templates(project_id,name,payload) VALUES(7,'T',?)", [payload]).unwrap();
        let alive = |db: &Connection| -> Vec<i64> { db.prepare("SELECT id FROM note_attachments ORDER BY id").unwrap().query_map([], |r| r.get(0)).unwrap().map(Result::unwrap).collect() };
        let marked = |db: &Connection| -> Vec<i64> { db.prepare("SELECT id FROM note_attachments WHERE unreferenced_since IS NOT NULL ORDER BY id").unwrap().query_map([], |r| r.get(0)).unwrap().map(Result::unwrap).collect() };
        assert_eq!(purge_orphaned_attachments(&db).unwrap(), 0, "the first sighting only marks");
        assert_eq!(marked(&db), vec![2]);
        assert_eq!(purge_orphaned_attachments(&db).unwrap(), 0, "marked less than a day ago");
        db.execute("UPDATE note_attachments SET unreferenced_since=datetime('now','-25 hours') WHERE id=2", []).unwrap();
        // A reference that comes back clears the mark instead.
        db.execute("UPDATE note_attachments SET unreferenced_since=datetime('now','-25 hours') WHERE id=1", []).unwrap();
        assert_eq!(purge_orphaned_attachments(&db).unwrap(), 1);
        assert_eq!(alive(&db), vec![1, 3, 4, 5, 6, 7, 8]);
        assert!(marked(&db).is_empty());
        let queued: i64 = db.query_row("SELECT COUNT(*) FROM attachment_trash WHERE storage_key='k2'", [], |r| r.get(0)).unwrap();
        assert_eq!(queued, 1, "the file is queued for the sweeper");
    }
}
