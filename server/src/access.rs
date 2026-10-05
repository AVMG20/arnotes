// Project-level access control. Workspace (group) roles: Admin / Member / Client.
// Project roles (`project_members.role`): admin > editor > viewer.
//  - Workspace Admins implicitly hold `admin` on every project of their group.
//  - Everyone else only sees projects they are a project member of.
//  - A workspace Client is always clamped to `viewer`, whatever the stored row says.
// Every project/task/field/comment handler goes through `require_project` / `require_task`.
use axum::{extract::{Path, State}, http::{HeaderMap, StatusCode}, Json};
use rusqlite::{params, Connection, OptionalExtension};
use serde::{Deserialize, Serialize};
use std::collections::HashSet;

use crate::{active_group, bad_request, not_found, tasks, ApiError, ApiResult, AppState};

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum ProjectRole { Viewer, Editor, Admin }

impl ProjectRole {
    pub fn as_str(self) -> &'static str {
        match self { ProjectRole::Viewer => "viewer", ProjectRole::Editor => "editor", ProjectRole::Admin => "admin" }
    }
    pub fn parse(s: &str) -> Option<Self> {
        match s { "viewer" => Some(ProjectRole::Viewer), "editor" => Some(ProjectRole::Editor), "admin" => Some(ProjectRole::Admin), _ => None }
    }
}

fn no_permission(min: ProjectRole) -> ApiError {
    let msg = match min {
        ProjectRole::Admin => "Only project admins can do this",
        ProjectRole::Editor => "You have view-only access to this project",
        ProjectRole::Viewer => "No access to this project",
    };
    ApiError(StatusCode::FORBIDDEN, msg.into())
}

/// The caller's effective role on a project, or `None` when the project is not in the group or
/// the caller has no access (callers turn that into 404 so project existence is not leaked).
/// Archived projects (archive.rs) are invisible here (`None` → 404) like deleted ones; only the
/// archive endpoints and permanent deletion use [`project_role_any`].
pub fn project_role(db: &Connection, member_id: i64, group_id: i64, group_role: &str, project_id: i64) -> Result<Option<ProjectRole>, ApiError> {
    project_role_scoped(db, member_id, group_id, group_role, project_id, false)
}

/// Like [`project_role`], but archived projects count too.
pub fn project_role_any(db: &Connection, member_id: i64, group_id: i64, group_role: &str, project_id: i64) -> Result<Option<ProjectRole>, ApiError> {
    project_role_scoped(db, member_id, group_id, group_role, project_id, true)
}

/// [`require_project`] for live *and* archived projects.
pub fn require_project_any(db: &Connection, member_id: i64, group_id: i64, group_role: &str, project_id: i64, min: ProjectRole) -> Result<ProjectRole, ApiError> {
    let role = project_role_any(db, member_id, group_id, group_role, project_id)?.ok_or_else(not_found)?;
    if role < min { return Err(no_permission(min)); }
    Ok(role)
}

fn project_role_scoped(db: &Connection, member_id: i64, group_id: i64, group_role: &str, project_id: i64, include_archived: bool) -> Result<Option<ProjectRole>, ApiError> {
    let in_group: bool = db.query_row("SELECT EXISTS(SELECT 1 FROM projects WHERE id=? AND group_id=? AND (?3 OR archived_at IS NULL))", params![project_id, group_id, include_archived], |r| r.get(0))?;
    if !in_group { return Ok(None); }
    if group_role == "Admin" { return Ok(Some(ProjectRole::Admin)); }
    let stored: Option<String> = db.query_row("SELECT role FROM project_members WHERE project_id=? AND member_id=?", params![project_id, member_id], |r| r.get(0)).optional()?;
    let role = stored.as_deref().and_then(ProjectRole::parse);
    Ok(match (role, group_role) {
        (Some(_), "Client") => Some(ProjectRole::Viewer),
        (r, _) => r,
    })
}

/// 404 when the caller can't see the project, 403 when they can see it but their role is too low.
pub fn require_project(db: &Connection, member_id: i64, group_id: i64, group_role: &str, project_id: i64, min: ProjectRole) -> Result<ProjectRole, ApiError> {
    let role = project_role(db, member_id, group_id, group_role, project_id)?.ok_or_else(not_found)?;
    if role < min { return Err(no_permission(min)); }
    Ok(role)
}

