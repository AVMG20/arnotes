# Folio API contract

All routes are under `/api`, JSON in/out, cookie session (`folio_session`). Every workspace
resource is scoped to the session's **active group** (workspace). Errors: `{ "error": "message" }`.

**Request rules (security, enforced by middleware in `server/src/security.rs`):**
- Every `POST/PUT/PATCH/DELETE` must send `Content-Type: application/json` (even without a body),
  else `415`. Only `POST /tasks/{id}/attachments` accepts `multipart/form-data`.
- State-changing requests and the `/ws` upgrade must come from our own origin: `Origin` host must
  equal the request `Host` (or `X-Forwarded-Host` behind a trusted proxy) or be listed in
  `FOLIO_ORIGIN`; `Origin: null` and `Sec-Fetch-Site: cross-site|same-site` without Origin are
  rejected with `403 {"error":"Cross-origin request blocked"}`. Clients without Origin (curl) pass.
- JSON bodies are capped at 1 MB (`413`); attachments have their own limit.
- Rate limits answer `429 {"error":"Too many attempts. Try again in N seconds."}`.
- Validation (`400`): names 1–100 chars, task title ≤ 500, description ≤ 200k chars, comments/notes
  ≤ 64 KB, label names ≤ 50, colors must be `#rrggbb`, project icons are slugs `[a-z0-9-]{1,40}`,
  dates must be real `YYYY-MM-DD`, positions finite, ≤ 100 options per select field,
  `url` field values must start with `http://`, `https://` or `mailto:`, passwords 8–256 chars.
- API responses are `Cache-Control: no-store`.

Roles are per group (`group_members.role`): `Admin`, `Member` (both "employees") and
`Client` (read-only, may comment). Admin additionally manages members, invites and labels.

### Project access (`project_members`, `server/src/access.rs`)
Projects are **not** visible to the whole workspace — access has to be granted per project.
- Project roles: `admin` (project settings, custom properties, project access + everything below),
  `editor` (create/edit/delete tasks, status notes, private descriptions), `viewer` (read + comment).
- Workspace `Admin`s implicitly have `admin` on every project of the group (no row needed).
- Everyone else sees **only** projects they have a `project_members` row for. A workspace `Client` is
  always `viewer` (enforced server-side: granting a Client `editor`/`admin` → `400 "Clients can only be viewers"`;
  demoting a member to Client clamps their rows to viewer).
- Creating a project: workspace Admin/Member (not Client); the creator becomes project `admin`, the lead
  (if set, on create or update) gets `admin` (Client leads: viewer) unless they already have a row.
- No access → `404 Not found` (project existence is not leaked); access but role too low → `403`
  (`"You have view-only access to this project"` / `"Only project admins can do this"`).
- Per endpoint: reads (activity, attachments) = viewer+; comments = viewer+; task create/patch/delete
  and `updates` = editor+ (moving a task needs editor on both projects); private description = editor+
  and never Clients; field create/update/delete and project update/delete = project admin; deleting a
  comment = author or project admin.
- New assignees / `person` field values must have access to the task's project (viewer is enough) →
  otherwise `400 "That person has no access to this project"`. Existing assignments are kept when
  someone loses access. Leaving the workspace removes all of the member's project rows.
- Upgrade migration (once, when `project_members` did not exist): every existing project gets all
  group employees as `editor`, Clients as `viewer`, the lead as `admin`.

## Types

