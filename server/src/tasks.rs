// Task CRUD, subtasks, custom field values, labels-on-tasks, activity (notes/events) and comments.
use axum::{extract::{Path, State}, http::{HeaderMap, StatusCode}, Json};
use rusqlite::{params, Connection, OptionalExtension};
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet};

use crate::{
    access::{self, ProjectRole}, active_group, bad_request, employee, not_found,
    AppState, ApiError, ApiResult, Field, FieldOption,
};

pub const STATUSES: [&str; 6] = ["backlog", "todo", "in_progress", "in_review", "done", "cancelled"];
pub const PRIORITIES: [&str; 5] = ["urgent", "high", "medium", "low", "none"];
const MONTHS: [&str; 12] = ["Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec"];

pub fn status_label(s: &str) -> &'static str {
    match s { "backlog" => "Backlog", "todo" => "To do", "in_progress" => "In progress", "in_review" => "In review", "done" => "Done", "cancelled" => "Cancelled", _ => "Unknown" }
}
fn priority_label(s: &str) -> &'static str {
    match s { "urgent" => "Urgent", "high" => "High", "medium" => "Medium", "low" => "Low", "none" => "None", _ => "Unknown" }
}
fn format_date(s: &str) -> String {
    let parts: Vec<&str> = s.split('-').collect();
    if parts.len() != 3 { return s.to_string(); }
    let (Ok(month), Ok(day)) = (parts[1].parse::<usize>(), parts[2].parse::<usize>()) else { return s.to_string(); };
    if month == 0 || month > 12 { return s.to_string(); }
    format!("{} {}", MONTHS[month - 1], day)
}
pub const MAX_TITLE: usize = 500;
pub const MAX_DESCRIPTION: usize = 200_000;

/// Largest value of a `duration` property, in minutes (100 000 hours).
pub const MAX_DURATION_MINUTES: u64 = 6_000_000;

/// Parses a duration typed by a person: "2h 30m", "2h30m", "200h", "45m", "1.5h", "2 hours 5 min",
/// "2:30" (h:mm) or a bare number of hours ("2"). Case and whitespace are ignored, a comma works as
/// decimal separator. Returns whole minutes; `None` when it isn't a duration or is out of range.
/// Mirrors `parseDuration` in src/lib/duration.ts.
/// Whether duration text names its unit (`2h`, `45m`, `2:30`). A bare number is hours in the app's
/// grammar, which surprises imports and agents that mean minutes, so those callers require a unit.
pub fn duration_has_unit(input: &str) -> bool { input.chars().any(|c| c == ':' || c.is_alphabetic()) }

pub fn parse_duration(input: &str) -> Option<u64> {
    let s: String = input.chars().filter(|c| !c.is_whitespace()).collect::<String>().to_lowercase().replace(',', ".");
    if s.is_empty() { return None; }
    // A decimal number at the start of `s`: `12`, `1.5`, `.5` (not `2.`).
    fn number(s: &str) -> Option<(f64, &str)> {
        let int = s.bytes().take_while(u8::is_ascii_digit).count();
        let mut end = int;
        if s[end..].starts_with('.') {
            let frac = s[end + 1..].bytes().take_while(u8::is_ascii_digit).count();
            if frac == 0 { return None; }
            end += 1 + frac;
        }
        if end == 0 { return None; }
        Some((s[..end].parse().ok()?, &s[end..]))
    }
    fn unit<'a>(s: &'a str, names: &[&str]) -> Option<&'a str> { names.iter().find_map(|n| s.strip_prefix(n)) }
    const HOURS: [&str; 5] = ["hours", "hour", "hrs", "hr", "h"];
    const MINUTES: [&str; 5] = ["minutes", "minute", "mins", "min", "m"];
    let minutes = if let Some((h, m)) = s.split_once(':') {
        let digits = |p: &str| !p.is_empty() && p.bytes().all(|b| b.is_ascii_digit());
        if !digits(h) || m.len() != 2 || !digits(m) { return None; }
        let m: f64 = m.parse().ok()?;
        if m >= 60.0 { return None; }
        h.parse::<f64>().ok()? * 60.0 + m
    } else {
        let (n, rest) = number(&s)?;
        if rest.is_empty() { n * 60.0 }
        else if let Some(rest) = unit(rest, &HOURS) {
            if rest.is_empty() { n * 60.0 } else {
                let (m, rest) = number(rest)?;
                if !unit(rest, &MINUTES)?.is_empty() { return None; }
                n * 60.0 + m
            }
        } else if unit(rest, &MINUTES)?.is_empty() { n } else { return None }
    };
    let minutes = minutes.round();
    (minutes.is_finite() && (0.0..=MAX_DURATION_MINUTES as f64).contains(&minutes)).then_some(minutes as u64)
}

/// 150 → "2h 30m", 120 → "2h", 45 → "45m", 0 → "0m". Mirrors `formatDuration` in src/lib/duration.ts.
pub fn format_duration(minutes: u64) -> String {
    match (minutes / 60, minutes % 60) {
        (0, m) => format!("{m}m"),
        (h, 0) => format!("{h}h"),
        (h, m) => format!("{h}h {m}m"),
    }
}
pub fn validate_date(s: &str) -> Result<(), ApiError> {
    let b = s.as_bytes();
    let ok = s.len() == 10 && b[4] == b'-' && b[7] == b'-'
        && s[0..4].bytes().all(|c| c.is_ascii_digit())
        && s[5..7].bytes().all(|c| c.is_ascii_digit())
        && s[8..10].bytes().all(|c| c.is_ascii_digit())
        && s[5..7].parse::<u32>().is_ok_and(|m| (1..=12).contains(&m))
        && s[8..10].parse::<u32>().is_ok_and(|d| (1..=31).contains(&d));
    if ok { Ok(()) } else { Err(bad_request("Dates must be in YYYY-MM-DD format")) }
}

#[derive(Debug, Serialize)]
pub struct Task {
    pub id: i64,
    pub project_id: i64,
    pub seq: i64,
    pub parent_id: Option<i64>,
    pub title: String,
    pub description: String,
    pub status: String,
    pub priority: String,
    pub assignee_id: Option<i64>,
    pub start_date: Option<String>,
    pub due_date: Option<String>,
    pub position: f64,
    #[serde(default)]
    pub label_ids: Vec<i64>,
    #[serde(default)]
    pub fields: serde_json::Map<String, serde_json::Value>,
    pub created_by: Option<i64>,
    pub created_at: String,
    pub updated_at: String,
    pub completed_at: Option<String>,
    /// Number of file attachments (attachments.rs).
    pub attachments: i64,
    /// Workflow state (states.rs); `status` is the legacy status of this state's category.
    pub state_id: Option<i64>,
    /// Estimate on the project's scale (cycles.rs); null = none.
    pub estimate: Option<i64>,
    /// Cycle / sprint of the same project (cycles.rs).
    pub cycle_id: Option<i64>,
    /// Workspace snapshot only (`summarize_descriptions`): the description is sent as "" and this
    /// says whether the task has one (the task panel loads it with `GET /tasks/{id}`).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub has_description: Option<bool>,
    /// Workspace snapshot only: `[done, total]` of the left-out description's checklist (absent = none).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub checklist: Option<[i64; 2]>,
}

