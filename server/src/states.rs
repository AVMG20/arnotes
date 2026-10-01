// Custom workflow states per project (Plane "States") and task relations.
//
// Every project owns an ordered list of `project_states`; each state has a `category`
// (backlog | unstarted | started | review | completed | cancelled) that drives the semantics.
// Tasks point at a state via `tasks.state_id`, and `tasks.status` is kept in sync as the legacy
// status of that category (backlog/todo/in_progress/in_review/done/cancelled), so everything that
// reasons about "closed" tasks, completed_at, due-soon, filters etc. keeps working unchanged.
use axum::{extract::{Path, Query, State}, http::{HeaderMap, StatusCode}, Json};
use rusqlite::{params, Connection, OptionalExtension};
use serde::{Deserialize, Serialize};
use std::collections::HashSet;

use crate::{access::{self, ProjectRole}, active_group, bad_request, not_found, tasks, AppState, ApiError, ApiResult};

pub const CATEGORIES: [&str; 6] = ["backlog", "unstarted", "started", "review", "completed", "cancelled"];
/// Default states seeded for every project (mirrors the pre-states fixed status enum).
const DEFAULTS: [(&str, &str, &str); 6] = [
    ("Backlog", "#8b8b96", "backlog"),
    ("Todo", "#a1a1aa", "unstarted"),
    ("In Progress", "#f5a524", "started"),
    ("In Review", "#8b5cf6", "review"),
    ("Done", "#22c55e", "completed"),
    ("Cancelled", "#ef4444", "cancelled"),
];
const MAX_STATES: i64 = 50;

/// Legacy task status for a state category (what `Task.status` reports).
pub fn status_for(category: &str) -> &'static str {
    match category { "backlog" => "backlog", "started" => "in_progress", "review" => "in_review", "completed" => "done", "cancelled" => "cancelled", _ => "todo" }
}
/// State category for a legacy task status.
pub fn category_for(status: &str) -> &'static str {
    match status { "backlog" => "backlog", "in_progress" => "started", "in_review" => "review", "done" => "completed", "cancelled" => "cancelled", _ => "unstarted" }
}
fn is_closed(category: &str) -> bool { matches!(category, "completed" | "cancelled") }
const SQL_STATUS_OF_CATEGORY: &str = "CASE s.category WHEN 'backlog' THEN 'backlog' WHEN 'started' THEN 'in_progress' WHEN 'review' THEN 'in_review' WHEN 'completed' THEN 'done' WHEN 'cancelled' THEN 'cancelled' ELSE 'todo' END";

#[derive(Debug, Serialize, Clone)]
pub struct ProjectState { pub id: i64, pub project_id: i64, pub name: String, pub color: String, pub category: String, pub position: f64 }

fn state_row(r: &rusqlite::Row) -> rusqlite::Result<ProjectState> {
    Ok(ProjectState { id: r.get(0)?, project_id: r.get(1)?, name: r.get(2)?, color: r.get(3)?, category: r.get(4)?, position: r.get(5)? })
}
const STATE_COLUMNS: &str = "id,project_id,name,color,category,position";

fn has_column(db: &Connection, table: &str, col: &str) -> rusqlite::Result<bool> {
    let cols = db.prepare(&format!("PRAGMA table_info({table})"))?.query_map([], |r| r.get::<_, String>(1))?.collect::<rusqlite::Result<Vec<_>>>()?;
    Ok(cols.iter().any(|c| c == col))
}

