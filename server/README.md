# Folio API

The Rust server stores the workspace in SQLite and serves the built Vue app. Run it with `cargo run` from this directory. `DATABASE_URL` selects the SQLite file; `PORT` defaults to `3001`.

## Demo sign in

| Role | Email | Password |
| --- | --- | --- |
| Employee | `olivia@folio.team` | `folio-demo` |
| Client | `client@folio.team` | `folio-demo` |

Set `FOLIO_DEMO_PASSWORD` before first startup to replace the seeded password. Existing members from older databases with no password get this password during migration. Registration and admin-created members require passwords of at least eight characters. Use HTTPS in production and set `FOLIO_SECURE_COOKIE=1`. Sessions are stored in the `sessions` table (SHA-256 of the token only) with a 7-day sliding idle timeout and a 30-day absolute lifetime, so they survive restarts. Security-related env vars (`FOLIO_TRUST_PROXY`, `FOLIO_ORIGIN`, `FOLIO_ALLOW_SIGNUP`, …) are documented in `../DEPLOY.md` and `src/security.rs`.

## API

`POST /api/auth/login` accepts `{ "email", "password" }`, sets an HttpOnly session cookie, and returns `{ "member": Member }`. `GET /api/auth/me` returns `{ "member": Member | null }`; `POST /api/auth/logout` clears the cookie.

### Groups and invitations

- `POST /api/auth/register` accepts `{ "name", "email", "password" }`, creates an account and signs in. The new user can then create or join a group.
- `GET /api/groups` returns `{ "groups": [{ "id", "name", "role" }], "active_group_id" }`.
- `POST /api/groups` accepts `{ "name" }`, creates a group with the current user as Admin, activates it, and returns the group.
- `POST /api/groups/:id/activate` switches the session to a group the user belongs to and returns `{ "active_group_id" }`.
- `POST /api/groups/:id/invites` accepts `{ "email"?: string }` for group Admins. It returns `{ "token", "email", "expires_at", "invite_url" }`. An omitted email creates a shareable link; an email restricts acceptance to that registered address. Links expire after seven days and can be used once.
- `GET /api/invites/:token` returns `{ "group_name", "email", "expires_at" }` while the invite is valid.
- `POST /api/invites/:token/accept` requires sign-in, joins and activates the group, and returns `{ "group", "active_group_id" }`.

The legacy `Studio North` data is migrated into a group. `/api/workspace`, task routes, project routes, comments, private notes, and WebSocket events are scoped to the active group. Members added through the legacy `POST /api/members` route must have an explicit password; removing a member removes their group membership only.

`GET /api/workspace` requires a signed-in session and returns projects, members, and tasks. Public task `description` is a text field that can hold serialized TipTap JSON. Private descriptions are stored separately and never appear in the workspace payload:

- `GET /api/tasks/:id/private-description` returns `{ "content": string }`.
- `PUT /api/tasks/:id/private-description` accepts `{ "content": string }`.

Both private description routes require an employee session (`Admin` or `Member`). A `Client` session receives 403; an anonymous request receives 401. Project and task writes require an employee session. Member writes require `Admin`.

`GET /api/tasks/:id/activity` returns `{ "updates": ActivityItem[], "comments": ActivityItem[] }`. `POST /api/tasks/:id/updates` and `/comments` accept `{ "content": string }`; authorship comes from the signed-in session. Updates require an employee; comments allow any signed-in member. Each activity item contains `id`, `task_id`, `member_id`, `content`, and `created_at`.

`GET /api/ws` upgrades an authenticated request to WebSocket. It broadcasts JSON messages on changes across every project: `project_changed`, `project_deleted`, `member_changed`, `task_changed`, `task_deleted`, `task_update`, `comment`, and `private_description_changed`. Messages include the affected `project_id` or `task_id` when relevant. Update and comment messages also include the new `update` or `comment` object. Private description messages contain no content. Clients can refetch workspace or task activity after an event.
