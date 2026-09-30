//! Per-workspace AI settings (API in `docs/API.md` → "Workspace AI"): an OpenRouter API key, the
//! model, the reasoning level and the editor's "Improve" prompt. Workspace Admins only. The key is write-only: reads
//! return `has_key` + a `…abcd` hint, never the key. Resolution per request lives in `ai.rs`
//! (`AiConfig::resolve`: workspace key → env config → disabled).
//!
//! * `GET /workspace/ai`, `PUT /workspace/ai {api_key?: string|null, model?: string|null, reasoning?: string|null, improve_prompt?: string|null}`
//! * `GET /workspace/ai/models?q=` — OpenRouter's public model list (`GET {base}/models`), proxied
//!   and cached in memory for an hour; works without a key.
//!
//! Keys are stored as given in SQLite (and therefore in backups); they are never logged.
use axum::{
    extract::{Query, State},
    http::{HeaderMap, StatusCode},
    routing::get,
    Json, Router,
};
use rusqlite::{params, Connection, OptionalExtension};
use serde::{Deserialize, Deserializer, Serialize};
use serde_json::{json, Value};
use std::{sync::{Arc, OnceLock}, time::{Duration, Instant}};

use crate::{active_group, ai, bad_request, ApiError, ApiResult, AppState};

pub const MODELS_TTL: Duration = Duration::from_secs(60 * 60);
const MODELS_TIMEOUT: Duration = Duration::from_secs(20);
const MAX_MODELS_BYTES: usize = 16 * 1024 * 1024;
const MAX_MODEL_RESULTS: usize = 100;
const MAX_KEY_CHARS: usize = 200;
const MAX_PROMPT_CHARS: usize = 4_000;

pub fn init_schema(db: &Connection) -> rusqlite::Result<()> {
    db.execute_batch(
        "CREATE TABLE IF NOT EXISTS group_ai_settings (
           group_id INTEGER PRIMARY KEY REFERENCES groups(id) ON DELETE CASCADE,
           api_key TEXT,
           model TEXT,
           improve_prompt TEXT,
           updated_at TEXT NOT NULL DEFAULT (datetime('now')),
           updated_by INTEGER REFERENCES members(id) ON DELETE SET NULL
         );",
    )?;
    if !crate::db::has_column(db, "group_ai_settings", "reasoning")? {
        db.execute("ALTER TABLE group_ai_settings ADD COLUMN reasoning TEXT", [])?;
    }
    Ok(())
}

/// OpenRouter reasoning effort levels a workspace can pick; none stored = reasoning off.
pub const REASONING_LEVELS: [&str; 5] = ["minimal", "low", "medium", "high", "xhigh"];

pub fn routes() -> Router<AppState> {
    Router::new()
        .route("/workspace/ai", get(get_settings).put(put_settings))
        .route("/workspace/ai/models", get(models))
}

/// Stored settings of one workspace (all optional; `reasoning` None = off).
#[derive(Default, Clone)]
pub struct WorkspaceAi { pub api_key: Option<String>, pub model: Option<String>, pub reasoning: Option<String>, pub improve_prompt: Option<String> }

pub fn load(db: &Connection, group_id: i64) -> Result<WorkspaceAi, ApiError> {
    let row = db.query_row("SELECT api_key, model, reasoning, improve_prompt FROM group_ai_settings WHERE group_id=?", [group_id], |r| {
        Ok(WorkspaceAi { api_key: r.get(0)?, model: r.get(1)?, reasoning: r.get(2)?, improve_prompt: r.get(3)? })
    }).optional()?;
    Ok(row.unwrap_or_default())
}

async fn require_admin(state: &AppState, headers: &HeaderMap) -> Result<(i64, i64), ApiError> {
    let (member, group_id, role) = active_group(state, headers)?;
    if role != "Admin" { return Err(ApiError(StatusCode::FORBIDDEN, "Only workspace admins can manage AI settings".into())); }
    Ok((member.id, group_id))
}

