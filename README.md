# Folio

A lightweight Asana-style workspace built with Vue, Rust, and SQLite. Projects, people, and tasks are stored locally in `server/folio.db` by default.

## Run locally

In two terminals:

```sh
cd server && cargo run
```

```sh
npm install && npm run dev
```

Open http://localhost:5173. The database and demo workspace are created on the first start. Sign in as `olivia@folio.team` with password `folio-demo` for the employee view. A client preview account and API details are documented in [server/README.md](server/README.md).

## Production build

```sh
npm run build
cd server && cargo run --release
```

The Rust server serves the built Vue app at http://localhost:3001. Set `DATABASE_URL` to choose a SQLite file and `PORT` to change the server port.
