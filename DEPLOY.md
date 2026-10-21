# Deploying Arnotes

Arnotes ships as a single Docker image: the Rust server (axum) serves both the
`/api/*` routes and the built Vue frontend, backed by a SQLite file on a
persistent volume.

Tagged releases (`v*`) also publish a prebuilt image for amd64 and arm64:
`docker pull ghcr.io/avmg20/arnotes:latest` (or `:<version>`). Use it as `image:` in place of
`build:` if you don't want to compile on the server.

## Coolify (recommended) — `docker-compose.coolify.yml`

A compose file tailored for Coolify lives at the repo root: **`docker-compose.coolify.yml`**.
It uses Coolify's magic variables, so domain, HTTPS and WebSockets need zero manual wiring.

1. **Push** this repo to GitHub/GitLab (private is fine — connect it via a Coolify GitHub App or deploy key).
2. In Coolify: **+ New → Resource → (your server) → Git repository** → pick the repo/branch.
3. **Build Pack: Docker Compose**, **Docker Compose Location: `/docker-compose.coolify.yml`**, then *Continue*.
4. On the `arnotes` service set the **Domain** (e.g. `https://arnotes.example.com`) or keep the generated one.
   `SERVICE_FQDN_ARNOTES_3000` routes it to port 3000; `ARNOTES_ORIGIN` is filled from it automatically.
5. **Deploy.** First build takes a few minutes (Rust release build); later builds reuse the dependency cache.
6. Open the domain → **Create an account** → create your workspace → invite your team (Members → Invite).
7. Lock it down: in Coolify → Environment Variables set **`ARNOTES_ALLOW_SIGNUP=0`** and redeploy.
   Invite links keep working; strangers can no longer register.

Checklist after the first deploy:
- Coolify → *Storages* shows the `arnotes-data` volume (database, uploads, `/data/backups`). Add it to your server backups.
- `https://<domain>/api/health` returns `ok` and `/api/ready` returns `ready` (DB reachable).
- Leave `ARNOTES_DEMO=0` (default). Only set `1` on a throwaway demo instance — see "Demo instance" below.
- If you put Cloudflare (proxied, orange cloud) in front of Coolify, set `ARNOTES_TRUST_PROXY=2`.

The generic `docker-compose.yml` below also works on Coolify (and locally); the Coolify file just
pre-wires the domain/origin and production defaults.

## Coolify (generic compose)

1. In Coolify, create a **new resource → Docker Compose**, pointing at this
   git repository (it will pick up `docker-compose.yml` at the repo root).
2. Set a **domain** for the `arnotes` service on port `3000`. Coolify reads the
   `SERVICE_FQDN_ARNOTES_3000` convention referenced in `docker-compose.yml` and
   wires up its Traefik proxy automatically — HTTPS and WebSocket upgrades
   (used by `/api/ws`) work out of the box, no extra config needed.
3. Set environment variables on the resource as needed (all optional, sane
   defaults shown). Only variables listed under `environment:` in the compose
   file reach the container; for the ones marked *(not in compose)*, add a line
   there to change the default:
   - `ARNOTES_DEMO` — `0` (default in Docker) starts with an empty database and
     never seeds or touches existing data. `1` makes this a demo instance —
     see "Demo instance" below. Never enable it on an instance with real data.
   - `ARNOTES_SECURE_COOKIE` *(not in compose)* — `1` (Dockerfile default) marks the session cookie `Secure`
     and sends HSTS, which requires HTTPS. Keep this at `1` behind Coolify's
     proxy. (Unset = auto: secure when the trusted proxy reports
     `X-Forwarded-Proto: https`.)
   - `ARNOTES_TRUST_PROXY` — `1` (default) = one reverse proxy
     (Traefik) in front; its `X-Forwarded-For`/`-Host`/`-Proto` are trusted for
     rate limiting and Origin checks. Use `2` if there is another proxy (e.g.
     Cloudflare) in front of Traefik, `0` if the container is exposed directly.
   - `ARNOTES_ORIGIN` — comma-separated extra allowed origins, e.g.
     `https://arnotes.example.com`. Normally not needed: a request whose
     `Origin` matches the `Host` it was sent to is always allowed. Set it if
     state-changing requests fail with `403 Cross-origin request blocked`.
   - `ARNOTES_ALLOW_SIGNUP` — `1` (default) allows public registration; `0`
     makes the instance invite-only (people can still register through an
     invite link).
   - `ARNOTES_MAX_UPLOAD_MB` *(not in compose)* — per-file limit for task and note attachments, default `25`.
     If you put another proxy in front with its own body-size limit (e.g. nginx
     `client_max_body_size`), raise it to at least this value + 1 MB.
   - `ARNOTES_UPLOAD_DIR` *(not in compose)* — where attachment files are stored. Defaults to
     `uploads/` next to the database, i.e. `/data/uploads` on the same volume.
   - `ARNOTES_ADMIN_EMAILS` — comma-separated emails that may open the instance
     admin page (`#/admin`); empty = the first account created on the instance. The admin page
     downloads and restores the whole database, so on a fresh instance with sign-up open, register
     your own account **before** exposing it (the server logs a warning at start while no account
     exists and this is unset), or pin it to your address here.
   - AI writing assistant (optional, off by default; "Improve" on selected text in
     notes, task descriptions and comments) has **no env config**: workspace Admins
     add an **OpenRouter key and model under Workspace settings → AI** (the server
     must be able to reach `https://openrouter.ai`; the key is stored in the
     database, so it is also in backups). A workspace without a key has no AI. Only
     workspace Admins/Members can use AI; prompts and keys are never logged. Each
     member gets 30 requests/minute. If a reverse proxy buffers responses, make sure
     `/api/ai/stream` is not buffered (Arnotes sends `X-Accel-Buffering: no` for nginx).
