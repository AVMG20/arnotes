// TODO(clippy): remove once the codebase has had one `cargo clippy --fix` pass while no other
// work is in flight (`&db` on closure params is harmless; inbox hooks take many args).
#![allow(clippy::needless_borrow, clippy::too_many_arguments, clippy::needless_question_mark, clippy::needless_character_iteration, clippy::useless_format)]

use axum::{
    extract::{Path, State},
    http::{header, HeaderMap, StatusCode},
    response::{IntoResponse, Response},
    routing::{get, post},
    Json, Router,
};
use argon2::{password_hash::{PasswordHash, PasswordHasher, PasswordVerifier, SaltString}, Argon2};
use rand_core::OsRng;
use rusqlite::{params, Connection, OptionalExtension};
use serde::{Deserialize, Serialize};
use std::{env, net::SocketAddr, sync::OnceLock};
use tokio::sync::broadcast;
use axum::{extract::DefaultBodyLimit, Extension};
use tower_http::{catch_panic::CatchPanicLayer, services::{ServeDir, ServeFile}};

mod access;
mod agents;
mod ai;
mod ai_settings;
mod archive;
mod attachments;
mod backup;
mod comments;
mod cycles;
mod db;
mod inbox;
mod logbuf;
mod mcp;
mod note_comments;
mod notes;
mod ops;
mod pool;
mod property_order;
mod profile;
mod project_prefs;
mod realtime;
mod s3;
mod scratchpad;
mod search;
mod security;
mod states;
mod system;
mod tasks;
mod templates;
mod today;
mod transfer;
mod trash;
mod views;
mod watchers;
mod workspace_admin;

use security::ClientIp;
use tasks::Task;

/// Writer connection + reader pool (pool.rs). New code: use `state.read/write/write_tx` below.
type Db = pool::Db;
type ApiResult<T> = Result<Json<T>, ApiError>;
// Sessions live in the `sessions` table (see security.rs), not in memory.
#[derive(Clone)]
struct AppState {
    db: Db,
    events: broadcast::Sender<realtime::Event>,
    /// Resolved once at startup from `ARNOTES_DEMO` (tests set this explicitly instead of the
    /// process-wide env var, since tests run concurrently). Gates `demo_enabled` in `/auth/config`
    /// and whether `POST /auth/demo` exists at all (404 when off).
    demo_enabled: bool,
    /// AI proxy config (ai.rs) for workspace keys (ai_settings.rs); tests may swap it.
    ai: ai::AiConfig,
    /// In-memory search index (search/mod.rs), kept in sync through the `search_changes` log.
    search: search::Search,
}

thread_local! {
    /// Events of the `write_tx` running on this thread, published once it has committed.
    static OUTBOX: std::cell::RefCell<Option<Vec<serde_json::Value>>> = const { std::cell::RefCell::new(None) };
}
/// Collects this thread's events while it lives; `take` hands them over. Dropped without `take`
/// (error, panic), they are discarded with the rolled-back transaction.
struct Outbox;
impl Outbox {
    fn open() -> Self { OUTBOX.set(Some(Vec::new())); Outbox }
    fn take(self) -> Vec<serde_json::Value> { OUTBOX.take().unwrap_or_default() }
}
impl Drop for Outbox {
    fn drop(&mut self) { OUTBOX.set(None); }
}

impl AppState {
    /// Publishes a realtime event. Inside `write_tx` it goes out after the commit (and not at all
    /// when the transaction fails), so nobody hears of a change they can't read yet.
    fn emit(&self, value: serde_json::Value) {
        let direct = OUTBOX.with_borrow_mut(|outbox| match outbox {
            Some(events) => { events.push(value); None }
            None => Some(value),
        });
        if let Some(value) = direct { realtime::publish(&self.events, value); }
    }

    /// Read-only DB work on a pooled reader connection, off the async worker threads.
    /// Concurrent with other reads and with the writer (WAL). Writes fail (`query_only`).
    async fn read<T, F>(&self, f: F) -> Result<T, ApiError>
    where T: Send + 'static, F: FnOnce(&Connection) -> Result<T, ApiError> + Send + 'static {
        let db = self.db.clone();
        tokio::task::spawn_blocking(move || { let conn = reader(&db)?; f(&conn) }).await.map_err(join_error)?
    }

    /// DB work on the single writer connection (serialised), off the async workers, each statement
    /// its own transaction. Handlers use `write_tx`; this is for jobs that commit as they go.
    async fn write<T, F>(&self, f: F) -> Result<T, ApiError>
    where T: Send + 'static, F: FnOnce(&mut Connection) -> Result<T, ApiError> + Send + 'static {
        let db = self.db.clone();
        tokio::task::spawn_blocking(move || f(&mut db.writer())).await.map_err(join_error)?
    }

    /// Writes inside one `BEGIN IMMEDIATE` transaction: committed when the closure returns Ok,
    /// rolled back on Err. Events emitted in the closure are published after the commit.
    /// Pattern: `state.clone().write_tx(move |db| { ...; state.emit(..); Ok(x) }).await`.
    async fn write_tx<T, F>(&self, f: F) -> Result<T, ApiError>
    where T: Send + 'static, F: FnOnce(&Connection) -> Result<T, ApiError> + Send + 'static {
        let events = self.events.clone();
        self.write(move |conn| {
            let tx = conn.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
            let outbox = Outbox::open();
            let value = f(&tx)?;
            tx.commit()?;
            for event in outbox.take() { realtime::publish(&events, event); }
            Ok(value)
        }).await
    }
}

fn join_error(e: tokio::task::JoinError) -> ApiError {
    tracing::error!(error = %e, "database task panicked");
    ApiError(StatusCode::INTERNAL_SERVER_ERROR, "Internal error".into())
}
/// Synchronous pooled reader (for small sync helpers such as session lookups).
fn reader(db: &Db) -> Result<pool::Reader, ApiError> {
    db.reader().map_err(|e| {
        tracing::error!(error = %e, "no database reader available");
        ApiError(StatusCode::SERVICE_UNAVAILABLE, "Database busy".into())
    })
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
        tracing::error!(error = %value, "database error");
        Self(StatusCode::INTERNAL_SERVER_ERROR, "Database error".into())
    }
}

fn bad_request(message: &str) -> ApiError { ApiError(StatusCode::BAD_REQUEST, message.into()) }
fn not_found() -> ApiError { ApiError(StatusCode::NOT_FOUND, "Not found".into()) }
fn unauthorized() -> ApiError { ApiError(StatusCode::UNAUTHORIZED, "Sign in required".into()) }
fn forbidden() -> ApiError { ApiError(StatusCode::FORBIDDEN, "Employees only".into()) }

#[derive(Debug, Serialize)]
pub(crate) struct Project {
    pub(crate) id: i64,
    pub(crate) name: String,
    description: String,
    color: String,
    icon: String,
    pub(crate) identifier: String,
    lead_id: Option<i64>,
    created_at: String,
    // Saved task-property order (property_order.rs); null = default order.
    property_order: Option<Vec<String>>,
    // Properties hidden from list rows / board cards / Table columns (property_order.rs).
    hidden_properties: Vec<String>,
    // The project uses Cycles (cycles.rs).
    cycles_enabled: bool,
}

#[derive(Debug, Serialize, Clone)]
struct Member {
    id: i64,
    name: String,
    email: String,
    color: String,
    role: String,
    // Availability (profile.rs): 'active' | 'away' | 'busy', short text, optional auto-clear time.
    status: String,
    status_text: String,
    status_until: Option<String>,
    /// Workspace agent (agents.rs): an API / MCP identity that cannot sign in.
    #[serde(skip_serializing_if = "std::ops::Not::not")] agent: bool,
    /// Agent kept out of the people lists (members page, pickers); set on agents only.
    #[serde(skip_serializing_if = "std::ops::Not::not")] hidden: bool,
}

