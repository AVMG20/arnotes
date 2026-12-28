//! Global search (`GET /api/search`): a small in-memory search engine (engine.rs, MiniSearch /
//! Meilisearch style) over tasks, comments, notes and projects. API in `docs/openapi.yml` → "Search".
//!
//! * **SQLite stays the source of truth.** The index lives in RAM, is built from the DB at startup
//!   and rebuilt hourly (safety net).
//! * **Change log instead of handler hooks.** Triggers on every indexed table append
//!   `(kind, ref_id)` rows to `search_changes` inside the writing transaction, so *every* write
//!   path (task/comment/note CRUD, trash, move/duplicate/import, label/member/state renames,
//!   cascades) is picked up without touching its handler. The indexer thread applies new rows
//!   every 200 ms, and every query first catches up to the latest committed change on its own
//!   reader connection, so a search right after a write always sees it (read-your-writes).
//! * **Authorization at query time**, never baked into the index: docs carry group / project /
//!   note visibility / author; each query recomputes `access::accessible_project_ids` (archived
//!   projects excluded, Client clamp irrelevant for reading) and applies the notes.rs rules.
//!   Comments inherit the visibility of their (live) parent task; private comments are for
//!   employees only. Trashed tasks and notes are not indexed. Custom property values (text, url,
//!   number, select labels) are indexed with the task's body.
#[cfg(test)]
mod bench;
mod engine;
mod text;

use axum::{extract::{Query, State}, http::HeaderMap, Json};
use rusqlite::{params, Connection, OptionalExtension};
use serde::{Deserialize, Serialize};
use std::{
    collections::{BTreeMap, HashSet},
    sync::{atomic::{AtomicBool, AtomicI64, Ordering}, Arc, Mutex, RwLock, Weak},
    time::{Duration, Instant},
};

pub use engine::{DocInput, Kind, Segment};
use engine::{segments, snippet, tags_match, Engine};

use crate::{access, active_group, security, ApiResult, AppState, Db};

const POLL: Duration = Duration::from_millis(200);
const FULL_REBUILD: Duration = Duration::from_secs(3600);
const TRIM_EVERY: Duration = Duration::from_secs(600);
/// More pending changes than this → rebuild instead of replaying them.
const MAX_REPLAY: usize = 20_000;
const SNIPPET_CHARS: usize = 160;
const MAX_QUERY_CHARS: usize = 200;
const MAX_LIMIT: usize = 100;
const MAX_OFFSET: usize = 1_000;
const MAX_TAGS: usize = 10;
/// Per member: typing with a ~120 ms debounce stays well below this.
const RATE_BURST: f64 = 60.0;
const RATE_PER_SEC: f64 = 10.0;

// ---------------------------------------------------------------------------------------------
// Schema: change log + triggers
// ---------------------------------------------------------------------------------------------