```ts
type Status = 'backlog' | 'todo' | 'in_progress' | 'in_review' | 'done' | 'cancelled'
type Priority = 'urgent' | 'high' | 'medium' | 'low' | 'none'
type FieldKind = 'text' | 'number' | 'select' | 'multi_select' | 'date' | 'checkbox' | 'url' | 'person'

interface Member {
  id: number; name: string; email: string; color: string; role: 'Admin' | 'Member' | 'Client' // role = group role
  status: 'active' | 'away' | 'busy'; status_text: string   // ≤ 80 chars, '' = none
  status_until: string | null                               // UTC "YYYY-MM-DD HH:MM:SS"; server resets status when passed (checked every minute)
}
type NotificationKind = 'assigned' | 'mentioned' | 'commented' | 'status_changed' | 'due_soon'
interface Notification {
  id: number; kind: NotificationKind; source: '' | 'comment' | 'description'   // where a mention happened
  task_id: number; project_id: number; actor_id: number | null; comment_id: number | null
  snippet: string            // plain text (mentions as "@Name"), ≤160 chars; status_changed: "To do → Done"; due_soon: due date
  created_at: string; read_at: string | null; archived_at: string | null
  task: { id: number; project_id: number; seq: number; title: string; status: Status; priority: Priority; identifier: string }
}
interface Group { id: number; name: string; role: string }
interface Project {
  id: number; name: string; description: string; color: string; icon: string
  identifier: string          // 2–5 uppercase letters/digits, unique per group, e.g. "WEB"
  lead_id: number | null
  created_at: string
}
interface Label { id: number; name: string; color: string }                // group level
interface FieldOption { id: string; label: string; color: string }
interface Field {                                                          // project level custom property
  id: number; project_id: number; name: string; kind: FieldKind
  options: FieldOption[]      // only meaningful for select / multi_select
  position: number
}
type FieldValue = string | number | boolean | string[] | null
// text/url/date(YYYY-MM-DD)/select(option id) -> string; number -> number; checkbox -> boolean;
// multi_select -> string[] of option ids; person -> member id as number
interface Task {
  id: number; project_id: number
  seq: number                 // per-project sequence -> displayed as `${identifier}-${seq}`
  parent_id: number | null    // subtasks; parent must be in same project; depth 1 is enough
  title: string; description: string   // description is TipTap JSON string or ''
  status: Status; priority: Priority
  assignee_id: number | null
  start_date: string | null; due_date: string | null   // YYYY-MM-DD
  position: number            // float, ordering inside a status column / list
  label_ids: number[]
  fields: Record<string, FieldValue>   // key = field id as string; missing = empty
  created_by: number | null
  created_at: string; updated_at: string; completed_at: string | null
  attachments: number         // attachment count
  state_id: number | null     // workflow state (see "Workflow states"); `status` = legacy status of its category
}
type StateCategory = 'backlog' | 'unstarted' | 'started' | 'review' | 'completed' | 'cancelled'
interface ProjectState { id: number; project_id: number; name: string; color: string; category: StateCategory; position: number }
interface TaskRelation { id: number; task_id: number; related_id: number; kind: 'blocks' | 'relates_to' | 'duplicate_of'; created_by: number | null; created_at: string }
interface Attachment { id: number; task_id: number; member_id: number | null; filename: string; mime: string; size: number; created_at: string }
interface ActivityItem { id: number; task_id: number; member_id: number | null; content: string; kind: 'comment' | 'note' | 'event'; created_at: string }
type ProjectRole = 'admin' | 'editor' | 'viewer'
interface ProjectMember { project_id: number; member_id: number; role: ProjectRole }   // Client rows always report 'viewer'
```

## Auth & workspaces (groups)

- `GET /auth/config` → `{signup_enabled: boolean, demo: boolean}` (public; `signup_enabled` is
  `false` when `FOLIO_ALLOW_SIGNUP=0`; `demo` is `true` when `FOLIO_DEMO=1` — the frontend uses it
  to show the "preview the demo" links on the sign-in screen).
- `POST /auth/register {name,email,password, invite?}` → `{member}` (+cookie). New users have no group yet.
  `invite` = invite token (`{id}.{secret}` from the `/invite/{token}` link). Required when sign-up is
  disabled (`403 "Sign-up is invite only"` / `"This invite link is invalid or expired"` / `"This invite
  is for another email"`); it is only validated here — the client still calls
  `POST /invites/{token}/accept` afterwards to join. Email is trimmed + lowercased. `409` if taken.
  Rate limited per client IP (5 burst, then 1 per 5 min).
- `POST /auth/login {email,password}` → `{member}` (+cookie); wrong email or password →
  `401 "Invalid email or password"` (same timing for unknown emails). Rate limited per IP (30 burst,
  1 per 3 s) and per email (10 burst, 1 per minute; reset on success) → `429`.
  `GET /auth/me` → `{member|null}`. `POST /auth/logout` → 204, deletes the session server-side.
- Session cookie: `folio_session`, `HttpOnly; SameSite=Lax; Path=/; Max-Age=2592000` (+`Secure` over
  HTTPS). Server-side sessions (`sessions` table): 7-day idle timeout (sliding), 30-day absolute
  lifetime, survive restarts; the active group is stored per session.
- `GET /groups` → `{groups: Group[], active_group_id: number|null}`
- `POST /groups {name}` → `Group` (caller becomes Admin, becomes active)
- `POST /groups/{id}/activate` → `{active_group_id}`
- `PUT /groups/{id} {name}` (Admin) → `Group`
- `POST /groups/{id}/invites {email?}` (Admin) → `{token, email, expires_at, invite_url}`
- `GET /invites/{token}` → `{group_name, email, expires_at}` (public, rate limited per IP); `POST /invites/{token}/accept` → `{group, active_group_id}`.
  Accepting a group you already belong to just activates it and does **not** consume the invite
  (the returned `group.role` is your real role). Invites are single-use; max 200 open invites per group.

