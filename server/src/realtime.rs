//! Realtime layer: `/api/ws` websocket.
//!
//! * Server → client: every persisted mutation (`AppState::emit` → [`publish`]) plus ephemeral
//!   collaboration signals (presence, typing, live drafts) relayed from other sockets.
//! * Client → server: small JSON control messages (`presence`, `typing`, `draft`, `ping`). They are
//!   validated, size-capped and rate-limited per socket, stamped with `actor_id`/`group_id` and only
//!   relayed inside the socket's group — never persisted and never echoed to the sending socket.
//!
//! Authorization is established at upgrade time from the session cookie and re-checked every
//! [`AUTH_RECHECK`], before relaying if the last check is older than [`RELAY_AUTH_MAX_AGE`], and
//! immediately when a membership/group/project event arrives. A socket whose session ended or whose
//! member left the group is closed (4401 / 4403).
use axum::{
    extract::{ws::{CloseFrame, Message, Utf8Bytes, WebSocket, WebSocketUpgrade}, State},
    http::HeaderMap,
    response::IntoResponse,
};
use rusqlite::{params, OptionalExtension};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::{
    collections::HashMap,
    sync::{Arc, LazyLock, Mutex},
    time::{Duration, Instant},
};
use tokio::sync::broadcast;

use crate::{active_group, reader, session_member, ApiError, AppState};

/// Hard cap for one inbound websocket message (largest legit payload: a description draft).
const MAX_MESSAGE_BYTES: usize = 272 * 1024;
/// Cap for presence / typing / ping messages.
const MAX_CONTROL_BYTES: usize = 4 * 1024;
const MAX_TITLE_DRAFT_BYTES: usize = 2 * 1024;
const MAX_DESCRIPTION_DRAFT_BYTES: usize = 256 * 1024;
/// Token bucket: sustained messages per second (and burst size) per socket.
const RATE_PER_SEC: f64 = 30.0;
/// Consecutive dropped (rate-limited) messages before the socket is closed with 1008.
const MAX_DROPPED: u32 = 300;
const AUTH_RECHECK: Duration = Duration::from_secs(30);
const RELAY_AUTH_MAX_AGE: Duration = Duration::from_secs(5);
/// Clients ping every 25s; a socket silent for this long is considered dead.
const IDLE_TIMEOUT: Duration = Duration::from_secs(90);

// ---------------------------------------------------------------------------------------------
// Events on the shared broadcast channel
// ---------------------------------------------------------------------------------------------

#[derive(Clone, Serialize, PartialEq, Debug)]
pub struct PresenceEntry { pub member_id: i64, pub task_id: Option<i64>, pub project_id: Option<i64> }

#[derive(Clone)]
pub enum Payload {
    /// Pre-serialized JSON, forwarded verbatim (one shared buffer for every recipient).
    Json(Utf8Bytes),
    /// Group presence; rendered per socket so entries pointing at projects the recipient cannot
    /// see are reduced to "online".
    Presence(Arc<Vec<PresenceEntry>>),
}

#[derive(Clone)]
pub struct Event {
    pub group_id: i64,
    /// Project the event is about (drives the per-socket access filter in [`Conn::forward`]).
    /// `None` = group-wide.
    pub project_id: Option<i64>,
    /// Socket that produced an ephemeral event; it never receives its own event back.
    pub origin: Option<u64>,
    /// Membership / roles / project access may have changed: sockets of this group re-authorize and
    /// drop their access caches before deciding whether to forward.
    pub invalidate: bool,
    /// Personal event (inbox `notification`): only sockets of this member receive it.
    pub target_member_id: Option<i64>,
    /// Workspace-wide but employees only (`"audience":"employees"` in the payload, e.g. workspace
    /// notes): workspace Clients never receive it.
    pub employees_only: bool,
    pub payload: Payload,
}

/// Publish a persisted-mutation event (`{type, group_id, actor_id, ...}`) to every socket.
pub fn publish(tx: &broadcast::Sender<Event>, value: Value) { publish_from(tx, value, None) }