#[derive(Debug, Serialize)]
pub struct ActivityItem { pub id: i64, pub task_id: i64, pub member_id: Option<i64>, pub content: String, pub kind: String, pub created_at: String }
#[derive(Serialize)]
pub struct Activity { pub updates: Vec<ActivityItem>, pub comments: Vec<crate::comments::Comment> }

#[derive(Deserialize)]
pub struct ContentInput { pub content: String }
#[derive(Serialize)]
pub struct ContentOutput { pub content: String }

fn task_row(row: &rusqlite::Row) -> rusqlite::Result<Task> {
    Ok(Task {
        id: row.get(0)?, project_id: row.get(1)?, seq: row.get(2)?, parent_id: row.get(3)?,
        title: row.get(4)?, description: row.get(5)?, status: row.get(6)?, priority: row.get(7)?,
        assignee_id: row.get(8)?, start_date: row.get(9)?, due_date: row.get(10)?, position: row.get(11)?,
        label_ids: Vec::new(), fields: serde_json::Map::new(), attachments: 0,
        created_by: row.get(12)?, created_at: row.get(13)?, updated_at: row.get(14)?, completed_at: row.get(15)?,
        state_id: row.get(16)?, estimate: row.get(17)?, cycle_id: row.get(18)?,
        has_description: None, checklist: None,
    })
}

/// Checklist progress of a TipTap description (`taskItem` nodes, `attrs.checked`), like the
/// frontend's `checklistProgress`; None without a checklist (or for legacy non-JSON text).
pub fn checklist_of(description: &str) -> Option<[i64; 2]> {
    if !description.contains("taskItem") { return None; }
    fn walk(node: &serde_json::Value, acc: &mut [i64; 2]) {
        if node.get("type").and_then(|t| t.as_str()) == Some("taskItem") {
            acc[1] += 1;
            if node.pointer("/attrs/checked").and_then(|c| c.as_bool()) == Some(true) { acc[0] += 1; }
        }
        if let Some(children) = node.get("content").and_then(|c| c.as_array()) { for c in children { walk(c, acc); } }
    }
    let doc: serde_json::Value = serde_json::from_str(description).ok()?;
    let mut acc = [0, 0];
    walk(&doc, &mut acc);
    (acc[1] > 0).then_some(acc)
}

/// For the workspace snapshot: drops each description (45% of the payload with real content),
/// keeping what lists and cards show — `has_description` and the checklist counts.
pub fn summarize_descriptions(tasks: &mut [Task]) {
    for t in tasks {
        t.checklist = checklist_of(&t.description);
        t.has_description = Some(!t.description.is_empty());
        t.description = String::new();
    }
}

/// `GET /tasks/{id}`: one live task in full (incl. its description, which the snapshot leaves out).
pub async fn get_task_handler(State(state): State<AppState>, headers: HeaderMap, Path(id): Path<i64>) -> ApiResult<Task> {
    let (actor, group_id, role) = active_group(&state, &headers)?;
    state.read(move |db| Ok(access::require_task(db, actor.id, group_id, &role, id, ProjectRole::Viewer)?.0)).await.map(Json)
}
const TASK_COLUMNS: &str = "id,project_id,seq,parent_id,title,description,status,priority,assignee_id,start_date,due_date,position,created_by,created_at,updated_at,completed_at,state_id,estimate,cycle_id";

pub fn get_task(db: &Connection, id: i64) -> Result<Task, ApiError> {
    let mut task = db
        .query_row(&format!("SELECT {TASK_COLUMNS} FROM tasks WHERE id=?"), [id], task_row)
        .optional()?
        .ok_or_else(not_found)?;
    task.label_ids = db.prepare("SELECT label_id FROM task_labels WHERE task_id=? ORDER BY label_id")?
        .query_map([id], |r| r.get(0))?.collect::<rusqlite::Result<Vec<_>>>()?;
    let mut fields = serde_json::Map::new();
    let mut stmt = db.prepare("SELECT field_id,value FROM task_field_values WHERE task_id=?")?;
    for row in stmt.query_map([id], |r| Ok((r.get::<_, i64>(0)?, r.get::<_, String>(1)?)))? {
        let (fid, val) = row?;
        if let Ok(v) = serde_json::from_str::<serde_json::Value>(&val) { fields.insert(fid.to_string(), v); }
    }
    task.fields = fields;
    task.attachments = db.query_row("SELECT COUNT(*) FROM attachments WHERE task_id=?", [id], |r| r.get(0))?;
    Ok(task)
}

/// Like `get_task`, but tasks in the trash (trash.rs) are 404.
pub fn get_live_task(db: &Connection, id: i64) -> Result<Task, ApiError> {
    if crate::trash::is_deleted(db, id)? { return Err(not_found()); }
    get_task(db, id)
}

/// All tasks for a group's projects, with `label_ids` and `fields` populated in bulk.
pub fn list_tasks_for_group(db: &Connection, group_id: i64) -> Result<Vec<Task>, ApiError> {
    let mut tasks: Vec<Task> = db
        .prepare(&format!("SELECT t.id,t.project_id,t.seq,t.parent_id,t.title,t.description,t.status,t.priority,t.assignee_id,t.start_date,t.due_date,t.position,t.created_by,t.created_at,t.updated_at,t.completed_at,t.state_id,t.estimate,t.cycle_id FROM tasks t JOIN projects p ON p.id=t.project_id WHERE p.group_id=? AND t.deleted_at IS NULL ORDER BY t.project_id,t.position,t.id"))?
        .query_map([group_id], task_row)?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    let mut label_map: HashMap<i64, Vec<i64>> = HashMap::new();
    {
        let mut stmt = db.prepare("SELECT tl.task_id,tl.label_id FROM task_labels tl JOIN tasks t ON t.id=tl.task_id JOIN projects p ON p.id=t.project_id WHERE p.group_id=?")?;
        for row in stmt.query_map([group_id], |r| Ok((r.get::<_, i64>(0)?, r.get::<_, i64>(1)?)))? {
            let (tid, lid) = row?;
            label_map.entry(tid).or_default().push(lid);
        }
    }
    let mut field_map: HashMap<i64, serde_json::Map<String, serde_json::Value>> = HashMap::new();
    {
        let mut stmt = db.prepare("SELECT v.task_id,v.field_id,v.value FROM task_field_values v JOIN tasks t ON t.id=v.task_id JOIN projects p ON p.id=t.project_id WHERE p.group_id=?")?;
        for row in stmt.query_map([group_id], |r| Ok((r.get::<_, i64>(0)?, r.get::<_, i64>(1)?, r.get::<_, String>(2)?)))? {
            let (tid, fid, val) = row?;
            if let Ok(v) = serde_json::from_str::<serde_json::Value>(&val) { field_map.entry(tid).or_default().insert(fid.to_string(), v); }
        }
    }
    let attachment_counts: HashMap<i64, i64> = db
        .prepare("SELECT a.task_id,COUNT(*) FROM attachments a JOIN tasks t ON t.id=a.task_id JOIN projects p ON p.id=t.project_id WHERE p.group_id=? GROUP BY a.task_id")?
        .query_map([group_id], |r| Ok((r.get(0)?, r.get(1)?)))?.collect::<rusqlite::Result<_>>()?;
    for task in &mut tasks {
        task.label_ids = label_map.remove(&task.id).unwrap_or_default();
        task.fields = field_map.remove(&task.id).unwrap_or_default();
        task.attachments = attachment_counts.get(&task.id).copied().unwrap_or(0);
    }
    Ok(tasks)
}

