// Inbox / notifications and @mention extraction.
//
// Notifications are per member *and* per workspace (group). They are created from the task and
// comment code paths in `tasks.rs` through one call per path (`on_task_created`, `on_task_updated`,
// `on_comment`, `on_comment_deleted`). Rules:
//  - the actor never notifies themselves;
//  - a recipient must still have access to the task's project (`access::member_has_project_access`);
//  - one notification per recipient per operation, strongest kind wins
//    (mentioned > assigned > status_changed > commented);
//  - `status_changed` / `commented` collapse into the recipient's existing unread, unarchived
//    notification of the same kind for the same task (Linear-style), instead of piling up.
// Reads always re-check project access against the task's *current* project, so moving a task or
// losing project access hides its notifications.
//
// Mentions are TipTap nodes `{"type":"mention","attrs":{"id":"<member id>","label":"<name>"}}` inside
// the stored TipTap JSON of comments and task descriptions. For descriptions only newly added
// mention ids (after minus before) notify.
use axum::{extract::{Query, State}, http::HeaderMap, Json};
use rusqlite::{params, params_from_iter, Connection};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::{BTreeMap, HashSet};

use crate::{access, active_group, bad_request, tasks::Task, ApiError, ApiResult, AppState};

pub fn init_schema(db: &Connection) -> rusqlite::Result<()> {
    db.execute_batch(
        "CREATE TABLE IF NOT EXISTS notifications (
          id INTEGER PRIMARY KEY AUTOINCREMENT,
          member_id INTEGER NOT NULL REFERENCES members(id) ON DELETE CASCADE,
          group_id INTEGER NOT NULL REFERENCES groups(id) ON DELETE CASCADE,
          task_id INTEGER NOT NULL REFERENCES tasks(id) ON DELETE CASCADE,
          project_id INTEGER NOT NULL,
          actor_id INTEGER REFERENCES members(id) ON DELETE SET NULL,
          kind TEXT NOT NULL,
          source TEXT NOT NULL DEFAULT '',
          comment_id INTEGER,
          snippet TEXT NOT NULL DEFAULT '',
          created_at TEXT NOT NULL DEFAULT (datetime('now')),
          read_at TEXT,
          archived_at TEXT
        );
        CREATE INDEX IF NOT EXISTS idx_notifications_member ON notifications(member_id,group_id,id);
        CREATE INDEX IF NOT EXISTS idx_notifications_task ON notifications(task_id);",
    )
}

// ---------------------------------------------------------------------------------------------
// TipTap helpers
// ---------------------------------------------------------------------------------------------

/// Member ids of every mention node in a TipTap JSON document (empty for non-JSON content).
pub fn mention_ids(doc: &str) -> HashSet<i64> {
    fn walk(node: &Value, out: &mut HashSet<i64>) {
        if node.get("type").and_then(Value::as_str) == Some("mention") {
            let id = node.get("attrs").and_then(|a| a.get("id"));
            if let Some(n) = id.and_then(|v| v.as_i64().or_else(|| v.as_str().and_then(|s| s.trim().parse().ok()))) { out.insert(n); }
        }
        if let Some(children) = node.get("content").and_then(Value::as_array) { for c in children { walk(c, out); } }
    }
    let mut out = HashSet::new();
    if let Ok(value) = serde_json::from_str::<Value>(doc) { walk(&value, &mut out); }
    out
}

/// Plain text of a TipTap JSON document; mentions render as `@Label`. Non-JSON is returned as-is
/// with tags stripped.
pub fn plain_text(doc: &str) -> String {
    fn walk(node: &Value, out: &mut String) {
        match node.get("type").and_then(Value::as_str) {
            Some("text") => out.push_str(node.get("text").and_then(Value::as_str).unwrap_or_default()),
            Some("mention") => {
                let label = node.get("attrs").and_then(|a| a.get("label")).and_then(Value::as_str).unwrap_or("someone");
                out.push('@');
                out.push_str(label);
            }
            Some("hardBreak") => out.push(' '),
            _ => {}
        }
        if let Some(children) = node.get("content").and_then(Value::as_array) {
            for c in children { walk(c, out); }
            out.push(' ');
        }
    }
    let mut out = String::new();
    match serde_json::from_str::<Value>(doc) {
        Ok(value) if value.is_object() => walk(&value, &mut out),
        _ => {
            let mut in_tag = false;
            for ch in doc.chars() {
                match ch { '<' => in_tag = true, '>' => { in_tag = false; out.push(' ') } c if !in_tag => out.push(c), _ => {} }
            }
        }
    }
    out.split_whitespace().collect::<Vec<_>>().join(" ")
}