#[derive(Serialize)]
pub struct SettingsOutput {
    has_key: bool,
    /// `…abcd` (last four characters) when a key is stored.
    key_hint: Option<String>,
    /// The chosen model (null = default).
    model: Option<String>,
    /// What requests use right now (null when AI is disabled).
    effective_model: Option<String>,
    default_model: &'static str,
    /// OpenRouter reasoning effort (`minimal`…`xhigh`); null = off (the default). Applies to both keys.
    reasoning: Option<String>,
    reasoning_levels: [&'static str; 5],
    improve_prompt: String,
    default_improve_prompt: &'static str,
    /// `workspace` (own key) | `env` (server key) | `none` (disabled).
    source: &'static str,
}

fn output(state: &AppState, ws: &WorkspaceAi) -> SettingsOutput {
    let resolved = state.ai.resolve(ws);
    SettingsOutput {
        has_key: ws.api_key.is_some(),
        key_hint: ws.api_key.as_deref().map(key_hint),
        model: ws.model.clone(),
        effective_model: resolved.as_ref().map(|r| r.model.clone()),
        default_model: ai::DEFAULT_MODEL,
        reasoning: ws.reasoning.clone(),
        reasoning_levels: REASONING_LEVELS,
        improve_prompt: ws.improve_prompt.clone().unwrap_or_else(|| ai::DEFAULT_IMPROVE_PROMPT.into()),
        default_improve_prompt: ai::DEFAULT_IMPROVE_PROMPT,
        source: resolved.map(|r| r.source).unwrap_or("none"),
    }
}

fn key_hint(key: &str) -> String {
    let chars: Vec<char> = key.chars().collect();
    if chars.len() < 12 { return "…".into(); }
    format!("…{}", chars[chars.len() - 4..].iter().collect::<String>())
}

/// `GET /workspace/ai` (Admins).
pub async fn get_settings(State(state): State<AppState>, headers: HeaderMap) -> ApiResult<SettingsOutput> {
    let (_, group_id) = require_admin(&state, &headers).await?;
    let ws = state.read(move |db| load(db, group_id)).await?;
    Ok(Json(output(&state, &ws)))
}

/// Missing field = unchanged, `null` = clear.
fn double_option<'de, D: Deserializer<'de>>(d: D) -> Result<Option<Option<String>>, D::Error> {
    Option::<String>::deserialize(d).map(Some)
}

#[derive(Deserialize)]
pub struct SettingsInput {
    #[serde(default, deserialize_with = "double_option")] api_key: Option<Option<String>>,
    #[serde(default, deserialize_with = "double_option")] model: Option<Option<String>>,
    #[serde(default, deserialize_with = "double_option")] reasoning: Option<Option<String>>,
    #[serde(default, deserialize_with = "double_option")] improve_prompt: Option<Option<String>>,
}

fn model_re() -> &'static regex::Regex {
    static RE: OnceLock<regex::Regex> = OnceLock::new();
    RE.get_or_init(|| regex::Regex::new(r"^[a-z0-9._\-]+/[A-Za-z0-9._:\-]+$").expect("model regex"))
}
pub fn valid_model(id: &str) -> bool { id.len() <= 200 && model_re().is_match(id) }

/// `None` = remove the key. Printable ASCII without spaces, ≤ 200 characters.
fn clean_key(value: Option<String>) -> Result<Option<String>, ApiError> {
    let Some(key) = value.map(|k| k.trim().to_string()).filter(|k| !k.is_empty()) else { return Ok(None) };
    if key.chars().count() > MAX_KEY_CHARS || !key.chars().all(|c| c.is_ascii_graphic()) {
        return Err(bad_request("That doesn't look like an API key"));
    }
    Ok(Some(key))
}
fn clean_model(value: Option<String>) -> Result<Option<String>, ApiError> {
    let Some(model) = value.map(|m| m.trim().to_string()).filter(|m| !m.is_empty()) else { return Ok(None) };
    if !valid_model(&model) { return Err(bad_request("Invalid model id (expected provider/model)")); }
    Ok(Some(model))
}
/// `None`/"off"/empty = reasoning off.
fn clean_reasoning(value: Option<String>) -> Result<Option<String>, ApiError> {
    let Some(level) = value.map(|v| v.trim().to_lowercase()).filter(|v| !v.is_empty() && v != "off" && v != "none") else { return Ok(None) };
    if !REASONING_LEVELS.contains(&level.as_str()) { return Err(bad_request("Invalid reasoning level (off, minimal, low, medium, high or xhigh)")); }
    Ok(Some(level))
}
/// Empty (or the default itself) = back to the default.
fn clean_prompt(value: Option<String>) -> Result<Option<String>, ApiError> {
    let Some(prompt) = value.map(|p| p.trim().replace("\r\n", "\n")).filter(|p| !p.is_empty()) else { return Ok(None) };
    if prompt.chars().count() > MAX_PROMPT_CHARS { return Err(bad_request("The prompt is too long (max 4000 characters)")); }
    if prompt.chars().any(|c| c.is_control() && !matches!(c, '\n' | '\t')) { return Err(bad_request("The prompt contains invalid characters")); }
    Ok((prompt != ai::DEFAULT_IMPROVE_PROMPT).then_some(prompt))
}