/// Idempotent; run after every other `init_schema` (the triggers reference their columns).
pub fn init_schema(db: &Connection) -> rusqlite::Result<()> {
    db.execute_batch(
        r#"
        CREATE TABLE IF NOT EXISTS search_changes (
          seq INTEGER PRIMARY KEY AUTOINCREMENT,
          kind TEXT NOT NULL,
          ref_id INTEGER NOT NULL,
          at TEXT NOT NULL DEFAULT (datetime('now'))
        );
        CREATE TRIGGER IF NOT EXISTS search_v1_task_ins AFTER INSERT ON tasks BEGIN
          INSERT INTO search_changes(kind, ref_id) VALUES('task', new.id); END;
        CREATE TRIGGER IF NOT EXISTS search_v1_task_upd AFTER UPDATE OF title, description, project_id, seq, state_id, status, assignee_id, deleted_at ON tasks BEGIN
          INSERT INTO search_changes(kind, ref_id) VALUES('task', new.id); END;
        CREATE TRIGGER IF NOT EXISTS search_v1_task_del AFTER DELETE ON tasks BEGIN
          INSERT INTO search_changes(kind, ref_id) VALUES('task', old.id); END;
        CREATE TRIGGER IF NOT EXISTS search_v1_task_label_ins AFTER INSERT ON task_labels BEGIN
          INSERT INTO search_changes(kind, ref_id) VALUES('task', new.task_id); END;
        CREATE TRIGGER IF NOT EXISTS search_v1_task_label_del AFTER DELETE ON task_labels BEGIN
          INSERT INTO search_changes(kind, ref_id) VALUES('task', old.task_id); END;
        CREATE TRIGGER IF NOT EXISTS search_v1_comment_ins AFTER INSERT ON comments BEGIN
          INSERT INTO search_changes(kind, ref_id) VALUES('comment', new.id); END;
        CREATE TRIGGER IF NOT EXISTS search_v1_comment_upd AFTER UPDATE OF content, task_id ON comments BEGIN
          INSERT INTO search_changes(kind, ref_id) VALUES('comment', new.id); END;
        CREATE TRIGGER IF NOT EXISTS search_v1_comment_del AFTER DELETE ON comments BEGIN
          INSERT INTO search_changes(kind, ref_id) VALUES('comment', old.id); END;
        CREATE TRIGGER IF NOT EXISTS search_v1_note_ins AFTER INSERT ON notes BEGIN
          INSERT INTO search_changes(kind, ref_id) VALUES('note', new.id); END;
        CREATE TRIGGER IF NOT EXISTS search_v1_note_upd AFTER UPDATE OF title, content, tags, visibility, project_id, author_id, group_id, deleted_at ON notes BEGIN
          INSERT INTO search_changes(kind, ref_id) VALUES('note', new.id); END;
        CREATE TRIGGER IF NOT EXISTS search_v1_note_del AFTER DELETE ON notes BEGIN
          INSERT INTO search_changes(kind, ref_id) VALUES('note', old.id); END;
        CREATE TRIGGER IF NOT EXISTS search_v1_project_ins AFTER INSERT ON projects BEGIN
          INSERT INTO search_changes(kind, ref_id) VALUES('project', new.id); END;
        CREATE TRIGGER IF NOT EXISTS search_v1_project_upd AFTER UPDATE OF name, description, group_id ON projects BEGIN
          INSERT INTO search_changes(kind, ref_id) VALUES('project', new.id); END;
        CREATE TRIGGER IF NOT EXISTS search_v1_project_key AFTER UPDATE OF identifier ON projects BEGIN
          INSERT INTO search_changes(kind, ref_id) VALUES('project_key', new.id); END;
        CREATE TRIGGER IF NOT EXISTS search_v1_project_del AFTER DELETE ON projects BEGIN
          INSERT INTO search_changes(kind, ref_id) VALUES('project_key', old.id); END;
        CREATE TRIGGER IF NOT EXISTS search_v1_label_upd AFTER UPDATE OF name ON labels BEGIN
          INSERT INTO search_changes(kind, ref_id) VALUES('label', new.id); END;
        CREATE TRIGGER IF NOT EXISTS search_v1_member_upd AFTER UPDATE OF name ON members BEGIN
          INSERT INTO search_changes(kind, ref_id) VALUES('member', new.id); END;
        CREATE TRIGGER IF NOT EXISTS search_v1_state_upd AFTER UPDATE OF name ON project_states BEGIN
          INSERT INTO search_changes(kind, ref_id) VALUES('state', new.id); END;
        CREATE TRIGGER IF NOT EXISTS search_v1_field_value_ins AFTER INSERT ON task_field_values BEGIN
          INSERT INTO search_changes(kind, ref_id) VALUES('task', new.task_id); END;
        CREATE TRIGGER IF NOT EXISTS search_v1_field_value_upd AFTER UPDATE OF value ON task_field_values BEGIN
          INSERT INTO search_changes(kind, ref_id) VALUES('task', new.task_id); END;
        CREATE TRIGGER IF NOT EXISTS search_v1_field_value_del AFTER DELETE ON task_field_values BEGIN
          INSERT INTO search_changes(kind, ref_id) VALUES('task', old.task_id); END;
        CREATE TRIGGER IF NOT EXISTS search_v1_field_options AFTER UPDATE OF options ON fields BEGIN
          INSERT INTO search_changes(kind, ref_id) SELECT 'task', task_id FROM task_field_values WHERE field_id = new.id; END;
        "#,
    )
}