## Workspace snapshot

`GET /workspace` → `{ group: Group, projects: Project[], members: Member[], tasks: Task[], labels: Label[], fields: Field[], project_members: ProjectMember[], saved_views: SavedView[], states: ProjectState[], relations: TaskRelation[] }`
(`states` = workflow states of accessible projects, ordered by project, position; `relations` = task relations whose two tasks are both visible.)
(`saved_views` = my own views + shared ones, in accessible projects; see "Saved views".)
Returns 409 `{error:"No workspace"}` when the user has no active group (frontend shows onboarding).
`projects`, `tasks`, `fields` and `project_members` only cover projects the caller can access;
`members` is the whole workspace (pickers, mentions). `project_members` lists explicit rows only —
workspace Admins without a row still have access.

## Projects
- `POST /projects {name, description, color, icon, identifier?, lead_id?}` (Admin/Member) → Project (identifier auto-derived from name if omitted; caller becomes project admin)
- `PUT /projects/{id} {name, description, color, icon, identifier?, lead_id?}` (project admin) → Project
- `DELETE /projects/{id}` (project admin) → 204

## Project access (project admin or workspace Admin)
- `POST /projects/{id}/members {member_id, role}` → ProjectMember (upsert; member must be in the workspace)
- `PUT /projects/{id}/members/{member_id} {role}` → ProjectMember (404 if the member has no row)
- `DELETE /projects/{id}/members/{member_id}` → 204 (task assignments are kept)
- Removing/demoting the last project `admin` is refused (`400 "A project needs at least one admin"`)
  unless another workspace Admin exists (they keep implicit admin access).
- Each change emits `project_access_changed {project_id, member_id}`.

## Custom properties (fields) — project admin
- `POST /projects/{id}/fields {name, kind, options?: FieldOption[]}` → Field (option ids: client may send, server fills missing ones)
- `PUT /fields/{id} {name, options?, position?}` → Field (kind is immutable)
- `DELETE /fields/{id}` → 204 (removes values)

## Labels (Admin/Member)
- `POST /labels {name,color}` → Label; `PUT /labels/{id} {name,color}` → Label; `DELETE /labels/{id}` → 204

## Tasks
- `POST /tasks` body: `{project_id, title, description?, status?, priority?, assignee_id?, start_date?, due_date?, parent_id?, label_ids?, fields?, position?}` → Task.
  Defaults: status `todo`, priority `none`, position = max in column + 1024.
- `PATCH /tasks/{id}` body: any subset of `title, description, status, priority, assignee_id, start_date, due_date, position, project_id, parent_id, label_ids` (replace set), `fields` (merge map; `null` value clears). Explicit `null` clears nullable fields. → Task.
  Status change to `done`/`cancelled` sets completed_at; away from it clears. Every meaningful change writes a `kind:'event'` activity row like "changed status from To do to In progress".
- `POST /tasks/{id}/duplicate`, moving with `project_id`, templates, export/import: see "Move, duplicate, templates, import / export" below.
- `DELETE /tasks/{id}` → 204 — **soft delete**: the task and its live sub-tasks move to the project trash (see "Trash"); emits one `task_deleted` per task + `trash_changed`.
- `GET /tasks/{id}/activity` → `{ updates: ActivityItem[] /* note + event, chronological */, comments: ActivityItem[] }`
- `POST /tasks/{id}/comments {content, parent_id?}` (project viewer+) → Comment / `POST /tasks/{id}/updates {content}` (project editor+) → ActivityItem
- `PATCH /comments/{id} {content}` (author only) → Comment; `DELETE /comments/{id}` → 204 (author, project admin or workspace Admin; replies go with it)
- `POST /comments/{id}/reactions {emoji}` → Comment (toggle). See "Comments, watchers, trash, saved views" below.
- `GET|PUT /tasks/{id}/private-description {content}` (project editor+, never Clients)
- Task create/patch/delete need project `editor`+ (see "Project access").

## Attachments
Anyone who can see the task (project viewer+, incl. Clients) may list, download and upload.
Delete: the uploader, project editor/admin, or workspace Admin.
- `GET /tasks/{id}/attachments` → `Attachment[]` (oldest first). Response header
  `X-Max-Upload-Bytes` = per-file limit (`FOLIO_MAX_UPLOAD_MB`, default 25).
