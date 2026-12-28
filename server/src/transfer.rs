// Moving and duplicating tasks, project export (CSV / JSON) and CSV import.
//
//  - `POST /tasks/{id}/duplicate`      copy a task (+ sub-tasks) into the same or another project.
//  - `PATCH /tasks/{id} {project_id}`  (tasks.rs) moves a task; the helpers `remap_task_fields` and
//    `move_descendants` below carry custom-field values and sub-tasks along.
//  - `GET  /projects/{id}/export`      download the project's tasks as CSV or JSON.
//  - `POST /projects/{id}/import`      validate / import tasks from CSV text with a column mapping.
// Templates (templates.rs) reuse `insert_task` and `map_field_values`.
use axum::{
    extract::{Path, Query, State},
    http::{header, HeaderMap, HeaderValue},
    response::{IntoResponse, Response},
    routing::{get, post},
    Json, Router,
};
use rusqlite::{params, Connection, OptionalExtension};
use serde::{Deserialize, Serialize};
use serde_json::{json, Map, Value};
use std::borrow::Cow;
use std::collections::{HashMap, HashSet};

use crate::{
    access::{self, ProjectRole},
    active_group, bad_request, not_found,
    states::{self, ProjectState},
    tasks::{self, Task, MAX_DESCRIPTION, MAX_TITLE},
    ApiError, ApiResult, AppState, Field, FieldOption,
};

pub fn routes() -> Router<AppState> {
    Router::new()
        .route("/tasks/{id}/duplicate", post(duplicate))
        .route("/projects/{id}/export", get(export))
        .route("/projects/{id}/import", post(import))
        .merge(crate::templates::routes())
}

const MAX_SUBTASKS_COPIED: usize = 500;
const MAX_IMPORT_ROWS: usize = 5_000;
const MAX_IMPORT_COLUMNS: usize = 100;
const MAX_REPORTED_ERRORS: usize = 200;
const MAX_LABELS: i64 = 500;
const LABEL_COLORS: [&str; 8] = ["#ef4444", "#6366f1", "#ec4899", "#14b8a6", "#f59e0b", "#3b82f6", "#a855f7", "#84cc16"];

// ---------------------------------------------------------------------------------------------
// Shared helpers (also used by templates.rs)
// ---------------------------------------------------------------------------------------------

pub fn project_fields(db: &Connection, project_id: i64) -> Result<Vec<Field>, ApiError> {
    Ok(db.prepare("SELECT id,project_id,name,kind,options,position FROM fields WHERE project_id=? ORDER BY position,id")?
        .query_map([project_id], tasks::field_row)?.collect::<rusqlite::Result<Vec<_>>>()?)
}

fn project_identifier(db: &Connection, project_id: i64) -> Result<String, ApiError> {
    db.query_row("SELECT identifier FROM projects WHERE id=?", [project_id], |r| r.get(0)).optional()?.ok_or_else(not_found)
}
fn project_name(db: &Connection, project_id: i64) -> Result<String, ApiError> {
    db.query_row("SELECT name FROM projects WHERE id=?", [project_id], |r| r.get(0)).optional()?.ok_or_else(not_found)
}
fn has_access(db: &Connection, member_id: i64, group_id: i64, project_id: i64) -> bool {
    access::member_has_project_access(db, member_id, group_id, project_id).unwrap_or(false)
}
fn record_event(db: &Connection, task_id: i64, actor_id: i64, content: &str) -> rusqlite::Result<()> {
    db.execute("INSERT INTO task_updates(task_id,member_id,kind,content) VALUES(?,?,'event',?)", params![task_id, actor_id, content])?;
    Ok(())
}
fn key_label(identifier: &str, seq: i64) -> String { format!("{identifier}-{seq}") }

/// Maps custom-field values of a task in project `from` onto project `to`: a value survives when
/// the target project has a property with the same name (case-insensitive) and kind; select options
/// are matched by label, person values need access to the target project. Everything else is
/// dropped. Same project: values are returned unchanged. Returns `(target field id, value)`.
pub fn map_field_values(db: &Connection, group_id: i64, from: i64, to: i64, values: &Map<String, Value>) -> Result<Vec<(i64, Value)>, ApiError> {
    if values.is_empty() { return Ok(Vec::new()); }
    let source = project_fields(db, from)?;
    let target = if from == to { Vec::new() } else { project_fields(db, to)? };
    let mut used: HashSet<i64> = HashSet::new();
    let mut out = Vec::new();
    for (key, value) in values {
        if value.is_null() { continue; }
        let Ok(fid) = key.parse::<i64>() else { continue };
        let Some(src) = source.iter().find(|f| f.id == fid) else { continue };
        if from == to { out.push((fid, value.clone())); continue; }
        let Some(dst) = target.iter().find(|f| f.kind == src.kind && !used.contains(&f.id) && f.name.to_lowercase() == src.name.to_lowercase()) else { continue };
        let option_of = |id: &str| -> Option<String> {
            let label = src.options.iter().find(|o| o.id == id)?.label.to_lowercase();
            dst.options.iter().find(|o| o.label.to_lowercase() == label).map(|o| o.id.clone())
        };
        let mapped = match src.kind.as_str() {
            "select" => value.as_str().and_then(option_of).map(Value::String),
            "multi_select" => {
                let ids: Vec<Value> = value.as_array().map(|a| a.iter().filter_map(|v| v.as_str()).filter_map(option_of).map(Value::String).collect()).unwrap_or_default();
                if ids.is_empty() { None } else { Some(Value::Array(ids)) }
            }
            "person" => value.as_i64().filter(|m| has_access(db, *m, group_id, to)).map(|_| value.clone()),
            _ => Some(value.clone()),
        };
        if let Some(v) = mapped { used.insert(dst.id); out.push((dst.id, v)); }
    }
    Ok(out)
}

pub struct NewTask {
    pub project_id: i64,
    pub parent_id: Option<i64>,
    pub title: String,
    pub description: String,
    pub state: ProjectState,
    pub priority: String,
    pub assignee_id: Option<i64>,
    pub start_date: Option<String>,
    pub due_date: Option<String>,
    pub label_ids: Vec<i64>,
    pub fields: Vec<(i64, Value)>,
    pub created_by: i64,
    /// Validated by the caller (cycles.rs): estimate on the project's scale, a not-completed cycle
    /// of the same project.
    pub estimate: Option<i64>,
    pub cycle_id: Option<i64>,
}

