use axum::{
    extract::{ws::{Message, WebSocket, WebSocketUpgrade}, Path, State},
    http::{header, HeaderMap, StatusCode},
    response::{IntoResponse, Response},
    routing::{get, post},
    Json, Router,
};
use argon2::{password_hash::{PasswordHash, PasswordHasher, PasswordVerifier, SaltString}, Argon2};
use rand_core::{OsRng, RngCore};
use rusqlite::{params, Connection, OptionalExtension};
use serde::{Deserialize, Serialize};
use std::{collections::HashMap, env, net::SocketAddr, sync::{Arc, Mutex}, time::{Duration, Instant}};
use tokio::sync::broadcast;
use tower_http::services::{ServeDir, ServeFile};

type Db = Arc<Mutex<Connection>>;
type ApiResult<T> = Result<Json<T>, ApiError>;
#[derive(Clone)]
struct AppState {
    db: Db,
    sessions: Arc<Mutex<HashMap<String, Session>>>,
    events: broadcast::Sender<String>,
}
#[derive(Clone, Copy)]
struct Session { member_id: i64, expires: Instant }

impl AppState {
    fn emit(&self, value: serde_json::Value) { let _ = self.events.send(value.to_string()); }
}

#[derive(Debug)]
struct ApiError(StatusCode, String);

impl IntoResponse for ApiError {
    fn into_response(self) -> Response {
        (self.0, Json(serde_json::json!({ "error": self.1 }))).into_response()
    }
}

impl From<rusqlite::Error> for ApiError {
    fn from(value: rusqlite::Error) -> Self {
        eprintln!("database error: {value}");
        Self(StatusCode::INTERNAL_SERVER_ERROR, "Database error".into())
    }
}

fn bad_request(message: &str) -> ApiError { ApiError(StatusCode::BAD_REQUEST, message.into()) }
fn not_found() -> ApiError { ApiError(StatusCode::NOT_FOUND, "Not found".into()) }
fn unauthorized() -> ApiError { ApiError(StatusCode::UNAUTHORIZED, "Sign in required".into()) }
fn forbidden() -> ApiError { ApiError(StatusCode::FORBIDDEN, "Employees only".into()) }
fn lock(db: &Db) -> Result<std::sync::MutexGuard<'_, Connection>, ApiError> {
    db.lock().map_err(|_| ApiError(StatusCode::INTERNAL_SERVER_ERROR, "Database unavailable".into()))
}

#[derive(Debug, Serialize)]
struct Project {
    id: i64,
    name: String,
    description: String,
    color: String,
    icon: String,
    created_at: String,
}

#[derive(Debug, Serialize, Clone)]
struct Member {
    id: i64,
    name: String,
    email: String,
    color: String,
    role: String,
}

#[derive(Debug, Serialize)]
struct Task {
    id: i64,
    project_id: i64,
    title: String,
    description: String,
    status: String,
    priority: String,
    assignee_id: Option<i64>,
    due_date: Option<String>,
    position: i64,
    created_at: String,
}

#[derive(Serialize)]
struct Workspace { projects: Vec<Project>, members: Vec<Member>, tasks: Vec<Task> }

#[derive(Deserialize)]
struct ProjectInput { name: String, description: String, color: String, icon: String }

#[derive(Deserialize)]
struct MemberInput { name: String, email: String, color: String, role: String, password: Option<String> }

#[derive(Deserialize)]
struct LoginInput { email: String, password: String }
#[derive(Serialize)]
struct AuthOutput { member: Option<Member> }
#[derive(Deserialize)]
struct ContentInput { content: String }
#[derive(Serialize)]
struct ContentOutput { content: String }
#[derive(Debug, Serialize)]
struct ActivityItem { id: i64, task_id: i64, member_id: i64, content: String, created_at: String }
#[derive(Serialize)]
struct Activity { updates: Vec<ActivityItem>, comments: Vec<ActivityItem> }

