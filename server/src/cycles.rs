// Cycles (date-boxed sprints) and estimates (story points) per project.
//
// * `cycles(id, project_id, name, start_date, end_date, created_by, created_at, completed_at)`;
//   tasks point at one via `tasks.cycle_id` (same project only). A cycle is "completed" once
//   `POST /cycles/{id}/complete` ran (`completed_at` set): its unfinished tasks moved to another
//   cycle or out of any cycle, and no task can be added to it any more. Current / upcoming are
//   derived from the dates by the client.
// * `tasks.estimate` (nullable integer) validated against the project's scale
//   (`projects.estimate_scale`: off | points (1,2,3,5,8,13) | linear (0–10)).
// * Both are per-project features: `projects.cycles_enabled` (off by default) and the estimate
//   scale (`off` = no estimates). The Estimate / Cycle rows in Project settings → Properties switch
//   them; turning one off keeps the stored values.
use axum::{extract::{Path, State}, http::{HeaderMap, StatusCode}, Json};
use rusqlite::{params, Connection, OptionalExtension};
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet};

use crate::{access::{self, ProjectRole}, active_group, bad_request, not_found, AppState, ApiError, ApiResult};

pub const SCALES: [&str; 3] = ["off", "points", "linear"];
pub const POINTS: [i64; 6] = [1, 2, 3, 5, 8, 13];
const MAX_CYCLES: i64 = 500;

#[derive(Debug, Serialize, Clone)]
pub struct Cycle {
    pub id: i64, pub project_id: i64, pub name: String, pub start_date: String, pub end_date: String,
    pub created_by: Option<i64>, pub created_at: String, pub completed_at: Option<String>,
}
const CYCLE_COLUMNS: &str = "id,project_id,name,start_date,end_date,created_by,created_at,completed_at";
fn cycle_row(r: &rusqlite::Row) -> rusqlite::Result<Cycle> {
    Ok(Cycle { id: r.get(0)?, project_id: r.get(1)?, name: r.get(2)?, start_date: r.get(3)?, end_date: r.get(4)?, created_by: r.get(5)?, created_at: r.get(6)?, completed_at: r.get(7)? })
}