fn label_group(db: &Connection, label_id: i64, group_id: i64) -> Result<(), ApiError> {
    let exists: bool = db.query_row("SELECT EXISTS(SELECT 1 FROM labels WHERE id=? AND group_id=?)", params![label_id, group_id], |r| r.get(0))?;
    if exists { Ok(()) } else { Err(not_found()) }
}
fn label_name(db: &Connection, label_id: i64) -> Result<String, ApiError> {
    db.query_row("SELECT name FROM labels WHERE id=?", [label_id], |r| r.get(0)).optional()?.ok_or_else(not_found)
}
fn member_name(db: &Connection, member_id: i64) -> Result<String, ApiError> {
    db.query_row("SELECT name FROM members WHERE id=?", [member_id], |r| r.get(0)).optional()?.ok_or_else(not_found)
}
fn project_name(db: &Connection, project_id: i64) -> Result<String, ApiError> {
    db.query_row("SELECT name FROM projects WHERE id=?", [project_id], |r| r.get(0)).optional()?.ok_or_else(not_found)
}
pub fn get_field(db: &Connection, id: i64) -> Result<Field, ApiError> {
    db.query_row("SELECT id,project_id,name,kind,options,position FROM fields WHERE id=?", [id], field_row).optional()?.ok_or_else(not_found)
}
/// A body-supplied object (field, state, parent task, cycle) that lives in `owner_project` must be
/// in `project_id`. Objects of another workspace are 404 like unknown ids (no existence oracle);
/// objects of another project of the same workspace get the `mismatch` 400.
pub fn require_same_project(db: &Connection, owner_project: i64, group_id: i64, project_id: i64, mismatch: &str) -> Result<(), ApiError> {
    if owner_project == project_id { return Ok(()); }
    crate::resource_group(db, owner_project, group_id)?;
    Err(bad_request(mismatch))
}
pub fn field_row(row: &rusqlite::Row) -> rusqlite::Result<Field> {
    let options_text: String = row.get(4)?;
    let options: Vec<FieldOption> = serde_json::from_str(&options_text).unwrap_or_default();
    Ok(Field { id: row.get(0)?, project_id: row.get(1)?, name: row.get(2)?, kind: row.get(3)?, options, position: row.get(5)? })
}

/// A NEW person-field value must also be assignable (not a hidden agent, unless it is the actor).
fn require_new_person(db: &Connection, field: &Field, group_id: i64, value: &serde_json::Value, actor_id: i64) -> Result<(), ApiError> {
    match (field.kind.as_str(), value.as_i64()) {
        ("person", Some(n)) => access::require_assignable(db, n, group_id, field.project_id, actor_id),
        _ => Ok(()),
    }
}

pub fn validate_field_value(field: &Field, group_id: i64, db: &Connection, value: &serde_json::Value) -> Result<(), ApiError> {
    match field.kind.as_str() {
        "text" => {
            let s = value.as_str().ok_or_else(|| bad_request("Expected a text value"))?;
            crate::security::clean_text(s, "Text value", 10_000)?;
        }
        "url" => {
            let s = value.as_str().ok_or_else(|| bad_request("Expected a text value"))?;
            // Only http(s)/mailto links: the UI renders these as clickable hrefs.
            if s.len() > 2_048 || !crate::security::safe_url(s) { return Err(bad_request("Links must start with http://, https:// or mailto:")); }
        }
        "number" => { if !value.as_f64().is_some_and(f64::is_finite) { return Err(bad_request("Expected a numeric value")); } }
        "duration" => { if !value.as_u64().is_some_and(|n| n <= MAX_DURATION_MINUTES) { return Err(bad_request("Expected a duration in minutes")); } }
        "checkbox" => { if !value.is_boolean() { return Err(bad_request("Expected a boolean value")); } }
        "date" => { let s = value.as_str().ok_or_else(|| bad_request("Expected a date value"))?; validate_date(s)?; }
        "select" => {
            let s = value.as_str().ok_or_else(|| bad_request("Expected an option id"))?;
            if !field.options.iter().any(|o| o.id == s) { return Err(bad_request("Unknown option id")); }
        }
        "multi_select" => {
            let arr = value.as_array().ok_or_else(|| bad_request("Expected a list of option ids"))?;
            if arr.len() > field.options.len() { return Err(bad_request("Too many options selected")); }
            for v in arr {
                let s = v.as_str().ok_or_else(|| bad_request("Expected an option id"))?;
                if !field.options.iter().any(|o| o.id == s) { return Err(bad_request("Unknown option id")); }
            }
        }
        "person" => {
            let n = value.as_i64().ok_or_else(|| bad_request("Expected a member id"))?;
            // Any project member (viewer is fine) may be picked in a person field.
            access::require_member_access(db, n, group_id, field.project_id)?;
        }
        _ => {}
    }
    Ok(())
}

fn field_display_value(field: &Field, value: &serde_json::Value, db: &Connection) -> String {
    match field.kind.as_str() {
        "select" => field.options.iter().find(|o| Some(o.id.as_str()) == value.as_str()).map(|o| o.label.clone()).unwrap_or_else(|| value.to_string()),
        "multi_select" => value.as_array().map(|arr| arr.iter().filter_map(|v| v.as_str())
            .map(|id| field.options.iter().find(|o| o.id == id).map(|o| o.label.clone()).unwrap_or_else(|| id.to_string()))
            .collect::<Vec<_>>().join(", ")).unwrap_or_default(),
        "person" => value.as_i64().and_then(|mid| member_name(db, mid).ok()).unwrap_or_else(|| "someone".into()),
        "checkbox" => if value.as_bool() == Some(true) { "checked".into() } else { "unchecked".into() },
        "date" => value.as_str().map(format_date).unwrap_or_default(),
        "number" => value.to_string(),
        "duration" => value.as_u64().map(format_duration).unwrap_or_else(|| value.to_string()),
        _ => value.as_str().map(|s| s.to_string()).unwrap_or_else(|| value.to_string()),
    }
}

fn record_event(db: &Connection, task_id: i64, actor_id: i64, content: &str) -> rusqlite::Result<()> {
    db.execute("INSERT INTO task_updates(task_id,member_id,kind,content) VALUES(?,?,'event',?)", params![task_id, actor_id, content])?;
    Ok(())
}

#[derive(Deserialize, Default)]
pub struct TaskInput {
    pub project_id: i64,
    pub title: String,
    #[serde(default)] pub description: String,
    /// Markdown alternative to `description` (API clients): converted like MCP input. Ignored
    /// when `description` is set.
    #[serde(default)] pub description_markdown: Option<String>,
    #[serde(default)] pub status: Option<String>,
    #[serde(default)] pub priority: Option<String>,
    #[serde(default)] pub assignee_id: Option<i64>,
    #[serde(default)] pub start_date: Option<String>,
    #[serde(default)] pub due_date: Option<String>,
    #[serde(default)] pub parent_id: Option<i64>,
    #[serde(default)] pub label_ids: Option<Vec<i64>>,
    #[serde(default)] pub fields: Option<serde_json::Map<String, serde_json::Value>>,
    #[serde(default)] pub position: Option<f64>,
    /// Workflow state (wins over `status`).
    #[serde(default)] pub state_id: Option<i64>,
    /// Estimate on the project's scale; cycle of the same project (cycles.rs).
    #[serde(default)] pub estimate: Option<serde_json::Value>,
    #[serde(default)] pub cycle_id: Option<i64>,
}

