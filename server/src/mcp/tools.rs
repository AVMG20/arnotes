//! MCP tools. Every tool runs as the token's owner: reads use the same access helpers as the UI
//! (`access::*`, `notes::*_as`, `search::search_as`), writes go through the very functions the
//! UI handlers use (`tasks::create_task_as` / `patch_task_as`, `comments::create_as`,
//! `notes::create_as` / `patch_as`, `note_comments::create_as` / `patch_as`,
//! `states::create_relation_as` / `delete_relation_as`, `cycles::create_as`, `inbox::list_as` /
//! `update_as`), so validation, activity, inbox and realtime are identical.
//! On top of that the token's scopes (tokens.rs) narrow what is visible / writable.
use axum::http::StatusCode;
use rusqlite::{params, Connection, OptionalExtension};
use serde_json::{json, Map, Value};
use std::collections::{HashMap, HashSet};

use super::{markdown, tokens::TokenAuth};
use crate::{access, search, tasks::{self, Task}, ApiError, AppState};

pub const INSTRUCTIONS: &str = "Arnotes is a project management app (projects → board columns = workflow states → tasks with keys like WEB-12) with a notes knowledge base. \
Start with list_projects to learn project keys, state names and people. Refer to tasks by key (WEB-12), projects by key (WEB), states by name (\"In Progress\"), people by name or \"me\". \
Descriptions, comments and notes are Markdown (task lists `- [ ]` become checklists; #tags in notes are plain text). Changes are made as the token's owner and show up live for everyone. \
list_inbox shows what needs you (mentions, assignments, comments and status changes on tasks you follow, due dates); mark_read what you handled. list_activity tells what changed recently.";

const MAX_MARKDOWN: usize = 100_000;
const DEFAULT_LIMIT: usize = 50;
const MAX_LIMIT: usize = 200;

// ---------------------------------------------------------------------------------------------
// Tool catalogue
// ---------------------------------------------------------------------------------------------

#[derive(Clone, Copy, PartialEq)]
enum Needs { Read, Inbox, TaskWrite, ProjectCreate, PropertyCreate, NoteRead, NoteWrite, NoteCreate, NoteComment, CycleRead, CycleWrite }

struct ToolDef { name: &'static str, title: &'static str, needs: Needs, description: &'static str, schema: fn() -> Value }

fn s_str(desc: &str) -> Value { json!({"type": "string", "description": desc}) }
fn s_ref(desc: &str) -> Value { json!({"type": ["string", "integer"], "description": desc}) }
fn s_nullable(desc: &str) -> Value { json!({"type": ["string", "null"], "description": desc}) }
fn obj(props: Value, required: &[&str]) -> Value { json!({"type": "object", "properties": props, "required": required, "additionalProperties": false}) }

const PRIORITY_DESC: &str = "urgent | high | medium | low | none";

const TOOLS: &[ToolDef] = &[
    ToolDef { name: "list_projects", title: "List projects", needs: Needs::Read,
        description: "Projects this token can see, with their key (task prefix), workflow states (board columns, in order, with category), members, estimate scale and whether they use cycles, plus workspace labels and who you are. Call this first.",
        schema: || obj(json!({}), &[]) },
    ToolDef { name: "get_board", title: "Get board", needs: Needs::Read,
        description: "A project's board: tasks grouped by workflow state in board order (key, title, assignee, priority, due date, labels, estimate, cycle when Cycles are on). Closed columns (completed/cancelled) only show counts unless include_closed is true.",
        schema: || obj(json!({
            "project": s_ref("Project key (e.g. WEB), name or id"),
            "assignee": s_str("Only tasks of this person: \"me\", a name, email or member id; \"none\" = unassigned"),
            "state": s_str("Only this column (state name or id)"),
            "label": s_str("Only tasks with this label"),
            "query": s_str("Only tasks whose title contains this text"),
            "include_closed": {"type": "boolean", "description": "Also list tasks in completed/cancelled columns (default false)"},
            "limit_per_state": {"type": "integer", "minimum": 1, "maximum": 200, "description": "Max tasks per column (default 50)"},
        }), &["project"]) },
    ToolDef { name: "list_tasks", title: "List tasks", needs: Needs::Read,
        description: "Find tasks across all visible projects (or one), e.g. everything assigned to me that is due this week. Open tasks only unless include_closed. Sorted by due date.",
        schema: || obj(json!({
            "project": s_ref("Project key, name or id"),
            "assignee": s_str("\"me\", a name, email or member id; \"none\" = unassigned"),
            "state": s_str("State name (in the project) or a category: backlog, unstarted/todo, started/in progress, review, completed/done, cancelled"),
            "label": s_str("Label name"),
            "due_before": s_str("Only tasks due on or before this date (YYYY-MM-DD)"),
            "query": s_str("Text the title must contain"),
            "include_closed": {"type": "boolean", "description": "Include completed/cancelled tasks (default false)"},
            "limit": {"type": "integer", "minimum": 1, "maximum": 200, "description": "Default 50"},
        }), &[]) },
    ToolDef { name: "get_task", title: "Get task", needs: Needs::Read,
        description: "Full task: fields, description (Markdown), subtasks, comments (Markdown), relations and custom properties.",
        schema: || obj(json!({"task": s_ref("Task key like WEB-12, or the numeric id")}), &["task"]) },
    ToolDef { name: "search", title: "Search", needs: Needs::Read,
        description: "Full-text search (typo tolerant; \"quoted words\" must appear together in that order) over tasks, comments, notes and projects visible to this token. Returns keys/ids to open with get_task / get_note.",
        schema: || obj(json!({
            "query": s_str("Search text"),
            "types": {"type": "array", "items": {"type": "string", "enum": ["task", "comment", "note", "project"]}, "description": "Limit to these kinds (default all)"},
            "project": s_ref("Only within this project (key, name or id)"),
            "tags": {"type": "array", "items": {"type": "string"}, "description": "Notes/tasks must have all these tags/labels"},
            "limit": {"type": "integer", "minimum": 1, "maximum": 100, "description": "Default 20"},
        }), &["query"]) },
    ToolDef { name: "create_task", title: "Create task", needs: Needs::TaskWrite,
        description: "Create a task in a project. Defaults: first 'unstarted' state (Todo), no assignee, priority none. Custom properties go in `properties` by name (list_projects shows each project's properties).",
        schema: || obj(json!({
            "project": s_ref("Project key (e.g. WEB), name or id"),
            "title": s_str("Task title"),
            "description_markdown": s_str("Description in Markdown (`- [ ] item` becomes a checklist)"),
            "state": s_str("State name or id (e.g. \"In Progress\")"),
            "assignee": s_str("\"me\", a name, email or member id"),
            "priority": s_str(PRIORITY_DESC),
            "due_date": s_str("YYYY-MM-DD"),
            "start_date": s_str("YYYY-MM-DD"),
            "labels": {"type": "array", "items": {"type": "string"}, "description": "Existing label names"},
            "parent": s_ref("Parent task key/id (same project) to create a subtask"),
            "estimate": {"type": "integer", "description": "Estimate on the project's scale"},
            "cycle": s_ref("Cycle (sprint) of the project: its name, id, \"current\" or \"next\" (see list_cycles)"),
            "properties": {"type": "object", "description": "Custom properties by name (see list_projects): text/url as a string, number, duration as \"2h 30m\" / \"45m\" / \"1.5h\" or a number of minutes (unit-less = minutes), checkbox true/false, date YYYY-MM-DD, select option label, multi-select list of labels, person \"me\"/name/email; null clears", "additionalProperties": true},
        }), &["project", "title"]) },
    ToolDef { name: "update_task", title: "Update task", needs: Needs::TaskWrite,
        description: "Change task fields. Only the given fields change; null clears assignee/dates/estimate. labels replaces the whole label set. properties only touches the custom properties it names.",
        schema: || obj(json!({
            "task": s_ref("Task key like WEB-12, or id"),
            "title": s_str("New title"),
            "description_markdown": s_str("New description in Markdown (replaces the old one)"),
            "state": s_str("State name or id"),
            "assignee": s_nullable("\"me\", a name, email or member id; null to unassign"),
            "priority": s_str(PRIORITY_DESC),
            "due_date": s_nullable("YYYY-MM-DD, or null to clear"),
            "start_date": s_nullable("YYYY-MM-DD, or null to clear"),
            "labels": {"type": "array", "items": {"type": "string"}, "description": "The complete new set of label names"},
            "estimate": {"type": ["integer", "null"], "description": "Estimate on the project's scale, null to clear"},
            "cycle": {"type": ["string", "integer", "null"], "description": "Cycle (sprint) of the project: its name, id, \"current\" or \"next\" (see list_cycles); null takes the task out of its cycle"},
            "properties": {"type": "object", "description": "Custom properties by name (see list_projects): text/url as a string, number, duration as \"2h 30m\" / \"45m\" / \"1.5h\" or a number of minutes (unit-less = minutes), checkbox true/false, date YYYY-MM-DD, select option label, multi-select list of labels, person \"me\"/name/email; null clears", "additionalProperties": true},
        }), &["task"]) },
    ToolDef { name: "move_task", title: "Move task", needs: Needs::TaskWrite,
        description: "Move a task to another board column and/or position, or to another project (sub-tasks move along; state, custom properties and estimate are mapped like in the UI). Without a position the task goes to the bottom of the new column.",
        schema: || obj(json!({
            "task": s_ref("Task key like WEB-12, or id"),
            "state": s_str("Target state name or id (in the target project)"),
            "project": s_ref("Target project key/name/id (moves the task to another project)"),
            "position": {"type": "string", "enum": ["top", "bottom"], "description": "Top or bottom of the column"},
            "before": s_ref("Place directly above this task (key/id, same column)"),
            "after": s_ref("Place directly below this task (key/id, same column)"),
        }), &["task"]) },
    ToolDef { name: "add_comment", title: "Add comment", needs: Needs::TaskWrite,
        description: "Comment on a task (Markdown). Watchers are notified like for comments made in the app. `private`: only Admins and Members see it, never Clients.",
        schema: || obj(json!({"task": s_ref("Task key like WEB-12, or id"), "markdown": s_str("Comment text in Markdown"),
            "private": {"type": "boolean", "description": "Private comment (employees only); default false"}}), &["task", "markdown"]) },
    ToolDef { name: "delete_task", title: "Delete task", needs: Needs::TaskWrite,
        description: "Move a task (or sub-task) to the project's trash, together with its sub-tasks. Nothing is erased: it can be restored with restore_task (or from the trash in the app) until the trash is emptied, after 30 days by default.",
        schema: || obj(json!({"task": s_ref("Task key like WEB-12, or id")}), &["task"]) },
    ToolDef { name: "restore_task", title: "Restore task", needs: Needs::TaskWrite,
        description: "Bring a task back from the trash, with the sub-tasks that were deleted together with it.",
        schema: || obj(json!({"task": s_ref("Key or id of the trashed task")}), &["task"]) },
    ToolDef { name: "create_property", title: "Create custom property", needs: Needs::PropertyCreate,
        description: "Add a custom property (a field every task in the project can have) to a project. Check list_projects first: a property with that name may exist already. Set values with create_task / update_task `properties`.",
        schema: || obj(json!({
            "project": s_ref("Project key (e.g. WEB), name or id"),
            "name": s_str("Property name, e.g. \"Branch\""),
            "kind": {"type": "string", "enum": ["text", "number", "duration", "select", "multi_select", "date", "checkbox", "url", "person"], "description": "Value type (duration = a time span such as 2h 30m, stored in minutes)"},
            "options": {"type": "array", "items": {"type": "string"}, "description": "Option labels for select / multi_select"},
        }), &["project", "name", "kind"]) },
    ToolDef { name: "create_project", title: "Create project", needs: Needs::ProjectCreate,
        description: "Create a project (you become its admin). It gets the default workflow states; the key (task prefix) is derived from the name unless given.",
        schema: || obj(json!({
            "name": s_str("Project name"),
            "description": s_str("Short description"),
            "key": s_str("Task prefix, 2-5 letters/digits (e.g. WEB); derived from the name when omitted"),
            "color": s_str("Hex color like #3b82f6 (default: picked from the palette)"),
            "icon": s_str("Icon name: rocket, layers, sparkles, globe, code, megaphone, flag, box, zap, target, bug, book-open, briefcase, … (default rocket)"),
        }), &["name"]) },
    ToolDef { name: "list_notes", title: "List notes", needs: Needs::NoteRead,
        description: "Notes (knowledge base) this token can read, newest first: id, title, excerpt, #tags, visibility, project.",
        schema: || obj(json!({
            "query": s_str("Full-text search in title, text and tags"),
            "tags": {"type": "array", "items": {"type": "string"}, "description": "Notes must have all these tags (without #)"},
            "limit": {"type": "integer", "minimum": 1, "maximum": 200, "description": "Default 50"},
        }), &[]) },
    ToolDef { name: "get_note", title: "Get note", needs: Needs::NoteRead,
        description: "A note's content as Markdown, with tags, visibility and whether this token may edit it.",
        schema: || obj(json!({"note": {"type": "integer", "description": "Note id"}}), &["note"]) },
    ToolDef { name: "create_note", title: "Create note", needs: Needs::NoteCreate,
        description: "Create a note from Markdown. #tags in the text become the note's tags. visibility: private (default, only you), workspace (all members) or project (members of `project`).",
        schema: || obj(json!({
            "title": s_str("Note title"),
            "markdown": s_str("Note content in Markdown"),
            "visibility": {"type": "string", "enum": ["private", "workspace", "project"], "description": "Default private (project if a project is given)"},
            "project": s_ref("Project key/name/id for a project note"),
        }), &["title"]) },
    ToolDef { name: "update_note", title: "Update note", needs: Needs::NoteWrite,
        description: "Edit a note: new title, replace the content (markdown) or append Markdown at the end (append_markdown, keeps existing formatting). Only the note's author can change who it is shared with (visibility / project).",
        schema: || obj(json!({
            "note": {"type": "integer", "description": "Note id"},
            "title": s_str("New title"),
            "markdown": s_str("New content (replaces everything)"),
            "append_markdown": s_str("Markdown to add at the end"),
            "visibility": {"type": "string", "enum": ["private", "workspace", "project"], "description": "Share it: private (only you), workspace (all members) or project (members of `project`)"},
            "project": s_ref("Project key/name/id to share the note with (implies visibility project)"),
        }), &["note"]) },
    ToolDef { name: "add_note_comment", title: "Comment on note", needs: Needs::NoteComment,
        description: "Leave a comment on a note (plain text), like the comments rail in the app. `quote` is the passage it is about (shown above the comment); `reply_to` answers an existing comment in its thread instead (the thread's people get an inbox notification). get_note lists a note's comments.",
        schema: || obj(json!({
            "note": {"type": "integer", "description": "Note id"},
            "text": s_str("The comment (plain text, max 5000 characters)"),
            "quote": s_str("The passage of the note the comment is about (optional, max 500 characters; ignored for replies)"),
            "reply_to": {"type": "integer", "description": "Comment id (from get_note) to reply to"},
        }), &["note", "text"]) },
    ToolDef { name: "resolve_note_comment", title: "Resolve note comment", needs: Needs::NoteComment,
        description: "Mark a note comment thread as resolved (or reopen it with resolved: false); pass the top-level comment id, not a reply. Allowed for the comment's author and for people who can edit the note.",
        schema: || obj(json!({
            "comment": {"type": "integer", "description": "Comment id (from get_note)"},
            "resolved": {"type": "boolean", "description": "Default true; false reopens it"},
        }), &["comment"]) },
    ToolDef { name: "list_inbox", title: "List inbox", needs: Needs::Read,
        description: "Your inbox, newest first: someone mentioned you (`mentioned`, in a comment or a description), assigned a task to you (`assigned`), commented on or moved a task you follow (`commented`, `status_changed`), or a task of yours is due (`due_soon`: tomorrow / today / overdue). Note comments notify too: a mention (`mentioned`, source `note_comment`) or a reply in your thread (`commented`, source `note_reply`); those rows have `note` (open it with get_note) instead of `task`. Unread only unless filter says otherwise. Open the task with get_task (`comment_id` is the comment that notified you), then mark_read what you handled.",
        schema: || obj(json!({
            "filter": {"type": "string", "enum": ["unread", "all", "mentions", "assigned"], "description": "Default unread"},
            "include_archived": {"type": "boolean", "description": "Also list archived notifications (default false)"},
            "snoozed": {"type": "boolean", "description": "List only the notifications you snoozed in the app (hidden from the inbox until `snoozed_until`); default false leaves them out"},
            "limit": {"type": "integer", "minimum": 1, "maximum": 200, "description": "Default 50"},
        }), &[]) },
    ToolDef { name: "mark_read", title: "Mark notifications read", needs: Needs::Inbox,
        description: "Mark your inbox notifications as read (or unread again) by id, or all at once. archive: true also archives them, which clears them from the inbox (by id only). Only your own notifications about tasks this token can see change; returns how many matched and the new unread count.",
        schema: || obj(json!({
            "ids": {"type": "array", "items": {"type": "integer"}, "description": "Notification ids from list_inbox (max 500)"},
            "all": {"type": "boolean", "description": "Every notification in your inbox instead of ids"},
            "unread": {"type": "boolean", "description": "Mark as unread instead of read"},
            "archive": {"type": "boolean", "description": "Also archive them (with ids only)"},
        }), &[]) },
    ToolDef { name: "list_activity", title: "List activity", needs: Needs::Read,
        description: "What happened recently in the visible projects (or one project / one task), newest first: tasks created, changes (status, assignee, dates, labels, …), status updates and comments, with who and when (UTC). Use it for standups and summaries, e.g. what changed in WEB since yesterday (`since: \"yesterday\"`).",
        schema: || obj(json!({
            "since": s_str("Start of the window: \"24h\", \"7d\", \"today\", \"yesterday\", a date (YYYY-MM-DD) or a UTC date-time (YYYY-MM-DDTHH:MM). Default 24h"),
            "project": s_ref("Only this project (key, name or id)"),
            "task": s_ref("Only this task (key like WEB-12, or id); with `project`, it must be in that project"),
            "person": s_str("Only what this person did: \"me\", a name, email or member id"),
            "types": {"type": "array", "items": {"type": "string", "enum": ["created", "change", "update", "comment"]}, "description": "Only these kinds (default all)"},
            "limit": {"type": "integer", "minimum": 1, "maximum": 200, "description": "Default 100"},
        }), &[]) },
    ToolDef { name: "link_tasks", title: "Link tasks", needs: Needs::TaskWrite,
        description: "Relate two tasks: `task` blocks `other`, is blocked by it, relates to it, or is a duplicate of it. Use it to put work in order (e.g. after splitting a task into sub-tasks). Two tasks have at most one link; get_task shows them under relations, unlink_tasks removes one.",
        schema: || obj(json!({
            "task": s_ref("Task key like WEB-12, or id"),
            "relation": {"type": "string", "enum": ["blocks", "blocked_by", "relates_to", "duplicate_of"], "description": "How `task` relates to `other`"},
            "other": s_ref("The other task (key or id; may be in another project)"),
        }), &["task", "relation", "other"]) },
    ToolDef { name: "unlink_tasks", title: "Unlink tasks", needs: Needs::TaskWrite,
        description: "Remove the link (blocks / relates to / duplicate of, in either direction) between two tasks.",
        schema: || obj(json!({
            "task": s_ref("Task key like WEB-12, or id"),
            "other": s_ref("The other task (key or id)"),
        }), &["task", "other"]) },
    ToolDef { name: "list_cycles", title: "List cycles", needs: Needs::CycleRead,
        description: "A project's cycles (sprints): id, name, dates, status (current / upcoming / ended / completed) and task counts (with points when the project uses estimates). Completed cycles only with include_completed. Put tasks in a cycle with create_task / update_task `cycle`.",
        schema: || obj(json!({
            "project": s_ref("Project key (e.g. WEB), name or id"),
            "include_completed": {"type": "boolean", "description": "Also list completed cycles (default false)"},
        }), &["project"]) },
    ToolDef { name: "create_cycle", title: "Create cycle", needs: Needs::CycleWrite,
        description: "Create a cycle (sprint) in a project. Then put tasks in it with create_task / update_task `cycle`.",
        schema: || obj(json!({
            "project": s_ref("Project key (e.g. WEB), name or id"),
            "name": s_str("Cycle name, e.g. \"Sprint 4\""),
            "start_date": s_str("YYYY-MM-DD"),
            "end_date": s_str("YYYY-MM-DD (on or after start_date)"),
        }), &["project", "name", "start_date", "end_date"]) },
];

pub fn exists(name: &str) -> bool { TOOLS.iter().any(|t| t.name == name) }

// ---------------------------------------------------------------------------------------------
// Context + errors
// ---------------------------------------------------------------------------------------------

/// `cycles`: some project of the workspace uses Cycles (Project settings → Properties); otherwise
/// the cycle tools and the `cycle` argument are hidden and refused. Per project, `require_cycles`.
pub struct Ctx { state: AppState, auth: TokenAuth, cycles: bool }

fn fail(message: impl Into<String>) -> ApiError { ApiError(StatusCode::BAD_REQUEST, message.into()) }

const CYCLES_OFF: &str = "Cycles are turned off in every project of this workspace (a project admin can turn them on in Project settings → Properties).";

/// Refuses cycle arguments / tools for a project that doesn't use Cycles.
fn require_cycles(db: &Connection, project_id: i64) -> Result<(), ApiError> {
    if crate::cycles::enabled(db, project_id)? { return Ok(()); }
    let key: String = db.query_row("SELECT identifier FROM projects WHERE id = ?", [project_id], |r| r.get(0))?;
    Err(fail(format!("Cycles are turned off for {key} (a project admin can turn them on in Project settings → Properties).")))
}

impl Ctx {
    pub fn new(state: AppState, auth: TokenAuth, cycles: bool) -> Self { Ctx { state, auth, cycles } }

