# Arnotes roadmap — road to a production-ready Plane/Asana clone

Single source of truth for what is left. Agents: pick items from here, mark them `[~]` (in progress, with
your owner tag) when you start and `[x]` when done, and log the change in `docs/CHANGELOG.md`.
Legend: `[x]` done · `[~]` in progress · `[ ]` todo · (U) = requested by the user · (L) = lead idea.

## 1. User requests (U)
- [x] Big redesign: dense, bold, modern Plane/Linear look; small headers; no subtitles; no "% complete" (U)
- [x] Use shadcn-vue components wherever possible (U)
- [x] Custom project properties (text, number, duration, select, multi-select, date, checkbox, url, person) (U)
- [x] Project icons: bare coloured glyph, no background, bigger icon set (U)
- [x] Docker + docker-compose for Coolify (`Dockerfile`, `docker-compose.yml`, `DEPLOY.md`) (U) — image build still to be verified with Docker running
- [x] Changelog so agents don't redo fixes (`docs/CHANGELOG.md`) (U)
- [x] Everything realtime over websockets; apply task payloads live (U)
- [x] "X is typing…" indicator in comment composer (U)
- [x] Live description (and title) while someone types + "X is editing" indicator (U)
- [x] Rich-text comments with proper formatting (U)
- [x] Description inline, formatting via floating selection toolbar (bubble menu) + "/" block menu (U)
- [x] `@` mention autocomplete in comments and descriptions, limited to people with access to the project (U)
- [x] Inbox as the personal hub replacing My tasks: notification cards (who mentioned/assigned you + message excerpt), Assigned / Mentioned / Created task tabs, manage tasks of any project from there (U) — the task tabs were later replaced by Home's My work (next line)
- [x] Inbox = notifications only: a full-width list (project line above key + title), right-click snooze, opening the task sheet; no My tasks page/tabs — Home's My work is the task list (filters, quick add), plus Needs you, In review, personal scratchpad, Jump back in (U)
- [x] Profile settings: change name, avatar colour, password, away/busy status (U)
- [x] Project permissions: access must be granted per project (viewer/editor/admin); clients and employees only see granted projects (U)
- [x] Attachments: upload, drag & drop, paste, previews (U)
- [x] Security audit & hardening (U) — see CHANGELOG security section; backlog (rate-limit PUT /me/password) done
- [ ] Keep auditing in the browser and improving continuously (U) — ongoing, lead

## 2. Core product gaps (L)
- [x] Multi-select + bulk actions in List/Table; table sort, resize, hide columns; expandable subtasks in List
- [x] Custom workflow states per project (rename/add/reorder statuses, colours, category backlog/unstarted/started/completed/cancelled) — like Plane "States" — editable on Board/List headers + Settings → States; drag-to-reorder states still todo
- [x] Cycles / sprints (date-boxed, progress + burndown, complete → roll over unfinished tasks) — Modules / milestones still todo
- [x] Task relations: blocks / blocked by / relates to / duplicate of; show on panel, warn when closing blocked
- [x] Task checklist inside description (TipTap task list) + progress on cards/rows and in the task panel
- [ ] Recurring tasks (daily/weekly/monthly) and due-date reminders
- [x] Home "Pinned" list: pin tasks (menus or `T` on a hovered task), persists until unpinned (U)
- [x] New task modal title syntax: dates, p1–p4, @assignee, #label, +PROJECT (U)
- [x] Inbox snooze (right-click / `h`), Snoozed view, live resurfacing (U)
- [x] Estimates (points) as first-class with totals per group/column (per-project scale off / points / linear)
- [x] Saved views / custom filters per user (name, filters, grouping, layout), shareable — follow-ups: sidebar list of shared views, reorder
- [x] Global search endpoint — `GET /api/search` (in-memory engine in `server/src/search/`: tasks incl. descriptions, comments, notes, projects; typo tolerant, prefix, highlights, access-filtered) + Ctrl/Cmd K palette with scope / project / `#tag` filters; follow-ups: attachment names and custom field values, saved searches, a "search in this project" entry point from the TopBar
- [x] Archive projects & tasks (instead of delete), trash with restore — tasks: soft delete, Project settings → Trash, 30-day purge; projects: Project settings → Archive project, Workspace settings → Archived projects (Restore / Delete permanently)
- [x] Favourite projects + per-user drag-and-drop project order in the sidebar (Favorites group, star toggle, server-side `member_project_prefs`) — follow-up: keyboard reordering
- [~] Task templates and project templates — task templates done (per project: save from a task or Project settings → Templates, "New task from template" from the + Task arrow, sub-tasks, due-in-N-days); project templates todo
- [~] Drag task between projects; move/duplicate task actions — move/duplicate done (context menu, task panel, bulk "Move to project…", API `POST /tasks/{id}/duplicate`); drag & drop between projects todo
- [ ] Workload view (per member, per week) and a Portfolio/overview across projects
- [ ] Project updates/status posts (on track / at risk / off track) — Asana "Status updates"
- [ ] Time tracking (optional)
- [x] Emoji reactions on comments; edit own comments; threaded replies
- [x] Task watchers/subscribers (explicit follow/unfollow, feeds the inbox)
- [~] Undo toast for destructive/bulk actions (Ctrl+Z) — task delete + bulk delete done (toast + Ctrl/Cmd+Z); undo for bulk field edits todo
- [~] Import (CSV, Asana/Trello JSON) and export (CSV/JSON) — project export CSV/JSON and CSV import (preview + column mapping + dry run) done in Project settings → Import / Export; Asana/Trello JSON import and sub-task/parent import todo