/// Inserts a task at the end of its state's column, with labels and custom-field values. Callers
/// have validated everything (access, dates, labels, field values); returns the new task id.
pub fn insert_task(db: &Connection, t: &NewTask) -> Result<i64, ApiError> {
    let seq = tasks::next_seq(db, t.project_id)?;
    let position = tasks::end_position(db, t.state.id)?;
    let status = states::status_for(&t.state.category);
    let completed_at: Option<String> = if matches!(status, "done" | "cancelled") { Some(db.query_row("SELECT datetime('now')", [], |r| r.get(0))?) } else { None };
    db.execute(
        "INSERT INTO tasks(project_id,seq,parent_id,title,description,status,priority,assignee_id,start_date,due_date,position,created_by,state_id,completed_at,estimate,cycle_id) VALUES(?,?,?,?,?,?,?,?,?,?,?,?,?,?,?,?)",
        params![t.project_id, seq, t.parent_id, t.title, t.description, status, t.priority, t.assignee_id, t.start_date, t.due_date, position, t.created_by, t.state.id, completed_at, t.estimate, t.cycle_id],
    )?;
    let id = db.last_insert_rowid();
    for lid in &t.label_ids { db.execute("INSERT OR IGNORE INTO task_labels(task_id,label_id) VALUES(?,?)", params![id, lid])?; }
    for (fid, v) in &t.fields {
        db.execute("INSERT INTO task_field_values(task_id,field_id,value) VALUES(?,?,?) ON CONFLICT(task_id,field_id) DO UPDATE SET value=excluded.value", params![id, fid, v.to_string()])?;
    }
    Ok(id)
}

/// Announces freshly created tasks (realtime + inbox), like `POST /tasks` does.
pub fn announce_created(state: &AppState, db: &Connection, group_id: i64, actor_id: i64, ids: &[i64]) -> Result<Vec<Task>, ApiError> {
    let mut out = Vec::with_capacity(ids.len());
    for id in ids {
        let task = tasks::get_task(db, *id)?;
        state.emit(json!({"type":"task_changed","group_id":group_id,"task_id":task.id,"project_id":task.project_id,"task":task,"actor_id":actor_id}));
        crate::inbox::on_task_created(state, db, group_id, actor_id, &task);
        out.push(task);
    }
    Ok(out)
}

// ---------------------------------------------------------------------------------------------
// Move (PATCH /tasks/{id} with project_id, see tasks.rs) — helpers
// ---------------------------------------------------------------------------------------------

/// Carries a moved task's custom-field values over to the target project (name + kind match);
/// values that have no counterpart are dropped.
pub fn remap_task_fields(db: &Connection, group_id: i64, task_id: i64, values: &Map<String, Value>, from: i64, to: i64) -> Result<(), ApiError> {
    let mapped = map_field_values(db, group_id, from, to, values)?;
    db.execute("DELETE FROM task_field_values WHERE task_id=?", [task_id])?;
    for (fid, v) in mapped {
        db.execute("INSERT INTO task_field_values(task_id,field_id,value) VALUES(?,?,?)", params![task_id, fid, v.to_string()])?;
    }
    Ok(())
}

/// Moving a task moves its sub-tasks (all levels, trashed ones too) into the same project so the
/// "parent shares the project" invariant holds. State by category, fresh `seq`, field values
/// remapped, cycle cleared (cycles are per project), estimate kept only if it fits the target
/// scale — like the moved task itself (tasks.rs) — one activity event each; live sub-tasks are
/// announced; returns their ids.
pub fn move_descendants(state: &AppState, db: &Connection, group_id: i64, actor_id: i64, root_id: i64, from: i64, to: i64) -> Result<Vec<i64>, ApiError> {
    let ids: Vec<i64> = db.prepare(
        "WITH RECURSIVE sub(id) AS (SELECT id FROM tasks WHERE parent_id=?1 UNION SELECT t.id FROM tasks t JOIN sub ON t.parent_id=sub.id) SELECT id FROM sub ORDER BY id")?
        .query_map([root_id], |r| r.get(0))?.collect::<rusqlite::Result<_>>()?;
    if ids.is_empty() { return Ok(ids); }
    let dest = project_name(db, to)?;
    let mut live = Vec::new();
    for id in ids {
        let old = tasks::get_task(db, id)?;
        let st = states::state_for_category(db, to, states::category_for(&old.status))?;
        let seq = tasks::next_seq(db, to)?;
        let estimate = crate::cycles::carry_estimate(db, to, old.estimate)?;
        // Like the moved root task: an assignee without access to the destination is dropped.
        let assignee = match old.assignee_id { Some(a) if access::member_has_project_access(db, a, group_id, to)? => Some(a), _ => None };
        db.execute("UPDATE tasks SET project_id=?,seq=?,state_id=?,status=?,cycle_id=NULL,estimate=?,assignee_id=?,updated_at=datetime('now') WHERE id=?", params![to, seq, st.id, states::status_for(&st.category), estimate, assignee, id])?;
        remap_task_fields(db, group_id, id, &old.fields, from, to)?;
        record_event(db, id, actor_id, &format!("moved to {dest}"))?;
        if !crate::trash::is_deleted(db, id)? {
            let task = tasks::get_task(db, id)?;
            state.emit(json!({"type":"task_changed","group_id":group_id,"task_id":id,"project_id":to,"task":task,"actor_id":actor_id}));
            live.push(id);
        }
    }
    Ok(live)
}

