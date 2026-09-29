# Folio API

The Rust server stores the workspace in SQLite and serves the built Vue app. Run it with `cargo run` from this directory. `DATABASE_URL` selects the SQLite file; `PORT` defaults to `3001`.

## Demo sign in

| Role | Email | Password |
| --- | --- | --- |
| Employee | `olivia@folio.team` | `folio-demo` |
| Client | `client@folio.team` | `folio-demo` |

Set `FOLIO_DEMO_PASSWORD` before first startup to replace the seeded password. Existing members from older databases with no password get this password during migration. New members may be created with a `password` field; when omitted they receive the demo password. This is a local prototype: use unique passwords and HTTPS before exposing it to others. Set `FOLIO_SECURE_COOKIE=1` when served over HTTPS. Sessions are held in memory for eight hours and end on server restart.

## API

`POST /api/auth/login` accepts `{ "email", "password" }`, sets an HttpOnly session cookie, and returns `{ "member": Member }`. `GET /api/auth/me` returns `{ "member": Member | null }`; `POST /api/auth/logout` clears the cookie.

`GET /api/workspace` requires a signed-in session and returns projects, members, and tasks. Public task `description` is a text field that can hold serialized TipTap JSON. Private descriptions are stored separately and never appear in the workspace payload:

- `GET /api/tasks/:id/private-description` returns `{ "content": string }`.
- `PUT /api/tasks/:id/private-description` accepts `{ "content": string }`.

Both private description routes require an employee session (`Admin` or `Member`). A `Client` session receives 403; an anonymous request receives 401. Project and task writes require an employee session. Member writes require `Admin`.

`GET /api/tasks/:id/activity` returns `{ "updates": ActivityItem[], "comments": ActivityItem[] }`. `POST /api/tasks/:id/updates` and `/comments` accept `{ "content": string }`; authorship comes from the signed-in session. Updates require an employee; comments allow any signed-in member. Each activity item contains `id`, `task_id`, `member_id`, `content`, and `created_at`.

`GET /api/ws` upgrades an authenticated request to WebSocket. It broadcasts JSON messages on changes across every project: `project_changed`, `project_deleted`, `member_changed`, `task_changed`, `task_deleted`, `task_update`, `comment`, and `private_description_changed`. Messages include the affected `project_id` or `task_id` when relevant. Update and comment messages also include the new `update` or `comment` object. Private description messages contain no content. Clients can refetch workspace or task activity after an event.