## 3. Collaboration & notifications (L)
- [ ] Email notifications (SMTP env config) with digest & per-user preferences
- [x] Browser push / desktop notifications (opt-in) — Profile → Notifications; live inbox events while the tab is hidden, no service worker (so no push when the browser is closed)
- [ ] Presence everywhere: online dots in sidebar members, cursors/avatars on board cards being viewed
- [ ] Activity log per project (who changed what), filterable
- [~] Webhooks + public REST API tokens (personal access tokens) for integrations/agents — personal API keys + MCP server done (`server/src/mcp/`, docs/MCP.md); keys also work on the REST API (`rest_gate`, docs/openapi.yml); workspace agents (Claude / Codex / scripts with their own identity and key, Workspace settings → API & MCP, `server/src/agents.rs`) (U); MCP inbox (`list_inbox`, `mark_read`), activity, task links, cycles and note comments (U); webhooks todo (U: "not needed yet" — next step for agents that react on their own to an assignment / mention)
- [ ] GitHub integration (link PRs/commits by task key `WR-12`)

## 4. Accounts, workspaces & admin (L)
- [ ] Email verification & password reset flow (needs SMTP)
- [ ] OAuth / SSO login (Google, GitHub, OIDC)
- [ ] 2FA (TOTP)
- [x] Workspace invite management UI: list pending invites, revoke (no resend: tokens are stored hashed — revoke and create a new link)
- [x] Delete workspace; leave workspace (no owner role exists, so "transfer ownership" = promote another Admin)
- [ ] Guest/client portal polish: client sees only granted projects, read-only UI without edit affordances
- [ ] Audit log for admins (logins, role changes, deletions)
- [ ] Avatar image upload

