# Arnotes MCP server (Claude Code & other MCP clients)

Arnotes speaks the [Model Context Protocol](https://modelcontextprotocol.io) so AI assistants such as Claude Code can
read your boards and notes and create, move and edit tasks **as you**. Code: `server/src/mcp/`.

- Endpoint: `POST <your Arnotes URL>/mcp` — MCP *Streamable HTTP* transport, plain JSON responses, protocol
  `2025-06-18` (also `2025-03-26`, `2024-11-05`).
- Auth: a personal MCP token in `Authorization: Bearer arnotes_mcp_…`. Cookies are never accepted on `/mcp`.
- A token can never do more than its owner: the effective right is the token's scope **and** your current
  rights (project roles, Clients stay read-only, archived projects and trashed items are invisible). Leaving the
  workspace, revoking the token or its expiry cuts access on the next request.

## 1. Create a token

Two kinds of keys, both `arnotes_mcp_…`, both usable on `/mcp` and on the REST API (docs/openapi.yml):

- **MCP connections** (Workspace settings → **API & MCP** → *Connect assistant*, Admins; pick Claude Code, Codex
  or another client and the dialog shows that client's setup): a named identity such as *Claude* or *Codex* with its
  own key. It acts as itself (comments, activity and "created by" show its name), reaches only the
  projects you pick (all, including new ones, or specific ones; can edit or read only; notes optional) and,
  with **Show as member**, appears in Members and can be assigned tasks and @mentioned. Hidden agents
  work in the background. The agent dialog shows setup for Claude Code, Codex and curl.
- **Personal keys** (Profile → **API keys & MCP** → **Create key**), acting as you:

| Setting | Options |
| --- | --- |
| Projects | All projects · Specific projects (checkbox list) |
| Allow changes | create / move / edit tasks and comment (off = read-only) |
| Notes | No notes · All notes · Specific notes (searchable list) |
| Allow editing notes | edit notes (and create new ones with "All notes") |
| Expires | never · 30 days · 90 days |

The token (`arnotes_mcp_…`) is shown **once**, together with a ready-to-paste command. Only a SHA-256 hash is
stored. You can have up to 20 active tokens; revoke them from the same list. Tokens belong to the workspace that
was active when you created them.

## 2. Connect Claude Code

```sh
claude mcp add --scope user --transport http arnotes https://arnotes.example.com/mcp \
  --header "Authorization: Bearer arnotes_mcp_XXXXXXXXXXXXXXXXXXXXXXXXXXXXXXXXXXXXXXXXXXX"
```

- `--scope user` (what the app suggests): every project on this machine. `--scope local` (Claude Code's
  default when left out): only you, only the current directory. `--scope project`: written to `.mcp.json` for the whole repo — never commit a token there; use
  `"Authorization": "Bearer ${ARNOTES_MCP_TOKEN}"` and set the env var instead.
- Verify: `claude mcp list` in a terminal (should show `arnotes … ✓ Connected`), or `/mcp` inside Claude Code.
- Remove: `claude mcp remove arnotes`, and revoke the token in Arnotes.

Example prompts:

- "Create a project *Marketing site* with key MKT"
- "Show the WEB board"
- "What is assigned to me and due this week?"
- "Create a task in WEB: *Fix the login redirect*, high priority, assign it to me, with a checklist of the steps"
- "Move WEB-12 to Done" / "Put WEB-7 at the top of In Progress"
- "Summarize the comments on WEB-3 and add a comment with next steps"
- "Add a note tagged #meeting with today's standup notes" / "Append the decisions to note 14"
- "Go through my inbox: answer the mentions, then mark them read"
- "What changed in WEB since yesterday?" / "Write my standup from my activity of the last 24h"
- "Split WEB-5 into sub-tasks in the right order (each blocks the next) and put them in the current cycle"

## 3. Other clients

**Claude Desktop / claude.ai**: add a *custom connector* with the URL `https://arnotes.example.com/mcp` where the
client supports custom headers, or bridge with [`mcp-remote`](https://www.npmjs.com/package/mcp-remote) in
`claude_desktop_config.json`:

```json
{
  "mcpServers": {
    "arnotes": {
      "command": "npx",
      "args": ["-y", "mcp-remote", "https://arnotes.example.com/mcp", "--header", "Authorization:${ARNOTES_AUTH}"],
      "env": { "ARNOTES_AUTH": "Bearer arnotes_mcp_XXXXXXXXXXXXXXXXXXXXXXXXXXXXXXXXXXXXXXXXXXX" }
    }
  }
}
```

Any client that speaks Streamable HTTP works the same way: `url` = `…/mcp`, header
`Authorization: Bearer arnotes_mcp_…`. There is no OAuth flow (`/.well-known/*` answers 404).

## 4. Tools

Write tools are hidden from `tools/list` when the token can't use them. Tasks are referenced by key (`WEB-12`)
or id, projects by key / name / id, states by name / id / category word (`done`, `in progress`), people by
name, email, id or `me`. Rich text goes in and out as Markdown (`- [ ]` task lists become checklists, links
are limited to http/https/mailto, `#tags` stay plain text, mentions come out as `@Name`).

| Tool | Needs | What it does |
| --- | --- | --- |
| `list_projects` | – | Visible projects: key, name, states (board order + category), members; workspace labels; who you are |
| `get_board {project, assignee?, state?, label?, query?, include_closed?, limit_per_state?}` | – | Tasks grouped by state in board order |
| `list_tasks {project?, assignee?, state?, label?, due_before?, query?, include_closed?, limit?}` | – | Tasks across projects, by due date |
| `get_task {task}` | – | Full task: description (Markdown), subtasks, comments, relations, custom properties |
| `search {query, types?, project?, tags?, limit?}` | – | Global typo-tolerant search (tasks, comments, notes, projects; `"quoted words"` = exact phrase), token scope applied |
| `list_inbox {filter?: unread\|all\|mentions\|assigned, include_archived?, limit?}` | – | Your notifications, newest first (unread by default): `mentioned`, `assigned`, `commented`, `status_changed`, `due_soon`; task key, who, excerpt, `comment_id` |
| `mark_read {ids? \| all?, unread?, archive?}` | changes | Mark your notifications read (or unread); `archive` also clears them from the inbox (ids only). Returns `matched` and the new `unread` count |
| `list_activity {since?, project?, task?, person?, types?, limit?}` | – | What happened, newest first: `created`, `change` (activity log), `update` (status updates), `comment`. `since`: `24h` (default), `7d`, `today`, `yesterday`, `YYYY-MM-DD` or a UTC `YYYY-MM-DDTHH:MM` |
| `create_task {project, title, description_markdown?, state?, assignee?, priority?, due_date?, start_date?, labels?, parent?, estimate?, cycle?, properties?}` | changes | Create a task (or subtask) |
| `update_task {task, title?, description_markdown?, state?, assignee?, priority?, due_date?, start_date?, labels?, estimate?, cycle?, properties?}` | changes | Edit fields; `null` clears |
| `move_task {task, state?, project?, position?: top\|bottom, before?, after?}` | changes | Change column / order, or move to another project |
| `add_comment {task, markdown, private?}` | changes | Comment (notifies watchers); `private`: employees only |
| `delete_task {task}` | changes | Move a task and its sub-tasks to the trash (restorable) |
| `restore_task {task}` | changes | Bring a trashed task back, with the sub-tasks trashed together with it |
| `link_tasks {task, relation: blocks\|blocked_by\|relates_to\|duplicate_of, other}` | changes | Relate two tasks (one link per pair, may cross projects); shown by `get_task` under relations |
| `unlink_tasks {task, other}` | changes | Remove the link between two tasks, whichever direction it was made in |
| `list_cycles {project, include_completed?}` | project uses Cycles | Cycles (sprints) with dates, status (current / upcoming / ended / completed), open/closed task counts and points |
| `create_cycle {project, name, start_date, end_date}` | changes + project uses Cycles | New cycle; put tasks in it with `cycle` on create/update_task (name, id, `current` or `next`; `null` takes a task out) |
| `create_property {project, name, kind, options?}` | changes + custom properties | Add a custom property (text, number, duration, select, multi_select, date, checkbox, url, person) to a project |
| `create_project {name, description?, key?, color?, icon?}` | changes + all projects | New project with the default states; you become its admin (Admins/Members only) |
| `list_notes {query?, tags?, limit?}` | notes | Notes, newest first (full-text `query`) |
| `get_note {note}` | notes | Note as Markdown, with its comments (id, author, quote, text, resolved) |
| `create_note {title, markdown?, visibility?, project?}` | all notes + edit | New note (private by default) |
| `update_note {note, title?, markdown?, append_markdown?, visibility?, project?}` | notes + edit | Replace or append content; the author can change who it is shared with |
| `add_note_comment {note, text, quote?}` | notes + edit | Comment on a note (plain text; `quote` = the passage it is about). `get_note` lists the comments |
| `resolve_note_comment {comment, resolved?}` | notes + edit | Resolve (default) or reopen a note comment: its author, or anyone who can edit the note |

Custom properties: `properties: {"Asana": "https://…", "Branch": "ASANA-123", "Team": "Design", "Reviewer": "me", "Blocked": true, "Hours": null}` —
keys are property names (case-insensitive) or ids, values the human form `get_task` shows (select / multi-select by
option label, person by name / email / `me`, dates `YYYY-MM-DD`, durations `"2h 30m"` / `"45m"` / `"1.5h"` or a number of
minutes, also as a unit-less string like `"90"`); `null` clears, properties not named stay as they
are. `list_projects` lists each project's properties with their kind and options.

**Cycles** are switched per project (Project settings → Properties → Cycle); `list_projects` marks those with
`"cycles": true` (and gives `estimates`: `points` / `linear` when the project uses estimates). While no project uses them,
`list_cycles` / `create_cycle` and the `cycle` argument are left out of `tools/list`. For a project with Cycles off, the
cycle tools and any `cycle` argument are refused and its tasks show no cycle.

**Inbox and scope**: `list_inbox` / `mark_read` only see and change notifications about live tasks in projects the token
can see, so a token limited to some projects leaves the others' notifications alone (also with `all`). Read-only tokens
can list the inbox but not mark it, like read-only keys on `POST /api/inbox/read`. Reading the inbox creates due-date
reminders, like opening it in the app. Dates (`today` in `list_cycles`, `current` / `next` cycles, `since`)
are UTC. Agents with **Show as member** get their own inbox: @mention or assign them, and they pick it up with
`list_inbox`.

Every change runs through the same code as the app (validation, activity log, inbox notifications, realtime
updates) and is attributed to the token's owner.

## 5. Limits & security

- 120 requests per minute per token (429 + `Retry-After`), 1 MB request bodies, Markdown inputs ≤ 100k chars.
- Requests with a browser `Origin` other than Arnotes's own (or `ARNOTES_ORIGIN`) are rejected (DNS rebinding).
- `last_used_at` is updated at most once a minute; the token list shows it.
- Tool failures come back as `isError: true` results with a readable message; protocol problems as JSON-RPC
  errors (`-32601` unknown method, `-32602` bad params / unknown tool).

Quick check with curl:

```sh
curl -s https://arnotes.example.com/mcp -H "Authorization: Bearer $TOKEN" -H 'Content-Type: application/json' \
  -H 'Accept: application/json, text/event-stream' \
  -d '{"jsonrpc":"2.0","id":1,"method":"tools/call","params":{"name":"get_board","arguments":{"project":"WEB"}}}'
```