/// Tells the people of `from` who can't open `to` that these tasks are gone for them. A move is
/// announced as `task_changed` in the new project, which their sockets never get, so the tasks
/// would stay on their screen until the next full reload.
pub fn emit_left_project(state: &AppState, db: &Connection, group_id: i64, actor_id: i64, task_ids: &[i64], from: i64, to: i64) -> Result<(), ApiError> {
    let members: Vec<i64> = db.prepare(
        "SELECT pm.member_id FROM project_members pm JOIN group_members gm ON gm.group_id=?1 AND gm.member_id=pm.member_id
         WHERE pm.project_id=?2 AND gm.role<>'Admin' AND NOT EXISTS(SELECT 1 FROM project_members n WHERE n.project_id=?3 AND n.member_id=pm.member_id)")?
        .query_map([group_id, from, to], |r| r.get(0))?.collect::<rusqlite::Result<_>>()?;
    for member in members {
        for id in task_ids {
            state.emit(json!({"type":"task_deleted","group_id":group_id,"task_id":id,"project_id":from,"target_member_id":member,"actor_id":actor_id}));
        }
    }
    Ok(())
}

// ---------------------------------------------------------------------------------------------
// Duplicate
// ---------------------------------------------------------------------------------------------

#[derive(Deserialize, Default)]
pub struct DuplicateInput {
    /// Target project (default: the task's own project); needs editor+ there.
    #[serde(default)] pub project_id: Option<i64>,
    /// Copy live sub-tasks too (default true).
    #[serde(default)] pub include_subtasks: Option<bool>,
}
#[derive(Serialize)]
pub struct DuplicateOutput { pub task: Task, pub subtasks: Vec<Task> }

/// Copies one task into `target`: same content, labels and (mapped) custom fields; workflow state
/// by category; the assignee only when they can see the target project. The estimate is kept (in
/// another project only if it fits that project's scale); the cycle only within the same project
/// and while it is not completed. No comments, attachments, relations or watchers.
fn copy_task(db: &Connection, group_id: i64, actor_id: i64, src: &Task, target: i64, parent_id: Option<i64>, title: String) -> Result<i64, ApiError> {
    let same_state = src.state_id.and_then(|sid| states::get_state(db, sid).ok()).filter(|s| s.project_id == target);
    let state = match same_state {
        Some(s) => s,
        None => states::state_for_category(db, target, states::category_for(&src.status))?,
    };
    // A copy is a new assignment: hidden agents (agents.rs) only stay on copies they make themselves.
    let hidden = |m: i64| m != actor_id && crate::agents::is_hidden(db, group_id, m).unwrap_or(true);
    let mut fields = map_field_values(db, group_id, src.project_id, target, &src.fields)?;
    fields.retain(|(fid, v)| !v.as_i64().is_some_and(hidden) || tasks::get_field(db, *fid).is_ok_and(|f| f.kind != "person"));
    let same_project = target == src.project_id;
    let estimate = if same_project { src.estimate } else { crate::cycles::carry_estimate(db, target, src.estimate)? };
    let cycle_id = src.cycle_id.filter(|c| same_project && crate::cycles::assignable_cycle(db, *c, group_id, target).is_ok());
    insert_task(db, &NewTask {
        project_id: target, parent_id, title, description: src.description.clone(), state,
        priority: src.priority.clone(),
        assignee_id: src.assignee_id.filter(|m| has_access(db, *m, group_id, target) && !hidden(*m)),
        start_date: src.start_date.clone(), due_date: src.due_date.clone(),
        label_ids: src.label_ids.clone(), fields, created_by: actor_id, estimate, cycle_id,
    })
}

/// `POST /tasks/{id}/duplicate {project_id?, include_subtasks?}` (viewer+ on the source, editor+ on
/// the target project) → `{task, subtasks}`. In the same project the copy is titled "… (copy)".
async fn duplicate(State(state): State<AppState>, headers: HeaderMap, Path(id): Path<i64>, Json(input): Json<DuplicateInput>) -> ApiResult<DuplicateOutput> {
    let (actor, group_id, role) = active_group(&state, &headers)?;
    state.clone().write_tx(move |db| {
        let (src, _) = access::require_task(&db, actor.id, group_id, &role, id, ProjectRole::Viewer)?;
        let target = input.project_id.unwrap_or(src.project_id);
        access::require_project(&db, actor.id, group_id, &role, target, ProjectRole::Editor)?;
        let same_project = target == src.project_id;

        let title = if same_project { format!("{} (copy)", src.title) } else { src.title.clone() };
        let title: String = title.chars().take(MAX_TITLE).collect();
        let root = copy_task(&db, group_id, actor.id, &src, target, if same_project { src.parent_id } else { None }, title)?;
        // Like relation events (states.rs): the copy's log is read by everyone who sees the target
        // project, who may not see the source, so its key is only named within one project.
        let from_key = if same_project { key_label(&project_identifier(&db, src.project_id)?, src.seq) } else { "a task in another project".into() };
        record_event(&db, root, actor.id, &format!("duplicated from {from_key}"))?;

        let mut created = vec![root];
        if input.include_subtasks.unwrap_or(true) {
            let mut queue: Vec<(i64, i64)> = vec![(src.id, root)];
            let mut seen: HashSet<i64> = HashSet::from([src.id]);
            let mut next = 0;
            while next < queue.len() {
                let (old_parent, new_parent) = queue[next];
                next += 1;
                let kids: Vec<i64> = db.prepare("SELECT id FROM tasks WHERE parent_id=? AND deleted_at IS NULL ORDER BY position,id")?
                    .query_map([old_parent], |r| r.get(0))?.collect::<rusqlite::Result<_>>()?;
                for kid in kids {
                    if !seen.insert(kid) { continue; }
                    if created.len() > MAX_SUBTASKS_COPIED { return Err(bad_request("Too many sub-tasks to duplicate (max 500)")); }
                    let child = tasks::get_task(&db, kid)?;
                    let copy = copy_task(&db, group_id, actor.id, &child, target, Some(new_parent), child.title.clone())?;
                    created.push(copy);
                    queue.push((kid, copy));
                }
            }
        }
        let mut all = announce_created(&state, &db, group_id, actor.id, &created)?;
        let task = all.remove(0);
        Ok(Json(DuplicateOutput { task, subtasks: all }))
    }).await
}

// ---------------------------------------------------------------------------------------------
// Export
// ---------------------------------------------------------------------------------------------

/// Plain text of a TipTap document: blocks on their own lines, list items prefixed `- `, task
/// items `[ ]`/`[x]`, mentions `@Name`. Non-JSON descriptions fall back to tag-stripped text.
pub fn doc_to_text(doc: &str) -> String {
    fn walk(n: &Value, out: &mut String) {
        let ty = n.get("type").and_then(Value::as_str);
        match ty {
            Some("text") => { out.push_str(n.get("text").and_then(Value::as_str).unwrap_or_default()); return; }
            Some("mention") => {
                out.push('@');
                out.push_str(n.get("attrs").and_then(|a| a.get("label")).and_then(Value::as_str).unwrap_or("someone"));
                return;
            }
            Some("hardBreak") => { out.push('\n'); return; }
            Some("horizontalRule") => { out.push_str("---\n"); return; }
            Some("listItem") => out.push_str("- "),
            Some("taskItem") => out.push_str(if n.get("attrs").and_then(|a| a.get("checked")).and_then(Value::as_bool) == Some(true) { "[x] " } else { "[ ] " }),
            _ => {}
        }
        if let Some(children) = n.get("content").and_then(Value::as_array) { for c in children { walk(c, out); } }
        let empty_paragraph = ty == Some("paragraph") && n.get("content").and_then(Value::as_array).is_none_or(|c| c.is_empty());
        if matches!(ty, Some("paragraph" | "heading" | "codeBlock" | "blockquote" | "listItem" | "taskItem")) && (empty_paragraph || !out.ends_with('\n')) { out.push('\n'); }
    }
    if doc.is_empty() { return String::new(); }
    match serde_json::from_str::<Value>(doc) {
        Ok(v) if v.is_object() => { let mut out = String::new(); walk(&v, &mut out); out.trim().to_string() }
        _ => crate::inbox::plain_text(doc),
    }
}

/// Plain text → TipTap document JSON (one paragraph per line); empty text → `""`.
pub fn text_to_doc(text: &str) -> String {
    let normalized = text.replace("\r\n", "\n").replace('\r', "\n");
    let trimmed = normalized.trim();
    if trimmed.is_empty() { return String::new(); }
    let content: Vec<Value> = trimmed.split('\n').map(|line| {
        if line.trim().is_empty() { json!({"type":"paragraph"}) } else { json!({"type":"paragraph","content":[{"type":"text","text":line}]}) }
    }).collect();
    json!({"type":"doc","content":content}).to_string()
}

/// Spreadsheet formula injection guard: a cell that starts with `= + - @` (or a tab / CR) gets a
/// single quote prepended, so Excel/Sheets show it as text instead of evaluating it.
pub fn safe_cell(s: &str) -> Cow<'_, str> {
    if s.starts_with(['=', '+', '-', '@', '\t', '\r']) { Cow::Owned(format!("'{s}")) } else { Cow::Borrowed(s) }
}
fn csv_cell(s: &str) -> String {
    let s = safe_cell(s);
    if s.contains([',', '"', '\n', '\r']) || s.starts_with(' ') || s.ends_with(' ') { format!("\"{}\"", s.replace('"', "\"\"")) } else { s.into_owned() }
}
fn csv_line(cells: &[String]) -> String { cells.iter().map(|c| csv_cell(c)).collect::<Vec<_>>().join(",") }