/// `PUT /workspace/ai` (Admins) → the new settings (same shape as GET).
pub async fn put_settings(State(state): State<AppState>, headers: HeaderMap, Json(input): Json<SettingsInput>) -> ApiResult<SettingsOutput> {
    let (actor, group_id) = require_admin(&state, &headers).await?;
    let key = input.api_key.map(clean_key).transpose()?;
    let model = input.model.map(clean_model).transpose()?;
    let reasoning = input.reasoning.map(clean_reasoning).transpose()?;
    let prompt = input.improve_prompt.map(clean_prompt).transpose()?;
    let st = state.clone();
    let ws = state.write_tx(move |db| {
        let mut ws = load(db, group_id)?;
        if let Some(k) = key { ws.api_key = k; }
        if let Some(m) = model { ws.model = m; }
        if let Some(r) = reasoning { ws.reasoning = r; }
        if let Some(p) = prompt { ws.improve_prompt = p; }
        db.execute(
            "INSERT INTO group_ai_settings(group_id, api_key, model, reasoning, improve_prompt, updated_at, updated_by) VALUES(?,?,?,?,?,datetime('now'),?)
             ON CONFLICT(group_id) DO UPDATE SET api_key=excluded.api_key, model=excluded.model, reasoning=excluded.reasoning, improve_prompt=excluded.improve_prompt,
               updated_at=excluded.updated_at, updated_by=excluded.updated_by",
            params![group_id, ws.api_key, ws.model, ws.reasoning, ws.improve_prompt, actor],
        )?;
        // Employees refetch `/ai/config` (never carries the key).
        st.emit(json!({"type": "ai_config_changed", "group_id": group_id, "actor_id": actor, "audience": "employees"}));
        Ok(ws)
    }).await?;
    tracing::info!(group_id, actor, has_key = ws.api_key.is_some(), "workspace AI settings updated");
    Ok(Json(output(&state, &ws)))
}

// ---------------------------------------------------------------------------------------------
// Model list
// ---------------------------------------------------------------------------------------------

/// `input_price` / `output_price`: USD per 1M prompt / completion tokens (None = unknown or variable).
#[derive(Serialize, Clone, Debug, PartialEq)]
pub struct ModelInfo { pub id: String, pub name: String, pub context_length: Option<u64>, pub input_price: Option<f64>, pub output_price: Option<f64> }

/// OpenRouter's per-token USD price (`"0.00000015"`, sometimes a number; `-1` = variable, e.g.
/// `openrouter/auto`) → USD per 1M tokens, rounded to hide float noise.
fn per_million(v: Option<&Value>) -> Option<f64> {
    let v = v?;
    let per_token = v.as_str().and_then(|s| s.trim().parse::<f64>().ok()).or_else(|| v.as_f64())?;
    (per_token.is_finite() && per_token >= 0.0).then(|| (per_token * 1e6 * 1e4).round() / 1e4)
}

/// OpenRouter's `{data: [{id, name, context_length, pricing: {prompt, completion}, …}]}` → valid ids, sorted by name.
pub fn parse_models(body: &Value) -> Vec<ModelInfo> {
    let mut out: Vec<ModelInfo> = body.get("data").and_then(Value::as_array).into_iter().flatten().filter_map(|m| {
        let id = m.get("id")?.as_str()?.trim();
        if !valid_model(id) { return None; }
        let name = m.get("name").and_then(Value::as_str).map(|n| n.trim().chars().take(120).collect::<String>()).filter(|n| !n.is_empty()).unwrap_or_else(|| id.to_string());
        let pricing = m.get("pricing");
        Some(ModelInfo {
            id: id.to_string(), name, context_length: m.get("context_length").and_then(Value::as_u64),
            input_price: per_million(pricing.and_then(|p| p.get("prompt"))), output_price: per_million(pricing.and_then(|p| p.get("completion"))),
        })
    }).collect();
    out.sort_by(|a, b| a.name.to_lowercase().cmp(&b.name.to_lowercase()).then_with(|| a.id.cmp(&b.id)));
    out.dedup_by(|a, b| a.id == b.id);
    out
}

/// Every whitespace-separated term of `q` must occur in the id or the name (case-insensitive).
pub fn filter_models(models: &[ModelInfo], q: &str) -> Vec<ModelInfo> {
    let terms: Vec<String> = q.split_whitespace().map(str::to_lowercase).collect();
    models.iter().filter(|m| {
        let hay = format!("{} {}", m.id.to_lowercase(), m.name.to_lowercase());
        terms.iter().all(|t| hay.contains(t.as_str()))
    }).take(MAX_MODEL_RESULTS).cloned().collect()
}

