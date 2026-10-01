// Security plumbing: DB-backed sessions, login/register rate limiting, CSRF / Origin checks
// (incl. the websocket upgrade), security + cache headers, and input validation helpers.
//
// Configuration (all optional):
//   ARNOTES_SECURE_COOKIE = 1 | 0     force the `Secure` cookie flag (+ HSTS) on/off. Unset: auto,
//                                   i.e. on when a trusted proxy reports `X-Forwarded-Proto: https`.
//   ARNOTES_TRUST_PROXY   = 0 | 1 | N number of reverse-proxy hops whose X-Forwarded-* headers are
//                                   trusted (Coolify/Traefik = 1). Default 0 = use the socket peer.
//   ARNOTES_ORIGIN        = https://a.example,https://b.example  extra allowed Origins. Requests whose
//                                   Origin host equals the request Host are always allowed.
//   ARNOTES_ALLOW_SIGNUP  = 1 | 0     public registration (default 1). With 0, registering needs a
//                                   valid invite token.
use axum::{
    extract::{ConnectInfo, Request, State},
    http::{header, HeaderMap, HeaderName, HeaderValue, Method, StatusCode},
    middleware::Next,
    response::{IntoResponse, Response},
    Json,
};
use rand_core::{OsRng, RngCore};
use rusqlite::{params, Connection, OptionalExtension};
use sha2::{Digest, Sha256};
use std::{
    collections::HashMap,
    env,
    net::{IpAddr, Ipv4Addr, SocketAddr},
    sync::{Mutex, OnceLock},
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};

use crate::ApiError;

// ---------------------------------------------------------------------------------------------
// Configuration
// ---------------------------------------------------------------------------------------------
pub struct Config {
    pub secure_cookie: Option<bool>,
    pub trust_proxy_hops: usize,
    pub allowed_origins: Vec<String>,
    pub allow_signup: bool,
}

pub fn config() -> &'static Config {
    static CONFIG: OnceLock<Config> = OnceLock::new();
    CONFIG.get_or_init(|| {
        let flag = |name: &str| env::var(name).ok().map(|v| v.trim().to_ascii_lowercase()).filter(|v| !v.is_empty());
        let secure_cookie = flag("ARNOTES_SECURE_COOKIE").map(|v| matches!(v.as_str(), "1" | "true" | "yes" | "on"));
        let trust_proxy_hops = match flag("ARNOTES_TRUST_PROXY").as_deref() {
            None | Some("0") | Some("false") | Some("no") | Some("off") => 0,
            Some("true") | Some("yes") | Some("on") => 1,
            Some(n) => n.parse().unwrap_or(1),
        };
        let allowed_origins = env::var("ARNOTES_ORIGIN").unwrap_or_default().split(',')
            .map(normalize_origin).filter(|o| !o.is_empty()).collect();
        let allow_signup = flag("ARNOTES_ALLOW_SIGNUP").map(|v| !matches!(v.as_str(), "0" | "false" | "no" | "off")).unwrap_or(true);
        Config { secure_cookie, trust_proxy_hops, allowed_origins, allow_signup }
    })
}

fn normalize_origin(origin: &str) -> String { origin.trim().trim_end_matches('/').to_ascii_lowercase() }

// ---------------------------------------------------------------------------------------------
// Small crypto helpers
// ---------------------------------------------------------------------------------------------
fn now() -> i64 { SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_secs() as i64).unwrap_or(0) }

pub fn sha256_hex(input: &str) -> String {
    Sha256::digest(input.as_bytes()).iter().map(|b| format!("{b:02x}")).collect()
}