pub async fn create_task(State(state): State<AppState>, headers: HeaderMap, Json(input): Json<TaskInput>) -> ApiResult<Task> {
    let (actor, group_id, role) = active_group(&state, &headers)?;
    create_task_as(&state, actor.id, group_id, role, input).await.map(Json)
}

/// `create_task` for an already authenticated member (also used by the MCP tools, mcp/tools.rs).
pub async fn create_task_as(state: &AppState, actor_id: i64, group_id: i64, role: String, mut input: TaskInput) -> Result<Task, ApiError> {
    let state = state.clone();
    if let Some(md) = input.description_markdown.take().filter(|_| input.description.is_empty()) {
        if md.chars().count() > 100_000 { return Err(bad_request("description_markdown is too long")); }
        input.description = crate::mcp::markdown::to_doc(&md, false); // task descriptions have no tables (like MCP)
    }
    let title = input.title.trim().to_string();
    if title.is_empty() { return Err(bad_request("Task title is required")); }
    crate::security::clean_line(&title, "Task title", 1, MAX_TITLE)?;
    crate::security::clean_text(&input.description, "Description", MAX_DESCRIPTION)?;
    if input.position.is_some_and(|p| !p.is_finite()) { return Err(bad_request("Invalid position")); }
    if input.label_ids.as_ref().is_some_and(|ids| ids.len() > 100) || input.fields.as_ref().is_some_and(|f| f.len() > 200) { return Err(bad_request("Too many labels or fields")); }
    let status = input.status.clone().unwrap_or_else(|| "todo".into());
    if !STATUSES.contains(&status.as_str()) { return Err(bad_request("Invalid status")); }
    let priority = input.priority.unwrap_or_else(|| "none".into());
    if !PRIORITIES.contains(&priority.as_str()) { return Err(bad_request("Invalid priority")); }
    if let Some(s) = &input.start_date { validate_date(s)?; }
    if let Some(d) = &input.due_date { validate_date(d)?; }

    state.clone().write_tx(move |db| {
        access::require_project(&db, actor_id, group_id, &role, input.project_id, ProjectRole::Editor)?;
        if let Some(id) = input.assignee_id { access::require_assignable(&db, id, group_id, input.project_id, actor_id)?; }
        let mut parent_id = None;
        if let Some(pid) = input.parent_id {
            let parent = get_live_task(&db, pid)?;
            require_same_project(&db, parent.project_id, group_id, input.project_id, "Parent must be in the same project")?;
            parent_id = Some(pid);
        }
        if let Some(ids) = &input.label_ids { for lid in ids { label_group(&db, *lid, group_id)?; } }
        if let Some(map) = &input.fields {
            for (key, value) in map {
                if value.is_null() { continue; }
                let field_id: i64 = key.parse().map_err(|_| bad_request("Invalid field id"))?;
                let field = get_field(&db, field_id)?;
                require_same_project(&db, field.project_id, group_id, input.project_id, "Field does not belong to this project")?;
                validate_field_value(&field, group_id, &db, value)?;
                require_new_person(&db, &field, group_id, value, actor_id)?;
            }
        }

        // Workflow state: explicit state_id, else the project's first state of the status' category.
        let wf_state = match input.state_id {
            Some(sid) => {
                let s = crate::states::get_state(&db, sid)?;
                require_same_project(&db, s.project_id, group_id, input.project_id, "State does not belong to this project")?;
                s
            }
            None => crate::states::state_for_category(&db, input.project_id, crate::states::category_for(&status))?,
        };
        let status = crate::states::status_for(&wf_state.category).to_string();
        let estimate = match &input.estimate { Some(v) => crate::cycles::parse_estimate(&db, input.project_id, v)?, None => None };
        if let Some(cid) = input.cycle_id { crate::cycles::assignable_cycle(&db, cid, group_id, input.project_id)?; }
        let seq: i64 = db.query_row("SELECT COALESCE(MAX(seq),0)+1 FROM tasks WHERE project_id=?", [input.project_id], |r| r.get(0))?;
        let position = match input.position {
            Some(p) => p,
            None => {
                let max: f64 = db.query_row("SELECT COALESCE(MAX(position),0) FROM tasks WHERE project_id=? AND state_id=?", params![input.project_id, wf_state.id], |r| r.get(0))?;
                max + 1024.0
            }
        };
        let completed_at: Option<String> = if matches!(status.as_str(), "done" | "cancelled") { Some(db.query_row("SELECT datetime('now')", [], |r| r.get(0))?) } else { None };
        db.execute(
            "INSERT INTO tasks(project_id,seq,parent_id,title,description,status,priority,assignee_id,start_date,due_date,position,created_by,state_id,completed_at,estimate,cycle_id) VALUES(?,?,?,?,?,?,?,?,?,?,?,?,?,?,?,?)",
            params![input.project_id, seq, parent_id, title, input.description, status, priority, input.assignee_id, input.start_date, input.due_date, position, actor_id, wf_state.id, completed_at, estimate, input.cycle_id],
        )?;
        let id = db.last_insert_rowid();
        if let Some(ids) = &input.label_ids {
            for lid in ids { db.execute("INSERT OR IGNORE INTO task_labels(task_id,label_id) VALUES(?,?)", params![id, lid])?; }
        }
        if let Some(map) = &input.fields {
            for (key, value) in map {
                if value.is_null() { continue; }
                let field_id: i64 = key.parse().unwrap();
                db.execute("INSERT INTO task_field_values(task_id,field_id,value) VALUES(?,?,?)", params![id, field_id, value.to_string()])?;
            }
        }
        let task = get_task(&db, id)?;
        state.emit(serde_json::json!({"type":"task_changed","group_id":group_id,"task_id":task.id,"project_id":task.project_id,"task":task,"actor_id":actor_id}));
        crate::inbox::on_task_created(&state, &db, group_id, actor_id, &task);
        Ok(task)
    }).await
}

/// Partial update: keys absent from the body are left untouched; explicit `null` clears a
/// nullable field. Emits one `event` activity row per meaningful change.
pub async fn patch_task(State(state): State<AppState>, headers: HeaderMap, Path(id): Path<i64>, Json(raw): Json<serde_json::Map<String, serde_json::Value>>) -> ApiResult<Task> {
    let (actor, group_id, role) = active_group(&state, &headers)?;
    patch_task_as(&state, actor.id, group_id, role, id, raw).await.map(Json)
}

