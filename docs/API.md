# Arnotes API contract

All routes are under `/api`, JSON in/out, cookie session (`arnotes_session`) or an API key. Every
workspace resource is scoped to the session's **active group** (workspace). Errors: `{ "error": "message" }`.

### API keys (scripts, integrations)
Send `Authorization: Bearer arnotes_mcp_…` instead of the cookie (`server/src/mcp/tokens.rs` `rest_gate`).
The same key also works on `POST /mcp` (docs/MCP.md). Keys come from Profile → API keys & MCP (acts as
you) or Workspace settings → API & MCP (acts as the agent, e.g. "Claude"; see `server/src/agents.rs`).
- The request runs as the key's owner in the key's workspace; cookies are ignored when a key is sent, and
  no Origin header is needed. Project roles apply exactly as for the owner.
- Available: `GET /workspace`, `GET /me`, `/projects…`, `/tasks…`, `/fields…`, `/states…`, `/relations…`,
  `/cycles…`, `/labels…`, `/comments…`, `/attachments…`, `/views…`, `/inbox…`, and with a note scope of
  "all notes" `/notes…`, `/note-attachments…`, `/note-comments…` and `GET /search`. Everything else
  (sign-in, workspaces, invites, members, keys, agents, AI, system, profile writes, `/ws`) → `403`.
- Read-only keys may only `GET`; keys limited to specific projects or notes are MCP-only (`403`).
- Custom property definitions (`POST /projects/{id}/fields`, `PUT /fields/{id}`) need the key's
  "custom properties" permission (`scopes.manage_properties`, off by default, write keys only); deleting
  a property is app-only (`403` with any key). Personal keys still need the owner to be project admin;
  agents with `manage_properties` may do it in projects they can edit.
- Invalid, expired or revoked key (or owner no longer in the workspace) → `401`. Limit: 300 requests
  burst / 5 per second per key (`429`), on top of the per-member write limit below.

Example: `curl https://arnotes.example.com/api/workspace -H "Authorization: Bearer $ARNOTES_TOKEN"`.
- CORS: keyed requests may come from any origin (preflights are answered, responses carry
  `Access-Control-Allow-Origin: *`, never `Allow-Credentials`), so a userscript on another site can call
  the API with a key. Cookie sessions stay same-origin only.
- `POST /tasks` also takes `description_markdown` (Markdown → rich text, like MCP) instead of `description`.

### Workspace connections (`/agents`, workspace Admins, cookie session only)
Workspace settings → API & MCP: MCP connections (`kind: "mcp"`, `client: "claude"|"codex"|"other"`, may be shown
as a member) and API keys (`kind: "api"`, never listed as a member). `kind`/`client` only drive the UI; every key
works on both `/mcp` and the REST API.
An agent is a workspace identity with its own key: a member account that can't sign in (role Member,
`agent: true` in `GET /workspace` members; `hidden: true` when not shown as a member).
- `GET /agents` → `[{id, name, color, listed, all_projects, project_ids, access, notes, notes_access, key: {prefix, created_at, last_used_at} | null, created_at}]`
- `POST /agents {kind, client, name, color, listed, projects: "all" | number[], access: "read"|"write", notes: "none"|"all", notes_access}` → agent + `token` (shown once)
- `PUT /agents/{id}` (same body) → agent; `POST /agents/{id}/key` → agent + new `token` (old key revoked); `DELETE /agents/{id}` → 204
- Project access is ordinary `project_members` rows (editor, viewer when read-only); "all projects" agents
  also join every new project. Hidden agents can't be assigned or added as watchers (`400`).

**Request rules (security, enforced by middleware in `server/src/security.rs`):**
- Every `POST/PUT/PATCH/DELETE` must send `Content-Type: application/json` (even without a body),
  else `415`. Only `POST /tasks/{id}/attachments` and `POST /notes/{id}/attachments` accept
  `multipart/form-data`.
- State-changing requests and the `/ws` upgrade must come from our own origin: `Origin` host must
  equal the request `Host` (or `X-Forwarded-Host` behind a trusted proxy) or be listed in
  `ARNOTES_ORIGIN`; `Origin: null` and `Sec-Fetch-Site: cross-site|same-site` without Origin are
  rejected with `403 {"error":"Cross-origin request blocked"}`. Clients without Origin (curl) pass.
- JSON bodies are capped at 1 MB (`413`); attachments have their own limit.
- Rate limits answer `429 {"error":"Too many attempts. Try again in N seconds."}`.
- **Write limit:** every non-GET `/api` request of a signed-in member (uploads included) draws from one
  bucket per member: 180 burst, refilled at 3/s (180/min sustained; note autosave sends at most ~1.7 PATCH/s per open note). Beyond it: `429
  {"error":"Too many requests. Try again in N seconds."}` with a `Retry-After: N` header. Reads,
  websocket upgrades and unauthenticated requests (login/register/invites have their own limits) are
  not counted. `PUT /me/password` additionally allows 5 attempts burst, then 1 per minute per member
  (`429 "Too many password attempts. Try again in N seconds."`). Buckets live in memory
  (`security::write_rate_limit`).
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
  (`"You have view-only access to this project"` / `"Only project admins can do this"`). Ids in request bodies
  (`state_id`, `parent_id`, `cycle_id`, `fields`, `label_ids`, `related_id`, …) that belong to **another workspace**
  are 404 / "Unknown …" exactly like ids that do not exist; only objects of another project of the *same* workspace get the
  descriptive `400 "… does not belong to this project"`.