fn password_hash(password: &str) -> Result<String, ApiError> {
    let salt = SaltString::generate(&mut OsRng);
    Argon2::default().hash_password(password.as_bytes(), &salt)
        .map(|h| h.to_string()).map_err(|_| ApiError(StatusCode::INTERNAL_SERVER_ERROR, "Password hashing failed".into()))
}
fn cookie_token(headers: &HeaderMap) -> Option<&str> {
    headers.get(header::COOKIE)?.to_str().ok()?.split(';').find_map(|part| part.trim().strip_prefix("folio_session="))
}
fn session_member(state: &AppState, headers: &HeaderMap) -> Result<Member, ApiError> {
    let token = cookie_token(headers).ok_or_else(unauthorized)?;
    let id = {
        let mut sessions = state.sessions.lock().map_err(|_| unauthorized())?;
        sessions.retain(|_, session| session.expires > Instant::now());
        sessions.get(token).map(|s| s.member_id).ok_or_else(unauthorized)?
    };
    let db = lock(&state.db)?;
    get_member(&db, id).map_err(|_| unauthorized())
}
fn employee(state: &AppState, headers: &HeaderMap) -> Result<Member, ApiError> {
    let member = session_member(state, headers)?;
    if member.role == "Admin" || member.role == "Member" { Ok(member) } else { Err(forbidden()) }
}

async fn login(State(state): State<AppState>, Json(input): Json<LoginInput>) -> Result<impl IntoResponse, ApiError> {
    let member = {
        let db = lock(&state.db)?;
        let row: Option<(i64, String)> = db.query_row("SELECT id,password_hash FROM members WHERE lower(email)=lower(?)", [input.email.trim()], |r| Ok((r.get(0)?, r.get(1)?))).optional()?;
        let (id, hash) = row.ok_or_else(unauthorized)?;
        let parsed = PasswordHash::new(&hash).map_err(|_| unauthorized())?;
        Argon2::default().verify_password(input.password.as_bytes(), &parsed).map_err(|_| unauthorized())?;
        get_member(&db, id)?
    };
    let mut bytes = [0u8; 32];
    OsRng.fill_bytes(&mut bytes);
    let token: String = bytes.iter().map(|b| format!("{b:02x}")).collect();
    state.sessions.lock().map_err(|_| unauthorized())?.insert(token.clone(), Session { member_id: member.id, expires: Instant::now() + Duration::from_secs(8 * 3600) });
    let secure = if env::var("FOLIO_SECURE_COOKIE").as_deref() == Ok("1") { "; Secure" } else { "" };
    let cookie = format!("folio_session={token}; HttpOnly; SameSite=Lax; Path=/; Max-Age=28800{secure}");
    Ok(([(header::SET_COOKIE, cookie)], Json(AuthOutput { member: Some(member) })))
}
async fn me(State(state): State<AppState>, headers: HeaderMap) -> Json<AuthOutput> {
    Json(AuthOutput { member: session_member(&state, &headers).ok() })
}
async fn logout(State(state): State<AppState>, headers: HeaderMap) -> impl IntoResponse {
    if let Some(token) = cookie_token(&headers) { if let Ok(mut sessions) = state.sessions.lock() { sessions.remove(token); } }
    ([(header::SET_COOKIE, "folio_session=; HttpOnly; SameSite=Lax; Path=/; Max-Age=0")], StatusCode::NO_CONTENT)
}

#[derive(Deserialize)]
struct TaskInput {
    project_id: i64,
    title: String,
    description: String,
    status: String,
    priority: String,
    assignee_id: Option<i64>,
    due_date: Option<String>,
    position: i64,
}

fn project_row(row: &rusqlite::Row) -> rusqlite::Result<Project> {
    Ok(Project { id: row.get(0)?, name: row.get(1)?, description: row.get(2)?, color: row.get(3)?, icon: row.get(4)?, created_at: row.get(5)? })
}
fn member_row(row: &rusqlite::Row) -> rusqlite::Result<Member> {
    Ok(Member { id: row.get(0)?, name: row.get(1)?, email: row.get(2)?, color: row.get(3)?, role: row.get(4)? })
}
fn task_row(row: &rusqlite::Row) -> rusqlite::Result<Task> {
    Ok(Task { id: row.get(0)?, project_id: row.get(1)?, title: row.get(2)?, description: row.get(3)?, status: row.get(4)?, priority: row.get(5)?, assignee_id: row.get(6)?, due_date: row.get(7)?, position: row.get(8)?, created_at: row.get(9)? })
}
fn get_project(db: &Connection, id: i64) -> Result<Project, ApiError> {
    db.query_row("SELECT id,name,description,color,icon,created_at FROM projects WHERE id=?", [id], project_row).optional()?.ok_or_else(not_found)
}
fn get_member(db: &Connection, id: i64) -> Result<Member, ApiError> {
    db.query_row("SELECT id,name,email,color,role FROM members WHERE id=?", [id], member_row).optional()?.ok_or_else(not_found)
}
fn get_task(db: &Connection, id: i64) -> Result<Task, ApiError> {
    db.query_row("SELECT id,project_id,title,description,CASE WHEN board_status='backlog' THEN 'backlog' ELSE status END,priority,assignee_id,due_date,position,created_at FROM tasks WHERE id=?", [id], task_row).optional()?.ok_or_else(not_found)
}

