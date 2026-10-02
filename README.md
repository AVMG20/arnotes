# Arnotes

Fast, realtime, self-hosted project management — a Plane / Asana-style workspace built with **Rust (axum) + SQLite** and **Vue 3**. MIT licensed.

- **Five views** over the same tasks: List, Board, Table, Calendar, Timeline — with filters, grouping, bulk edits and saved views
- **Custom workflows**: per-project states (edit columns right on the board) and typed custom properties
- **Realtime**: presence, "is typing…", live description drafts, instant updates over WebSockets
- **Inbox**: mentions, assignments, replies and status changes with message context
- **Rich tasks**: rich-text descriptions, checklists, sub-tasks, relations (blocks / relates / duplicate), attachments, comments with reactions and threads, watchers
- **Access control**: workspaces, per-project roles (admin / editor / viewer), client accounts, invite links
- **Production-ready**: hashed DB sessions, CSRF/Origin checks, rate limits, strict CSP, automatic backups, health checks, graceful shutdown

## Deploy

One container, one volume. See **[DEPLOY.md](DEPLOY.md)** — including a ready-made Coolify file (`docker-compose.coolify.yml`).

```sh
docker compose up -d --build   # uncomment the ports: block in docker-compose.yml for http://localhost:3000
```

## Develop

```sh
cd server && cargo run          # API on http://localhost:3001
npm install && npm run dev      # web app on http://localhost:5173 (proxies /api)
```

Start the server with `ARNOTES_DEMO=1` to get the demo workspace (wiped and reseeded on every start). Tests: `cd server && cargo test`, `npm test`.

Docs: [API (OpenAPI)](docs/openapi.yml) · [MCP / Claude Code](docs/MCP.md) · [Changelog](docs/CHANGELOG.md) · [Roadmap](docs/ROADMAP.md)

## License

[MIT](LICENSE)