// ---------------------------------------------------------------------------------------------
// Loading documents from SQLite
// ---------------------------------------------------------------------------------------------

/// Column 11: the task's searchable custom-property values, `char(31)`-separated: text, url and
/// number values as stored, select / multi-select as their option labels. Person, date and
/// checkbox values are left out (people and dates are not words worth matching).
const TASK_SQL: &str = "SELECT t.id, t.project_id, p.group_id, p.identifier, t.seq, t.title, t.description, t.updated_at,
      COALESCE(s.name, ''), COALESCE(m.name, ''),
      (SELECT group_concat(l.name, char(31)) FROM task_labels tl JOIN labels l ON l.id = tl.label_id WHERE tl.task_id = t.id),
      (SELECT group_concat(v, char(31)) FROM (
         SELECT CASE f.kind
           WHEN 'select' THEN (SELECT json_extract(o.value, '$.label') FROM json_each(f.options) o WHERE json_extract(o.value, '$.id') = json_extract(fv.value, '$'))
           WHEN 'multi_select' THEN (SELECT group_concat(json_extract(o.value, '$.label'), ' ') FROM json_each(fv.value) sel JOIN json_each(f.options) o ON json_extract(o.value, '$.id') = sel.value)
           ELSE json_extract(fv.value, '$') END AS v
         FROM task_field_values fv JOIN fields f ON f.id = fv.field_id
         WHERE fv.task_id = t.id AND f.kind IN ('text', 'url', 'number', 'select', 'multi_select')
           AND json_valid(fv.value) AND json_valid(f.options)
         ORDER BY f.position, f.id))
    FROM tasks t JOIN projects p ON p.id = t.project_id
    LEFT JOIN project_states s ON s.id = t.state_id LEFT JOIN members m ON m.id = t.assignee_id
    WHERE t.deleted_at IS NULL AND p.group_id IS NOT NULL";
const COMMENT_SQL: &str = "SELECT c.id, c.task_id, p.group_id, c.content, COALESCE(c.edited_at, c.created_at), COALESCE(m.name, ''), c.member_id, c.private
    FROM comments c JOIN tasks t ON t.id = c.task_id JOIN projects p ON p.id = t.project_id
    LEFT JOIN members m ON m.id = c.member_id WHERE p.group_id IS NOT NULL";
const NOTE_SQL: &str = "SELECT n.id, n.group_id, n.author_id, n.visibility, n.project_id, n.title, n.content, n.tags, n.updated_at
    FROM notes n WHERE n.deleted_at IS NULL";
const PROJECT_SQL: &str = "SELECT p.id, p.group_id, p.name, p.identifier, p.description, p.created_at FROM projects p WHERE p.group_id IS NOT NULL";

type RowFn = fn(&rusqlite::Row) -> rusqlite::Result<DocInput>;

fn task_row(r: &rusqlite::Row) -> rusqlite::Result<DocInput> {
    let (identifier, seq): (String, i64) = (r.get(3)?, r.get(4)?);
    let labels: Option<String> = r.get(10)?;
    let description: String = r.get(6)?;
    let (state, assignee): (String, String) = (r.get(8)?, r.get(9)?);
    // Custom properties are searched like the description, after it (so a snippet can show them).
    let props: Option<String> = r.get(11)?;
    let mut body = text::plain_text(&description);
    if let Some(props) = props.filter(|p| !p.trim().is_empty()) {
        if !body.is_empty() { body.push('\n'); }
        body.push_str(&props.split('\u{1f}').filter(|v| !v.trim().is_empty()).collect::<Vec<_>>().join(" · "));
    }
    Ok(DocInput {
        kind: Kind::Task, id: r.get(0)?, project_id: Some(r.get(1)?), group_id: r.get(2)?, task_id: None, author_id: None,
        visibility: String::new(), key: format!("{identifier}-{seq}"), title: r.get(5)?,
        tags: labels.map(|l| l.split('\u{1f}').map(str::to_lowercase).collect()).unwrap_or_default(),
        meta: format!("{state} {assignee}"), body, updated_at: r.get(7)?,
    })
}