/// [`publish`] with an origin socket that must not receive the event back (relayed signals).
fn publish_from(tx: &broadcast::Sender<Event>, value: Value, origin: Option<u64>) {
    let Some(group_id) = value.get("group_id").and_then(Value::as_i64) else { return };
    let kind = value.get("type").and_then(Value::as_str).unwrap_or_default();
    // A deleted project can no longer pass an access check, so its deletion is group-wide.
    // `project_access_changed` is group-wide too: the member who just LOST access must still hear
    // about it (payload only carries ids) so their client drops the project.
    let project_id = if matches!(kind, "project_deleted" | "project_access_changed" | "project_archived" | "project_restored") { None } else { value.get("project_id").and_then(Value::as_i64) };
    let invalidate = matches!(kind, "member_changed" | "group_changed" | "project_changed" | "project_deleted" | "project_members_changed" | "project_access_changed" | "project_archived" | "project_restored");
    let target_member_id = value.get("target_member_id").and_then(Value::as_i64);
    let employees_only = value.get("audience").and_then(Value::as_str) == Some("employees");
    let _ = tx.send(Event { group_id, project_id, origin, invalidate, target_member_id, employees_only, payload: Payload::Json(value.to_string().into()) });
}

// ---------------------------------------------------------------------------------------------
// Presence hub: who is online per group, and what they are looking at
// ---------------------------------------------------------------------------------------------

struct Presence { group_id: i64, member_id: i64, task_id: Option<i64>, project_id: Option<i64>, at: Instant }

#[derive(Default)]
struct HubInner { next_id: u64, conns: HashMap<u64, Presence>, last: HashMap<i64, Arc<Vec<PresenceEntry>>> }

#[derive(Default)]
struct Hub { inner: Mutex<HubInner> }

static HUB: LazyLock<Hub> = LazyLock::new(Hub::default);

impl Hub {
    fn with<R>(&self, f: impl FnOnce(&mut HubInner) -> R) -> R {
        let mut inner = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        f(&mut inner)
    }
    fn join(&self, tx: &broadcast::Sender<Event>, group_id: i64, member_id: i64) -> (u64, Arc<Vec<PresenceEntry>>) {
        self.with(|h| {
            h.next_id += 1;
            let id = h.next_id;
            h.conns.insert(id, Presence { group_id, member_id, task_id: None, project_id: None, at: Instant::now() });
            (id, h.sync(tx, group_id))
        })
    }
    fn update(&self, tx: &broadcast::Sender<Event>, id: u64, task_id: Option<i64>, project_id: Option<i64>) {
        self.with(|h| {
            let Some(p) = h.conns.get_mut(&id) else { return };
            p.task_id = task_id;
            p.project_id = project_id;
            p.at = Instant::now();
            let group_id = p.group_id;
            h.sync(tx, group_id);
        })
    }
    fn leave(&self, tx: &broadcast::Sender<Event>, id: u64) {
        self.with(|h| { if let Some(p) = h.conns.remove(&id) { h.sync(tx, p.group_id); } })
    }
}

impl HubInner {
    /// Recompute a group's presence (one entry per member: its most recently updated socket) and
    /// broadcast it when it changed. Sent while holding the hub lock so states never go out of order.
    fn sync(&mut self, tx: &broadcast::Sender<Event>, group_id: i64) -> Arc<Vec<PresenceEntry>> {
        let mut latest: HashMap<i64, &Presence> = HashMap::new();
        for p in self.conns.values().filter(|p| p.group_id == group_id) {
            if latest.get(&p.member_id).is_none_or(|cur| p.at > cur.at) { latest.insert(p.member_id, p); }
        }
        let mut online: Vec<PresenceEntry> = latest.values()
            .map(|p| PresenceEntry { member_id: p.member_id, task_id: p.task_id, project_id: p.project_id }).collect();
        online.sort_by_key(|e| e.member_id);
        if let Some(prev) = self.last.get(&group_id) { if **prev == online { return prev.clone(); } }
        let online = Arc::new(online);
        let _ = tx.send(Event { group_id, project_id: None, origin: None, invalidate: false, target_member_id: None, employees_only: false, payload: Payload::Presence(online.clone()) });
        if online.is_empty() { self.last.remove(&group_id); } else { self.last.insert(group_id, online.clone()); }
        online
    }
}

