# syntax=docker/dockerfile:1

# ---- Stage 1: build the Vue frontend ---------------------------------------
FROM node:22-alpine AS frontend
WORKDIR /app
COPY package.json package-lock.json ./
RUN npm ci
COPY index.html tsconfig.json vite.config.ts components.json ./
COPY src ./src
RUN npm run build

# ---- Stage 2: build the Rust server (with dependency-layer caching) -------
FROM rust:1-bookworm AS server-deps
WORKDIR /app/server
COPY server/Cargo.toml server/Cargo.lock ./
RUN mkdir -p src \
    && echo "fn main() {}" > src/main.rs \
    && cargo build --release \
    && rm -rf src

FROM rust:1-bookworm AS server
WORKDIR /app/server
COPY server/Cargo.toml server/Cargo.lock ./
COPY --from=server-deps /app/server/target target
COPY server/src ./src
RUN cargo build --release && strip target/release/folio-server

# ---- Stage 3: slim runtime ---------------------------------------------------
FROM debian:bookworm-slim AS runtime
RUN apt-get update \
    && apt-get install -y --no-install-recommends ca-certificates curl \
    && rm -rf /var/lib/apt/lists/* \
    && useradd --system --create-home --uid 10001 folio

WORKDIR /app
COPY --from=server /app/server/target/release/folio-server /app/folio-server
COPY --from=frontend /app/dist /app/dist

# /data holds the SQLite DB and /data/uploads (task attachments, FOLIO_UPLOAD_DIR default).
RUN mkdir -p /data/uploads && chown -R folio:folio /app /data

ENV DATABASE_URL=/data/folio.db \
    PORT=3000 \
    STATIC_DIR=/app/dist \
    FOLIO_SECURE_COOKIE=1 \
    FOLIO_TRUST_PROXY=1 \
    FOLIO_SEED_DEMO=0

VOLUME ["/data"]
EXPOSE 3000

USER folio

HEALTHCHECK --interval=30s --timeout=3s --start-period=10s --retries=3 \
    CMD curl -fsS "http://127.0.0.1:${PORT}/api/ready" || exit 1

CMD ["/app/folio-server"]