fn comment_row(r: &rusqlite::Row) -> rusqlite::Result<DocInput> {
    let content: String = r.get(3)?;
    Ok(DocInput {
        kind: Kind::Comment, id: r.get(0)?, task_id: Some(r.get(1)?), group_id: r.get(2)?, project_id: None, author_id: r.get(6)?,
        // Private comments: employees only (Scope::visible_in).
        visibility: if r.get::<_, bool>(7)? { "employees".into() } else { String::new() }, key: String::new(), title: String::new(), tags: Vec::new(), meta: r.get(5)?,
        body: text::plain_text(&content), updated_at: r.get(4)?,
    })
}

fn note_row(r: &rusqlite::Row) -> rusqlite::Result<DocInput> {
    let (content, tags): (String, String) = (r.get(6)?, r.get(7)?);
    Ok(DocInput {
        kind: Kind::Note, id: r.get(0)?, group_id: r.get(1)?, author_id: r.get(2)?, visibility: r.get(3)?, project_id: r.get(4)?,
        task_id: None, key: String::new(), title: r.get(5)?, tags: serde_json::from_str(&tags).unwrap_or_default(),
        meta: String::new(), body: text::plain_text(&content), updated_at: r.get(8)?,
    })
}

fn project_row(r: &rusqlite::Row) -> rusqlite::Result<DocInput> {
    let id: i64 = r.get(0)?;
    Ok(DocInput {
        kind: Kind::Project, id, project_id: Some(id), group_id: r.get(1)?, task_id: None, author_id: None,
        visibility: String::new(), title: r.get(2)?, key: r.get(3)?, body: r.get(4)?, tags: Vec::new(),
        meta: String::new(), updated_at: r.get(5)?,
    })
}

fn load_all(db: &Connection, out: &mut Vec<DocInput>) -> rusqlite::Result<()> {
    for (sql, row) in [(TASK_SQL, task_row as RowFn), (COMMENT_SQL, comment_row), (NOTE_SQL, note_row), (PROJECT_SQL, project_row)] {
        let docs = db.prepare(sql)?.query_map([], row)?.collect::<rusqlite::Result<Vec<_>>>()?;
        out.extend(docs);
    }
    Ok(())
}

fn load_one(db: &Connection, kind: Kind, id: i64) -> rusqlite::Result<Option<DocInput>> {
    let (sql, alias, row): (&str, &str, RowFn) = match kind {
        Kind::Task => (TASK_SQL, "t", task_row),
        Kind::Comment => (COMMENT_SQL, "c", comment_row),
        Kind::Note => (NOTE_SQL, "n", note_row),
        Kind::Project => (PROJECT_SQL, "p", project_row),
    };
    db.prepare_cached(&format!("{sql} AND {alias}.id = ?1"))?.query_row([id], row).optional()
}

fn ids(db: &Connection, sql: &str, id: i64) -> rusqlite::Result<Vec<i64>> {
    db.prepare_cached(sql)?.query_map([id], |r| r.get(0))?.collect()
}