    fn allowed(&self, needs: Needs) -> Result<(), &'static str> {
        let s = &self.auth.scopes;
        match needs {
            Needs::Read => Ok(()),
            // Like the REST API, where read-only keys can't POST /inbox/read either.
            Needs::Inbox if !s.project_write() => Err("This token is read-only: it cannot mark notifications read."),
            Needs::CycleRead | Needs::CycleWrite if !self.cycles => Err(CYCLES_OFF),
            Needs::CycleWrite if !s.project_write() => Err("This token is read-only for projects: it cannot create cycles."),
            Needs::NoteComment if !s.notes_any() => Err("This token has no access to notes."),
            Needs::NoteComment if !s.notes_write() => Err("This token is read-only for notes: it cannot comment on them."),
            Needs::TaskWrite if !s.project_write() => Err("This token is read-only for projects: it cannot create, move, edit or comment on tasks."),
            Needs::ProjectCreate if !s.project_write() => Err("This token is read-only for projects: it cannot create projects."),
            Needs::ProjectCreate if !s.projects_all() => Err("This token is limited to specific projects, so it cannot create new ones."),
            Needs::PropertyCreate if !s.properties_write() => Err("This token may not create custom properties (enable it in the token's settings)."),
            Needs::NoteRead if !s.notes_any() => Err("This token has no access to notes."),
            Needs::NoteWrite | Needs::NoteCreate if !s.notes_write() => Err("This token cannot edit notes."),
            Needs::NoteCreate if !s.notes_all() => Err("This token is limited to specific notes, so it cannot create new ones."),
            _ => Ok(()),
        }
    }

    /// `tools/list`: write tools are hidden when the token can't use them, cycle tools (and the
    /// `cycle` argument) when the workspace has Cycles turned off.
    pub fn tool_list(&self) -> Vec<Value> {
        TOOLS.iter().filter(|t| self.allowed(t.needs).is_ok()).map(|t| {
            let read_only = matches!(t.needs, Needs::Read | Needs::NoteRead | Needs::CycleRead);
            let mut schema = (t.schema)();
            if !self.cycles { if let Some(props) = schema["properties"].as_object_mut() { props.remove("cycle"); } }
            json!({
                "name": t.name, "title": t.title, "description": t.description, "inputSchema": schema,
                "annotations": {"title": t.title, "readOnlyHint": read_only, "destructiveHint": t.name == "unlink_tasks", "idempotentHint": read_only, "openWorldHint": false},
            })
        }).collect()
    }

    /// `tools/call` result (`isError: true` with a readable message on failure).
    pub async fn call(&self, name: &str, args: Value) -> Value {
        let def = TOOLS.iter().find(|t| t.name == name).expect("checked by exists()");
        let result = match self.allowed(def.needs) {
            Err(message) => Err(fail(message)),
            Ok(()) => self.run(name, args).await,
        };
        match result {
            Ok(value) => {
                let text = serde_json::to_string_pretty(&value).unwrap_or_default();
                json!({"content": [{"type": "text", "text": text}], "isError": false})
            }
            Err(e) => {
                let message = if e.0 == StatusCode::NOT_FOUND { "Not found (or not available to this token)".to_string() } else { e.1 };
                json!({"content": [{"type": "text", "text": message}], "isError": true})
            }
        }
    }

    async fn run(&self, name: &str, args: Value) -> Result<Value, ApiError> {
        let args = args.as_object().cloned().unwrap_or_default();
        if !self.cycles && args.contains_key("cycle") { return Err(fail(CYCLES_OFF)); }
        let a = self.auth.clone();
        match name {
            "list_projects" => self.state.read(move |db| list_projects(db, &a)).await,
            "get_board" => self.state.read(move |db| get_board(db, &a, &args)).await,
            "list_tasks" => self.state.read(move |db| list_tasks(db, &a, &args)).await,
            "get_task" => self.state.read(move |db| get_task(db, &a, &args)).await,
            "search" => self.search(args).await,
            "create_task" => self.create_task(args).await,
            "update_task" => self.update_task(args).await,
            "move_task" => self.move_task(args).await,
            "add_comment" => self.add_comment(args).await,
            "delete_task" => self.delete_task(args).await,
            "create_property" => self.create_property(args).await,
            "restore_task" => self.restore_task(args).await,
            "create_project" => self.create_project(args).await,
            "list_notes" => self.state.read(move |db| list_notes(db, &a, &args)).await,
            "get_note" => self.state.read(move |db| get_note(db, &a, &args)).await,
            "create_note" => self.create_note(args).await,
            "update_note" => self.update_note(args).await,
            "add_note_comment" => self.add_note_comment(args).await,
            "resolve_note_comment" => self.resolve_note_comment(args).await,
            "list_inbox" => self.list_inbox(args).await,
            "mark_read" => self.mark_read(args).await,
            "list_activity" => self.state.read(move |db| list_activity(db, &a, &args)).await,
            "link_tasks" => self.link_tasks(args).await,
            "unlink_tasks" => self.unlink_tasks(args).await,
            "list_cycles" => self.state.read(move |db| list_cycles(db, &a, &args)).await,
            "create_cycle" => self.create_cycle(args).await,
            _ => Err(fail(format!("Unknown tool: {name}"))),
        }
    }
}

