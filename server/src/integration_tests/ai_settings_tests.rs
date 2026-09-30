// Integration tests for workspace AI settings (ai_settings.rs) and per-workspace resolution in
// ai.rs: admin-only writes, the key is never returned, workspaces are isolated, the improve action
// uses the workspace prompt, no key = disabled, and the cached model list (fake upstream, no network).
use super::*;
use std::sync::{Arc, Mutex};

/// Members with fixed, unusual ids: the AI rate limit is a process-wide bucket keyed by member id,
/// and other tests' fresh databases also start at id 1.
fn member_with_id(t: &TestApp, id: i64, group: i64, role: &str) -> String {
    t.exec(|db| db.execute("INSERT INTO members(id,name,email,color,role,password_hash) VALUES(?,?,?,'#9b8fe6','Member','')",
        params![id, format!("m{id}"), format!("m{id}@aiws.example")]).unwrap());
    t.join(group, id, role);
    t.session(id, Some(group))
}

const KEY: &str = "sk-or-v1-secret0123456789abcd";

#[tokio::test]
async fn workspace_ai_settings_are_admin_only_and_never_return_the_key() {
    let t = &TestApp::new(130);
    let group_a = t.group("A");
    let group_b = t.group("B");
    let admin = member_with_id(t, 7301, group_a, "Admin");
    let member = member_with_id(t, 7302, group_a, "Member");
    let client = member_with_id(t, 7303, group_a, "Client");
    let admin_b = member_with_id(t, 7304, group_b, "Admin");

    assert_eq!(t.call("GET", "/api/workspace/ai", None, None).await.status, StatusCode::UNAUTHORIZED);
    for cookie in [&member, &client] {
        assert_eq!(t.call("GET", "/api/workspace/ai", Some(cookie), None).await.status, StatusCode::FORBIDDEN);
        assert_eq!(t.call("PUT", "/api/workspace/ai", Some(cookie), Some(json!({"api_key": KEY}))).await.status, StatusCode::FORBIDDEN);
        assert_eq!(t.call("GET", "/api/workspace/ai/models", Some(cookie), None).await.status, StatusCode::FORBIDDEN);
    }

    let res = t.call("GET", "/api/workspace/ai", Some(&admin), None).await;
    assert_eq!(res.status, StatusCode::OK);
    assert_eq!((res.body["has_key"].as_bool(), res.body["source"].as_str()), (Some(false), Some("none")));
    assert_eq!(res.body["improve_prompt"], res.body["default_improve_prompt"]);
    assert_eq!(res.body["default_improve_prompt"], ai::DEFAULT_IMPROVE_PROMPT);

    // Validation.
    for bad in [json!({"model": "gpt-4o"}), json!({"api_key": "has spaces in it"}), json!({"api_key": "x".repeat(201)}), json!({"improve_prompt": "x".repeat(4001)})] {
        assert_eq!(t.call("PUT", "/api/workspace/ai", Some(&admin), Some(bad)).await.status, StatusCode::BAD_REQUEST);
    }

    let res = t.call("PUT", "/api/workspace/ai", Some(&admin), Some(json!({"api_key": format!("  {KEY} "), "model": "anthropic/claude-3.5-sonnet", "improve_prompt": "Pirate:"}))).await;
    assert_eq!(res.status, StatusCode::OK, "{:?}", res.body);
    assert_eq!(res.body["has_key"], true);
    assert_eq!(res.body["key_hint"], "…abcd");
    assert_eq!(res.body["source"], "workspace");
    assert_eq!(res.body["model"], "anthropic/claude-3.5-sonnet");
    assert_eq!(res.body["improve_prompt"], "Pirate:");
    assert!(!res.body.to_string().contains("secret"), "the key is never returned");
    let res = t.call("GET", "/api/workspace/ai", Some(&admin), None).await;
    assert!(!res.body.to_string().contains("secret"));
    assert_eq!(res.body["key_hint"], "…abcd");
    let stored: String = t.exec(|db| db.query_row("SELECT api_key FROM group_ai_settings WHERE group_id=?", [group_a], |r| r.get(0))).unwrap();
    assert_eq!(stored, KEY, "stored trimmed");

    // Per-workspace: A is enabled for employees, B (and A's clients) are not.
    let cfg = t.call("GET", "/api/ai/config", Some(&member), None).await;
    assert_eq!(cfg.body, json!({"enabled": true, "model": "anthropic/claude-3.5-sonnet"}));
    assert_eq!(t.call("GET", "/api/ai/config", Some(&client), None).await.body, json!({"enabled": false, "model": null}));
    assert_eq!(t.call("GET", "/api/ai/config", Some(&admin_b), None).await.body, json!({"enabled": false, "model": null}));
    let res = t.call("GET", "/api/workspace/ai", Some(&admin_b), None).await;
    assert_eq!((res.body["has_key"].as_bool(), res.body["source"].as_str()), (Some(false), Some("none")));
    assert_eq!(t.call("POST", "/api/ai/stream", Some(&admin_b), Some(json!({"action":"improve","text":"x"}))).await.status, StatusCode::SERVICE_UNAVAILABLE);

    // Partial updates: missing = unchanged, null / "" = cleared (model → default, prompt → default).
    let res = t.call("PUT", "/api/workspace/ai", Some(&admin), Some(json!({"model": null, "improve_prompt": ""}))).await;
    assert_eq!((res.body["has_key"].as_bool(), res.body["model"].clone()), (Some(true), Value::Null));
    assert_eq!(res.body["effective_model"], ai::DEFAULT_MODEL);
    assert_eq!(res.body["improve_prompt"], ai::DEFAULT_IMPROVE_PROMPT);
    let res = t.call("PUT", "/api/workspace/ai", Some(&admin), Some(json!({"api_key": null}))).await;
    assert_eq!((res.body["has_key"].as_bool(), res.body["source"].as_str(), res.body["key_hint"].clone()), (Some(false), Some("none"), Value::Null));
    assert_eq!(t.call("GET", "/api/ai/config", Some(&member), None).await.body["enabled"], false);
}