/// Loads a task and checks the caller's role on its project.
pub fn require_task(db: &Connection, member_id: i64, group_id: i64, group_role: &str, task_id: i64, min: ProjectRole) -> Result<(tasks::Task, ProjectRole), ApiError> {
    let task = tasks::get_live_task(db, task_id)?; // tasks in the trash are 404
    let role = require_project(db, member_id, group_id, group_role, task.project_id, min)?;
    Ok((task, role))
}

/// Ids of every project in the group the member can see.
pub fn accessible_project_ids(db: &Connection, member_id: i64, group_id: i64, group_role: &str) -> rusqlite::Result<HashSet<i64>> {
    let ids = if group_role == "Admin" {
        db.prepare("SELECT id FROM projects WHERE group_id=? AND archived_at IS NULL")?.query_map([group_id], |r| r.get(0))?.collect::<rusqlite::Result<HashSet<i64>>>()?
    } else {
        db.prepare("SELECT p.id FROM projects p JOIN project_members pm ON pm.project_id=p.id WHERE p.group_id=? AND pm.member_id=? AND p.archived_at IS NULL")?
            .query_map(params![group_id, member_id], |r| r.get(0))?.collect::<rusqlite::Result<HashSet<i64>>>()?
    };
    Ok(ids)
}

/// Same as `accessible_project_ids` but looks the group role up itself (used by the websocket
/// relay, which only knows member + group). Empty set when the member left the group.
#[allow(dead_code)] // kept for the websocket relay / future callers
pub fn accessible_project_ids_for(db: &Connection, member_id: i64, group_id: i64) -> rusqlite::Result<HashSet<i64>> {
    let role: Option<String> = db.query_row("SELECT role FROM group_members WHERE group_id=? AND member_id=?", params![group_id, member_id], |r| r.get(0)).optional()?;
    match role { Some(role) => accessible_project_ids(db, member_id, group_id, &role), None => Ok(HashSet::new()) }
}

#[allow(dead_code)]
pub fn can_access_project(db: &Connection, member_id: i64, group_id: i64, group_role: &str, project_id: i64) -> bool {
    matches!(project_role(db, member_id, group_id, group_role, project_id), Ok(Some(_)))
}

/// True when `member_id` (any workspace role) can see the project — used to validate new
/// assignees / person-field values.
pub fn member_has_project_access(db: &Connection, member_id: i64, group_id: i64, project_id: i64) -> Result<bool, ApiError> {
    let role: Option<String> = db.query_row("SELECT role FROM group_members WHERE group_id=? AND member_id=?", params![group_id, member_id], |r| r.get(0)).optional()?;
    let Some(role) = role else { return Ok(false) };
    Ok(project_role(db, member_id, group_id, &role, project_id)?.is_some())
}

/// Validation helper for assignee / person values: 400 when the person can't see the project.
pub fn require_member_access(db: &Connection, member_id: i64, group_id: i64, project_id: i64) -> Result<(), ApiError> {
    if member_has_project_access(db, member_id, group_id, project_id)? { Ok(()) }
    else { Err(ApiError(StatusCode::BAD_REQUEST, "That person has no access to this project".into())) }
}

/// New assignees / watchers: project access, and not a hidden agent (agents.rs), unless the
/// actor picks itself (a hidden agent may take its own work).
pub fn require_assignable(db: &Connection, member_id: i64, group_id: i64, project_id: i64, actor_id: i64) -> Result<(), ApiError> {
    require_member_access(db, member_id, group_id, project_id)?;
    if member_id != actor_id && crate::agents::is_hidden(db, group_id, member_id)? {
        return Err(ApiError(StatusCode::BAD_REQUEST, "That assistant is hidden (or is an API key) and can't be assigned. Show it as a member (Workspace settings → API & MCP) first.".into()));
    }
    Ok(())
}

/// Grants a member access (insert or keep existing), clamping Clients to viewer.
pub fn grant(db: &Connection, project_id: i64, member_id: i64, group_role: &str, role: ProjectRole) -> rusqlite::Result<()> {
    let role = if group_role == "Client" { ProjectRole::Viewer } else { role };
    db.execute("INSERT OR IGNORE INTO project_members(project_id,member_id,role) VALUES(?,?,?)", params![project_id, member_id, role.as_str()])?;
    Ok(())
}