fn value_text(v: &Value) -> String {
    match v {
        Value::Null => String::new(),
        Value::String(s) => s.clone(),
        Value::Bool(b) => b.to_string(),
        Value::Array(a) => a.iter().map(value_text).collect::<Vec<_>>().join(", "),
        other => other.to_string(),
    }
}

struct ExportRow { task: Task, key: String, state: String, assignee: String, labels: Vec<String>, parent_key: String, fields: Vec<Value> }
struct ExportData { project_name: String, identifier: String, description: String, states: Vec<ProjectState>, fields: Vec<Field>, rows: Vec<ExportRow> }

/// People are exported by email, except for Clients, who get names (they never see other
/// members' email addresses, see `restrict_members_for_client` in main.rs).
fn load_export(db: &Connection, group_id: i64, project_id: i64, emails_visible: bool) -> Result<ExportData, ApiError> {
    let (project_name, identifier, description): (String, String, String) =
        db.query_row("SELECT name,identifier,description FROM projects WHERE id=?", [project_id], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))?;
    let state_list = states::states_of(db, project_id)?;
    let fields = project_fields(db, project_id)?;
    let labels: HashMap<i64, String> = db.prepare("SELECT id,name FROM labels WHERE group_id=?")?
        .query_map([group_id], |r| Ok((r.get(0)?, r.get(1)?)))?.collect::<rusqlite::Result<_>>()?;
    let mut emails: HashMap<i64, String> = HashMap::new();
    let mut email_of = |db: &Connection, id: i64| -> Result<String, ApiError> {
        if let Some(e) = emails.get(&id) { return Ok(e.clone()); }
        let sql = if emails_visible { "SELECT email FROM members WHERE id=?" } else { "SELECT name FROM members WHERE id=?" };
        let e: String = db.query_row(sql, [id], |r| r.get(0)).optional()?.unwrap_or_default();
        emails.insert(id, e.clone());
        Ok(e)
    };
    let mut all = tasks::list_tasks(db, [project_id], false)?;
    all.sort_by_key(|t| (t.seq, t.id));
    let seq_of: HashMap<i64, i64> = all.iter().map(|t| (t.id, t.seq)).collect();
    let mut rows = Vec::with_capacity(all.len());
    for task in all {
        let state = state_list.iter().find(|s| Some(s.id) == task.state_id).map(|s| s.name.clone()).unwrap_or_else(|| tasks::status_label(&task.status).to_string());
        let assignee = match task.assignee_id { Some(m) => email_of(db, m)?, None => String::new() };
        let label_names: Vec<String> = task.label_ids.iter().filter_map(|l| labels.get(l).cloned()).collect();
        let parent_key = task.parent_id.and_then(|p| seq_of.get(&p)).map(|s| key_label(&identifier, *s)).unwrap_or_default();
        let mut values = Vec::with_capacity(fields.len());
        for f in &fields {
            let raw = task.fields.get(&f.id.to_string());
            values.push(match raw {
                None => Value::Null,
                Some(v) => match f.kind.as_str() {
                    "select" => v.as_str().and_then(|id| f.options.iter().find(|o| o.id == id)).map(|o| Value::String(o.label.clone())).unwrap_or(Value::Null),
                    "multi_select" => Value::Array(v.as_array().map(|a| a.iter().filter_map(|x| x.as_str()).filter_map(|id| f.options.iter().find(|o| o.id == id)).map(|o| Value::String(o.label.clone())).collect()).unwrap_or_default()),
                    "person" => match v.as_i64() { Some(m) => Value::String(email_of(db, m)?), None => Value::Null },
                    "duration" => v.as_u64().map(|m| Value::String(tasks::format_duration(m))).unwrap_or(Value::Null),
                    _ => v.clone(),
                },
            });
        }
        rows.push(ExportRow { key: key_label(&identifier, task.seq), task, state, assignee, labels: label_names, parent_key, fields: values });
    }
    Ok(ExportData { project_name, identifier, description, states: state_list, fields, rows })
}

const BUILTIN_HEADERS: [&str; 12] = ["Key", "Title", "Description", "Status", "Priority", "Assignee", "Start date", "Due date", "Labels", "Parent", "Created", "Completed"];

fn export_csv(d: &ExportData) -> String {
    let mut headers: Vec<String> = BUILTIN_HEADERS.iter().map(|h| h.to_string()).collect();
    for f in &d.fields {
        let clash = headers.iter().any(|h| h.eq_ignore_ascii_case(&f.name));
        headers.push(if clash { format!("{} (property)", f.name) } else { f.name.clone() });
    }
    let mut out = String::from("\u{feff}"); // BOM: Excel needs it to read UTF-8
    out.push_str(&csv_line(&headers));
    out.push_str("\r\n");
    for r in &d.rows {
        let t = &r.task;
        let mut cells = vec![
            r.key.clone(), t.title.clone(), doc_to_text(&t.description), r.state.clone(), t.priority.clone(), r.assignee.clone(),
            t.start_date.clone().unwrap_or_default(), t.due_date.clone().unwrap_or_default(), r.labels.join(", "), r.parent_key.clone(),
            t.created_at.clone(), t.completed_at.clone().unwrap_or_default(),
        ];
        cells.extend(r.fields.iter().map(value_text));
        out.push_str(&csv_line(&cells));
        out.push_str("\r\n");
    }
    out
}