- `POST /tasks/{id}/attachments` `multipart/form-data`, one or more file parts (any field name; non-file
  parts ignored; max 20 files) → `Attachment[]`. Streamed to disk; all-or-nothing per request. A file over
  the limit → `413`; the whole request body is capped at limit + 1 MB. Filenames are sanitised (path
  and control/bidi chars stripped, ≤ 200 chars). `mime` comes from the extension; png/jpeg/gif/webp must
  also match their magic bytes or they are stored as `application/octet-stream`. Writes an `event`
  activity row ("attached x.pdf").
- `GET /attachments/{id}[?download=1]` → file bytes. png/jpeg/gif/webp are served `inline` with their
  type (unless `download=1`); everything else as `application/octet-stream` + `Content-Disposition:
  attachment`. Always `X-Content-Type-Options: nosniff`, `Content-Security-Policy: sandbox…`,
  `Cache-Control: private, max-age=3600`.
- `DELETE /attachments/{id}` → 204 (event row "removed attachment x.pdf"). Files of deleted
  attachments/tasks/projects are removed from disk (immediately, or by a 30 s sweeper for cascades).

## Members
- `POST /members {name,email,color,role,password}` (Admin) → Member
- `PUT /members/{id} {role}` (Admin) → Member. Demoting the group's last Admin (incl. yourself) →
  `400 "A workspace needs at least one Admin"`.
- `DELETE /members/{id}` (Admin) → 204 (removes from group; takes effect on the member's next request —
  their session stays but no longer resolves the group)

## Profile (signed-in member, `server/src/profile.rs`)
- `GET /me` → Member (role = role in the active workspace)
- `PUT /me {name?, color?, status?, status_text?, status_until?}` → Member. Partial; `status_until: null`
  = never clears, otherwise any ISO-8601 datetime (e.g. `new Date().toISOString()`), stored as UTC.
  Emits `member_changed` to every workspace of the member.
- `PUT /me/password {current, new}` → 204. `400 "Current password is incorrect"`; new ≥ 8 chars. Signs
  the member out of every other session (current one stays).

## Inbox (notifications, `server/src/inbox.rs`)
Per member **and** per workspace. Created by the task/comment handlers; never for the actor themselves;
only for recipients with access to the task's project; one per recipient per operation (strongest wins:
mentioned > assigned > status_changed > commented):
- `mentioned` — new mention node in a comment, or a mention *added* to a task description (diffed
  against the previous description). Mentions are TipTap nodes `{"type":"mention","attrs":{"id":"<member id>","label":"<name>"}}`.
- `assigned` — task created with / changed to you as assignee.
- `commented` — comment on a task you **watch** (watchers.rs: creator, assignee, commenters, mentioned people and explicit followers are subscribed; creator/assignee count unless they unsubscribed), or a reply to your comment (always).
- `status_changed` — status change of a task you watch (same rule).
- Editing a comment notifies only mentions added by the edit.
- `due_soon` — generated lazily on inbox reads for your open tasks due today/tomorrow (once per due date).
`commented`/`status_changed` collapse into your existing unread, unarchived one for the same task.
Deleting a comment deletes its notifications; deleting a task cascades.
Reads re-check access against the task's *current* project (losing access hides notifications).

- `GET /inbox?filter=all|unread|mentions|assigned&archived=0|1|all` → `{notifications: Notification[], unread: number}` (newest first, max 300)
- `GET /inbox/count` → `{unread}` (unread + unarchived, accessible only)
- `POST /inbox/read {ids?: number[], all?: true, unread?: true}` → `{unread}` (`unread:true` marks unread)
- `POST /inbox/archive {ids}` → `{unread}` (also marks read) · `POST /inbox/unarchive {ids}` → `{unread}`

## Realtime
`GET /ws` websocket, only events of the socket's active group.
Personal events carry `target_member_id` and are only delivered to that member's sockets: `notification`
`{type:'notification', group_id, target_member_id, member_id, notification_id?, kind?, task_id?, project_id?, actor_id, read_sync?}`
(`read_sync:true` = read/archive state changed in another tab; just refetch). Every mutation emits
`{type, group_id, ...}` with type in: `task_changed, task_deleted, project_changed, project_deleted,
member_changed, field_changed, label_changed, group_changed, comment, task_update, private_description_changed,
attachments_changed, project_access_changed, watchers_changed, trash_changed, view_changed, state_changed, relation_changed, template_changed, tasks_imported` (`attachments_changed` carries `task_id`, `project_id`;
`project_access_changed` carries `project_id`, `member_id`).
Each event carries `actor_id` (member id who caused it).
Project ACL on the socket: events with a `project_id` are only delivered to members who can access that
project (`access::member_has_project_access`, cached per socket and dropped on
`project_changed/project_deleted/member_changed/project_access_changed`). `project_deleted` and
`project_access_changed` are group-wide so a member who just lost access still learns about it (ids only).
Live `draft` relays require project editor+.