/// Project lead always has access: admin for employees, viewer for Clients (existing row kept).
pub fn grant_lead(db: &Connection, group_id: i64, project_id: i64, lead_id: i64) -> Result<(), ApiError> {
    let role: Option<String> = db.query_row("SELECT role FROM group_members WHERE group_id=? AND member_id=?", params![group_id, lead_id], |r| r.get(0)).optional()?;
    if let Some(role) = role { grant(db, project_id, lead_id, &role, ProjectRole::Admin)?; }
    Ok(())
}

/// Member became a workspace Client: every project row of this group drops to viewer, and their
/// notifications about private comments (employees only, comments.rs) go.
pub fn clamp_client(db: &Connection, group_id: i64, member_id: i64) -> rusqlite::Result<()> {
    db.execute("UPDATE project_members SET role='viewer' WHERE member_id=? AND project_id IN (SELECT id FROM projects WHERE group_id=?)", params![member_id, group_id])?;
    db.execute("DELETE FROM notifications WHERE member_id=? AND group_id=? AND note_id IS NULL AND comment_id IN (SELECT id FROM comments WHERE private=1)", params![member_id, group_id])?;
    Ok(())
}

/// Member left the workspace: drop their access to its projects.
pub fn revoke_all(db: &Connection, group_id: i64, member_id: i64) -> rusqlite::Result<()> {
    db.execute("DELETE FROM project_members WHERE member_id=? AND project_id IN (SELECT id FROM projects WHERE group_id=?)", params![member_id, group_id])?;
    crate::project_prefs::forget(db, group_id, member_id)?; // their sidebar layout in this workspace goes too
    Ok(())
}

// --- Project access API ---------------------------------------------------------------------

#[derive(Debug, Serialize)]
pub struct ProjectMember { pub project_id: i64, pub member_id: i64, pub role: String }
#[derive(Deserialize)]
pub struct AddMemberInput { pub member_id: i64, pub role: String }
#[derive(Deserialize)]
pub struct RoleInput { pub role: String }

