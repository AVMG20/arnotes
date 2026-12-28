// Per-project task templates: `task_templates(id, project_id, name, payload JSON)`.
//
// A template stores what a new task should start with (title, description, priority, status,
// assignee, labels, custom-field values, "due in N days", and a flat list of sub-tasks). It is
// created from an existing task ("Save as template") or written by hand in Project settings.
//   GET    /projects/{id}/templates                 editor+
//   POST   /projects/{id}/templates {name, task_id?, include_subtasks?, payload?}   editor+
//   PUT    /templates/{id} {name?, payload?}        creator or project admin
//   DELETE /templates/{id}                          creator or project admin
//   POST   /templates/{id}/use {title?, state_id?}  editor+ → {task, subtasks}
use axum::{extract::{Path, State}, http::{HeaderMap, StatusCode}, routing::{get, post, put}, Json, Router};
use rusqlite::{params, Connection, OptionalExtension};
use serde::{Deserialize, Serialize};
use serde_json::{json, Map, Value};

use crate::{
    access::{self, ProjectRole},
    active_group, bad_request, not_found,
    states,
    tasks::{self, MAX_DESCRIPTION, MAX_TITLE, PRIORITIES, STATUSES},
    transfer::{self, NewTask},
    ApiError, ApiResult, AppState,
};

const MAX_TEMPLATES_PER_PROJECT: i64 = 100;
const MAX_SUBTASKS: usize = 50;

pub fn init_schema(db: &Connection) -> rusqlite::Result<()> {
    db.execute_batch(
        "CREATE TABLE IF NOT EXISTS task_templates (
           id INTEGER PRIMARY KEY,
           project_id INTEGER NOT NULL REFERENCES projects(id) ON DELETE CASCADE,
           name TEXT NOT NULL,
           payload TEXT NOT NULL DEFAULT '{}',
           created_by INTEGER REFERENCES members(id) ON DELETE SET NULL,
           created_at TEXT NOT NULL DEFAULT (datetime('now')),
           updated_at TEXT NOT NULL DEFAULT (datetime('now'))
         );
         CREATE INDEX IF NOT EXISTS idx_task_templates_project ON task_templates(project_id,name);",
    )
}

pub fn routes() -> Router<AppState> {
    Router::new()
        .route("/projects/{id}/templates", get(list).post(create))
        .route("/templates/{id}", put(update).delete(remove))
        .route("/templates/{id}/use", post(use_template))
}

fn default_priority() -> String { "none".into() }
fn default_status() -> String { "todo".into() }

#[derive(Serialize, Deserialize, Clone, Default)]
pub struct SubtaskPayload {
    #[serde(default)] pub title: String,
    #[serde(default)] pub description: String,
    #[serde(default = "default_priority")] pub priority: String,
    #[serde(default = "default_status")] pub status: String,
}

/// What a task created from the template starts with. `description` is a TipTap JSON string.
#[derive(Serialize, Deserialize, Clone)]
pub struct Payload {
    #[serde(default)] pub title: String,
    #[serde(default)] pub description: String,
    #[serde(default = "default_priority")] pub priority: String,
    #[serde(default = "default_status")] pub status: String,
    #[serde(default)] pub assignee_id: Option<i64>,
    #[serde(default)] pub label_ids: Vec<i64>,
    /// Custom-field values by field id (as a string), like `Task.fields`.
    #[serde(default)] pub fields: Map<String, Value>,
    /// Due date = creation day + N days.
    #[serde(default)] pub due_in_days: Option<i64>,
    #[serde(default)] pub subtasks: Vec<SubtaskPayload>,
}
impl Default for Payload {
    fn default() -> Self {
        Payload { title: String::new(), description: String::new(), priority: default_priority(), status: default_status(), assignee_id: None, label_ids: Vec::new(), fields: Map::new(), due_in_days: None, subtasks: Vec::new() }
    }
}

#[derive(Serialize)]
pub struct Template { pub id: i64, pub project_id: i64, pub name: String, pub payload: Value, pub created_by: Option<i64>, pub created_at: String }