async fn workspace(State(state): State<AppState>, headers: HeaderMap) -> ApiResult<Workspace> {
    session_member(&state, &headers)?;
    let db = lock(&state.db)?;
    let projects = db.prepare("SELECT id,name,description,color,icon,created_at FROM projects ORDER BY id")?.query_map([], project_row)?.collect::<rusqlite::Result<Vec<_>>>()?;
    let members = db.prepare("SELECT id,name,email,color,role FROM members ORDER BY id")?.query_map([], member_row)?.collect::<rusqlite::Result<Vec<_>>>()?;
    let tasks = db.prepare("SELECT id,project_id,title,description,CASE WHEN board_status='backlog' THEN 'backlog' ELSE status END,priority,assignee_id,due_date,position,created_at FROM tasks ORDER BY position,id")?.query_map([], task_row)?.collect::<rusqlite::Result<Vec<_>>>()?;
    Ok(Json(Workspace { projects, members, tasks }))
}

async fn create_project(State(state): State<AppState>, headers: HeaderMap, Json(input): Json<ProjectInput>) -> ApiResult<Project> {
    employee(&state, &headers)?;
    if input.name.trim().is_empty() { return Err(bad_request("Project name is required")); }
    let db = lock(&state.db)?;
    db.execute("INSERT INTO projects(name,description,color,icon) VALUES(?,?,?,?)", params![input.name.trim(), input.description, input.color, input.icon])?;
    let project = get_project(&db, db.last_insert_rowid())?;
    state.emit(serde_json::json!({"type":"project_changed","project_id":project.id}));
    Ok(Json(project))
}

async fn update_project(State(state): State<AppState>, headers: HeaderMap, Path(id): Path<i64>, Json(input): Json<ProjectInput>) -> ApiResult<Project> {
    employee(&state, &headers)?;
    if input.name.trim().is_empty() { return Err(bad_request("Project name is required")); }
    let db = lock(&state.db)?;
    if db.execute("UPDATE projects SET name=?,description=?,color=?,icon=? WHERE id=?", params![input.name.trim(), input.description, input.color, input.icon, id])? == 0 { return Err(not_found()); }
    let project = get_project(&db, id)?;
    state.emit(serde_json::json!({"type":"project_changed","project_id":id}));
    Ok(Json(project))
}

async fn delete_project(State(state): State<AppState>, headers: HeaderMap, Path(id): Path<i64>) -> Result<StatusCode, ApiError> {
    employee(&state, &headers)?;
    let db = lock(&state.db)?;
    if db.execute("DELETE FROM projects WHERE id=?", [id])? == 0 { return Err(not_found()); }
    state.emit(serde_json::json!({"type":"project_deleted","project_id":id}));
    Ok(StatusCode::NO_CONTENT)
}

async fn create_member(State(state): State<AppState>, headers: HeaderMap, Json(input): Json<MemberInput>) -> ApiResult<Member> {
    if session_member(&state, &headers)?.role != "Admin" { return Err(forbidden()); }
    if input.name.trim().is_empty() || input.email.trim().is_empty() { return Err(bad_request("Name and email are required")); }
    if !["Admin", "Member", "Client"].contains(&input.role.as_str()) { return Err(bad_request("Invalid role")); }
    let password = input.password.as_deref().filter(|p| !p.is_empty()).unwrap_or("folio-demo");
    let hash = password_hash(password)?;
    let db = lock(&state.db)?;
    let result = db.execute("INSERT INTO members(name,email,color,role,password_hash) VALUES(?,?,?,?,?)", params![input.name.trim(), input.email.trim(), input.color, input.role, hash]);
    if let Err(rusqlite::Error::SqliteFailure(_, Some(message))) = &result {
        if message.contains("UNIQUE") { return Err(bad_request("That email is already in the workspace")); }
    }
    result?;
    let member = get_member(&db, db.last_insert_rowid())?;
    state.emit(serde_json::json!({"type":"member_changed"}));
    Ok(Json(member))
}