fn snippet(text: &str) -> String {
    const MAX: usize = 160;
    if text.chars().count() <= MAX { return text.to_string(); }
    let mut s: String = text.chars().take(MAX - 1).collect();
    s.push('…');
    s
}

// ---------------------------------------------------------------------------------------------
// Creation (called from tasks.rs; never fails the request)
// ---------------------------------------------------------------------------------------------

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Debug)]
enum Kind { Commented, StatusChanged, Assigned, Mentioned }
impl Kind {
    fn as_str(self) -> &'static str {
        match self { Kind::Commented => "commented", Kind::StatusChanged => "status_changed", Kind::Assigned => "assigned", Kind::Mentioned => "mentioned" }
    }
    fn collapses(self) -> bool { matches!(self, Kind::Commented | Kind::StatusChanged) }
}

struct Draft { kind: Kind, source: &'static str, comment_id: Option<i64>, snippet: String }

/// Collects at most one notification per recipient (strongest kind wins), then writes + emits.
struct Batch { group_id: i64, actor_id: i64, task_id: i64, project_id: i64, items: BTreeMap<i64, Draft> }

impl Batch {
    fn new(group_id: i64, actor_id: i64, task: &Task) -> Self {
        Batch { group_id, actor_id, task_id: task.id, project_id: task.project_id, items: BTreeMap::new() }
    }
    fn add(&mut self, member_id: Option<i64>, kind: Kind, source: &'static str, comment_id: Option<i64>, snippet: &str) {
        let Some(member_id) = member_id else { return };
        if member_id == self.actor_id { return; }
        if self.items.get(&member_id).is_some_and(|d| d.kind >= kind) { return; }
        self.items.insert(member_id, Draft { kind, source, comment_id, snippet: snippet.to_string() });
    }
    fn commit(self, state: &AppState, db: &Connection) {
        if let Err(e) = self.write(state, db) { tracing::error!(error = ?e, "notification error"); }
    }
    fn write(self, state: &AppState, db: &Connection) -> Result<(), ApiError> {
        for (member_id, d) in self.items {
            if !access::member_has_project_access(db, member_id, self.group_id, self.project_id)? { continue; }
            let mut id: Option<i64> = None;
            if d.kind.collapses() {
                let existing: Option<(i64, String)> = db.query_row(
                    "SELECT id,snippet FROM notifications WHERE member_id=? AND group_id=? AND task_id=? AND kind=? AND read_at IS NULL AND archived_at IS NULL ORDER BY id DESC LIMIT 1",
                    params![member_id, self.group_id, self.task_id, d.kind.as_str()], |r| Ok((r.get(0)?, r.get(1)?))).ok();
                if let Some((eid, old_snippet)) = existing {
                    // "To do → In progress" + "In progress → Done" collapses to "To do → Done".
                    let snippet = match (d.kind, old_snippet.split_once(" → "), d.snippet.split_once(" → ")) {
                        (Kind::StatusChanged, Some((from, _)), Some((_, to))) => format!("{from} → {to}"),
                        _ => d.snippet.clone(),
                    };
                    db.execute("UPDATE notifications SET actor_id=?,snippet=?,comment_id=?,project_id=?,created_at=datetime('now') WHERE id=?",
                        params![self.actor_id, snippet, d.comment_id, self.project_id, eid])?;
                    id = Some(eid);
                }
            }
            let id = match id {
                Some(id) => id,
                None => {
                    db.execute("INSERT INTO notifications(member_id,group_id,task_id,project_id,actor_id,kind,source,comment_id,snippet) VALUES(?,?,?,?,?,?,?,?,?)",
                        params![member_id, self.group_id, self.task_id, self.project_id, self.actor_id, d.kind.as_str(), d.source, d.comment_id, d.snippet])?;
                    db.last_insert_rowid()
                }
            };
            // `target_member_id`: the websocket relay only delivers this to that member's sockets.
            state.emit(serde_json::json!({
                "type": "notification", "group_id": self.group_id, "project_id": self.project_id,
                "target_member_id": member_id, "member_id": member_id, "notification_id": id,
                "kind": d.kind.as_str(), "task_id": self.task_id, "actor_id": self.actor_id,
            }));
        }
        Ok(())
    }
}

/// Recipients of watch-based notifications (`commented`, `status_changed`): the task's watchers
/// (watchers.rs), plus creator and assignee unless they explicitly unsubscribed.
fn watch_recipients(db: &Connection, task: &Task) -> Vec<i64> {
    let mut ids = crate::watchers::watcher_ids(db, task.id).unwrap_or_default();
    let unsubscribed = crate::watchers::unsubscribed_ids(db, task.id).unwrap_or_default();
    for id in [task.created_by, task.assignee_id].into_iter().flatten() {
        if !unsubscribed.contains(&id) && !ids.contains(&id) { ids.push(id); }
    }
    ids
}

pub fn on_task_created(state: &AppState, db: &Connection, group_id: i64, actor_id: i64, task: &Task) {
    let mentioned = mention_ids(&task.description);
    crate::watchers::auto_subscribe(state, db, group_id, task, actor_id, [Some(actor_id), task.assignee_id].into_iter().chain(mentioned.iter().map(|id| Some(*id))));
    let mut batch = Batch::new(group_id, actor_id, task);
    if !task.description.is_empty() {
        let text = snippet(&plain_text(&task.description));
        for id in mention_ids(&task.description) { batch.add(Some(id), Kind::Mentioned, "description", None, &text); }
    }
    batch.add(task.assignee_id, Kind::Assigned, "", None, "");
    batch.commit(state, db);
}

pub fn on_task_updated(state: &AppState, db: &Connection, group_id: i64, actor_id: i64, old: &Task, new: &Task) {
    let mut batch = Batch::new(group_id, actor_id, new);
    let mut subscribe: Vec<Option<i64>> = Vec::new();
    if new.assignee_id != old.assignee_id { subscribe.push(new.assignee_id); }
    if new.description != old.description {
        let before = mention_ids(&old.description);
        let text = snippet(&plain_text(&new.description));
        for id in mention_ids(&new.description).difference(&before) { batch.add(Some(*id), Kind::Mentioned, "description", None, &text); subscribe.push(Some(*id)); }
    }
    crate::watchers::auto_subscribe(state, db, group_id, new, actor_id, subscribe);
    if new.assignee_id != old.assignee_id { batch.add(new.assignee_id, Kind::Assigned, "", None, ""); }
    // Workflow states (states.rs): a move between two states counts even within one category.
    let (from, to) = (crate::states::state_label(db, old.state_id, &old.status), crate::states::state_label(db, new.state_id, &new.status));
    if (new.state_id != old.state_id || new.status != old.status) && from != to {
        let text = format!("{from} → {to}");
        for id in watch_recipients(db, new) { batch.add(Some(id), Kind::StatusChanged, "", None, &text); }
    }
    batch.commit(state, db);
}

/// Mentioned members get `mentioned`; the task's watchers (watchers.rs — creator, assignee,
/// commenters, mentioned, explicit followers; minus people who unsubscribed) get `commented`.
/// `reply_to` = author of the comment being replied to: always notified (`commented`).
/// The commenter and the mentioned members are subscribed first.
pub fn on_comment(state: &AppState, db: &Connection, group_id: i64, actor_id: i64, task: &Task, comment_id: i64, content: &str, reply_to: Option<i64>) {
    let mentioned = mention_ids(content);
    crate::watchers::auto_subscribe(state, db, group_id, task, actor_id, std::iter::once(Some(actor_id)).chain(mentioned.iter().map(|id| Some(*id))));
    let mut batch = Batch::new(group_id, actor_id, task);
    let text = snippet(&plain_text(content));
    for id in mentioned { batch.add(Some(id), Kind::Mentioned, "comment", Some(comment_id), &text); }
    batch.add(reply_to, Kind::Commented, "comment", Some(comment_id), &text);
    for id in watch_recipients(db, task) { batch.add(Some(id), Kind::Commented, "comment", Some(comment_id), &text); }
    batch.commit(state, db);
}

/// An edited comment only notifies mentions that were added by the edit.
pub fn on_comment_edited(state: &AppState, db: &Connection, group_id: i64, actor_id: i64, task: &Task, comment_id: i64, before: &str, after: &str) {
    let added: Vec<i64> = mention_ids(after).difference(&mention_ids(before)).copied().collect();
    if added.is_empty() { return; }
    crate::watchers::auto_subscribe(state, db, group_id, task, actor_id, added.iter().map(|id| Some(*id)));
    let mut batch = Batch::new(group_id, actor_id, task);
    let text = snippet(&plain_text(after));
    for id in added { batch.add(Some(id), Kind::Mentioned, "comment", Some(comment_id), &text); }
    batch.commit(state, db);
}

/// A deleted comment takes its notifications with it.
pub fn on_comment_deleted(db: &Connection, comment_id: i64) {
    if let Err(e) = db.execute("DELETE FROM notifications WHERE comment_id=?", [comment_id]) { tracing::error!(error = %e, "notification error"); }
}

/// Lazily creates `due_soon` reminders for open tasks assigned to the member, one per day stage
/// (`source`): `tomorrow` (due tomorrow), `today` (due today), `overdue` (past due, up to a week back
/// so old backlogs don't flood the inbox). A new stage replaces the task's earlier reminder, so the
/// inbox holds at most one per task. Runs on inbox reads and from the periodic `sweep_due_soon`.
/// Returns the new rows `(notification id, task id, project id)` so callers can tell the member live.
/// No reminder on the day the member set the due date themselves (they just picked it); the next
/// day's stage still arrives. Who set it: the latest "set due date" event, else the task's creator.
fn generate_due_soon(db: &Connection, member_id: i64, group_id: i64) -> rusqlite::Result<Vec<(i64, i64, i64, String)>> {
    let last: i64 = db.query_row("SELECT COALESCE(MAX(id),0) FROM notifications", [], |r| r.get(0))?;
    db.execute(
        "INSERT INTO notifications(member_id,group_id,task_id,project_id,actor_id,kind,source,snippet)
         SELECT ?1, x.group_id, x.id, x.project_id, NULL, 'due_soon', x.stage, x.due_date FROM (
           SELECT p.group_id, t.id, t.project_id, t.due_date,
                  CASE WHEN t.due_date>date('now') THEN 'tomorrow' WHEN t.due_date=date('now') THEN 'today' ELSE 'overdue' END AS stage,
                  CASE WHEN ev.id IS NULL THEN t.created_by IS ?1 AND date(t.created_at)=date('now')
                       ELSE ev.member_id IS ?1 AND date(ev.created_at)=date('now') END AS set_by_me_today
           FROM tasks t JOIN projects p ON p.id=t.project_id
           LEFT JOIN task_updates ev ON ev.id=(SELECT MAX(u.id) FROM task_updates u WHERE u.task_id=t.id AND u.kind='event' AND u.content LIKE 'set due date to %')
           WHERE p.group_id=?2 AND p.archived_at IS NULL AND t.assignee_id=?1 AND t.deleted_at IS NULL AND t.status NOT IN ('done','cancelled')
             AND t.due_date IS NOT NULL AND t.due_date>=date('now','-7 day') AND t.due_date<=date('now','+1 day')
         ) x
         WHERE NOT COALESCE(x.set_by_me_today, 0)
           AND NOT EXISTS(SELECT 1 FROM notifications n WHERE n.member_id=?1 AND n.task_id=x.id AND n.kind='due_soon' AND n.snippet=x.due_date AND n.source=x.stage)",
        params![member_id, group_id],
    )?;
    db.execute(
        "DELETE FROM notifications WHERE member_id=?1 AND group_id=?2 AND kind='due_soon'
           AND EXISTS(SELECT 1 FROM notifications n WHERE n.member_id=?1 AND n.task_id=notifications.task_id AND n.kind='due_soon' AND n.id>notifications.id)",
        params![member_id, group_id],
    )?;
    // The inserts above are the only rows past `last` for this member (the delete never removes the newest).
    let mut stmt = db.prepare("SELECT id,task_id,project_id,source FROM notifications WHERE id>? AND member_id=? AND group_id=? AND kind='due_soon' ORDER BY id")?;
    let rows = stmt.query_map(params![last, member_id, group_id], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)))?.collect();
    rows
}

