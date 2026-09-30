# Folio roadmap — road to a production-ready Plane/Asana clone

Single source of truth for what is left. Agents: pick items from here, mark them `[~]` (in progress, with
your owner tag) when you start and `[x]` when done, and log the change in `docs/CHANGELOG.md`.
Legend: `[x]` done · `[~]` in progress · `[ ]` todo · (U) = requested by the user · (L) = lead idea.

## 1. User requests (U)
- [x] Big redesign: dense, bold, modern Plane/Linear look; small headers; no subtitles; no "% complete" (U)
- [x] Use shadcn-vue components wherever possible (U)
- [x] Custom project properties (text, number, select, multi-select, date, checkbox, url, person) (U)
- [x] Project icons: bare coloured glyph, no background, bigger icon set (U)
- [x] Docker + docker-compose for Coolify (`Dockerfile`, `docker-compose.yml`, `DEPLOY.md`) (U) — image build still to be verified with Docker running
- [x] Changelog so agents don't redo fixes (`docs/CHANGELOG.md`) (U)
- [x] Everything realtime over websockets; apply task payloads live (U)
- [x] "X is typing…" indicator in comment composer (U)
- [x] Live description (and title) while someone types + "X is editing" indicator (U)
- [x] Rich-text comments with proper formatting (U)
- [x] Description inline, formatting via floating selection toolbar (bubble menu) + "/" block menu (U)
- [x] `@` mention autocomplete in comments and descriptions, limited to people with access to the project (U)
- [x] Inbox as the personal hub replacing My tasks: notification cards (who mentioned/assigned you + message excerpt), Assigned / Mentioned / Created task tabs, manage tasks of any project from there (U)
- [x] Profile settings: change name, avatar colour, password, away/busy status (U)
- [x] Project permissions: access must be granted per project (viewer/editor/admin); clients and employees only see granted projects (U)
- [x] Attachments: upload, drag & drop, paste, previews (U)
- [x] Security audit & hardening (U) — see CHANGELOG security section; backlog: rate-limit PUT /me/password
- [ ] Keep auditing in the browser and improving continuously (U) — ongoing, lead

## 2. Core product gaps (L)
- [x] Multi-select + bulk actions in List/Table; table sort, resize, hide columns; expandable subtasks in List
- [x] Custom workflow states per project (rename/add/reorder statuses, colours, category backlog/unstarted/started/completed/cancelled) — like Plane "States" — editable on Board/List headers + Settings → States; drag-to-reorder states still todo
- [ ] Cycles / sprints (date-boxed, progress burndown) and Modules / milestones
- [x] Task relations: blocks / blocked by / relates to / duplicate of; show on panel, warn when closing blocked
- [x] Task checklist inside description (TipTap task list) + progress on cards/rows and in the task panel
- [ ] Recurring tasks (daily/weekly/monthly) and due-date reminders
- [ ] Estimates (points) as first-class with totals per group/column
- [x] Saved views / custom filters per user (name, filters, grouping, layout), shareable — follow-ups: sidebar list of shared views, reorder
- [ ] Global search endpoint (server-side full text over titles, descriptions, comments — SQLite FTS5)
- [~] Archive projects & tasks (instead of delete), trash with restore — tasks done (soft delete, Project settings → Trash, 30-day purge); projects todo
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
- [ ] Browser push / desktop notifications (opt-in)
- [ ] Presence everywhere: online dots in sidebar members, cursors/avatars on board cards being viewed
- [ ] Activity log per project (who changed what), filterable
- [ ] Webhooks + public REST API tokens (personal access tokens) for integrations/agents
- [ ] GitHub integration (link PRs/commits by task key `WR-12`)

## 4. Accounts, workspaces & admin (L)
- [ ] Email verification & password reset flow (needs SMTP)
- [ ] OAuth / SSO login (Google, GitHub, OIDC)
- [ ] 2FA (TOTP)
- [ ] Workspace invite management UI: list pending invites, revoke, resend
- [ ] Transfer workspace ownership; delete workspace; leave workspace
- [ ] Guest/client portal polish: client sees only granted projects, read-only UI without edit affordances
- [ ] Audit log for admins (logins, role changes, deletions)
- [ ] Avatar image upload

## 5. UX polish (L)
- [ ] Mobile layout pass (sidebar drawer, task panel full screen, board horizontal snap)
- [ ] Custom hex colour input for projects/labels (existing pale legacy colours aren't in the palette)
- [ ] Empty states with one-click sample actions; first-run onboarding checklist
- [ ] Skeleton loaders instead of spinners
- [ ] Optimistic creates (show task instantly, reconcile)
- [ ] Virtualised lists for large projects (1k+ tasks)
- [ ] Right-click context menu on board cards & calendar pills (list already has it)
- [ ] Timeline: dependencies arrows, zoom levels (day/week/month), bar labels
- [ ] Calendar: week view, drag to resize multi-day tasks
- [ ] Theme: system preference option (light/dark/system), accent colour choice
- [ ] Accessibility audit (focus order, aria on pickers, reduced motion, contrast)
- [ ] i18n-ready strings, date locale

## 6. Production & operations (L)
- [~] Verify Docker image builds & runs; multi-arch (amd64/arm64) — CI job builds + smoke-tests the image (and an optional amd64+arm64 buildx job); not yet run locally (Docker daemon was down), native release build + smoke test pass. Dockerfile slimmed for Coolify (slim rust image, single Rust stage, no job cap, 4 GB Node heap) — awaiting first successful Coolify deploy
- [x] Automated backups of SQLite (periodic `VACUUM INTO` to /data/backups, retention) + `POST /api/admin/backup` + restore doc
- [x] Structured logging (tracing), request ids, graceful shutdown
- [ ] DB migrations as versioned steps with tests
- [~] Backend integration tests (auth, permissions, PATCH semantics) + frontend e2e smoke (Playwright) — Rust integration tests + Vitest unit tests done; Playwright e2e todo
- [x] CI (GitHub Actions): cargo fmt/clippy/test, vue-tsc, vitest, build image (fmt non-blocking until one `cargo fmt` pass)
- [ ] Rate limiting on all write endpoints, not only auth
- [x] Metrics/health: `/api/health` + `/api/ready` (DB check); metrics endpoint still todo
- [~] Performance: writer + read-only pool with `state.read/write/write_tx` on the blocking pool (hot paths converted; trash/views/watchers/profile/attachment upload still on legacy `lock`); snapshot pagination/incremental sync todo