#[derive(Debug, Serialize, Clone)]
struct Label { id: i64, name: String, color: String }

#[derive(Debug, Serialize, Clone, Deserialize)]
struct FieldOption { id: String, label: String, color: String }

#[derive(Debug, Serialize)]
struct Field { id: i64, project_id: i64, name: String, kind: String, options: Vec<FieldOption>, position: i64 }

#[derive(Serialize)]
struct Workspace { group: Group, projects: Vec<Project>, members: Vec<Member>, tasks: Vec<Task>, labels: Vec<Label>, fields: Vec<Field>, project_members: Vec<access::ProjectMember>, project_prefs: Vec<project_prefs::ProjectPref>, saved_views: Vec<views::SavedView>, states: Vec<states::ProjectState>, relations: Vec<states::Relation>, cycles: Vec<cycles::Cycle>, estimate_scales: std::collections::HashMap<i64, String> }

#[derive(Deserialize)]
pub(crate) struct ProjectInput {
    pub(crate) name: String, pub(crate) description: String, pub(crate) color: String, pub(crate) icon: String,
    #[serde(default)] pub(crate) identifier: Option<String>,
    #[serde(default)] pub(crate) lead_id: Option<i64>,
}

#[derive(Deserialize)]
struct MemberInput { name: String, email: String, color: String, role: String, password: Option<String> }
#[derive(Deserialize)]
struct MemberRoleInput { role: String }