/// `patch_task` for an already authenticated member (also used by the MCP tools, mcp/tools.rs).
pub async fn patch_task_as(state: &AppState, actor_id: i64, group_id: i64, role: String, id: i64, raw: serde_json::Map<String, serde_json::Value>) -> Result<Task, ApiError> {
    let state = state.clone();
    state.clone().write_tx(move |db| {
        let (old, _) = access::require_task(&db, actor_id, group_id, &role, id, ProjectRole::Editor)?;

        let mut project_id = old.project_id;
        if let Some(v) = raw.get("project_id") {
            project_id = v.as_i64().ok_or_else(|| bad_request("Invalid project_id"))?;
            // Moving a task needs editor rights on the destination as well.
            access::require_project(&db, actor_id, group_id, &role, project_id, ProjectRole::Editor)?;
        }
        let mut title = old.title.clone();
        if let Some(v) = raw.get("title") {
            title = v.as_str().ok_or_else(|| bad_request("Invalid title"))?.trim().to_string();
            if title.is_empty() { return Err(bad_request("Task title is required")); }
            crate::security::clean_line(&title, "Task title", 1, MAX_TITLE)?;
        }
        let mut description = old.description.clone();
        if let Some(v) = raw.get("description") {
            description = v.as_str().ok_or_else(|| bad_request("Invalid description"))?.to_string();
            crate::security::clean_text(&description, "Description", MAX_DESCRIPTION)?;
        }
        // Workflow state (states.rs): `state_id` wins; a bare `status` maps to the project's first state
        // of that category; moving projects maps the current category. `status` follows the state.
        let mut status = old.status.clone();
        let mut state_id = old.state_id;
        if let Some(v) = raw.get("state_id") {
            let sid = v.as_i64().ok_or_else(|| bad_request("Invalid state_id"))?;
            let s = crate::states::get_state(&db, sid)?;
            require_same_project(&db, s.project_id, group_id, project_id, "State does not belong to this project")?;
            state_id = Some(s.id);
            status = crate::states::status_for(&s.category).to_string();
        } else if let Some(v) = raw.get("status") {
            let requested = v.as_str().ok_or_else(|| bad_request("Invalid status"))?.to_string();
            if !STATUSES.contains(&requested.as_str()) { return Err(bad_request("Invalid status")); }
            if requested != old.status || project_id != old.project_id || old.state_id.is_none() {
                let s = crate::states::state_for_category(&db, project_id, crate::states::category_for(&requested))?;
                state_id = Some(s.id);
                status = crate::states::status_for(&s.category).to_string();
            }
        } else if project_id != old.project_id {
            let s = crate::states::state_for_category(&db, project_id, crate::states::category_for(&old.status))?;
            state_id = Some(s.id);
            status = crate::states::status_for(&s.category).to_string();
        }
        let mut priority = old.priority.clone();
        if let Some(v) = raw.get("priority") {
            priority = v.as_str().ok_or_else(|| bad_request("Invalid priority"))?.to_string();
            if !PRIORITIES.contains(&priority.as_str()) { return Err(bad_request("Invalid priority")); }
        }
        let mut assignee_id = old.assignee_id;
        if raw.contains_key("assignee_id") {
            let v = &raw["assignee_id"];
            assignee_id = if v.is_null() { None } else {
                let n = v.as_i64().ok_or_else(|| bad_request("Invalid assignee_id"))?;
                // Only NEW values are checked: existing assignees keep their assignment after losing access.
                if Some(n) != old.assignee_id || project_id != old.project_id { access::require_assignable(&db, n, group_id, project_id, actor_id)?; }
                Some(n)
            };
        } else if project_id != old.project_id {
            // Moved to another project: an assignee without access there is dropped (the destination's
            // members must never see, and the assignee must never be notified about, a project they can't open).
            if let Some(a) = assignee_id { if !access::member_has_project_access(&db, a, group_id, project_id)? { assignee_id = None; } }
        }
        let mut start_date = old.start_date.clone();
        if raw.contains_key("start_date") {
            let v = &raw["start_date"];
            start_date = if v.is_null() { None } else {
                let s = v.as_str().ok_or_else(|| bad_request("Invalid start_date"))?;
                validate_date(s)?;
                Some(s.to_string())
            };
        }
        let mut due_date = old.due_date.clone();
        if raw.contains_key("due_date") {
            let v = &raw["due_date"];
            due_date = if v.is_null() { None } else {
                let s = v.as_str().ok_or_else(|| bad_request("Invalid due_date"))?;
                validate_date(s)?;
                Some(s.to_string())
            };
        }
        let mut position = old.position;
        if let Some(v) = raw.get("position") { position = v.as_f64().filter(|p| p.is_finite()).ok_or_else(|| bad_request("Invalid position"))?; }
        let mut parent_id = old.parent_id;
        if raw.contains_key("parent_id") {
            let v = &raw["parent_id"];
            parent_id = if v.is_null() { None } else {
                let n = v.as_i64().ok_or_else(|| bad_request("Invalid parent_id"))?;
                if n == id { return Err(bad_request("A task cannot be its own parent")); }
                let parent = get_live_task(&db, n)?;
                require_same_project(&db, parent.project_id, group_id, project_id, "Parent must be in the same project")?;
                // Reject cycles (A -> B -> A): walk up from the new parent.
                let mut cursor = parent.parent_id;
                for _ in 0..64 {
                    let Some(ancestor) = cursor else { break };
                    if ancestor == id { return Err(bad_request("A task cannot be nested under its own subtask")); }
                    cursor = db.query_row("SELECT parent_id FROM tasks WHERE id=?", [ancestor], |r| r.get(0)).optional()?.flatten();
                }
                Some(n)
            };
        } else if project_id != old.project_id && old.parent_id.is_some() {
            // Moving a subtask to another project detaches it (parents must share the project).
            parent_id = None;
        }
        // Estimate (validated against the (new) project's scale; a move drops values that don't fit)
        // and cycle (same project, not completed; a move to another project leaves the cycle).
        let mut estimate = old.estimate;
        if let Some(v) = raw.get("estimate") {
            if Some(v) != old.estimate.map(serde_json::Value::from).as_ref() || project_id != old.project_id {
                estimate = crate::cycles::parse_estimate(&db, project_id, v)?;
            }
        } else if project_id != old.project_id {
            estimate = crate::cycles::carry_estimate(&db, project_id, estimate)?;
        }
        let mut cycle_id = old.cycle_id;
        if raw.contains_key("cycle_id") {
            let v = &raw["cycle_id"];
            cycle_id = if v.is_null() { None } else {
                let n = v.as_i64().ok_or_else(|| bad_request("Invalid cycle_id"))?;
                if Some(n) != old.cycle_id || project_id != old.project_id { crate::cycles::assignable_cycle(&db, n, group_id, project_id)?; }
                Some(n)
            };
        } else if project_id != old.project_id {
            cycle_id = None;
        }
        let label_ids: Option<Vec<i64>> = match raw.get("label_ids") {
            Some(v) => {
                let arr = v.as_array().ok_or_else(|| bad_request("Invalid label_ids"))?;
                let mut ids = Vec::new();
                for item in arr { ids.push(item.as_i64().ok_or_else(|| bad_request("Invalid label_ids"))?); }
                for lid in &ids { label_group(&db, *lid, group_id)?; }
                Some(ids)
            }
            None => None,
        };

        // Field value merge: gather (field, old_value, new_value) for validation + event text.
        let mut field_changes: Vec<(Field, Option<serde_json::Value>, Option<serde_json::Value>)> = Vec::new();
        if let Some(fields_map) = raw.get("fields").and_then(|v| v.as_object()) {
            for (key, value) in fields_map {
                let field_id: i64 = key.parse().map_err(|_| bad_request("Invalid field id"))?;
                let field = get_field(&db, field_id)?;
                require_same_project(&db, field.project_id, group_id, project_id, "Field does not belong to this project")?;
                let old_val = old.fields.get(key).cloned();
                if value.is_null() {
                    if old_val.is_some() { field_changes.push((field, old_val, None)); }
                } else {
                    validate_field_value(&field, group_id, &db, value)?;
                    if old_val.as_ref() != Some(value) {
                        require_new_person(&db, &field, group_id, value, actor_id)?;
                        field_changes.push((field, old_val, Some(value.clone())));
                    }
                }
            }
        }

        let was_terminal = matches!(old.status.as_str(), "done" | "cancelled");
        let now_terminal = matches!(status.as_str(), "done" | "cancelled");
        let completed_at = if now_terminal { if was_terminal { old.completed_at.clone() } else { Some(db.query_row("SELECT datetime('now')", [], |r| r.get::<_, String>(0))?) } } else { None };
        let mut seq = old.seq;
        if project_id != old.project_id {
            seq = db.query_row("SELECT COALESCE(MAX(seq),0)+1 FROM tasks WHERE project_id=?", [project_id], |r| r.get(0))?;
        }

        db.execute(
            "UPDATE tasks SET project_id=?,seq=?,title=?,description=?,status=?,priority=?,assignee_id=?,start_date=?,due_date=?,position=?,parent_id=?,updated_at=datetime('now'),completed_at=?,state_id=?,estimate=?,cycle_id=? WHERE id=?",
            params![project_id, seq, title, description, status, priority, assignee_id, start_date, due_date, position, parent_id, completed_at, state_id, estimate, cycle_id, id],
        )?;
        if let Some(ref ids) = label_ids {
            db.execute("DELETE FROM task_labels WHERE task_id=?", [id])?;
            for lid in ids { db.execute("INSERT OR IGNORE INTO task_labels(task_id,label_id) VALUES(?,?)", params![id, lid])?; }
        }
        if project_id != old.project_id {
            // Custom-field values follow by property name + kind (transfer.rs); sub-tasks move along.
            crate::transfer::remap_task_fields(&db, group_id, id, &old.fields, old.project_id, project_id)?;
            crate::transfer::move_descendants(&state, &db, group_id, actor_id, id, old.project_id, project_id)?;
        }
        for (field, _, new_val) in &field_changes {
            match new_val {
                Some(v) => { db.execute("INSERT INTO task_field_values(task_id,field_id,value) VALUES(?,?,?) ON CONFLICT(task_id,field_id) DO UPDATE SET value=excluded.value", params![id, field.id, v.to_string()])?; }
                None => { db.execute("DELETE FROM task_field_values WHERE task_id=? AND field_id=?", params![id, field.id])?; }
            }
        }

        // --- human-readable events -------------------------------------------------------
        let mut events: Vec<String> = Vec::new();
        if title != old.title { events.push(format!("renamed the task to \"{title}\"")); }
        if state_id != old.state_id || status != old.status {
            let (from, to) = (crate::states::state_label(&db, old.state_id, &old.status), crate::states::state_label(&db, state_id, &status));
            if from != to { events.push(format!("changed status from {from} to {to}")); }
        }
        if priority != old.priority { events.push(format!("set priority to {}", priority_label(&priority))); }
        if assignee_id != old.assignee_id {
            events.push(match assignee_id { Some(mid) => format!("assigned {}", member_name(&db, mid)?), None => "removed the assignee".to_string() });
        }
        if start_date != old.start_date {
            events.push(match &start_date { Some(d) => format!("set start date to {}", format_date(d)), None => "cleared the start date".to_string() });
        }
        if due_date != old.due_date {
            events.push(match &due_date { Some(d) => format!("set due date to {}", format_date(d)), None => "cleared the due date".to_string() });
        }
        if project_id != old.project_id { events.push(format!("moved to {}", project_name(&db, project_id)?)); }
        if estimate != old.estimate {
            events.push(match estimate { Some(n) => format!("set estimate to {n}"), None => "cleared the estimate".to_string() });
        }
        if cycle_id != old.cycle_id {
            events.push(match (old.cycle_id, cycle_id) {
                (_, Some(c)) => format!("added to cycle {}", crate::cycles::cycle_name(&db, c)),
                (Some(c), None) => format!("removed from cycle {}", crate::cycles::cycle_name(&db, c)),
                (None, None) => unreachable!(),
            });
        }
        if parent_id != old.parent_id {
            events.push(match parent_id {
                Some(pid) => format!("set parent task to {}", get_task(&db, pid)?.title),
                None => "removed the parent task".to_string(),
            });
        }
        if let Some(ref ids) = label_ids {
            let old_set: HashSet<i64> = old.label_ids.iter().cloned().collect();
            let new_set: HashSet<i64> = ids.iter().cloned().collect();
            for added in new_set.difference(&old_set) { events.push(format!("added label {}", label_name(&db, *added)?)); }
            for removed in old_set.difference(&new_set) { events.push(format!("removed label {}", label_name(&db, *removed)?)); }
        }
        for (field, _, new_val) in &field_changes {
            events.push(match new_val {
                Some(v) => format!("set {} to {}", field.name, field_display_value(field, v, &db)),
                None => format!("cleared {}", field.name),
            });
        }
        for content in &events { record_event(&db, id, actor_id, content)?; }

        let task = get_task(&db, id)?;
        state.emit(serde_json::json!({"type":"task_changed","group_id":group_id,"task_id":id,"project_id":task.project_id,"task":task,"actor_id":actor_id}));
        crate::inbox::on_task_updated(&state, &db, group_id, actor_id, &old, &task);
        Ok(task)
    }).await
}