const COLUMNS: &str = "id,project_id,name,payload,created_by,created_at";
fn template_row(r: &rusqlite::Row) -> rusqlite::Result<Template> {
    let payload: String = r.get(3)?;
    Ok(Template { id: r.get(0)?, project_id: r.get(1)?, name: r.get(2)?, payload: serde_json::from_str(&payload).unwrap_or_else(|_| json!({})), created_by: r.get(4)?, created_at: r.get(5)? })
}
fn get_template(db: &Connection, id: i64) -> Result<Template, ApiError> {
    db.query_row(&format!("SELECT {COLUMNS} FROM task_templates WHERE id=?"), [id], template_row).optional()?.ok_or_else(not_found)
}
fn stored_payload(t: &Template) -> Payload { serde_json::from_value(t.payload.clone()).unwrap_or_default() }

fn emit(state: &AppState, group_id: i64, project_id: i64, template_id: i64, actor_id: i64, deleted: bool) {
    state.emit(json!({"type":"template_changed","group_id":group_id,"project_id":project_id,"template_id":template_id,"deleted":deleted,"actor_id":actor_id}));
}

fn check_priority_status(priority: &str, status: &str) -> Result<(), ApiError> {
    if !PRIORITIES.contains(&priority) { return Err(bad_request("Invalid priority")); }
    if !STATUSES.contains(&status) { return Err(bad_request("Invalid status")); }
    Ok(())
}

/// Validates (and normalises) a payload against the project: strict, so a saved template is
/// always usable; things deleted later (labels, properties, people) are skipped at use time.
fn validate_payload(db: &Connection, group_id: i64, project_id: i64, p: &mut Payload) -> Result<(), ApiError> {
    p.title = crate::security::clean_line(&p.title, "Title", 0, MAX_TITLE)?;
    crate::security::clean_text(&p.description, "Description", MAX_DESCRIPTION)?;
    check_priority_status(&p.priority, &p.status)?;
    if let Some(m) = p.assignee_id { access::require_member_access(db, m, group_id, project_id)?; }
    if p.label_ids.len() > 100 || p.fields.len() > 200 { return Err(bad_request("Too many labels or properties")); }
    p.label_ids.sort_unstable();
    p.label_ids.dedup();
    for lid in &p.label_ids {
        if !label_exists(db, group_id, *lid)? { return Err(bad_request("Unknown label")); }
    }
    p.fields.retain(|_, v| !v.is_null());
    for (key, value) in &p.fields {
        let fid: i64 = key.parse().map_err(|_| bad_request("Invalid property id"))?;
        let field = tasks::get_field(db, fid)?;
        tasks::require_same_project(db, field.project_id, group_id, project_id, "Property does not belong to this project")?;
        tasks::validate_field_value(&field, group_id, db, value)?;
    }
    if p.due_in_days.is_some_and(|d| !(0..=3650).contains(&d)) { return Err(bad_request("Due date offset must be 0–3650 days")); }
    if p.subtasks.len() > MAX_SUBTASKS { return Err(bad_request("A template can have at most 50 sub-tasks")); }
    for s in &mut p.subtasks {
        s.title = crate::security::clean_line(&s.title, "Sub-task title", 1, MAX_TITLE)?;
        crate::security::clean_text(&s.description, "Sub-task description", MAX_DESCRIPTION)?;
        check_priority_status(&s.priority, &s.status)?;
    }
    Ok(())
}

fn label_exists(db: &Connection, group_id: i64, id: i64) -> rusqlite::Result<bool> {
    db.query_row("SELECT EXISTS(SELECT 1 FROM labels WHERE id=? AND group_id=?)", params![id, group_id], |r| r.get(0))
}

