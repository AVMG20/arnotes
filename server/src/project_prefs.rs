// Per-user sidebar layout of the projects: favourites and drag-and-drop order.
//
// `member_project_prefs(member_id, project_id, favorite, position)`, one row per (user, project) the
// user has arranged. Keyed on the account (`members.id`), which is what sessions carry; a project
// belongs to exactly one workspace, so the workspace is implied by `project_id` and the same
// account can hold a different layout in each workspace. Both FKs cascade: deleting a project or an
// account leaves nothing behind. `position` is the index inside the project's list (favourites or
// the rest). Projects without a row have no saved place: the client shows them after the placed
// ones of their list, in creation order.
//
// Reads: the workspace snapshot (`GET /workspace`) carries `project_prefs` (only projects the caller
// can see, so revoked access hides a preference and re-granting brings it back).
// Writes: `PUT /projects/prefs {favorites: [ids], others: [ids]}` replaces the caller's whole layout.
use axum::{extract::State, http::HeaderMap, Json};
use rusqlite::{params, Connection};
use serde::{Deserialize, Serialize};
use std::collections::HashSet;

use crate::{access, active_group, bad_request, AppState, ApiResult};

const MAX_IDS: usize = 2000;

pub fn init_schema(db: &Connection) -> rusqlite::Result<()> {
    db.execute_batch("
        CREATE TABLE IF NOT EXISTS member_project_prefs (
            member_id  INTEGER NOT NULL REFERENCES members(id) ON DELETE CASCADE,
            project_id INTEGER NOT NULL REFERENCES projects(id) ON DELETE CASCADE,
            favorite   INTEGER NOT NULL DEFAULT 0,
            position   INTEGER,
            PRIMARY KEY (member_id, project_id)
        );
        CREATE INDEX IF NOT EXISTS idx_member_project_prefs_project ON member_project_prefs(project_id);
    ")
}

#[derive(Debug, Serialize)]
pub struct ProjectPref { pub project_id: i64, pub favorite: bool, pub position: Option<i64> }

/// The caller's saved layout, limited to `visible` projects.
pub fn list(db: &Connection, member_id: i64, visible: &HashSet<i64>) -> rusqlite::Result<Vec<ProjectPref>> {
    let mut rows = db.prepare("SELECT project_id,favorite,position FROM member_project_prefs WHERE member_id=? ORDER BY favorite DESC, position, project_id")?
        .query_map([member_id], |r| Ok(ProjectPref { project_id: r.get(0)?, favorite: r.get(1)?, position: r.get(2)? }))?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    rows.retain(|p| visible.contains(&p.project_id));
    Ok(rows)
}

/// Drops a member's layout in one workspace (they left it).
pub fn forget(db: &Connection, group_id: i64, member_id: i64) -> rusqlite::Result<()> {
    db.execute("DELETE FROM member_project_prefs WHERE member_id=? AND project_id IN (SELECT id FROM projects WHERE group_id=?)", params![member_id, group_id])?;
    Ok(())
}

#[derive(Deserialize)]
pub struct LayoutInput {
    #[serde(default)] favorites: Vec<i64>,
    #[serde(default)] others: Vec<i64>,
}

/// `PUT /projects/prefs {favorites: [ids], others: [ids]}` — replaces the caller's layout for the
/// active workspace. Ids the caller cannot access (other workspace, no access, archived, deleted)
/// are ignored, so a stale client never fails; a repeated id keeps its first place and a project
/// named in both lists counts as a favourite. Projects the caller can access but did not name lose
/// their saved place. Answers with the stored layout.
pub async fn set_layout(State(state): State<AppState>, headers: HeaderMap, Json(input): Json<LayoutInput>) -> ApiResult<Vec<ProjectPref>> {
    let (actor, group_id, role) = active_group(&state, &headers)?;
    if input.favorites.len() > MAX_IDS || input.others.len() > MAX_IDS { return Err(bad_request("Too many projects")); }
    state.write_tx(move |db| {
        let visible = access::accessible_project_ids(db, actor.id, group_id, &role)?;
        let mut seen = HashSet::new();
        let mut rows: Vec<(i64, bool, i64)> = Vec::new();
        for (favorite, ids) in [(true, &input.favorites), (false, &input.others)] {
            let mut position = 0;
            for &id in ids {
                if !visible.contains(&id) || !seen.insert(id) { continue; }
                rows.push((id, favorite, position));
                position += 1;
            }
        }
        // Replace the layout of every project the caller can see (archived ones keep theirs).
        let mut del = db.prepare_cached("DELETE FROM member_project_prefs WHERE member_id=? AND project_id=?")?;
        for id in &visible { del.execute(params![actor.id, id])?; }
        let mut ins = db.prepare_cached("INSERT INTO member_project_prefs(member_id,project_id,favorite,position) VALUES(?,?,?,?)")?;
        for (id, favorite, position) in &rows { ins.execute(params![actor.id, id, favorite, position])?; }
        Ok(Json(list(db, actor.id, &visible)?))
    }).await
}