// `DELETE /tasks/{id}` soft-deletes: see trash.rs (`trash::soft_delete`).

pub async fn activity(State(state): State<AppState>, headers: HeaderMap, Path(id): Path<i64>) -> ApiResult<Activity> {
    let (actor, group_id, role) = active_group(&state, &headers)?;
    state.read(move |db| {
        access::require_task(&db, actor.id, group_id, &role, id, ProjectRole::Viewer)?;
        let updates = db.prepare("SELECT id,task_id,member_id,content,kind,created_at FROM task_updates WHERE task_id=? ORDER BY id")?
            .query_map([id], |r| Ok(ActivityItem { id: r.get(0)?, task_id: r.get(1)?, member_id: r.get(2)?, content: r.get(3)?, kind: r.get(4)?, created_at: r.get(5)? }))?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        let comments = crate::comments::list(&db, id)?;
        Ok(Json(Activity { updates, comments }))
    }).await
}

pub async fn add_update(State(state): State<AppState>, headers: HeaderMap, Path(id): Path<i64>, Json(input): Json<ContentInput>) -> ApiResult<ActivityItem> {
    let (member, group_id, role) = active_group(&state, &headers)?;
    if input.content.trim().is_empty() { return Err(bad_request("Status update cannot be empty")); }
    if input.content.len() > 65_536 { return Err(bad_request("Status update is too long")); }
    state.clone().write(move |db| {
        let (task, _) = access::require_task(&db, member.id, group_id, &role, id, ProjectRole::Editor)?;
        db.execute("INSERT INTO task_updates(task_id,member_id,kind,content) VALUES(?,?,'note',?)", params![id, member.id, input.content.trim()])?;
        let update_id = db.last_insert_rowid();
        let update = db.query_row("SELECT id,task_id,member_id,content,kind,created_at FROM task_updates WHERE id=?", [update_id],
            |r| Ok(ActivityItem { id: r.get(0)?, task_id: r.get(1)?, member_id: r.get(2)?, content: r.get(3)?, kind: r.get(4)?, created_at: r.get(5)? }))?;
        state.emit(serde_json::json!({"type":"task_update","group_id":group_id,"task_id":id,"project_id":task.project_id,"update":update,"actor_id":member.id}));
        Ok(Json(update))
    }).await
}