- Per endpoint: reads (activity, attachments) = viewer+; comments = viewer+; task create/patch/delete
  and `updates` = editor+ (moving a task needs editor on both projects; an assignee without access to the destination
  is dropped from the moved task and its sub-tasks); private description = editor+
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
  id: number; kind: NotificationKind; source: '' | 'comment' | 'description' | 'tomorrow' | 'today' | 'overdue'   // where a mention happened; due_soon: the stage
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
  property_order: string[] | null  // saved order of task properties, see "Property order"; null = default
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
  estimate: number | null     // on the project's estimate scale (see "Cycles & estimates")
  cycle_id: number | null     // cycle of the same project
}
type EstimateScale = 'off' | 'points' | 'linear'   // points: 1,2,3,5,8,13 · linear: 0–10 (integers)
interface Cycle { id: number; project_id: number; name: string; start_date: string; end_date: string   // YYYY-MM-DD, inclusive
  created_by: number | null; created_at: string; completed_at: string | null }                      // set by "complete"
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
  `false` when `ARNOTES_ALLOW_SIGNUP=0`; `demo` is `true` when `ARNOTES_DEMO=1` — the frontend uses it
  to show the landing page (`#/`) and the "preview the demo" links on the sign-in screen; without it logged-out
  visitors go straight to sign-in).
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
- Session cookie: `arnotes_session`, `HttpOnly; SameSite=Lax; Path=/; Max-Age=2592000` (+`Secure` over
  HTTPS). Server-side sessions (`sessions` table): 7-day idle timeout (sliding), 30-day absolute
  lifetime, survive restarts; the active group is stored per session.
- `GET /groups` → `{groups: Group[], active_group_id: number|null}`
- `POST /groups {name}` → `Group` (caller becomes Admin, becomes active)
- `POST /groups/{id}/activate` → `{active_group_id}`
- `PUT /groups/{id} {name?, cycles_enabled?}` (Admin; at least one field, else 400) → `Group`. `cycles_enabled` is the workspace
  feature switch for cycles (default `false`); emits `group_changed`. The cycle endpoints keep working while it is off (data is preserved) —
  the client just hides every cycle affordance.
- `POST /groups/{id}/invites {email?}` (Admin) → `{token, email, expires_at, invite_url}`
- `GET /groups/{id}/invites` (Admin of that group, else 403) → `[{id, email|null, created_at, expires_at, created_by|null, created_by_name|null}]`:
  pending invites only (unused and unexpired), newest first. Tokens are stored hashed, so there is no link/token in the list
  (links are shown once, on creation). Invites carry no role (accepting always joins as `Member`).
- `DELETE /groups/{id}/invites/{invite_id}` (Admin) → 204; deletes the invite so its link stops working (`GET /invites/{token}` and
  accept → 404). `404` for an unknown/used invite or one of another workspace.
- `POST /groups/{id}/leave` (any member, incl. Clients; not the last Admin → `400 "A workspace needs at least one Admin"`; not a member →
  404) → `{active_group_id: number|null}`. Removes the workspace membership, all project memberships in it, the member's inbox rows and MCP
  tokens (revoked) for it, and moves every session of theirs that had it active to their lowest-id other workspace (or none →
  `GET /workspace` is 409). Emits `member_changed`. There is no "owner" role (only Admin/Member/Client), so there is no ownership
  transfer: promote another member to Admin (`PUT /members/{id}`), then the first Admin may leave.