/// Change-log rows → the documents to reload.
fn expand_changes(db: &Connection, rows: &[(String, i64)]) -> rusqlite::Result<HashSet<(Kind, i64)>> {
    let mut out = HashSet::new();
    for (kind, id) in rows {
        let id = *id;
        match kind.as_str() {
            "task" => { out.insert((Kind::Task, id)); }
            "comment" => { out.insert((Kind::Comment, id)); }
            "note" => { out.insert((Kind::Note, id)); }
            "project" => { out.insert((Kind::Project, id)); }
            "project_key" => {
                out.insert((Kind::Project, id));
                out.extend(ids(db, "SELECT id FROM tasks WHERE project_id = ?1", id)?.into_iter().map(|t| (Kind::Task, t)));
            }
            "label" => out.extend(ids(db, "SELECT task_id FROM task_labels WHERE label_id = ?1", id)?.into_iter().map(|t| (Kind::Task, t))),
            "state" => out.extend(ids(db, "SELECT id FROM tasks WHERE state_id = ?1", id)?.into_iter().map(|t| (Kind::Task, t))),
            "member" => {
                out.extend(ids(db, "SELECT id FROM tasks WHERE assignee_id = ?1", id)?.into_iter().map(|t| (Kind::Task, t)));
                out.extend(ids(db, "SELECT id FROM comments WHERE member_id = ?1", id)?.into_iter().map(|c| (Kind::Comment, c)));
            }
            _ => {}
        }
    }
    Ok(out)
}

// ---------------------------------------------------------------------------------------------
// The service: shared index + indexer thread
// ---------------------------------------------------------------------------------------------

struct Inner {
    engine: RwLock<Engine>,
    /// Highest `search_changes.seq` applied to `engine`.
    applied: AtomicI64,
    built: AtomicBool,
    /// Serializes rebuild / catch-up (readers keep searching meanwhile).
    sync_lock: Mutex<()>,
}

/// Cheap to clone; lives in `AppState::search`.
#[derive(Clone)]
pub struct Search { inner: Arc<Inner> }

impl Search {
    fn empty() -> Self {
        Search { inner: Arc::new(Inner { engine: RwLock::new(Engine::default()), applied: AtomicI64::new(0), built: AtomicBool::new(false), sync_lock: Mutex::new(()) }) }
    }

    /// Creates the index and starts the indexer thread (builds the index right away, then applies
    /// the change log every 200 ms and rebuilds hourly). The thread stops when the database or
    /// the index is dropped (tests create many instances).
    pub fn start(db: &Db) -> Self {
        let search = Search::empty();
        let (inner, db) = (Arc::downgrade(&search.inner), Arc::downgrade(db));
        let spawned = std::thread::Builder::new().name("search-indexer".into()).spawn(move || indexer_loop(inner, db));
        if let Err(e) = spawned { tracing::error!(error = %e, "search indexer thread failed to start; queries still catch up on their own"); }
        search
    }