fn export_json(db: &Connection, d: &ExportData) -> Result<String, ApiError> {
    let exported_at: String = db.query_row("SELECT datetime('now')", [], |r| r.get(0))?;
    let tasks_json: Vec<Value> = d.rows.iter().map(|r| {
        let t = &r.task;
        let fields: Map<String, Value> = d.fields.iter().zip(&r.fields).filter(|(_, v)| !v.is_null()).map(|(f, v)| (f.name.clone(), v.clone())).collect();
        json!({
            "key": r.key, "title": t.title, "description": doc_to_text(&t.description),
            "description_doc": serde_json::from_str::<Value>(&t.description).ok().filter(Value::is_object),
            "status": t.status, "state": r.state, "priority": t.priority, "assignee": r.assignee,
            "start_date": t.start_date, "due_date": t.due_date, "labels": r.labels, "parent": r.parent_key,
            "created_at": t.created_at, "completed_at": t.completed_at, "fields": fields,
        })
    }).collect();
    let body = json!({
        "format": "arnotes-project", "version": 1, "exported_at": exported_at,
        "project": {"name": d.project_name, "identifier": d.identifier, "description": d.description},
        "states": d.states.iter().map(|s| json!({"name": s.name, "category": s.category, "color": s.color})).collect::<Vec<_>>(),
        "properties": d.fields.iter().map(|f| json!({"name": f.name, "kind": f.kind, "options": f.options})).collect::<Vec<_>>(),
        "tasks": tasks_json,
    });
    Ok(serde_json::to_string_pretty(&body).unwrap_or_default())
}

#[derive(Deserialize)]
struct ExportQuery { #[serde(default)] format: Option<String> }

/// `GET /projects/{id}/export?format=csv|json` (project viewer+) → file download. Trashed tasks and
/// comments are never exported. CSV cells that could be read as formulas are quote-prefixed.
async fn export(State(state): State<AppState>, headers: HeaderMap, Path(project_id): Path<i64>, Query(q): Query<ExportQuery>) -> Result<Response, ApiError> {
    let (actor, group_id, role) = active_group(&state, &headers)?;
    let as_json = match q.format.as_deref().unwrap_or("csv") {
        "csv" => false,
        "json" => true,
        _ => return Err(bad_request("format must be csv or json")),
    };
    state.read(move |db| {
        access::require_project(db, actor.id, group_id, &role, project_id, ProjectRole::Viewer)?;
        let data = load_export(db, group_id, project_id, role != "Client")?;
        let (body, content_type, ext) = if as_json { (export_json(db, &data)?, "application/json; charset=utf-8", "json") } else { (export_csv(&data), "text/csv; charset=utf-8", "csv") };
        let filename = format!("{}-tasks.{ext}", data.identifier.to_lowercase().chars().filter(|c| c.is_ascii_alphanumeric()).collect::<String>());
        let mut res = body.into_response();
        let h = res.headers_mut();
        h.insert(header::CONTENT_TYPE, HeaderValue::from_static(content_type));
        h.insert(header::CONTENT_DISPOSITION, HeaderValue::from_str(&format!("attachment; filename=\"{filename}\"")).unwrap_or_else(|_| HeaderValue::from_static("attachment")));
        Ok(res)
    }).await
}

// ---------------------------------------------------------------------------------------------
// CSV import
// ---------------------------------------------------------------------------------------------

/// RFC 4180 parser (quotes, doubled quotes, CR/LF/CRLF, BOM); the delimiter (`,` `;` or tab) is
/// detected from the header line. Blank lines are skipped.
fn parse_csv(text: &str) -> Result<Vec<Vec<String>>, ApiError> {
    let text = text.strip_prefix('\u{feff}').unwrap_or(text);
    let first = text.lines().next().unwrap_or("");
    let mut best = (',', 0usize);
    for d in [',', ';', '\t'] {
        let mut in_q = false;
        let mut n = 0;
        for c in first.chars() { if c == '"' { in_q = !in_q } else if c == d && !in_q { n += 1 } }
        if n > best.1 { best = (d, n); }
    }
    let delim = best.0;
    let mut rows: Vec<Vec<String>> = Vec::new();
    let (mut row, mut field, mut in_q) = (Vec::<String>::new(), String::new(), false);
    let mut chars = text.chars().peekable();
    let end_row = |rows: &mut Vec<Vec<String>>, row: &mut Vec<String>, field: &mut String| {
        row.push(std::mem::take(field));
        let blank = row.len() == 1 && row[0].is_empty();
        let done = std::mem::take(row);
        if !blank { rows.push(done); }
    };
    while let Some(c) = chars.next() {
        if in_q {
            if c == '"' { if chars.peek() == Some(&'"') { field.push('"'); chars.next(); } else { in_q = false; } } else { field.push(c); }
            continue;
        }
        match c {
            '"' if field.is_empty() => in_q = true,
            c if c == delim => row.push(std::mem::take(&mut field)),
            '\r' => { if chars.peek() == Some(&'\n') { chars.next(); } end_row(&mut rows, &mut row, &mut field); }
            '\n' => end_row(&mut rows, &mut row, &mut field),
            c => field.push(c),
        }
        if rows.len() > MAX_IMPORT_ROWS + 1 { return Err(bad_request("Too many rows (max 5,000 per import)")); }
    }
    if in_q { return Err(bad_request("Malformed CSV: a quoted value is never closed")); }
    if !field.is_empty() || !row.is_empty() { end_row(&mut rows, &mut row, &mut field); }
    Ok(rows)
}

/// Undoes the quote prefix our own export adds to formula-like cells (`'=SUM(…)` → `=SUM(…)`).
fn unquote_cell(s: &str) -> &str {
    match s.strip_prefix('\'') { Some(rest) if rest.starts_with(['=', '+', '-', '@']) => rest, _ => s }
}

#[derive(Serialize, Deserialize, Default, Clone, Debug)]
pub struct ImportMapping {
    #[serde(default)] pub title: Option<usize>,
    #[serde(default)] pub description: Option<usize>,
    #[serde(default)] pub status: Option<usize>,
    #[serde(default)] pub priority: Option<usize>,
    #[serde(default)] pub assignee: Option<usize>,
    #[serde(default)] pub start_date: Option<usize>,
    #[serde(default)] pub due_date: Option<usize>,
    #[serde(default)] pub labels: Option<usize>,
    /// Custom property id → column index.
    #[serde(default)] pub fields: HashMap<String, usize>,
}
#[derive(Deserialize)]
struct ImportInput {
    csv: String,
    #[serde(default)] mapping: Option<ImportMapping>,
    /// Validate only: nothing is written.
    #[serde(default)] dry_run: bool,
    /// Create labels that don't exist yet (default: unknown labels are a row error).
    #[serde(default)] create_labels: bool,
}
#[derive(Serialize)]
struct RowError { row: usize, message: String }
#[derive(Serialize)]
struct ImportReport {
    columns: Vec<String>,
    sample: Vec<Vec<String>>,
    suggested: ImportMapping,
    /// Data rows in the file (blank lines excluded).
    total: usize,
    created: usize,
    skipped: usize,
    labels_created: usize,
    dry_run: bool,
    /// Rejected rows (first 200); row numbers are records of the file, the header being row 1.
    errors: Vec<RowError>,
}

fn norm_key(s: &str) -> String { s.chars().filter(|c| c.is_alphanumeric()).flat_map(|c| c.to_lowercase()).collect() }
fn norm_words(s: &str) -> String { s.replace(['_', '-'], " ").split_whitespace().collect::<Vec<_>>().join(" ").to_lowercase() }

fn suggest_mapping(headers: &[String], fields: &[Field]) -> ImportMapping {
    let keys: Vec<String> = headers.iter().map(|h| norm_key(h)).collect();
    let find = |names: &[&str]| keys.iter().position(|k| names.contains(&k.as_str()));
    let mut m = ImportMapping {
        title: find(&["title", "name", "summary", "task", "tasktitle", "subject"]),
        description: find(&["description", "details", "body", "notes", "content"]),
        status: find(&["status", "state", "stage"]),
        priority: find(&["priority", "prio"]),
        assignee: find(&["assignee", "assigneeemail", "assignedto", "owner", "email"]),
        start_date: find(&["startdate", "start", "begin"]),
        due_date: find(&["duedate", "due", "deadline", "enddate"]),
        labels: find(&["labels", "label", "tags", "tag"]),
        fields: HashMap::new(),
    };
    let taken: HashSet<usize> = [m.title, m.description, m.status, m.priority, m.assignee, m.start_date, m.due_date, m.labels].into_iter().flatten().collect();
    for f in fields {
        let name = norm_key(&f.name);
        if let Some(i) = keys.iter().enumerate().position(|(i, k)| *k == name && !taken.contains(&i)) { m.fields.insert(f.id.to_string(), i); }
    }
    m
}

enum LabelRef { Existing(i64), New(String) }
struct ParsedRow {
    title: String, description: String, state: ProjectState, priority: &'static str, assignee: Option<i64>,
    start: Option<String>, due: Option<String>, labels: Vec<LabelRef>, fields: Vec<(i64, Value)>,
}

struct Importer<'a> {
    db: &'a Connection,
    group_id: i64,
    project_id: i64,
    create_labels: bool,
    by_name: HashMap<String, ProjectState>,
    by_category: HashMap<&'static str, ProjectState>,
    fields: Vec<Field>,
    labels: HashMap<String, i64>,
    label_total: i64,
    planned_labels: HashSet<String>,
    created_labels: usize,
    members: HashMap<String, i64>,
    access: HashMap<i64, bool>,
}