#[derive(Deserialize)]
struct LoginInput { email: String, password: String }
#[derive(Serialize)]
struct AuthOutput {
    member: Option<Member>,
    /// May open the instance admin page (`ARNOTES_ADMIN_EMAILS`, else the first account).
    #[serde(skip_serializing_if = "std::ops::Not::not")] instance_admin: bool,
}
#[derive(Deserialize)]
struct RegisterInput { name: String, email: String, password: String, #[serde(default)] invite: Option<String> }
#[derive(Deserialize)]
struct GroupInput { name: String }
#[derive(Serialize)]
struct Group { id: i64, name: String, role: String, done_button: bool }
#[derive(Deserialize)]
struct UpdateGroupInput { #[serde(default)] name: Option<String>, #[serde(default)] done_button: Option<bool> }
#[derive(Serialize)]
struct GroupsOutput { groups: Vec<Group>, active_group_id: Option<i64> }
#[derive(Serialize)]
struct ActiveGroupOutput { active_group_id: i64 }
#[derive(Deserialize)]
struct InviteInput { email: Option<String> }
#[derive(Serialize)]
struct InviteOutput { token: String, email: Option<String>, expires_at: String, invite_url: String }
#[derive(Serialize)]
struct InviteInfo { group_name: String, email: Option<String>, expires_at: String }
#[derive(Serialize)]
struct AcceptOutput { group: Group, active_group_id: i64 }

fn password_hash(password: &str) -> Result<String, ApiError> {
    let salt = SaltString::generate(&mut OsRng);
    Argon2::default().hash_password(password.as_bytes(), &salt)
        .map(|h| h.to_string()).map_err(|_| ApiError(StatusCode::INTERNAL_SERVER_ERROR, "Password hashing failed".into()))
}
/// Argon2 hash of a random secret, verified against when the login email is unknown so the
/// response time does not reveal which emails have accounts.
fn dummy_password_hash() -> &'static str {
    static DUMMY: OnceLock<String> = OnceLock::new();
    DUMMY.get_or_init(|| password_hash(&security::random_token()).unwrap_or_default())
}
fn cookie_token(headers: &HeaderMap) -> Option<&str> { security::cookie_token(headers) }
/// Current session (member id + active group), or 401.
fn session_info(state: &AppState, headers: &HeaderMap) -> Result<security::SessionInfo, ApiError> {
    // Pooled reader: session checks never queue behind writes. The (rare, every 10 min) sliding
    // expiry refresh is written in the background on the writer.
    // API key (`Authorization: Bearer`, mcp/tokens.rs): its owner in its workspace, cookies ignored.
    // security::require_session has already applied the key's REST limits (`rest_gate`).
    if let Some(key) = mcp::tokens::api_key(headers) {
        let auth = mcp::tokens::authenticate(&*reader(&state.db)?, key)?
            .ok_or_else(|| ApiError(StatusCode::UNAUTHORIZED, "Invalid, expired or revoked API key".into()))?;
        return Ok(security::SessionInfo { member_id: auth.member_id, group_id: Some(auth.group_id) });
    }
    let token = cookie_token(headers).ok_or_else(unauthorized)?;
    let (session, touch) = security::peek_session(&*reader(&state.db)?, token)?.ok_or_else(unauthorized)?;
    if touch {
        let (db, token) = (state.db.clone(), token.to_string());
        tokio::task::spawn_blocking(move || { let _ = security::touch_session(&db.writer(), &token); });
    }
    Ok(session)
}
fn session_member(state: &AppState, headers: &HeaderMap) -> Result<Member, ApiError> {
    let session = session_info(state, headers)?;
    let db = reader(&state.db)?;
    get_member(&db, session.member_id).map_err(|_| unauthorized())
}
/// Member + active group of a workspace Admin or Member; Clients are refused.
fn employee(state: &AppState, headers: &HeaderMap) -> Result<(Member, i64), ApiError> {
    let (member, group_id, role) = active_group(state, headers)?;
    if role == "Admin" || role == "Member" { Ok((member, group_id)) } else { Err(forbidden()) }
}
/// Member, active group and the member's role in it. Membership is re-checked on every call, so
/// removing someone from a group (or changing their role) takes effect immediately.
fn active_group(state: &AppState, headers: &HeaderMap) -> Result<(Member, i64, String), ApiError> {
    let session = session_info(state, headers)?;
    let db = reader(&state.db)?;
    let member = get_member(&db, session.member_id).map_err(|_| unauthorized())?;
    let group_id = session.group_id.ok_or_else(|| ApiError(StatusCode::FORBIDDEN, "Create or join a group first".into()))?;
    let role: String = db.query_row("SELECT role FROM group_members WHERE group_id=? AND member_id=?", params![group_id,member.id], |r| r.get(0))
        .optional()?.ok_or_else(forbidden)?;
    Ok((member,group_id,role))
}
fn resource_group(db: &Connection, project_id: i64, group_id: i64) -> Result<(), ApiError> {
    let exists: bool = db.query_row("SELECT EXISTS(SELECT 1 FROM projects WHERE id=? AND group_id=?)", params![project_id,group_id], |r| r.get(0))?;
    if exists { Ok(()) } else { Err(not_found()) }
}
fn member_group(db: &Connection, member_id: i64, group_id: i64) -> Result<(), ApiError> {
    let exists: bool = db.query_row("SELECT EXISTS(SELECT 1 FROM group_members WHERE member_id=? AND group_id=?)", params![member_id,group_id], |r| r.get(0))?;
    if exists { Ok(()) } else { Err(not_found()) }
}

fn invalid_login() -> ApiError { ApiError(StatusCode::UNAUTHORIZED, "Invalid email or password".into()) }

async fn login(State(state): State<AppState>, Extension(ClientIp(ip)): Extension<ClientIp>, headers: HeaderMap, Json(input): Json<LoginInput>) -> Result<impl IntoResponse, ApiError> {
    let email = security::normalize_email(&input.email);
    if email.is_empty() || email.len() > 254 || input.password.is_empty() || input.password.len() > security::MAX_PASSWORD { return Err(invalid_login()); }
    security::check_login_rate(ip, &email)?;
    let row: Option<(i64, String)> = {
        let db = reader(&state.db)?;
        db.query_row("SELECT id,password_hash FROM members WHERE lower(email)=?", [&email], |r| Ok((r.get(0)?, r.get(1)?))).optional()?
    };
    // Argon2 runs off the DB lock and on a blocking thread; unknown emails verify against a dummy
    // hash so both paths cost the same.
    let (id, hash) = match row { Some((id, hash)) => (Some(id), hash), None => (None, dummy_password_hash().to_string()) };
    let password = input.password;
    let verified = tokio::task::spawn_blocking(move || {
        let fallback = PasswordHash::new(dummy_password_hash()).ok();
        match PasswordHash::new(&hash).ok().or(fallback) {
            Some(parsed) => Argon2::default().verify_password(password.as_bytes(), &parsed).is_ok(),
            None => false,
        }
    }).await.unwrap_or(false);
    let Some(id) = id.filter(|_| verified) else { return Err(invalid_login()) };
    security::login_succeeded(&email);
    state.clone().write_tx(move |db| {
        let member = get_member(&db, id)?;
        let group_id: Option<i64> = db.query_row("SELECT group_id FROM group_members WHERE member_id=? ORDER BY group_id LIMIT 1", [member.id], |r| r.get(0)).optional()?;
        let token = security::create_session(&db, member.id, group_id)?;
        let instance_admin = system::is_admin(&db, member.id, &member.email);
        Ok(([(header::SET_COOKIE, security::session_cookie(&token, &headers))], Json(AuthOutput { member: Some(member), instance_admin })))
    }).await
}
async fn me(State(state): State<AppState>, headers: HeaderMap) -> Json<AuthOutput> {
    let member = session_member(&state, &headers).ok();
    let instance_admin = member.as_ref().is_some_and(|m| reader(&state.db).is_ok_and(|db| system::is_admin(&db, m.id, &m.email)));
    Json(AuthOutput { member, instance_admin })
}
async fn logout(State(state): State<AppState>, headers: HeaderMap) -> impl IntoResponse {
    if let Some(token) = cookie_token(&headers) {
        let (db, token) = (state.db.clone(), token.to_string());
        let _ = tokio::task::spawn_blocking(move || { let _ = security::delete_session(&db.writer(), &token); }).await;
    }
    ([(header::SET_COOKIE, security::clear_session_cookie(&headers))], StatusCode::NO_CONTENT)
}
#[derive(Serialize)]
struct AuthConfig { signup_enabled: bool, demo: bool }
async fn auth_config(State(state): State<AppState>) -> Json<AuthConfig> {
    Json(AuthConfig { signup_enabled: security::config().allow_signup, demo: state.demo_enabled })
}

/// Stores the active group on the caller's session.
fn set_active_group(db: &Connection, headers: &HeaderMap, id: i64) -> Result<(), ApiError> {
    let token = cookie_token(headers).ok_or_else(unauthorized)?;
    if security::set_session_group(db, token, Some(id))? { Ok(()) } else { Err(unauthorized()) }
}
async fn register(State(state): State<AppState>, Extension(ClientIp(ip)): Extension<ClientIp>, headers: HeaderMap, Json(input): Json<RegisterInput>) -> Result<impl IntoResponse, ApiError> {
    let name = security::clean_line(&input.name, "Name", 1, 100)?;
    let email = security::normalize_email(&input.email);
    if !security::valid_email(&email) { return Err(bad_request("Enter a name and valid email")); }
    security::check_password(&input.password)?;
    security::check_register_rate(ip)?;
    // With ARNOTES_ALLOW_SIGNUP=0 only people holding a valid (not yet used) invite may sign up;
    // an email-bound invite must match. The invite itself is consumed by /invites/{token}/accept.
    let invite = input.invite.as_deref().map(str::trim).filter(|t| !t.is_empty());
    if !security::config().allow_signup {
        let token = invite.ok_or_else(|| ApiError(StatusCode::FORBIDDEN, "Sign-up is invite only".into()))?;
        let db = reader(&state.db)?;
        let (_, invite_email, _) = invite_record(&db, token).map_err(|_| ApiError(StatusCode::FORBIDDEN, "This invite link is invalid or expired".into()))?;
        if invite_email.is_some_and(|e| e != email) { return Err(ApiError(StatusCode::FORBIDDEN, "This invite is for another email".into())); }
    }
    let password = input.password;
    let hash = tokio::task::spawn_blocking(move || password_hash(&password)).await
        .map_err(|_| ApiError(StatusCode::INTERNAL_SERVER_ERROR, "Password hashing failed".into()))??;
    state.clone().write_tx(move |db| {
        let result = db.execute("INSERT INTO members(name,email,color,role,password_hash) VALUES(?,?,'#9b8fe6','Member',?)", params![name,email,hash]);
        if let Err(rusqlite::Error::SqliteFailure(_, Some(message))) = &result {
            if message.contains("UNIQUE") { return Err(ApiError(StatusCode::CONFLICT, "Email already registered".into())); }
        }
        result?;
        let member = get_member(&db, db.last_insert_rowid())?;
        let token = security::create_session(&db, member.id, None)?;
        let instance_admin = system::is_admin(&db, member.id, &member.email);
        Ok(([(header::SET_COOKIE, security::session_cookie(&token, &headers))], Json(AuthOutput { member: Some(member), instance_admin })))
    }).await
}
async fn groups(State(state): State<AppState>, headers: HeaderMap) -> ApiResult<GroupsOutput> {
    let session = session_info(&state, &headers)?;
    state.read(move |db| {
        let groups = db.prepare("SELECT g.id,g.name,gm.role,g.done_button FROM groups g JOIN group_members gm ON gm.group_id=g.id WHERE gm.member_id=? ORDER BY g.id")?
            .query_map([session.member_id], |r| Ok(Group { id: r.get(0)?, name: r.get(1)?, role: r.get(2)?, done_button: r.get(3)? }))?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        // Only report the active group while the member still belongs to it.
        let active_group_id = session.group_id.filter(|id| groups.iter().any(|g| g.id == *id));
        Ok(Json(GroupsOutput { groups, active_group_id }))
    }).await
}
async fn create_group(State(state): State<AppState>, headers: HeaderMap, Json(input): Json<GroupInput>) -> ApiResult<Group> {
    let member = session_member(&state, &headers)?;
    let name = security::clean_line(&input.name, "Group name", 1, 100)?;
    let name = name.as_str().to_owned();
    state.clone().write_tx(move |db| {
        let owned: i64 = db.query_row("SELECT COUNT(*) FROM group_members WHERE member_id=? AND role='Admin'", [member.id], |r| r.get(0))?;
        if owned >= 50 { return Err(bad_request("You administer too many workspaces already")); }
        db.execute("INSERT INTO groups(name,created_by) VALUES(?,?)", params![name,member.id])?;
        let id = db.last_insert_rowid();
        db.execute("INSERT INTO group_members(group_id,member_id,role) VALUES(?,?,'Admin')", params![id,member.id])?;
        set_active_group(&db, &headers, id)?;
        Ok(Json(Group { id, name, role: "Admin".into(), done_button: true }))
    }).await
}
async fn activate_group(State(state): State<AppState>, headers: HeaderMap, Path(id): Path<i64>) -> ApiResult<ActiveGroupOutput> {
    let member = session_member(&state, &headers)?;
    state.clone().write_tx(move |db| {
        let exists: bool = db.query_row("SELECT EXISTS(SELECT 1 FROM group_members WHERE group_id=? AND member_id=?)", params![id,member.id], |r| r.get(0))?;
        if !exists { return Err(not_found()); }
        set_active_group(&db, &headers, id)?;
        Ok(Json(ActiveGroupOutput { active_group_id: id }))
    }).await
}
async fn update_group(State(state): State<AppState>, headers: HeaderMap, Path(id): Path<i64>, Json(input): Json<UpdateGroupInput>) -> ApiResult<Group> {
    let member = session_member(&state, &headers)?;
    let name = input.name.as_deref().map(|n| security::clean_line(n, "Group name", 1, 100).map(|c| c.as_str().to_owned())).transpose()?;
    let done_button = input.done_button;
    if name.is_none() && done_button.is_none() { return Err(bad_request("Nothing to update")); }
    state.clone().write_tx(move |db| {
        let role: Option<String> = db.query_row("SELECT role FROM group_members WHERE group_id=? AND member_id=?", params![id,member.id], |r| r.get(0)).optional()?;
        if role.as_deref() != Some("Admin") { return Err(forbidden()); }
        if let Some(name) = &name { if db.execute("UPDATE groups SET name=? WHERE id=?", params![name, id])? == 0 { return Err(not_found()); } }
        if let Some(on) = done_button { if db.execute("UPDATE groups SET done_button=? WHERE id=?", params![on, id])? == 0 { return Err(not_found()); } }
        let (name, done_button): (String, bool) = db.query_row("SELECT name,done_button FROM groups WHERE id=?", [id], |r| Ok((r.get(0)?, r.get(1)?)))?;
        state.emit(serde_json::json!({"type":"group_changed","group_id":id,"actor_id":member.id}));
        Ok(Json(Group { id, name, role: "Admin".into(), done_button }))
    }).await
}
fn invite_record(db: &Connection, token: &str) -> Result<(i64, Option<String>, String), ApiError> {
    let (id, secret) = token.split_once('.').ok_or_else(not_found)?;
    let id: i64 = id.parse().map_err(|_| not_found())?;
    if secret.is_empty() || secret.len() > 128 { return Err(not_found()); }
    let row: Option<(i64, Option<String>, String, String)> = db.query_row(
        "SELECT group_id,email,expires_at,token_hash FROM group_invites WHERE id=? AND used_at IS NULL AND expires_at>datetime('now')",
        [id], |r| Ok((r.get(0)?,r.get(1)?,r.get(2)?,r.get(3)?))).optional()?;
    let (group_id, email, expires_at, hash) = row.ok_or_else(not_found)?;
    // New invites store SHA-256 of a 256-bit secret (cheap to check on this unauthenticated route);
    // older rows hold an argon2 hash.
    let ok = if hash.starts_with("$argon2") {
        PasswordHash::new(&hash).is_ok_and(|parsed| Argon2::default().verify_password(secret.as_bytes(), &parsed).is_ok())
    } else {
        security::digest_eq(&security::sha256_hex(secret), &hash)
    };
    if !ok { return Err(not_found()); }
    Ok((group_id,email,expires_at))
}
async fn create_invite(State(state): State<AppState>, headers: HeaderMap, Path(id): Path<i64>, Json(input): Json<InviteInput>) -> ApiResult<InviteOutput> {
    let member = session_member(&state, &headers)?;
    state.clone().write_tx(move |db| {
        let role: Option<String> = db.query_row("SELECT role FROM group_members WHERE group_id=? AND member_id=?", params![id,member.id], |r| r.get(0)).optional()?;
        if role.as_deref() != Some("Admin") { return Err(forbidden()); }
        let email = input.email.map(|e| security::normalize_email(&e)).filter(|e| !e.is_empty());
        if email.as_ref().is_some_and(|e| !security::valid_email(e)) { return Err(bad_request("Invalid invite email")); }
        let pending: i64 = db.query_row("SELECT COUNT(*) FROM group_invites WHERE group_id=? AND used_at IS NULL AND expires_at>datetime('now')", [id], |r| r.get(0))?;
        if pending >= 200 { return Err(bad_request("Too many open invites for this workspace")); }
        let secret = security::random_token();
        let hash = security::sha256_hex(&secret);
        db.execute("INSERT INTO group_invites(group_id,email,token_hash,created_by,created_at,expires_at) VALUES(?,?,?,?,datetime('now'),datetime('now','+7 days'))", params![id,email,hash,member.id])?;
        let invite_id = db.last_insert_rowid();
        let expires_at: String = db.query_row("SELECT expires_at FROM group_invites WHERE id=?", [invite_id], |r| r.get(0))?;
        let token = format!("{invite_id}.{secret}");
        Ok(Json(InviteOutput { invite_url: format!("/invite/{token}"), token, email, expires_at }))
    }).await
}
async fn inspect_invite(State(state): State<AppState>, Extension(ClientIp(ip)): Extension<ClientIp>, Path(token): Path<String>) -> ApiResult<InviteInfo> {
    security::check_invite_rate(ip)?;
    state.read(move |db| {
        let (group_id,email,expires_at) = invite_record(&db,&token)?;
        let group_name = db.query_row("SELECT name FROM groups WHERE id=?", [group_id], |r| r.get(0))?;
        Ok(Json(InviteInfo { group_name,email,expires_at }))
    }).await
}
async fn accept_invite(State(state): State<AppState>, headers: HeaderMap, Path(token): Path<String>) -> ApiResult<AcceptOutput> {
    let member = session_member(&state,&headers)?;
    state.clone().write_tx(move |db| {
        let (group_id,email,_) = invite_record(&db,&token)?;
        if email.as_ref().is_some_and(|e| !e.eq_ignore_ascii_case(&member.email)) {
            return Err(ApiError(StatusCode::FORBIDDEN,"This invite is for another email".into()));
        }
        // Already a member: just switch to the group and leave the invite unused for someone else.
        let existing: Option<String> = db.query_row("SELECT role FROM group_members WHERE group_id=? AND member_id=?", params![group_id,member.id], |r| r.get(0)).optional()?;
        if let Some(role) = existing {
            let (name, done_button) = db.query_row("SELECT name,done_button FROM groups WHERE id=?", [group_id], |r| Ok((r.get(0)?, r.get(1)?)))?;
            set_active_group(&db,&headers,group_id)?;
            return Ok(Json(AcceptOutput { group: Group { id: group_id,name,role,done_button }, active_group_id: group_id }));
        }
        let invite_id: i64 = token.split_once('.').and_then(|(id, _)| id.parse().ok()).ok_or_else(not_found)?;
        if db.execute("UPDATE group_invites SET used_at=datetime('now') WHERE id=? AND used_at IS NULL AND expires_at>datetime('now')", [invite_id])? == 0 {
            return Err(not_found());
        }
        db.execute("INSERT OR IGNORE INTO group_members(group_id,member_id,role) VALUES(?,?,'Member')", params![group_id,member.id])?;
        let (name, done_button) = db.query_row("SELECT name,done_button FROM groups WHERE id=?", [group_id], |r| Ok((r.get(0)?, r.get(1)?)))?;
        set_active_group(&db,&headers,group_id)?;
        state.emit(serde_json::json!({"type":"member_changed","group_id":group_id,"member_id":member.id,"actor_id":member.id}));
        Ok(Json(AcceptOutput { group: Group { id: group_id,name,role: "Member".into(), done_button }, active_group_id: group_id }))
    }).await
}

fn project_row(row: &rusqlite::Row) -> rusqlite::Result<Project> {
    Ok(Project { id: row.get(0)?, name: row.get(1)?, description: row.get(2)?, color: row.get(3)?, icon: row.get(4)?, identifier: row.get(5)?, lead_id: row.get(6)?, created_at: row.get(7)?, property_order: property_order::parse(row.get(8)?), hidden_properties: property_order::parse(row.get(9)?).unwrap_or_default(), cycles_enabled: row.get(10)? })
}
fn member_row(row: &rusqlite::Row) -> rusqlite::Result<Member> {
    // Status columns (5..=7) are optional so SELECTs that only list the first five still work.
    Ok(Member {
        id: row.get(0)?, name: row.get(1)?, email: row.get(2)?, color: row.get(3)?, role: row.get(4)?,
        status: row.get(5).unwrap_or_else(|_| "active".into()), status_text: row.get(6).unwrap_or_default(), status_until: row.get(7).unwrap_or(None),
        agent: false, hidden: false,
    })
}
fn get_project(db: &Connection, id: i64) -> Result<Project, ApiError> {
    let mut project = db.query_row("SELECT id,name,description,color,icon,identifier,lead_id,created_at,property_order,hidden_properties,cycles_enabled FROM projects WHERE id=?", [id], project_row).optional()?.ok_or_else(not_found)?;
    property_order::prune_in_db(db, id, &mut project.property_order)?;
    property_order::prune_hidden_in_db(db, id, &mut project.hidden_properties)?;
    Ok(project)
}
fn get_member(db: &Connection, id: i64) -> Result<Member, ApiError> {
    db.query_row("SELECT id,name,email,color,role,status,status_text,status_until FROM members WHERE id=?", [id], member_row).optional()?.ok_or_else(not_found)
}

async fn workspace(State(state): State<AppState>, headers: HeaderMap) -> Result<Response, ApiError> {
    let session = session_info(&state, &headers)?;
    let group_id = session.group_id.ok_or_else(|| ApiError(StatusCode::CONFLICT, "No workspace".into()))?;
    // Snapshot: read-only work on a pooled reader, off the async workers (pool.rs).
    state.read(move |db| {
        let member = get_member(&db, session.member_id).map_err(|_| unauthorized())?;
        let role: String = db.query_row("SELECT role FROM group_members WHERE group_id=? AND member_id=?", params![group_id, member.id], |r| r.get(0))
            .optional()?.ok_or_else(|| ApiError(StatusCode::CONFLICT, "No workspace".into()))?;
        let (group_name, done_button): (String, bool) = db.query_row("SELECT name,done_button FROM groups WHERE id=?", [group_id], |r| Ok((r.get(0)?, r.get(1)?)))?;
        // Project ACL: only projects the caller can access (and their tasks/fields/access lists).
        let visible = access::accessible_project_ids(&db, member.id, group_id, &role)?;
        let mut projects = db.prepare("SELECT id,name,description,color,icon,identifier,lead_id,created_at,property_order,hidden_properties,cycles_enabled FROM projects WHERE group_id=? ORDER BY id")?.query_map([group_id], project_row)?.collect::<rusqlite::Result<Vec<_>>>()?;
        projects.retain(|p| visible.contains(&p.id));
        let mut members = db.prepare("SELECT m.id,m.name,m.email,m.color,gm.role,m.status,m.status_text,m.status_until FROM members m JOIN group_members gm ON gm.member_id=m.id WHERE gm.group_id=? ORDER BY m.id")?.query_map([group_id], member_row)?.collect::<rusqlite::Result<Vec<_>>>()?;
        let agents = agents::listed_by_member(&db, group_id)?;
        for m in members.iter_mut() {
            if let Some(&listed) = agents.get(&m.id) { m.agent = true; m.hidden = !listed; }
        }
        let mut tasks = tasks::list_tasks(&db, visible.iter().copied(), true)?;
        tasks::summarize_descriptions(&mut tasks); // descriptions load per task (GET /tasks/{id})
        if role == "Client" { restrict_members_for_client(&db, &mut members, member.id, &visible, &tasks)?; }
        let labels = db.prepare("SELECT id,name,color FROM labels WHERE group_id=? ORDER BY id")?
            .query_map([group_id], |r| Ok(Label { id: r.get(0)?, name: r.get(1)?, color: r.get(2)? }))?.collect::<rusqlite::Result<Vec<_>>>()?;
        let mut fields = db.prepare("SELECT f.id,f.project_id,f.name,f.kind,f.options,f.position FROM fields f JOIN projects p ON p.id=f.project_id WHERE p.group_id=? ORDER BY f.project_id,f.position,f.id")?
            .query_map([group_id], tasks::field_row)?.collect::<rusqlite::Result<Vec<_>>>()?;
        fields.retain(|f| visible.contains(&f.project_id));
        for p in projects.iter_mut() {
            let ids = fields.iter().filter(|f| f.project_id == p.id).map(|f| f.id).collect();
            property_order::prune(&mut p.property_order, &ids);
            property_order::prune_hidden(&mut p.hidden_properties, &ids);
        }
        let project_members = access::list_project_members(&db, group_id, &visible)?;
        let project_prefs = project_prefs::list(&db, member.id, &visible)?;
        let saved_views = views::visible(&db, member.id, &visible)?;
        let states = states::list_for_group(&db, group_id, &visible)?;
        let relations = states::relations_for_group(&db, group_id, &visible)?;
        let (cycles, estimate_scales) = (cycles::list_for_group(&db, group_id, &visible)?, cycles::scales_for_group(&db, group_id, &visible)?);
        let snapshot = Workspace { group: Group { id: group_id, name: group_name, role, done_button }, projects, members, tasks, labels, fields, project_members, saved_views, states, relations, cycles, estimate_scales, project_prefs };
        Ok(Json(snapshot).into_response()) // serialized here too: megabytes on a big workspace
    }).await
}

/// A Client's view of the workspace roster: only the people on their projects (explicit project
/// members, workspace Admins — who are implicit members of every project — and assignees of the
/// tasks they can see), and no email addresses but their own. Employees and other Clients of
/// unrelated projects are not disclosed to them.
fn restrict_members_for_client(db: &Connection, members: &mut Vec<Member>, me: i64, visible: &std::collections::HashSet<i64>, tasks: &[Task]) -> Result<(), ApiError> {
    let mut peers = std::collections::HashSet::new();
    let mut stmt = db.prepare("SELECT member_id FROM project_members WHERE project_id=?")?;
    for pid in visible { for id in stmt.query_map([pid], |r| r.get::<_, i64>(0))? { peers.insert(id?); } }
    peers.extend(tasks.iter().filter_map(|t| t.assignee_id));
    peers.insert(me);
    members.retain(|m| m.role == "Admin" || peers.contains(&m.id));
    for m in members.iter_mut() { if m.id != me { m.email = String::new(); } }
    Ok(())
}

fn validate_project(input: &ProjectInput) -> Result<(), ApiError> {
    security::clean_line(&input.name, "Project name", 1, 100)?;
    security::clean_text(&input.description, "Project description", 5_000)?;
    security::clean_color(&input.color)?;
    security::clean_icon(&input.icon)?;
    Ok(())
}

fn derive_project_identifier(db: &Connection, group_id: i64, name: &str, requested: Option<&str>, exclude_id: Option<i64>) -> Result<String, ApiError> {
    let taken: Vec<String> = match exclude_id {
        Some(id) => db.prepare("SELECT identifier FROM projects WHERE group_id=? AND id<>?")?.query_map(params![group_id, id], |r| r.get(0))?.collect::<rusqlite::Result<Vec<_>>>()?,
        None => db.prepare("SELECT identifier FROM projects WHERE group_id=?")?.query_map([group_id], |r| r.get(0))?.collect::<rusqlite::Result<Vec<_>>>()?,
    };
    if let Some(req) = requested {
        let up = req.trim().to_uppercase();
        if up.len() < 2 || up.len() > 5 || !up.chars().all(|c| c.is_ascii_alphanumeric()) {
            return Err(bad_request("Identifier must be 2-5 letters or digits"));
        }
        if taken.iter().any(|t| t.eq_ignore_ascii_case(&up)) { return Err(ApiError(StatusCode::CONFLICT, "Identifier already used in this workspace".into())); }
        return Ok(up);
    }
    Ok(db::derive_identifier(name, &taken))
}

async fn create_project(State(state): State<AppState>, headers: HeaderMap, Json(input): Json<ProjectInput>) -> ApiResult<Project> {
    let (actor, group_id, actor_role) = active_group(&state, &headers)?;
    create_project_as(&state, actor.id, group_id, &actor_role, input).await.map(Json)
}

/// Creates a project as `actor_id` (Admins and Members only); the creator becomes project admin.
/// Shared by `POST /projects` and the MCP `create_project` tool.
pub(crate) async fn create_project_as(state: &AppState, actor_id: i64, group_id: i64, actor_role: &str, input: ProjectInput) -> Result<Project, ApiError> {
    if actor_role != "Admin" && actor_role != "Member" { return Err(forbidden()); }
    let name = input.name.trim().to_owned();
    validate_project(&input)?;
    let (state, actor_role) = (state.clone(), actor_role.to_string());
    state.clone().write_tx(move |db| {
        agents::require_workspace_wide(&db, group_id, actor_id)?;
        if let Some(lead_id) = input.lead_id { member_group(&db, lead_id, group_id)?; }
        let identifier = derive_project_identifier(&db, group_id, &name, input.identifier.as_deref(), None)?;
        db.execute("INSERT INTO projects(name,description,color,icon,identifier,lead_id,group_id) VALUES(?,?,?,?,?,?,?)",
            params![name, input.description, input.color, input.icon, identifier, input.lead_id, group_id])?;
        let project = get_project(&db, db.last_insert_rowid())?;
        // Project ACL: the creator (and the lead, if any) become project admins.
        access::grant(&db, project.id, actor_id, &actor_role, access::ProjectRole::Admin)?;
        if let Some(lead_id) = input.lead_id { access::grant_lead(&db, group_id, project.id, lead_id)?; }
        agents::grant_new_project(&db, group_id, project.id)?; // agents with "all projects"
        state.emit(serde_json::json!({"type":"project_changed","group_id":group_id,"project_id":project.id,"actor_id":actor_id}));
        Ok(project)
    }).await
}

async fn update_project(State(state): State<AppState>, headers: HeaderMap, Path(id): Path<i64>, Json(input): Json<ProjectInput>) -> ApiResult<Project> {
    let (actor, group_id, actor_role) = active_group(&state, &headers)?;
    let name = input.name.trim().to_owned();
    validate_project(&input)?;
    state.clone().write_tx(move |db| {
        access::require_project(&db, actor.id, group_id, &actor_role, id, access::ProjectRole::Admin)?;
        if let Some(lead_id) = input.lead_id { member_group(&db, lead_id, group_id)?; access::grant_lead(&db, group_id, id, lead_id)?; }
        // Left out: the key stays (deriving one from the new name would rename every task key).
        let identifier = match &input.identifier {
            Some(key) => derive_project_identifier(&db, group_id, &name, Some(key), Some(id))?,
            None => db.query_row("SELECT identifier FROM projects WHERE id=?", [id], |r| r.get(0))?,
        };
        if db.execute("UPDATE projects SET name=?,description=?,color=?,icon=?,identifier=?,lead_id=? WHERE id=?",
            params![name, input.description, input.color, input.icon, identifier, input.lead_id, id])? == 0 { return Err(not_found()); }
        let project = get_project(&db, id)?;
        state.emit(serde_json::json!({"type":"project_changed","group_id":group_id,"project_id":id,"actor_id":actor.id}));
        Ok(Json(project))
    }).await
}

async fn delete_project(State(state): State<AppState>, headers: HeaderMap, Path(id): Path<i64>) -> Result<StatusCode, ApiError> {
    let (actor, group_id, actor_role) = active_group(&state, &headers)?;
    state.clone().write_tx(move |db| {
        access::require_project_any(&db, actor.id, group_id, &actor_role, id, access::ProjectRole::Admin)?; // archived projects too
        if db.execute("DELETE FROM projects WHERE id=?", [id])? == 0 { return Err(not_found()); }
        state.emit(serde_json::json!({"type":"project_deleted","group_id":group_id,"project_id":id,"actor_id":actor.id}));
        Ok(StatusCode::NO_CONTENT)
    }).await
}

async fn create_member(State(state): State<AppState>, headers: HeaderMap, Json(input): Json<MemberInput>) -> ApiResult<Member> {
    let (actor, group_id, role) = active_group(&state, &headers)?;
    if role != "Admin" { return Err(forbidden()); }
    let name = security::clean_line(&input.name, "Name", 1, 100)?;
    let email = security::normalize_email(&input.email);
    if !security::valid_email(&email) { return Err(bad_request("Enter a valid email")); }
    let color = security::clean_color(&input.color)?;
    if !["Admin", "Member", "Client"].contains(&input.role.as_str()) { return Err(bad_request("Invalid role")); }
    let password = input.password.clone().ok_or_else(|| bad_request("Password is required"))?;
    security::check_password(&password)?;
    let hash = tokio::task::spawn_blocking(move || password_hash(&password)).await
        .map_err(|_| ApiError(StatusCode::INTERNAL_SERVER_ERROR, "Password hashing failed".into()))??;
    state.clone().write_tx(move |db| {
        let result = db.execute("INSERT INTO members(name,email,color,role,password_hash) VALUES(?,?,?,'Member',?)", params![name, email, color, hash]);
        if let Err(rusqlite::Error::SqliteFailure(_, Some(message))) = &result {
            if message.contains("UNIQUE") { return Err(ApiError(StatusCode::CONFLICT, "Email already registered. Send an invite link instead.".into())); }
        }
        result?;
        let id = db.last_insert_rowid();
        db.execute("INSERT INTO group_members(group_id,member_id,role) VALUES(?,?,?)", params![group_id,id,input.role])?;
        let member = get_member(&db, id)?;
        state.emit(serde_json::json!({"type":"member_changed","group_id":group_id,"actor_id":actor.id}));
        Ok(Json(member))
    }).await
}

async fn update_member_role(State(state): State<AppState>, headers: HeaderMap, Path(id): Path<i64>, Json(input): Json<MemberRoleInput>) -> ApiResult<Member> {
    let (actor, group_id, role) = active_group(&state, &headers)?;
    if role != "Admin" { return Err(forbidden()); }
    if !["Admin", "Member", "Client"].contains(&input.role.as_str()) { return Err(bad_request("Invalid role")); }
    state.clone().write_tx(move |db| {
        if agents::is_agent(&db, group_id, id)? { return Err(bad_request("MCP connections and API keys are managed in Workspace settings → API & MCP")); }
        // Never leave a workspace without an Admin (covers self-demotion of the last Admin).
        if input.role != "Admin" { workspace_admin::ensure_admin_remains(&db, group_id, id)?; }
        if db.execute("UPDATE group_members SET role=? WHERE group_id=? AND member_id=?", params![input.role, group_id, id])? == 0 { return Err(not_found()); }
        if input.role == "Client" { access::clamp_client(&db, group_id, id)?; } // Clients can only ever be project viewers
        let member = get_member(&db, id)?;
        let member = Member { role: input.role, ..member };
        state.emit(serde_json::json!({"type":"member_changed","group_id":group_id,"actor_id":actor.id}));
        Ok(Json(member))
    }).await
}

async fn delete_member(State(state): State<AppState>, headers: HeaderMap, Path(id): Path<i64>) -> Result<StatusCode, ApiError> {
    let (actor, group_id, role) = active_group(&state, &headers)?;
    if role != "Admin" { return Err(forbidden()); }
    if actor.id == id { return Err(bad_request("You cannot remove yourself")); }
    state.clone().write_tx(move |db| {
        workspace_admin::remove_member(&db, group_id, id)?; // workspace + project access, sessions (shared with "leave")
        state.emit(serde_json::json!({"type":"member_changed","group_id":group_id,"actor_id":actor.id}));
        Ok(StatusCode::NO_CONTENT)
    }).await
}

// Websocket (`GET /api/ws`): upgrade, per-socket loop, presence and ephemeral relays live in
// `realtime.rs` (`realtime::websocket`).

/// Opens + migrates the database and builds the shared state, from `ARNOTES_DEMO`. Used by `main`.
fn open_state(db_path: &str) -> Result<AppState, Box<dyn std::error::Error>> {
    open_state_with(db_path, db::demo_enabled())
}

/// Same as `open_state`, but with the demo flag passed explicitly instead of read from the
/// process-wide env var — used directly by the tests so toggling demo mode never touches it
/// (tests run concurrently and share one process).
fn open_state_with(db_path: &str, demo: bool) -> Result<AppState, Box<dyn std::error::Error>> {
    let upload_dir = attachments::configure(db_path)?; // ARNOTES_UPLOAD_DIR / ARNOTES_MAX_UPLOAD_MB
    if demo {
        // A demo instance is wiped clean and reseeded on every start (= every deploy), so nothing
        // ever accumulates: delete the SQLite file + its WAL/SHM sidecars and empty the uploads
        // dir before opening anything. Never runs outside demo mode.
        wipe_for_demo(db_path, &upload_dir)?;
    } else {
        system::apply_pending_restore(db_path); // a restore parked by the admin page (system.rs)
    }
    let conn = Connection::open(db_path)?;
    pool::configure(&conn)?; // busy_timeout + foreign_keys (WAL is set in db::init)
    db::init(&conn)?;
    security::init_schema(&conn)?;
    inbox::init_schema(&conn)?;
    profile::init_schema(&conn)?;
    states::init_schema(&conn)?; // workflow states + task relations (after db::init: needs projects/tasks)
    comments::init_schema(&conn)?;
    watchers::init_schema(&conn)?;
    trash::init_schema(&conn)?;
    views::init_schema(&conn)?;
    archive::init_schema(&conn)?; // projects.archived_at (before anything reads projects)
    notes::init_schema(&conn)?; // before the attachment sweep: it knows note attachment files too
    note_comments::init_schema(&conn)?; // inline note comments (cascade with the note)
    property_order::init_schema(&conn)?; // projects.property_order (before anything reads projects)
    project_prefs::init_schema(&conn)?; // per-user favourite projects + sidebar order
    cycles::init_schema(&conn)?; // cycles + estimates (tasks.cycle_id/estimate, projects.estimate_scale)
    templates::init_schema(&conn)?; // task templates (transfer.rs)
    ai_settings::init_schema(&conn)?; // per-workspace AI key/model/prompt
    mcp::init_schema(&conn)?; // personal MCP tokens (mcp/tokens.rs)
    agents::init_schema(&conn)?; // workspace agents (after members/groups)
    workspace_admin::init_schema(&conn)?; // group_invites.created_at
    scratchpad::init_schema(&conn)?; // personal Home scratchpad per member + workspace
    today::init_schema(&conn)?; // Home "Today" pins per member (after tasks)
    search::init_schema(&conn)?; // search change-log triggers (last: they reference the columns above)
    attachments::startup_sweep(&conn);
    tracing::info!(dir = %upload_dir.display(), "attachments directory");
    let _ = dummy_password_hash();
    if demo {
        // Fixed, publicly-known password for every demo account: fine, since a demo instance is
        // wiped and reseeded on every deploy and holds no real data.
        let demo_hash = password_hash(db::DEMO_PASSWORD).map_err(|e| e.1)?;
        db::seed_demo(&conn, &demo_hash)?;
    }
    let (events, _) = broadcast::channel(1024);
    let readers = env::var("ARNOTES_DB_READERS").ok().and_then(|v| v.trim().parse().ok()).unwrap_or(8);
    let db = pool::Database::new(conn, db_path, readers)?;
    let search = search::Search::start(&db);
    Ok(AppState { db, events, demo_enabled: demo, ai: ai::AiConfig::new(), search })
}

/// Deletes the SQLite file (+ `-wal`/`-shm` sidecars) and empties the uploads directory, so a demo
/// instance starts every deploy from nothing before `db::seed_demo` repopulates it. Only ever
/// called when `ARNOTES_DEMO` is on.
fn wipe_for_demo(db_path: &str, upload_dir: &std::path::Path) -> std::io::Result<()> {
    for suffix in ["", "-wal", "-shm"] {
        match std::fs::remove_file(format!("{db_path}{suffix}")) {
            Ok(()) => {}
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
            Err(e) => return Err(e),
        }
    }
    if upload_dir.is_dir() {
        for entry in std::fs::read_dir(upload_dir)? {
            let path = entry?.path();
            if path.is_dir() { std::fs::remove_dir_all(&path)?; } else { std::fs::remove_file(&path)?; }
        }
    }
    Ok(())
}

/// Periodic jobs. Not started by the tests.
fn spawn_background(state: &AppState) {
    security::spawn_housekeeping(state.db.clone());
    profile::spawn_status_expiry(state.clone());
    inbox::spawn_due_sweeper(state.clone());
    inbox::spawn_snooze_waker(state.clone());
    attachments::spawn_sweeper(state.db.clone());
    trash::spawn_purge(state.db.clone());
    backup::spawn_scheduler(state.db.clone());
}

/// The whole HTTP app (`/api` + the SPA). Used by `main` and the integration tests.
fn build_app(state: AppState) -> Router {
    let mcp_routes = mcp::routes(state.clone());
    let api = Router::new()
        .route("/auth/config", get(auth_config))
        .route("/auth/register", post(register))
        .route("/auth/login", post(login))
        .route("/auth/me", get(me))
        .route("/auth/logout", post(logout))
        .route("/groups", get(groups).post(create_group))
        .route("/groups/{id}", axum::routing::put(update_group).delete(workspace_admin::delete_group))
        .route("/groups/{id}/leave", post(workspace_admin::leave))
        .route("/groups/{id}/activate", post(activate_group))
        .route("/groups/{id}/invites", post(create_invite).get(workspace_admin::list_invites))
        .route("/groups/{id}/invites/{invite_id}", axum::routing::delete(workspace_admin::revoke_invite))
        .route("/invites/{token}", get(inspect_invite))
        .route("/invites/{token}/accept", post(accept_invite))
        .route("/ws", get(realtime::websocket))
        .route("/workspace", get(workspace))
        .route("/projects", post(create_project))
        .route("/projects/{id}", axum::routing::put(update_project).delete(delete_project))
        .route("/projects/archived", get(archive::list))
        .route("/projects/{id}/archive", post(archive::archive))
        .route("/projects/{id}/restore", post(archive::restore))
        .route("/projects/{id}/members", post(access::add_project_member))
        .route("/projects/{id}/members/{member_id}", axum::routing::put(access::update_project_member).delete(access::remove_project_member))
        .route("/projects/{id}/fields", post(tasks::create_field))
        .route("/fields/{id}", axum::routing::put(tasks::update_field).delete(tasks::delete_field))
        .route("/projects/{id}/states", post(states::create_state))
        .route("/states/{id}", axum::routing::put(states::update_state).delete(states::delete_state))
        .route("/tasks/{id}/relations", post(states::create_relation))
        .route("/relations/{id}", axum::routing::delete(states::delete_relation))
        .route("/projects/{id}/cycles", post(cycles::create))
        .route("/projects/prefs", axum::routing::put(project_prefs::set_layout))
        .route("/projects/{id}/property-order", axum::routing::put(property_order::set_order))
        .route("/projects/{id}/hidden-properties", axum::routing::put(property_order::set_hidden))
        .route("/projects/{id}/estimates", axum::routing::put(cycles::set_scale))
        .route("/projects/{id}/cycles-enabled", axum::routing::put(cycles::set_enabled))
        .route("/cycles/{id}", axum::routing::put(cycles::update).delete(cycles::delete))
        .route("/cycles/{id}/complete", post(cycles::complete))
        .route("/labels", post(tasks::create_label))
        .route("/labels/{id}", axum::routing::put(tasks::update_label).delete(tasks::delete_label))
        .route("/members", post(create_member))
        .route("/members/{id}", axum::routing::put(update_member_role).delete(delete_member))
        .route("/tasks", post(tasks::create_task))
        .route("/tasks/{id}", get(tasks::get_task_handler).patch(tasks::patch_task).delete(trash::soft_delete))
        .route("/tasks/{id}/restore", post(trash::restore))
        .route("/tasks/{id}/permanent", axum::routing::delete(trash::purge))
        .route("/projects/{id}/trash", get(trash::list))
        .route("/tasks/{id}/watchers", get(watchers::list))
        .route("/tasks/{id}/watchers/{member_id}", axum::routing::put(watchers::watch).delete(watchers::unwatch))
        .route("/projects/{id}/views", post(views::create))
        .route("/views/{id}", axum::routing::put(views::update).delete(views::delete))
        .route("/tasks/{id}/activity", get(tasks::activity))
        .route("/tasks/{id}/updates", post(tasks::add_update))
        .route("/tasks/{id}/comments", post(comments::create))
        .route("/comments/{id}", axum::routing::patch(comments::edit).delete(comments::delete))
        .route("/comments/{id}/reactions", post(comments::toggle_reaction))
        .route("/tasks/{id}/attachments", get(attachments::list)
            .post(attachments::upload).layer(DefaultBodyLimit::max(attachments::body_limit())))
        .route("/attachments/{id}", get(attachments::download).delete(attachments::delete))
        // Notes (notes.rs) + AI (ai.rs)
        .route("/notes", get(notes::list).post(notes::create))
        .route("/notes/tags", get(notes::tags))
        .route("/notes/search", get(notes::search))
        .route("/search", get(search::search))
        .route("/notes/trash", get(notes::trash))
        .route("/notes/{id}", get(notes::get).patch(notes::patch).delete(notes::soft_delete))
        .route("/notes/{id}/restore", post(notes::restore))
        .route("/notes/{id}/permanent", axum::routing::delete(notes::purge))
        .route("/notes/{id}/attachments", post(notes::upload).layer(DefaultBodyLimit::max(attachments::body_limit())))
        .route("/note-attachments/{id}", get(notes::download))
        .route("/notes/{id}/comments", get(note_comments::list).post(note_comments::create))
        .route("/note-comments/{id}", axum::routing::patch(note_comments::patch).delete(note_comments::delete))
        .route("/ai/config", get(ai::config))
        .route("/ai/stream", post(ai::stream))
        .route("/ai/json", post(ai::json_action))
        // Inbox (inbox.rs) + profile (profile.rs)
        .route("/inbox", get(inbox::list))
        .route("/inbox/count", get(inbox::count))
        .route("/inbox/read", post(inbox::mark_read))
        .route("/inbox/archive", post(inbox::archive))
        .route("/inbox/unarchive", post(inbox::unarchive))
        .route("/inbox/snooze", post(inbox::snooze))
        .route("/inbox/unsnooze", post(inbox::unsnooze))
        .route("/me", get(profile::get_me).put(profile::update_me))
        .route("/me/password", axum::routing::put(profile::change_password))
        .route("/me/scratchpad", get(scratchpad::get).put(scratchpad::put))
        .route("/me/today", get(today::list).put(today::put_many))
        .route("/me/today/{task_id}", axum::routing::put(today::put).delete(today::delete))
        .route("/health", get(|| async { "ok" }))
        .route("/ready", get(ops::ready))
        .route("/admin/backup", post(backup::trigger))
        // Instance admin page (system.rs): ARNOTES_ADMIN_EMAILS / first account.
        .route("/system/overview", get(system::overview))
        .route("/system/backups", get(system::backups).post(system::backup_now))
        .route("/system/backups/{file}", get(system::download))
        .route("/system/backups/{file}/restore", post(system::restore_backup))
        .route("/system/logs", get(system::logs))
        .route("/system/restore", post(system::restore_upload).layer(DefaultBodyLimit::max(system::MAX_RESTORE_BYTES + 64 * 1024)))
        .merge(transfer::routes()) // duplicate, templates, export/import
        .merge(mcp::token_routes()) // personal API keys (mcp/tokens.rs)
        .merge(agents::routes()) // workspace agents + their keys (agents.rs)
        .merge(ai_settings::routes()) // workspace AI settings + model list
        .with_state(state.clone())
        // 1 MB JSON bodies; routes that need more (uploads) set their own DefaultBodyLimit.
        .layer(DefaultBodyLimit::max(1024 * 1024))
        .layer(json_compression()) // gzip / br for JSON only (snapshot ~10x smaller); never ws / streams / files
        .layer(axum::middleware::from_fn_with_state(state.clone(), security::write_rate_limit)) // per-member write limit (after api_guard)
        .layer(axum::middleware::from_fn_with_state(state, security::require_session)) // 401 unless signed in (public routes excepted)
        .layer(axum::middleware::from_fn(security::api_guard))
        .layer(axum::middleware::from_fn(security::api_cors)); // CORS for API-key clients (outermost)
    let static_dir = env::var("STATIC_DIR").unwrap_or_else(|_| "../dist".into());
    let app = Router::new()
        .nest("/api", api)
        .merge(mcp_routes) // POST /mcp: bearer tokens only, outside the /api cookie/CSRF guard (mcp/mod.rs)
        // A hashed file of an older build is a 404: as index.html with 200 it would be cached for a year as that script.
        .nest_service("/assets", ServeDir::new(format!("{static_dir}/assets")))
        .fallback_service(ServeDir::new(static_dir.clone()).fallback(ServeFile::new(format!("{static_dir}/index.html")))) // SPA deep links (e.g. /invite/…) get index.html with 200
        .layer(axum::middleware::from_fn(security::security_headers))
        .layer(CatchPanicLayer::custom(|_: Box<dyn std::any::Any + Send + 'static>| {
            (StatusCode::INTERNAL_SERVER_ERROR, Json(serde_json::json!({ "error": "Internal error" }))).into_response()
        }));
    ops::http_layers(app) // request ids + access log (outermost)
}