/// An edit sends the whole payload back, including things that were deleted since the template was
/// saved and that the form can't show. Those (unchanged from `stored`) are dropped; anything new
/// is still validated strictly.
fn drop_stale(db: &Connection, group_id: i64, project_id: i64, stored: &Payload, p: &mut Payload) -> Result<(), ApiError> {
    let gone = stored.label_ids.iter().copied().filter_map(|id| label_exists(db, group_id, id).map(|ok| (!ok).then_some(id)).transpose()).collect::<rusqlite::Result<Vec<i64>>>()?;
    p.label_ids.retain(|id| !gone.contains(id));
    let usable = usable_fields(db, group_id, project_id, &stored.fields)?;
    p.fields.retain(|key, value| usable.contains_key(key) || stored.fields.get(key) != Some(value));
    if let Some(m) = p.assignee_id.filter(|m| stored.assignee_id == Some(*m)) {
        if !access::member_has_project_access(db, m, group_id, project_id)? { p.assignee_id = None; }
    }
    Ok(())
}

/// Payload for "Save as template": the task's content, reset to an open status, without dates.
fn payload_from_task(db: &Connection, task: &tasks::Task, include_subtasks: bool) -> Result<Payload, ApiError> {
    let open = |status: &str| if matches!(status, "done" | "cancelled") { "todo".to_string() } else { status.to_string() };
    let mut subtasks = Vec::new();
    if include_subtasks {
        let ids: Vec<i64> = db.prepare("SELECT id FROM tasks WHERE parent_id=? AND deleted_at IS NULL ORDER BY position,id LIMIT 50")?
            .query_map([task.id], |r| r.get(0))?.collect::<rusqlite::Result<_>>()?;
        for id in ids {
            let s = tasks::get_task(db, id)?;
            subtasks.push(SubtaskPayload { title: s.title, description: s.description, priority: s.priority, status: open(&s.status) });
        }
    }
    Ok(Payload {
        title: task.title.clone(), description: task.description.clone(), priority: task.priority.clone(), status: open(&task.status),
        assignee_id: task.assignee_id, label_ids: task.label_ids.clone(), fields: task.fields.clone(), due_in_days: None, subtasks,
    })
}

fn clean_name(name: &str) -> Result<String, ApiError> { crate::security::clean_line(name, "Template name", 1, 80) }

/// Creator, or a project admin, may change a template (editors can only touch their own).
fn require_owner(db: &Connection, actor_id: i64, group_id: i64, role: &str, t: &Template) -> Result<(), ApiError> {
    let r = access::require_project(db, actor_id, group_id, role, t.project_id, ProjectRole::Editor)?;
    if r == ProjectRole::Admin || t.created_by == Some(actor_id) { Ok(()) }
    else { Err(ApiError(StatusCode::FORBIDDEN, "Only the creator or a project admin can change this template".into())) }
}

async fn list(State(state): State<AppState>, headers: HeaderMap, Path(project_id): Path<i64>) -> ApiResult<Vec<Template>> {
    let (actor, group_id, role) = active_group(&state, &headers)?;
    state.read(move |db| {
        access::require_project(db, actor.id, group_id, &role, project_id, ProjectRole::Editor)?;
        let list = db.prepare(&format!("SELECT {COLUMNS} FROM task_templates WHERE project_id=? ORDER BY name COLLATE NOCASE,id"))?
            .query_map([project_id], template_row)?.collect::<rusqlite::Result<Vec<_>>>()?;
        Ok(Json(list))
    }).await
}

#[derive(Deserialize)]
struct CreateInput {
    name: String,
    /// Build the payload from this task (must be in the project).
    #[serde(default)] task_id: Option<i64>,
    #[serde(default)] include_subtasks: Option<bool>,
    #[serde(default)] payload: Option<Payload>,
}