/// 256-bit random token, hex encoded (64 chars).
pub fn random_token() -> String {
    let mut bytes = [0u8; 32];
    OsRng.fill_bytes(&mut bytes);
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

fn is_token(token: &str) -> bool { token.len() == 64 && token.bytes().all(|b| b.is_ascii_hexdigit()) }

/// Constant-time equality for two hex digests (avoids early-exit timing differences).
pub fn digest_eq(a: &str, b: &str) -> bool {
    a.len() == b.len() && a.bytes().zip(b.bytes()).fold(0u8, |acc, (x, y)| acc | (x ^ y)) == 0
}

// ---------------------------------------------------------------------------------------------
// Sessions (table `sessions`, token stored as SHA-256)
// ---------------------------------------------------------------------------------------------
pub const SESSION_COOKIE: &str = "arnotes_session";
/// Idle timeout: a session unused for this long expires. Renewed (sliding) on use.
pub const SESSION_IDLE_SECS: i64 = 7 * 24 * 3600;
/// Absolute lifetime; also the cookie Max-Age, so the cookie never outlives the server session.
pub const SESSION_MAX_SECS: i64 = 30 * 24 * 3600;
/// Only write `last_seen`/`expires_at` back this often, to keep reads cheap.
const SESSION_TOUCH_SECS: i64 = 10 * 60;

#[derive(Clone, Copy, Debug)]
pub struct SessionInfo { pub member_id: i64, pub group_id: Option<i64> }

pub fn configure_connection(db: &Connection) -> rusqlite::Result<()> {
    db.busy_timeout(Duration::from_secs(5))?;
    db.execute_batch("PRAGMA foreign_keys = ON;")
}

pub fn init_schema(db: &Connection) -> rusqlite::Result<()> {
    db.execute_batch(
        r#"
        CREATE TABLE IF NOT EXISTS sessions (
          token_hash TEXT PRIMARY KEY,
          member_id INTEGER NOT NULL REFERENCES members(id) ON DELETE CASCADE,
          group_id INTEGER REFERENCES groups(id) ON DELETE SET NULL,
          created_at INTEGER NOT NULL,
          last_seen INTEGER NOT NULL,
          expires_at INTEGER NOT NULL
        );
        CREATE INDEX IF NOT EXISTS idx_sessions_member ON sessions(member_id);
        CREATE INDEX IF NOT EXISTS idx_sessions_expires ON sessions(expires_at);
        "#,
    )?;
    purge_expired_sessions(db)?;
    Ok(())
}

/// Creates a session and returns the raw token (only its hash is stored).
pub fn create_session(db: &Connection, member_id: i64, group_id: Option<i64>) -> rusqlite::Result<String> {
    let token = random_token();
    let t = now();
    db.execute(
        "INSERT INTO sessions(token_hash,member_id,group_id,created_at,last_seen,expires_at) VALUES(?,?,?,?,?,?)",
        params![sha256_hex(&token), member_id, group_id, t, t, t + SESSION_IDLE_SECS],
    )?;
    Ok(token)
}

/// Resolves a valid session; slides its idle expiry (capped at the absolute lifetime).
/// (Handlers use `peek_session` on a reader + `touch_session` on the writer instead.)
#[allow(dead_code)]
pub fn lookup_session(db: &Connection, token: &str) -> rusqlite::Result<Option<SessionInfo>> {
    if !is_token(token) { return Ok(None); }
    let hash = sha256_hex(token);
    let t = now();
    let row: Option<(i64, Option<i64>, i64, i64)> = db.query_row(
        "SELECT member_id,group_id,created_at,last_seen FROM sessions WHERE token_hash=? AND expires_at>? AND created_at>?",
        params![hash, t, t - SESSION_MAX_SECS],
        |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)),
    ).optional()?;
    let Some((member_id, group_id, created_at, last_seen)) = row else { return Ok(None) };
    if t - last_seen > SESSION_TOUCH_SECS {
        let expires = (t + SESSION_IDLE_SECS).min(created_at + SESSION_MAX_SECS);
        db.execute("UPDATE sessions SET last_seen=?,expires_at=? WHERE token_hash=?", params![t, expires, hash])?;
    }
    Ok(Some(SessionInfo { member_id, group_id }))
}