// ---------------------------------------------------------------------------------------------
// Argument helpers
// ---------------------------------------------------------------------------------------------

type Args = Map<String, Value>;

fn opt_str<'a>(args: &'a Args, key: &str) -> Result<Option<&'a str>, ApiError> {
    match args.get(key) {
        None | Some(Value::Null) => Ok(None),
        Some(Value::String(s)) => Ok(Some(s.trim()).filter(|s| !s.is_empty())),
        Some(_) => Err(fail(format!("`{key}` must be a string"))),
    }
}
/// A reference that may be a string or a number (keys, ids, names), as a trimmed string.
fn opt_ref(args: &Args, key: &str) -> Result<Option<String>, ApiError> {
    match args.get(key) {
        None | Some(Value::Null) => Ok(None),
        Some(Value::String(s)) => Ok(Some(s.trim().to_string()).filter(|s| !s.is_empty())),
        Some(Value::Number(n)) => Ok(Some(n.to_string())),
        Some(_) => Err(fail(format!("`{key}` must be a string or number"))),
    }
}
fn req_ref(args: &Args, key: &str) -> Result<String, ApiError> { opt_ref(args, key)?.ok_or_else(|| fail(format!("`{key}` is required"))) }
fn opt_bool(args: &Args, key: &str) -> bool { args.get(key).and_then(Value::as_bool).unwrap_or(false) }
fn limit(args: &Args, key: &str, default: usize, max: usize) -> usize {
    args.get(key).and_then(Value::as_u64).map(|n| (n as usize).clamp(1, max)).unwrap_or(default)
}
fn str_list(args: &Args, key: &str) -> Result<Option<Vec<String>>, ApiError> {
    match args.get(key) {
        None | Some(Value::Null) => Ok(None),
        Some(Value::Array(items)) => items.iter().map(|v| match v {
            Value::String(s) => Ok(s.trim().to_string()),
            Value::Number(n) => Ok(n.to_string()),
            _ => Err(fail(format!("`{key}` must be a list of strings"))),
        }).collect::<Result<Vec<_>, _>>().map(Some),
        Some(Value::String(s)) => Ok(Some(s.split(',').map(|s| s.trim().to_string()).filter(|s| !s.is_empty()).collect())),
        Some(_) => Err(fail(format!("`{key}` must be a list of strings"))),
    }
}
fn markdown_arg(args: &Args, key: &str) -> Result<Option<String>, ApiError> {
    match args.get(key) {
        None | Some(Value::Null) => Ok(None),
        Some(Value::String(s)) if s.chars().count() <= MAX_MARKDOWN => Ok(Some(s.clone())),
        Some(Value::String(_)) => Err(fail(format!("`{key}` is too long (max {MAX_MARKDOWN} characters)"))),
        Some(_) => Err(fail(format!("`{key}` must be a string"))),
    }
}
fn norm(s: &str) -> String { s.trim().to_lowercase() }
/// Drops nulls / empty arrays from a JSON object (compact output for the model).
fn compact(v: Value) -> Value {
    match v {
        Value::Object(m) => Value::Object(m.into_iter().filter(|(_, v)| !(v.is_null() || v.as_array().is_some_and(Vec::is_empty))).collect()),
        v => v,
    }
}

// ---------------------------------------------------------------------------------------------
// Scope-aware lookups
// ---------------------------------------------------------------------------------------------

/// Projects visible to the token: the owner's accessible projects ∩ the token's project scope.
/// Notes of the owner's note notifications that they see and the token's note scope allows (inbox).
fn token_notes(db: &Connection, a: &TokenAuth) -> Result<HashSet<i64>, ApiError> {
    crate::inbox::visible_notes(db, a.member_id, a.group_id, &a.role, |n| a.scopes.note_allowed(n.id, &n.visibility, n.project_id))
}

pub(super) fn visible_projects(db: &Connection, a: &TokenAuth) -> Result<HashSet<i64>, ApiError> {
    let mut ids = access::accessible_project_ids(db, a.member_id, a.group_id, &a.role)?;
    ids.retain(|id| a.scopes.project_allowed(*id));
    Ok(ids)
}

struct ProjectRow { id: i64, key: String, name: String, description: String }

fn projects(db: &Connection, a: &TokenAuth) -> Result<Vec<ProjectRow>, ApiError> {
    let visible = visible_projects(db, a)?;
    let mut rows = db.prepare("SELECT id, identifier, name, description FROM projects WHERE group_id = ? ORDER BY id")?
        .query_map([a.group_id], |r| Ok(ProjectRow { id: r.get(0)?, key: r.get(1)?, name: r.get(2)?, description: r.get(3)? }))?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    rows.retain(|p| visible.contains(&p.id));
    Ok(rows)
}

/// Project by key, name or id, among the token's visible projects.
fn project_ref(db: &Connection, a: &TokenAuth, reference: &str) -> Result<ProjectRow, ApiError> {
    let all = projects(db, a)?;
    let r = norm(reference);
    let found = all.iter().position(|p| p.id.to_string() == r)
        .or_else(|| all.iter().position(|p| norm(&p.key) == r))
        .or_else(|| all.iter().position(|p| norm(&p.name) == r));
    match found {
        Some(i) => Ok(all.into_iter().nth(i).expect("index")),
        None => {
            let keys: Vec<String> = all.iter().map(|p| format!("{} ({})", p.key, p.name)).collect();
            Err(fail(format!("Project \"{reference}\" not found. Available: {}", if keys.is_empty() { "none".into() } else { keys.join(", ") })))
        }
    }
}

/// Task by key (`WEB-12`) or id; live, in a project visible to the token.
fn task_ref(db: &Connection, a: &TokenAuth, reference: &str) -> Result<Task, ApiError> {
    task_ref_in(db, a, reference, false)
}

/// Like [`task_ref`], but only tasks in the trash (`trashed`) or only live ones.
fn task_ref_in(db: &Connection, a: &TokenAuth, reference: &str, trashed: bool) -> Result<Task, ApiError> {
    let r = reference.trim().trim_start_matches('#');
    let id: Option<i64> = if let Ok(id) = r.parse::<i64>() { Some(id) } else if let Some((key, seq)) = r.rsplit_once('-') {
        match seq.trim().parse::<i64>() {
            Ok(seq) => db.query_row("SELECT t.id FROM tasks t JOIN projects p ON p.id = t.project_id WHERE p.group_id = ? AND upper(p.identifier) = upper(?) AND t.seq = ?",
                params![a.group_id, key.trim(), seq], |row| row.get(0)).optional()?,
            Err(_) => None,
        }
    } else { None };
    let not_found = || fail(format!("Task \"{reference}\" not found (use a key like WEB-12)"));
    let id = id.ok_or_else(not_found)?;
    // Visibility first, so the trash state of tasks the token can't see never leaks.
    let task = if trashed { tasks::get_task(db, id) } else { tasks::get_live_task(db, id) }.map_err(|_| not_found())?;
    if !visible_projects(db, a)?.contains(&task.project_id) { return Err(not_found()); }
    if trashed && !crate::trash::is_deleted(db, id)? { return Err(fail(format!("Task \"{reference}\" is not in the trash"))); }
    Ok(task)
}

struct StateRow { id: i64, name: String, category: String }

fn states_of(db: &Connection, project_id: i64) -> Result<Vec<StateRow>, ApiError> {
    Ok(db.prepare("SELECT id, name, category FROM project_states WHERE project_id = ? ORDER BY position, id")?
        .query_map([project_id], |r| Ok(StateRow { id: r.get(0)?, name: r.get(1)?, category: r.get(2)? }))?
        .collect::<rusqlite::Result<Vec<_>>>()?)
}

/// Category for a loose word (`done`, `in progress`, `todo`, …).
fn category_word(word: &str) -> Option<&'static str> {
    Some(match norm(word).replace(['_', '-'], " ").as_str() {
        "backlog" => "backlog",
        "unstarted" | "todo" | "to do" | "open" => "unstarted",
        "started" | "in progress" | "doing" | "wip" => "started",
        "review" | "in review" => "review",
        "completed" | "complete" | "done" | "closed" => "completed",
        "cancelled" | "canceled" => "cancelled",
        _ => return None,
    })
}

/// State of a project by id, name, or category word.
fn state_ref(db: &Connection, project_id: i64, reference: &str) -> Result<StateRow, ApiError> {
    let all = states_of(db, project_id)?;
    let r = norm(reference);
    let found = all.iter().position(|s| s.id.to_string() == r)
        .or_else(|| all.iter().position(|s| norm(&s.name) == r))
        .or_else(|| category_word(&r).and_then(|c| all.iter().position(|s| s.category == c)));
    match found {
        Some(i) => Ok(all.into_iter().nth(i).expect("index")),
        None => Err(fail(format!("State \"{reference}\" not found. Available: {}", all.iter().map(|s| s.name.as_str()).collect::<Vec<_>>().join(", ")))),
    }
}

/// Member of the workspace by "me", id, email or name (exact, then unique prefix).
fn member_ref(db: &Connection, a: &TokenAuth, reference: &str) -> Result<i64, ApiError> {
    let r = norm(reference);
    if r == "me" || r == "myself" { return Ok(a.member_id); }
    // Hidden agents (agents.rs) are nobody's to pick, so they never make a name ambiguous.
    let mut all: Vec<(i64, String, String, String)> = db.prepare(
        "SELECT m.id, m.name, m.email, gm.role FROM members m JOIN group_members gm ON gm.member_id = m.id
         WHERE gm.group_id = ?1 AND NOT EXISTS(SELECT 1 FROM agents ag WHERE ag.member_id = m.id AND ag.group_id = ?1 AND ag.listed = 0) ORDER BY m.id")?
        .query_map([a.group_id], |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?)))?.collect::<rusqlite::Result<Vec<_>>>()?;
    let client = a.role == "Client";
    if client {
        // Same roster as `/api/workspace` gives Clients: Admins plus people they share a project
        // or a visible task with, and no email addresses but their own.
        let visible = access::accessible_project_ids(db, a.member_id, a.group_id, &a.role)?;
        let mut peers = HashSet::from([a.member_id]);
        let mut members = db.prepare("SELECT member_id FROM project_members WHERE project_id = ?")?;
        let mut assignees = db.prepare("SELECT DISTINCT assignee_id FROM tasks WHERE project_id = ? AND deleted_at IS NULL AND assignee_id IS NOT NULL")?;
        for pid in &visible {
            for id in members.query_map([pid], |r| r.get::<_, i64>(0))? { peers.insert(id?); }
            for id in assignees.query_map([pid], |r| r.get::<_, i64>(0))? { peers.insert(id?); }
        }
        all.retain(|m| m.3 == "Admin" || peers.contains(&m.0));
    }
    if let Some(m) = all.iter().find(|m| m.0.to_string() == r || ((!client || m.0 == a.member_id) && norm(&m.2) == r) || norm(&m.1) == r) { return Ok(m.0); }
    let partial: Vec<&(i64, String, String, String)> = all.iter().filter(|m| norm(&m.1).split_whitespace().any(|w| w.starts_with(&r)) || norm(&m.1).starts_with(&r)).collect();
    match partial.as_slice() {
        [one] => Ok(one.0),
        [] => Err(fail(format!("Nobody called \"{reference}\" in this workspace"))),
        many => Err(fail(format!("\"{reference}\" matches several people: {}", many.iter().map(|m| m.1.as_str()).collect::<Vec<_>>().join(", ")))),
    }
}

fn labels_of(db: &Connection, group_id: i64) -> Result<Vec<(i64, String)>, ApiError> {
    Ok(db.prepare("SELECT id, name FROM labels WHERE group_id = ? ORDER BY name")?
        .query_map([group_id], |r| Ok((r.get(0)?, r.get(1)?)))?.collect::<rusqlite::Result<Vec<_>>>()?)
}

fn label_ids(db: &Connection, a: &TokenAuth, names: &[String]) -> Result<Vec<i64>, ApiError> {
    let all = labels_of(db, a.group_id)?;
    names.iter().filter(|n| !n.trim().is_empty()).map(|n| {
        let r = norm(n.trim_start_matches('#'));
        all.iter().find(|(id, name)| norm(name) == r || id.to_string() == r).map(|(id, _)| *id)
            .ok_or_else(|| fail(format!("Label \"{n}\" does not exist. Available: {}", all.iter().map(|l| l.1.as_str()).collect::<Vec<_>>().join(", "))))
    }).collect()
}

fn priority_arg(args: &Args) -> Result<Option<String>, ApiError> {
    match opt_str(args, "priority")? {
        None => Ok(None),
        Some(p) => {
            let p = norm(p);
            if tasks::PRIORITIES.contains(&p.as_str()) { Ok(Some(p)) } else { Err(fail(format!("priority must be one of: {PRIORITY_DESC}"))) }
        }
    }
}

// ---------------------------------------------------------------------------------------------
// Output
// ---------------------------------------------------------------------------------------------

/// Names for ids, loaded once per call.
struct Names { members: HashMap<i64, String>, labels: HashMap<i64, String>, states: HashMap<i64, (String, String)>, keys: HashMap<i64, String>, cycles: HashMap<i64, String>, task_keys: HashMap<i64, String>, no_estimates: HashSet<i64> }

