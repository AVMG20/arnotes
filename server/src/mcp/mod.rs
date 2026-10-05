//! MCP server (Model Context Protocol) at `POST /mcp` — docs/MCP.md.
//!
//! * Transport: MCP **Streamable HTTP**, plain JSON responses (no SSE stream), stateless (no
//!   `Mcp-Session-Id`). JSON-RPC 2.0: `initialize`, `notifications/*`, `ping`, `tools/list`,
//!   `tools/call`. Protocol versions 2025-06-18 (preferred), 2025-03-26 and 2024-11-05.
//! * Auth: `Authorization: Bearer arnotes_mcp_…` only (tokens.rs). Cookies are ignored, so the route
//!   lives outside `/api` and its cookie/Origin CSRF guard. Browser `Origin`s other than the app's
//!   own are rejected (DNS-rebinding guidance of the MCP spec). Own per-token rate limit and body
//!   limit; `last_used_at` is written at most once a minute.
//! * Tools (tools.rs) run as the token's owner through the same functions as the UI handlers, so
//!   validation, activity log, inbox notifications and realtime events are identical.
pub mod markdown;
pub mod tokens;
mod tools;

use axum::{
    body::Bytes,
    extract::{DefaultBodyLimit, State},
    http::{header, HeaderMap, HeaderValue, StatusCode},
    response::{IntoResponse, Response},
    routing::{any, post},
    Json, Router,
};
use serde_json::{json, Value};

use crate::{security, AppState};

pub use tokens::routes as token_routes;

pub const PROTOCOL_VERSION: &str = "2025-06-18";
const SUPPORTED_VERSIONS: [&str; 3] = ["2025-06-18", "2025-03-26", "2024-11-05"];
const BODY_LIMIT: usize = 1024 * 1024;
/// Per token: 120 messages burst, refilled at 2/s (= 120/min). Batches count per message.
const RATE_BURST: f64 = 120.0;
const RATE_PER_SEC: f64 = 2.0;

/// Schema setup (after notes/projects exist).
pub fn init_schema(db: &rusqlite::Connection) -> rusqlite::Result<()> { tokens::init_schema(db) }

/// `/mcp` (+ explicit 404s for OAuth discovery, so MCP clients never get the SPA's index.html).
pub fn routes(state: AppState) -> Router {
    Router::new()
        .route("/mcp", post(handle).get(method_not_allowed).delete(method_not_allowed))
        .route("/.well-known/{*rest}", any(|| async { (StatusCode::NOT_FOUND, Json(json!({"error": "Not found"}))) }))
        .layer(DefaultBodyLimit::max(BODY_LIMIT))
        .with_state(state)
}

async fn method_not_allowed() -> Response {
    let mut res = (StatusCode::METHOD_NOT_ALLOWED, Json(json!({"error": "Use POST (MCP Streamable HTTP, JSON responses only)"}))).into_response();
    res.headers_mut().insert(header::ALLOW, HeaderValue::from_static("POST"));
    res
}

fn rpc_error(id: Value, code: i64, message: &str) -> Value {
    json!({"jsonrpc": "2.0", "id": id, "error": {"code": code, "message": message}})
}
fn rpc_result(id: Value, result: Value) -> Value { json!({"jsonrpc": "2.0", "id": id, "result": result}) }

fn http_error(status: StatusCode, message: &str) -> Response {
    let mut res = (status, Json(rpc_error(Value::Null, -32000, message))).into_response();
    res.headers_mut().insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
    res
}

fn unauthorized(message: &str) -> Response {
    let mut res = http_error(StatusCode::UNAUTHORIZED, message);
    res.headers_mut().insert(header::WWW_AUTHENTICATE, HeaderValue::from_static("Bearer realm=\"arnotes\", error=\"invalid_token\""));
    res
}