/// Read-only variant of `lookup_session` for reader connections: returns the session plus whether
/// its sliding expiry is due for a `touch_session` (done separately on the writer).
pub fn peek_session(db: &Connection, token: &str) -> rusqlite::Result<Option<(SessionInfo, bool)>> {
    if !is_token(token) { return Ok(None); }
    let t = now();
    let row: Option<(i64, Option<i64>, i64)> = db.query_row(
        "SELECT member_id,group_id,last_seen FROM sessions WHERE token_hash=? AND expires_at>? AND created_at>?",
        params![sha256_hex(token), t, t - SESSION_MAX_SECS],
        |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
    ).optional()?;
    Ok(row.map(|(member_id, group_id, last_seen)| (SessionInfo { member_id, group_id }, t - last_seen > SESSION_TOUCH_SECS)))
}

/// Slides a session's idle expiry (capped at the absolute lifetime).
pub fn touch_session(db: &Connection, token: &str) -> rusqlite::Result<()> {
    if !is_token(token) { return Ok(()); }
    let t = now();
    db.execute("UPDATE sessions SET last_seen=?1, expires_at=MIN(?1+?2, created_at+?3) WHERE token_hash=?4",
        params![t, SESSION_IDLE_SECS, SESSION_MAX_SECS, sha256_hex(token)])?;
    Ok(())
}

pub fn set_session_group(db: &Connection, token: &str, group_id: Option<i64>) -> rusqlite::Result<bool> {
    if !is_token(token) { return Ok(false); }
    Ok(db.execute("UPDATE sessions SET group_id=? WHERE token_hash=?", params![group_id, sha256_hex(token)])? > 0)
}

pub fn delete_session(db: &Connection, token: &str) -> rusqlite::Result<()> {
    if is_token(token) { db.execute("DELETE FROM sessions WHERE token_hash=?", [sha256_hex(token)])?; }
    Ok(())
}

/// Signs a member out everywhere (use after a password change / account disable).
#[allow(dead_code)]
pub fn revoke_member_sessions(db: &Connection, member_id: i64, keep_token: Option<&str>) -> rusqlite::Result<usize> {
    let keep = keep_token.map(sha256_hex).unwrap_or_default();
    db.execute("DELETE FROM sessions WHERE member_id=? AND token_hash<>?", params![member_id, keep])
}

pub fn purge_expired_sessions(db: &Connection) -> rusqlite::Result<usize> {
    let t = now();
    db.execute("DELETE FROM sessions WHERE expires_at<=? OR created_at<=?", params![t, t - SESSION_MAX_SECS])
}

pub fn cookie_token(headers: &HeaderMap) -> Option<&str> {
    headers.get_all(header::COOKIE).iter()
        .filter_map(|v| v.to_str().ok())
        .flat_map(|v| v.split(';'))
        .find_map(|part| part.trim().strip_prefix("arnotes_session="))
        .filter(|t| !t.is_empty())
}

/// True when the request reached us over HTTPS (explicit config, or a trusted proxy says so).
pub fn is_https(headers: &HeaderMap) -> bool {
    let cfg = config();
    if let Some(forced) = cfg.secure_cookie { return forced; }
    cfg.trust_proxy_hops > 0 && headers.get("x-forwarded-proto").and_then(|v| v.to_str().ok())
        .and_then(|v| v.split(',').next_back()).is_some_and(|v| v.trim().eq_ignore_ascii_case("https"))
}

pub fn session_cookie(token: &str, headers: &HeaderMap) -> String {
    let secure = if is_https(headers) { "; Secure" } else { "" };
    format!("{SESSION_COOKIE}={token}; HttpOnly; SameSite=Lax; Path=/; Max-Age={SESSION_MAX_SECS}{secure}")
}

pub fn clear_session_cookie(headers: &HeaderMap) -> String {
    let secure = if is_https(headers) { "; Secure" } else { "" };
    format!("{SESSION_COOKIE}=; HttpOnly; SameSite=Lax; Path=/; Max-Age=0{secure}")
}