/// Compresses JSON responses (≥ 1 KB) when the client accepts gzip / br. Everything else — the
/// websocket upgrade, the chunked `text/plain` AI stream, attachment / note downloads, CSV export —
/// passes through untouched, so streaming and file responses behave exactly as before.
fn json_compression() -> tower_http::compression::CompressionLayer<impl tower_http::compression::Predicate> {
    use tower_http::compression::{predicate::{Predicate, SizeAbove}, CompressionLayer};
    let json = |_: axum::http::StatusCode, _: axum::http::Version, headers: &axum::http::HeaderMap, _: &axum::http::Extensions| {
        headers.get(axum::http::header::CONTENT_TYPE).and_then(|v| v.to_str().ok()).is_some_and(|v| v.starts_with("application/json"))
    };
    CompressionLayer::new().gzip(true).br(true).compress_when(SizeAbove::new(1024).and(json))
}

#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    ops::init_logging(); // RUST_LOG
    let db_path = env::var("DATABASE_URL").unwrap_or_else(|_| "arnotes.db".into());
    let state = open_state(&db_path).inspect_err(|e| tracing::error!(error = %e, "startup failed"))?;
    system::warn_if_admin_unclaimed(&state.db);
    spawn_background(&state);
    let app = build_app(state.clone());
    let port = env::var("PORT").unwrap_or_else(|_| "3001".into()).parse::<u16>()?;
    let addr = SocketAddr::from(([0, 0, 0, 0], port));
    let listener = tokio::net::TcpListener::bind(addr).await?;
    tracing::info!(port, "Arnotes running at http://localhost:{port}");
    // Graceful shutdown (SIGTERM / Ctrl+C): stop accepting, finish in-flight requests, close
    // websockets with 1001, checkpoint the WAL.
    axum::serve(listener, app.into_make_service_with_connect_info::<SocketAddr>())
        .with_graceful_shutdown(ops::shutdown_signal()).await?;
    ops::finish_shutdown(&state).await;
    Ok(())
}

#[cfg(test)]
mod integration_tests;