impl Names {
    fn load(db: &Connection, group_id: i64) -> Result<Self, ApiError> {
        let map2 = |sql: &str| -> Result<HashMap<i64, String>, ApiError> {
            Ok(db.prepare(sql)?.query_map([group_id], |r| Ok((r.get(0)?, r.get(1)?)))?.collect::<rusqlite::Result<_>>()?)
        };
        let cycles = map2("SELECT c.id, c.name FROM cycles c JOIN projects p ON p.id = c.project_id WHERE p.group_id = ? AND p.cycles_enabled = 1")?;
        Ok(Names {
            members: member_names(db, group_id)?,
            labels: map2("SELECT id, name FROM labels WHERE group_id = ?")?,
            states: db.prepare("SELECT s.id, s.name, s.category FROM project_states s JOIN projects p ON p.id = s.project_id WHERE p.group_id = ?")?
                .query_map([group_id], |r| Ok((r.get(0)?, (r.get(1)?, r.get(2)?))))?.collect::<rusqlite::Result<_>>()?,
            keys: map2("SELECT id, identifier FROM projects WHERE group_id = ?")?,
            cycles,
            task_keys: map2("SELECT t.id, p.identifier || '-' || t.seq FROM tasks t JOIN projects p ON p.id = t.project_id WHERE p.group_id = ?")?,
            // Projects with estimates off: stored values are kept but not shown, like in the app.
            no_estimates: db.prepare("SELECT id FROM projects WHERE group_id = ? AND estimate_scale = 'off'")?
                .query_map([group_id], |r| r.get(0))?.collect::<rusqlite::Result<_>>()?,
        })
    }
    fn member(&self, id: Option<i64>) -> Value { id.map(|id| json!(member_label(&self.members, id))).unwrap_or(Value::Null) }
    fn key(&self, t: &Task) -> String { format!("{}-{}", self.keys.get(&t.project_id).cloned().unwrap_or_default(), t.seq) }
    fn state(&self, t: &Task) -> (String, String) {
        t.state_id.and_then(|s| self.states.get(&s).cloned()).unwrap_or_else(|| (tasks::status_label(&t.status).to_string(), crate::states::category_for(&t.status).to_string()))
    }
    fn task(&self, t: &Task, with_project: bool) -> Value {
        let (state, category) = self.state(t);
        let mut v = json!({
            "key": self.key(t), "id": t.id, "title": t.title, "state": state, "category": category,
            "priority": if t.priority == "none" { Value::Null } else { json!(t.priority) },
            "assignee": self.member(t.assignee_id),
            "due_date": t.due_date, "start_date": t.start_date,
            "labels": t.label_ids.iter().filter_map(|l| self.labels.get(l)).collect::<Vec<_>>(),
            "estimate": t.estimate.filter(|_| !self.no_estimates.contains(&t.project_id)),
            "cycle": t.cycle_id.and_then(|c| self.cycles.get(&c)),
            "parent": t.parent_id.and_then(|p| self.task_keys.get(&p)),
        });
        if with_project { v["project"] = json!(self.keys.get(&t.project_id)); }
        compact(v)
    }
}

/// Names of the workspace's members by id.
fn member_names(db: &Connection, group_id: i64) -> Result<HashMap<i64, String>, ApiError> {
    Ok(db.prepare("SELECT m.id, m.name FROM members m JOIN group_members gm ON gm.member_id = m.id WHERE gm.group_id = ?")?
        .query_map([group_id], |r| Ok((r.get(0)?, r.get(1)?)))?.collect::<rusqlite::Result<_>>()?)
}

/// A member's name, or `member <id>` for someone who left the workspace.
fn member_label(names: &HashMap<i64, String>, id: i64) -> String { names.get(&id).cloned().unwrap_or_else(|| format!("member {id}")) }

fn closed(category: &str) -> bool { matches!(category, "completed" | "cancelled") }

// ---------------------------------------------------------------------------------------------
// Read tools
// ---------------------------------------------------------------------------------------------

fn list_projects(db: &Connection, a: &TokenAuth) -> Result<Value, ApiError> {
    let rows = projects(db, a)?;
    // Everyone who can see each project: workspace Admins implicitly, others via project_members.
    // Hidden agents are left out (they can't be assigned), except the caller itself.
    let people: Vec<(i64, String, String)> = db.prepare(
        "SELECT m.id, m.name, gm.role FROM members m JOIN group_members gm ON gm.member_id = m.id WHERE gm.group_id = ?1
         AND (m.id = ?2 OR NOT EXISTS(SELECT 1 FROM agents ag WHERE ag.member_id = m.id AND ag.group_id = ?1 AND ag.listed = 0)) ORDER BY m.name")?
        .query_map(rusqlite::params![a.group_id, a.member_id], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))?.collect::<rusqlite::Result<Vec<_>>>()?;
    let mut projects_out = Vec::new();
    for p in &rows {
        let roles: HashMap<i64, String> = db.prepare("SELECT member_id, role FROM project_members WHERE project_id = ?")?
            .query_map([p.id], |r| Ok((r.get(0)?, r.get(1)?)))?.collect::<rusqlite::Result<_>>()?;
        let members: Vec<Value> = people.iter().filter_map(|(id, name, group_role)| {
            let role = if group_role == "Admin" { Some("admin".to_string()) } else { roles.get(id).map(|r| if group_role == "Client" { "viewer".to_string() } else { r.clone() }) };
            role.map(|role| json!({"id": id, "name": name, "role": role}))
        }).collect();
        let my_role = access::project_role(db, a.member_id, a.group_id, &a.role, p.id)?.map(|r| r.as_str());
        let can_edit = a.scopes.project_write() && my_role.is_some_and(|r| r != "viewer");
        projects_out.push(compact(json!({
            "id": p.id, "key": p.key, "name": p.name, "description": if p.description.is_empty() { Value::Null } else { json!(p.description) },
            "can_edit": can_edit,
            "estimates": Some(crate::cycles::project_scale(db, p.id)?).filter(|s| s != "off"),
            "cycles": crate::cycles::enabled(db, p.id)?.then_some(true),
            "states": states_of(db, p.id)?.iter().map(|s| json!({"id": s.id, "name": s.name, "category": s.category})).collect::<Vec<_>>(),
            "members": members,
            "properties": crate::transfer::project_fields(db, p.id)?.iter().map(|f| compact(json!({
                "name": f.name, "kind": f.kind,
                "options": (!f.options.is_empty()).then(|| f.options.iter().map(|o| o.label.clone()).collect::<Vec<_>>()),
            }))).collect::<Vec<_>>(),
        })));
    }
    let s = &a.scopes;
    Ok(json!({
        "me": {"id": a.member_id, "name": a.member_name, "workspace_role": a.role},
        "token": {"projects": if matches!(s.projects, super::tokens::ProjectScope::Ids(_)) { "selected" } else { "all" }, "can_change_tasks": s.project_write(),
                  "notes": if !s.notes_any() { "none" } else if s.notes_all() { "all" } else { "selected" }, "can_edit_notes": s.notes_write()},
        "projects": projects_out,
        "labels": labels_of(db, a.group_id)?.into_iter().map(|l| l.1).collect::<Vec<_>>(),
    }))
}

/// Tasks of the visible projects (optionally one), live only.
fn visible_tasks(db: &Connection, a: &TokenAuth, project: Option<i64>) -> Result<Vec<Task>, ApiError> {
    let visible = visible_projects(db, a)?;
    let mut all = tasks::list_tasks_for_group(db, a.group_id)?;
    all.retain(|t| visible.contains(&t.project_id) && project.is_none_or(|p| p == t.project_id));
    Ok(all)
}

/// Shared filters of get_board / list_tasks. `state` is handled by the callers.
struct Filters { assignee: Option<Option<i64>>, label: Option<i64>, query: Option<String>, due_before: Option<String> }

impl Filters {
    fn parse(db: &Connection, a: &TokenAuth, args: &Args) -> Result<Self, ApiError> {
        let assignee = match opt_str(args, "assignee")? {
            None => None,
            Some(s) if matches!(norm(s).as_str(), "none" | "unassigned" | "nobody") => Some(None),
            Some(s) => Some(Some(member_ref(db, a, s)?)),
        };
        let label = opt_str(args, "label")?.map(|l| label_ids(db, a, &[l.to_string()])).transpose()?.and_then(|v| v.first().copied());
        let due_before = opt_str(args, "due_before")?.map(|d| { tasks::validate_date(d)?; Ok::<_, ApiError>(d.to_string()) }).transpose()?;
        Ok(Filters { assignee, label, query: opt_str(args, "query")?.map(norm), due_before })
    }
    fn keep(&self, t: &Task) -> bool {
        self.assignee.is_none_or(|want| t.assignee_id == want)
            && self.label.is_none_or(|l| t.label_ids.contains(&l))
            && self.query.as_ref().is_none_or(|q| norm(&t.title).contains(q.as_str()))
            && self.due_before.as_ref().is_none_or(|d| t.due_date.as_ref().is_some_and(|due| due <= d))
    }
}

fn get_board(db: &Connection, a: &TokenAuth, args: &Args) -> Result<Value, ApiError> {
    let project = project_ref(db, a, &req_ref(args, "project")?)?;
    let filters = Filters::parse(db, a, args)?;
    let only_state = opt_str(args, "state")?.map(|s| state_ref(db, project.id, s)).transpose()?;
    let include_closed = opt_bool(args, "include_closed") || only_state.as_ref().is_some_and(|s| closed(&s.category));
    let per_state = limit(args, "limit_per_state", DEFAULT_LIMIT, MAX_LIMIT);
    let names = Names::load(db, a.group_id)?;
    let tasks = visible_tasks(db, a, Some(project.id))?; // already in board order (position, id)
    let mut columns = Vec::new();
    for s in states_of(db, project.id)? {
        if only_state.as_ref().is_some_and(|o| o.id != s.id) { continue; }
        let in_col: Vec<&Task> = tasks.iter().filter(|t| t.state_id == Some(s.id) && filters.keep(t)).collect();
        let mut col = json!({"state": s.name, "state_id": s.id, "category": s.category, "count": in_col.len()});
        if !closed(&s.category) || include_closed {
            col["tasks"] = json!(in_col.iter().take(per_state).map(|t| names.task(t, false)).collect::<Vec<_>>());
            if in_col.len() > per_state { col["truncated"] = json!(true); }
        }
        columns.push(col);
    }
    Ok(json!({"project": {"id": project.id, "key": project.key, "name": project.name}, "columns": columns}))
}

type TaskFilter = Box<dyn Fn(&Task) -> bool>;

fn list_tasks(db: &Connection, a: &TokenAuth, args: &Args) -> Result<Value, ApiError> {
    let project = opt_ref(args, "project")?.map(|p| project_ref(db, a, &p)).transpose()?;
    let filters = Filters::parse(db, a, args)?;
    let include_closed = opt_bool(args, "include_closed");
    let max = limit(args, "limit", DEFAULT_LIMIT, MAX_LIMIT);
    let names = Names::load(db, a.group_id)?;
    // State: exact state of the given project, else a state name / category across projects.
    let state_filter: Option<TaskFilter> = match opt_str(args, "state")? {
        None => None,
        Some(s) => match &project {
            Some(p) => { let id = state_ref(db, p.id, s)?.id; Some(Box::new(move |t: &Task| t.state_id == Some(id))) }
            None => {
                let word = norm(s);
                let cat = category_word(&word);
                let states = names.states.clone();
                Some(Box::new(move |t: &Task| t.state_id.and_then(|id| states.get(&id)).is_some_and(|(name, c)| norm(name) == word || Some(c.as_str()) == cat)))
            }
        },
    };
    let mut rows: Vec<Task> = visible_tasks(db, a, project.as_ref().map(|p| p.id))?.into_iter().filter(|t| {
        let (_, category) = names.state(t);
        filters.keep(t) && state_filter.as_ref().map_or(include_closed || !closed(&category), |f| f(t))
    }).collect();
    rows.sort_by(|x, y| (x.due_date.is_none(), &x.due_date, x.project_id, x.seq).cmp(&(y.due_date.is_none(), &y.due_date, y.project_id, y.seq)));
    let total = rows.len();
    let out: Vec<Value> = rows.iter().take(max).map(|t| names.task(t, true)).collect();
    Ok(json!({"total": total, "tasks": out}))
}