// ---------------------------------------------------------------------------------------------
// Client IP + rate limiting (in-memory token buckets)
// ---------------------------------------------------------------------------------------------
#[derive(Clone, Copy, Debug)]
pub struct ClientIp(pub IpAddr);

fn client_ip(headers: &HeaderMap, peer: Option<IpAddr>) -> IpAddr {
    let peer = peer.unwrap_or(IpAddr::V4(Ipv4Addr::UNSPECIFIED));
    let hops = config().trust_proxy_hops;
    if hops == 0 { return peer; }
    let chain: Vec<IpAddr> = headers.get_all("x-forwarded-for").iter()
        .filter_map(|v| v.to_str().ok())
        .flat_map(|v| v.split(','))
        .filter_map(|s| s.trim().parse().ok())
        .collect();
    // Each trusted proxy appends the address it saw; the Nth entry from the right is the client.
    if chain.len() >= hops { chain[chain.len() - hops] } else { chain.first().copied().unwrap_or(peer) }
}

struct Bucket { tokens: f64, last: Instant, capacity: f64, per_sec: f64 }

pub struct RateLimiter { buckets: Mutex<HashMap<String, Bucket>> }

impl RateLimiter {
    /// Takes one token from `key`'s bucket. Err(seconds until a token is available).
    pub fn hit(&self, key: &str, capacity: f64, per_sec: f64) -> Result<(), u64> {
        let mut map = self.buckets.lock().unwrap_or_else(|e| e.into_inner());
        if map.len() > 100_000 { Self::purge_locked(&mut map); }
        let now = Instant::now();
        let b = map.entry(key.to_string()).or_insert(Bucket { tokens: capacity, last: now, capacity, per_sec });
        b.tokens = (b.tokens + now.duration_since(b.last).as_secs_f64() * b.per_sec).min(b.capacity);
        b.last = now;
        if b.tokens >= 1.0 { b.tokens -= 1.0; Ok(()) } else { Err(((1.0 - b.tokens) / b.per_sec).ceil().max(1.0) as u64) }
    }
    pub fn reset(&self, key: &str) {
        self.buckets.lock().unwrap_or_else(|e| e.into_inner()).remove(key);
    }
    fn purge_locked(map: &mut HashMap<String, Bucket>) {
        let now = Instant::now();
        map.retain(|_, b| b.tokens + now.duration_since(b.last).as_secs_f64() * b.per_sec < b.capacity);
    }
    pub fn purge(&self) { Self::purge_locked(&mut self.buckets.lock().unwrap_or_else(|e| e.into_inner())); }
}

pub fn limiter() -> &'static RateLimiter {
    static LIMITER: OnceLock<RateLimiter> = OnceLock::new();
    LIMITER.get_or_init(|| RateLimiter { buckets: Mutex::new(HashMap::new()) })
}

pub fn too_many(retry_after: u64) -> ApiError {
    ApiError(StatusCode::TOO_MANY_REQUESTS, format!("Too many attempts. Try again in {retry_after} seconds."))
}

/// Login: 30 attempts burst / 1 per 3 s per IP, and 10 attempts burst / 1 per minute per email.
pub fn check_login_rate(ip: IpAddr, email: &str) -> Result<(), ApiError> {
    limiter().hit(&format!("login-ip:{ip}"), 30.0, 1.0 / 3.0).map_err(too_many)?;
    limiter().hit(&format!("login-email:{email}"), 10.0, 1.0 / 60.0).map_err(too_many)?;
    Ok(())
}
pub fn login_succeeded(email: &str) { limiter().reset(&format!("login-email:{email}")); }

/// Registration: 5 burst / 1 per 5 minutes per IP.
pub fn check_register_rate(ip: IpAddr) -> Result<(), ApiError> {
    limiter().hit(&format!("register-ip:{ip}"), 5.0, 1.0 / 300.0).map_err(too_many)
}