/// Idempotent schema + migration (runs on every start, after `db::init`):
/// creates `project_states` / `task_relations`, adds `tasks.state_id`, seeds the 6 default states
/// for projects that have none, points every task without a (valid) state at the first state of
/// its status' category, and installs triggers that keep new projects/tasks consistent.
pub fn init_schema(db: &Connection) -> rusqlite::Result<()> {
    let seed_values: String = DEFAULTS.iter().enumerate()
        .map(|(i, (name, color, cat))| format!("(new.id,'{name}','{color}','{cat}',{})", (i as f64 + 1.0) * 1024.0))
        .collect::<Vec<_>>().join(",");
    db.execute_batch(&format!(r#"
        CREATE TABLE IF NOT EXISTS project_states (
          id INTEGER PRIMARY KEY,
          project_id INTEGER NOT NULL REFERENCES projects(id) ON DELETE CASCADE,
          name TEXT NOT NULL, color TEXT NOT NULL DEFAULT '#a1a1aa',
          category TEXT NOT NULL CHECK(category IN ('backlog','unstarted','started','review','completed','cancelled')),
          position REAL NOT NULL DEFAULT 0
        );
        CREATE INDEX IF NOT EXISTS idx_project_states_project ON project_states(project_id,position);
        CREATE TRIGGER IF NOT EXISTS project_states_seed AFTER INSERT ON projects BEGIN
          INSERT INTO project_states(project_id,name,color,category,position) VALUES {seed_values};
        END;
        CREATE TABLE IF NOT EXISTS task_relations (
          id INTEGER PRIMARY KEY,
          task_id INTEGER NOT NULL REFERENCES tasks(id) ON DELETE CASCADE,
          related_id INTEGER NOT NULL REFERENCES tasks(id) ON DELETE CASCADE,
          kind TEXT NOT NULL CHECK(kind IN ('blocks','relates_to','duplicate_of')),
          created_by INTEGER REFERENCES members(id) ON DELETE SET NULL,
          created_at TEXT NOT NULL DEFAULT (datetime('now')),
          UNIQUE(task_id,related_id)
        );
        CREATE INDEX IF NOT EXISTS idx_task_relations_related ON task_relations(related_id);
    "#))?;
    if !has_column(db, "tasks", "state_id")? {
        db.execute("ALTER TABLE tasks ADD COLUMN state_id INTEGER REFERENCES project_states(id) ON DELETE SET NULL", [])?;
    }
    db.execute("CREATE INDEX IF NOT EXISTS idx_tasks_state ON tasks(state_id)", [])?;

    let tx = db.unchecked_transaction()?;
    // Projects created before states existed (or by the trigger-less first run) get the defaults.
    let bare: Vec<i64> = tx.prepare("SELECT id FROM projects p WHERE NOT EXISTS(SELECT 1 FROM project_states s WHERE s.project_id=p.id)")?
        .query_map([], |r| r.get(0))?.collect::<rusqlite::Result<_>>()?;
    for project_id in bare { seed_defaults(&tx, project_id)?; }
    // Tasks without a state of their own project: first state of the status' category, falling
    // back to any state of the same open/closed class, then the first state.
    let cat_of_task = "CASE tasks.status WHEN 'backlog' THEN 'backlog' WHEN 'in_progress' THEN 'started' WHEN 'in_review' THEN 'review' WHEN 'done' THEN 'completed' WHEN 'cancelled' THEN 'cancelled' ELSE 'unstarted' END";
    tx.execute(&format!(
        "UPDATE tasks SET state_id=(SELECT s.id FROM project_states s WHERE s.project_id=tasks.project_id
            ORDER BY (s.category={cat_of_task}) DESC, ((s.category IN ('completed','cancelled'))=(tasks.status IN ('done','cancelled'))) DESC, s.position, s.id LIMIT 1)
         WHERE state_id IS NULL OR NOT EXISTS(SELECT 1 FROM project_states s WHERE s.id=tasks.state_id AND s.project_id=tasks.project_id)"), [])?;
    // Keep the legacy status column equal to the state's category.
    tx.execute(&format!(
        "UPDATE tasks SET status=(SELECT {SQL_STATUS_OF_CATEGORY} FROM project_states s WHERE s.id=tasks.state_id),
            completed_at=CASE WHEN (SELECT s.category FROM project_states s WHERE s.id=tasks.state_id) IN ('completed','cancelled') THEN COALESCE(completed_at,updated_at) ELSE NULL END
         WHERE state_id IS NOT NULL AND status<>(SELECT {SQL_STATUS_OF_CATEGORY} FROM project_states s WHERE s.id=tasks.state_id)"), [])?;
    tx.commit()?;

    // Safety nets for code paths that only know the legacy `status` (INSERT without state_id, or
    // an UPDATE of status alone): pick the project's first state of the matching category.
    db.execute_batch(&format!(r#"
        CREATE TRIGGER IF NOT EXISTS tasks_state_default AFTER INSERT ON tasks WHEN new.state_id IS NULL BEGIN
          UPDATE tasks SET state_id=(SELECT s.id FROM project_states s WHERE s.project_id=new.project_id
            ORDER BY (({SQL_STATUS_OF_CATEGORY})=new.status) DESC, s.position, s.id LIMIT 1) WHERE id=new.id;
        END;
        CREATE TRIGGER IF NOT EXISTS tasks_state_follow_status AFTER UPDATE OF status ON tasks
        WHEN NOT EXISTS(SELECT 1 FROM project_states s WHERE s.id=new.state_id AND ({SQL_STATUS_OF_CATEGORY})=new.status)
         AND EXISTS(SELECT 1 FROM project_states s WHERE s.project_id=new.project_id AND ({SQL_STATUS_OF_CATEGORY})=new.status) BEGIN
          UPDATE tasks SET state_id=(SELECT s.id FROM project_states s WHERE s.project_id=new.project_id
            AND ({SQL_STATUS_OF_CATEGORY})=new.status ORDER BY s.position, s.id LIMIT 1) WHERE id=new.id;
        END;
    "#))?;
    Ok(())
}

fn seed_defaults(db: &Connection, project_id: i64) -> rusqlite::Result<()> {
    for (i, (name, color, cat)) in DEFAULTS.iter().enumerate() {
        db.execute("INSERT INTO project_states(project_id,name,color,category,position) VALUES(?,?,?,?,?)",
            params![project_id, name, color, cat, (i as f64 + 1.0) * 1024.0])?;
    }
    Ok(())
}

pub fn get_state(db: &Connection, id: i64) -> Result<ProjectState, ApiError> {
    db.query_row(&format!("SELECT {STATE_COLUMNS} FROM project_states WHERE id=?"), [id], state_row).optional()?.ok_or_else(not_found)
}
fn states_of(db: &Connection, project_id: i64) -> Result<Vec<ProjectState>, ApiError> {
    Ok(db.prepare(&format!("SELECT {STATE_COLUMNS} FROM project_states WHERE project_id=? ORDER BY position,id"))?
        .query_map([project_id], state_row)?.collect::<rusqlite::Result<_>>()?)
}
/// All states of the visible projects of a group, ordered per project (workspace snapshot).
pub fn list_for_group(db: &Connection, group_id: i64, visible: &HashSet<i64>) -> Result<Vec<ProjectState>, ApiError> {
    let mut all: Vec<ProjectState> = db.prepare("SELECT s.id,s.project_id,s.name,s.color,s.category,s.position FROM project_states s JOIN projects p ON p.id=s.project_id WHERE p.group_id=? ORDER BY s.project_id,s.position,s.id")?
        .query_map([group_id], state_row)?.collect::<rusqlite::Result<_>>()?;
    all.retain(|s| visible.contains(&s.project_id));
    Ok(all)
}

/// The project's state for a category: its first state of that category, else the first state of
/// the same open/closed class, else the first state. Seeds defaults if the project has none.
pub fn state_for_category(db: &Connection, project_id: i64, category: &str) -> Result<ProjectState, ApiError> {
    let mut list = states_of(db, project_id)?;
    if list.is_empty() { seed_defaults(db, project_id)?; list = states_of(db, project_id)?; }
    list.iter().find(|s| s.category == category)
        .or_else(|| list.iter().find(|s| is_closed(&s.category) == is_closed(category)))
        .or(list.first()).cloned().ok_or_else(not_found)
}

/// Display name of a task's state ("In Progress"), falling back to the legacy status label.
pub fn state_label(db: &Connection, state_id: Option<i64>, status: &str) -> String {
    state_id.and_then(|id| db.query_row("SELECT name FROM project_states WHERE id=?", [id], |r| r.get::<_, String>(0)).optional().ok().flatten())
        .unwrap_or_else(|| tasks::status_label(status).to_string())
}

fn validate_category(c: &str) -> Result<(), ApiError> {
    if CATEGORIES.contains(&c) { Ok(()) } else { Err(bad_request("Invalid state category")) }
}
/// A project needs at least one open and one completed state.
fn check_coverage(list: &[ProjectState]) -> Result<(), ApiError> {
    if !list.iter().any(|s| !is_closed(&s.category)) { return Err(bad_request("A project needs at least one open state")); }
    if !list.iter().any(|s| s.category == "completed") { return Err(bad_request("A project needs at least one completed state")); }
    Ok(())
}
/// Load a state and require project admin on its project.
fn state_admin(db: &Connection, id: i64, member_id: i64, group_id: i64, role: &str) -> Result<ProjectState, ApiError> {
    let state = get_state(db, id)?;
    access::require_project(db, member_id, group_id, role, state.project_id, ProjectRole::Admin)?;
    Ok(state)
}
fn emit_states(state: &AppState, group_id: i64, project_id: i64, state_id: i64, actor_id: i64, deleted: bool) {
    state.emit(serde_json::json!({"type":"state_changed","group_id":group_id,"project_id":project_id,"state_id":state_id,"deleted":deleted,"actor_id":actor_id}));
}
/// Re-derive status/completed_at of every task in a state after its category changed.
fn sync_tasks_of_state(db: &Connection, state_id: i64, category: &str) -> rusqlite::Result<usize> {
    let status = status_for(category);
    db.execute(
        "UPDATE tasks SET status=?1, updated_at=datetime('now'),
           completed_at=CASE WHEN ?2 THEN COALESCE(completed_at,datetime('now')) ELSE NULL END
         WHERE state_id=?3 AND status<>?1",
        params![status, is_closed(category), state_id],
    )
}

#[derive(Deserialize)]
pub struct StateInput { pub name: String, #[serde(default)] pub color: Option<String>, pub category: String, #[serde(default)] pub position: Option<f64> }
#[derive(Deserialize)]
pub struct StateUpdate { #[serde(default)] pub name: Option<String>, #[serde(default)] pub color: Option<String>, #[serde(default)] pub category: Option<String>, #[serde(default)] pub position: Option<f64> }
#[derive(Deserialize)]
pub struct DeleteQuery { #[serde(default)] pub move_to: Option<i64> }

pub async fn create_state(State(state): State<AppState>, headers: HeaderMap, Path(project_id): Path<i64>, Json(input): Json<StateInput>) -> ApiResult<ProjectState> {
    let (actor, group_id, role) = active_group(&state, &headers)?;
    let name = crate::security::clean_line(&input.name, "State name", 1, 50)?;
    let color = match input.color.as_deref() { Some(c) if !c.is_empty() => crate::security::clean_color(c)?, _ => "#a1a1aa".into() };
    validate_category(&input.category)?;
    if input.position.is_some_and(|p| !p.is_finite()) { return Err(bad_request("Invalid position")); }
    let st = state.clone();
    state.write(move |db| {
    let db: &Connection = db;
    access::require_project(&db, actor.id, group_id, &role, project_id, ProjectRole::Admin)?;
    let count: i64 = db.query_row("SELECT COUNT(*) FROM project_states WHERE project_id=?", [project_id], |r| r.get(0))?;
    if count >= MAX_STATES { return Err(bad_request("Too many states in this project")); }
    // Default position: after the last state of the same category (keeps categories grouped).
    let position = match input.position {
        Some(p) => p,
        None => {
            let list = states_of(&db, project_id)?;
            let rank = |c: &str| CATEGORIES.iter().position(|x| *x == c).unwrap_or(0);
            let mine = rank(&input.category);
            let before = list.iter().filter(|s| rank(&s.category) <= mine).map(|s| s.position).fold(None, |a: Option<f64>, p| Some(a.map_or(p, |a| a.max(p))));
            let after = list.iter().filter(|s| rank(&s.category) > mine).map(|s| s.position).fold(None, |a: Option<f64>, p| Some(a.map_or(p, |a| a.min(p))));
            match (before, after) { (Some(b), Some(a)) => (a + b) / 2.0, (Some(b), None) => b + 1024.0, (None, Some(a)) => a - 1024.0, (None, None) => 1024.0 }
        }
    };
    db.execute("INSERT INTO project_states(project_id,name,color,category,position) VALUES(?,?,?,?,?)", params![project_id, name, color, input.category, position])?;
    let created = get_state(&db, db.last_insert_rowid())?;
    emit_states(&st, group_id, project_id, created.id, actor.id, false);
    Ok(Json(created))
    }).await
}

pub async fn update_state(State(state): State<AppState>, headers: HeaderMap, Path(id): Path<i64>, Json(input): Json<StateUpdate>) -> ApiResult<ProjectState> {
    let (actor, group_id, role) = active_group(&state, &headers)?;
    let st = state.clone();
    state.write(move |db| {
    let db: &Connection = db;
    let old = state_admin(&db, id, actor.id, group_id, &role)?;
    let name = match &input.name { Some(n) => crate::security::clean_line(n, "State name", 1, 50)?, None => old.name.clone() };
    let color = match &input.color { Some(c) => crate::security::clean_color(c)?, None => old.color.clone() };
    let category = input.category.clone().unwrap_or_else(|| old.category.clone());
    validate_category(&category)?;
    let position = input.position.unwrap_or(old.position);
    if !position.is_finite() { return Err(bad_request("Invalid position")); }
    if category != old.category {
        let mut list = states_of(&db, old.project_id)?;
        for s in &mut list { if s.id == id { s.category = category.clone(); } }
        check_coverage(&list)?;
    }
    let tx = db.unchecked_transaction()?;
    tx.execute("UPDATE project_states SET name=?,color=?,category=?,position=? WHERE id=?", params![name, color, category, position, id])?;
    if category != old.category { sync_tasks_of_state(&tx, id, &category)?; }
    tx.commit()?;
    let updated = get_state(&db, id)?;
    emit_states(&st, group_id, old.project_id, id, actor.id, false);
    Ok(Json(updated))
    }).await
}

/// `DELETE /states/{id}?move_to={state id}` — tasks in the state move to `move_to` (required
/// when there are any). The last state, the last open and the last completed state can't go.
pub async fn delete_state(State(state): State<AppState>, headers: HeaderMap, Path(id): Path<i64>, Query(q): Query<DeleteQuery>) -> Result<StatusCode, ApiError> {
    let (actor, group_id, role) = active_group(&state, &headers)?;
    let st = state.clone();
    state.write(move |db| {
    let db: &Connection = db;
    let old = state_admin(&db, id, actor.id, group_id, &role)?;
    let list = states_of(&db, old.project_id)?;
    if list.len() <= 1 { return Err(bad_request("A project needs at least one state")); }
    let rest: Vec<ProjectState> = list.iter().filter(|s| s.id != id).cloned().collect();
    check_coverage(&rest)?;
    let task_ids: Vec<i64> = db.prepare("SELECT id FROM tasks WHERE state_id=?")?.query_map([id], |r| r.get(0))?.collect::<rusqlite::Result<_>>()?;
    let target = match q.move_to {
        Some(t) => Some(rest.iter().find(|s| s.id == t).cloned().ok_or_else(|| bad_request("Pick another state of this project to move the tasks to"))?),
        None if task_ids.is_empty() => None,
        None => return Err(bad_request(&format!("Choose a state to move its {} task{} to", task_ids.len(), if task_ids.len() == 1 { "" } else { "s" }))),
    };
    let tx = db.unchecked_transaction()?;
    if let Some(target) = &target {
        let closed = is_closed(&target.category);
        tx.execute(
            "UPDATE tasks SET state_id=?1, status=?2, updated_at=datetime('now'),
               completed_at=CASE WHEN ?3 THEN COALESCE(completed_at,datetime('now')) ELSE NULL END WHERE state_id=?4",
            params![target.id, status_for(&target.category), closed, id],
        )?;
        let text = format!("changed status from {} to {}", old.name, target.name);
        for task_id in &task_ids {
            tx.execute("INSERT INTO task_updates(task_id,member_id,kind,content) VALUES(?,?,'event',?)", params![task_id, actor.id, text])?;
        }
    }
    tx.execute("DELETE FROM project_states WHERE id=?", [id])?;
    tx.commit()?;
    emit_states(&st, group_id, old.project_id, id, actor.id, true);
    Ok(StatusCode::NO_CONTENT)
    }).await
}

// ---------------------------------------------------------------------------------------------
// Task relations: blocks / relates_to / duplicate_of (one row per pair; "blocked by" is the
// inverse of blocks). Visible when both tasks are visible.
// ---------------------------------------------------------------------------------------------

#[derive(Debug, Serialize, Clone)]
pub struct Relation { pub id: i64, pub task_id: i64, pub related_id: i64, pub kind: String, pub created_by: Option<i64>, pub created_at: String }
fn relation_row(r: &rusqlite::Row) -> rusqlite::Result<Relation> {
    Ok(Relation { id: r.get(0)?, task_id: r.get(1)?, related_id: r.get(2)?, kind: r.get(3)?, created_by: r.get(4)?, created_at: r.get(5)? })
}

/// Relations whose two tasks are both in visible projects of the group (workspace snapshot).
pub fn relations_for_group(db: &Connection, group_id: i64, visible: &HashSet<i64>) -> Result<Vec<Relation>, ApiError> {
    let rows: Vec<(Relation, i64, i64)> = db.prepare(
        "SELECT r.id,r.task_id,r.related_id,r.kind,r.created_by,r.created_at,a.project_id,b.project_id
         FROM task_relations r JOIN tasks a ON a.id=r.task_id JOIN tasks b ON b.id=r.related_id JOIN projects p ON p.id=a.project_id
         WHERE p.group_id=? ORDER BY r.id")?
        .query_map([group_id], |r| Ok((relation_row(r)?, r.get(6)?, r.get(7)?)))?.collect::<rusqlite::Result<_>>()?;
    Ok(rows.into_iter().filter(|(_, a, b)| visible.contains(a) && visible.contains(b)).map(|(r, _, _)| r).collect())
}

fn task_key(db: &Connection, task_id: i64) -> String {
    db.query_row("SELECT p.identifier||'-'||t.seq FROM tasks t JOIN projects p ON p.id=t.project_id WHERE t.id=?", [task_id], |r| r.get(0)).unwrap_or_else(|_| format!("#{task_id}"))
}
fn event(db: &Connection, task_id: i64, actor_id: i64, content: &str) -> rusqlite::Result<()> {
    db.execute("INSERT INTO task_updates(task_id,member_id,kind,content) VALUES(?,?,'event',?)", params![task_id, actor_id, content]).map(|_| ())
}
/// Keys named in the two activity entries. Tasks of *different* projects are named neutrally: each
/// task's activity is readable by everyone who sees that project (Clients included), who may not
/// see the other project — its identifier and task numbers must not leak through the log.
fn relation_keys(db: &Connection, a: &tasks::Task, b: &tasks::Task) -> (String, String) {
    if a.project_id == b.project_id { (task_key(db, a.id), task_key(db, b.id)) }
    else { ("a task in another project".into(), "a task in another project".into()) }
}
/// Activity texts for (source task, related task) of a relation.
fn relation_texts(kind: &str, key_a: &str, key_b: &str, removed: bool) -> (String, String) {
    let verb = if removed { "removed" } else { "added" };
    match kind {
        "blocks" => (format!("{verb} blocking {key_b}"), format!("{verb} blocked by {key_a}")),
        "duplicate_of" => (format!("{} duplicate of {key_b}", if removed { "unmarked as" } else { "marked as" }), format!("{verb} duplicate {key_a}")),
        _ => (format!("{verb} related task {key_b}"), format!("{verb} related task {key_a}")),
    }
}
fn emit_relation(state: &AppState, group_id: i64, a: &tasks::Task, b: &tasks::Task, relation_id: i64, actor_id: i64, deleted: bool) {
    // One event per project so the websocket project ACL lets each side's members hear it.
    for (project_id, task_id) in [(a.project_id, a.id), (b.project_id, b.id)] {
        state.emit(serde_json::json!({"type":"relation_changed","group_id":group_id,"project_id":project_id,"task_id":task_id,
            "relation_id":relation_id,"related_ids":[a.id,b.id],"deleted":deleted,"actor_id":actor_id}));
        if a.project_id == b.project_id { break; }
    }
}

#[derive(Deserialize)]
pub struct RelationInput { pub related_id: i64, pub kind: String }

/// `POST /tasks/{id}/relations {related_id, kind}` — kind: blocks | blocked_by | relates_to |
/// duplicate_of. Editor on this task's project, viewer+ on the related task's project.
pub async fn create_relation(State(state): State<AppState>, headers: HeaderMap, Path(id): Path<i64>, Json(input): Json<RelationInput>) -> ApiResult<Relation> {
    let (actor, group_id, role) = active_group(&state, &headers)?;
    create_relation_as(&state, actor.id, group_id, role, id, input).await.map(Json)
}

/// `create_relation` for an already authenticated member (also used by the MCP tools, mcp/tools.rs).
pub async fn create_relation_as(state: &AppState, actor_id: i64, group_id: i64, role: String, id: i64, input: RelationInput) -> Result<Relation, ApiError> {
    let st = state.clone();
    state.write(move |db| {
    let db: &Connection = db;
    let (task, _) = access::require_task(&db, actor_id, group_id, &role, id, ProjectRole::Editor)?;
    let (related, _) = access::require_task(&db, actor_id, group_id, &role, input.related_id, ProjectRole::Viewer)?;
    if task.id == related.id { return Err(bad_request("A task cannot be related to itself")); }
    let (a, b, kind) = match input.kind.as_str() {
        "blocks" | "relates_to" | "duplicate_of" => (&task, &related, input.kind.as_str()),
        "blocked_by" => (&related, &task, "blocks"),
        _ => return Err(bad_request("Invalid relation kind")),
    };
    let exists: bool = db.query_row("SELECT EXISTS(SELECT 1 FROM task_relations WHERE (task_id=?1 AND related_id=?2) OR (task_id=?2 AND related_id=?1))", params![a.id, b.id], |r| r.get(0))?;
    if exists { return Err(ApiError(StatusCode::CONFLICT, "These tasks are already linked".into())); }
    let count: i64 = db.query_row("SELECT COUNT(*) FROM task_relations WHERE task_id=?1 OR related_id=?1", [task.id], |r| r.get(0))?;
    if count >= 200 { return Err(bad_request("Too many relations on this task")); }
    db.execute("INSERT INTO task_relations(task_id,related_id,kind,created_by) VALUES(?,?,?,?)", params![a.id, b.id, kind, actor_id])?;
    let relation = db.query_row("SELECT id,task_id,related_id,kind,created_by,created_at FROM task_relations WHERE id=?", [db.last_insert_rowid()], relation_row)?;
    let (key_a, key_b) = relation_keys(&db, a, b);
    let (text_a, text_b) = relation_texts(kind, &key_a, &key_b, false);
    event(&db, a.id, actor_id, &text_a)?;
    event(&db, b.id, actor_id, &text_b)?;
    emit_relation(&st, group_id, a, b, relation.id, actor_id, false);
    Ok(relation)
    }).await
}

/// `DELETE /relations/{id}` — viewer+ on both tasks and editor on at least one of them.
pub async fn delete_relation(State(state): State<AppState>, headers: HeaderMap, Path(id): Path<i64>) -> Result<StatusCode, ApiError> {
    let (actor, group_id, role) = active_group(&state, &headers)?;
    delete_relation_as(&state, actor.id, group_id, role, id).await?;
    Ok(StatusCode::NO_CONTENT)
}

/// `delete_relation` for an already authenticated member (also used by the MCP tools); returns the removed relation.
pub async fn delete_relation_as(state: &AppState, actor_id: i64, group_id: i64, role: String, id: i64) -> Result<Relation, ApiError> {
    let st = state.clone();
    state.write(move |db| {
    let db: &Connection = db;
    let relation = db.query_row("SELECT id,task_id,related_id,kind,created_by,created_at FROM task_relations WHERE id=?", [id], relation_row).optional()?.ok_or_else(not_found)?;
    let (a, role_a) = access::require_task(&db, actor_id, group_id, &role, relation.task_id, ProjectRole::Viewer)?;
    let (b, role_b) = access::require_task(&db, actor_id, group_id, &role, relation.related_id, ProjectRole::Viewer)?;
    if role_a < ProjectRole::Editor && role_b < ProjectRole::Editor { return Err(ApiError(StatusCode::FORBIDDEN, "You have view-only access to this project".into())); }
    db.execute("DELETE FROM task_relations WHERE id=?", [id])?;
    let (key_a, key_b) = relation_keys(&db, &a, &b);
    let (text_a, text_b) = relation_texts(&relation.kind, &key_a, &key_b, true);
    event(&db, a.id, actor_id, &text_a)?;
    event(&db, b.id, actor_id, &text_b)?;
    emit_relation(&st, group_id, &a, &b, id, actor_id, true);
    Ok(relation)
    }).await
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fresh() -> Connection {
        let db = Connection::open_in_memory().unwrap();
        db.execute_batch("PRAGMA foreign_keys=ON;
            CREATE TABLE members(id INTEGER PRIMARY KEY);
            CREATE TABLE projects(id INTEGER PRIMARY KEY, group_id INTEGER, identifier TEXT NOT NULL DEFAULT 'P');
            CREATE TABLE tasks(id INTEGER PRIMARY KEY, project_id INTEGER NOT NULL REFERENCES projects(id) ON DELETE CASCADE, seq INTEGER NOT NULL DEFAULT 1,
              status TEXT NOT NULL DEFAULT 'todo', updated_at TEXT NOT NULL DEFAULT (datetime('now')), completed_at TEXT);
            CREATE TABLE task_updates(id INTEGER PRIMARY KEY, task_id INTEGER, member_id INTEGER, kind TEXT, content TEXT);
            INSERT INTO projects(id) VALUES(1),(2);
            INSERT INTO tasks(id,project_id,status) VALUES(1,1,'todo'),(2,1,'done'),(3,2,'in_review'),(4,2,'bogus');").unwrap();
        db
    }

    #[test]
    fn migration_seeds_states_and_backfills_tasks_idempotently() {
        let db = fresh();
        init_schema(&db).unwrap();
        init_schema(&db).unwrap(); // second run is a no-op
        let n: i64 = db.query_row("SELECT COUNT(*) FROM project_states", [], |r| r.get(0)).unwrap();
        assert_eq!(n, 12);
        let cat = |task: i64| -> String { db.query_row("SELECT s.category FROM tasks t JOIN project_states s ON s.id=t.state_id WHERE t.id=?", [task], |r| r.get(0)).unwrap() };
        assert_eq!(cat(1), "unstarted");
        assert_eq!(cat(2), "completed");
        assert_eq!(cat(3), "review");
        assert_eq!(cat(4), "unstarted");
        let status: String = db.query_row("SELECT status FROM tasks WHERE id=4", [], |r| r.get(0)).unwrap();
        assert_eq!(status, "todo");
        // New projects get the defaults via trigger; new tasks without state_id get one.
        db.execute("INSERT INTO projects(id) VALUES(3)", []).unwrap();
        db.execute("INSERT INTO tasks(id,project_id,status) VALUES(5,3,'in_progress')", []).unwrap();
        assert_eq!(cat(5), "started");
        // Legacy status-only updates keep the state in sync.
        db.execute("UPDATE tasks SET status='done' WHERE id=5", []).unwrap();
        assert_eq!(cat(5), "completed");
        let first = state_for_category(&db, 3, "review").unwrap();
        assert_eq!(first.name, "In Review");
    }

    #[test]
    fn category_mapping_roundtrips() {
        for c in CATEGORIES { assert_eq!(category_for(status_for(c)), c); }
        assert!(check_coverage(&[]).is_err());
    }
}