impl<'a> Importer<'a> {
    fn new(db: &'a Connection, group_id: i64, project_id: i64, create_labels: bool) -> Result<Self, ApiError> {
        let mut by_name = HashMap::new();
        for s in states::states_of(db, project_id)?.into_iter().rev() { by_name.insert(norm_words(&s.name), s); } // first in workflow order wins
        let mut by_category = HashMap::new();
        for c in states::CATEGORIES { by_category.insert(c, states::state_for_category(db, project_id, c)?); }
        let labels: HashMap<String, i64> = db.prepare("SELECT id,name FROM labels WHERE group_id=? ORDER BY id DESC")?
            .query_map([group_id], |r| Ok((r.get::<_, i64>(0)?, r.get::<_, String>(1)?)))?
            .collect::<rusqlite::Result<Vec<_>>>()?.into_iter().map(|(id, n)| (n.trim().to_lowercase(), id)).collect();
        let label_total = db.query_row("SELECT COUNT(*) FROM labels WHERE group_id=?", [group_id], |r| r.get(0))?;
        // Hidden agents (agents.rs) can't be assigned, so their address is unknown to imports.
        let members: HashMap<String, i64> = db.prepare("SELECT m.email,m.id FROM members m JOIN group_members gm ON gm.member_id=m.id
            WHERE gm.group_id=?1 AND NOT EXISTS(SELECT 1 FROM agents a WHERE a.member_id=m.id AND a.group_id=?1 AND a.listed=0)")?
            .query_map([group_id], |r| Ok((r.get::<_, String>(0)?.to_lowercase(), r.get(1)?)))?.collect::<rusqlite::Result<_>>()?;
        Ok(Importer { db, group_id, project_id, create_labels, by_name, by_category, fields: project_fields(db, project_id)?, labels, label_total, planned_labels: HashSet::new(), created_labels: 0, members, access: HashMap::new() })
    }

    fn state_of(&self, raw: &str) -> Result<ProjectState, String> {
        let key = norm_words(raw);
        if key.is_empty() { return Ok(self.by_category["unstarted"].clone()); }
        if let Some(s) = self.by_name.get(&key) { return Ok(s.clone()); }
        let cat = match key.as_str() {
            "backlog" => "backlog",
            "todo" | "to do" | "open" | "new" | "not started" | "unstarted" => "unstarted",
            "in progress" | "started" | "doing" | "active" => "started",
            "in review" | "review" => "review",
            "done" | "completed" | "complete" | "closed" | "resolved" => "completed",
            "cancelled" | "canceled" | "wontfix" | "won't do" => "cancelled",
            _ => return Err(format!("Unknown status \"{raw}\"")),
        };
        Ok(self.by_category[cat].clone())
    }

    fn person(&mut self, raw: &str, what: &str) -> Result<i64, String> {
        let email = raw.trim().to_lowercase();
        let id = *self.members.get(&email).ok_or_else(|| format!("No workspace member with email \"{raw}\" ({what})"))?;
        let ok = *self.access.entry(id).or_insert_with(|| has_access(self.db, id, self.group_id, self.project_id));
        if ok { Ok(id) } else { Err(format!("{raw} has no access to this project")) }
    }

    fn date(raw: &str, what: &str) -> Result<Option<String>, String> {
        let v = raw.trim();
        if v.is_empty() { return Ok(None); }
        if tasks::validate_date(v).is_ok() { Ok(Some(v.to_string())) } else { Err(format!("Invalid {what} \"{raw}\" (use YYYY-MM-DD)")) }
    }

    fn field_value(&mut self, name: &str, kind: &str, options: &[FieldOption], raw: &str) -> Result<Option<Value>, String> {
        let v = raw.trim();
        if v.is_empty() { return Ok(None); }
        let bad = |what: &str| format!("Invalid {what} for \"{name}\": \"{raw}\"");
        Ok(Some(match kind {
            "text" => { crate::security::clean_text(v, "Text value", 10_000).map_err(|_| bad("text"))?; Value::String(v.to_string()) }
            "url" => { if v.len() > 2048 || !crate::security::safe_url(v) { return Err(bad("link (needs http://, https:// or mailto:)")); } Value::String(v.to_string()) }
            "number" => {
                let n = v.replace(',', ".").parse::<f64>().ok().filter(|n| n.is_finite()).ok_or_else(|| bad("number"))?;
                if n.fract() == 0.0 && n.abs() < 1e15 { json!(n as i64) } else { json!(n) }
            }
            // A unit is required: other tools export bare minutes, which the app grammar would read as hours.
            "duration" => json!(Some(v).filter(|v| tasks::duration_has_unit(v)).and_then(tasks::parse_duration).ok_or_else(|| bad("duration with a unit (e.g. 2h 30m, 45m or 1.5h)"))?),
            "checkbox" => match v.to_lowercase().as_str() { "true" | "yes" | "y" | "1" | "x" | "checked" => Value::Bool(true), "false" | "no" | "n" | "0" | "unchecked" => Value::Bool(false), _ => return Err(bad("checkbox")) },
            "date" => { if tasks::validate_date(v).is_err() { return Err(bad("date (use YYYY-MM-DD)")); } Value::String(v.to_string()) }
            "select" => Value::String(options.iter().find(|o| o.label.to_lowercase() == v.to_lowercase() || o.id == v).ok_or_else(|| bad("option"))?.id.clone()),
            "multi_select" => {
                let mut ids: Vec<Value> = Vec::new();
                for part in v.split([',', ';']).map(str::trim).filter(|p| !p.is_empty()) {
                    let id = options.iter().find(|o| o.label.to_lowercase() == part.to_lowercase() || o.id == part).ok_or_else(|| bad("option"))?.id.clone();
                    if !ids.contains(&Value::String(id.clone())) { ids.push(Value::String(id)); }
                }
                Value::Array(ids)
            }
            "person" => json!(self.person(v, name)?),
            _ => return Ok(None),
        }))
    }

    fn parse_row(&mut self, cells: &[String], m: &ImportMapping) -> Result<ParsedRow, String> {
        let cell = |col: Option<usize>| -> String { col.and_then(|c| cells.get(c)).map(|s| unquote_cell(s.trim()).to_string()).unwrap_or_default() };
        let title = cell(m.title).split_whitespace().collect::<Vec<_>>().join(" ");
        if title.is_empty() { return Err("Title is empty".into()); }
        crate::security::clean_line(&title, "Title", 1, MAX_TITLE).map_err(|_| format!("Title must be 1–{MAX_TITLE} characters without control characters"))?;
        let text = m.description.and_then(|c| cells.get(c)).map(|s| unquote_cell(s.trim()).to_string()).unwrap_or_default();
        crate::security::clean_text(&text, "Description", MAX_DESCRIPTION).map_err(|_| "Description is too long or contains invalid characters".to_string())?;
        let description = text_to_doc(&text);
        if description.chars().count() > MAX_DESCRIPTION { return Err("Description is too long".into()); }
        let state = self.state_of(&cell(m.status))?;
        let priority_raw = cell(m.priority);
        let priority = match norm_words(&priority_raw).as_str() {
            "" | "none" | "no priority" | "-" => "none",
            "urgent" | "critical" => "urgent",
            "high" => "high",
            "medium" | "normal" => "medium",
            "low" => "low",
            _ => return Err(format!("Unknown priority \"{priority_raw}\"")),
        };
        let assignee_raw = cell(m.assignee);
        let assignee = if assignee_raw.is_empty() { None } else { Some(self.person(&assignee_raw, "assignee")?) };
        let start = Self::date(&cell(m.start_date), "start date")?;
        let due = Self::date(&cell(m.due_date), "due date")?;
        let mut labels = Vec::new();
        let mut seen: HashSet<String> = HashSet::new();
        let mut new_names = 0;
        for name in cell(m.labels).split([',', ';', '|']).map(str::trim).filter(|n| !n.is_empty()) {
            let lower = name.to_lowercase();
            if !seen.insert(lower.clone()) { continue; }
            if seen.len() > 20 { return Err("Too many labels (max 20 per task)".into()); }
            if let Some(id) = self.labels.get(&lower) { labels.push(LabelRef::Existing(*id)); continue; }
            if !self.create_labels { return Err(format!("Unknown label \"{name}\"")); }
            crate::security::clean_line(name, "Label", 1, 50).map_err(|_| format!("Invalid label \"{name}\" (1–50 characters)"))?;
            if !self.planned_labels.contains(&lower) {
                new_names += 1;
                if self.label_total + (self.planned_labels.len() + new_names) as i64 > MAX_LABELS { return Err("Too many labels in this workspace".into()); }
            }
            labels.push(LabelRef::New(name.to_string()));
        }
        let mut fields = Vec::new();
        let mut mapped: Vec<(&String, &usize)> = m.fields.iter().collect();
        mapped.sort();
        for (fid, col) in mapped {
            let Some((id, name, kind, options)) = fid.parse::<i64>().ok().and_then(|id| self.fields.iter().find(|f| f.id == id)).map(|f| (f.id, f.name.clone(), f.kind.clone(), f.options.clone())) else { continue };
            let raw = cells.get(*col).map(|s| unquote_cell(s.trim()).to_string()).unwrap_or_default();
            if let Some(v) = self.field_value(&name, &kind, &options, &raw)? { fields.push((id, v)); }
        }
        for l in &labels { if let LabelRef::New(n) = l { self.planned_labels.insert(n.to_lowercase()); } }
        Ok(ParsedRow { title, description, state, priority, assignee, start, due, labels, fields })
    }

    fn label_id(&mut self, l: &LabelRef) -> Result<i64, ApiError> {
        match l {
            LabelRef::Existing(id) => Ok(*id),
            LabelRef::New(name) => {
                let lower = name.to_lowercase();
                if let Some(id) = self.labels.get(&lower) { return Ok(*id); }
                self.db.execute("INSERT INTO labels(group_id,name,color) VALUES(?,?,?)", params![self.group_id, name, LABEL_COLORS[self.created_labels % LABEL_COLORS.len()]])?;
                self.created_labels += 1;
                let id = self.db.last_insert_rowid();
                self.labels.insert(lower, id);
                Ok(id)
            }
        }
    }
}

/// `POST /projects/{id}/import {csv, mapping?, dry_run?, create_labels?}` (project editor+).
/// Without a `mapping` it only parses: returns the columns, a 5-row sample and a suggested mapping.
/// With one, every row is validated server-side; valid rows are created (unless `dry_run`), invalid
/// ones are skipped and reported. Limits: 1 MB body, 5,000 rows, 100 columns.
async fn import(State(state): State<AppState>, headers: HeaderMap, Path(project_id): Path<i64>, Json(input): Json<ImportInput>) -> ApiResult<ImportReport> {
    let (actor, group_id, role) = active_group(&state, &headers)?;
    let mut rows = parse_csv(&input.csv)?;
    if rows.is_empty() { return Err(bad_request("The CSV file is empty")); }
    let columns: Vec<String> = rows.remove(0).into_iter().map(|c| unquote_cell(c.trim()).to_string()).collect();
    if columns.len() > MAX_IMPORT_COLUMNS { return Err(bad_request("Too many columns (max 100)")); }
    if rows.len() > MAX_IMPORT_ROWS { return Err(bad_request("Too many rows (max 5,000 per import)")); }
    if let Some(m) = &input.mapping {
        if m.title.is_none() { return Err(bad_request("Choose the column that holds the task title")); }
        let cols = [m.title, m.description, m.status, m.priority, m.assignee, m.start_date, m.due_date, m.labels].into_iter().flatten().chain(m.fields.values().copied());
        if cols.into_iter().any(|c| c >= columns.len()) { return Err(bad_request("The mapping refers to a column that does not exist")); }
    }
    // Parsing and dry runs only read: they must not hold up everyone's writes (the import dialog
    // sends one per change of the mapping).
    let writes = input.mapping.is_some() && !input.dry_run;
    let st = state.clone();
    let run = move |db: &Connection| {
        access::require_project(db, actor.id, group_id, &role, project_id, ProjectRole::Editor)?;
        // Creating missing labels changes the workspace's label set (labels are workspace-wide).
        if input.create_labels { crate::agents::require_workspace_wide(db, group_id, actor.id)?; }
        let fields = project_fields(db, project_id)?;
        let mut report = ImportReport {
            sample: rows.iter().take(5).cloned().collect(), suggested: suggest_mapping(&columns, &fields), total: rows.len(),
            columns, created: 0, skipped: 0, labels_created: 0, dry_run: input.dry_run, errors: Vec::new(),
        };
        let Some(mapping) = input.mapping else { return Ok(Json(report)); };
        if mapping.fields.keys().any(|k| k.parse::<i64>().map_or(true, |id| !fields.iter().any(|f| f.id == id))) {
            return Err(bad_request("The mapping refers to a property that is not in this project"));
        }
        let mut imp = Importer::new(db, group_id, project_id, input.create_labels)?;
        let mut created_ids: Vec<i64> = Vec::new();
        for (i, cells) in rows.iter().enumerate() {
            match imp.parse_row(cells, &mapping) {
                Err(message) => {
                    report.skipped += 1;
                    if report.errors.len() < MAX_REPORTED_ERRORS { report.errors.push(RowError { row: i + 2, message }); }
                }
                Ok(row) => {
                    report.created += 1;
                    if input.dry_run { continue; }
                    let mut label_ids = Vec::new();
                    for l in &row.labels { label_ids.push(imp.label_id(l)?); }
                    let id = insert_task(db, &NewTask {
                        project_id, parent_id: None, title: row.title, description: row.description, state: row.state, priority: row.priority.to_string(),
                        assignee_id: row.assignee, start_date: row.start, due_date: row.due, label_ids, fields: row.fields, created_by: actor.id,
                        estimate: None, cycle_id: None,
                    })?;
                    record_event(db, id, actor.id, "created from a CSV import")?;
                    created_ids.push(id);
                }
            }
        }
        report.labels_created = if input.dry_run { imp.planned_labels.len() } else { imp.created_labels };
        if !input.dry_run && !created_ids.is_empty() {
            // One event (clients refetch) instead of thousands of task_changed frames.
            st.emit(json!({"type":"tasks_imported","group_id":group_id,"project_id":project_id,"count":created_ids.len(),"actor_id":actor.id}));
        }
        Ok(Json(report))
    };
    if writes { state.write_tx(run).await } else { state.read(run).await }
}

/// Test hook for integration tests (the parser is private).
#[cfg(test)]
pub fn tests_parse_csv(text: &str) -> Vec<Vec<String>> { parse_csv(text).unwrap() }

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn csv_parser_handles_quotes_newlines_and_delimiters() {
        let rows = parse_csv("\u{feff}a,b,c\r\n1,\"x, \"\"y\"\"\",3\n\n\"multi\nline\",,z").unwrap();
        assert_eq!(rows, vec![vec!["a", "b", "c"], vec!["1", "x, \"y\"", "3"], vec!["multi\nline", "", "z"]]);
        assert_eq!(parse_csv("a;b\n1;2").unwrap()[1], vec!["1", "2"]);
        assert_eq!(parse_csv("a\tb\n1\t2").unwrap()[1], vec!["1", "2"]);
        assert!(parse_csv("a,b\n\"open,1").is_err());
    }