async fn create(State(state): State<AppState>, headers: HeaderMap, Path(project_id): Path<i64>, Json(input): Json<CreateInput>) -> ApiResult<Template> {
    let (actor, group_id, role) = active_group(&state, &headers)?;
    let name = clean_name(&input.name)?;
    state.clone().write_tx(move |db| {
        access::require_project(&db, actor.id, group_id, &role, project_id, ProjectRole::Editor)?;
        let count: i64 = db.query_row("SELECT COUNT(*) FROM task_templates WHERE project_id=?", [project_id], |r| r.get(0))?;
        if count >= MAX_TEMPLATES_PER_PROJECT { return Err(bad_request("Too many templates in this project (max 100)")); }
        // What a task holds may have gone stale since (a removed option, a person without access):
        // like the assignee below, that is left out instead of failing the save.
        let mut payload = match (input.task_id, input.payload) {
            (Some(tid), _) => {
                let (task, _) = access::require_task(&db, actor.id, group_id, &role, tid, ProjectRole::Editor)?;
                if task.project_id != project_id { return Err(bad_request("The task is not in this project")); }
                let mut p = payload_from_task(&db, &task, input.include_subtasks.unwrap_or(true))?;
                p.fields = usable_fields(&db, group_id, project_id, &p.fields)?;
                p
            }
            (None, Some(p)) => p,
            (None, None) => Payload::default(),
        };
        // A task's assignee may have lost access (or been hidden) since; drop instead of failing the save.
        if let Some(m) = payload.assignee_id {
            if !access::member_has_project_access(&db, m, group_id, project_id)? || crate::agents::is_hidden(&db, group_id, m)? { payload.assignee_id = None; }
        }
        validate_payload(&db, group_id, project_id, &mut payload)?;
        db.execute("INSERT INTO task_templates(project_id,name,payload,created_by) VALUES(?,?,?,?)",
            params![project_id, name, serde_json::to_string(&payload).unwrap_or_else(|_| "{}".into()), actor.id])?;
        let t = get_template(&db, db.last_insert_rowid())?;
        emit(&state, group_id, project_id, t.id, actor.id, false);
        Ok(Json(t))
    }).await
}