/// Explicit project memberships of the given (visible) projects. Client rows are reported as
/// `viewer` whatever is stored. Workspace Admins without a row are NOT listed (implicit access).
pub fn list_project_members(db: &Connection, group_id: i64, visible: &HashSet<i64>) -> rusqlite::Result<Vec<ProjectMember>> {
    let rows = db.prepare(
        "SELECT pm.project_id, pm.member_id, CASE WHEN gm.role='Client' THEN 'viewer' ELSE pm.role END
         FROM project_members pm JOIN projects p ON p.id=pm.project_id
         JOIN group_members gm ON gm.group_id=p.group_id AND gm.member_id=pm.member_id
         WHERE p.group_id=? ORDER BY pm.project_id, pm.member_id")?
        .query_map([group_id], |r| Ok(ProjectMember { project_id: r.get(0)?, member_id: r.get(1)?, role: r.get(2)? }))?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    Ok(rows.into_iter().filter(|m| visible.contains(&m.project_id)).collect())
}

fn target_group_role(db: &Connection, group_id: i64, member_id: i64) -> Result<String, ApiError> {
    db.query_row("SELECT role FROM group_members WHERE group_id=? AND member_id=?", params![group_id, member_id], |r| r.get(0)).optional()?.ok_or_else(not_found)
}

fn parse_role_for(group_role: &str, role: &str) -> Result<ProjectRole, ApiError> {
    let role = ProjectRole::parse(role).ok_or_else(|| bad_request("Role must be admin, editor or viewer"))?;
    if group_role == "Client" && role != ProjectRole::Viewer { return Err(bad_request("Clients can only be viewers")); }
    Ok(role)
}

/// Refuses to leave a project without any admin, unless a workspace Admin exists (they always
/// have admin rights implicitly, so the project stays manageable).
fn ensure_admin_remains(db: &Connection, group_id: i64, project_id: i64, member_id: i64, new_role: Option<ProjectRole>) -> Result<(), ApiError> {
    let current: Option<String> = db.query_row("SELECT role FROM project_members WHERE project_id=? AND member_id=?", params![project_id, member_id], |r| r.get(0)).optional()?;
    if current.as_deref() != Some("admin") || new_role == Some(ProjectRole::Admin) { return Ok(()); }
    let other_admins: i64 = db.query_row("SELECT COUNT(*) FROM project_members WHERE project_id=? AND role='admin' AND member_id<>?", params![project_id, member_id], |r| r.get(0))?;
    let workspace_admin: bool = db.query_row("SELECT EXISTS(SELECT 1 FROM group_members WHERE group_id=? AND role='Admin' AND member_id<>?)", params![group_id, member_id], |r| r.get(0))?;
    if other_admins == 0 && !workspace_admin { return Err(bad_request("A project needs at least one admin")); }
    Ok(())
}

fn member_output(db: &Connection, project_id: i64, member_id: i64, group_role: &str) -> Result<ProjectMember, ApiError> {
    let role: String = db.query_row("SELECT role FROM project_members WHERE project_id=? AND member_id=?", params![project_id, member_id], |r| r.get(0))?;
    let role = if group_role == "Client" { "viewer".to_string() } else { role };
    Ok(ProjectMember { project_id, member_id, role })
}

/// `POST /projects/{id}/members {member_id, role}` — project admin (or workspace Admin).
/// Upserts: an existing member gets the new role.
pub async fn add_project_member(State(state): State<AppState>, headers: HeaderMap, Path(project_id): Path<i64>, Json(input): Json<AddMemberInput>) -> ApiResult<ProjectMember> {
    let (actor, group_id, role) = active_group(&state, &headers)?;
    state.clone().write_tx(move |db| {
        require_project(&db, actor.id, group_id, &role, project_id, ProjectRole::Admin)?;
        let target_role = target_group_role(&db, group_id, input.member_id)?;
        let new_role = parse_role_for(&target_role, &input.role)?;
        ensure_admin_remains(&db, group_id, project_id, input.member_id, Some(new_role))?;
        db.execute("INSERT INTO project_members(project_id,member_id,role) VALUES(?,?,?) ON CONFLICT(project_id,member_id) DO UPDATE SET role=excluded.role",
            params![project_id, input.member_id, new_role.as_str()])?;
        let out = member_output(&db, project_id, input.member_id, &target_role)?;
        state.emit(serde_json::json!({"type":"project_access_changed","group_id":group_id,"project_id":project_id,"member_id":input.member_id,"actor_id":actor.id}));
        Ok(Json(out))
    }).await
}

/// `PUT /projects/{id}/members/{member_id} {role}`
pub async fn update_project_member(State(state): State<AppState>, headers: HeaderMap, Path((project_id, member_id)): Path<(i64, i64)>, Json(input): Json<RoleInput>) -> ApiResult<ProjectMember> {
    let (actor, group_id, role) = active_group(&state, &headers)?;
    state.clone().write_tx(move |db| {
        require_project(&db, actor.id, group_id, &role, project_id, ProjectRole::Admin)?;
        let target_role = target_group_role(&db, group_id, member_id)?;
        let new_role = parse_role_for(&target_role, &input.role)?;
        ensure_admin_remains(&db, group_id, project_id, member_id, Some(new_role))?;
        if db.execute("UPDATE project_members SET role=? WHERE project_id=? AND member_id=?", params![new_role.as_str(), project_id, member_id])? == 0 { return Err(not_found()); }
        let out = member_output(&db, project_id, member_id, &target_role)?;
        state.emit(serde_json::json!({"type":"project_access_changed","group_id":group_id,"project_id":project_id,"member_id":member_id,"actor_id":actor.id}));
        Ok(Json(out))
    }).await
}

/// `DELETE /projects/{id}/members/{member_id}` — task assignments are kept on purpose.
pub async fn remove_project_member(State(state): State<AppState>, headers: HeaderMap, Path((project_id, member_id)): Path<(i64, i64)>) -> Result<StatusCode, ApiError> {
    let (actor, group_id, role) = active_group(&state, &headers)?;
    state.clone().write_tx(move |db| {
        require_project(&db, actor.id, group_id, &role, project_id, ProjectRole::Admin)?;
        ensure_admin_remains(&db, group_id, project_id, member_id, None)?;
        if db.execute("DELETE FROM project_members WHERE project_id=? AND member_id=?", params![project_id, member_id])? == 0 { return Err(not_found()); }
        state.emit(serde_json::json!({"type":"project_access_changed","group_id":group_id,"project_id":project_id,"member_id":member_id,"actor_id":actor.id}));
        Ok(StatusCode::NO_CONTENT)
    }).await
}