    fn read_engine(&self) -> std::sync::RwLockReadGuard<'_, Engine> {
        self.inner.engine.read().unwrap_or_else(|p| p.into_inner())
    }

    /// Rebuilds the whole index from one consistent snapshot of the DB.
    pub fn rebuild(&self, db: &Connection) -> rusqlite::Result<()> {
        let _guard = self.inner.sync_lock.lock().unwrap_or_else(|p| p.into_inner());
        self.rebuild_locked(db)
    }

    /// The caller holds `sync_lock`.
    fn rebuild_locked(&self, db: &Connection) -> rusqlite::Result<()> {
        let started = Instant::now();
        db.execute_batch("BEGIN")?;
        let snapshot = (|| {
            let seq: i64 = db.query_row("SELECT COALESCE(MAX(seq), 0) FROM search_changes", [], |r| r.get(0))?;
            let mut docs = Vec::new();
            load_all(db, &mut docs)?;
            Ok::<_, rusqlite::Error>((seq, docs))
        })();
        let _ = db.execute_batch("COMMIT");
        let (seq, docs) = snapshot?;
        let mut engine = Engine::default();
        for d in docs { engine.upsert(d); }
        let count = engine.len();
        *self.inner.engine.write().unwrap_or_else(|p| p.into_inner()) = engine;
        self.inner.applied.store(seq, Ordering::SeqCst);
        self.inner.built.store(true, Ordering::SeqCst);
        tracing::debug!(docs = count, ms = started.elapsed().as_millis() as u64, "search index rebuilt");
        Ok(())
    }

    /// Applies every committed change newer than the index (no-op when up to date).
    pub fn sync(&self, db: &Connection) -> rusqlite::Result<()> {
        if !self.inner.built.load(Ordering::SeqCst) {
            // Queries that arrive during the first build wait for it instead of building their own.
            let _guard = self.inner.sync_lock.lock().unwrap_or_else(|p| p.into_inner());
            if !self.inner.built.load(Ordering::SeqCst) { return self.rebuild_locked(db); }
        }
        let max: i64 = db.query_row("SELECT COALESCE(MAX(seq), 0) FROM search_changes", [], |r| r.get(0))?;
        if max <= self.inner.applied.load(Ordering::SeqCst) { return Ok(()); }
        let _guard = self.inner.sync_lock.lock().unwrap_or_else(|p| p.into_inner());
        let applied = self.inner.applied.load(Ordering::SeqCst);
        if max <= applied { return Ok(()); }
        let rows: Vec<(i64, String, i64)> = db.prepare_cached("SELECT seq, kind, ref_id FROM search_changes WHERE seq > ?1 ORDER BY seq LIMIT ?2")?
            .query_map(params![applied, MAX_REPLAY as i64 + 1], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))?
            .collect::<rusqlite::Result<_>>()?;
        if rows.len() > MAX_REPLAY { return self.rebuild_locked(db); }
        let last = rows.last().map_or(applied, |r| r.0);
        let changes: Vec<(String, i64)> = rows.into_iter().map(|(_, k, id)| (k, id)).collect();
        let mut ops = Vec::new();
        for (kind, id) in expand_changes(db, &changes)? { ops.push((kind, id, load_one(db, kind, id)?)); }
        let mut engine = self.inner.engine.write().unwrap_or_else(|p| p.into_inner());
        for (kind, id, doc) in ops {
            match doc { Some(d) => engine.upsert(d), None => engine.remove(kind, id) }
        }
        self.inner.applied.store(last, Ordering::SeqCst);
        Ok(())
    }
}

#[cfg(test)]
impl Search {
    pub fn has_title(&self, title: &str) -> bool { self.read_engine().has_title(title) }
}

fn indexer_loop(inner: Weak<Inner>, db: Weak<crate::pool::Database>) {
    let mut last_full = Instant::now();
    let mut last_trim = Instant::now();
    loop {
        let (Some(inner), Some(db)) = (inner.upgrade(), db.upgrade()) else { return };
        let search = Search { inner };
        match db.reader() {
            Ok(conn) => {
                let result = if last_full.elapsed() >= FULL_REBUILD {
                    last_full = Instant::now();
                    search.rebuild(&conn)
                } else {
                    search.sync(&conn)
                };
                if let Err(e) = result { tracing::warn!(error = %e, "search indexer"); }
            }
            Err(e) => tracing::warn!(error = %e, "search indexer: no reader"),
        }
        if last_trim.elapsed() >= TRIM_EVERY {
            last_trim = Instant::now();
            // Keep recent rows a while: another process on the same file (rolling deploy) may
            // still need them.
            let applied = search.inner.applied.load(Ordering::SeqCst);
            if let Err(e) = db.writer().execute("DELETE FROM search_changes WHERE seq <= ?1 AND at < datetime('now', '-10 minutes')", [applied]) {
                tracing::warn!(error = %e, "search change log trim");
            }
        }
        drop((search, db));
        std::thread::sleep(POLL);
    }
}

// ---------------------------------------------------------------------------------------------
// API
// ---------------------------------------------------------------------------------------------

#[derive(Deserialize, Default)]
pub struct SearchParams {
    #[serde(default)] pub q: String,
    #[serde(default)] pub types: Option<String>,
    #[serde(default)] pub project_id: Option<i64>,
    #[serde(default)] pub tags: Option<String>,
    #[serde(default)] pub fuzzy: Option<String>,
    #[serde(default)] pub limit: Option<usize>,
    #[serde(default)] pub offset: Option<usize>,
}