async fn delete_member(State(state): State<AppState>, headers: HeaderMap, Path(id): Path<i64>) -> Result<StatusCode, ApiError> {
    if session_member(&state, &headers)?.role != "Admin" { return Err(forbidden()); }
    let db = lock(&state.db)?;
    if db.execute("DELETE FROM members WHERE id=?", [id])? == 0 { return Err(not_found()); }
    state.emit(serde_json::json!({"type":"member_changed"}));
    Ok(StatusCode::NO_CONTENT)
}

fn validate_task(input: &TaskInput) -> Result<(), ApiError> {
    if input.title.trim().is_empty() { return Err(bad_request("Task title is required")); }
    if !["backlog", "todo", "in_progress", "done"].contains(&input.status.as_str()) { return Err(bad_request("Invalid status")); }
    if !["low", "medium", "high"].contains(&input.priority.as_str()) { return Err(bad_request("Invalid priority")); }
    Ok(())
}

async fn create_task(State(state): State<AppState>, headers: HeaderMap, Json(input): Json<TaskInput>) -> ApiResult<Task> {
    employee(&state, &headers)?;
    validate_task(&input)?;
    let db = lock(&state.db)?;
    get_project(&db, input.project_id)?;
    if let Some(id) = input.assignee_id { get_member(&db, id)?; }
    let (status, board_status) = if input.status == "backlog" { ("todo", "backlog") } else { (input.status.as_str(), "") };
    db.execute("INSERT INTO tasks(project_id,title,description,status,board_status,priority,assignee_id,due_date,position) VALUES(?,?,?,?,?,?,?,?,?)", params![input.project_id, input.title.trim(), input.description, status, board_status, input.priority, input.assignee_id, input.due_date.filter(|d| !d.is_empty()), input.position])?;
    let task = get_task(&db, db.last_insert_rowid())?;
    state.emit(serde_json::json!({"type":"task_changed","task_id":task.id,"project_id":task.project_id}));
    Ok(Json(task))
}

async fn update_task(State(state): State<AppState>, headers: HeaderMap, Path(id): Path<i64>, Json(input): Json<TaskInput>) -> ApiResult<Task> {
    employee(&state, &headers)?;
    validate_task(&input)?;
    let db = lock(&state.db)?;
    get_project(&db, input.project_id)?;
    if let Some(member_id) = input.assignee_id { get_member(&db, member_id)?; }
    let (status, board_status) = if input.status == "backlog" { ("todo", "backlog") } else { (input.status.as_str(), "") };
    if db.execute("UPDATE tasks SET project_id=?,title=?,description=?,status=?,board_status=?,priority=?,assignee_id=?,due_date=?,position=? WHERE id=?", params![input.project_id, input.title.trim(), input.description, status, board_status, input.priority, input.assignee_id, input.due_date.filter(|d| !d.is_empty()), input.position, id])? == 0 { return Err(not_found()); }
    let task = get_task(&db, id)?;
    state.emit(serde_json::json!({"type":"task_changed","task_id":id,"project_id":task.project_id}));
    Ok(Json(task))
}

async fn delete_task(State(state): State<AppState>, headers: HeaderMap, Path(id): Path<i64>) -> Result<StatusCode, ApiError> {
    employee(&state, &headers)?;
    let db = lock(&state.db)?;
    let project_id = get_task(&db, id)?.project_id;
    if db.execute("DELETE FROM tasks WHERE id=?", [id])? == 0 { return Err(not_found()); }
    state.emit(serde_json::json!({"type":"task_deleted","task_id":id,"project_id":project_id}));
    Ok(StatusCode::NO_CONTENT)
}