/// Writes (every non-GET `/api` request of a signed-in member): 180 burst, refilled at 3/s
/// (= 180 per minute sustained) per member and database. Generous for humans and the UI's
/// optimistic edits/bulk actions, still a hard ceiling for scripts and stolen sessions.
/// Sized for note autosave (NoteEditor.vue: one PATCH per 600 ms typing pause, serialized, so at
/// most ~1.7/s per open note): 3/s leaves headroom for a second tab/note or task edits at the
/// same time without ever draining the burst, which only absorbs bulk actions.
const WRITE_BURST: f64 = 180.0;
const WRITE_PER_SEC: f64 = 3.0;
/// Password changes: 5 burst, then 1 per minute per member (guessing the current password).
const PASSWORD_BURST: f64 = 5.0;
const PASSWORD_PER_SEC: f64 = 1.0 / 60.0;

pub fn too_many_requests(retry_after: u64) -> Response {
    let mut res = ApiError(StatusCode::TOO_MANY_REQUESTS, format!("Too many requests. Try again in {retry_after} seconds.")).into_response();
    if let Ok(v) = HeaderValue::from_str(&retry_after.to_string()) { res.headers_mut().insert(header::RETRY_AFTER, v); }
    res
}

/// `/api` middleware (after `api_guard`): per-member write rate limit → 429 `{error}` with
/// `Retry-After`. Reads, websocket upgrades and unauthenticated requests (login/register have
/// their own limits; everything else is a 401) are not counted. The key includes the database
/// path so several instances in one process (tests) never share buckets.
pub async fn write_rate_limit(State(state): State<crate::AppState>, req: Request, next: Next) -> Response {
    if !matches!(*req.method(), Method::GET | Method::HEAD | Method::OPTIONS) {
        if let Ok(session) = crate::session_info(&state, req.headers()) {
            // A script's API key gets its own bucket, so an import can't lock its owner out of the UI.
            let via = crate::mcp::tokens::api_key(req.headers()).map(|k| sha256_hex(k)[..16].to_string()).unwrap_or_default();
            let key = format!("write:{}:{}:{via}", state.db.path().display(), session.member_id);
            if let Err(retry) = limiter().hit(&key, WRITE_BURST, WRITE_PER_SEC) { return too_many_requests(retry); }
        }
    }
    next.run(req).await
}

/// Defence in depth: every `/api` route needs a valid session unless it is on this public list, so a
/// handler that forgets its own auth check still can't serve data to anonymous callers. Handlers keep
/// their own checks (workspace membership, project roles) — this only rejects "not signed in".
pub async fn require_session(State(state): State<crate::AppState>, req: Request, next: Next) -> Response {
    let path = req.uri().path();
    let path = path.strip_prefix("/api").unwrap_or(path);
    let public = matches!(path, "/auth/config" | "/auth/register" | "/auth/login" | "/auth/logout" | "/auth/me" | "/health" | "/ready" | "/ws")
        || (path.starts_with("/invites/") && !path.ends_with("/accept"));
    // API keys get their own allowlist and scope checks (mcp/tokens.rs), public routes included:
    // a key must never reach sign-in, invites or the websocket.
    if crate::mcp::tokens::api_key(req.headers()).is_some() && !matches!(path, "/health" | "/ready") {
        if let Err(e) = crate::mcp::tokens::rest_gate(&state, req.method(), path, req.headers()) { return e.into_response(); }
    } else if !public {
        if let Err(e) = crate::session_info(&state, req.headers()) { return e.into_response(); }
    }
    next.run(req).await
}

/// `PUT /me/password`, on top of the generic write limit.
pub fn check_password_change_rate(db: &crate::Db, member_id: i64) -> Result<(), ApiError> {
    limiter().hit(&format!("password:{}:{member_id}", db.path().display()), PASSWORD_BURST, PASSWORD_PER_SEC)
        .map_err(|s| ApiError(StatusCode::TOO_MANY_REQUESTS, format!("Too many password attempts. Try again in {s} seconds.")))
}

