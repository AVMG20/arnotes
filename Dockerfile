# Lean multi-stage build: small base images and no duplicated Rust target dir between stages,
# so it fits on small Coolify servers. Cargo uses all CPU cores by default; pass the build arg
# CARGO_BUILD_JOBS=<n> only to limit memory on tiny servers.

# ---- Stage 1: build the Vue frontend ---------------------------------------
FROM node:22-alpine AS frontend
WORKDIR /app
COPY package.json package-lock.json ./
RUN npm ci --no-audit --no-fund
COPY index.html tsconfig.json vite.config.ts components.json ./
COPY src ./src
# Give vue-tsc + Vite plenty of heap (the default ~2 GB can run out on the type-check).
RUN NODE_OPTIONS=--max-old-space-size=4096 npm run build

# ---- Stage 2: build the Rust server -----------------------------------------
# rust:slim still ships gcc + libc6-dev, which the bundled SQLite (rusqlite) needs.
FROM rust:1-slim-bookworm AS server
ARG CARGO_BUILD_JOBS
ENV CARGO_TERM_COLOR=never
WORKDIR /app/server
# Dependencies first (cached layer as long as Cargo.toml/Cargo.lock don't change).
COPY server/Cargo.toml server/Cargo.lock ./
RUN mkdir -p src && echo "fn main() {}" > src/main.rs \
    && cargo build --release --locked ${CARGO_BUILD_JOBS:+--jobs $CARGO_BUILD_JOBS} \
    && cargo clean --release --locked -p arnotes-server \
    && rm -rf src
COPY server/src ./src
# Touch so cargo never mistakes the real sources for the placeholder it already built (COPY keeps
# the checkout's mtimes, which can be older than the placeholder build).
RUN touch src/main.rs \
    && cargo build --release --locked ${CARGO_BUILD_JOBS:+--jobs $CARGO_BUILD_JOBS} \
    && strip target/release/arnotes-server \
    && cp target/release/arnotes-server /arnotes-server \
    && rm -rf target

# ---- Stage 3: slim runtime ---------------------------------------------------
FROM debian:bookworm-slim AS runtime
RUN apt-get update \
    && apt-get install -y --no-install-recommends ca-certificates curl \
    && rm -rf /var/lib/apt/lists/* \
    && useradd --system --create-home --uid 10001 arnotes

WORKDIR /app
COPY --from=server /arnotes-server /app/arnotes-server
COPY --from=frontend /app/dist /app/dist

# /data holds the SQLite DB and /data/uploads (task attachments, ARNOTES_UPLOAD_DIR default).
RUN mkdir -p /data/uploads && chown -R arnotes:arnotes /app /data

ENV DATABASE_URL=/data/arnotes.db \
    PORT=3000 \
    STATIC_DIR=/app/dist \
    ARNOTES_SECURE_COOKIE=1 \
    ARNOTES_TRUST_PROXY=1 \
    ARNOTES_DEMO=0

# Hand freed memory back to the OS. Every password check (argon2) allocates ~19 MB; with glibc's
# defaults each one stays in the process for good (one arena per thread), so a handful of logins
# pushed a 16 MB server past 200 MB. Large blocks are now mmap'd and unmapped on free.
ENV MALLOC_ARENA_MAX=2 \
    MALLOC_MMAP_THRESHOLD_=131072 \
    MALLOC_TRIM_THRESHOLD_=131072

VOLUME ["/data"]
EXPOSE 3000

USER arnotes

HEALTHCHECK --interval=30s --timeout=3s --start-period=10s --retries=3 \
    CMD curl -fsS "http://127.0.0.1:${PORT}/api/ready" || exit 1

CMD ["/app/arnotes-server"]