/// Idempotent schema (every start, after `db::init` and `property_order::init_schema`): `cycles`,
/// `tasks.cycle_id`, `tasks.estimate`, `projects.estimate_scale`, `projects.cycles_enabled`.
pub fn init_schema(db: &Connection) -> rusqlite::Result<()> {
    db.execute_batch(r#"
        CREATE TABLE IF NOT EXISTS cycles (
          id INTEGER PRIMARY KEY,
          project_id INTEGER NOT NULL REFERENCES projects(id) ON DELETE CASCADE,
          name TEXT NOT NULL,
          start_date TEXT NOT NULL,
          end_date TEXT NOT NULL,
          created_by INTEGER REFERENCES members(id) ON DELETE SET NULL,
          created_at TEXT NOT NULL DEFAULT (datetime('now')),
          completed_at TEXT
        );
        CREATE INDEX IF NOT EXISTS idx_cycles_project ON cycles(project_id,start_date);
    "#)?;
    if !crate::db::has_column(db, "tasks", "cycle_id")? {
        db.execute("ALTER TABLE tasks ADD COLUMN cycle_id INTEGER REFERENCES cycles(id) ON DELETE SET NULL", [])?;
    }
    if !crate::db::has_column(db, "tasks", "estimate")? {
        db.execute("ALTER TABLE tasks ADD COLUMN estimate INTEGER", [])?;
    }
    if !crate::db::has_column(db, "projects", "estimate_scale")? {
        db.execute("ALTER TABLE projects ADD COLUMN estimate_scale TEXT NOT NULL DEFAULT 'off'", [])?;
    }
    if !crate::db::has_column(db, "projects", "cycles_enabled")? {
        // One transaction: a failed migration must not leave the column behind (it would never re-run).
        let tx = db.unchecked_transaction()?;
        tx.execute("ALTER TABLE projects ADD COLUMN cycles_enabled INTEGER NOT NULL DEFAULT 0", [])?;
        migrate_to_project_features(&tx)?;
        tx.commit()?;
    }
    db.execute("CREATE INDEX IF NOT EXISTS idx_tasks_cycle ON tasks(cycle_id)", [])?;
    Ok(())
}

pub fn get_cycle(db: &Connection, id: i64) -> Result<Cycle, ApiError> {
    db.query_row(&format!("SELECT {CYCLE_COLUMNS} FROM cycles WHERE id=?"), [id], cycle_row).optional()?.ok_or_else(not_found)
}

/// One-off, when `projects.cycles_enabled` is added: Cycles used to be a workspace switch
/// (`groups.cycles_enabled`, now unused), so every project of a workspace that had it on keeps
/// them. Estimate / Cycle used to be hideable from views while the panel kept them; a project that
/// hid one meant "we don't use it", so it is turned off and dropped from the hidden list (those
/// two rows now switch the feature itself).
fn migrate_to_project_features(db: &Connection) -> rusqlite::Result<()> {
    if crate::db::has_column(db, "groups", "cycles_enabled")? {
        db.execute("UPDATE projects SET cycles_enabled=1 WHERE group_id IN (SELECT id FROM groups WHERE cycles_enabled=1)", [])?;
    }
    if !crate::db::has_column(db, "projects", "hidden_properties")? { return Ok(()); }
    let rows: Vec<(i64, String)> = db.prepare("SELECT id,hidden_properties FROM projects WHERE hidden_properties IS NOT NULL")?
        .query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?.collect::<rusqlite::Result<_>>()?;
    for (id, raw) in rows {
        let Some(mut hidden) = crate::property_order::parse(Some(raw)) else { continue };
        if hidden.iter().any(|k| k == "estimate") { db.execute("UPDATE projects SET estimate_scale='off' WHERE id=?", [id])?; }
        if hidden.iter().any(|k| k == "cycle") { db.execute("UPDATE projects SET cycles_enabled=0 WHERE id=?", [id])?; }
        let before = hidden.len();
        hidden.retain(|k| k != "estimate" && k != "cycle");
        if hidden.len() != before {
            let raw = (!hidden.is_empty()).then(|| serde_json::to_string(&hidden).unwrap_or_default());
            db.execute("UPDATE projects SET hidden_properties=? WHERE id=?", params![raw, id])?;
        }
    }
    Ok(())
}

/// Does the project use Cycles (Project settings → Properties → Cycle)?
pub fn enabled(db: &Connection, project_id: i64) -> Result<bool, ApiError> {
    Ok(db.query_row("SELECT cycles_enabled FROM projects WHERE id=?", [project_id], |r| r.get(0)).optional()?.unwrap_or(false))
}

/// Projects of a group that use Cycles.
pub fn enabled_projects(db: &Connection, group_id: i64) -> Result<HashSet<i64>, ApiError> {
    Ok(db.prepare("SELECT id FROM projects WHERE group_id=? AND cycles_enabled=1")?.query_map([group_id], |r| r.get(0))?.collect::<rusqlite::Result<_>>()?)
}

/// Cycles of one project, by start date.
pub fn list_for_project(db: &Connection, project_id: i64) -> Result<Vec<Cycle>, ApiError> {
    Ok(db.prepare(&format!("SELECT {CYCLE_COLUMNS} FROM cycles WHERE project_id=? ORDER BY start_date,id"))?
        .query_map([project_id], cycle_row)?.collect::<rusqlite::Result<_>>()?)
}

/// Cycles of the visible projects of a group (workspace snapshot), by project and start date.
pub fn list_for_group(db: &Connection, group_id: i64, visible: &HashSet<i64>) -> Result<Vec<Cycle>, ApiError> {
    let mut all: Vec<Cycle> = db.prepare("SELECT c.id,c.project_id,c.name,c.start_date,c.end_date,c.created_by,c.created_at,c.completed_at FROM cycles c JOIN projects p ON p.id=c.project_id WHERE p.group_id=? ORDER BY c.project_id,c.start_date,c.id")?
        .query_map([group_id], cycle_row)?.collect::<rusqlite::Result<_>>()?;
    all.retain(|c| visible.contains(&c.project_id));
    Ok(all)
}

/// `{project_id: scale}` for the visible projects of a group (workspace snapshot).
pub fn scales_for_group(db: &Connection, group_id: i64, visible: &HashSet<i64>) -> Result<HashMap<i64, String>, ApiError> {
    let rows: Vec<(i64, String)> = db.prepare("SELECT id,estimate_scale FROM projects WHERE group_id=?")?
        .query_map([group_id], |r| Ok((r.get(0)?, r.get(1)?)))?.collect::<rusqlite::Result<_>>()?;
    Ok(rows.into_iter().filter(|(id, _)| visible.contains(id)).collect())
}

pub fn project_scale(db: &Connection, project_id: i64) -> Result<String, ApiError> {
    Ok(db.query_row("SELECT estimate_scale FROM projects WHERE id=?", [project_id], |r| r.get(0)).optional()?.unwrap_or_else(|| "off".into()))
}

/// Is `value` a valid estimate on `scale`?
pub fn estimate_fits(scale: &str, value: i64) -> bool {
    match scale { "points" => POINTS.contains(&value), "linear" => (0..=10).contains(&value), _ => false }
}

/// An existing estimate carried into `project_id` (task moved / duplicated there): kept when it
/// fits that project's scale, else dropped.
pub fn carry_estimate(db: &Connection, project_id: i64, estimate: Option<i64>) -> Result<Option<i64>, ApiError> {
    let Some(n) = estimate else { return Ok(None) };
    Ok(estimate_fits(&project_scale(db, project_id)?, n).then_some(n))
}

/// Parses + validates a JSON estimate for a project (`null` clears and is always allowed).
pub fn parse_estimate(db: &Connection, project_id: i64, value: &serde_json::Value) -> Result<Option<i64>, ApiError> {
    if value.is_null() { return Ok(None); }
    let n = value.as_i64().ok_or_else(|| bad_request("Estimates are whole numbers"))?;
    let scale = project_scale(db, project_id)?;
    match scale.as_str() {
        "points" if !estimate_fits(&scale, n) => Err(bad_request("Estimate must be one of 1, 2, 3, 5, 8, 13")),
        "linear" if !estimate_fits(&scale, n) => Err(bad_request("Estimate must be between 0 and 10")),
        "points" | "linear" => Ok(Some(n)),
        _ => Err(bad_request("Estimates are turned off for this project")),
    }
}

/// A cycle a task of `project_id` may be put in: same project and not completed.
pub fn assignable_cycle(db: &Connection, cycle_id: i64, group_id: i64, project_id: i64) -> Result<Cycle, ApiError> {
    let cycle = get_cycle(db, cycle_id).map_err(|_| bad_request("Unknown cycle"))?;
    if cycle.project_id != project_id {
        // Another workspace's cycle looks exactly like an unknown one.
        if crate::resource_group(db, cycle.project_id, group_id).is_err() { return Err(bad_request("Unknown cycle")); }
        return Err(bad_request("Cycle does not belong to this project"));
    }
    if cycle.completed_at.is_some() { return Err(bad_request("This cycle is completed")); }
    Ok(cycle)
}

pub fn cycle_name(db: &Connection, id: i64) -> String {
    db.query_row("SELECT name FROM cycles WHERE id=?", [id], |r| r.get(0)).unwrap_or_else(|_| "a cycle".into())
}

fn emit(state: &AppState, group_id: i64, project_id: i64, cycle_id: i64, actor_id: i64, deleted: bool) {
    state.emit(serde_json::json!({"type":"cycle_changed","group_id":group_id,"project_id":project_id,"cycle_id":cycle_id,"deleted":deleted,"actor_id":actor_id}));
}
fn check_dates(start: &str, end: &str) -> Result<(), ApiError> {
    crate::tasks::validate_date(start)?;
    crate::tasks::validate_date(end)?;
    if start > end { return Err(bad_request("A cycle must end on or after its start date")); }
    Ok(())
}
fn cycle_editor(db: &Connection, id: i64, member_id: i64, group_id: i64, role: &str, need: ProjectRole) -> Result<Cycle, ApiError> {
    let cycle = get_cycle(db, id)?;
    access::require_project(db, member_id, group_id, role, cycle.project_id, need)?;
    Ok(cycle)
}

#[derive(Deserialize)]
pub struct CycleInput { pub name: String, pub start_date: String, pub end_date: String }
#[derive(Deserialize)]
pub struct CycleUpdate { #[serde(default)] pub name: Option<String>, #[serde(default)] pub start_date: Option<String>, #[serde(default)] pub end_date: Option<String> }
#[derive(Deserialize)]
pub struct CompleteInput { #[serde(default)] pub move_to: Option<i64> }
#[derive(Serialize)]
pub struct CompleteOutput { pub cycle: Cycle, pub moved: usize }
#[derive(Deserialize)]
pub struct ScaleInput { pub scale: String }
#[derive(Serialize)]
pub struct ScaleOutput { pub project_id: i64, pub scale: String }

/// `POST /projects/{id}/cycles` — project editor+.
pub async fn create(State(state): State<AppState>, headers: HeaderMap, Path(project_id): Path<i64>, Json(input): Json<CycleInput>) -> ApiResult<Cycle> {
    let (actor, group_id, role) = active_group(&state, &headers)?;
    create_as(&state, actor.id, group_id, role, project_id, input).await.map(Json)
}

/// `create` for an already authenticated member (also used by the MCP tools, mcp/tools.rs).
pub async fn create_as(state: &AppState, actor_id: i64, group_id: i64, role: String, project_id: i64, input: CycleInput) -> Result<Cycle, ApiError> {
    let name = crate::security::clean_line(&input.name, "Cycle name", 1, 80)?;
    check_dates(&input.start_date, &input.end_date)?;
    let st = state.clone();
    state.write_tx(move |db| {
        access::require_project(&db, actor_id, group_id, &role, project_id, ProjectRole::Editor)?;
        let count: i64 = db.query_row("SELECT COUNT(*) FROM cycles WHERE project_id=?", [project_id], |r| r.get(0))?;
        if count >= MAX_CYCLES { return Err(bad_request("Too many cycles in this project")); }
        db.execute("INSERT INTO cycles(project_id,name,start_date,end_date,created_by) VALUES(?,?,?,?,?)",
            params![project_id, name, input.start_date, input.end_date, actor_id])?;
        let cycle = get_cycle(&db, db.last_insert_rowid())?;
        emit(&st, group_id, project_id, cycle.id, actor_id, false);
        Ok(cycle)
    }).await
}

/// `PUT /cycles/{id} {name?, start_date?, end_date?}` — project editor+.
pub async fn update(State(state): State<AppState>, headers: HeaderMap, Path(id): Path<i64>, Json(input): Json<CycleUpdate>) -> ApiResult<Cycle> {
    let (actor, group_id, role) = active_group(&state, &headers)?;
    state.clone().write_tx(move |db| {
        let old = cycle_editor(&db, id, actor.id, group_id, &role, ProjectRole::Editor)?;
        let name = match &input.name { Some(n) => crate::security::clean_line(n, "Cycle name", 1, 80)?, None => old.name.clone() };
        let start = input.start_date.clone().unwrap_or(old.start_date.clone());
        let end = input.end_date.clone().unwrap_or(old.end_date.clone());
        check_dates(&start, &end)?;
        db.execute("UPDATE cycles SET name=?,start_date=?,end_date=? WHERE id=?", params![name, start, end, id])?;
        let cycle = get_cycle(&db, id)?;
        emit(&state, group_id, cycle.project_id, id, actor.id, false);
        Ok(Json(cycle))
    }).await
}

/// `DELETE /cycles/{id}` — project admin. Its tasks stay, without a cycle.
pub async fn delete(State(state): State<AppState>, headers: HeaderMap, Path(id): Path<i64>) -> Result<StatusCode, ApiError> {
    let (actor, group_id, role) = active_group(&state, &headers)?;
    state.clone().write_tx(move |db| {
        let cycle = cycle_editor(&db, id, actor.id, group_id, &role, ProjectRole::Admin)?;
        db.execute("UPDATE tasks SET cycle_id=NULL, updated_at=datetime('now') WHERE cycle_id=?", [id])?;
        db.execute("DELETE FROM cycles WHERE id=?", [id])?;
        emit(&state, group_id, cycle.project_id, id, actor.id, true);
        Ok(StatusCode::NO_CONTENT)
    }).await
}

/// `POST /cycles/{id}/complete {move_to?}` — project editor+. Marks the cycle completed and moves its
/// unfinished (not done/cancelled, not trashed) tasks to `move_to` (another open cycle of the same
/// project) or out of any cycle. Each moved task gets an activity event.
pub async fn complete(State(state): State<AppState>, headers: HeaderMap, Path(id): Path<i64>, Json(input): Json<CompleteInput>) -> ApiResult<CompleteOutput> {
    let (actor, group_id, role) = active_group(&state, &headers)?;
    state.clone().write_tx(move |db| {
        let cycle = cycle_editor(&db, id, actor.id, group_id, &role, ProjectRole::Editor)?;
        if cycle.completed_at.is_some() { return Err(bad_request("This cycle is already completed")); }
        let target = match input.move_to {
            Some(t) if t == id => return Err(bad_request("Pick another cycle to move the unfinished tasks to")),
            Some(t) => Some(assignable_cycle(&db, t, group_id, cycle.project_id)?),
            None => None,
        };
        let open: Vec<i64> = db.prepare("SELECT id FROM tasks WHERE cycle_id=? AND deleted_at IS NULL AND status NOT IN ('done','cancelled')")?
            .query_map([id], |r| r.get(0))?.collect::<rusqlite::Result<_>>()?;
        let text = match &target { Some(t) => format!("moved from cycle {} to {}", cycle.name, t.name), None => format!("removed from cycle {}", cycle.name) };
        for task_id in &open {
            db.execute("UPDATE tasks SET cycle_id=?, updated_at=datetime('now') WHERE id=?", params![target.as_ref().map(|t| t.id), task_id])?;
            db.execute("INSERT INTO task_updates(task_id,member_id,kind,content) VALUES(?,?,'event',?)", params![task_id, actor.id, text])?;
        }
        db.execute("UPDATE cycles SET completed_at=datetime('now') WHERE id=?", [id])?;
        let cycle = get_cycle(&db, id)?;
        emit(&state, group_id, cycle.project_id, id, actor.id, false);
        Ok(Json(CompleteOutput { cycle, moved: open.len() }))
    }).await
}

/// `PUT /projects/{id}/estimates {scale}` — project admin. Existing estimates are kept (they show
/// again when switching back); new values are validated against the new scale.
pub async fn set_scale(State(state): State<AppState>, headers: HeaderMap, Path(project_id): Path<i64>, Json(input): Json<ScaleInput>) -> ApiResult<ScaleOutput> {
    let (actor, group_id, role) = active_group(&state, &headers)?;
    if !SCALES.contains(&input.scale.as_str()) { return Err(bad_request("Invalid estimate scale")); }
    state.clone().write_tx(move |db| {
        access::require_project(&db, actor.id, group_id, &role, project_id, ProjectRole::Admin)?;
        db.execute("UPDATE projects SET estimate_scale=? WHERE id=?", params![input.scale, project_id])?;
        state.emit(serde_json::json!({"type":"project_changed","group_id":group_id,"project_id":project_id,"actor_id":actor.id}));
        Ok(Json(ScaleOutput { project_id, scale: input.scale }))
    }).await
}

#[derive(Deserialize)]
pub struct CyclesEnabledInput { pub enabled: bool }
#[derive(Serialize)]
pub struct CyclesEnabledOutput { pub project_id: i64, pub cycles_enabled: bool }

/// `PUT /projects/{id}/cycles-enabled {enabled}` — project admin. Turning Cycles off keeps the
/// cycles and the tasks' cycle (they show again when switched back on).
pub async fn set_enabled(State(state): State<AppState>, headers: HeaderMap, Path(project_id): Path<i64>, Json(input): Json<CyclesEnabledInput>) -> ApiResult<CyclesEnabledOutput> {
    let (actor, group_id, role) = active_group(&state, &headers)?;
    state.clone().write_tx(move |db| {
        access::require_project(&db, actor.id, group_id, &role, project_id, ProjectRole::Admin)?;
        db.execute("UPDATE projects SET cycles_enabled=? WHERE id=?", params![input.enabled, project_id])?;
        state.emit(serde_json::json!({"type":"project_changed","group_id":group_id,"project_id":project_id,"actor_id":actor.id}));
        Ok(Json(CyclesEnabledOutput { project_id, cycles_enabled: input.enabled }))
    }).await
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn schema_is_idempotent_and_scales_validate() {
        let db = Connection::open_in_memory().unwrap();
        db.execute_batch("PRAGMA foreign_keys=ON;
            CREATE TABLE members(id INTEGER PRIMARY KEY);
            CREATE TABLE projects(id INTEGER PRIMARY KEY, group_id INTEGER);
            CREATE TABLE tasks(id INTEGER PRIMARY KEY, project_id INTEGER NOT NULL REFERENCES projects(id) ON DELETE CASCADE);
            INSERT INTO projects(id,group_id) VALUES(1,1);").unwrap();
        init_schema(&db).unwrap();
        init_schema(&db).unwrap();
        assert_eq!(project_scale(&db, 1).unwrap(), "off");
        let v = |n: i64| serde_json::json!(n);
        assert!(parse_estimate(&db, 1, &v(3)).is_err(), "off rejects values");
        assert_eq!(parse_estimate(&db, 1, &serde_json::Value::Null).unwrap(), None);
        db.execute("UPDATE projects SET estimate_scale='points'", []).unwrap();
        assert_eq!(parse_estimate(&db, 1, &v(5)).unwrap(), Some(5));
        assert!(parse_estimate(&db, 1, &v(4)).is_err());
        assert!(parse_estimate(&db, 1, &serde_json::json!(2.5)).is_err());
        db.execute("UPDATE projects SET estimate_scale='linear'", []).unwrap();
        assert_eq!(parse_estimate(&db, 1, &v(0)).unwrap(), Some(0));
        assert!(parse_estimate(&db, 1, &v(11)).is_err());
        // Deleting a cycle detaches its tasks.
        db.execute("INSERT INTO cycles(id,project_id,name,start_date,end_date) VALUES(1,1,'S1','2026-01-01','2026-01-14')", []).unwrap();
        db.execute("INSERT INTO tasks(id,project_id,cycle_id) VALUES(1,1,1)", []).unwrap();
        db.execute("DELETE FROM cycles WHERE id=1", []).unwrap();
        let c: Option<i64> = db.query_row("SELECT cycle_id FROM tasks WHERE id=1", [], |r| r.get(0)).unwrap();
        assert_eq!(c, None);
    }
}