/// Unauthenticated invite lookups: 30 burst / 1 per 2 s per IP.
pub fn check_invite_rate(ip: IpAddr) -> Result<(), ApiError> {
    limiter().hit(&format!("invite-ip:{ip}"), 30.0, 0.5).map_err(too_many)
}

/// Hourly housekeeping: expired sessions and full rate-limit buckets.
pub fn spawn_housekeeping(db: crate::Db) {
    tokio::spawn(async move {
        let mut tick = tokio::time::interval(Duration::from_secs(3600));
        loop {
            tick.tick().await;
            let db = db.clone();
            let _ = tokio::task::spawn_blocking(move || {
                if let Err(e) = purge_expired_sessions(&db.writer()) { tracing::error!(error = %e, "session purge failed"); }
            }).await;
            limiter().purge();
        }
    });
}

// ---------------------------------------------------------------------------------------------
// CSRF / Origin checks
// ---------------------------------------------------------------------------------------------
fn strip_default_port(hostport: &str) -> &str {
    hostport.strip_suffix(":443").or_else(|| hostport.strip_suffix(":80")).unwrap_or(hostport)
}

/// Browser requests must come from our own origin: either the Origin's host equals the Host we
/// were addressed by (or X-Forwarded-Host behind a trusted proxy), or it is listed in ARNOTES_ORIGIN.
/// Requests without Origin and without `Sec-Fetch-Site: cross-site|same-site` (curl, scripts) pass;
/// they cannot carry a victim's cookies cross-site anyway.
pub fn origin_allowed(headers: &HeaderMap) -> bool {
    let cfg = config();
    let origin = headers.get(header::ORIGIN).and_then(|v| v.to_str().ok()).map(normalize_origin);
    match origin {
        Some(origin) => {
            if origin == "null" { return false; }
            if cfg.allowed_origins.contains(&origin) { return true; }
            let Some((_, host)) = origin.split_once("://") else { return false };
            let host = strip_default_port(host);
            let mut candidates: Vec<String> = headers.get(header::HOST).and_then(|v| v.to_str().ok())
                .map(|h| vec![h.trim().to_ascii_lowercase()]).unwrap_or_default();
            if cfg.trust_proxy_hops > 0 {
                if let Some(fh) = headers.get("x-forwarded-host").and_then(|v| v.to_str().ok()) {
                    candidates.extend(fh.split(',').map(|h| h.trim().to_ascii_lowercase()));
                }
            }
            candidates.iter().any(|c| strip_default_port(c) == host)
        }
        None => !matches!(
            headers.get("sec-fetch-site").and_then(|v| v.to_str().ok()),
            Some("cross-site") | Some("same-site")
        ),
    }
}

/// For handlers (e.g. the websocket upgrade) that want an explicit check.
pub fn check_origin(headers: &HeaderMap) -> Result<(), ApiError> {
    if origin_allowed(headers) { Ok(()) } else { Err(ApiError(StatusCode::FORBIDDEN, "Cross-origin request blocked".into())) }
}

fn json_error(status: StatusCode, message: &str) -> Response {
    (status, Json(serde_json::json!({ "error": message }))).into_response()
}