4. Deploy. Coolify builds the image from the root `Dockerfile` and starts the
   `arnotes` service with a named volume (`arnotes-data`) mounted at `/data`.

## Running locally

```sh
docker compose up --build
```

Uncomment the `ports:` block in `docker-compose.yml` first (it's commented
out by default since Coolify handles routing itself) to reach the app at
<http://localhost:3000>.

## Demo instance

Set `ARNOTES_DEMO=1` to run this deployment as a public demo. On **every** server start (so on every
deploy/restart) it wipes the database file and the uploads directory completely and reseeds the
"Studio North" demo workspace fresh — nothing ever accumulates, and a redeploy is all it takes to
reset a demo that's been messed with. All changes are allowed for the demo accounts (there is no
special protection against editing/deleting demo data — a redeploy wipes it anyway).

Seeded accounts, all with password `arnotes-demo`:
- `olivia@arnotes.team` — team member (workspace Admin)
- `client@arnotes.team` — client (viewer-only on a couple of projects)

The frontend's sign-in screen shows "Preview the demo as Team member · Client" links whenever
`GET /api/auth/config` reports `demo: true`.

Never set `ARNOTES_DEMO=1` on an instance that holds real data — the wipe is unconditional and
happens on every start.

## Data and backups

All persistent state lives in the `arnotes-data` volume (`/data`):

| Path | What |
| --- | --- |
| `/data/arnotes.db` (+ `-wal`/`-shm`) | SQLite database (WAL mode) |
| `/data/uploads/` | task attachments, named by random keys — the DB maps them to filenames |
| `/data/backups/` | automatic database snapshots (`arnotes-YYYYMMDD-HHMM.db`) |

### Automatic database backups

The server takes an online, consistent snapshot with SQLite `VACUUM INTO` while it keeps
serving requests:

| Env var | Default | Meaning |
| --- | --- | --- |
| `ARNOTES_BACKUP_INTERVAL_HOURS` | `24` | hours between snapshots; `0` disables the schedule. The schedule survives restarts (first run when the newest snapshot is one interval old). |
| `ARNOTES_BACKUP_KEEP` | `7` | keep the N newest `arnotes-*.db` files; `0` = never prune |
| `ARNOTES_BACKUP_DIR` | `/data/backups` | target directory (default: `backups/` next to the DB) |
| `ARNOTES_BACKUP_S3_ENDPOINT` | – | off-site copy (all four `ARNOTES_BACKUP_S3_*` below set = on): S3-compatible endpoint, e.g. `s3.eu-central-003.backblazeb2.com` (`https://` assumed) |
| `ARNOTES_BACKUP_S3_BUCKET` | – | bucket name (private) |
| `ARNOTES_BACKUP_S3_ACCESS_KEY_ID` | – | Backblaze: *keyID*; R2/AWS: access key id |
| `ARNOTES_BACKUP_S3_SECRET_ACCESS_KEY` | – | Backblaze: *applicationKey*; R2/AWS: secret access key |
| `ARNOTES_BACKUP_S3_REGION` | from endpoint | region for signing; `s3.<region>.…` endpoints give it, otherwise `auto` (R2) |
| `ARNOTES_BACKUP_S3_PREFIX` | `arnotes/` | key prefix: objects are `<prefix>arnotes-YYYYMMDD-HHMM.db` |

Every snapshot (scheduled and `POST /api/admin/backup`) is also uploaded once to that bucket (3 tries, logged; a failed upload
never fails the local backup). Arnotes never deletes remote copies: set a lifecycle rule on the bucket (Backblaze: *Lifecycle
Settings* → keep prior versions / delete after N days). Only the database is copied; the `uploads` directory (attachments)
is not yet (planned: step 2).
| `ARNOTES_ADMIN_EMAILS` | *(unset)* | comma-separated instance admins who may trigger a backup; unset = the first account created on the instance |

Trigger one on demand (instance admin, signed in; rate limited):