fn get_task(db: &Connection, a: &TokenAuth, args: &Args) -> Result<Value, ApiError> {
    let task = task_ref(db, a, &req_ref(args, "task")?)?;
    let names = Names::load(db, a.group_id)?;
    let visible = visible_projects(db, a)?;
    let mut v = names.task(&task, false);
    let project: (String, String) = db.query_row("SELECT identifier, name FROM projects WHERE id = ?", [task.project_id], |r| Ok((r.get(0)?, r.get(1)?)))?;
    v["project"] = json!({"id": task.project_id, "key": project.0, "name": project.1});
    v["description_markdown"] = json!(markdown::to_markdown(&task.description));
    v["created_by"] = names.member(task.created_by);
    v["created_at"] = json!(task.created_at);
    v["updated_at"] = json!(task.updated_at);
    if let Some(c) = &task.completed_at { v["completed_at"] = json!(c); }
    if task.attachments > 0 { v["attachments"] = json!(task.attachments); }
    let subtasks: Vec<Value> = db.prepare("SELECT id FROM tasks WHERE parent_id = ? AND deleted_at IS NULL ORDER BY position, id")?
        .query_map([task.id], |r| r.get::<_, i64>(0))?.collect::<rusqlite::Result<Vec<_>>>()?
        .into_iter().filter_map(|id| tasks::get_task(db, id).ok())
        .map(|t| { let (state, _) = names.state(&t); json!({"key": names.key(&t), "title": t.title, "state": state}) }).collect();
    if !subtasks.is_empty() { v["subtasks"] = json!(subtasks); }
    let comments: Vec<Value> = crate::comments::list(db, task.id, &a.role)?.into_iter().map(|c| compact(json!({
        "id": c.id, "author": names.member(c.member_id), "created_at": c.created_at, "reply_to": c.parent_id, "markdown": markdown::to_markdown(&c.content),
        "private": c.private.then_some(true),
    }))).collect();
    if !comments.is_empty() { v["comments"] = json!(comments); }
    // Relations, both directions, only to tasks this token can see.
    let rel: Vec<(String, i64, bool)> = db.prepare(
        "SELECT kind, related_id, 1 FROM task_relations WHERE task_id = ?1 UNION ALL SELECT kind, task_id, 0 FROM task_relations WHERE related_id = ?1")?
        .query_map([task.id], |r| Ok((r.get(0)?, r.get(1)?, r.get::<_, i64>(2)? == 1)))?.collect::<rusqlite::Result<Vec<_>>>()?;
    let relations: Vec<Value> = rel.into_iter().filter_map(|(kind, other, outgoing)| {
        let t = tasks::get_live_task(db, other).ok().filter(|t| visible.contains(&t.project_id))?;
        Some(json!({"relation": relation_label(&kind, outgoing), "task": names.key(&t), "title": t.title}))
    }).collect();
    if !relations.is_empty() { v["relations"] = json!(relations); }
    if !task.fields.is_empty() {
        let fields = crate::transfer::project_fields(db, task.project_id)?;
        let mut props = Map::new();
        for f in fields {
            if let Some(val) = task.fields.get(&f.id.to_string()) {
                let shown = match f.kind.as_str() {
                    "select" => f.options.iter().find(|o| Some(o.id.as_str()) == val.as_str()).map(|o| json!(o.label)).unwrap_or(val.clone()),
                    "multi_select" => json!(val.as_array().map(|ids| ids.iter().filter_map(|id| f.options.iter().find(|o| Some(o.id.as_str()) == id.as_str()).map(|o| o.label.clone())).collect::<Vec<_>>()).unwrap_or_default()),
                    "person" => names.member(val.as_i64()),
                    "duration" => val.as_u64().map(|m| json!(tasks::format_duration(m))).unwrap_or(val.clone()),
                    _ => val.clone(),
                };
                props.insert(f.name.clone(), shown);
            }
        }
        if !props.is_empty() { v["properties"] = Value::Object(props); }
    }
    Ok(v)
}

fn note_summary(n: &crate::notes::NoteSummary, keys: &HashMap<i64, String>) -> Value {
    compact(json!({
        "id": n.id, "title": n.title, "excerpt": n.excerpt, "tags": n.tags, "visibility": n.visibility,
        "project": n.project_id.and_then(|p| keys.get(&p)), "pinned": n.pinned.then_some(true), "updated_at": n.updated_at,
    }))
}

fn project_keys(db: &Connection, group_id: i64) -> Result<HashMap<i64, String>, ApiError> {
    Ok(db.prepare("SELECT id, identifier FROM projects WHERE group_id = ?")?.query_map([group_id], |r| Ok((r.get(0)?, r.get(1)?)))?.collect::<rusqlite::Result<_>>()?)
}

fn list_notes(db: &Connection, a: &TokenAuth, args: &Args) -> Result<Value, ApiError> {
    let max = limit(args, "limit", DEFAULT_LIMIT, MAX_LIMIT);
    let tags: Vec<String> = str_list(args, "tags")?.unwrap_or_default().iter().map(|t| norm(t.trim_start_matches('#'))).filter(|t| !t.is_empty()).collect();
    let mut notes = crate::notes::list_as(db, a.member_id, a.group_id, &a.role)?;
    notes.retain(|n| a.scopes.note_allowed(n.id, &n.visibility, n.project_id) && tags.iter().all(|t| n.tags.contains(t)));
    if let Some(q) = opt_str(args, "query")? {
        let order = crate::notes::search_ids_as(db, a.member_id, a.group_id, &a.role, q)?;
        let rank: HashMap<i64, usize> = order.iter().enumerate().map(|(i, id)| (*id, i)).collect();
        notes.retain(|n| rank.contains_key(&n.id));
        notes.sort_by_key(|n| rank[&n.id]);
    }
    let keys = project_keys(db, a.group_id)?;
    let total = notes.len();
    Ok(json!({"total": total, "notes": notes.iter().take(max).map(|n| note_summary(n, &keys)).collect::<Vec<_>>()}))
}

/// A note the owner can see and the token's note scope allows.
fn scoped_note(db: &Connection, a: &TokenAuth, id: i64) -> Result<crate::notes::Note, ApiError> {
    let note = crate::notes::get_as(db, a.member_id, a.group_id, &a.role, id).map_err(|_| fail(format!("Note {id} not found")))?;
    if !a.scopes.note_allowed(note.summary.id, &note.summary.visibility, note.summary.project_id) { return Err(fail(format!("Note {id} not found"))); }
    Ok(note)
}

fn note_id_arg(args: &Args) -> Result<i64, ApiError> {
    let r = req_ref(args, "note")?;
    r.trim_start_matches('#').parse().map_err(|_| fail("`note` must be a note id (number)"))
}

fn get_note(db: &Connection, a: &TokenAuth, args: &Args) -> Result<Value, ApiError> {
    let note = scoped_note(db, a, note_id_arg(args)?)?;
    let keys = project_keys(db, a.group_id)?;
    let mut v = note_summary(&note.summary, &keys);
    v.as_object_mut().expect("object").remove("excerpt");
    let author: Option<String> = match note.summary.author_id {
        Some(id) => db.query_row("SELECT name FROM members WHERE id = ?", [id], |r| r.get(0)).optional()?,
        None => None,
    };
    v["author"] = json!(author);
    v["created_at"] = json!(note.summary.created_at);
    v["can_edit"] = json!(note.can_edit && a.scopes.notes_write());
    v["markdown"] = json!(markdown::to_markdown(&note.content));
    let comments = crate::note_comments::list_for(db, note.summary.id)?;
    if !comments.is_empty() {
        let names = member_names(db, a.group_id)?;
        v["comments"] = json!(comments.iter().map(|c| compact(json!({
            "id": c.id, "author": c.author_id.map(|id| member_label(&names, id)),
            "quote": Some(&c.quote).filter(|q| !q.is_empty()), "text": crate::note_comments::text_of(&c.body), "reply_to": c.parent_id,
            "resolved": c.resolved_at.is_some(), "created_at": c.created_at,
        }))).collect::<Vec<_>>());
    }
    Ok(v)
}

// ---------------------------------------------------------------------------------------------
// Search
// ---------------------------------------------------------------------------------------------

impl Ctx {
    async fn search(&self, args: Args) -> Result<Value, ApiError> {
        let a = self.auth.clone();
        let query = opt_str(&args, "query")?.ok_or_else(|| fail("`query` is required"))?.to_string();
        let mut types: Vec<String> = str_list(&args, "types")?.unwrap_or_default().iter().map(|t| norm(t)).collect();
        if !a.scopes.notes_any() {
            if types.is_empty() { types = vec!["task".into(), "comment".into(), "project".into()]; }
            types.retain(|t| t != "note");
            if types.is_empty() { return Err(fail("This token has no access to notes.")); }
        }
        let project = match opt_ref(&args, "project")? {
            Some(p) => { let a2 = a.clone(); Some(self.state.read(move |db| project_ref(db, &a2, &p).map(|p| p.id)).await?) }
            None => None,
        };
        let params = search::SearchParams {
            q: query, types: (!types.is_empty()).then(|| types.join(",")), project_id: project,
            tags: str_list(&args, "tags")?.map(|t| t.join(",")), fuzzy: None,
            limit: Some(limit(&args, "limit", 20, 100)), offset: None,
        };
        let scopes = a.scopes.clone();
        let extra: search::ExtraFilter = Box::new(move |kind, id, visibility, project| match kind {
            search::Kind::Note => scopes.note_allowed(id, visibility, project),
            _ => project.is_some_and(|p| scopes.project_allowed(p)),
        });
        let out = search::search_as(&self.state, a.member_id, a.group_id, a.role.clone(), params, Some(extra)).await?;
        let text = |segs: &[search::Segment]| segs.iter().map(|s| s.text.as_str()).collect::<String>();
        let hits: Vec<Value> = out.hits.iter().map(|h| compact(json!({
            "type": h.kind.as_str(), "key": h.key, "id": h.id, "task_id": h.task_id.filter(|_| h.kind != search::Kind::Task),
            "title": h.title, "snippet": text(&h.snippet_segments), "tags": h.tags, "author": h.author, "updated_at": h.updated_at,
        }))).collect();
        Ok(json!({"total": out.total, "hits": hits}))
    }
}

// ---------------------------------------------------------------------------------------------
// Write tools (through the UI's own functions)
// ---------------------------------------------------------------------------------------------

/// Checks the task-write scope for a project the token can see (member rights are checked again
/// by the core functions).
fn require_writable(db: &Connection, a: &TokenAuth, project_id: i64) -> Result<(), ApiError> {
    if !a.scopes.project_write() { return Err(fail("This token is read-only for projects.")); }
    access::require_project(db, a.member_id, a.group_id, &a.role, project_id, access::ProjectRole::Editor)?;
    Ok(())
}

/// `properties: {name: value}` → task field values keyed by field id (None when absent). Names
/// match case-insensitively (or by id); values are the human form shown by get_task and are
/// converted to what the app stores (option ids, member ids). null clears a property.
fn properties_arg(db: &Connection, a: &TokenAuth, project_id: i64, args: &Args) -> Result<Option<Map<String, Value>>, ApiError> {
    let Some(raw) = args.get("properties").filter(|v| !v.is_null()) else { return Ok(None) };
    let given = raw.as_object().ok_or_else(|| fail("`properties` must be an object of {property name: value}"))?;
    let fields = crate::transfer::project_fields(db, project_id)?;
    let names = || fields.iter().map(|f| format!("{} ({})", f.name, f.kind)).collect::<Vec<_>>().join(", ");
    let mut out = Map::new();
    for (key, value) in given {
        let f = fields.iter().find(|f| norm(&f.name) == norm(key) || f.id.to_string() == key.trim())
            .ok_or_else(|| fail(format!("Property \"{key}\" does not exist in this project. Available: {}", if fields.is_empty() { "none".into() } else { names() })))?;
        if value.is_null() { out.insert(f.id.to_string(), Value::Null); continue; }
        let bad = |want: &str| fail(format!("Property \"{}\" is a {} property: pass {want}", f.name, f.kind));
        let option = |v: &Value| -> Result<String, ApiError> {
            let s = v.as_str().ok_or_else(|| bad("an option label"))?;
            f.options.iter().find(|o| norm(&o.label) == norm(s) || o.id == s).map(|o| o.id.clone()).ok_or_else(|| fail(format!(
                "\"{s}\" is not an option of \"{}\". Options: {}", f.name, f.options.iter().map(|o| o.label.as_str()).collect::<Vec<_>>().join(", "))))
        };
        let converted = match f.kind.as_str() {
            "text" | "url" | "date" => json!(value.as_str().ok_or_else(|| bad("a string"))?.trim()),
            "number" => match value {
                Value::Number(_) => value.clone(),
                // Whole numbers stay integers (3, not 3.0), like the app stores them.
                Value::String(s) => match s.trim().parse::<i64>() {
                    Ok(n) => json!(n),
                    // from_f64 refuses inf / NaN ("1e400", "NaN"), which json! would turn into null = clear.
                    Err(_) => s.trim().parse::<f64>().ok().and_then(serde_json::Number::from_f64).map(Value::Number).ok_or_else(|| bad("a number"))?,
                },
                _ => return Err(bad("a number")),
            },
            // A number is minutes, and so is a unit-less numeric string ("90"); text with a unit uses
            // the app's grammar ("2h 30m", "45m", "1.5h", "2:30").
            "duration" => json!(match value {
                Value::Number(n) => n.as_u64().or_else(|| n.as_f64().filter(|f| f.fract() == 0.0 && *f >= 0.0).map(|f| f as u64))
                    .filter(|m| *m <= tasks::MAX_DURATION_MINUTES),
                Value::String(s) if !tasks::duration_has_unit(s) => s.trim().parse::<f64>().ok()
                    .filter(|f| f.is_finite() && *f >= 0.0 && *f <= tasks::MAX_DURATION_MINUTES as f64).map(|f| f.round() as u64),
                Value::String(s) => tasks::parse_duration(s),
                _ => None,
            }.ok_or_else(|| bad("a duration like \"2h 30m\", \"45m\" or \"1.5h\", or a number of minutes"))?),
            "checkbox" => json!(value.as_bool().ok_or_else(|| bad("true or false"))?),
            "select" => json!(option(value)?),
            "multi_select" => {
                let list = match value { Value::Array(items) => items.clone(), v => vec![v.clone()] };
                json!(list.iter().map(option).collect::<Result<Vec<_>, _>>()?)
            }
            "person" => json!(member_ref(db, a, value.as_str().map(str::to_string).unwrap_or_else(|| value.to_string()).as_str())?),
            _ => value.clone(),
        };
        out.insert(f.id.to_string(), converted);
    }
    Ok(Some(out))
}