/// Extra per-document filter on top of the member's access (MCP token scopes): gets the document
/// kind, its id and the project it belongs to (comments: their task's; notes: project notes only).
pub type ExtraFilter = Box<dyn Fn(Kind, i64, &str, Option<i64>) -> bool + Send>;

#[derive(Serialize, Debug)]
pub struct SearchHit {
    #[serde(rename = "type")]
    pub kind: Kind,
    pub id: i64,
    #[serde(skip_serializing_if = "Option::is_none")] pub task_id: Option<i64>,
    #[serde(skip_serializing_if = "Option::is_none")] pub project_id: Option<i64>,
    #[serde(skip_serializing_if = "Option::is_none")] pub note_id: Option<i64>,
    /// Task key (`WR-12`; for comments the parent task's) or project identifier.
    #[serde(skip_serializing_if = "Option::is_none")] pub key: Option<String>,
    pub title: String,
    pub title_segments: Vec<Segment>,
    pub snippet_segments: Vec<Segment>,
    #[serde(skip_serializing_if = "Vec::is_empty")] pub tags: Vec<String>,
    /// Comment author name.
    #[serde(skip_serializing_if = "Option::is_none")] pub author: Option<String>,
    pub updated_at: String,
    // No `score`: BM25 idf / average length come from the instance-wide index, so a raw score would
    // reveal how often a term occurs in documents the caller cannot see. Hits are already ranked.
    pub typos: u32,
}

#[derive(Serialize, Debug)]
pub struct SearchOutput { pub hits: Vec<SearchHit>, pub total: usize, pub counts: BTreeMap<&'static str, usize>, pub took_ms: u64 }

/// Who is asking + filters, evaluated per candidate document.
struct Scope {
    me: i64,
    group_id: i64,
    employee: bool,
    accessible: HashSet<i64>,
    archived: HashSet<i64>,
    project: Option<i64>,
    tags: Vec<String>,
    extra: Option<ExtraFilter>,
}

impl Scope {
    /// The project a visible doc belongs to (Some(None) = visible, no project), None = hidden.
    fn visible_in(&self, engine: &Engine, d: &DocInput) -> Option<Option<i64>> {
        if d.group_id != self.group_id { return None; }
        match d.kind {
            Kind::Task | Kind::Project => {
                let pid = d.project_id?;
                self.accessible.contains(&pid).then_some(Some(pid))
            }
            Kind::Comment => {
                if d.visibility == "employees" && !self.employee { return None; }
                let task = engine.get(Kind::Task, d.task_id?)?; // parent trashed/deleted → hidden
                let pid = task.project_id?;
                (task.group_id == self.group_id && self.accessible.contains(&pid)).then_some(Some(pid))
            }
            Kind::Note => {
                let project_note = d.visibility == "project";
                if project_note && d.project_id.is_some_and(|p| self.archived.contains(&p)) { return None; }
                // Notes are for the team: Clients never find any, not even old notes of their own.
                let ok = self.employee && (d.author_id == Some(self.me)
                    || d.visibility == "workspace"
                    || (project_note && d.project_id.is_some_and(|p| self.accessible.contains(&p))));
                ok.then_some(if project_note { d.project_id } else { None })
            }
        }
    }

