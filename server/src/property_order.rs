// Per-project order of the task properties (task panel + Table view default columns).
//
// `projects.property_order` (nullable JSON array of strings): built-in keys (`BUILTINS`) and custom
// fields as `field:<id>`. NULL = default order. The list may be partial and may still name fields
// deleted later; both are handled by the client, and deleted fields are dropped on read here.
//
// `projects.hidden_properties` (nullable JSON array, same keys): properties kept out of list rows,
// board cards and Table columns (the task panel still shows them). NULL/[] = everything shown.
// Estimate and Cycle are not hideable: they are per-project features switched on/off as a whole
// (cycles.rs), so they are dropped from the list.
use axum::{extract::{Path, State}, http::HeaderMap, Json};
use rusqlite::{params, Connection};
use serde::{Deserialize, Serialize};
use std::collections::HashSet;

use crate::{access::{self, ProjectRole}, active_group, bad_request, AppState, ApiError, ApiResult};

pub const BUILTINS: [&str; 8] = ["status", "priority", "assignee", "labels", "start_date", "due_date", "estimate", "cycle"];
/// Built-ins that are project features (cycles.rs) rather than hideable properties.
const FEATURES: [&str; 2] = ["estimate", "cycle"];
const MAX_KEYS: usize = 200;

pub fn init_schema(db: &Connection) -> rusqlite::Result<()> {
    if !crate::db::has_column(db, "projects", "property_order")? {
        db.execute("ALTER TABLE projects ADD COLUMN property_order TEXT", [])?;
    }
    if !crate::db::has_column(db, "projects", "hidden_properties")? {
        db.execute("ALTER TABLE projects ADD COLUMN hidden_properties TEXT", [])?;
    }
    Ok(())
}

/// The field id of a canonical `field:<id>` key (`field:03` and `field:+3` are not canonical).
fn field_id(key: &str) -> Option<i64> {
    let id: i64 = key.strip_prefix("field:")?.parse().ok()?;
    (key == format!("field:{id}")).then_some(id)
}

/// Parses the stored column; anything unreadable counts as "no saved order".
pub fn parse(raw: Option<String>) -> Option<Vec<String>> {
    let list: Vec<String> = serde_json::from_str(&raw?).ok()?;
    if list.is_empty() { None } else { Some(list) }
}

/// Drops `field:<id>` keys whose field no longer exists in the project.
pub fn prune(order: &mut Option<Vec<String>>, field_ids: &HashSet<i64>) {
    if let Some(list) = order {
        list.retain(|k| match field_id(k) { Some(id) => field_ids.contains(&id), None => BUILTINS.contains(&k.as_str()) });
        if list.is_empty() { *order = None; }
    }
}

/// `prune` for the hidden list (empty = nothing hidden); also drops the feature keys.
pub fn prune_hidden(hidden: &mut Vec<String>, field_ids: &HashSet<i64>) {
    let mut list = Some(std::mem::take(hidden));
    prune(&mut list, field_ids);
    *hidden = list.unwrap_or_default();
    hidden.retain(|k| !FEATURES.contains(&k.as_str()));
}

pub fn prune_hidden_in_db(db: &Connection, project_id: i64, hidden: &mut Vec<String>) -> rusqlite::Result<()> {
    if !hidden.is_empty() { prune_hidden(hidden, &project_field_ids(db, project_id)?); }
    Ok(())
}

fn project_field_ids(db: &Connection, project_id: i64) -> rusqlite::Result<HashSet<i64>> {
    db.prepare("SELECT id FROM fields WHERE project_id=?")?.query_map([project_id], |r| r.get(0))?.collect()
}

/// `prune` against the database (single project).
pub fn prune_in_db(db: &Connection, project_id: i64, order: &mut Option<Vec<String>>) -> rusqlite::Result<()> {
    if order.is_some() { prune(order, &project_field_ids(db, project_id)?); }
    Ok(())
}

/// Known keys only, no duplicates, at most `MAX_KEYS`; custom fields must belong to the project.
pub fn validate(order: &[String], field_ids: &HashSet<i64>) -> Result<(), ApiError> {
    if order.len() > MAX_KEYS { return Err(bad_request("Too many properties")); }
    let mut seen = HashSet::new();
    for key in order {
        let known = match field_id(key) { Some(id) => field_ids.contains(&id), None => BUILTINS.contains(&key.as_str()) };
        if !known { return Err(bad_request("Unknown property")); }
        if !seen.insert(key.as_str()) { return Err(bad_request("Duplicate property")); }
    }
    Ok(())
}

#[derive(Deserialize)]
pub struct OrderInput { order: Option<Vec<String>> }
#[derive(Serialize)]
pub struct OrderOutput { project_id: i64, property_order: Option<Vec<String>> }