/// `/api` middleware: resolves the client IP, enforces Origin on state-changing requests and on
/// websocket upgrades, requires JSON bodies on mutating requests (multipart only for attachment
/// uploads), and marks API responses `no-store`.
pub async fn api_guard(mut req: Request, next: Next) -> Response {
    let peer = req.extensions().get::<ConnectInfo<SocketAddr>>().map(|c| c.0.ip());
    let ip = client_ip(req.headers(), peer);
    req.extensions_mut().insert(ClientIp(ip));

    let method = req.method().clone();
    let is_upgrade = req.headers().get(header::UPGRADE).and_then(|v| v.to_str().ok())
        .is_some_and(|v| v.eq_ignore_ascii_case("websocket"));
    let mutating = !matches!(method, Method::GET | Method::HEAD | Method::OPTIONS);

    // API-key requests carry no ambient credentials (cookies are ignored for them), so they may
    // come from any origin, e.g. a userscript on another site (CORS: `api_cors`).
    let keyed = crate::mcp::tokens::api_key(req.headers()).is_some();
    if (mutating || is_upgrade) && !keyed && !origin_allowed(req.headers()) {
        return json_error(StatusCode::FORBIDDEN, "Cross-origin request blocked");
    }
    if mutating {
        let content_type = req.headers().get(header::CONTENT_TYPE).and_then(|v| v.to_str().ok())
            .map(|v| v.split(';').next().unwrap_or("").trim().to_ascii_lowercase()).unwrap_or_default();
        let path = req.uri().path();
        let multipart_ok = content_type == "multipart/form-data" && (path.ends_with("/attachments") || path == "/api/system/restore" || path == "/system/restore");
        if content_type != "application/json" && !multipart_ok {
            return json_error(StatusCode::UNSUPPORTED_MEDIA_TYPE, "Content-Type must be application/json");
        }
    }

    let mut res = next.run(req).await;
    res.headers_mut().entry(header::CACHE_CONTROL).or_insert(HeaderValue::from_static("no-store"));
    res
}

/// `/api` middleware (outermost): CORS for API-key clients on other origins. Preflights are
/// answered here; responses to keyed requests carry `Access-Control-Allow-Origin: *`. Credentials
/// are never allowed, so a browser can't attach the session cookie cross-origin (a credentialed
/// preflight fails) and cookie requests keep the Origin check of `api_guard`.
pub async fn api_cors(req: Request, next: Next) -> Response {
    let any = HeaderValue::from_static("*");
    if req.method() == Method::OPTIONS && req.headers().contains_key(header::ACCESS_CONTROL_REQUEST_METHOD) {
        let mut res = StatusCode::NO_CONTENT.into_response();
        let h = res.headers_mut();
        h.insert(header::ACCESS_CONTROL_ALLOW_ORIGIN, any);
        h.insert(header::ACCESS_CONTROL_ALLOW_METHODS, HeaderValue::from_static("GET, POST, PUT, PATCH, DELETE"));
        h.insert(header::ACCESS_CONTROL_ALLOW_HEADERS, HeaderValue::from_static("authorization, content-type"));
        h.insert(header::ACCESS_CONTROL_MAX_AGE, HeaderValue::from_static("600"));
        return res;
    }
    let keyed = crate::mcp::tokens::api_key(req.headers()).is_some();
    let mut res = next.run(req).await;
    if keyed {
        let h = res.headers_mut();
        h.insert(header::ACCESS_CONTROL_ALLOW_ORIGIN, any);
        h.insert(header::ACCESS_CONTROL_EXPOSE_HEADERS, HeaderValue::from_static("Retry-After, Content-Disposition"));
    }
    res
}

// ---------------------------------------------------------------------------------------------
// Security + cache headers (whole app). Never overrides a header a handler already set.
// ---------------------------------------------------------------------------------------------
const CSP: &str = "default-src 'self'; script-src 'self'; \
style-src 'self' 'unsafe-inline' https://fonts.googleapis.com; \
font-src 'self' https://fonts.gstatic.com data:; img-src 'self' data: blob:; \
connect-src 'self' ws: wss:; media-src 'self' blob:; object-src 'none'; base-uri 'self'; \
form-action 'self'; frame-ancestors 'none'";