### Websocket protocol (`server/src/realtime.rs`, client `src/stores/realtime.ts`)
Auth = session cookie at upgrade (+ Origin check). The server re-checks the session and group
membership every 30 s, before relaying if the last check is > 5 s old, and immediately on
`member_changed/group_changed/project_*` events; it closes with **4401** (session ended) or **4403**
(no longer in the workspace). Idle sockets (no message for 90 s) are closed (1001); clients ping every 25 s.

Server → client, besides the persisted mutation events above:
- `{type:"hello", group_id, member_id}` — first frame.
- `{type:"presence_state", group_id, online:[{member_id, task_id|null, project_id|null}]}` — sent to a new
  socket immediately and to the whole group whenever it changes (connect / disconnect / presence).
  One entry per member (their most recently updated socket; several sockets per member are fine).
  task/project ids the recipient cannot access are nulled.
- `task_changed` includes the full serialized `task` (clients replace it without refetching);
  `task_deleted` carries `task_id`; `comment` carries `comment` (or `comment_id` + `deleted:true`);
  `task_update` carries `update`.
- `{type:"typing", group_id, actor_id, task_id, project_id, target:"comment", active}` — `active:false` = stopped.
- `{type:"draft", group_id, actor_id, task_id, project_id, field:"description"|"title", content}` — live,
  unsaved content (description = TipTap JSON string). Clients expire it ~5 s after the last one, or
  when a `task_changed` from the same actor saves the same value.
- `{type:"pong"}`; `{type:"resync", group_id}` — the socket lagged and missed events: refetch the snapshot.

Client → server (ephemeral, never persisted; JSON text frames):
- `{type:"presence", task_id?: number|null, project_id?: number|null}` — what I am looking at.
- `{type:"typing", task_id, target:"comment", active?: boolean}` — throttled by the client to one per 2 s.
- `{type:"draft", task_id, field:"description"|"title", content}` — throttled to one per 250 ms (trailing).
- `{type:"ping"}` → `pong`.

Rules: frames > 272 KB are rejected by the websocket layer; presence/typing/ping > 4 KB, title drafts
> 2 KB and description drafts > 256 KB are ignored, as is anything unparsable or unknown. Rate limit:
token bucket of 30 messages/s per socket (excess dropped; > 300 consecutive drops closes with 1008).
`task_id`/`project_id` must belong to the socket's group and be accessible to the member; drafts need
project editor+ (Clients never). Relayed events are stamped with `actor_id` + `group_id`, delivered only
inside the group (and the project ACL), and never echoed to the sending socket.

## Workflow states (`server/src/states.rs`) — project admin
Each project has an ordered list of states (Plane "States"). `category` drives semantics and the icon:
backlog | unstarted | started | review | completed | cancelled (completed/cancelled = closed). Every
task has `state_id`; `Task.status` is kept equal to the legacy status of the state's category
(backlog→backlog, unstarted→todo, started→in_progress, review→in_review, completed→done,
cancelled→cancelled), so `status`-based logic (closed, completed_at, due_soon, filters) keeps working.
- New projects get 6 default states (Backlog, Todo, In Progress, In Review, Done, Cancelled) via a DB trigger.
- `POST /tasks` / `PATCH /tasks/{id}` accept `state_id` (must belong to the task's (new) project; wins
  over `status`). A bare `status` maps to the project's first state of that category (fallback: first
  state of the same open/closed class, then the first state). Moving a task to another project maps its
  state by category. Status events/notifications use state names ("changed status from QA to Done").
- `POST /projects/{id}/states {name (1–50), color?, category, position?}` → ProjectState (max 50 per
  project; default position = after the last state of the same category).
- `PUT /states/{id} {name?, color?, category?, position?}` → ProjectState. A category change re-derives
  `status`/`completed_at` of the state's tasks.
- `DELETE /states/{id}?move_to={stateId}` → 204. `move_to` (another state of the same project) is
  required when tasks use the state (`400 "Choose a state to move its N tasks to"`); moved tasks get an
  activity event. A project must keep ≥ 1 state, ≥ 1 open and ≥ 1 completed state (`400`).