/// `PUT /projects/{id}/property-order {order: [...] | null}` — project admin. `null` (or an empty
/// list) restores the default order.
pub async fn set_order(State(state): State<AppState>, headers: HeaderMap, Path(project_id): Path<i64>, Json(input): Json<OrderInput>) -> ApiResult<OrderOutput> {
    let (actor, group_id, role) = active_group(&state, &headers)?;
    state.clone().write_tx(move |db| {
        access::require_project(&db, actor.id, group_id, &role, project_id, ProjectRole::Admin)?;
        let order = input.order.filter(|o| !o.is_empty());
        if let Some(list) = &order { validate(list, &project_field_ids(&db, project_id)?)?; }
        let raw = order.as_ref().map(|o| serde_json::to_string(o).unwrap_or_default());
        db.execute("UPDATE projects SET property_order=? WHERE id=?", params![raw, project_id])?;
        state.emit(serde_json::json!({"type":"project_changed","group_id":group_id,"project_id":project_id,"actor_id":actor.id}));
        Ok(Json(OrderOutput { project_id, property_order: order }))
    }).await
}

#[derive(Deserialize)]
pub struct HiddenInput {
    #[serde(default)] hidden: Option<Vec<String>>,
    #[serde(default)] key: Option<String>,
    #[serde(default)] hide: Option<bool>,
}
#[derive(Serialize)]
pub struct HiddenOutput { project_id: i64, hidden_properties: Vec<String> }

/// `PUT /projects/{id}/hidden-properties` — project admin. `{key, hide}` hides/shows one property
/// against the stored list (so quick toggles and two admins don't undo each other); `{hidden: [...]
/// | null}` replaces the list (`null`/`[]` shows everything). Same key rules as the order.
pub async fn set_hidden(State(state): State<AppState>, headers: HeaderMap, Path(project_id): Path<i64>, Json(input): Json<HiddenInput>) -> ApiResult<HiddenOutput> {
    let (actor, group_id, role) = active_group(&state, &headers)?;
    state.clone().write_tx(move |db| {
        access::require_project(&db, actor.id, group_id, &role, project_id, ProjectRole::Admin)?;
        let field_ids = project_field_ids(&db, project_id)?;
        let hidden = match (input.key, input.hide) {
            (Some(key), Some(hide)) => {
                let raw: Option<String> = db.query_row("SELECT hidden_properties FROM projects WHERE id=?", [project_id], |r| r.get(0))?;
                let mut list = parse(raw).unwrap_or_default();
                prune_hidden(&mut list, &field_ids);
                list.retain(|k| *k != key);
                if hide { list.push(key); }
                Some(list).filter(|h| !h.is_empty())
            }
            (None, None) => input.hidden.filter(|h| !h.is_empty()),
            _ => return Err(bad_request("Send {key, hide} or {hidden}")),
        };
        if let Some(list) = &hidden {
            validate(list, &field_ids)?;
            if list.iter().any(|k| FEATURES.contains(&k.as_str())) { return Err(bad_request("Estimate and Cycle are switched on or off for the project, not hidden")); }
        }
        let raw = hidden.as_ref().map(|h| serde_json::to_string(h).unwrap_or_default());
        db.execute("UPDATE projects SET hidden_properties=? WHERE id=?", params![raw, project_id])?;
        state.emit(serde_json::json!({"type":"project_changed","group_id":group_id,"project_id":project_id,"actor_id":actor.id}));
        Ok(Json(HiddenOutput { project_id, hidden_properties: hidden.unwrap_or_default() }))
    }).await
}

#[cfg(test)]
mod tests {
    use super::*;

    fn s(v: &[&str]) -> Vec<String> { v.iter().map(|s| s.to_string()).collect() }

    #[test]
    fn validate_and_prune() {
        let ids: HashSet<i64> = [3, 4].into();
        assert!(validate(&s(&["due_date", "field:3", "status"]), &ids).is_ok());
        for bad in [&["nope"][..], &["field:9"], &["field:03"], &["field:"], &["status", "status"]] {
            assert!(validate(&s(bad), &ids).is_err(), "{bad:?}");
        }
        assert!(validate(&vec!["status".to_string(); 201], &ids).is_err());
        let mut order = Some(s(&["field:9", "cycle", "field:4", "bogus"]));
        prune(&mut order, &ids);
        assert_eq!(order, Some(s(&["cycle", "field:4"])));
        let mut order = Some(s(&["field:9"]));
        prune(&mut order, &ids);
        assert_eq!(order, None);
        assert_eq!(parse(Some("not json".into())), None);
        assert_eq!(parse(Some("[]".into())), None);
        let mut hidden = s(&["estimate", "priority", "cycle", "field:9"]);
        prune_hidden(&mut hidden, &ids);
        assert_eq!(hidden, s(&["priority"]));
    }
}