async fn handle(State(state): State<AppState>, headers: HeaderMap, body: Bytes) -> Response {
    // DNS rebinding / cross-site browsers: an Origin must be the app's own (or ARNOTES_ORIGIN).
    if headers.contains_key(header::ORIGIN) && !security::origin_allowed(&headers) {
        return http_error(StatusCode::FORBIDDEN, "Cross-origin request blocked");
    }
    let Some(token) = tokens::bearer(&headers) else {
        return unauthorized("Missing bearer token. Create an API key in Arnotes (Profile → API keys & MCP, or Workspace settings → API & MCP) and send it as `Authorization: Bearer arnotes_mcp_…`.");
    };
    let token = token.to_string();
    let found = state.read(move |db| {
        let auth = tokens::authenticate(db, &token)?;
        // Cycle tools are listed when a project this token can see uses Cycles.
        let cycles = match &auth { Some(a) => !crate::cycles::enabled_projects(db, a.group_id)?.is_disjoint(&tools::visible_projects(db, a)?), None => false };
        Ok(auth.map(|a| (a, cycles)))
    }).await;
    let (auth, cycles) = match found {
        Ok(Some(found)) => found,
        Ok(None) => return unauthorized("Invalid, expired or revoked MCP token"),
        Err(e) => return http_error(e.0, &e.1),
    };
    let key = format!("mcp:{}:{}", state.db.path().display(), auth.token_id);
    let too_many = |retry: u64| {
        let mut res = http_error(StatusCode::TOO_MANY_REQUESTS, &format!("Too many requests. Try again in {retry} seconds."));
        if let Ok(v) = HeaderValue::from_str(&retry.to_string()) { res.headers_mut().insert(header::RETRY_AFTER, v); }
        res
    };
    if let Err(retry) = security::limiter().hit(&key, RATE_BURST, RATE_PER_SEC) { return too_many(retry); }
    if auth.stale {
        let (db, id) = (state.db.clone(), auth.token_id);
        tokio::task::spawn_blocking(move || { let _ = tokens::touch(&db.writer(), id); });
    }
    if let Some(v) = headers.get("mcp-protocol-version").and_then(|v| v.to_str().ok()) {
        if !SUPPORTED_VERSIONS.contains(&v) { return http_error(StatusCode::BAD_REQUEST, &format!("Unsupported MCP-Protocol-Version {v}")); }
    }
    let content_type = headers.get(header::CONTENT_TYPE).and_then(|v| v.to_str().ok()).unwrap_or_default();
    if !content_type.to_ascii_lowercase().starts_with("application/json") {
        return http_error(StatusCode::UNSUPPORTED_MEDIA_TYPE, "Content-Type must be application/json");
    }
    let message: Value = match serde_json::from_slice(&body) {
        Ok(v) => v,
        Err(_) => return (StatusCode::BAD_REQUEST, Json(rpc_error(Value::Null, -32700, "Parse error"))).into_response(),
    };
    // A batch is charged one rate-limit token per message (the first was taken above), so batching
    // cannot multiply the per-token ceiling.
    if let Value::Array(batch) = &message {
        for _ in 1..batch.len().min(20) {
            if let Err(retry) = security::limiter().hit(&key, RATE_BURST, RATE_PER_SEC) { return too_many(retry); }
        }
    }
    let ctx = tools::Ctx::new(state, auth, cycles);
    let reply = match message {
        Value::Array(batch) if !batch.is_empty() && batch.len() <= 20 => {
            let mut out = Vec::new();
            for m in batch { if let Some(r) = dispatch(&ctx, m).await { out.push(r); } }
            if out.is_empty() { None } else { Some(Value::Array(out)) }
        }
        Value::Array(_) => Some(rpc_error(Value::Null, -32600, "Invalid batch")),
        m => dispatch(&ctx, m).await,
    };
    let mut res = match reply {
        Some(v) => (StatusCode::OK, Json(v)).into_response(),
        None => StatusCode::ACCEPTED.into_response(), // notifications / responses only
    };
    res.headers_mut().insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
    res
}

/// One JSON-RPC message → its response (None for notifications and client responses).
async fn dispatch(ctx: &tools::Ctx, message: Value) -> Option<Value> {
    let Some(obj) = message.as_object() else { return Some(rpc_error(Value::Null, -32600, "Invalid request")) };
    let id = obj.get("id").cloned();
    let Some(method) = obj.get("method").and_then(Value::as_str) else {
        // A response to a server request (we never send any) or garbage.
        return if obj.contains_key("result") || obj.contains_key("error") { None } else { Some(rpc_error(id.unwrap_or(Value::Null), -32600, "Invalid request")) };
    };
    if obj.get("jsonrpc").and_then(Value::as_str) != Some("2.0") { return Some(rpc_error(id.unwrap_or(Value::Null), -32600, "jsonrpc must be \"2.0\"")); }
    let id = id?; // None: a notification (notifications/initialized, cancelled, …)
    let params = obj.get("params").cloned().unwrap_or(Value::Null);
    Some(match method {
        "initialize" => {
            let requested = params.get("protocolVersion").and_then(Value::as_str).unwrap_or(PROTOCOL_VERSION);
            let version = if SUPPORTED_VERSIONS.contains(&requested) { requested } else { PROTOCOL_VERSION };
            rpc_result(id, json!({
                "protocolVersion": version,
                "capabilities": {"tools": {"listChanged": false}},
                "serverInfo": {"name": "arnotes", "title": "Arnotes", "version": env!("CARGO_PKG_VERSION")},
                "instructions": tools::INSTRUCTIONS,
            }))
        }
        "ping" => rpc_result(id, json!({})),
        "tools/list" => rpc_result(id, json!({"tools": ctx.tool_list()})),
        "tools/call" => {
            let Some(name) = params.get("name").and_then(Value::as_str) else { return Some(rpc_error(id, -32602, "params.name is required")) };
            let args = params.get("arguments").cloned().unwrap_or_else(|| json!({}));
            if !args.is_object() { return Some(rpc_error(id, -32602, "params.arguments must be an object")); }
            if !tools::exists(name) { return Some(rpc_error(id, -32602, &format!("Unknown tool: {name}"))); }
            rpc_result(id, ctx.call(name, args).await)
        }
        "resources/list" => rpc_result(id, json!({"resources": []})),
        "prompts/list" => rpc_result(id, json!({"prompts": []})),
        _ => rpc_error(id, -32601, &format!("Method not found: {method}")),
    })
}