/// `WEB-12` for a task.
fn task_key(db: &Connection, task: &Task) -> Result<String, ApiError> {
    let prefix: String = db.query_row("SELECT identifier FROM projects WHERE id = ?", [task.project_id], |r| r.get(0))?;
    Ok(format!("{prefix}-{}", task.seq))
}

/// Summary returned by task writes.
fn task_out(db: &Connection, a: &TokenAuth, task_id: i64) -> Result<Value, ApiError> {
    let names = Names::load(db, a.group_id)?;
    let t = tasks::get_task(db, task_id)?;
    Ok(names.task(&t, true))
}

impl Ctx {
    async fn create_task(&self, args: Args) -> Result<Value, ApiError> {
        let a = self.auth.clone();
        let description = markdown_arg(&args, "description_markdown")?.map(|m| markdown::to_doc(&m, false)).unwrap_or_default();
        let a2 = a.clone();
        let input = self.state.read(move |db| {
            let project = project_ref(db, &a2, &req_ref(&args, "project")?)?;
            require_writable(db, &a2, project.id)?;
            let title = opt_str(&args, "title")?.ok_or_else(|| fail("`title` is required"))?.to_string();
            Ok(tasks::TaskInput {
                project_id: project.id, title, description,
                state_id: opt_str(&args, "state")?.map(|s| state_ref(db, project.id, s).map(|s| s.id)).transpose()?,
                assignee_id: opt_str(&args, "assignee")?.map(|m| member_ref(db, &a2, m)).transpose()?,
                priority: priority_arg(&args)?,
                due_date: opt_str(&args, "due_date")?.map(str::to_string),
                start_date: opt_str(&args, "start_date")?.map(str::to_string),
                label_ids: str_list(&args, "labels")?.map(|l| label_ids(db, &a2, &l)).transpose()?,
                parent_id: opt_ref(&args, "parent")?.map(|p| task_ref(db, &a2, &p).map(|t| t.id)).transpose()?,
                estimate: args.get("estimate").filter(|v| !v.is_null()).cloned(),
                cycle_id: if args.contains_key("cycle") { require_cycles(db, project.id)?; opt_ref(&args, "cycle")?.filter(|c| !no_cycle(c)).map(|c| cycle_ref(db, project.id, &c)).transpose()? } else { None },
                fields: properties_arg(db, &a2, project.id, &args)?,
                ..Default::default()
            })
        }).await?;
        let task = tasks::create_task_as(&self.state, a.member_id, a.group_id, a.role.clone(), input).await?;
        self.state.read(move |db| task_out(db, &a, task.id)).await
    }

    async fn update_task(&self, args: Args) -> Result<Value, ApiError> {
        let a = self.auth.clone();
        let description = markdown_arg(&args, "description_markdown")?.map(|m| markdown::to_doc(&m, false));
        let a2 = a.clone();
        let (id, patch) = self.state.read(move |db| {
            let task = task_ref(db, &a2, &req_ref(&args, "task")?)?;
            require_writable(db, &a2, task.project_id)?;
            let mut p = Map::new();
            if let Some(t) = opt_str(&args, "title")? { p.insert("title".into(), json!(t)); }
            if let Some(d) = description { p.insert("description".into(), json!(d)); }
            if let Some(s) = opt_str(&args, "state")? { p.insert("state_id".into(), json!(state_ref(db, task.project_id, s)?.id)); }
            if let Some(pr) = priority_arg(&args)? { p.insert("priority".into(), json!(pr)); }
            if args.contains_key("assignee") {
                p.insert("assignee_id".into(), match opt_str(&args, "assignee")? {
                    None => Value::Null,
                    Some(s) if matches!(norm(s).as_str(), "none" | "unassigned" | "nobody") => Value::Null,
                    Some(s) => json!(member_ref(db, &a2, s)?),
                });
            }
            for key in ["due_date", "start_date"] {
                if args.contains_key(key) { p.insert(key.into(), opt_str(&args, key)?.map(|d| json!(d)).unwrap_or(Value::Null)); }
            }
            if let Some(l) = str_list(&args, "labels")? { p.insert("label_ids".into(), json!(label_ids(db, &a2, &l)?)); }
            if let Some(e) = args.get("estimate") { p.insert("estimate".into(), e.clone()); }
            if args.contains_key("cycle") {
                require_cycles(db, task.project_id)?;
                p.insert("cycle_id".into(), match opt_ref(&args, "cycle")? {
                    None => Value::Null,
                    Some(c) if no_cycle(&c) => Value::Null,
                    Some(c) => json!(cycle_ref(db, task.project_id, &c)?),
                });
            }
            if let Some(fields) = properties_arg(db, &a2, task.project_id, &args)? { p.insert("fields".into(), Value::Object(fields)); }
            if p.is_empty() { return Err(fail("Nothing to change: pass at least one field")); }
            Ok((task.id, p))
        }).await?;
        tasks::patch_task_as(&self.state, a.member_id, a.group_id, a.role.clone(), id, patch).await?;
        self.state.read(move |db| task_out(db, &a, id)).await
    }

    async fn move_task(&self, args: Args) -> Result<Value, ApiError> {
        let a = self.auth.clone();
        let a2 = a.clone();
        let (id, patch) = self.state.read(move |db| {
            let task = task_ref(db, &a2, &req_ref(&args, "task")?)?;
            require_writable(db, &a2, task.project_id)?;
            let mut p = Map::new();
            let mut project_id = task.project_id;
            if let Some(r) = opt_ref(&args, "project")? {
                let target = project_ref(db, &a2, &r)?;
                if target.id != task.project_id {
                    require_writable(db, &a2, target.id)?;
                    project_id = target.id;
                    p.insert("project_id".into(), json!(target.id));
                }
            }
            let state = match opt_str(&args, "state")? {
                Some(s) => Some(state_ref(db, project_id, s)?),
                None if project_id != task.project_id => {
                    // Same category as now, like the UI's move (first state of that category).
                    let (_, cat) = db.query_row("SELECT name, category FROM project_states WHERE id = ?", [task.state_id.unwrap_or(0)], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?)))
                        .optional()?.unwrap_or_else(|| (String::new(), crate::states::category_for(&task.status).to_string()));
                    Some(state_ref(db, project_id, &cat).or_else(|_| states_of(db, project_id)?.into_iter().next().ok_or_else(|| fail("Target project has no states")))?)
                }
                None => None,
            };
            let state_id = state.as_ref().map(|s| s.id).or(task.state_id);
            if let Some(s) = &state { p.insert("state_id".into(), json!(s.id)); }
            // Position within the target column.
            let column: Vec<(i64, f64)> = db.prepare("SELECT id, position FROM tasks WHERE project_id = ? AND state_id IS ? AND deleted_at IS NULL AND id <> ? ORDER BY position, id")?
                .query_map(params![project_id, state_id, task.id], |r| Ok((r.get(0)?, r.get(1)?)))?.collect::<rusqlite::Result<Vec<_>>>()?;
            let neighbour = |key: &str| -> Result<Option<usize>, ApiError> {
                match opt_ref(&args, key)? {
                    None => Ok(None),
                    Some(r) => {
                        let other = task_ref(db, &a2, &r)?;
                        column.iter().position(|(id, _)| *id == other.id).map(Some)
                            .ok_or_else(|| fail(format!("{r} is not in the target column")))
                    }
                }
            };
            let position = match (neighbour("before")?, neighbour("after")?, opt_str(&args, "position")?) {
                (Some(i), _, _) => Some(if i == 0 { column[0].1 - 1024.0 } else { (column[i - 1].1 + column[i].1) / 2.0 }),
                (_, Some(i), _) => Some(if i + 1 == column.len() { column[i].1 + 1024.0 } else { (column[i].1 + column[i + 1].1) / 2.0 }),
                (_, _, Some("top")) => Some(column.first().map(|c| c.1 - 1024.0).unwrap_or(1024.0)),
                (_, _, Some("bottom")) => Some(column.last().map(|c| c.1 + 1024.0).unwrap_or(1024.0)),
                (_, _, Some(other)) => return Err(fail(format!("position must be top or bottom, not \"{other}\""))),
                // A new column without a position: to its bottom.
                _ if state_id != task.state_id || project_id != task.project_id => Some(column.last().map(|c| c.1 + 1024.0).unwrap_or(1024.0)),
                _ => None,
            };
            if let Some(pos) = position { p.insert("position".into(), json!(pos)); }
            if p.is_empty() { return Err(fail("Nothing to move: give a state, project, position, before or after")); }
            Ok((task.id, p))
        }).await?;
        tasks::patch_task_as(&self.state, a.member_id, a.group_id, a.role.clone(), id, patch).await?;
        self.state.read(move |db| task_out(db, &a, id)).await
    }

    async fn add_comment(&self, args: Args) -> Result<Value, ApiError> {
        let a = self.auth.clone();
        let text = markdown_arg(&args, "markdown")?.filter(|m| !m.trim().is_empty()).ok_or_else(|| fail("`markdown` is required"))?;
        let content = markdown::to_doc(&text, false);
        let private = match args.get("private") {
            None | Some(Value::Null) => false,
            Some(v) => v.as_bool().ok_or_else(|| fail("`private` must be true or false"))?,
        };
        let a2 = a.clone();
        let task = self.state.read(move |db| {
            let task = task_ref(db, &a2, &req_ref(&args, "task")?)?;
            require_writable(db, &a2, task.project_id)?; // commenting is a change
            Ok(task)
        }).await?;
        let comment = crate::comments::create_as(&self.state, a.member_id, a.group_id, a.role.clone(), task.id, crate::comments::CreateInput { content, parent_id: None, private }).await?;
        Ok(json!({"id": comment.id, "task_id": task.id, "created_at": comment.created_at}))
    }

    async fn create_property(&self, args: Args) -> Result<Value, ApiError> {
        let a = self.auth.clone();
        let a2 = a.clone();
        let name = opt_str(&args, "name")?.ok_or_else(|| fail("`name` is required"))?.to_string();
        let kind = opt_str(&args, "kind")?.ok_or_else(|| fail("`kind` is required"))?.to_string();
        let labels = str_list(&args, "options")?.unwrap_or_default();
        if matches!(kind.as_str(), "select" | "multi_select") && labels.is_empty() { return Err(fail("A select property needs `options`")); }
        let check = name.clone();
        let project = self.state.read(move |db| {
            let project = project_ref(db, &a2, &req_ref(&args, "project")?)?;
            require_writable(db, &a2, project.id)?;
            if crate::transfer::project_fields(db, project.id)?.iter().any(|f| norm(&f.name) == norm(&check)) {
                return Err(fail(format!("\"{check}\" already exists in {}", project.key)));
            }
            Ok(project)
        }).await?;
        // Option colours cycle through the app palette, like options added in the UI.
        const COLORS: [&str; 8] = ["#3b82f6", "#10b981", "#f59e0b", "#a855f7", "#ef4444", "#06b6d4", "#ec4899", "#84cc16"];
        let options = labels.into_iter().enumerate()
            .map(|(i, label)| tasks::FieldOptionInput { id: None, label, color: COLORS[i % COLORS.len()].into() }).collect::<Vec<_>>();
        let input = tasks::FieldInput { name, kind, options: (!options.is_empty()).then_some(options) };
        let field = tasks::create_field_as(&self.state, a.member_id, a.group_id, a.role.clone(), project.id, input).await?;
        Ok(compact(json!({
            "project": project.key, "property": field.name, "kind": field.kind,
            "options": (!field.options.is_empty()).then(|| field.options.iter().map(|o| o.label.clone()).collect::<Vec<_>>()),
        })))
    }

    async fn delete_task(&self, args: Args) -> Result<Value, ApiError> {
        let a = self.auth.clone();
        let a2 = a.clone();
        let (task, key) = self.state.read(move |db| {
            let task = task_ref(db, &a2, &req_ref(&args, "task")?)?;
            require_writable(db, &a2, task.project_id)?;
            let key = task_key(db, &task)?;
            Ok((task, key))
        }).await?;
        let ids = crate::trash::soft_delete_as(&self.state, a.member_id, a.group_id, a.role.clone(), task.id).await?;
        Ok(json!({"trashed": key, "title": task.title, "subtasks_trashed": ids.len().saturating_sub(1), "restore": format!("restore_task {{\"task\": \"{key}\"}}")}))
    }

    async fn restore_task(&self, args: Args) -> Result<Value, ApiError> {
        let a = self.auth.clone();
        let a2 = a.clone();
        let task = self.state.read(move |db| {
            let task = task_ref_in(db, &a2, &req_ref(&args, "task")?, true)?;
            require_writable(db, &a2, task.project_id)?;
            Ok(task)
        }).await?;
        let restored = crate::trash::restore_as(&self.state, a.member_id, a.group_id, a.role.clone(), task.id).await?;
        self.state.read(move |db| task_out(db, &a, restored.id)).await
    }

    async fn create_project(&self, args: Args) -> Result<Value, ApiError> {
        const PALETTE: [&str; 12] = ["#ff5f3d", "#f59e0b", "#84cc16", "#10b981", "#06b6d4", "#3b82f6", "#6366f1", "#a855f7", "#ec4899", "#f43f5e", "#78716c", "#64748b"];
        let a = self.auth.clone();
        let name = opt_str(&args, "name")?.unwrap_or_default().trim().to_string();
        if name.is_empty() { return Err(fail("A project needs a `name`")); }
        let color = match opt_str(&args, "color")? {
            Some(c) => c.trim().to_string(),
            None => PALETTE[name.bytes().map(usize::from).sum::<usize>() % PALETTE.len()].to_string(),
        };
        let input = crate::ProjectInput {
            name, color,
            description: opt_str(&args, "description")?.unwrap_or_default().to_string(),
            icon: opt_str(&args, "icon")?.map(norm).unwrap_or_else(|| "rocket".into()),
            identifier: opt_str(&args, "key")?.map(str::to_string),
            lead_id: None,
        };
        let project = crate::create_project_as(&self.state, a.member_id, a.group_id, &a.role, input).await?;
        let states = self.state.read(move |db| states_of(db, project.id)).await?;
        Ok(json!({
            "id": project.id, "key": project.identifier, "name": project.name,
            "states": states.iter().map(|s| json!({"id": s.id, "name": s.name, "category": s.category})).collect::<Vec<_>>(),
        }))
    }

    async fn create_note(&self, args: Args) -> Result<Value, ApiError> {
        let a = self.auth.clone();
        let title = opt_str(&args, "title")?.unwrap_or_default().to_string();
        let content = markdown_arg(&args, "markdown")?.map(|m| markdown::to_doc(&m, true)).unwrap_or_default();
        let visibility = opt_str(&args, "visibility")?.map(norm);
        let a2 = a.clone();
        let project_id = match opt_ref(&args, "project")? {
            Some(r) => Some(self.state.read(move |db| project_ref(db, &a2, &r).map(|p| p.id)).await?),
            None => None,
        };
        if visibility.as_deref() == Some("project") && project_id.is_none() { return Err(fail("A project note needs `project`")); }
        let input = crate::notes::CreateInput { title: Some(title), content: Some(content), visibility, project_id };
        let note = crate::notes::create_as(&self.state, a.member_id, a.group_id, &a.role, input).await?;
        Ok(json!({"id": note.summary.id, "title": note.summary.title, "tags": note.summary.tags, "visibility": note.summary.visibility}))
    }

    async fn update_note(&self, args: Args) -> Result<Value, ApiError> {
        let a = self.auth.clone();
        let id = note_id_arg(&args)?;
        let replace = markdown_arg(&args, "markdown")?;
        let append = markdown_arg(&args, "append_markdown")?;
        if replace.is_some() && append.is_some() { return Err(fail("Use either `markdown` (replace) or `append_markdown`, not both")); }
        let title = opt_str(&args, "title")?.map(str::to_string);
        let a2 = a.clone();
        let content = self.state.read(move |db| {
            let note = scoped_note(db, &a2, id)?;
            if !note.can_edit { return Err(fail("You can view this note but not edit it")); }
            Ok(match (replace, append) {
                (Some(md), _) => Some(markdown::to_doc(&md, true)),
                (_, Some(md)) => Some(append_blocks(&note.content, &md)),
                _ => None,
            })
        }).await?;
        let visibility = opt_str(&args, "visibility")?.map(norm);
        let a3 = a.clone();
        let project_id = match opt_ref(&args, "project")? {
            Some(r) => Some(self.state.read(move |db| project_ref(db, &a3, &r).map(|p| p.id)).await?),
            None => None,
        };
        if visibility.as_deref() == Some("project") && project_id.is_none() { return Err(fail("Sharing with a project needs `project`")); }
        if title.is_none() && content.is_none() && visibility.is_none() && project_id.is_none() {
            return Err(fail("Nothing to change: pass title, markdown, append_markdown, visibility or project"));
        }
        let project_id = match visibility.as_deref() { Some("private" | "workspace") => Some(None), _ => project_id.map(Some) };
        let input = crate::notes::PatchInput { title, content, visibility, project_id, ..Default::default() };
        let note = crate::notes::patch_as(&self.state, a.member_id, a.group_id, &a.role, id, input).await?;
        Ok(json!({"id": note.summary.id, "title": note.summary.title, "tags": note.summary.tags, "visibility": note.summary.visibility, "project_id": note.summary.project_id, "updated_at": note.summary.updated_at}))
    }
}