    #[test]
    fn cells_are_formula_safe_and_round_trip() {
        assert_eq!(csv_cell("=1+1"), "'=1+1");
        assert_eq!(csv_cell("+SUM(A1)"), "'+SUM(A1)");
        assert_eq!(csv_cell("-2"), "'-2");
        assert_eq!(csv_cell("@cmd"), "'@cmd");
        assert_eq!(csv_cell("plain"), "plain");
        assert_eq!(csv_cell("a,b"), "\"a,b\"");
        assert_eq!(unquote_cell("'=1+1"), "=1+1");
        assert_eq!(unquote_cell("'quoted"), "'quoted");
    }

    #[test]
    fn dates_and_text_conversion() {
        let real = |s| tasks::validate_date(s).is_ok();
        assert!(real("2028-02-29") && real("2000-02-29") && real("2026-12-31"));
        for bad in ["2027-02-29", "2100-02-29", "2026-04-31", "2026-13-01", "2026-00-10", "2026-01-00", "2026-1-01", "26-01-011", "2026/01/01", "2026-01-0é", ""] { assert!(!real(bad), "{bad}"); }
        let doc = text_to_doc("one\n\ntwo");
        assert_eq!(doc_to_text(&doc), "one\n\ntwo");
        assert_eq!(text_to_doc("  "), "");
    }
}