- `DELETE /groups/{id} {name}` (Admin; `name` must equal the workspace name exactly, else `400`; missing `name` → 422; non-admin/non-member
  → 403) → `{active_group_id: number|null}` (the caller's new active workspace). One transaction removes the workspace and everything in it
  (projects, tasks incl. trashed, comments + reactions, attachments, notes, note comments/attachments, labels, fields, states, cycles, views,
  templates, relations, watchers, inbox rows, invites, memberships, AI settings, MCP tokens; search index rows go with them); attachment
  files are deleted from disk after the commit. Accounts are kept. Every session that had it active moves to that member's other
  workspace (or none). Emits `group_deleted {group_id, actor_id}` (clients of that workspace switch away).
- `GET /invites/{token}` → `{group_name, email, expires_at}` (public, rate limited per IP); `POST /invites/{token}/accept` → `{group, active_group_id}`.
  Accepting a group you already belong to just activates it and does **not** consume the invite
  (the returned `group.role` is your real role). Invites are single-use; max 200 open invites per group.

## Workspace snapshot

`GET /workspace` → `{ group: Group (incl. `cycles_enabled`), projects: Project[], members: Member[], tasks: Task[], labels: Label[], fields: Field[], project_members: ProjectMember[], saved_views: SavedView[], states: ProjectState[], relations: TaskRelation[], cycles: Cycle[], estimate_scales: Record<projectId, EstimateScale> }`
(`cycles` = cycles of accessible projects by project, start date; `estimate_scales` = each accessible project's scale.)
(`states` = workflow states of accessible projects, ordered by project, position; `relations` = task relations whose two tasks are both visible.)
(`saved_views` = my own views + shared ones, in accessible projects; see "Saved views".)
(`project_prefs` = my favourites and sidebar order, `{project_id, favorite: bool, position: number | null}[]`, only for accessible projects; see "Favourite projects". Projects without a row are not favourites and have no saved place.)
Returns 409 `{error:"No workspace"}` when the user has no active group (frontend shows onboarding).
`projects`, `tasks`, `fields` and `project_members` only cover projects the caller can access;
`members` is the whole workspace (pickers, mentions) for employees. **Clients** get only the people on their
projects — explicit members of their visible projects, workspace Admins (implicit members everywhere) and the
assignees of the tasks they can see — and every `email` but their own is `''` (a Client never learns the roster
or addresses of employees and other Clients on unrelated projects). `project_members` lists explicit rows only —
workspace Admins without a row still have access.

## Projects
- `POST /projects {name, description, color, icon, identifier?, lead_id?}` (Admin/Member) → Project (identifier auto-derived from name if omitted; caller becomes project admin)
- `PUT /projects/{id} {name, description, color, icon, identifier?, lead_id?}` (project admin) → Project
- `DELETE /projects/{id}` (project admin) → 204. Also works on archived projects ("delete permanently").

### Archive (`server/src/archive.rs`) — project admin (workspace Admins are admin everywhere)
`projects.archived_at/archived_by` soft-archive a project with all its data. An archived project is
invisible like a deleted one: not in `GET /workspace` (projects, tasks, fields, states, views,
members, relations), not in the inbox, no due-soon notifications, no realtime events, and every
project/task endpoint answers `404` (`access::project_role`). Its identifier stays reserved.
Its `project` notes are hidden the same way (list, tags, search, trash; `GET/PATCH/…` → `404`), for
their author too, until the project is restored.
- `POST /projects/{id}/archive` → ArchivedProject. `403` below project admin, `404` for outsiders or when already archived.
- `POST /projects/{id}/restore` → Project. `400 "Project is not archived"` for a live project; `403` below admin.
- `GET /projects/archived` → `ArchivedProject[]` `{id, name, description, color, icon, identifier, archived_at, archived_by, task_count}`
  — archived projects of the active workspace the caller administers, newest first (empty for everyone else).
- `DELETE /projects/{id}` deletes an archived project permanently (cascades like a normal delete).
- Events (group-wide, ids only, sockets re-authorize): `project_archived`, `project_restored`
  `{type, group_id, project_id, actor_id}`; permanent deletion emits `project_deleted`. Clients refetch the snapshot.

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

### Property order (`server/src/property_order.rs`) — project admin
Per-project display order of the task properties, used by the task panel and as the Table view's default column order.
- Stored in `projects.property_order` (nullable JSON array) and returned as `Project.property_order` in the snapshot and
  project responses. Keys: built-ins `status, priority, assignee, labels, start_date, due_date, estimate, cycle` and custom
  fields as `field:<id>`. The list may be partial: clients append anything missing (new fields, built-ins) in default order.
- `PUT /projects/{id}/property-order {order: string[] | null}` (project admin, `403` otherwise, `404` without access) →
  `{project_id, property_order}`; emits `project_changed`. `null` or `[]` restores the default. Validation (`400`): known
  keys only (custom fields must belong to this project, canonical `field:<id>`), no duplicates, at most 200 entries.
- `field:<id>` keys of fields deleted later are dropped on read (never returned).

### Favourite projects + sidebar order (`server/src/project_prefs.rs`) — any signed-in member
Personal, per user and workspace: which projects are starred and in what order the sidebar lists them (Favorites above Projects).
- Table `member_project_prefs(member_id, project_id, favorite, position)`, both FKs `ON DELETE CASCADE` (deleting a project or an
  account removes the rows; removing a member from a workspace drops their rows for that workspace's projects). Keyed on the
  account, and since a project belongs to one workspace the same account keeps a separate layout per workspace. `position` is the
  index inside the list the project is in (favourites or the rest).
- Read: `project_prefs` in `GET /workspace` (see above), only accessible projects (revoked access hides a row; re-granting brings it back).
- `PUT /projects/prefs {favorites: number[], others: number[]}` → the stored layout `[{project_id, favorite, position}]`. Replaces
  the caller's whole layout in the active workspace in one transaction; no event is emitted (personal). Ids the caller cannot
  access (other workspace, no access, archived, unknown) are **ignored**, a repeated id keeps its first place, an id in both lists
  is a favourite, accessible projects that are not named lose their saved place. `400` for more than 2000 ids per list.
- Clients order: saved places first (by `position`), then projects without one in creation order; `favorites` list = `favorite` rows.

## Labels (Admin/Member)
- `POST /labels {name,color}` → Label; `PUT /labels/{id} {name,color}` → Label; `DELETE /labels/{id}` → 204

## Tasks
- `POST /tasks` body: `{project_id, title, description?, status?, priority?, assignee_id?, start_date?, due_date?, parent_id?, label_ids?, fields?, position?, state_id?, estimate?, cycle_id?}` → Task.
  Defaults: status `todo`, priority `none`, position = max in column + 1024.
- `PATCH /tasks/{id}` body: any subset of `title, description, status, priority, assignee_id, start_date, due_date, position, project_id, parent_id, label_ids` (replace set), `estimate`, `cycle_id`, `fields` (merge map; `null` value clears). Explicit `null` clears nullable fields. → Task.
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
  `X-Max-Upload-Bytes` = per-file limit (`ARNOTES_MAX_UPLOAD_MB`, default 25).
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
- `DELETE /members/{id}` (Admin) → 204 (removes from group, same clean-up as leaving: project access, inbox rows, MCP tokens; the
  member's sessions move to another workspace of theirs or none)

## Profile (signed-in member, `server/src/profile.rs`)
- `GET /me` → Member (role = role in the active workspace)
- `PUT /me {name?, color?, status?, status_text?, status_until?}` → Member. Partial; `status_until: null`
  = never clears, otherwise any ISO-8601 datetime (e.g. `new Date().toISOString()`), stored as UTC.
  Emits `member_changed` to every workspace of the member.
- `PUT /me/password {current, new}` → 204. `400 "Current password is incorrect"`; `429` after 5 attempts (then 1 per minute); new ≥ 8 chars. Signs
  the member out of every other session (current one stays) and revokes all of their MCP tokens.
- `GET /me/scratchpad` → `{content, updated_at}` — the personal Home scratchpad (TipTap JSON string, `''` +
  `updated_at: null` when never saved) of the signed-in member in the **active workspace** (`server/src/scratchpad.rs`,
  table `member_scratchpads`, PK member + group). Private to its owner; Clients have one too.
- `PUT /me/scratchpad {content}` → `{content, updated_at}` (upsert). `400` over 100 KB. No realtime event.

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
- `due_soon` — generated lazily on inbox reads for your open tasks, one per day stage in `source`: `tomorrow`, `today`, `overdue` (due up to 7 days ago). A new stage replaces the task's earlier reminder. None on the day you set the due date yourself (the next day's stage still comes).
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
member_changed, field_changed, label_changed, group_changed, group_deleted, comment, task_update, private_description_changed,
attachments_changed, project_access_changed, project_archived, project_restored, watchers_changed, trash_changed, view_changed, state_changed, relation_changed, note, note_comment, cycle_changed, template_changed, tasks_imported` (`attachments_changed` carries `task_id`, `project_id`;
`project_access_changed` carries `project_id`, `member_id`).
Each event carries `actor_id` (member id who caused it).
Project ACL on the socket: events with a `project_id` are only delivered to members who can access that
project (`access::member_has_project_access`, cached per socket and dropped on
`project_changed/project_deleted/member_changed/project_access_changed`). `project_deleted` and
`project_access_changed` are group-wide so a member who just lost access still learns about it (ids only).
Live `draft` relays require project editor+.
Events with `"audience":"employees"` (workspace notes) are only delivered to workspace Admins/Members,
never to Clients (`Event::employees_only`).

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
- Both tasks get an activity event ("added blocking WEB-3" / "added blocked by WEB-1"); when the two tasks are in
  different projects the other task is named "a task in another project" (the activity of a task is readable by everyone
  who sees that project, Clients included, and the other project's identifier and numbering must not leak); emits
  `relation_changed {project_id, task_id, relation_id, related_ids:[a,b], deleted}` once per involved project.
- Deleting a task cascades its relations. The UI warns (toast) when a task with open blockers is completed.

## Cycles & estimates (`server/src/cycles.rs`)
Cycles are date-boxed sprints per project; estimates are per-task numbers on a per-project scale.
- **Estimate scale** (`projects.estimate_scale`, default `off`): `PUT /projects/{id}/estimates {scale}` (project
  admin) → `{project_id, scale}`; emits `project_changed`. Existing estimates are kept when the scale changes
  (only new writes are validated), so switching back restores them.
- **Estimates**: `POST /tasks` / `PATCH /tasks/{id}` accept `estimate` (integer or `null`). Validated against
  the task's (new) project: `off` → `400 "Estimates are turned off for this project"`; `points` → one of
  1, 2, 3, 5, 8, 13; `linear` → 0–10; non-integers `400`. Moving a task to another project drops an estimate
  that doesn't fit the destination scale. Activity: "set estimate to 5" / "cleared the estimate".
- `POST /projects/{id}/cycles {name (1–80), start_date, end_date}` (project editor+) → Cycle
  (`end_date ≥ start_date`, max 500 per project; overlapping cycles are allowed).
- `PUT /cycles/{id} {name?, start_date?, end_date?}` (editor+) → Cycle.
- `DELETE /cycles/{id}` (project admin) → 204; its tasks stay, with `cycle_id = null`.
- `POST /cycles/{id}/complete {move_to?: cycleId | null}` (editor+) → `{cycle, moved}`. Sets `completed_at`
  and moves the cycle's unfinished tasks (not done/cancelled, not trashed) to `move_to` (another
  not-completed cycle of the same project) or out of any cycle; each moved task gets an activity event.
  Completing twice → `400`.
- **Assigning**: `POST /tasks` / `PATCH /tasks/{id}` accept `cycle_id` (or `null`). The cycle must belong to
  the task's (new) project (`400 "Cycle does not belong to this project"`) and must not be completed
  (`400 "This cycle is completed"`); moving a task to another project clears its cycle. Activity: "added to
  cycle Sprint 4" / "removed from cycle Sprint 4".
- Every cycle change emits `cycle_changed {project_id, cycle_id, deleted}` (clients refetch).
- Current / upcoming / ended are derived client-side from the dates (`src/lib/cycles.ts → cycleStatus`);
  the burndown is computed client-side from the cycle's tasks' `completed_at` (`burndownSeries`).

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
- cycle and estimate: the task and its sub-tasks leave their cycle (cycles are per project); estimates are kept only if they
  fit the destination's estimate scale.
- archived projects are never a destination (`404`), like for duplicate, templates, export and import.

**Duplicate** — `POST /tasks/{id}/duplicate {project_id?, include_subtasks?}` (viewer+ on the source, editor+ on the target
project) → `{task: Task, subtasks: Task[]}`. `project_id` defaults to the task's project (title becomes `"… (copy)"`, a
sub-task stays under its parent); another project keeps the title and drops the parent. `include_subtasks` defaults to `true`
(live sub-tasks, all levels, max 500 → `400`). Copied: description, priority, dates, labels, custom fields (mapped as for a
move), state (same state in the same project, else by category), assignee (only if they can see the target project), estimate
(in another project only if it fits its scale), cycle (same project only, and only while that cycle is not completed). **Not**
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
- JSON: `{format:"arnotes-project", version:1, exported_at, project, states, properties, tasks:[{key, title, description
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
  Yourself: viewer+; someone else: editor+, and they need project access in both directions (`400 "That person
  has no access to this project"` — no row is ever written for someone outside the project or workspace).
- Auto-subscribe (only members with project access): creator on create, new assignee, commenters, people mentioned in a
  comment/description. A new involvement re-subscribes someone who unsubscribed. Upgrade backfill: creators, assignees, commenters.
- Emits `watchers_changed {task_id, project_id, member_ids}`.

**Trash** (`server/src/trash.rs`, `tasks.deleted_at/deleted_by`). Trashed tasks are excluded from the snapshot, 404 for every
task route (`access::require_task`), hidden from the inbox, and keep their attachment files until purged.
- `GET /projects/{id}/trash` (editor+) → `TrashItem[]` (roots of each deletion, newest first, max 500)
- `POST /tasks/{id}/restore` (editor+) → Task — restores the sub-tasks deleted together with it (emits `task_changed` each);
  a sub-task whose parent is still trashed is detached. Writes a "restored the task" event.
- `DELETE /tasks/{id}/permanent` (project admin; task must be in the trash) → 204 — hard delete (cascades, files swept).
- Hourly purge deletes tasks trashed longer than `ARNOTES_TRASH_DAYS` (default 30). Emits `trash_changed {project_id}`.

**Saved views** (`server/src/views.rs`). `config` is an opaque JSON object (≤ 16 KB) owned by the frontend
(`{layout, groupBy, filters}`). Max 100 views per member per project.
- `POST /projects/{id}/views {name, config, shared?}` → SavedView (viewer+; `shared:true` needs editor+)
- `PUT /views/{id} {name?, config?, shared?, position?}` → SavedView · `DELETE /views/{id}` → 204 — owner, or a project admin
  for shared views (others: 403; private views of others: 404). Sharing needs editor+.
- Emits `view_changed {view_id, project_id, owner_id, view | deleted:true}` — private views only to the owner
  (`target_member_id`); shared (or just un-shared) views to everyone with project access.

## MCP tokens (`server/src/mcp/tokens.rs`) — any signed-in member
Personal tokens for the MCP server (`POST /mcp`, bearer auth, **not** under `/api`; protocol, tools and client setup in
`docs/MCP.md`). A token belongs to the caller and the active workspace; only `SHA-256(token)` is stored.
`Scopes = {projects: 'all' | number[], project_access: 'read' | 'write', notes: 'none' | 'all' | number[], notes_access: 'read' | 'write'}`
— always intersected with the owner's current rights (project roles, Client clamp, archived projects, note visibility);
with `notes: 'all'` project notes also need their project in `projects`; `create_note` needs `notes: 'all'` + write.
`McpToken = {id, name, prefix ("arnotes_mcp_" + 6 chars), scopes, created_at, last_used_at|null, expires_at|null, expired, group_id, group_name}`
- `GET /mcp/tokens` → McpToken[] (own, **every** workspace, not revoked; newest first — a token made while another
  workspace was active can always be found and revoked; the UI labels those with the workspace name)
- `POST /mcp/tokens {name (1–80), scopes, expires_in_days?: 1–365|null}` → `McpToken & {token}` — the token
  (`arnotes_mcp_` + 43 base64url chars, 256 bits) is returned **only here**. Listed project / note ids must be visible to the
  caller (400 otherwise); max 20 active tokens per member (400).
- `DELETE /mcp/tokens/{id}` → 204 (revoke; own tokens only, else 404). Effective on the next MCP request. A password
  change (`PUT /me/password`) revokes every token of the member.

`POST /mcp` (outside the `/api` cookie/CSRF guard): `Authorization: Bearer arnotes_mcp_…` only (cookies ignored → 401 with
`WWW-Authenticate: Bearer`), browser `Origin` must be the app's own (403), 120 messages/min per token (429; a batch counts
per message), 1 MB body, JSON-RPC 2.0
(`initialize`, `notifications/*` → 202, `ping`, `tools/list`, `tools/call`), plain JSON responses, no session id. `GET /mcp` → 405.
`last_used_at` is written at most once a minute. `/.well-known/*` → 404 JSON (no OAuth).

## Search (`server/src/search/`)
`GET /search?q=&types=task,comment,note,project&project_id=&tags=a,b&fuzzy=auto|off&limit=20&offset=0` (any signed-in member of
the active workspace; 60 burst / 10 per s per member → `429`). One in-memory index over tasks (key `WR-12`, title, description
plain text, labels, state, assignee, and custom property values: text, URL and number values and select /
multi-select option labels, indexed after the description so they appear in the snippet), comments (text + author), notes (title, text, `#tags`) and projects (name, identifier,
description). Private task descriptions are never indexed.

```ts
interface Segment { text: string; match: boolean }          // render `match` pieces as <mark> — never HTML
interface SearchHit {
  type: 'task' | 'comment' | 'note' | 'project'; id: number
  task_id?: number      // task, and the parent task of a comment
  project_id?: number   // task / comment (its task's) / project / project note
  note_id?: number
  key?: string          // task key (comment: its task's), project identifier
  title: string         // comment: its task's title
  title_segments: Segment[]; snippet_segments: Segment[]     // snippet ≈160 chars around the densest match, '…' where cut
  tags?: string[]       // note tags / task label names (lowercase)
  author?: string       // comment author
  updated_at: string; typos: number   // hits are ranked; no raw score (BM25 statistics span the whole instance)
}
interface SearchResponse { hits: SearchHit[]; total: number; counts: Partial<Record<SearchHit['type'], number>> /* before `types` */; took_ms: number }
```
- **Matching**: lowercase + diacritics folding (`é`→`e`, `ß`→`ss`), split on non letters/digits. Every word must match
  (when no document matches all words, the documents matching the most words are returned). The last word also matches as a
  prefix; with `fuzzy=auto` (default) words of ≥ 4 chars allow 1 typo, ≥ 8 chars 2 typos (the last word also against term
  prefixes: `plumbn` → `plumbing`); a typo in the first letter counts as two (`gmail` does not match `mail`). `fuzzy=off` =
  exact/prefix only. `"quoted words"` must appear side by side in that order in one field, exactly (no typos, never relaxed
  by the partial fallback; while the closing quote is missing the last word is a prefix); curly quotes work too. A query that is a task key (`WR-12`) puts that task first; a query starting with a number (`105`, `105 login`) puts the tasks numbered 105 (any project, still matching the other words) first.
- **Ranking**: fewer typos first, then BM25 with field boosts (title 3 · key 2.5 · tags 2 · body 1 · state/assignee/author
  0.5; comments ×0.8) times a proximity boost (up to ×3 when the matched words sit side by side in one field, less the
  further apart they are), a small recency boost, then `updated_at`. Body snippets centre on the passage with the most
  different matched words.
- **Filters**: `types` (default all), `project_id` (everything outside that project is dropped, incl. workspace/private
  notes), `tags` (`#` optional; applies to notes and task labels, comments/projects are dropped; prefix-expanding like the
  Notes page: `sani` matches `#sanitairkamer`, `work` matches `#work/client`; all tags must match). `tags` without `q` lists the
  tagged notes/tasks newest first; no `q` and no `tags` → no hits. `limit` 1–100, `offset` ≤ 1000, `q` ≤ 200 chars.
- **Access** (same rules as the rest of the API): tasks/comments/projects only in `accessible_project_ids` (archived projects
  excluded, Clients only their granted projects); comments only while their task is live; notes by the notes rules (author ·
  workspace notes for Admin/Member · project notes with project access; project notes of archived projects hidden for
  everyone); trashed tasks and notes are not indexed; other workspaces never.
- **Freshness**: writes are visible to the next search (the query catches up with the `search_changes` log first).
- `GET /notes/search` (FTS5) still works; the web app uses `/search?types=note` instead.

## Notes (`server/src/notes.rs`)
Knowledge-base notes per workspace. Contract: `docs/NOTES_SPEC.md` §1–2.

```ts
type NoteVisibility = 'private' | 'workspace' | 'project'
interface NoteSummary { id: number; title: string; excerpt: string /* ≤ 200 chars plain text */; tags: string[]; pinned: boolean;
  visibility: NoteVisibility; project_id: number | null /* only for 'project' */; author_id: number | null; created_at: string; updated_at: string }
interface Note extends NoteSummary { content: string /* TipTap JSON string ('' when empty) */; can_edit: boolean }
interface TrashedNote extends NoteSummary { deleted_at: string; deleted_by: number | null }
interface NoteSearchHit { id: number; title: string; snippet: string; tags: string[]; updated_at: string }
interface NoteAttachment { id: number; name: string; mime: string; size: number; url: string /* /api/note-attachments/{id} */ }
```
**Clients never use notes**: every `/notes*` and `/note-attachments/*` endpoint answers `403` for a Client, note comments
`404`, search and MCP find no notes, and note realtime events are employees-only.
**Visibility** — `private`: author only · `workspace`: every Admin/Member of the group · `project`: Admins/Members with
access to `project_id` (project viewers read-only). The author always sees and edits their own notes. Invisible notes are `404`.
**Edit** (`can_edit`) — author; workspace notes: any Admin/Member; project notes: project editor+. Otherwise `403`.
**Manage** (delete, restore, purge, change `visibility`/`project_id`) — the author, or a workspace Admin for any non-private note.
Targets are validated: `project` needs a `project_id` (`400`) the caller can edit (editor+, else `403`/`404`).
**Tags** are recomputed server-side from title + content on every write: `#tag` per NOTES_SPEC §1 in text nodes (not inside
`code` marks or `codeBlock`), lowercase, unique, in order, trailing `/`/`-` trimmed, ≤ 100 per note. Legacy plain-text content
is scanned as a whole. Limits: title ≤ 200 chars (single line), content ≤ 500k chars (and the 1 MB body limit).

- `GET /notes` → `NoteSummary[]` visible to me, not deleted, newest `updated_at` first (max 5000).
- `GET /notes/tags` → `{tag, count}[]` over visible notes (most used first, then alphabetical).
- `GET /notes/search?q=` → `NoteSearchHit[]` (FTS5 over title, plain text and tags; every word of `q` is a required prefix term,
  diacritics folded; best match first, max 50). `snippet` is plain text with matches wrapped in `\u0001…\u0002`. Empty `q` → `[]`.
- `POST /notes {title?, content?, visibility?='private', project_id?}` → Note (`project_id` without `visibility` implies `'project'`).
- `GET /notes/{id}` → Note.
- `PATCH /notes/{id} {title?, content?, pinned?, visibility?, project_id?}` → Note. Partial. `pinned` needs edit rights and does
  not bump `updated_at`; text/visibility changes do. A non-null `project_id` without `visibility` implies `'project'`; moving to
  `private`/`workspace` clears `project_id`.
- `DELETE /notes/{id}` → 204 (soft delete; hidden from list, tags, search and `GET`).
- `GET /notes/trash` → `TrashedNote[]` I may manage (my notes; Admins also every non-private note), latest first, max 500.
- `POST /notes/{id}/restore` → Note (`404` unless trashed and manageable).
- `DELETE /notes/{id}/permanent` → 204 (note must be in the trash, else `400 "Move the note to the trash first"`); its
  attachment files are deleted immediately. Trashed notes are purged after `ARNOTES_TRASH_DAYS` (default 30) by the hourly job.
- `POST /notes/{id}/attachments` `multipart/form-data` with **one** file part (edit rights) → `NoteAttachment`. Same storage,
  size limit (`ARNOTES_MAX_UPLOAD_MB`, `413`), filename sanitising and MIME detection as task attachments.
- `GET /note-attachments/{id}[?download=1]` → file bytes, same hardened headers as `GET /attachments/{id}` (only vetted
  png/jpeg/gif/webp inline; `nosniff`; `CSP: sandbox`). Allowed for anyone who can see the note (trashed notes: whoever may
  manage them); otherwise `404`.
- Deleting a project turns its project notes into private notes of their author. Removing a member keeps their notes.

Realtime `note` events (`actor_id` included) go only to the note's audience: `{type:'note', note: NoteSummary}` on
create/update/restore, `{type:'note', id, deleted: true}` on delete/purge. Private → `target_member_id` (author); workspace →
`"audience":"employees"` (Admins/Members); project → `project_id` (project ACL). When a PATCH changes the audience, the old
audience first gets `{id, deleted: true}`.

### Note comments (`server/src/note_comments.rs`)
Inline comments on a note's text (Google Docs style). The commented text is wrapped in a `commentAnchor {id}` mark inside the
note content (`<span data-comment-id>`, full preset; id `^[A-Za-z0-9_-]{6,40}$`); the comment carries the same `anchor` id plus
the selected text as `quote`. The server never parses the document: a comment whose mark is gone is simply unanchored.
```ts
interface NoteComment { id: number; note_id: number; author_id: number | null; anchor: string | null /* null = quote only */;
  quote: string /* ≤ 500 chars, whitespace collapsed */; body: string /* plain text, 1–5000 chars */;
  resolved_at: string | null; resolved_by: number | null; created_at: string; updated_at: string }
```
Access follows the note (trashed notes and notes of archived projects are `404`, like the note itself):
**list / create** — anyone who can view the note (so a private note → its author only; read-only project viewers
can comment too — their editor adds no mark, `anchor` is `null`) · **edit body** — the comment's author ·
**resolve / reopen** — anyone who can edit the note, or the comment's author · **delete** — the comment's author, the note's
author, or a workspace Admin for non-private notes. Otherwise `403`.
- `GET /notes/{id}/comments` → `NoteComment[]` (oldest first).
- `POST /notes/{id}/comments {anchor?, quote?, body}` → NoteComment. `anchor` must match the id rule (`400`) and be unused on
  this note (`409`); a longer `quote` is cut to 500 chars. Max 2000 comments per note.
- `PATCH /note-comments/{id} {body?, resolved?}` → NoteComment (`resolved: true` sets `resolved_at`/`resolved_by`, `false`
  clears them; unchanged values are no-ops).
- `DELETE /note-comments/{id}` → 204. Removing the anchor mark from the content is the client's job (a normal note PATCH).
- Comments cascade when the note is purged (manually, by the trash job or with the workspace).

Realtime `note_comment` events go to the note's audience exactly like `note` events: `{type:'note_comment', note_id, comment}`
on create/update, `{type:'note_comment', note_id, id, deleted: true}` on delete.

## AI (`server/src/ai.rs`, `server/src/ai_settings.rs`)
OpenAI-compatible chat completions proxy, configured **per workspace**: the workspace's own OpenRouter key (+ model,
default `openai/gpt-4o-mini`) set by an Admin under Workspace settings → AI; without one AI is off for that workspace
(there is no server-wide key).
`stream`/`json` are for workspace Admins/Members only (`403` for Clients), answer `503 {error}` when nothing is configured and
are rate limited per member (30 burst, 1 per 2 s → `429`). `text`/`context` are capped at 24k characters, `instruction` at 2k.
Upstream failures → `502 {error}` (`429` when the provider rate limits). Prompts, replies and keys are never logged.
The UI only uses `improve` (selection bubble in notes, task descriptions and comments); the other actions stay for API
clients and tests.

- `GET /ai/config` (signed in) → `{enabled: boolean, model: string | null}` for the active workspace (`enabled: false` for
  Clients and without a workspace).
- `POST /ai/stream {action, text?, context?, instruction?, language?}` → `200 text/plain; charset=utf-8`, chunked stream of
  **Markdown** deltas (only the upstream `choices[0].delta.content`). If the upstream fails mid-stream the body is aborted
  (the client's read errors). `language` is only a fallback hint when the input has no language (e.g. empty note).
  - `improve` (needs `text`, else `400`): the system prompt is the workspace's improve prompt (default: "Improve the grammar
    of the given text in the same language the text was given. Only respond with the improved text. …"), the user message
    is `text` alone (`context` is ignored).
  - Rewrite actions (need `text`, else `400`; `context` = surrounding document, reference only): `fix-spelling`,
    `shorter`, `longer`, `simplify`, `professional`, `casual`, `translate` (`instruction` = target language, required),
    `to-checklist` (`- [ ] …` lines).
  - Generative actions (work on `text`, or `context` without a selection): `summarize`, `continue`, `outline`, `brainstorm`,
    `explain`, `custom` (`instruction` required).
  - `ask`: answers the question in `instruction` (or `text`) concisely using only `context`.
- `POST /ai/json {action, context}` → strict JSON, validated and sanitized server-side (`502` when unusable):
  `suggest-tags` → `{tags: string[]}` (lowercase, `#`-less, valid tag pattern, unique, ≤ 8) · `extract-tasks` →
  `{tasks: {title, description}[]}` (≤ 20; title single line ≤ 200 chars, description ≤ 2000) · `title` → `{title}` (≤ 200 chars).
  Empty `context` → `400`.

### Workspace AI settings (`server/src/ai_settings.rs`)
Workspace **Admins** only (`403` for Members/Clients). Table `group_ai_settings(group_id PK, api_key, model, reasoning, improve_prompt,
updated_at, updated_by)`. The key is write-only: it is stored as given (so it is also in backups) and never returned or logged.
- `GET /workspace/ai` → `{has_key, key_hint: "…abcd" | null, model: string | null, effective_model: string | null,
  default_model, reasoning: string | null, reasoning_levels: string[], improve_prompt, default_improve_prompt, source: "workspace" | "none"}` (`improve_prompt` is the
  effective one; `effective_model` is what requests use now, null when AI is off).
- `PUT /workspace/ai {api_key?, model?, reasoning?, improve_prompt?}` → same shape. A missing field is unchanged; `api_key: null` / `""`
  removes the key, `model: null` / `""` = default, `reasoning: null` / `"off"` = off (default) or one of `minimal | low | medium | high | xhigh`, `improve_prompt: null` / `""` (or the default text) = default. Validation
  (`400`): key ≤ 200 printable ASCII characters without spaces, model id `^[a-z0-9._-]+/[A-Za-z0-9._:-]+$`, prompt ≤ 4000
  characters. Reasoning is sent to the provider as OpenRouter's `reasoning`: off → `{enabled: false}` (retried as
  `{effort: "low", exclude: true}` for models that always reason, then without the parameter), a level →
  `{effort, exclude: true}` (then without).
  Emits `{type: "ai_config_changed", group_id, actor_id}` to employees (clients refetch `/ai/config`).
- `GET /workspace/ai/models?q=` → `[{id, name, context_length: number | null, input_price: number | null, output_price: number | null}]` (prices in USD per 1M prompt / completion tokens from OpenRouter's `pricing`; `null` = missing or variable, e.g. `openrouter/auto`): OpenRouter's public model list
  (`GET https://openrouter.ai/api/v1/models`, no key needed), cached in memory for 1 h, invalid ids dropped, sorted by
  name; every whitespace-separated term of `q` must match the id or name (case-insensitive); ≤ 100 results. `502` when
  OpenRouter can't be reached.

## Operations (`server/src/ops.rs`, `server/src/backup.rs`)
- `GET /health` → `200 ok` (liveness, no DB). `GET /ready` → `200 ready` | `503` (DB query fails or
  shutting down). Neither is logged.
- `POST /admin/backup` (signed in, **instance admin**: email in `ARNOTES_ADMIN_EMAILS`, else the first
  account on the instance) → `{ file, bytes, pruned }`; writes `VACUUM INTO <backup dir>/arnotes-YYYYMMDD-HHMM.db`
  and prunes to `ARNOTES_BACKUP_KEEP`. `403` for everyone else; `429` beyond 3 per burst / 1 per minute (instance-wide).
- Instance admin page (`server/src/system.rs`, same instance-admin rule; `403` otherwise). `/auth/me`, login and
  register return `instance_admin: true` for them (the app shows Profile → Admin, route `#/admin`).
  - `GET /system/overview` → `{workspaces: {id, name, created_at, members, projects, tasks, notes}[], users: {id, name, email,
    last_seen (unix s | null), admin, workspaces: {name, role}[]}[], database_bytes, backups: {interval_hours, keep, s3: {bucket, endpoint} | null, restore_pending}}`
  - `GET /system/backups` → `{file, bytes, modified (unix s), pre_restore}[]`, newest first · `POST /system/backups` → like
    `POST /admin/backup` (+ `uploaded` when S3 is configured) · `GET /system/backups/{file}` → the file (attachment)
  - `POST /system/backups/{file}/restore` · `POST /system/restore` (multipart `file`, ≤ 512 MB) → `{restarting: true}`: the
    file is checked (`400` with a reason otherwise), parked as `arnotes-restore-pending.db` and the server shuts down
    gracefully; on the next start the current DB is saved as `backups/arnotes-pre-restore-<stamp>-<rand>.db` (never pruned)
    and replaced. `400` on a demo instance.
  - `GET /system/logs?level=error|warn|info|debug&q=&before=<id>&limit=` (≤ 1000, default 300) → `{lines: {id, time (unix ms),
    level, target, message, fields}[], errors, warnings}`: the last 2000 log lines since start (`logbuf.rs`, same `RUST_LOG`
    filter as stdout), newest first; `level` = that severity or worse, `q` = case-insensitive text match; counts cover the whole buffer.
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