async fn fetch_models(state: &AppState) -> Result<Arc<Vec<ModelInfo>>, ApiError> {
    let inner = state.ai.inner();
    let mut cache = inner.models.lock().await; // one fetch at a time; the others wait for its result
    if let Some((at, list)) = cache.as_ref() {
        if at.elapsed() < MODELS_TTL { return Ok(list.clone()); }
    }
    let client = state.ai.client().ok_or_else(|| ApiError(StatusCode::SERVICE_UNAVAILABLE, "AI is unavailable on this server".into()))?;
    let request = client.get(format!("{}/models", state.ai.workspace_base())).header("X-Title", "Folio").send();
    let failed = |e: &dyn std::fmt::Display| {
        tracing::warn!(error = %e, "model list unavailable");
        ApiError(StatusCode::BAD_GATEWAY, "Could not load the model list from OpenRouter. Try again.".into())
    };
    let resp = tokio::time::timeout(MODELS_TIMEOUT, request).await.map_err(|_| failed(&"timed out"))?.map_err(|e| failed(&e))?;
    if !resp.status().is_success() { return Err(failed(&resp.status())); }
    let bytes = ai::read_capped(resp, MAX_MODELS_BYTES).await?;
    let body: Value = serde_json::from_slice(&bytes).map_err(|e| failed(&e))?;
    let list = Arc::new(parse_models(&body));
    if list.is_empty() { return Err(failed(&"empty model list")); }
    *cache = Some((Instant::now(), list.clone()));
    Ok(list)
}

#[derive(Deserialize)]
pub struct ModelsQuery { #[serde(default)] q: Option<String> }

/// `GET /workspace/ai/models?q=` (Admins) → `[{id, name, context_length, input_price, output_price}]` (≤ 100, sorted by name).
pub async fn models(State(state): State<AppState>, headers: HeaderMap, Query(query): Query<ModelsQuery>) -> ApiResult<Vec<ModelInfo>> {
    require_admin(&state, &headers).await?;
    let q: String = query.q.unwrap_or_default().chars().take(100).collect();
    let list = fetch_models(&state).await?;
    Ok(Json(filter_models(&list, &q)))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_filters_and_sorts_models() {
        let body = json!({"data": [
            {"id": "openai/gpt-4o-mini", "name": "OpenAI: GPT-4o-mini", "context_length": 128000, "pricing": {"prompt": "0.00000015", "completion": "0.0000006"}},
            {"id": "anthropic/claude-3.5-sonnet:beta", "name": "Anthropic: Claude 3.5 Sonnet (self-moderated)", "context_length": 200000, "pricing": {"prompt": 0.000003, "completion": "-1"}},
            {"id": "not a model", "name": "Broken"},
            {"id": "meta-llama/llama-3.1-8b-instruct:free", "context_length": "x", "pricing": {"prompt": "0", "completion": "junk"}},
            {"name": "no id"},
            {"id": "openai/gpt-4o-mini", "name": "OpenAI: GPT-4o-mini"},
        ]});
        let list = parse_models(&body);
        assert_eq!(list.iter().map(|m| m.id.as_str()).collect::<Vec<_>>(), ["anthropic/claude-3.5-sonnet:beta", "meta-llama/llama-3.1-8b-instruct:free", "openai/gpt-4o-mini"]);
        assert_eq!(list[1].name, "meta-llama/llama-3.1-8b-instruct:free", "name falls back to the id");
        assert_eq!(list[1].context_length, None);
        assert_eq!((list[2].input_price, list[2].output_price), (Some(0.15), Some(0.6)), "per token → per 1M tokens");
        assert_eq!((list[0].input_price, list[0].output_price), (Some(3.0), None), "numbers accepted, -1 = variable");
        assert_eq!((list[1].input_price, list[1].output_price), (Some(0.0), None), "free, unparsable");
        assert_eq!(filter_models(&list, "GPT mini").len(), 1);
        assert_eq!(filter_models(&list, "anthropic sonnet")[0].context_length, Some(200000));
        assert_eq!(filter_models(&list, "").len(), 3);
        assert!(filter_models(&list, "nothing-like-this").is_empty());
        assert!(parse_models(&json!({"nope": 1})).is_empty());
    }

    #[test]
    fn validates_input() {
        assert!(valid_model("openai/gpt-4o-mini") && valid_model("anthropic/claude-3.5-sonnet:beta"));
        assert!(!valid_model("gpt-4o") && !valid_model("OpenAI/gpt") && !valid_model("a/b c") && !valid_model("a/b/c"));
        assert_eq!(clean_key(Some("  sk-or-v1-abc  ".into())).unwrap().as_deref(), Some("sk-or-v1-abc"));
        assert_eq!(clean_key(Some("   ".into())).unwrap(), None);
        assert!(clean_key(Some("sk with space".into())).is_err());
        assert!(clean_key(Some("x".repeat(201))).is_err());
        assert_eq!(clean_prompt(Some(ai::DEFAULT_IMPROVE_PROMPT.into())).unwrap(), None, "the default is stored as null");
        assert!(clean_prompt(Some("x".repeat(4001))).is_err());
        assert_eq!(clean_prompt(Some(" Fix it\r\nplease ".into())).unwrap().as_deref(), Some("Fix it\nplease"));
        assert_eq!(key_hint("sk-or-v1-0123456789abcd"), "…abcd");
        assert_eq!(key_hint("short"), "…");
    }
}