// ---------------------------------------------------------------------------------------------
// Client → server messages
// ---------------------------------------------------------------------------------------------

#[derive(Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
enum ClientMessage {
    Presence { #[serde(default)] task_id: Option<i64>, #[serde(default)] project_id: Option<i64> },
    Typing { task_id: i64, #[serde(default)] target: Option<String>, #[serde(default)] active: Option<bool> },
    Draft { task_id: i64, field: String, content: String },
    /// "I am editing this note" (heartbeat while the note editor is focused; `active:false` on leave).
    NoteEditing { note_id: i64, #[serde(default)] active: Option<bool> },
    Ping,
}

// ---------------------------------------------------------------------------------------------
// Upgrade + per-socket loop
// ---------------------------------------------------------------------------------------------

pub async fn websocket(State(state): State<AppState>, headers: HeaderMap, ws: WebSocketUpgrade) -> Result<impl IntoResponse, ApiError> {
    crate::security::check_origin(&headers)?; // CSWSH guard (same rules as the /api middleware)
    if shutting_down() { return Err(ApiError(axum::http::StatusCode::SERVICE_UNAVAILABLE, "Server is restarting".into())); }
    let (member, group_id, role) = active_group(&state, &headers)?;
    Ok(ws.max_message_size(MAX_MESSAGE_BYTES).max_frame_size(MAX_MESSAGE_BYTES)
        .on_upgrade(move |socket| run(socket, state, headers, member.id, group_id, role)))
}

enum Outcome { Skip, Send(Utf8Bytes), Close(u16, &'static str) }

struct Bucket { tokens: f64, at: Instant, dropped: u32 }
impl Bucket {
    fn take(&mut self) -> bool {
        let now = Instant::now();
        self.tokens = (self.tokens + now.duration_since(self.at).as_secs_f64() * RATE_PER_SEC).min(RATE_PER_SEC);
        self.at = now;
        if self.tokens >= 1.0 { self.tokens -= 1.0; self.dropped = 0; true } else { self.dropped += 1; false }
    }
}

struct Conn {
    id: u64,
    member_id: i64,
    group_id: i64,
    role: String,
    headers: HeaderMap,
    last_auth: Instant,
    bucket: Bucket,
    /// task id → its project id if the task is in this group and visible to the member.
    tasks: HashMap<i64, Option<i64>>,
    /// project id → visible to the member.
    projects: HashMap<i64, bool>,
}

struct LeaveGuard { id: u64, tx: broadcast::Sender<Event> }
impl Drop for LeaveGuard {
    fn drop(&mut self) {
        HUB.leave(&self.tx, self.id);
        LIVE_SOCKETS.fetch_sub(1, std::sync::atomic::Ordering::SeqCst);
    }
}

// Graceful shutdown (ops.rs): sockets close with 1001 "going away" (clients reconnect with backoff).
static SHUTDOWN: LazyLock<tokio::sync::watch::Sender<bool>> = LazyLock::new(|| tokio::sync::watch::channel(false).0);
static LIVE_SOCKETS: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
pub fn begin_shutdown() { SHUTDOWN.send_replace(true); }
pub fn shutting_down() -> bool { *SHUTDOWN.borrow() }
/// Waits (up to `max`) until every websocket task has finished.
pub async fn wait_closed(max: Duration) {
    let deadline = Instant::now() + max;
    while LIVE_SOCKETS.load(std::sync::atomic::Ordering::SeqCst) > 0 && Instant::now() < deadline {
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
}

async fn run(mut socket: WebSocket, state: AppState, headers: HeaderMap, member_id: i64, group_id: i64, role: String) {
    let mut rx = state.events.subscribe();
    let (id, snapshot) = HUB.join(&state.events, group_id, member_id);
    LIVE_SOCKETS.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
    let _guard = LeaveGuard { id, tx: state.events.clone() };
    let mut shutdown = SHUTDOWN.subscribe();
    let mut conn = Conn {
        id, member_id, group_id, role, headers, last_auth: Instant::now(),
        bucket: Bucket { tokens: RATE_PER_SEC, at: Instant::now(), dropped: 0 },
        tasks: HashMap::new(), projects: HashMap::new(),
    };
    let hello = json!({"type":"hello","group_id":group_id,"member_id":member_id}).to_string();
    let presence = conn.render_presence(&state, &snapshot);
    if socket.send(Message::Text(hello.into())).await.is_err() || socket.send(Message::Text(presence.into())).await.is_err() { return; }

    let mut last_seen = Instant::now();
    let mut tick = tokio::time::interval(Duration::from_secs(10));
    tick.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
    loop {
        let outcome = tokio::select! {
            incoming = socket.recv() => match incoming {
                None | Some(Err(_)) | Some(Ok(Message::Close(_))) => break,
                Some(Ok(Message::Text(text))) => { last_seen = Instant::now(); conn.handle(&state, text.as_str()) }
                Some(Ok(_)) => { last_seen = Instant::now(); Outcome::Skip }
            },
            result = rx.recv() => match result {
                Ok(event) => conn.forward(&state, &event),
                // Missed events: tell the client to refetch its snapshot.
                // Missed events may include access changes, so re-check before anything else goes out.
                Err(broadcast::error::RecvError::Lagged(_)) => match conn.reauthorize(&state) {
                    Ok(()) => Outcome::Send(json!({"type":"resync","group_id":group_id}).to_string().into()),
                    Err((code, reason)) => Outcome::Close(code, reason),
                },
                Err(broadcast::error::RecvError::Closed) => break,
            },
            _ = shutdown.changed() => Outcome::Close(1001, "server shutting down"),
            _ = tick.tick() => {
                if last_seen.elapsed() > IDLE_TIMEOUT { Outcome::Close(1001, "idle timeout") }
                else if conn.last_auth.elapsed() > AUTH_RECHECK { conn.reauthorize(&state).err().map_or(Outcome::Skip, |(c, r)| Outcome::Close(c, r)) }
                else { Outcome::Skip }
            }
        };
        match outcome {
            Outcome::Skip => {}
            Outcome::Send(text) => { if socket.send(Message::Text(text)).await.is_err() { break; } }
            Outcome::Close(code, reason) => {
                let _ = socket.send(Message::Close(Some(CloseFrame { code, reason: reason.into() }))).await;
                break;
            }
        }
    }
}

impl Conn {
    /// Session still alive for the same member and member still in the group; refreshes the role.
    fn authorize(&mut self, state: &AppState) -> Result<(), (u16, &'static str)> {
        let member = session_member(state, &self.headers).map_err(|_| (4401, "session ended"))?;
        if member.id != self.member_id { return Err((4401, "session ended")); }
        let db = reader(&state.db).map_err(|_| (1011, "server error"))?;
        let role: Option<String> = db.query_row("SELECT role FROM group_members WHERE group_id=? AND member_id=?", params![self.group_id, self.member_id], |r| r.get(0))
            .optional().map_err(|_| (1011, "server error"))?;
        self.role = role.ok_or((4403, "not a member of this workspace"))?;
        self.last_auth = Instant::now();
        Ok(())
    }

    /// [`Self::authorize`] and forget every cached access decision.
    fn reauthorize(&mut self, state: &AppState) -> Result<(), (u16, &'static str)> {
        self.projects.clear();
        self.tasks.clear();
        self.authorize(state)
    }

    /// Project-level access decision for this socket's member (single hook for project ACLs).
    fn project_visible(&mut self, state: &AppState, project_id: i64) -> bool {
        if let Some(v) = self.projects.get(&project_id) { return *v; }
        let visible = project_access(state, self.member_id, self.group_id, project_id);
        if self.projects.len() > 1024 { self.projects.clear(); }
        self.projects.insert(project_id, visible);
        visible
    }

    /// Project of `task_id` if the task is in this group and its project is visible to the member.
    fn task_project(&mut self, state: &AppState, task_id: i64) -> Option<i64> {
        let project = match self.tasks.get(&task_id) {
            Some(p) => *p,
            None => {
                let p = reader(&state.db).ok().and_then(|db| db.query_row(
                    "SELECT t.project_id FROM tasks t JOIN projects p ON p.id=t.project_id WHERE t.id=? AND p.group_id=?",
                    params![task_id, self.group_id], |r| r.get::<_, i64>(0)).optional().ok().flatten());
                if self.tasks.len() > 1024 { self.tasks.clear(); }
                self.tasks.insert(task_id, p);
                p
            }
        };
        project.filter(|pid| self.project_visible(state, *pid))
    }

    fn render_presence(&mut self, state: &AppState, entries: &[PresenceEntry]) -> String {
        let online: Vec<PresenceEntry> = entries.iter().map(|e| PresenceEntry {
            member_id: e.member_id,
            task_id: e.task_id.filter(|t| self.task_project(state, *t).is_some()),
            project_id: e.project_id.filter(|p| self.project_visible(state, *p)),
        }).collect();
        json!({"type":"presence_state","group_id":self.group_id,"online":online}).to_string()
    }

    /// The one place that decides whether a broadcast event reaches this socket.
    fn forward(&mut self, state: &AppState, event: &Event) -> Outcome {
        if event.group_id != self.group_id || event.origin == Some(self.id) { return Outcome::Skip; }
        // Targeted (personal) events, e.g. inbox notifications: only the addressed member's sockets.
        if event.target_member_id.is_some_and(|m| m != self.member_id) { return Outcome::Skip; }
        if event.invalidate {
            if let Err((code, reason)) = self.reauthorize(state) { return Outcome::Close(code, reason); }
        }
        // Project access filter: events about a project (tasks, comments, typing, drafts, fields…)
        // only reach members who can access that project.
        if let Some(project_id) = event.project_id { if !self.project_visible(state, project_id) { return Outcome::Skip; } }
        // Employees-only events (workspace notes): never to workspace Clients.
        if event.employees_only && self.role != "Admin" && self.role != "Member" { return Outcome::Skip; }
        match &event.payload {
            Payload::Json(text) => Outcome::Send(text.clone()),
            Payload::Presence(entries) => Outcome::Send(self.render_presence(state, entries).into()),
        }
    }

    /// [`Self::task_project`] from the database: a relay must follow a task that just moved to
    /// another project, or its text would keep going to the old project's members.
    fn fresh_task_project(&mut self, state: &AppState, task_id: i64) -> Option<i64> {
        self.tasks.remove(&task_id);
        self.task_project(state, task_id)
    }

    fn relay(&self, state: &AppState, project_id: i64, value: Value) {
        let _ = state.events.send(Event { group_id: self.group_id, project_id: Some(project_id), origin: Some(self.id), invalidate: false, target_member_id: None, employees_only: false, payload: Payload::Json(value.to_string().into()) });
    }

    /// Handle one inbound text message. Junk, oversized, unauthorized or rate-limited input is ignored.
    fn handle(&mut self, state: &AppState, text: &str) -> Outcome {
        if !self.bucket.take() {
            return if self.bucket.dropped > MAX_DROPPED { Outcome::Close(1008, "rate limit exceeded") } else { Outcome::Skip };
        }
        if text.len() > MAX_MESSAGE_BYTES { return Outcome::Skip; }
        let Ok(message) = serde_json::from_str::<ClientMessage>(text) else { return Outcome::Skip };
        if matches!(message, ClientMessage::Ping) { return Outcome::Send(r#"{"type":"pong"}"#.into()); }
        if !matches!(message, ClientMessage::Draft { .. }) && text.len() > MAX_CONTROL_BYTES { return Outcome::Skip; }
        if self.last_auth.elapsed() > RELAY_AUTH_MAX_AGE {
            if let Err((code, reason)) = self.authorize(state) { return Outcome::Close(code, reason); }
        }
        let (group_id, actor_id) = (self.group_id, self.member_id);
        match message {
            ClientMessage::Ping => Outcome::Skip,
            ClientMessage::Presence { task_id, project_id } => {
                let task_id = task_id.filter(|t| self.task_project(state, *t).is_some());
                let project_id = project_id.filter(|p| self.project_visible(state, *p));
                HUB.update(&state.events, self.id, task_id, project_id);
                Outcome::Skip
            }
            ClientMessage::Typing { task_id, target, active } => {
                if target.as_deref().unwrap_or("comment") != "comment" { return Outcome::Skip; }
                let Some(project_id) = self.fresh_task_project(state, task_id) else { return Outcome::Skip };
                self.relay(state, project_id, json!({"type":"typing","group_id":group_id,"actor_id":actor_id,"task_id":task_id,"project_id":project_id,"target":"comment","active":active.unwrap_or(true)}));
                Outcome::Skip
            }
            ClientMessage::Draft { task_id, field, content } => {
                // Clients are read-only: they may watch drafts but never broadcast one.
                if self.role != "Admin" && self.role != "Member" { return Outcome::Skip; }
                let cap = match field.as_str() { "description" => MAX_DESCRIPTION_DRAFT_BYTES, "title" => MAX_TITLE_DRAFT_BYTES, _ => return Outcome::Skip };
                if content.len() > cap { return Outcome::Skip; }
                let Some(project_id) = self.fresh_task_project(state, task_id) else { return Outcome::Skip };
                if !can_edit_project(state, self.member_id, self.group_id, &self.role, project_id) { return Outcome::Skip; } // project ACL: viewers can't draft
                self.relay(state, project_id, json!({"type":"draft","group_id":group_id,"actor_id":actor_id,"task_id":task_id,"project_id":project_id,"field":field,"content":content}));
                Outcome::Skip
            }
            ClientMessage::NoteEditing { note_id, active } => {
                // notes.rs checks edit rights and addresses the note's audience (like `note` events).
                let event = reader(&state.db).ok().and_then(|db| crate::notes::editing_event(&db, actor_id, group_id, &self.role, note_id, active.unwrap_or(true)));
                if let Some(value) = event { publish_from(&state.events, value, Some(self.id)); }
                Outcome::Skip
            }
        }
    }
}

/// Can `member_id` access `project_id` inside `group_id`? Delegates to the project ACL
/// (`access.rs`): workspace Admins see every project, everyone else only projects they are a
/// project member of.
fn project_access(state: &AppState, member_id: i64, group_id: i64, project_id: i64) -> bool {
    let Ok(db) = reader(&state.db) else { return false };
    crate::access::member_has_project_access(&db, member_id, group_id, project_id).unwrap_or(false)
}

/// Project ACL: live drafts are only relayed from members who may edit the project (editor+).
fn can_edit_project(state: &AppState, member_id: i64, group_id: i64, role: &str, project_id: i64) -> bool {
    let Ok(db) = reader(&state.db) else { return false };
    matches!(crate::access::project_role(&db, member_id, group_id, role, project_id), Ok(Some(r)) if r >= crate::access::ProjectRole::Editor)
}

/// A socket's message handling without the network, for the integration tests.
#[cfg(test)]
pub struct TestSocket(Conn);
#[cfg(test)]
impl TestSocket {
    pub fn open(member_id: i64, group_id: i64, role: &str) -> Self {
        TestSocket(Conn {
            id: 0, member_id, group_id, role: role.into(), headers: HeaderMap::new(), last_auth: Instant::now(),
            bucket: Bucket { tokens: RATE_PER_SEC, at: Instant::now(), dropped: 0 }, tasks: HashMap::new(), projects: HashMap::new(),
        })
    }
    pub fn send(&mut self, state: &AppState, message: Value) { self.0.handle(state, &message.to_string()); }
}
