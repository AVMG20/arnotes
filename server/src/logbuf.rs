//! The most recent log lines, kept in memory for the instance admin page (system.rs → `GET
//! /system/logs`). A `tracing` layer next to the stdout formatter (ops.rs `init_logging`), so it
//! sees exactly what the logs show (same `RUST_LOG` filter). Lost on restart; stdout / Docker logs
//! stay the full record.
use serde::Serialize;
use std::{
    collections::VecDeque,
    fmt::Write as _,
    sync::{Mutex, atomic::{AtomicU64, Ordering}},
    time::{SystemTime, UNIX_EPOCH},
};
use tracing::{field::{Field, Visit}, span, Event, Level, Subscriber};
use tracing_subscriber::{layer::Context, registry::LookupSpan, Layer};

/// Lines kept (oldest dropped first).
const CAPACITY: usize = 2000;
/// Longest message / field text kept per line.
const MAX_TEXT: usize = 2000;

#[derive(Serialize, Clone)]
pub struct LogLine {
    pub id: u64,
    /// Unix milliseconds.
    pub time: u64,
    /// `error` | `warn` | `info` | `debug` | `trace`
    pub level: &'static str,
    pub target: String,
    pub message: String,
    /// `key=value` pairs of the event and its spans (e.g. the request's method/path/request_id).
    pub fields: String,
}

static LINES: Mutex<VecDeque<LogLine>> = Mutex::new(VecDeque::new());
static NEXT_ID: AtomicU64 = AtomicU64::new(1);

pub fn level_name(level: &Level) -> &'static str {
    match *level { Level::ERROR => "error", Level::WARN => "warn", Level::INFO => "info", Level::DEBUG => "debug", Level::TRACE => "trace" }
}
/// Lower = more severe.
pub fn severity(level: &str) -> u8 {
    match level { "error" => 0, "warn" => 1, "info" => 2, "debug" => 3, _ => 4 }
}

/// Newest first: lines at least as severe as `min_level` (none = all), containing `query`
/// (case-insensitive, in message/fields/target), older than `before` (an id), at most `limit`.
/// Also returns the error / warning counts of everything buffered.
pub fn query(min_level: Option<&str>, query: &str, before: Option<u64>, limit: usize) -> (Vec<LogLine>, usize, usize) {
    let lines = LINES.lock().unwrap_or_else(|e| e.into_inner());
    let max = min_level.map(severity).unwrap_or(u8::MAX);
    let needle = query.trim().to_lowercase();
    let out = lines.iter().rev()
        .filter(|l| before.is_none_or(|b| l.id < b) && severity(l.level) <= max)
        .filter(|l| needle.is_empty() || [&l.message, &l.fields, &l.target].iter().any(|s| s.to_lowercase().contains(&needle)))
        .take(limit).cloned().collect();
    let errors = lines.iter().filter(|l| l.level == "error").count();
    let warnings = lines.iter().filter(|l| l.level == "warn").count();
    (out, errors, warnings)
}

fn push(line: LogLine) {
    let mut lines = LINES.lock().unwrap_or_else(|e| e.into_inner());
    if lines.len() >= CAPACITY { lines.pop_front(); }
    lines.push_back(line);
}

#[derive(Default)]
struct Collect { message: String, fields: String }

impl Collect {
    fn add(&mut self, field: &Field, value: String) {
        if field.name() == "message" { self.message = value; return; }
        if field.name().starts_with("log.") { return; } // `log` crate bridge metadata
        if !self.fields.is_empty() { self.fields.push(' '); }
        let _ = write!(self.fields, "{}={value}", field.name());
    }
}
impl Visit for Collect {
    fn record_str(&mut self, field: &Field, value: &str) { self.add(field, value.to_string()) }
    fn record_debug(&mut self, field: &Field, value: &dyn std::fmt::Debug) { self.add(field, format!("{value:?}")) }
}

/// Fields of a span, stored in its extensions when it is created.
struct SpanFields(String);

fn clip(mut s: String) -> String {
    if s.len() > MAX_TEXT {
        let mut end = MAX_TEXT;
        while !s.is_char_boundary(end) { end -= 1; }
        s.truncate(end);
        s.push('…');
    }
    s
}

pub struct BufferLayer;

impl<S: Subscriber + for<'a> LookupSpan<'a>> Layer<S> for BufferLayer {
    fn on_new_span(&self, attrs: &span::Attributes<'_>, id: &span::Id, ctx: Context<'_, S>) {
        let mut collect = Collect::default();
        attrs.record(&mut collect);
        if let Some(span) = ctx.span(id) { span.extensions_mut().insert(SpanFields(collect.fields)); }
    }

    fn on_event(&self, event: &Event<'_>, ctx: Context<'_, S>) {
        let mut collect = Collect::default();
        event.record(&mut collect);
        // Outer spans first, then the event's own fields.
        let mut fields = String::new();
        if let Some(scope) = ctx.event_scope(event) {
            for span in scope.from_root() {
                if let Some(f) = span.extensions().get::<SpanFields>() {
                    if !f.0.is_empty() { if !fields.is_empty() { fields.push(' '); } fields.push_str(&f.0); }
                }
            }
        }
        if !collect.fields.is_empty() { if !fields.is_empty() { fields.push(' '); } fields.push_str(&collect.fields); }
        let meta = event.metadata();
        push(LogLine {
            id: NEXT_ID.fetch_add(1, Ordering::Relaxed),
            time: SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_millis() as u64).unwrap_or(0),
            level: level_name(meta.level()),
            target: meta.target().to_string(),
            message: clip(collect.message),
            fields: clip(fields),
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tracing_subscriber::layer::SubscriberExt;

    #[test]
    fn captures_levels_fields_and_spans() {
        let subscriber = tracing_subscriber::registry().with(BufferLayer);
        tracing::subscriber::with_default(subscriber, || {
            let span = tracing::info_span!("http", method = "GET", path = "/api/logbuf-test");
            let _enter = span.enter();
            tracing::warn!(status = 503, "logbuf-test slow upstream");
            tracing::error!("logbuf-test boom");
            tracing::info!("logbuf-test fine");
        });
        let (all, _, _) = query(None, "logbuf-test", None, 10);
        assert_eq!(all.iter().map(|l| l.level).collect::<Vec<_>>(), ["info", "error", "warn"], "newest first");
        assert_eq!(all[2].fields, "method=GET path=/api/logbuf-test status=503");
        let (warn_up, errors, warnings) = query(Some("warn"), "logbuf-test", None, 10);
        assert_eq!(warn_up.len(), 2);
        assert!(errors >= 1 && warnings >= 1);
        let (only_errors, _, _) = query(Some("error"), "LOGBUF-TEST", None, 10);
        assert_eq!(only_errors.len(), 1);
        let (older, _, _) = query(None, "logbuf-test", Some(all[0].id), 10);
        assert_eq!(older.len(), 2);
    }
}