- Each change emits `state_changed {project_id, state_id, deleted}` (clients refetch).
- Migration (idempotent, every start): seeds projects without states, points tasks without a valid state
  at the first state of their status' category, and installs triggers so legacy code paths that insert
  tasks or update only `status` keep `state_id` consistent.

## Task relations (`server/src/states.rs`)
One row per task pair (either direction): `blocks` (A blocks B = B is blocked by A), `relates_to`, `duplicate_of`.
- `POST /tasks/{id}/relations {related_id, kind}` → TaskRelation. kind: `blocks | blocked_by | relates_to |
  duplicate_of` (`blocked_by` is stored as the inverse `blocks`). Editor on this task's project, viewer+
  on the related task's project (same workspace). `409 "These tasks are already linked"` when the pair has
  any relation; self-relations `400`; max 200 per task.
- `DELETE /relations/{id}` → 204 (viewer+ on both tasks, editor on at least one).
- Both tasks get an activity event ("added blocking WEB-3" / "added blocked by WEB-1"); emits
  `relation_changed {project_id, task_id, relation_id, related_ids:[a,b], deleted}` once per involved project.
- Deleting a task cascades its relations. The UI warns (toast) when a task with open blockers is completed.

## Move, duplicate, templates, import / export (`server/src/transfer.rs`, `templates.rs`)

```ts
interface TemplateSubtask { title: string; description: string; priority: Priority; status: Status }
interface TemplatePayload {                      // what a task made from the template starts with
  title: string; description: string             // description = TipTap JSON string or ''
  priority: Priority; status: Status             // status → the project's first state of that category
  assignee_id: number | null; label_ids: number[]
  fields: Record<string, FieldValue>             // by field id, like Task.fields
  due_in_days: number | null                     // due date = creation day + N (0–3650)
  subtasks: TemplateSubtask[]                    // flat list, ≤ 50
}
interface TaskTemplate { id: number; project_id: number; name: string; payload: TemplatePayload; created_by: number | null; created_at: string }
interface ImportMapping {                        // column indexes (0-based) of the CSV header row
  title?: number; description?: number; status?: number; priority?: number; assignee?: number
  start_date?: number; due_date?: number; labels?: number; fields?: Record<string, number>   // property id → column
}
interface ImportReport {
  columns: string[]; sample: string[][]; suggested: ImportMapping   // parse result (first 5 rows, mapping guessed from headers)
  total: number; created: number; skipped: number; labels_created: number; dry_run: boolean
  errors: { row: number; message: string }[]     // first 200 rejected rows; row 1 = header, first data row = 2
}
```

**Move** — `PATCH /tasks/{id} {project_id}` (already documented under Tasks) needs editor on the task's project **and** on
the destination (`404` if you can't see it, `403` if you can only view it). What travels with the task:
- workflow state → the destination's first state of the **same category** (`Testing`(started) → `In Progress`), `status`
  re-derived, `completed_at` kept; a new `seq` (`WEB-4` → `API-9`); the task keeps `position`;
- labels (workspace-wide) and attachments stay; a moved sub-task is detached from its parent (a parent shares its project);
- custom-field values follow when the destination has a property with the **same name (case-insensitive) and kind**;
  select / multi-select options are matched by label, person values need access to the destination; everything else is dropped;
- the task's **sub-tasks (all levels, trashed ones too) move with it**: same rules, fresh `seq`, one `moved to X` event each,
  `task_changed` per live sub-task. Assignees are kept.

**Duplicate** — `POST /tasks/{id}/duplicate {project_id?, include_subtasks?}` (viewer+ on the source, editor+ on the target
project) → `{task: Task, subtasks: Task[]}`. `project_id` defaults to the task's project (title becomes `"… (copy)"`, a
sub-task stays under its parent); another project keeps the title and drops the parent. `include_subtasks` defaults to `true`
(live sub-tasks, all levels, max 500 → `400`). Copied: description, priority, dates, labels, custom fields (mapped as for a
move), state (same state in the same project, else by category), assignee (only if they can see the target project). **Not**
copied: comments, attachments, relations, watchers, private notes, activity. The copy gets `duplicated from WEB-3`,
`created_by` = caller, is placed at the end of its column, and is announced like a normal create (`task_changed` per task,
inbox assigned/mention notifications).