#[tokio::test]
async fn workspace_key_enables_ai_and_improve_uses_the_workspace_prompt() {
    let t = &TestApp::new(131);
    let group_a = t.group("A");
    let group_b = t.group("B");
    let admin = member_with_id(t, 7311, group_a, "Admin");
    let member = member_with_id(t, 7312, group_a, "Member");
    let admin_b = member_with_id(t, 7313, group_b, "Admin");

    let seen: Arc<Mutex<Vec<(String, Value)>>> = Arc::default();
    let model_calls = Arc::new(Mutex::new(0));
    let (log, count) = (seen.clone(), model_calls.clone());
    let upstream = Router::new()
        .route("/v1/chat/completions", post(move |headers: HeaderMap, Json(body): Json<Value>| {
            let log = log.clone();
            async move {
                let auth = headers.get("authorization").and_then(|v| v.to_str().ok()).unwrap_or_default().to_string();
                // A model that always reasons rejects `reasoning.enabled=false` (like OpenAI's o-series).
                let rejected = body["model"] == "strict/model" && body["reasoning"]["enabled"] == false;
                log.lock().unwrap().push((auth, body));
                if rejected { return (StatusCode::BAD_REQUEST, Json(json!({"error": {"message": "reasoning cannot be disabled"}}))).into_response(); }
                let sse = "data: {\"choices\":[{\"delta\":{\"content\":\"Hello\"}}]}\n\ndata: {\"choices\":[{\"delta\":{\"content\":\" world\"}}]}\n\ndata: [DONE]\n\n";
                ([(header::CONTENT_TYPE, "text/event-stream")], sse.to_string()).into_response()
            }
        }))
        .route("/v1/models", get(move || {
            let count = count.clone();
            async move {
                *count.lock().unwrap() += 1;
                Json(json!({"data": [
                    {"id": "openai/gpt-4o-mini", "name": "OpenAI: GPT-4o-mini", "context_length": 128000, "pricing": {"prompt": "0.00000015", "completion": "0.0000006"}},
                    {"id": "anthropic/claude-3.5-sonnet", "name": "Anthropic: Claude 3.5 Sonnet", "context_length": 200000},
                    {"id": "bad id", "name": "Bad"},
                ]}))
            }
        }));
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    tokio::spawn(async move { axum::serve(listener, upstream).await.unwrap() });
    let base = format!("http://{addr}/v1");
    let mut state = t.state.clone();
    state.ai = ai::AiConfig::for_tests(&base);
    let app = build_app(state);
    let send = |method: &str, uri: &str, cookie: &str, body: Option<Value>| {
        let mut b = Request::builder().method(method).uri(uri).header("host", "localhost:3001").header("cookie", cookie);
        if body.is_some() { b = b.header("content-type", "application/json"); }
        b.body(body.map(|v| Body::from(v.to_string())).unwrap_or_else(Body::empty)).unwrap()
    };
    let improve = json!({"action": "improve", "text": "hello wrld", "context": "The whole note"});

    // No workspace key: disabled (there is no server-wide key).
    let res = t.send(&app, send("GET", "/api/workspace/ai", &admin, None)).await;
    assert_eq!((res.body["source"].as_str(), res.body["effective_model"].clone()), (Some("none"), Value::Null));
    assert_eq!(t.send(&app, send("POST", "/api/ai/stream", &member, Some(improve.clone()))).await.status, StatusCode::SERVICE_UNAVAILABLE);

    // Workspace key, default model and improve prompt.
    let res = t.send(&app, send("PUT", "/api/workspace/ai", &admin, Some(json!({"api_key": KEY})))).await;
    assert_eq!((res.status, res.body["source"].as_str()), (StatusCode::OK, Some("workspace")));
    let cfg = t.send(&app, send("GET", "/api/ai/config", &member, None)).await;
    assert_eq!(cfg.body, json!({"enabled": true, "model": ai::DEFAULT_MODEL}));
    let res = t.send(&app, send("POST", "/api/ai/stream", &member, Some(improve.clone()))).await;
    assert_eq!((res.status, res.body.clone()), (StatusCode::OK, Value::String("Hello world".into())));
    {
        let seen = seen.lock().unwrap();
        let (auth, body) = seen.last().unwrap();
        assert_eq!((auth.clone(), body["model"].as_str()), (format!("Bearer {KEY}"), Some(ai::DEFAULT_MODEL)));
        assert_eq!(body["reasoning"], json!({"enabled": false}), "reasoning off for rewrites");
        assert_eq!(body["messages"], json!([{"role":"system","content": ai::DEFAULT_IMPROVE_PROMPT}, {"role":"user","content":"hello wrld"}]));
    }

    // Custom prompt.
    let res = t.send(&app, send("PUT", "/api/workspace/ai", &admin, Some(json!({"improve_prompt": "Talk like a pirate:"})))).await;
    assert_eq!(res.status, StatusCode::OK, "{:?}", res.body);
    let res = t.send(&app, send("POST", "/api/ai/stream", &member, Some(improve.clone()))).await;
    assert_eq!(res.status, StatusCode::OK, "{:?}", res.body);
    {
        let seen = seen.lock().unwrap();
        let (auth, body) = seen.last().unwrap();
        assert_eq!(auth, &format!("Bearer {KEY}"));
        assert_eq!(body["model"], ai::DEFAULT_MODEL);
        assert_eq!(body["messages"], json!([{"role":"system","content":"Talk like a pirate:"}, {"role":"user","content":"hello wrld"}]), "context is not sent for improve");
    }
    let res = t.send(&app, send("POST", "/api/ai/stream", &member, Some(json!({"action":"improve","text":"  "})))).await;
    assert_eq!(res.status, StatusCode::BAD_REQUEST);

    // A model that can't turn reasoning off is retried with low effort.
    let res = t.send(&app, send("PUT", "/api/workspace/ai", &admin, Some(json!({"model": "strict/model"})))).await;
    assert_eq!(res.status, StatusCode::OK, "{:?}", res.body);
    let res = t.send(&app, send("POST", "/api/ai/stream", &member, Some(improve.clone()))).await;
    assert_eq!((res.status, res.body.clone()), (StatusCode::OK, Value::String("Hello world".into())));
    {
        let seen = seen.lock().unwrap();
        let tries: Vec<&Value> = seen.iter().rev().take(2).map(|(_, b)| &b["reasoning"]).collect();
        assert_eq!(tries, [&json!({"effort": "low", "exclude": true}), &json!({"enabled": false})]);
    }
    let res = t.send(&app, send("PUT", "/api/workspace/ai", &admin, Some(json!({"model": null})))).await;
    assert_eq!(res.status, StatusCode::OK, "{:?}", res.body);

    // Reasoning level per workspace: off by default, a level is sent as its effort; bad values are refused.
    let res = t.send(&app, send("GET", "/api/workspace/ai", &admin, None)).await;
    assert_eq!((res.body["reasoning"].clone(), res.body["reasoning_levels"][0].clone()), (Value::Null, json!("minimal")));
    let res = t.send(&app, send("PUT", "/api/workspace/ai", &admin, Some(json!({"reasoning": "ultra"})))).await;
    assert_eq!(res.status, StatusCode::BAD_REQUEST);
    let res = t.send(&app, send("PUT", "/api/workspace/ai", &admin, Some(json!({"reasoning": "Medium"})))).await;
    assert_eq!((res.status, res.body["reasoning"].clone()), (StatusCode::OK, json!("medium")));
    let res = t.send(&app, send("POST", "/api/ai/stream", &member, Some(improve.clone()))).await;
    assert_eq!(res.status, StatusCode::OK, "{:?}", res.body);
    assert_eq!(seen.lock().unwrap().last().unwrap().1["reasoning"], json!({"effort": "medium", "exclude": true}));
    let res = t.send(&app, send("PUT", "/api/workspace/ai", &admin, Some(json!({"reasoning": "off"})))).await;
    assert_eq!((res.status, res.body["reasoning"].clone()), (StatusCode::OK, Value::Null));

    // The other workspace has no key of its own: still disabled.
    assert_eq!(t.send(&app, send("POST", "/api/ai/stream", &admin_b, Some(improve))).await.status, StatusCode::SERVICE_UNAVAILABLE);

    // Model list: filtered, sorted, invalid ids dropped, fetched once (cached).
    let res = t.send(&app, send("GET", "/api/workspace/ai/models", &admin, None)).await;
    assert_eq!(res.status, StatusCode::OK, "{:?}", res.body);
    assert_eq!(res.body, json!([
        {"id": "anthropic/claude-3.5-sonnet", "name": "Anthropic: Claude 3.5 Sonnet", "context_length": 200000, "input_price": null, "output_price": null},
        {"id": "openai/gpt-4o-mini", "name": "OpenAI: GPT-4o-mini", "context_length": 128000, "input_price": 0.15, "output_price": 0.6},
    ]));
    let res = t.send(&app, send("GET", "/api/workspace/ai/models?q=MINI%20openai", &admin, None)).await;
    assert_eq!(res.body.as_array().unwrap().len(), 1);
    assert_eq!(res.body[0]["id"], "openai/gpt-4o-mini");
    assert_eq!(*model_calls.lock().unwrap(), 1, "served from the cache");
    assert_eq!(t.send(&app, send("GET", "/api/workspace/ai/models", &member, None)).await.status, StatusCode::FORBIDDEN);
}