/// Generates the member's due reminders and emits the usual targeted `notification` event for each
/// new (or re-staged) one the member can still see, so the unread count / tab badge / desktop
/// notifications react without an inbox fetch. `actor_id` is null: a reminder is nobody's action.
/// Returns how many reminders were created.
fn refresh_due_soon(state: &AppState, db: &Connection, member_id: i64, group_id: i64) -> Result<usize, ApiError> {
    let created = generate_due_soon(db, member_id, group_id)?;
    for (id, task_id, project_id, source) in &created {
        if !access::member_has_project_access(db, member_id, group_id, *project_id)? { continue; }
        state.emit(serde_json::json!({
            "type": "notification", "group_id": group_id, "project_id": project_id,
            "target_member_id": member_id, "member_id": member_id, "notification_id": id,
            "kind": "due_soon", "source": source, "task_id": task_id, "actor_id": null,
        }));
    }
    Ok(created.len())
}

/// Periodic sweep: runs the due-reminder generation for every assignee with an open task in the
/// reminder window (due within the next day or up to a week back), in every workspace they belong to.
/// Duplicates are impossible because generation is idempotent (one reminder per task + due date +
/// stage, enforced by `NOT EXISTS`), and only rows it newly inserts are emitted: a second sweep over
/// unchanged tasks emits nothing. Returns the number of reminders created.
pub fn sweep_due_soon(state: &AppState, db: &Connection) -> Result<usize, ApiError> {
    let pairs: Vec<(i64, i64)> = db.prepare(
        "SELECT DISTINCT t.assignee_id, p.group_id FROM tasks t JOIN projects p ON p.id=t.project_id
         JOIN group_members gm ON gm.group_id=p.group_id AND gm.member_id=t.assignee_id
         WHERE p.archived_at IS NULL AND t.deleted_at IS NULL AND t.status NOT IN ('done','cancelled')
           AND t.due_date IS NOT NULL AND t.due_date>=date('now','-7 day') AND t.due_date<=date('now','+1 day')")?
        .query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?.collect::<rusqlite::Result<_>>()?;
    let mut created = 0;
    for (member_id, group_id) in pairs { created += refresh_due_soon(state, db, member_id, group_id)?; }
    Ok(created)
}

/// Background task: sweeps shortly after start, then every 10 minutes (day stages change at midnight UTC).
pub fn spawn_due_sweeper(state: AppState) {
    tokio::spawn(async move {
        tokio::time::sleep(std::time::Duration::from_secs(20)).await;
        let mut tick = tokio::time::interval(std::time::Duration::from_secs(10 * 60));
        loop {
            tick.tick().await;
            let st = state.clone();
            match state.write(move |db| sweep_due_soon(&st, db)).await {
                Ok(n) if n > 0 => tracing::debug!(created = n, "due reminders created"),
                Ok(_) => {}
                Err(e) => tracing::warn!(error = ?e, "due reminder sweep failed"),
            }
        }
    });
}

// ---------------------------------------------------------------------------------------------
// Endpoints
// ---------------------------------------------------------------------------------------------

#[derive(Serialize)]
pub struct InboxTask { pub id: i64, pub project_id: i64, pub seq: i64, pub title: String, pub status: String, pub priority: String, pub identifier: String, pub state_id: Option<i64> }

#[derive(Serialize)]
pub struct Notification {
    pub id: i64, pub kind: String, pub source: String,
    pub task_id: i64, pub project_id: i64, pub actor_id: Option<i64>, pub comment_id: Option<i64>,
    pub snippet: String, pub created_at: String, pub read_at: Option<String>, pub archived_at: Option<String>,
    pub task: InboxTask,
}

#[derive(Deserialize)]
pub struct InboxQuery { #[serde(default)] filter: Option<String>, #[serde(default)] archived: Option<String> }

#[derive(Serialize)]
pub struct InboxOutput { notifications: Vec<Notification>, unread: i64 }

#[derive(Serialize)]
pub struct CountOutput { unread: i64 }

/// Unread, unarchived notifications in accessible projects.
fn unread_count(db: &Connection, member_id: i64, group_id: i64, visible: &HashSet<i64>) -> rusqlite::Result<i64> {
    let mut stmt = db.prepare("SELECT t.project_id FROM notifications n JOIN tasks t ON t.id=n.task_id WHERE n.member_id=? AND n.group_id=? AND t.deleted_at IS NULL AND n.read_at IS NULL AND n.archived_at IS NULL")?;
    let rows = stmt.query_map(params![member_id, group_id], |r| r.get::<_, i64>(0))?;
    let mut n = 0;
    for pid in rows { if visible.contains(&pid?) { n += 1; } }
    Ok(n)
}

/// `GET /inbox?filter=all|unread|mentions|assigned&archived=0|1|all`
pub async fn list(State(state): State<AppState>, headers: HeaderMap, Query(q): Query<InboxQuery>) -> ApiResult<InboxOutput> {
    let (member, group_id, role) = active_group(&state, &headers)?;
    let st = state.clone();
    state.write(move |db| {
        let visible = access::accessible_project_ids(&db, member.id, group_id, &role)?;
        let (notifications, unread) = list_as(&st, &db, member.id, group_id, &visible, q.filter.as_deref(), q.archived.as_deref(), 300)?;
        Ok(Json(InboxOutput { notifications, unread }))
    }).await
}

/// The member's notifications (newest first, at most `limit`) and unread count, limited to tasks in
/// `visible` projects (the member's access; the MCP tools narrow it to the token's scope).
/// Generates due reminders first, so it needs the writer. `filter`: all | unread | mentions |
/// assigned (default all); `archived`: 0 | 1 | all (default 0).
pub fn list_as(state: &AppState, db: &Connection, member_id: i64, group_id: i64, visible: &HashSet<i64>, filter: Option<&str>, archived: Option<&str>, limit: usize) -> Result<(Vec<Notification>, i64), ApiError> {
    let filter = match filter.unwrap_or("all") {
        "all" => "", "unread" => " AND n.read_at IS NULL", "mentions" => " AND n.kind='mentioned'", "assigned" => " AND n.kind='assigned'",
        _ => return Err(bad_request("Invalid filter")),
    };
    let archived = match archived.unwrap_or("0") {
        "0" | "false" => " AND n.archived_at IS NULL", "1" | "true" => " AND n.archived_at IS NOT NULL", "all" => "",
        _ => return Err(bad_request("Invalid archived value")),
    };
    refresh_due_soon(state, db, member_id, group_id)?;
    // Visibility is applied in SQL so the limit counts only rows the caller may see.
    let projects = crate::db::id_list(visible.iter().copied());
    let sql = format!(
        "SELECT n.id,n.kind,n.source,n.task_id,n.actor_id,n.comment_id,n.snippet,n.created_at,n.read_at,n.archived_at,
                t.project_id,t.seq,t.title,t.status,t.priority,p.identifier,t.state_id
         FROM notifications n JOIN tasks t ON t.id=n.task_id JOIN projects p ON p.id=t.project_id
         WHERE n.member_id=? AND n.group_id=? AND p.group_id=n.group_id AND t.deleted_at IS NULL AND t.project_id IN ({projects}){filter}{archived}
         ORDER BY n.created_at DESC, n.id DESC LIMIT ?");
    let notifications = db.prepare(&sql)?
        .query_map(params![member_id, group_id, limit as i64], |r| {
            let project_id: i64 = r.get(10)?;
            Ok(Notification {
                id: r.get(0)?, kind: r.get(1)?, source: r.get(2)?, task_id: r.get(3)?, project_id, actor_id: r.get(4)?,
                comment_id: r.get(5)?, snippet: r.get(6)?, created_at: r.get(7)?, read_at: r.get(8)?, archived_at: r.get(9)?,
                task: InboxTask { id: r.get(3)?, project_id, seq: r.get(11)?, title: r.get(12)?, status: r.get(13)?, priority: r.get(14)?, identifier: r.get(15)?, state_id: r.get(16)? },
            })
        })?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    let unread = unread_count(db, member_id, group_id, visible)?;
    Ok((notifications, unread))
}

/// `GET /inbox/count` → `{unread}`
pub async fn count(State(state): State<AppState>, headers: HeaderMap) -> ApiResult<CountOutput> {
    let (member, group_id, role) = active_group(&state, &headers)?;
    let st = state.clone();
    state.write(move |db| {
        refresh_due_soon(&st, &db, member.id, group_id)?;
        let visible = access::accessible_project_ids(&db, member.id, group_id, &role)?;
        Ok(Json(CountOutput { unread: unread_count(&db, member.id, group_id, &visible)? }))
    }).await
}

#[derive(Deserialize)]
pub struct IdsInput { #[serde(default)] ids: Option<Vec<i64>>, #[serde(default)] all: Option<bool>, #[serde(default)] unread: Option<bool> }

/// Applies `set` to the caller's notifications in the active group: `ids` (max 500) or `all`.
async fn bulk(state: &AppState, headers: &HeaderMap, input: IdsInput, change: Change, all_allowed: bool) -> ApiResult<CountOutput> {
    let (member, group_id, role) = active_group(state, headers)?;
    if input.all == Some(true) && !all_allowed { return Err(bad_request("ids required")); }
    let st = state.clone();
    state.clone().write_tx(move |db| {
        let visible = access::accessible_project_ids(db, member.id, group_id, &role)?;
        let ids = if input.all == Some(true) { None } else { Some(input.ids.unwrap_or_default()) };
        let (_, unread) = update_as(&st, db, member.id, group_id, &visible, None, ids.as_deref(), change)?;
        Ok(Json(CountOutput { unread }))
    }).await
}

/// What [`update_as`] does to the selected notifications (archiving also marks read).
#[derive(Clone, Copy)]
pub enum Change { Read, Unread, Archive, Unarchive }

impl Change {
    fn set(self) -> &'static str {
        match self {
            Change::Read => "read_at=COALESCE(read_at,datetime('now'))",
            Change::Unread => "read_at=NULL",
            Change::Archive => "archived_at=COALESCE(archived_at,datetime('now')),read_at=COALESCE(read_at,datetime('now'))",
            Change::Unarchive => "archived_at=NULL",
        }
    }
}

/// Applies `change` to the member's notifications in the group: the given `ids` (max 500), or all
/// of them when `ids` is None. `only` limits it to live tasks in those projects (the MCP token's
/// scope); None = no limit. Tells the member's other tabs and returns (rows matched, the new unread
/// count over `visible`).
pub fn update_as(state: &AppState, db: &Connection, member_id: i64, group_id: i64, visible: &HashSet<i64>, only: Option<&HashSet<i64>>, ids: Option<&[i64]>, change: Change) -> Result<(usize, i64), ApiError> {
    let mut sql = format!("UPDATE notifications SET {} WHERE member_id=? AND group_id=?", change.set());
    if let Some(projects) = only {
        sql.push_str(&format!(" AND task_id IN (SELECT id FROM tasks WHERE project_id IN ({}) AND deleted_at IS NULL)", crate::db::id_list(projects.iter().copied())));
    }
    let changed = match ids {
        None => db.execute(&sql, params![member_id, group_id])?,
        Some(ids) if ids.len() > 500 => return Err(bad_request("Too many ids")),
        Some([]) => 0,
        Some(ids) => {
            let placeholders = vec!["?"; ids.len()].join(",");
            let mut values: Vec<i64> = vec![member_id, group_id];
            values.extend_from_slice(ids);
            db.execute(&format!("{sql} AND id IN ({placeholders})"), params_from_iter(values))?
        }
    };
    let unread = unread_count(db, member_id, group_id, visible)?;
    // Other tabs / devices of the same member refresh their inbox + badge.
    state.emit(serde_json::json!({"type":"notification","group_id":group_id,"target_member_id":member_id,"member_id":member_id,"actor_id":member_id,"read_sync":true}));
    Ok((changed, unread))
}

/// `POST /inbox/read {ids?: number[], all?: bool, unread?: bool}` — `unread:true` marks as unread.
pub async fn mark_read(State(state): State<AppState>, headers: HeaderMap, Json(input): Json<IdsInput>) -> ApiResult<CountOutput> {
    let change = if input.unread == Some(true) { Change::Unread } else { Change::Read };
    bulk(&state, &headers, input, change, true).await
}
/// `POST /inbox/archive {ids}` (archiving also marks read)
pub async fn archive(State(state): State<AppState>, headers: HeaderMap, Json(input): Json<IdsInput>) -> ApiResult<CountOutput> {
    bulk(&state, &headers, input, Change::Archive, false).await
}
/// `POST /inbox/unarchive {ids}`
pub async fn unarchive(State(state): State<AppState>, headers: HeaderMap, Json(input): Json<IdsInput>) -> ApiResult<CountOutput> {
    bulk(&state, &headers, input, Change::Unarchive, false).await
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn extracts_mentions_and_text() {
        let doc = r#"{"type":"doc","content":[{"type":"paragraph","content":[{"type":"text","text":"Hey "},{"type":"mention","attrs":{"id":"3","label":"Olivia"}},{"type":"text","text":" look"}]},{"type":"paragraph","content":[{"type":"mention","attrs":{"id":7,"label":"Lana"}}]}]}"#;
        assert_eq!(mention_ids(doc), HashSet::from([3, 7]));
        assert_eq!(plain_text(doc), "Hey @Olivia look @Lana");
        assert!(mention_ids("plain text").is_empty());
    }
}