// ---------------------------------------------------------------------------------------------
// Inbox, activity, relations, cycles, note comments
// ---------------------------------------------------------------------------------------------

const INBOX_FILTERS: [&str; 4] = ["unread", "all", "mentions", "assigned"];
const ACTIVITY_TYPES: [&str; 4] = ["created", "change", "update", "comment"];
const MAX_ACTIVITY_TEXT: usize = 1_000;

/// `ids` of mark_read: a list of notification ids (numbers or numeric strings), or one id.
fn id_list(args: &Args, key: &str) -> Result<Option<Vec<i64>>, ApiError> {
    let bad = || fail(format!("`{key}` must be a list of notification ids"));
    let one = |v: &Value| v.as_i64().or_else(|| v.as_str().and_then(|s| s.trim().parse().ok())).ok_or_else(bad);
    match args.get(key) {
        None | Some(Value::Null) => Ok(None),
        Some(Value::Array(items)) => items.iter().map(one).collect::<Result<Vec<_>, _>>().map(Some),
        Some(v @ (Value::Number(_) | Value::String(_))) => Ok(Some(vec![one(v)?])),
        Some(_) => Err(bad()),
    }
}

/// `since` of list_activity as a UTC `YYYY-MM-DD HH:MM:SS` (the format of every created_at).
fn since_arg(db: &Connection, args: &Args) -> Result<String, ApiError> {
    let raw = opt_str(args, "since")?.unwrap_or("24h");
    let bad = || fail(format!("`since` \"{raw}\" is not understood: use \"24h\", \"7d\", \"today\", \"yesterday\", YYYY-MM-DD or YYYY-MM-DDTHH:MM (UTC)"));
    let r = norm(raw);
    let relative = r.strip_suffix('h').map(|n| (n, "hours")).or_else(|| r.strip_suffix('d').map(|n| (n, "days")))
        .and_then(|(n, unit)| n.trim().parse::<u32>().ok().filter(|n| *n <= 100_000).map(|n| (n, unit)));
    let value: Option<String> = match (relative, r.as_str()) {
        (Some((n, unit)), _) => db.query_row("SELECT datetime('now', ?)", [format!("-{n} {unit}")], |r| r.get(0))?,
        (None, "today") => db.query_row("SELECT datetime('now', 'start of day')", [], |r| r.get(0))?,
        (None, "yesterday") => db.query_row("SELECT datetime('now', 'start of day', '-1 day')", [], |r| r.get(0))?,
        // SQLite reads a bare number as a Julian day and rolls 02-30 over into March, so the shape
        // is checked first and the date must come back unchanged.
        (None, _) if valid_date_time(raw) => db.query_row("SELECT CASE WHEN date(substr(?1, 1, 10)) = substr(?1, 1, 10) THEN datetime(?1) END", [raw], |r| r.get(0))?,
        _ => None,
    };
    value.ok_or_else(bad)
}

/// `YYYY-MM-DD`, optionally followed by `T` or a space and `HH:MM[:SS]` (anything after that, such
/// as `Z` or `+02:00`, is left to SQLite).
fn valid_date_time(raw: &str) -> bool {
    let Some(date) = raw.get(..10) else { return false };
    if tasks::validate_date(date).is_err() { return false; }
    let rest = &raw[10..];
    if rest.is_empty() { return true; }
    let clock = |s: &str, max: u32| s.len() == 2 && s.bytes().all(|b| b.is_ascii_digit()) && s.parse::<u32>().is_ok_and(|n| n < max);
    rest.starts_with(['T', ' ']) && rest.get(1..3).is_some_and(|h| clock(h, 24)) && rest.get(3..4) == Some(":") && rest.get(4..6).is_some_and(|m| clock(m, 60))
        && (rest.len() == 6 || rest.get(6..7) != Some(":") || rest.get(7..9).is_some_and(|s| clock(s, 60)))
}

fn shorten(text: String, max: usize) -> String {
    if text.chars().count() <= max { return text; }
    let mut out: String = text.chars().take(max - 1).collect();
    out.push('…');
    out
}

/// Cycle events of projects that don't use Cycles are left out, like everywhere else.
fn list_activity(db: &Connection, a: &TokenAuth, args: &Args) -> Result<Value, ApiError> {
    let since = since_arg(db, args)?;
    let max = limit(args, "limit", 100, MAX_LIMIT);
    let task = opt_ref(args, "task")?.map(|t| task_ref(db, a, &t)).transpose()?;
    let project = opt_ref(args, "project")?.map(|p| project_ref(db, a, &p)).transpose()?;
    let projects: Vec<i64> = match (&task, &project) {
        (Some(t), Some(p)) if t.project_id != p.id => return Err(fail(format!("{} is not in {}", task_key(db, t)?, p.key))),
        (Some(t), _) => vec![t.project_id],
        (None, Some(p)) => vec![p.id],
        (None, None) => visible_projects(db, a)?.into_iter().collect(),
    };
    let person = opt_str(args, "person")?.map(|p| member_ref(db, a, p)).transpose()?;
    let types: Vec<String> = str_list(args, "types")?.unwrap_or_default().iter().map(|t| norm(t)).filter(|t| !t.is_empty()).collect();
    if let Some(t) = types.iter().find(|t| !ACTIVITY_TYPES.contains(&t.as_str())) {
        return Err(fail(format!("Unknown activity type \"{t}\": use {}", ACTIVITY_TYPES.join(", "))));
    }
    let want = |kind: &str| types.is_empty() || types.iter().any(|t| t == kind);
    if projects.is_empty() { return Ok(json!({"since": since, "items": []})); }
    let scope = format!("t.project_id IN ({}) AND t.deleted_at IS NULL AND (?2 IS NULL OR t.id = ?2)", crate::db::id_list(projects.iter().copied()));
    let no_cycles = format!(" AND (u.kind <> 'event' OR t.project_id IN ({}) OR NOT (u.content LIKE 'added to cycle %' OR u.content LIKE 'removed from cycle %' OR u.content LIKE 'moved from cycle %'))",
        crate::db::id_list(crate::cycles::enabled_projects(db, a.group_id)?));
    let mut parts = Vec::new();
    if want("created") {
        parts.push(format!("SELECT 'created', t.id, t.created_by, '', t.created_at, 0 FROM tasks t WHERE {scope} AND t.created_at >= ?1 AND (?3 IS NULL OR t.created_by = ?3)"));
    }
    if want("change") || want("update") {
        let kinds = match (want("change"), want("update")) { (true, true) => "'event','note'", (true, false) => "'event'", _ => "'note'" };
        parts.push(format!("SELECT CASE u.kind WHEN 'event' THEN 'change' ELSE 'update' END, t.id, u.member_id, u.content, u.created_at, u.id
            FROM task_updates u JOIN tasks t ON t.id = u.task_id WHERE {scope} AND u.kind IN ({kinds}) AND u.created_at >= ?1 AND (?3 IS NULL OR u.member_id = ?3){no_cycles}"));
    }
    if want("comment") {
        let private = if crate::comments::is_employee(&a.role) { "" } else { " AND c.private = 0" };
        parts.push(format!("SELECT 'comment', t.id, c.member_id, c.content, c.created_at, c.id
            FROM comments c JOIN tasks t ON t.id = c.task_id WHERE {scope} AND c.created_at >= ?1 AND (?3 IS NULL OR c.member_id = ?3){private}"));
    }
    let sql = format!("SELECT * FROM ({}) ORDER BY 5 DESC, 6 DESC LIMIT ?4", parts.join(" UNION ALL "));
    let rows: Vec<(String, i64, Option<i64>, String, String, i64)> = db.prepare(&sql)?
        .query_map(params![since, task.as_ref().map(|t| t.id), person, (max + 1) as i64], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?, r.get(5)?)))?
        .collect::<rusqlite::Result<_>>()?;
    let truncated = rows.len() > max;
    let names = Names::load(db, a.group_id)?;
    let titles: HashMap<i64, String> = db.prepare(&format!("SELECT id, title FROM tasks WHERE id IN ({})", crate::db::id_list(rows.iter().map(|r| r.1))))?
        .query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?.collect::<rusqlite::Result<_>>()?;
    let items: Vec<Value> = rows.into_iter().take(max).map(|(kind, task_id, member, content, at, sub_id)| {
        let text = match kind.as_str() {
            "created" => None,
            "comment" => Some(shorten(markdown::to_markdown(&content), MAX_ACTIVITY_TEXT)),
            _ => Some(shorten(content, MAX_ACTIVITY_TEXT)),
        };
        compact(json!({
            "at": at, "type": kind, "who": names.member(member),
            "task": names.task_keys.get(&task_id), "title": titles.get(&task_id), "text": text,
            "comment_id": (kind == "comment").then_some(sub_id),
        }))
    }).collect();
    let mut out = json!({"since": since, "items": items});
    if truncated { out["truncated"] = json!(true); }
    Ok(out)
}

/// `relation` of link_tasks → the kind the app stores (`blocked_by` is turned around by the core).
fn relation_kind(word: &str) -> Result<&'static str, ApiError> {
    Ok(match norm(word).replace([' ', '-'], "_").as_str() {
        "blocks" | "blocking" => "blocks",
        "blocked_by" | "is_blocked_by" => "blocked_by",
        "relates_to" | "related_to" | "relates" | "related" => "relates_to",
        "duplicate_of" | "duplicate" | "duplicates" | "is_duplicate_of" => "duplicate_of",
        _ => return Err(fail(format!("relation \"{word}\" is not one of blocks, blocked_by, relates_to, duplicate_of"))),
    })
}

/// What a task is to the other one of a stored relation (`task_id` → `related_id`, `kind`), as
/// get_task shows it; `outgoing` = the task is the row's `task_id`.
fn relation_label(kind: &str, outgoing: bool) -> &'static str {
    match (kind, outgoing) {
        ("blocks", true) => "blocks", ("blocks", false) => "blocked by",
        ("duplicate_of", true) => "duplicate of", ("duplicate_of", false) => "duplicated by",
        _ => "relates to",
    }
}