    fn allows(&self, engine: &Engine, d: &DocInput) -> bool {
        let Some(project) = self.visible_in(engine, d) else { return false };
        if self.project.is_some() && project != self.project { return false; }
        if let Some(extra) = &self.extra { if !extra(d.kind, d.id, &d.visibility, project) { return false; } }
        self.tags.is_empty() || (matches!(d.kind, Kind::Task | Kind::Note) && tags_match(&d.tags, &self.tags))
    }
}

fn to_hit(engine: &Engine, h: &engine::Hit, terms: &HashSet<String>) -> Option<SearchHit> {
    let d = engine.doc(h.doc)?;
    let mut hit = SearchHit {
        kind: d.kind, id: d.id, task_id: None, project_id: d.project_id, note_id: None, key: None,
        title: d.title.clone(), title_segments: segments(&d.title, terms), snippet_segments: snippet(&d.body, terms, SNIPPET_CHARS),
        tags: d.tags.clone(), author: None, updated_at: d.updated_at.clone(), typos: h.typos,
    };
    match d.kind {
        Kind::Task => { hit.task_id = Some(d.id); hit.key = Some(d.key.clone()); }
        Kind::Project => { hit.key = Some(d.key.clone()); }
        Kind::Note => { hit.note_id = Some(d.id); }
        Kind::Comment => {
            let task = engine.get(Kind::Task, d.task_id?)?;
            hit.task_id = Some(task.id);
            hit.project_id = task.project_id;
            hit.key = Some(task.key.clone());
            hit.title = task.title.clone();
            hit.title_segments = segments(&task.title, terms);
            hit.author = Some(d.meta.clone()).filter(|a| !a.is_empty());
        }
    }
    Some(hit)
}

fn parse_list(s: Option<&str>) -> Vec<String> {
    s.unwrap_or_default().split(',').map(|t| t.trim().trim_start_matches('#').to_lowercase()).filter(|t| !t.is_empty()).collect()
}

/// `GET /api/search?q=&types=&project_id=&tags=&fuzzy=auto|off&limit=&offset=`
pub async fn search(State(state): State<AppState>, headers: HeaderMap, Query(p): Query<SearchParams>) -> ApiResult<SearchOutput> {
    let (member, group_id, role) = active_group(&state, &headers)?;
    search_as(&state, member.id, group_id, role, p, None).await.map(Json)
}

/// `search` for an authenticated member, optionally narrowed by `extra` (MCP tools, mcp/tools.rs).
pub async fn search_as(state: &AppState, member_id: i64, group_id: i64, role: String, p: SearchParams, extra: Option<ExtraFilter>) -> Result<SearchOutput, crate::ApiError> {
    security::limiter().hit(&format!("search:{}:{}", state.db.path().display(), member_id), RATE_BURST, RATE_PER_SEC).map_err(security::too_many)?;
    let text: String = p.q.chars().take(MAX_QUERY_CHARS).collect();
    let mut types: HashSet<Kind> = parse_list(p.types.as_deref()).iter().filter_map(|t| Kind::parse(t)).collect();
    if types.is_empty() { types = Kind::ALL.into_iter().collect(); }
    let mut tags = parse_list(p.tags.as_deref());
    tags.truncate(MAX_TAGS);
    let query = engine::Query {
        text, types, fuzzy: p.fuzzy.as_deref() != Some("off"),
        limit: p.limit.unwrap_or(20).clamp(1, MAX_LIMIT), offset: p.offset.unwrap_or(0).min(MAX_OFFSET),
    };
    let search = state.search.clone();
    state.read(move |db| {
        let started = Instant::now();
        search.sync(db)?;
        let accessible = access::accessible_project_ids(db, member_id, group_id, &role)?;
        let archived = db.prepare_cached("SELECT id FROM projects WHERE group_id = ?1 AND archived_at IS NOT NULL")?
            .query_map([group_id], |r| r.get(0))?.collect::<rusqlite::Result<HashSet<i64>>>()?;
        let scope = Scope { me: member_id, group_id, employee: role == "Admin" || role == "Member", accessible, archived, project: p.project_id, tags, extra };
        let engine = search.read_engine();
        let browse = !scope.tags.is_empty();
        let results = engine.search(&query, &|d| scope.allows(&engine, d), browse);
        let hits = results.hits.iter().filter_map(|h| to_hit(&engine, h, &results.terms)).collect();
        Ok(SearchOutput { hits, total: results.total, counts: results.counts, took_ms: started.elapsed().as_millis() as u64 })
    }).await
}