fn activity_row(row: &rusqlite::Row) -> rusqlite::Result<ActivityItem> {
    Ok(ActivityItem { id: row.get(0)?, task_id: row.get(1)?, member_id: row.get(2)?, content: row.get(3)?, created_at: row.get(4)? })
}
fn get_activity_item(db: &Connection, table: &str, id: i64) -> Result<ActivityItem, ApiError> {
    // `table` is only passed as a compile-time constant from the two handlers below.
    Ok(db.query_row(&format!("SELECT id,task_id,member_id,content,created_at FROM {table} WHERE id=?"), [id], activity_row)?)
}
async fn activity(State(state): State<AppState>, headers: HeaderMap, Path(id): Path<i64>) -> ApiResult<Activity> {
    session_member(&state, &headers)?;
    let db = lock(&state.db)?;
    get_task(&db, id)?;
    let updates = db.prepare("SELECT id,task_id,member_id,content,created_at FROM task_updates WHERE task_id=? ORDER BY id")?.query_map([id], activity_row)?.collect::<rusqlite::Result<Vec<_>>>()?;
    let comments = db.prepare("SELECT id,task_id,member_id,content,created_at FROM comments WHERE task_id=? ORDER BY id")?.query_map([id], activity_row)?.collect::<rusqlite::Result<Vec<_>>>()?;
    Ok(Json(Activity { updates, comments }))
}
async fn add_update(State(state): State<AppState>, headers: HeaderMap, Path(id): Path<i64>, Json(input): Json<ContentInput>) -> ApiResult<ActivityItem> {
    let member = employee(&state, &headers)?;
    if input.content.trim().is_empty() { return Err(bad_request("Status update cannot be empty")); }
    let db = lock(&state.db)?;
    let task = get_task(&db, id)?;
    db.execute("INSERT INTO task_updates(task_id,member_id,content) VALUES(?,?,?)", params![id, member.id, input.content.trim()])?;
    let update = get_activity_item(&db, "task_updates", db.last_insert_rowid())?;
    state.emit(serde_json::json!({"type":"task_update","task_id":id,"project_id":task.project_id,"update":update}));
    Ok(Json(update))
}
async fn add_comment(State(state): State<AppState>, headers: HeaderMap, Path(id): Path<i64>, Json(input): Json<ContentInput>) -> ApiResult<ActivityItem> {
    let member = session_member(&state, &headers)?;
    if input.content.trim().is_empty() { return Err(bad_request("Comment cannot be empty")); }
    let db = lock(&state.db)?;
    let task = get_task(&db, id)?;
    db.execute("INSERT INTO comments(task_id,member_id,content) VALUES(?,?,?)", params![id, member.id, input.content.trim()])?;
    let comment = get_activity_item(&db, "comments", db.last_insert_rowid())?;
    state.emit(serde_json::json!({"type":"comment","task_id":id,"project_id":task.project_id,"comment":comment}));
    Ok(Json(comment))
}
async fn get_private_description(State(state): State<AppState>, headers: HeaderMap, Path(id): Path<i64>) -> ApiResult<ContentOutput> {
    employee(&state, &headers)?;
    let db = lock(&state.db)?;
    get_task(&db, id)?;
    let content = db.query_row("SELECT content FROM task_private_descriptions WHERE task_id=?", [id], |r| r.get(0)).optional()?.unwrap_or_default();
    Ok(Json(ContentOutput { content }))
}
async fn put_private_description(State(state): State<AppState>, headers: HeaderMap, Path(id): Path<i64>, Json(input): Json<ContentInput>) -> ApiResult<ContentOutput> {
    employee(&state, &headers)?;
    if input.content.len() > 262_144 { return Err(bad_request("Private description is too long")); }
    let db = lock(&state.db)?;
    let task = get_task(&db, id)?;
    db.execute("INSERT INTO task_private_descriptions(task_id,content) VALUES(?,?) ON CONFLICT(task_id) DO UPDATE SET content=excluded.content", params![id, input.content])?;
    state.emit(serde_json::json!({"type":"private_description_changed","task_id":id,"project_id":task.project_id}));
    Ok(Json(ContentOutput { content: input.content }))
}
async fn websocket(State(state): State<AppState>, headers: HeaderMap, ws: WebSocketUpgrade) -> Result<impl IntoResponse, ApiError> {
    session_member(&state, &headers)?;
    Ok(ws.on_upgrade(move |socket| websocket_loop(socket, state.events.subscribe())))
}
async fn websocket_loop(mut socket: WebSocket, mut receiver: broadcast::Receiver<String>) {
    loop {
        tokio::select! {
            incoming = socket.recv() => {
                if incoming.is_none() || matches!(incoming, Some(Ok(Message::Close(_)))) { break; }
            }
            result = receiver.recv() => match result {
                Ok(payload) => if socket.send(Message::Text(payload.into())).await.is_err() { break; },
                Err(broadcast::error::RecvError::Lagged(_)) => continue,
                Err(broadcast::error::RecvError::Closed) => break,
            }
        }
    }
}