#[derive(Deserialize)]
struct UpdateInput { #[serde(default)] name: Option<String>, #[serde(default)] payload: Option<Payload> }

async fn update(State(state): State<AppState>, headers: HeaderMap, Path(id): Path<i64>, Json(input): Json<UpdateInput>) -> ApiResult<Template> {
    let (actor, group_id, role) = active_group(&state, &headers)?;
    state.clone().write_tx(move |db| {
        let current = get_template(&db, id)?;
        // 404 (not 403) for projects the caller can't see: require_owner checks access first.
        require_owner(&db, actor.id, group_id, &role, &current)?;
        let name = match &input.name { Some(n) => clean_name(n)?, None => current.name.clone() };
        let payload = match input.payload {
            Some(mut p) => { drop_stale(&db, group_id, current.project_id, &stored_payload(&current), &mut p)?; validate_payload(&db, group_id, current.project_id, &mut p)?; p }
            None => stored_payload(&current),
        };
        db.execute("UPDATE task_templates SET name=?,payload=?,updated_at=datetime('now') WHERE id=?",
            params![name, serde_json::to_string(&payload).unwrap_or_else(|_| "{}".into()), id])?;
        let t = get_template(&db, id)?;
        emit(&state, group_id, t.project_id, id, actor.id, false);
        Ok(Json(t))
    }).await
}

async fn remove(State(state): State<AppState>, headers: HeaderMap, Path(id): Path<i64>) -> Result<StatusCode, ApiError> {
    let (actor, group_id, role) = active_group(&state, &headers)?;
    state.clone().write_tx(move |db| {
        let current = get_template(db, id)?;
        require_owner(db, actor.id, group_id, &role, &current)?;
        db.execute("DELETE FROM task_templates WHERE id=?", [id])?;
        emit(&state, group_id, current.project_id, id, actor.id, true);
        Ok(StatusCode::NO_CONTENT)
    }).await
}

#[derive(Deserialize, Default)]
struct UseInput {
    /// Overrides the template's title.
    #[serde(default)] title: Option<String>,
    /// Workflow state of the new task (default: the template's status → this project's state).
    #[serde(default)] state_id: Option<i64>,
}

/// Creates a task (and its sub-tasks) from a template. Things the template refers to that no
/// longer exist or are no longer valid (labels, properties, options, an assignee without access)
/// are skipped.
async fn use_template(State(state): State<AppState>, headers: HeaderMap, Path(id): Path<i64>, Json(input): Json<UseInput>) -> ApiResult<transfer::DuplicateOutput> {
    let (actor, group_id, role) = active_group(&state, &headers)?;
    state.clone().write_tx(move |db| {
        let template = get_template(&db, id)?;
        let project_id = template.project_id;
        access::require_project(&db, actor.id, group_id, &role, project_id, ProjectRole::Editor)?;
        let p = stored_payload(&template);

        let title = input.title.as_deref().map(str::trim).filter(|t| !t.is_empty()).map(str::to_string)
            .or_else(|| Some(p.title.trim().to_string()).filter(|t| !t.is_empty())).unwrap_or_else(|| template.name.clone());
        let title = crate::security::clean_line(&title, "Task title", 1, MAX_TITLE)?;
        let state_row = match input.state_id {
            Some(sid) => { let s = states::get_state(&db, sid)?; if s.project_id != project_id { return Err(bad_request("State does not belong to this project")); } s }
            None => states::state_for_category(&db, project_id, states::category_for(&p.status))?,
        };
        let label_ids: Vec<i64> = p.label_ids.iter().copied().filter(|l| label_exists(&db, group_id, *l).unwrap_or(false)).collect();
        let fields = usable_fields(&db, group_id, project_id, &p.fields)?.into_iter().filter_map(|(k, v)| Some((k.parse().ok()?, v))).collect();
        let due_date: Option<String> = match p.due_in_days {
            Some(d) => Some(db.query_row("SELECT date('now', ?)", [format!("+{d} days")], |r| r.get(0))?),
            None => None,
        };
        let assignee_id = p.assignee_id.filter(|m| access::member_has_project_access(&db, *m, group_id, project_id).unwrap_or(false)
            && !crate::agents::is_hidden(&db, group_id, *m).unwrap_or(true));
        let root = transfer::insert_task(&db, &NewTask {
            project_id, parent_id: None, title, description: p.description.clone(), state: state_row, priority: p.priority.clone(),
            assignee_id, start_date: None, due_date, label_ids, fields, created_by: actor.id, estimate: None, cycle_id: None,
        })?;
        db.execute("INSERT INTO task_updates(task_id,member_id,kind,content) VALUES(?,?,'event',?)", params![root, actor.id, format!("created from template \"{}\"", template.name)])?;
        let mut created = vec![root];
        for s in &p.subtasks {
            let st = states::state_for_category(&db, project_id, states::category_for(&s.status))?;
            created.push(transfer::insert_task(&db, &NewTask {
                project_id, parent_id: Some(root), title: s.title.clone(), description: s.description.clone(), state: st, priority: s.priority.clone(),
                assignee_id: None, start_date: None, due_date: None, label_ids: Vec::new(), fields: Vec::new(), created_by: actor.id,
                estimate: None, cycle_id: None,
            })?);
        }
        let mut all = transfer::announce_created(&state, &db, group_id, actor.id, &created)?;
        let task = all.remove(0);
        Ok(Json(transfer::DuplicateOutput { task, subtasks: all }))
    }).await
}

/// Field values that are (still) valid in the project today.
fn usable_fields(db: &Connection, group_id: i64, project_id: i64, values: &Map<String, Value>) -> Result<Map<String, Value>, ApiError> {
    let mut out = Map::new();
    for (key, value) in values {
        let Ok(fid) = key.parse::<i64>() else { continue };
        let Ok(field) = tasks::get_field(db, fid) else { continue };
        if field.project_id != project_id || tasks::validate_field_value(&field, group_id, db, value).is_err() { continue; }
        // People hidden since the template was saved (agents.rs) are skipped like ones without access.
        if field.kind == "person" && value.as_i64().is_some_and(|m| crate::agents::is_hidden(db, group_id, m).unwrap_or(true)) { continue; }
        out.insert(key.clone(), value.clone());
    }
    Ok(out)
}