// Comment create/edit/delete/reactions live in comments.rs.

pub async fn get_private_description(State(state): State<AppState>, headers: HeaderMap, Path(id): Path<i64>) -> ApiResult<ContentOutput> {
    let (actor, group_id, role) = active_group(&state, &headers)?;
    if role == "Client" { return Err(crate::forbidden()); }
    state.read(move |db| {
        access::require_task(&db, actor.id, group_id, &role, id, ProjectRole::Editor)?;
        let content = db.query_row("SELECT content FROM task_private_descriptions WHERE task_id=?", [id], |r| r.get(0)).optional()?.unwrap_or_default();
        Ok(Json(ContentOutput { content }))
    }).await
}

pub async fn put_private_description(State(state): State<AppState>, headers: HeaderMap, Path(id): Path<i64>, Json(input): Json<ContentInput>) -> ApiResult<ContentOutput> {
    let (member, group_id, role) = active_group(&state, &headers)?;
    if role == "Client" { return Err(crate::forbidden()); }
    if input.content.len() > 262_144 { return Err(bad_request("Private description is too long")); }
    state.clone().write(move |db| {
        let (task, _) = access::require_task(&db, member.id, group_id, &role, id, ProjectRole::Editor)?;
        db.execute("INSERT INTO task_private_descriptions(task_id,content) VALUES(?,?) ON CONFLICT(task_id) DO UPDATE SET content=excluded.content", params![id, input.content])?;
        state.emit(serde_json::json!({"type":"private_description_changed","group_id":group_id,"task_id":id,"project_id":task.project_id,"actor_id":member.id}));
        Ok(Json(ContentOutput { content: input.content }))
    }).await
}

// --- Labels (group-level) --------------------------------------------------------------
#[derive(Deserialize)]
pub struct LabelInput { pub name: String, pub color: String }

fn label_row(row: &rusqlite::Row) -> rusqlite::Result<crate::Label> { Ok(crate::Label { id: row.get(0)?, name: row.get(1)?, color: row.get(2)? }) }
fn get_label(db: &Connection, id: i64) -> Result<crate::Label, ApiError> {
    db.query_row("SELECT id,name,color FROM labels WHERE id=?", [id], label_row).optional()?.ok_or_else(not_found)
}

pub async fn create_label(State(state): State<AppState>, headers: HeaderMap, Json(input): Json<LabelInput>) -> ApiResult<crate::Label> {
    let actor = employee(&state, &headers)?;
    let (_, group_id, _) = active_group(&state, &headers)?;
    if input.name.trim().is_empty() { return Err(bad_request("Label name is required")); }
    let name = crate::security::clean_line(&input.name, "Label name", 1, 50)?;
    let color = crate::security::clean_color(&input.color)?;
    state.clone().write(move |db| {
        crate::agents::require_workspace_wide(&db, group_id, actor.id)?;
        let count: i64 = db.query_row("SELECT COUNT(*) FROM labels WHERE group_id=?", [group_id], |r| r.get(0))?;
        if count >= 500 { return Err(bad_request("Too many labels in this workspace")); }
        db.execute("INSERT INTO labels(group_id,name,color) VALUES(?,?,?)", params![group_id, name, color])?;
        let label = get_label(&db, db.last_insert_rowid())?;
        state.emit(serde_json::json!({"type":"label_changed","group_id":group_id,"label_id":label.id,"actor_id":actor.id}));
        Ok(Json(label))
    }).await
}
pub async fn update_label(State(state): State<AppState>, headers: HeaderMap, Path(id): Path<i64>, Json(input): Json<LabelInput>) -> ApiResult<crate::Label> {
    let actor = employee(&state, &headers)?;
    let (_, group_id, _) = active_group(&state, &headers)?;
    if input.name.trim().is_empty() { return Err(bad_request("Label name is required")); }
    let name = crate::security::clean_line(&input.name, "Label name", 1, 50)?;
    let color = crate::security::clean_color(&input.color)?;
    state.clone().write(move |db| {
        crate::agents::require_workspace_wide(&db, group_id, actor.id)?;
        label_group(&db, id, group_id)?;
        db.execute("UPDATE labels SET name=?,color=? WHERE id=?", params![name, color, id])?;
        let label = get_label(&db, id)?;
        state.emit(serde_json::json!({"type":"label_changed","group_id":group_id,"label_id":id,"actor_id":actor.id}));
        Ok(Json(label))
    }).await
}
pub async fn delete_label(State(state): State<AppState>, headers: HeaderMap, Path(id): Path<i64>) -> Result<StatusCode, ApiError> {
    let actor = employee(&state, &headers)?;
    let (_, group_id, _) = active_group(&state, &headers)?;
    state.clone().write(move |db| {
        crate::agents::require_workspace_wide(&db, group_id, actor.id)?;
        label_group(&db, id, group_id)?;
        db.execute("DELETE FROM labels WHERE id=?", [id])?;
        state.emit(serde_json::json!({"type":"label_changed","group_id":group_id,"label_id":id,"deleted":true,"actor_id":actor.id}));
        Ok(StatusCode::NO_CONTENT)
    }).await
}