fn init(db: &Connection, demo_password_hash: &str) -> rusqlite::Result<()> {
    db.execute_batch(r#"
        PRAGMA foreign_keys = ON;
        PRAGMA journal_mode = WAL;
        CREATE TABLE IF NOT EXISTS projects (
          id INTEGER PRIMARY KEY, name TEXT NOT NULL, description TEXT NOT NULL DEFAULT '',
          color TEXT NOT NULL DEFAULT '#8078e9', icon TEXT NOT NULL DEFAULT 'layers',
          created_at TEXT NOT NULL DEFAULT (datetime('now'))
        );
        CREATE TABLE IF NOT EXISTS members (
          id INTEGER PRIMARY KEY, name TEXT NOT NULL, email TEXT NOT NULL UNIQUE,
          color TEXT NOT NULL DEFAULT '#b7a4e8', role TEXT NOT NULL DEFAULT 'Member',
          password_hash TEXT NOT NULL DEFAULT ''
        );
        CREATE TABLE IF NOT EXISTS tasks (
          id INTEGER PRIMARY KEY, project_id INTEGER NOT NULL REFERENCES projects(id) ON DELETE CASCADE,
          title TEXT NOT NULL, description TEXT NOT NULL DEFAULT '',
          status TEXT NOT NULL DEFAULT 'todo' CHECK(status IN ('todo','in_progress','done')),
          board_status TEXT NOT NULL DEFAULT '',
          priority TEXT NOT NULL DEFAULT 'medium' CHECK(priority IN ('low','medium','high')),
          assignee_id INTEGER REFERENCES members(id) ON DELETE SET NULL,
          due_date TEXT, position INTEGER NOT NULL DEFAULT 0,
          created_at TEXT NOT NULL DEFAULT (datetime('now'))
        );
        CREATE INDEX IF NOT EXISTS idx_tasks_project_status ON tasks(project_id,status,position);
        CREATE TABLE IF NOT EXISTS task_private_descriptions (
          task_id INTEGER PRIMARY KEY REFERENCES tasks(id) ON DELETE CASCADE,
          content TEXT NOT NULL DEFAULT ''
        );
        CREATE TABLE IF NOT EXISTS task_updates (
          id INTEGER PRIMARY KEY, task_id INTEGER NOT NULL REFERENCES tasks(id) ON DELETE CASCADE,
          member_id INTEGER NOT NULL REFERENCES members(id) ON DELETE CASCADE,
          content TEXT NOT NULL, created_at TEXT NOT NULL DEFAULT (datetime('now'))
        );
        CREATE TABLE IF NOT EXISTS comments (
          id INTEGER PRIMARY KEY, task_id INTEGER NOT NULL REFERENCES tasks(id) ON DELETE CASCADE,
          member_id INTEGER NOT NULL REFERENCES members(id) ON DELETE CASCADE,
          content TEXT NOT NULL, created_at TEXT NOT NULL DEFAULT (datetime('now'))
        );
        CREATE INDEX IF NOT EXISTS idx_task_updates_task ON task_updates(task_id,id);
        CREATE INDEX IF NOT EXISTS idx_comments_task ON comments(task_id,id);
    "#)?;
    let has_password_hash = db.prepare("PRAGMA table_info(members)")?.query_map([], |r| r.get::<_, String>(1))?.collect::<rusqlite::Result<Vec<_>>>()?.iter().any(|name| name == "password_hash");
    if !has_password_hash { db.execute("ALTER TABLE members ADD COLUMN password_hash TEXT NOT NULL DEFAULT ''", [])?; }
    let has_board_status = db.prepare("PRAGMA table_info(tasks)")?.query_map([], |r| r.get::<_, String>(1))?.collect::<rusqlite::Result<Vec<_>>>()?.iter().any(|name| name == "board_status");
    if !has_board_status {
        db.execute("ALTER TABLE tasks ADD COLUMN board_status TEXT NOT NULL DEFAULT ''", [])?;
        db.execute("UPDATE tasks SET board_status='backlog' WHERE status='todo' AND title IN ('Explore visual directions','Map onboarding flow')", [])?;
    }
    let count: i64 = db.query_row("SELECT COUNT(*) FROM projects", [], |r| r.get(0))?;
    if count == 0 {
        db.execute_batch(r#"
            INSERT INTO members(name,email,color,role) VALUES
              ('Olivia Rhye','olivia@folio.team','#9b8fe6','Admin'),
              ('Phoenix Baker','phoenix@folio.team','#e3a589','Member'),
              ('Lana Steiner','lana@folio.team','#83b8b1','Member'),
              ('Demi Wilkinson','demi@folio.team','#c29cb8','Member'),
              ('Client Preview','client@folio.team','#98a8bc','Client');
            INSERT INTO projects(name,description,color,icon) VALUES
              ('Website refresh','A fresh look and feel for our digital home.','#8c7be8','sparkles'),
              ('Mobile app','Building a more seamless experience on the go.','#e3a278','smartphone'),
              ('Brand guidelines','Making every touchpoint feel unmistakably us.','#79b4aa','palette'),
              ('Product launch','Everything we need for a great release.','#8aa6dc','rocket');
            INSERT INTO tasks(project_id,title,description,status,priority,assignee_id,due_date,position) VALUES
              (1,'Audit current website','Review the existing pages and identify opportunities for improvement.','todo','medium',1,date('now','+2 days'),0),
              (1,'Explore visual directions','Collect references and establish a moodboard for the new site.','todo','high',2,date('now','+4 days'),1),
              (1,'Write homepage copy','Craft clear and welcoming copy for the refreshed homepage.','todo','low',3,date('now','+7 days'),2),
              (1,'Design new homepage','Create the primary layouts and responsive variants.','in_progress','high',1,date('now','+3 days'),0),
              (1,'Update component library','Bring shared components in line with the new visual system.','in_progress','medium',4,date('now','+6 days'),1),
              (1,'Kickoff & project brief','Align the team on goals, scope, and timeline.','done','medium',2,date('now','-3 days'),0),
              (1,'Gather stakeholder feedback','Collect input from the broader team.','done','low',3,date('now','-1 day'),1),
              (2,'Map onboarding flow','','todo','high',2,date('now','+5 days'),0),
              (2,'Prototype dashboard','','in_progress','medium',1,date('now','+8 days'),0),
              (3,'Define brand voice','','todo','medium',3,date('now','+9 days'),0),
              (4,'Plan launch timeline','','todo','high',4,date('now','+12 days'),0);
            UPDATE tasks SET board_status='backlog' WHERE status='todo' AND title IN ('Explore visual directions','Map onboarding flow');
        "#)?;
    }
    db.execute("INSERT OR IGNORE INTO members(name,email,color,role,password_hash) VALUES('Client Preview','client@folio.team','#98a8bc','Client',?)", [demo_password_hash])?;
    db.execute("UPDATE members SET password_hash=? WHERE password_hash=''", [demo_password_hash])?;
    Ok(())
}

#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    let db_path = env::var("DATABASE_URL").unwrap_or_else(|_| "folio.db".into());
    let db = Connection::open(db_path)?;
    let demo_password = env::var("FOLIO_DEMO_PASSWORD").unwrap_or_else(|_| "folio-demo".into());
    let demo_hash = password_hash(&demo_password).map_err(|e| e.1)?;
    init(&db, &demo_hash)?;
    let (events, _) = broadcast::channel(512);
    let state = AppState { db: Arc::new(Mutex::new(db)), sessions: Arc::new(Mutex::new(HashMap::new())), events };
    let api = Router::new()
        .route("/auth/login", post(login))
        .route("/auth/me", get(me))
        .route("/auth/logout", post(logout))
        .route("/ws", get(websocket))
        .route("/workspace", get(workspace))
        .route("/projects", post(create_project))
        .route("/projects/{id}", axum::routing::put(update_project).delete(delete_project))
        .route("/members", post(create_member))
        .route("/members/{id}", axum::routing::delete(delete_member))
        .route("/tasks", post(create_task))
        .route("/tasks/{id}", axum::routing::put(update_task).delete(delete_task))
        .route("/tasks/{id}/private-description", get(get_private_description).put(put_private_description))
        .route("/tasks/{id}/activity", get(activity))
        .route("/tasks/{id}/updates", post(add_update))
        .route("/tasks/{id}/comments", post(add_comment))
        .with_state(state);
    let app = Router::new()
        .nest("/api", api)
        .fallback_service(ServeDir::new("../dist").not_found_service(ServeFile::new("../dist/index.html")));
    let port = env::var("PORT").unwrap_or_else(|_| "3001".into()).parse::<u16>()?;
    let addr = SocketAddr::from(([0, 0, 0, 0], port));
    println!("Folio running at http://localhost:{port}");
    axum::serve(tokio::net::TcpListener::bind(addr).await?, app).await?;
    Ok(())
}