pub async fn security_headers(req: Request, next: Next) -> Response {
    let path = req.uri().path().to_owned();
    let https = is_https(req.headers());
    let mut res = next.run(req).await;
    let status = res.status();
    let h = res.headers_mut();
    let mut set = |name: HeaderName, value: &'static str| { h.entry(name).or_insert(HeaderValue::from_static(value)); };
    set(header::X_CONTENT_TYPE_OPTIONS, "nosniff");
    set(header::REFERRER_POLICY, "same-origin");
    set(header::X_FRAME_OPTIONS, "DENY");
    set(HeaderName::from_static("permissions-policy"), "camera=(), microphone=(), geolocation=(), payment=(), usb=()");
    set(HeaderName::from_static("cross-origin-opener-policy"), "same-origin");
    set(HeaderName::from_static("cross-origin-resource-policy"), "same-origin");
    set(header::CONTENT_SECURITY_POLICY, CSP);
    if https { set(header::STRICT_TRANSPORT_SECURITY, "max-age=31536000"); }
    if path.starts_with("/assets/") && status.is_success() {
        set(header::CACHE_CONTROL, "public, max-age=31536000, immutable");
    } else {
        set(header::CACHE_CONTROL, "no-cache");
    }
    res
}

// ---------------------------------------------------------------------------------------------
// Input validation helpers
// ---------------------------------------------------------------------------------------------
pub const MAX_PASSWORD: usize = 256;
pub const MIN_PASSWORD: usize = 8;

/// Trimmed single-line text of `min..=max` characters without control characters.
pub fn clean_line(value: &str, what: &str, min: usize, max: usize) -> Result<String, ApiError> {
    let v = value.trim();
    let n = v.chars().count();
    if n < min || n > max || v.chars().any(|c| c.is_control()) {
        return Err(ApiError(StatusCode::BAD_REQUEST, if min > 0 { format!("{what} must be {min}–{max} characters") } else { format!("{what} must be at most {max} characters") }));
    }
    Ok(v.to_string())
}

/// Multi-line text (newlines/tabs allowed) of at most `max` characters.
pub fn clean_text(value: &str, what: &str, max: usize) -> Result<(), ApiError> {
    if value.chars().count() > max || value.chars().any(|c| c.is_control() && !matches!(c, '\n' | '\r' | '\t')) {
        return Err(ApiError(StatusCode::BAD_REQUEST, format!("{what} is too long or contains invalid characters")));
    }
    Ok(())
}

/// `#rrggbb`, normalised to lowercase.
pub fn clean_color(value: &str) -> Result<String, ApiError> {
    let v = value.trim();
    if v.len() == 7 && v.starts_with('#') && v[1..].bytes().all(|b| b.is_ascii_hexdigit()) { Ok(v.to_ascii_lowercase()) }
    else { Err(ApiError(StatusCode::BAD_REQUEST, "Colors must be #rrggbb".into())) }
}

/// Icon names are lucide-style slugs.
pub fn clean_icon(value: &str) -> Result<String, ApiError> {
    let v = value.trim();
    if !v.is_empty() && v.len() <= 40 && v.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-') { Ok(v.to_string()) }
    else { Err(ApiError(StatusCode::BAD_REQUEST, "Invalid icon".into())) }
}

pub fn normalize_email(value: &str) -> String { value.trim().to_lowercase() }

pub fn valid_email(email: &str) -> bool {
    let Some((local, domain)) = email.split_once('@') else { return false };
    email.len() <= 254 && !local.is_empty() && local.len() <= 64 && domain.contains('.') && !domain.starts_with('.') && !domain.ends_with('.')
        && !domain.contains('@') && !email.chars().any(|c| c.is_whitespace() || c.is_control() || matches!(c, '<' | '>' | '"' | ',' | ';'))
}

pub fn check_password(password: &str) -> Result<(), ApiError> {
    let n = password.chars().count();
    if n < MIN_PASSWORD { return Err(ApiError(StatusCode::BAD_REQUEST, format!("Password must be at least {MIN_PASSWORD} characters"))); }
    if password.len() > MAX_PASSWORD { return Err(ApiError(StatusCode::BAD_REQUEST, format!("Password must be at most {MAX_PASSWORD} characters"))); }
    Ok(())
}

/// Links we are willing to render as clickable: http(s) and mailto only.
pub fn safe_url(value: &str) -> bool {
    let v = value.trim().to_ascii_lowercase();
    (v.starts_with("https://") || v.starts_with("http://") || v.starts_with("mailto:")) && !value.chars().any(|c| c.is_control())
}