**Templates** (`task_templates(id, project_id, name, payload JSON, created_by, created_at, updated_at)`, ≤ 100 per project)
- `GET /projects/{id}/templates` (editor+) → `TaskTemplate[]` by name. Viewers/Clients: `403`.
- `POST /projects/{id}/templates {name (1–80), task_id?, include_subtasks?, payload?}` (editor+) → `TaskTemplate`. With `task_id`
  (a task of this project) the payload is built from it ("Save as template"): closed statuses reset to `todo`, no dates,
  direct live sub-tasks (≤ 50) if `include_subtasks` (default true). Otherwise `payload` (missing keys default; validated:
  priority/status, label ids in the workspace, property values valid for the project, assignee with access → `400`).
- `PUT /templates/{id} {name?, payload?}` and `DELETE /templates/{id}` → creator (still editor+) or project admin; others `403`.
- `POST /templates/{id}/use {title?, state_id?}` (editor+) → `{task, subtasks}`. Title = `title` ‖ payload title ‖ template name.
  References that went stale (deleted labels/properties/options, an assignee who lost access) are skipped, not errors.
  Writes a `created from template "X"` event.
- Events: `template_changed {project_id, template_id, deleted}` (only members with project access).

**Export** — `GET /projects/{id}/export?format=csv|json` (default `csv`; project **viewer+**) → file download
(`Content-Disposition: attachment; filename="web-tasks.csv"`). Trashed tasks and private notes are excluded; ordered by key.
- CSV: UTF-8 with BOM, CRLF. Columns `Key, Title, Description (plain text, one line per block), Status (state name), Priority,
  Assignee (email), Start date, Due date, Labels (", "-separated), Parent (key), Created, Completed`, then one column per
  custom property (select → option label, multi-select → labels joined by ", ", person → email, checkbox → true/false).
  **Injection-safe:** every cell starting with `=`, `+`, `-`, `@` (or tab / CR) is prefixed with a single quote
  (`'=SUM(A1)`, `'-4`). The importer strips that quote again, so exports round-trip.
- JSON: `{format:"folio-project", version:1, exported_at, project, states, properties, tasks:[{key, title, description
  (plain), description_doc (TipTap object), status, state, priority, assignee (email), start_date, due_date, labels
  (names), parent (key), created_at, completed_at, fields:{name: value}}]}` — raw values, no CSV escaping.
- `400` for another `format`; `404` without project access.

**Import CSV** — `POST /projects/{id}/import {csv, mapping?, dry_run?, create_labels?}` (project **editor+**) → `ImportReport`.
The whole file is in the JSON body (≤ 1 MB, ≤ 5,000 data rows, ≤ 100 columns; else `400`). RFC 4180 parser (quotes, embedded
newlines, BOM, delimiter `,` `;` or tab detected from the header).
- Without `mapping`: parse only → `columns`, first 5 rows in `sample`, `suggested` mapping (by header names), `total`.
- With `mapping` (`title` required; column indexes must exist; property ids must belong to the project → `400`) every row is
  validated server-side and either **created** or **skipped** (never partially): title 1–500 chars; description plain
  text → paragraphs; status = state name (case-insensitive) or `todo/in progress/done/…` → that category's first state
  (blank → first `unstarted` state); priority `urgent|high|medium|low|none` (blank = none); assignee = email of a workspace
  member **with access to the project**; dates real `YYYY-MM-DD`; labels split on `, ; |`, unknown labels are an error
  unless `create_labels` (then created, max 500 labels, 20 per task); mapped properties parsed per kind (select by label,
  checkbox yes/no/true/false, numbers, dates, urls `http(s)/mailto`, person by email). A leading `'` before `= + - @` is removed.
  Sub-tasks/parents are not imported.
- `dry_run: true` validates and returns the same report without writing (`created` = rows that would be created).
- One transaction; created tasks get the event `created from a CSV import`, no inbox notifications. Emits a single
  `tasks_imported {project_id, count}` (clients refetch) instead of one `task_changed` per row.

## Comments, watchers, trash, saved views

```ts
interface Reaction { emoji: string; member_ids: number[] }            // in order of first use
interface Comment extends ActivityItem { kind: 'comment'; parent_id: number | null; edited_at: string | null; reactions: Reaction[] }
interface SavedView { id: number; project_id: number; owner_id: number; name: string; config: object; shared: boolean; position: number; created_at: string; updated_at: string }
interface TrashItem { task: Task; deleted_at: string; deleted_by: number | null; subtasks: number }
```
**Comments** (`server/src/comments.rs`). `GET /tasks/{id}/activity` returns `comments: Comment[]` (replies included, flat).
Threads are one level: `parent_id` pointing at a reply is re-attached to that reply's top-level comment. Only the author edits
(`edited_at` set when the content changes). Reactions: emoji only (≤ 32 bytes, no letters/markup/whitespace/bidi), max 20
different emoji per comment; toggling is per member + emoji. Every create/edit/reaction emits `comment` with the full updated
`comment` (clients upsert by id); delete emits `comment {comment_id, deleted:true}` for the comment and each reply.