/// `cycle` words that mean "no cycle".
fn no_cycle(reference: &str) -> bool { matches!(norm(reference).as_str(), "none" | "no cycle") }

/// An open (not completed) cycle of a project by id, name, `current` (today within its dates) or
/// `next` (the first that has not started yet).
fn cycle_ref(db: &Connection, project_id: i64, reference: &str) -> Result<i64, ApiError> {
    let today: String = db.query_row("SELECT date('now')", [], |r| r.get(0))?;
    let open: Vec<crate::cycles::Cycle> = crate::cycles::list_for_project(db, project_id)?.into_iter().filter(|c| c.completed_at.is_none()).collect();
    let r = norm(reference);
    let found = match r.as_str() {
        "current" => open.iter().find(|c| c.start_date <= today && today <= c.end_date),
        "next" | "upcoming" => open.iter().find(|c| c.start_date > today),
        _ => open.iter().find(|c| c.id.to_string() == r).or_else(|| open.iter().find(|c| norm(&c.name) == r)),
    };
    found.map(|c| c.id).ok_or_else(|| {
        let names: Vec<String> = open.iter().map(|c| format!("{} ({} – {})", c.name, c.start_date, c.end_date)).collect();
        fail(format!("No open cycle \"{reference}\" in this project. Open cycles: {}", if names.is_empty() { "none (create one with create_cycle)".into() } else { names.join(", ") }))
    })
}

fn list_cycles(db: &Connection, a: &TokenAuth, args: &Args) -> Result<Value, ApiError> {
    let project = project_ref(db, a, &req_ref(args, "project")?)?;
    require_cycles(db, project.id)?;
    let include_completed = opt_bool(args, "include_completed");
    let today: String = db.query_row("SELECT date('now')", [], |r| r.get(0))?;
    let estimates = crate::cycles::project_scale(db, project.id)? != "off";
    // cycle id → (open tasks, closed tasks, points, points done)
    let counts: HashMap<i64, (i64, i64, i64, i64)> = db.prepare(
        "SELECT cycle_id, SUM(status NOT IN ('done','cancelled')), SUM(status IN ('done','cancelled')),
                COALESCE(SUM(estimate), 0), COALESCE(SUM(CASE WHEN status IN ('done','cancelled') THEN estimate END), 0)
         FROM tasks WHERE project_id = ? AND cycle_id IS NOT NULL AND deleted_at IS NULL GROUP BY cycle_id")?
        .query_map([project.id], |r| Ok((r.get(0)?, (r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?))))?.collect::<rusqlite::Result<_>>()?;
    let cycles: Vec<Value> = crate::cycles::list_for_project(db, project.id)?.into_iter()
        .filter(|c| include_completed || c.completed_at.is_none())
        .map(|c| {
            let status = if c.completed_at.is_some() { "completed" } else if c.start_date > today { "upcoming" } else if c.end_date < today { "ended" } else { "current" };
            let (open, done, points, points_done) = counts.get(&c.id).copied().unwrap_or_default();
            let mut v = json!({"id": c.id, "name": c.name, "start_date": c.start_date, "end_date": c.end_date, "status": status, "open_tasks": open, "closed_tasks": done});
            if estimates { v["points"] = json!(points); v["points_done"] = json!(points_done); }
            if let Some(at) = &c.completed_at { v["completed_at"] = json!(at); }
            v
        }).collect();
    Ok(json!({"project": project.key, "today": today, "cycles": cycles}))
}

impl Ctx {
    async fn list_inbox(&self, args: Args) -> Result<Value, ApiError> {
        let snoozed = opt_bool(&args, "snoozed");
        // Snoozed rows are mostly read already: list them all unless a filter is given.
        let filter = opt_str(&args, "filter")?.map(norm).unwrap_or_else(|| (if snoozed { "all" } else { "unread" }).into());
        if !INBOX_FILTERS.contains(&filter.as_str()) { return Err(fail(format!("filter must be one of: {}", INBOX_FILTERS.join(", ")))); }
        let archived = if opt_bool(&args, "include_archived") { "all" } else { "0" };
        let max = limit(&args, "limit", DEFAULT_LIMIT, MAX_LIMIT);
        let (a, st) = (self.auth.clone(), self.state.clone());
        // Writes: reading the inbox creates due-date reminders, like in the app.
        self.state.write(move |db| {
            let visible = visible_projects(db, &a)?;
            let notes = token_notes(db, &a)?;
            let (rows, unread) = crate::inbox::list_as(&st, db, a.member_id, a.group_id, &visible, &notes, Some(&filter), Some(archived), snoozed, max)?;
            let names = member_names(db, a.group_id)?;
            let notifications: Vec<Value> = rows.iter().map(|n| compact(json!({
                "id": n.id, "kind": n.kind, "source": Some(&n.source).filter(|s| !s.is_empty()),
                // A task (key) or a note comment (note id; open it with get_note, `comment_id` = its comment).
                "task": n.task.as_ref().map(|t| format!("{}-{}", t.identifier, t.seq)), "note": n.note_id,
                "title": n.task.as_ref().map(|t| &t.title).or(n.note.as_ref().map(|x| &x.title)),
                "from": n.actor_id.map(|id| member_label(&names, id)),
                "text": Some(&n.snippet).filter(|s| !s.is_empty()), "comment_id": n.comment_id,
                "at": n.created_at, "read": n.read_at.is_some(), "archived": n.archived_at.is_some().then_some(true), "snoozed_until": n.snoozed_until,
            }))).collect();
            Ok(json!({"unread": unread, "notifications": notifications}))
        }).await
    }

    async fn mark_read(&self, args: Args) -> Result<Value, ApiError> {
        let ids = id_list(&args, "ids")?;
        let (all, unread, archive) = (opt_bool(&args, "all"), opt_bool(&args, "unread"), opt_bool(&args, "archive"));
        match (&ids, all) {
            (Some(_), true) => return Err(fail("Give either `ids` or `all`, not both")),
            (None, false) => return Err(fail("Give the notification `ids` (from list_inbox) or `all: true`")),
            _ => {}
        }
        if archive && unread { return Err(fail("`archive` and `unread` can't be combined")); }
        if archive && all { return Err(fail("Archive by `ids` only")); }
        use crate::inbox::Change;
        let change = if archive { Change::Archive } else if unread { Change::Unread } else { Change::Read };
        let (a, st) = (self.auth.clone(), self.state.clone());
        self.state.write_tx(move |db| {
            let visible = visible_projects(db, &a)?;
            let notes = token_notes(db, &a)?;
            let (matched, unread) = crate::inbox::update_as(&st, db, a.member_id, a.group_id, &visible, &notes, Some(&visible), ids.as_deref(), change)?;
            Ok(json!({"matched": matched, "unread": unread}))
        }).await
    }

    async fn link_tasks(&self, args: Args) -> Result<Value, ApiError> {
        let kind = relation_kind(opt_str(&args, "relation")?.ok_or_else(|| fail("`relation` is required"))?)?;
        let a = self.auth.clone();
        let a2 = a.clone();
        let (task, other, keys) = self.state.read(move |db| {
            let task = task_ref(db, &a2, &req_ref(&args, "task")?)?;
            let other = task_ref(db, &a2, &req_ref(&args, "other")?)?;
            require_writable(db, &a2, task.project_id)?;
            let keys = (task_key(db, &task)?, task_key(db, &other)?);
            Ok((task, other, keys))
        }).await?;
        let input = crate::states::RelationInput { related_id: other.id, kind: kind.to_string() };
        crate::states::create_relation_as(&self.state, a.member_id, a.group_id, a.role.clone(), task.id, input).await?;
        let label = if kind == "blocked_by" { relation_label("blocks", false) } else { relation_label(kind, true) };
        Ok(json!({"task": keys.0, "relation": label, "other": keys.1}))
    }

    async fn unlink_tasks(&self, args: Args) -> Result<Value, ApiError> {
        let a = self.auth.clone();
        let a2 = a.clone();
        let (relation_id, label, keys) = self.state.read(move |db| {
            let task = task_ref(db, &a2, &req_ref(&args, "task")?)?;
            let other = task_ref(db, &a2, &req_ref(&args, "other")?)?;
            let keys = (task_key(db, &task)?, task_key(db, &other)?);
            let found: Option<(i64, String, i64)> = db.query_row(
                "SELECT id, kind, task_id FROM task_relations WHERE (task_id = ?1 AND related_id = ?2) OR (task_id = ?2 AND related_id = ?1)",
                params![task.id, other.id], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?))).optional()?;
            let (id, kind, source) = found.ok_or_else(|| fail(format!("{} and {} are not linked", keys.0, keys.1)))?;
            Ok((id, relation_label(&kind, source == task.id), keys))
        }).await?;
        crate::states::delete_relation_as(&self.state, a.member_id, a.group_id, a.role.clone(), relation_id).await?;
        Ok(json!({"unlinked": {"task": keys.0, "relation": label, "other": keys.1}}))
    }

    async fn create_cycle(&self, args: Args) -> Result<Value, ApiError> {
        let a = self.auth.clone();
        let required = |key: &str| opt_str(&args, key).and_then(|v| v.map(str::to_string).ok_or_else(|| fail(format!("`{key}` is required"))));
        let input = crate::cycles::CycleInput { name: required("name")?, start_date: required("start_date")?, end_date: required("end_date")? };
        let a2 = a.clone();
        let project = self.state.read(move |db| {
            let project = project_ref(db, &a2, &req_ref(&args, "project")?)?;
            require_writable(db, &a2, project.id)?;
            require_cycles(db, project.id)?;
            Ok(project)
        }).await?;
        let cycle = crate::cycles::create_as(&self.state, a.member_id, a.group_id, a.role.clone(), project.id, input).await?;
        Ok(json!({"id": cycle.id, "project": project.key, "name": cycle.name, "start_date": cycle.start_date, "end_date": cycle.end_date}))
    }

    async fn add_note_comment(&self, args: Args) -> Result<Value, ApiError> {
        let a = self.auth.clone();
        let id = note_id_arg(&args)?;
        let body = opt_str(&args, "text")?.ok_or_else(|| fail("`text` is required"))?.to_string();
        let quote = opt_str(&args, "quote")?.map(str::to_string);
        let parent_id = match args.get("reply_to") {
            None | Some(Value::Null) => None,
            Some(v) => Some(v.as_i64().ok_or_else(|| fail("`reply_to` must be a comment id (number)"))?),
        };
        let a2 = a.clone();
        self.state.read(move |db| {
            scoped_note(db, &a2, id)?;
            // A comment of another note reads as missing, like an unknown id.
            if let Some(pid) = parent_id { if crate::note_comments::note_of(db, pid)? != Some(id) { return Err(fail(format!("Note comment {pid} not found on note {id}"))); } }
            Ok(())
        }).await?;
        let input = crate::note_comments::CreateInput { anchor: None, quote, body, parent_id };
        let comment = crate::note_comments::create_as(&self.state, a.member_id, a.group_id, a.role.clone(), id, input).await?;
        Ok(compact(json!({"id": comment.id, "note": id, "reply_to": comment.parent_id, "created_at": comment.created_at})))
    }

    async fn resolve_note_comment(&self, args: Args) -> Result<Value, ApiError> {
        let a = self.auth.clone();
        let id: i64 = req_ref(&args, "comment")?.trim_start_matches('#').parse().map_err(|_| fail("`comment` must be a comment id (number)"))?;
        let resolved = match args.get("resolved") {
            None | Some(Value::Null) => true,
            Some(Value::Bool(b)) => *b,
            Some(_) => return Err(fail("`resolved` must be true or false")),
        };
        let a2 = a.clone();
        let not_found = move || fail(format!("Note comment {id} not found"));
        let note_id = self.state.read(move |db| {
            let note_id = crate::note_comments::note_of(db, id)?.ok_or_else(not_found)?;
            scoped_note(db, &a2, note_id).map_err(|_| not_found())?;
            Ok(note_id)
        }).await?;
        let input = crate::note_comments::PatchInput { body: None, resolved: Some(resolved) };
        let comment = crate::note_comments::patch_as(&self.state, a.member_id, a.group_id, a.role.clone(), id, input).await?;
        Ok(json!({"id": comment.id, "note": note_id, "resolved": comment.resolved_at.is_some()}))
    }
}

/// Appends Markdown blocks to stored rich text (legacy plain text is converted first).
fn append_blocks(stored: &str, md: &str) -> String {
    let base = if stored.trim().is_empty() { String::new() } else if serde_json::from_str::<Value>(stored).is_ok_and(|v| v.is_object()) { stored.to_string() } else { crate::transfer::text_to_doc(stored) };
    let mut doc: Value = serde_json::from_str(&base).unwrap_or_else(|_| json!({"type": "doc", "content": []}));
    let mut content = doc.get("content").and_then(Value::as_array).cloned().unwrap_or_default();
    // Drop a single trailing empty paragraph (a fresh editor document).
    if content.last().is_some_and(|b| b.get("type").and_then(Value::as_str) == Some("paragraph") && b.get("content").is_none()) { content.pop(); }
    content.extend(markdown::to_blocks(md, true));
    doc["content"] = Value::Array(content);
    doc.to_string()
}