```sh
curl -X POST -H 'Content-Type: application/json' -b 'arnotes_session=…' https://arnotes.example.com/api/admin/backup
# → {"file":"arnotes-20260929-2130.db","bytes":249856,"pruned":0}
```

Snapshots live on the **same volume**, so they protect against bad writes/mistakes, not against
losing the disk: copy `/data/backups` (and `/data/uploads`) off the server too, e.g. with Coolify's
volume backups or:

```sh
docker run --rm -v arnotes-data:/data -v "$PWD":/backup debian:bookworm-slim \
  tar czf /backup/arnotes-backup.tar.gz -C /data backups uploads
```

**Attachments are not inside the database snapshot.** Back up `/data/uploads` together with the
snapshots. Files missing on restore just 404; unreferenced files are removed at startup.

### Restore

**From the app (easiest):** Profile → **Admin** (only for instance admins: the emails in `ARNOTES_ADMIN_EMAILS`, or the
first account when that is empty) lists the backups with *Download* and *Restore*, has *Back up now* and *Restore from
file…* (upload a `.db`). Every restore asks for confirmation, checks the file (SQLite, `quick_check`, Arnotes tables), parks
it as `/data/arnotes-restore-pending.db` and restarts the server; on start the current database is saved as
`backups/arnotes-pre-restore-<stamp>.db` (listed, never pruned — restore it to undo) and the backup takes its place. The
restart relies on `restart: unless-stopped` (both compose files). Restores are disabled on a demo instance.

**By hand:**

1. Stop the app (`docker compose stop arnotes`, or *Stop* in Coolify). Graceful shutdown checkpoints
   the WAL, so `/data/arnotes.db` is self-contained afterwards.
2. In the volume, move the live DB aside and put the snapshot in its place — and delete stale
   sidecars, they belong to the old DB:
   ```sh
   docker run --rm -v arnotes-data:/data debian:bookworm-slim sh -c '
     cd /data && mkdir -p pre-restore && mv arnotes.db* pre-restore/ 2>/dev/null;
     cp backups/arnotes-20260929-2130.db arnotes.db && chown 10001:10001 arnotes.db'
   ```
3. (Optional) restore `/data/uploads` from the same point in time.
4. Start the app and check `GET /api/ready`. Sessions from after the snapshot are gone, so people
   may have to sign in again. Remove `pre-restore/` once everything looks right.

## Health, logs, shutdown

- `GET /api/health` → `200 ok` (cheap liveness, no DB access).
- `GET /api/ready` → `200 ready` when the database answers a query, `503` otherwise or while
  shutting down. Used by the Docker `HEALTHCHECK` and both compose files.
- Logs are structured (`tracing`): `RUST_LOG` sets the filter (default `info`, e.g.
  `RUST_LOG=arnotes_server=debug,info`; not in the compose files — add it there to change it). Every
  request is logged once with method, path (invite tokens redacted, no query strings, no headers or
  cookies), status, latency and a request id (`x-request-id`: taken from the proxy/client or
  generated, echoed on the response). Health/ready probes are not logged.
- `docker stop` (SIGTERM) / Ctrl+C shuts down gracefully: stop accepting, finish in-flight
  requests, close websockets with `1001` (clients reconnect automatically), checkpoint the WAL.
  The compose files give it `stop_grace_period: 20s`.
- `ARNOTES_DB_READERS` (default 8): size of the read-only SQLite connection pool (writes go through
  a single writer connection).

## Production checklist (security)

- Serve over HTTPS only (Coolify/Traefik does this) and keep
  `ARNOTES_SECURE_COOKIE=1`, `ARNOTES_TRUST_PROXY=1`.
- Keep `ARNOTES_DEMO=0` (default). It's an all-or-nothing switch: `1` wipes the whole database and
  uploads directory on every start and reseeds the demo workspace — never enable it on an instance
  with real data. See "Demo instance" above.
- Decide on `ARNOTES_ALLOW_SIGNUP`: `0` for a private team instance (members
  join through invite links created by a workspace Admin).
- No secrets are baked into the image; all configuration is via env vars.
  The container runs as the non-root `arnotes` user with all capabilities
  dropped (`cap_drop: ALL`, `no-new-privileges`).
- Sessions are stored server-side in SQLite (`sessions` table, SHA-256 of the
  token only): 7-day idle timeout, 30-day absolute lifetime, survive
  restarts. Changing a password signs out all other sessions. To force
  everyone out: `DELETE FROM sessions;`.
- The server sends CSP, HSTS (when secure), `X-Frame-Options: DENY`,
  `nosniff`, `Referrer-Policy: same-origin` and `Permissions-Policy` itself;
  no proxy configuration is required. Login/registration are rate limited per
  client IP and per email (in memory, reset on restart).
- Copy `/data/backups` + `/data/uploads` off the server regularly (see above); backups contain password hashes
  and session hashes, so store it like a secret.