## 5. UX polish (L)
- [x] Mobile layout pass (sidebar drawer, task panel full screen, board horizontal snap) — views/TopBar done (board snap columns, table/list at 375px, calendar week agenda, TopBar overflow); sidebar drawer already existed
- [x] Custom hex colour input for projects/labels (existing pale legacy colours aren't in the palette) — `HexColorInput.vue` in project dialog/settings + label colours
- [ ] Empty states with one-click sample actions; first-run onboarding checklist
- [x] Skeleton loaders instead of spinners — workspace/view load (`WorkspaceSkeleton.vue`); the tiny auth-boot spinner in App.vue and button spinners remain
- [x] Optimistic creates (show task instantly, reconcile)
- [~] Virtualised lists for large projects (1k+ tasks) — render caps everywhere (20 per group + Show more), lean snapshot (no descriptions) + gzip/br; true server-side per-group paging deliberately not built (see CHANGELOG 2026-10-03)
- [x] Right-click context menu on board cards & calendar pills (list already has it)
- [x] Timeline: zoom levels (day/week/month), bar labels, dependency arrows
- [ ] Calendar: week view, drag to resize multi-day tasks
- [~] Theme: light/dark/system option done (Profile → Appearance; not in the command palette); accent colour choice still open
- [ ] Accessibility audit (focus order, aria on pickers, reduced motion, contrast)
- [ ] i18n-ready strings, date locale

## 6. Production & operations (L)
- [~] Verify Docker image builds & runs; multi-arch (amd64/arm64) — CI job builds + smoke-tests the image (and an optional amd64+arm64 buildx job); not yet run locally (Docker daemon was down), native release build + smoke test pass. Dockerfile slimmed for Coolify (slim rust image, single Rust stage, no job cap, 4 GB Node heap) — awaiting first successful Coolify deploy
- [x] Automated backups of SQLite (periodic `VACUUM INTO` to /data/backups, retention) + `POST /api/admin/backup` + restore doc
- [x] Off-site copy of each database snapshot to an S3-compatible bucket (`ARNOTES_BACKUP_S3_*`, `server/src/s3.rs`)
- [ ] Step 2: also copy `uploads/` (attachments) to the bucket, incrementally (only new/changed files)
- [x] Structured logging (tracing), request ids, graceful shutdown
- [ ] DB migrations as versioned steps with tests
- [~] Backend integration tests (auth, permissions, PATCH semantics) + frontend e2e smoke (Playwright) — Rust integration tests + Vitest unit tests done; Playwright e2e todo
- [x] CI (GitHub Actions): cargo fmt/clippy/test, vue-tsc, vitest, build image (fmt non-blocking until one `cargo fmt` pass)
- [x] Rate limiting on all write endpoints, not only auth — per-member write bucket (180 burst, 3/s) + stricter PUT /me/password (security::write_rate_limit)
- [x] Metrics/health: `/api/health` + `/api/ready` (DB check); metrics endpoint still todo
- [~] Performance: writer + read-only pool with `state.read/write/write_tx` on the blocking pool (all handlers and background jobs converted, legacy `lock` unused); snapshot pagination/incremental sync todo

## 7. Notes & editor
Contract: `docs/NOTES_SPEC.md`.
- [x] Notes: export as Markdown — one note (note menu → Export as Markdown → `<title>.md`) or all visible notes as a `.zip` (notes list ⋯ → Export all as Markdown); images/files stay links (`lib/noteExport.ts`, `lib/zip.ts`)
- [x] Editor: smart Markdown paste verified by tests (`lib/editor/smartPaste.test.ts`); `*italic*` alone now triggers it
- [x] Notes backend (U): `server/src/notes.rs` — schema + FTS5 index, server-side `#tag` extraction, visibility/edit rules (private/workspace/project), trash/restore/purge (30-day auto purge), note attachments, audience-scoped realtime `note` events — backend agent
- [x] AI proxy (U): `server/src/ai.rs` — OpenAI-compatible streaming `/api/ai/stream` (16 actions) + validated `/api/ai/json` (tags / tasks / title), `/api/ai/config`; employees only, per-member rate limit — backend agent
- [x] AI: per-workspace OpenRouter key + model picker + editable "Improve" prompt (Workspace settings → AI, `ai_settings.rs`); no server-wide env fallback, no key = AI off (U)
- [ ] AI: per-workspace usage limits / cost tracking (L) — deliberately not built (user: "no need to track usage and cost")
- [ ] AI: encrypt stored workspace keys at rest (needs a server secret) (L)
- [x] Notes: delete orphaned note attachments (files no longer referenced by any stored text for > 24 h; hourly, two-phase `unreferenced_since`) — follow-ups agent
- [x] Notes tab frontend (U): `#/notes` three-pane page (tags · list · editor), `#tag` search with prefix expansion + FTS merge, scope chips, visibility/pin/delete/trash, autosave, realtime, AI extras (suggest tags / create tasks), mobile single-pane, sidebar + `g n` + command palette — done; follow-ups below
- [x] ~~Notes: "Summarize" / Suggest tags / Create tasks in the note header~~ — removed 2026-09-30 (AI is "Improve" on a selection only)
- [x] Shared rich text editor (U): `components/editor/RichEditor.vue` + `RichView.vue` (simple preset for tasks/comments with visible toolbar + inline uploads, full preset for notes: tables, code highlighting, block handle, #tags, smart paste, AI preview with accept/undo) — editor agent
- [ ] Editor: drag handle for nested list items + table row/column drag handles (L)
- [ ] Editor: image alignment, captions (L)
- [x] ~~Editor: toolbar AI menu + "Draft from title" in task descriptions~~ — replaced 2026-09-30
- [x] Editor AI simplified (U): the only AI affordance is "Improve" in the selection bubble (notes, task descriptions, comments; members only), streaming in place with a shimmer / fade-in, one undo step, Esc cancels (`lib/editor/aiRewrite.ts`, `useEditorAi.ts`)
- [x] Task description toolbar on top of the text (document variant), comment composers keep it at the bottom
- [ ] Editor AI: undo history for edits made inside the rewritten range *before* an Improve can't be undone past it (unhistoried streaming steps collapse their mapping) (L)
- [x] Notes: live "X is editing" presence (`note_editing` socket message, note audience only); live content drafts intentionally not broadcast (autosave + `note` events reload)
- [ ] Editor: block drag handle inside task descriptions (simple preset, document variant) (L)
- [ ] Docs: add `draft-description` + `note_editing` to `docs/openapi.yml` (documented in CHANGELOG / NOTES_SPEC for now)
- [x] Notes: inline comments (U) — select text → Comment (bubble / Mod+Alt+M), `commentAnchor` mark + `note_comments` table, comments rail (xl) / sheet with resolve · reopen · edit · delete, realtime `note_comment`; viewers comment with a quote only — replies/threads and @mentions + inbox notifications done (U); follow-up: cards aligned with their anchor's height; MCP tools for comments done (`add_note_comment`, `resolve_note_comment`, comments in `get_note`)