// --- Custom fields (project-level) ------------------------------------------------------
#[derive(Deserialize)]
pub struct FieldOptionInput { #[serde(default)] pub id: Option<String>, pub label: String, #[serde(default)] pub color: String }
#[derive(Deserialize)]
pub struct FieldInput { pub name: String, pub kind: String, #[serde(default)] pub options: Option<Vec<FieldOptionInput>> }
#[derive(Deserialize)]
pub struct FieldUpdateInput { #[serde(default)] pub name: Option<String>, #[serde(default)] pub options: Option<Vec<FieldOptionInput>>, #[serde(default)] pub position: Option<i64> }

const FIELD_KINDS: [&str; 9] = ["text", "number", "duration", "select", "multi_select", "date", "checkbox", "url", "person"];

fn resolve_options(options: Vec<FieldOptionInput>) -> Result<Vec<FieldOption>, ApiError> {
    if options.len() > 100 { return Err(bad_request("A property can have at most 100 options")); }
    let mut seen = HashSet::new();
    options.into_iter().map(|o| {
        let id = o.id.filter(|s| !s.is_empty()).unwrap_or_else(crate::db::gen_id);
        if id.len() > 32 || !id.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_') || !seen.insert(id.clone()) {
            return Err(bad_request("Invalid option id"));
        }
        Ok(FieldOption {
            id,
            label: crate::security::clean_line(&o.label, "Option label", 1, 100)?,
            color: if o.color.is_empty() { "#a3a3a3".into() } else { crate::security::clean_color(&o.color)? },
        })
    }).collect()
}
/// Loads a field and requires project admin on its project (custom properties are project settings).
fn field_admin(db: &Connection, field_id: i64, member_id: i64, group_id: i64, role: &str) -> Result<Field, ApiError> {
    let field = get_field(db, field_id)?;
    require_property_admin(db, member_id, group_id, role, field.project_id)?;
    Ok(field)
}

/// Property names are unique per project (case-insensitive): tasks are filled by name over MCP,
/// and inside the write so two concurrent creates can't both pass.
fn require_unique_field_name(db: &Connection, project_id: i64, name: &str, except: Option<i64>) -> Result<(), ApiError> {
    let taken: bool = db.query_row("SELECT EXISTS(SELECT 1 FROM fields WHERE project_id=? AND lower(trim(name))=lower(?) AND id<>?)",
        params![project_id, name.trim(), except.unwrap_or(0)], |r| r.get(0))?;
    if taken { Err(ApiError(StatusCode::CONFLICT, format!("A property named \"{}\" already exists in this project", name.trim()))) } else { Ok(()) }
}

/// Project admins manage custom properties; an agent allowed to (agents.rs `manage_properties`)
/// may too in projects it can edit.
fn require_property_admin(db: &Connection, actor_id: i64, group_id: i64, role: &str, project_id: i64) -> Result<(), ApiError> {
    if crate::agents::manages_properties(db, group_id, actor_id)? {
        access::require_project(db, actor_id, group_id, role, project_id, ProjectRole::Editor)?;
        return Ok(());
    }
    access::require_project(db, actor_id, group_id, role, project_id, ProjectRole::Admin)?;
    Ok(())
}

pub async fn create_field(State(state): State<AppState>, headers: HeaderMap, Path(project_id): Path<i64>, Json(input): Json<FieldInput>) -> ApiResult<Field> {
    let (actor, group_id, role) = active_group(&state, &headers)?;
    create_field_as(&state, actor.id, group_id, role, project_id, input).await.map(Json)
}

/// `create_field` for an already authenticated member (also the MCP `create_property` tool).
pub async fn create_field_as(state: &AppState, actor_id: i64, group_id: i64, role: String, project_id: i64, input: FieldInput) -> Result<Field, ApiError> {
    let state = state.clone();
    if input.name.trim().is_empty() { return Err(bad_request("Field name is required")); }
    crate::security::clean_line(&input.name, "Field name", 1, 100)?;
    if !FIELD_KINDS.contains(&input.kind.as_str()) { return Err(bad_request("Invalid field kind")); }
    // Only select kinds have options.
    let options = if matches!(input.kind.as_str(), "select" | "multi_select") { resolve_options(input.options.unwrap_or_default())? } else { Vec::new() };
    state.clone().write(move |db| {
        require_property_admin(&db, actor_id, group_id, &role, project_id)?;
        require_unique_field_name(&db, project_id, input.name.trim(), None)?;
        let count: i64 = db.query_row("SELECT COUNT(*) FROM fields WHERE project_id=?", [project_id], |r| r.get(0))?;
        if count >= 100 { return Err(bad_request("Too many properties in this project")); }
        let position: i64 = db.query_row("SELECT COALESCE(MAX(position),0)+1 FROM fields WHERE project_id=?", [project_id], |r| r.get(0))?;
        db.execute("INSERT INTO fields(project_id,name,kind,options,position) VALUES(?,?,?,?,?)",
            params![project_id, input.name.trim(), input.kind, serde_json::to_string(&options).unwrap(), position])?;
        let field = get_field(&db, db.last_insert_rowid())?;
        state.emit(serde_json::json!({"type":"field_changed","group_id":group_id,"project_id":project_id,"field_id":field.id,"actor_id":actor_id}));
        Ok(field)
    }).await
}
pub async fn update_field(State(state): State<AppState>, headers: HeaderMap, Path(id): Path<i64>, Json(input): Json<FieldUpdateInput>) -> ApiResult<Field> {
    let (actor, group_id, role) = active_group(&state, &headers)?;
    state.clone().write(move |db| {
        let field = field_admin(&db, id, actor.id, group_id, &role)?;
        let name = input.name.map(|n| n.trim().to_string()).filter(|n| !n.is_empty()).unwrap_or(field.name);
        crate::security::clean_line(&name, "Field name", 1, 100)?;
        require_unique_field_name(&db, field.project_id, &name, Some(id))?;
        let options = match input.options { Some(opts) => serde_json::to_string(&resolve_options(opts)?).unwrap_or_else(|_| "[]".into()), None => serde_json::to_string(&field.options).unwrap_or_else(|_| "[]".into()) };
        let position = input.position.unwrap_or(field.position);
        if !(-1_000_000..=1_000_000).contains(&position) { return Err(bad_request("Invalid position")); }
        db.execute("UPDATE fields SET name=?,options=?,position=? WHERE id=?", params![name, options, position, id])?;
        let updated = get_field(&db, id)?;
        state.emit(serde_json::json!({"type":"field_changed","group_id":group_id,"project_id":updated.project_id,"field_id":id,"actor_id":actor.id}));
        Ok(Json(updated))
    }).await
}
pub async fn delete_field(State(state): State<AppState>, headers: HeaderMap, Path(id): Path<i64>) -> Result<StatusCode, ApiError> {
    let (actor, group_id, role) = active_group(&state, &headers)?;
    state.clone().write(move |db| {
        let field = field_admin(&db, id, actor.id, group_id, &role)?;
        db.execute("DELETE FROM fields WHERE id=?", [id])?;
        state.emit(serde_json::json!({"type":"field_changed","group_id":group_id,"project_id":field.project_id,"field_id":id,"deleted":true,"actor_id":actor.id}));
        Ok(StatusCode::NO_CONTENT)
    }).await
}

#[cfg(test)]
mod duration_tests {
    use super::{format_duration, parse_duration, MAX_DURATION_MINUTES};

    #[test]
    fn parses_units_clock_and_bare_hours() {
        for (input, want) in [
            ("2h 30m", 150), ("2h30m", 150), ("2h", 120), ("200h", 12_000), ("45m", 45), ("1.5h", 90), ("0m", 0),
            ("  2H 30M ", 150), ("2 hours 30 minutes", 150), ("1 hr 5 min", 65), ("3hrs", 180), ("10 mins", 10),
            ("1,5h", 90), (".5h", 30), ("2", 120), ("90", 5_400), ("0.25", 15), ("2:30", 150), ("0:05", 5),
            ("120:00", 7_200), ("0.01h", 1), ("1.4m", 1), ("100000h", 6_000_000),
        ] {
            assert_eq!(parse_duration(input), Some(want), "{input:?}");
        }
    }

    #[test]
    fn rejects_non_durations() {
        for input in ["", "   ", "abc", "h", "m", "2x", "30m 2h", "2h 2h", "-1h", "2:60", "2:5", "1d", "1e3", "2h 30", "NaN",
            "Infinity", "2.h", "100000h 1m", "1000000", "99999999999999999999999h", ":30", "1:2:30"] {
            assert_eq!(parse_duration(input), None, "{input:?}");
        }
    }

    #[test]
    fn formats_and_round_trips() {
        assert_eq!(format_duration(150), "2h 30m");
        assert_eq!(format_duration(120), "2h");
        assert_eq!(format_duration(45), "45m");
        assert_eq!(format_duration(12_000), "200h");
        assert_eq!(format_duration(0), "0m");
        for n in [0, 1, 59, 60, 61, 150, 12_000, MAX_DURATION_MINUTES] {
            assert_eq!(parse_duration(&format_duration(n)), Some(n));
        }
    }
}