**Watchers** (`server/src/watchers.rs`, table `task_watchers(task_id, member_id, subscribed)`; `subscribed=0` = explicitly unsubscribed).
- `GET /tasks/{id}/watchers` → `{member_ids}` (viewer+)
- `PUT /tasks/{id}/watchers/{member_id}` subscribe · `DELETE /tasks/{id}/watchers/{member_id}` unsubscribe → `{member_ids}`.
  Yourself: viewer+; someone else: editor+ (and they need project access).
- Auto-subscribe (only members with project access): creator on create, new assignee, commenters, people mentioned in a
  comment/description. A new involvement re-subscribes someone who unsubscribed. Upgrade backfill: creators, assignees, commenters.
- Emits `watchers_changed {task_id, project_id, member_ids}`.

**Trash** (`server/src/trash.rs`, `tasks.deleted_at/deleted_by`). Trashed tasks are excluded from the snapshot, 404 for every
task route (`access::require_task`), hidden from the inbox, and keep their attachment files until purged.
- `GET /projects/{id}/trash` (editor+) → `TrashItem[]` (roots of each deletion, newest first, max 500)
- `POST /tasks/{id}/restore` (editor+) → Task — restores the sub-tasks deleted together with it (emits `task_changed` each);
  a sub-task whose parent is still trashed is detached. Writes a "restored the task" event.
- `DELETE /tasks/{id}/permanent` (project admin; task must be in the trash) → 204 — hard delete (cascades, files swept).
- Hourly purge deletes tasks trashed longer than `FOLIO_TRASH_DAYS` (default 30). Emits `trash_changed {project_id}`.

**Saved views** (`server/src/views.rs`). `config` is an opaque JSON object (≤ 16 KB) owned by the frontend
(`{layout, groupBy, filters}`). Max 100 views per member per project.
- `POST /projects/{id}/views {name, config, shared?}` → SavedView (viewer+; `shared:true` needs editor+)
- `PUT /views/{id} {name?, config?, shared?, position?}` → SavedView · `DELETE /views/{id}` → 204 — owner, or a project admin
  for shared views (others: 403; private views of others: 404). Sharing needs editor+.
- Emits `view_changed {view_id, project_id, owner_id, view | deleted:true}` — private views only to the owner
  (`target_member_id`); shared (or just un-shared) views to everyone with project access.

## Operations (`server/src/ops.rs`, `server/src/backup.rs`)
- `GET /health` → `200 ok` (liveness, no DB). `GET /ready` → `200 ready` | `503` (DB query fails or
  shutting down). Neither is logged.
- `POST /admin/backup` (signed in, **instance admin**: email in `FOLIO_ADMIN_EMAILS`, else the first
  account on the instance) → `{ file, bytes, pruned }`; writes `VACUUM INTO <backup dir>/folio-YYYYMMDD-HHMM.db`
  and prunes to `FOLIO_BACKUP_KEEP`. `403` for everyone else; `429` beyond 3 per burst / 1 per minute (instance-wide).
- Every response carries `x-request-id` (the incoming one is kept, else a UUID is generated).
- During graceful shutdown websockets close with `1001 "server shutting down"` and new `/ws` upgrades get `503`.

## Deviations

- `PATCH /tasks/{id}`: a `position`-only change (drag reorder within a column) does not write an
  `event` activity row — every other field change does. Reordering that also changes `status` still
  logs the status-change event.
- Subtask nesting depth is not hard-capped at 1 server-side (a subtask's `parent_id` is only checked
  to be a task in the same project, not childless); the UI is expected to only offer one level.
- Websocket events for `field_changed`/`label_changed`/`group_changed` additionally carry the
  relevant `field_id`/`label_id`/`project_id` (and `deleted:true` on removal) beyond the documented
  `{type, group_id, actor_id}` shape, to save clients a refetch. `comment` events likewise carry
  `comment_id` and `deleted:true` instead of `comment` when emitted from `DELETE /comments/{id}`.
- Project `identifier` collisions (explicit, case-insensitive) return `409 {"error":"Identifier
  already used in this workspace"}` rather than a generic 400.
