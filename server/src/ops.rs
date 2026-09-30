// Operations plumbing: structured logging, request ids + access log, readiness probe and graceful
// shutdown.
//
//   RUST_LOG        tracing filter (default `info`), e.g. `folio_server=debug,tower_http=info`
//   FOLIO_LOG_JSON  1 = one JSON object per line (for log shippers); default human-readable text
//
// Access log: one `request` event per HTTP request with method, path (secrets in invite paths
// redacted, no query string), status, latency and `request_id` (`x-request-id`, taken from the
// client/proxy or generated, echoed on the response). Headers/cookies are never logged. The
// `/api/health` and `/api/ready` probes are not logged.
use axum::{
    body::Body,
    extract::State,
    http::{Request, Response, StatusCode},
    response::IntoResponse,
    Router,
};
use std::time::Duration;
use tower_http::{
    request_id::{MakeRequestUuid, PropagateRequestIdLayer, SetRequestIdLayer},
    trace::TraceLayer,
};
use tracing::Span;

use crate::AppState;

pub fn init_logging() {
    use tracing_subscriber::{fmt, layer::SubscriberExt, util::SubscriberInitExt, EnvFilter, Layer};
    let filter = EnvFilter::try_from_default_env().unwrap_or_else(|_| EnvFilter::new("info"));
    let json = std::env::var("FOLIO_LOG_JSON").is_ok_and(|v| matches!(v.trim(), "1" | "true" | "yes" | "on"));
    let ansi = std::io::IsTerminal::is_terminal(&std::io::stdout()); // no colour codes in docker logs
    let stdout = fmt::layer().with_target(false).with_ansi(ansi);
    let stdout = if json { stdout.json().flatten_event(true).with_current_span(true).with_span_list(false).boxed() } else { stdout.boxed() };
    // Same lines also go to an in-memory buffer for the admin page (logbuf.rs).
    let _ = tracing_subscriber::registry().with(filter).with(stdout).with(crate::logbuf::BufferLayer).try_init();
}

/// Replaces secret path segments (invite tokens) so they never reach the logs.
pub fn redact_path(path: &str) -> String {
    let mut out = Vec::new();
    let mut previous = "";
    for segment in path.split('/') {
        out.push(if matches!(previous, "invites" | "invite") && !segment.is_empty() { ":token" } else { segment });
        previous = segment;
    }
    out.join("/")
}

fn is_probe(path: &str) -> bool { path == "/api/health" || path == "/api/ready" }

fn make_span(req: &Request<Body>) -> Span {
    let path = req.uri().path();
    if is_probe(path) { return Span::none(); }
    let request_id: String = req.headers().get("x-request-id").and_then(|v| v.to_str().ok()).unwrap_or("-")
        .chars().take(64).collect();
    tracing::info_span!("http", method = %req.method(), path = %redact_path(path), request_id = %request_id)
}

/// Request id (set/propagate) + access log around the whole app.
pub fn http_layers(app: Router) -> Router {
    app.layer(PropagateRequestIdLayer::x_request_id())
        .layer(TraceLayer::new_for_http()
            .make_span_with(make_span)
            .on_request(())
            .on_response(|res: &Response<Body>, latency: Duration, span: &Span| {
                if span.is_none() { return; }
                let status = res.status().as_u16();
                let latency_ms = latency.as_secs_f64() * 1000.0;
                if status >= 500 { tracing::error!(parent: span, status, latency_ms, "request"); }
                else { tracing::info!(parent: span, status, latency_ms, "request"); }
            })
            .on_failure(()))
        .layer(SetRequestIdLayer::x_request_id(MakeRequestUuid))
}

/// `GET /api/ready`: the database answers a query (liveness stays on the cheap `/api/health`).
pub async fn ready(State(state): State<AppState>) -> impl IntoResponse {
    if crate::realtime::shutting_down() { return (StatusCode::SERVICE_UNAVAILABLE, "shutting down"); }
    let check = state.read(|db| Ok(db.query_row("SELECT COUNT(*) FROM sqlite_master", [], |r| r.get::<_, i64>(0))?));
    match tokio::time::timeout(Duration::from_secs(3), check).await {
        Ok(Ok(_)) => (StatusCode::OK, "ready"),
        Ok(Err(_)) | Err(_) => {
            tracing::warn!("readiness check failed");
            (StatusCode::SERVICE_UNAVAILABLE, "database unavailable")
        }
    }
}

/// Resolves on Ctrl+C or SIGTERM (`docker stop`), then asks open websockets to close.
/// Asks the server to shut down gracefully so it restarts (Docker `restart: unless-stopped`);
/// used after a database restore was parked (system.rs).
pub fn request_restart() { RESTART.notify_one(); }
static RESTART: std::sync::LazyLock<tokio::sync::Notify> = std::sync::LazyLock::new(tokio::sync::Notify::new);

pub async fn shutdown_signal() {
    let ctrl_c = async { let _ = tokio::signal::ctrl_c().await; };
    #[cfg(unix)]
    let terminate = async {
        match tokio::signal::unix::signal(tokio::signal::unix::SignalKind::terminate()) {
            Ok(mut s) => { s.recv().await; }
            Err(_) => std::future::pending::<()>().await,
        }
    };
    #[cfg(not(unix))]
    let terminate = std::future::pending::<()>();
    tokio::select! { _ = ctrl_c => {}, _ = terminate => {}, _ = RESTART.notified() => tracing::warn!("restart requested (database restore)") }
    tracing::info!("shutdown signal received: draining connections");
    crate::realtime::begin_shutdown();
}

/// After the listener stopped: give websockets a moment to close, then checkpoint the WAL so the
/// database file is self-contained.
pub async fn finish_shutdown(state: &AppState) {
    crate::realtime::wait_closed(Duration::from_secs(5)).await;
    let db = state.db.clone();
    match tokio::task::spawn_blocking(move || db.checkpoint()).await {
        Ok(Ok(())) => tracing::info!("database checkpointed; bye"),
        Ok(Err(e)) => tracing::warn!(error = %e, "WAL checkpoint failed"),
        Err(e) => tracing::warn!(error = %e, "WAL checkpoint task failed"),
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn redacts_invite_tokens() {
        assert_eq!(super::redact_path("/api/invites/12.abcdef/accept"), "/api/invites/:token/accept");
        assert_eq!(super::redact_path("/invite/12.abcdef"), "/invite/:token");
        assert_eq!(super::redact_path("/api/tasks/5"), "/api/tasks/5");
    }
}
