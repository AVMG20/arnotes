// Integration tests for personal MCP tokens (/api/mcp/tokens) and the MCP endpoint (POST /mcp).
use super::*;

fn scopes(projects: Value, project_access: &str, notes: Value, notes_access: &str) -> Value {
    json!({"projects": projects, "project_access": project_access, "notes": notes, "notes_access": notes_access})
}
fn full() -> Value { scopes(json!("all"), "write", json!("all"), "write") }

async fn make_token(t: &TestApp, cookie: &str, scopes: Value) -> (i64, String) {
    let res = t.call("POST", "/api/mcp/tokens", Some(cookie), Some(json!({"name": "Claude Code", "scopes": scopes}))).await;
    assert_eq!(res.status, StatusCode::OK, "{:?}", res.body);
    (res.body["id"].as_i64().unwrap(), res.body["token"].as_str().unwrap().to_string())
}

async fn post_mcp(t: &TestApp, headers: &[(&str, &str)], body: Value) -> Res {
    let mut b = Request::builder().method("POST").uri("/mcp").header("host", "localhost:3001").header("content-type", "application/json");
    for (k, v) in headers { b = b.header(*k, *v); }
    t.send(&t.app, b.body(Body::from(body.to_string())).unwrap()).await
}
async fn rpc(t: &TestApp, token: &str, method: &str, params: Value) -> Res {
    let auth = format!("Bearer {token}");
    post_mcp(t, &[("authorization", &auth)], json!({"jsonrpc": "2.0", "id": 7, "method": method, "params": params})).await
}
/// tools/call → (isError, parsed JSON text or the raw message).
async fn tool(t: &TestApp, token: &str, name: &str, args: Value) -> (bool, Value) {
    let res = rpc(t, token, "tools/call", json!({"name": name, "arguments": args})).await;
    assert_eq!(res.status, StatusCode::OK, "{:?}", res.body);
    let result = &res.body["result"];
    let text = result["content"][0]["text"].as_str().unwrap_or_default();
    (result["isError"].as_bool().unwrap(), serde_json::from_str(text).unwrap_or_else(|_| json!(text)))
}
async fn tool_names(t: &TestApp, token: &str) -> Vec<String> {
    let res = rpc(t, token, "tools/list", json!({})).await;
    res.body["result"]["tools"].as_array().unwrap().iter().map(|t| t["name"].as_str().unwrap().to_string()).collect()
}

#[tokio::test]
async fn mcp_token_crud_stores_only_a_hash() {
    let t = &TestApp::new(90);
    let (group, _, admin, project) = t.workspace("mcptok").await;
    let (id, token) = make_token(t, &admin, scopes(json!([project]), "read", json!("none"), "read")).await;
    assert!(token.starts_with("arnotes_mcp_") && token.len() == 55, "{token}");
    let (hash, prefix, stored): (String, String, String) = t.exec(|db| db.query_row("SELECT token_hash, prefix, scopes FROM mcp_tokens WHERE id=?", [id], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?))).unwrap());
    assert_eq!(hash, security::sha256_hex(&token));
    assert!(token.starts_with(&prefix) && prefix.len() < 20 && !stored.contains(&token));
    let list = t.call("GET", "/api/mcp/tokens", Some(&admin), None).await;
    assert_eq!(list.body.as_array().unwrap().len(), 1);
    assert!(list.body[0].get("token").is_none() && !list.body.to_string().contains(&token), "shown once");
    assert_eq!(list.body[0]["scopes"], scopes(json!([project]), "read", json!("none"), "read"));

    // Validation: bad scopes, projects the member can't see, blank name.
    let bad = t.call("POST", "/api/mcp/tokens", Some(&admin), Some(json!({"name":"x","scopes":{"projects":"some"}}))).await;
    assert_eq!(bad.status, StatusCode::BAD_REQUEST);
    let member = t.member("Mia", "mia@mcp.example", None);
    t.join(group, member, "Member");
    let mia = t.session(member, Some(group));
    let res = t.call("POST", "/api/mcp/tokens", Some(&mia), Some(json!({"name":"x","scopes": scopes(json!([project]), "read", json!("none"), "read")}))).await;
    assert_eq!(res.status, StatusCode::BAD_REQUEST, "no access to that project");
    assert_eq!(t.call("POST", "/api/mcp/tokens", Some(&admin), Some(json!({"name":"  ","scopes": full()}))).await.status, StatusCode::BAD_REQUEST);

    // Only the owner revokes; revoked tokens disappear and stop working.
    assert_eq!(t.call("DELETE", &format!("/api/mcp/tokens/{id}"), Some(&mia), None).await.status, StatusCode::NOT_FOUND);
    assert_eq!(rpc(t, &token, "ping", json!({})).await.status, StatusCode::OK);
    assert_eq!(t.call("DELETE", &format!("/api/mcp/tokens/{id}"), Some(&admin), None).await.status, StatusCode::NO_CONTENT);
    assert!(t.call("GET", "/api/mcp/tokens", Some(&admin), None).await.body.as_array().unwrap().is_empty());
    assert_eq!(rpc(t, &token, "ping", json!({})).await.status, StatusCode::UNAUTHORIZED);

    // At most 20 active tokens.
    for _ in 0..20 { make_token(t, &admin, full()).await; }
    let res = t.call("POST", "/api/mcp/tokens", Some(&admin), Some(json!({"name":"one too many","scopes": full()}))).await;
    assert_eq!(res.status, StatusCode::BAD_REQUEST);
}

#[tokio::test]
async fn mcp_handshake_auth_and_transport_rules() {
    let t = &TestApp::new(91);
    let (_, _, admin, project) = t.workspace("mcphs").await;
    t.task(&admin, project, "First task").await;
    let (id, token) = make_token(t, &admin, full()).await;

    let init = rpc(t, &token, "initialize", json!({"protocolVersion": "2025-06-18", "capabilities": {}, "clientInfo": {"name": "test", "version": "1"}})).await;
    assert_eq!(init.status, StatusCode::OK);
    assert_eq!(init.body["id"], 7);
    assert_eq!(init.body["result"]["protocolVersion"], "2025-06-18");
    assert_eq!(init.body["result"]["serverInfo"]["name"], "arnotes");
    assert!(init.body["result"]["capabilities"]["tools"].is_object());
    let older = rpc(t, &token, "initialize", json!({"protocolVersion": "2025-03-26"})).await;
    assert_eq!(older.body["result"]["protocolVersion"], "2025-03-26");
    let auth = format!("Bearer {token}");
    let note = post_mcp(t, &[("authorization", &auth)], json!({"jsonrpc":"2.0","method":"notifications/initialized"})).await;
    assert_eq!(note.status, StatusCode::ACCEPTED);
    assert_eq!(rpc(t, &token, "ping", json!({})).await.body["result"], json!({}));
    let names = tool_names(t, &token).await;
    for n in ["list_projects", "get_board", "list_tasks", "get_task", "create_task", "update_task", "move_task", "add_comment", "delete_task", "restore_task", "create_project", "list_notes", "get_note", "create_note", "update_note", "search"] {
        assert!(names.contains(&n.to_string()), "{n} in {names:?}");
    }
    let listed = rpc(t, &token, "tools/list", json!({})).await;
    assert!(listed.body["result"]["tools"].as_array().unwrap().iter().all(|t| t["inputSchema"]["type"] == "object"));
    let (err, board) = tool(t, &token, "get_board", json!({"project": "WEBS"})).await;
    assert!(!err, "{board}");
    assert_eq!(board["columns"][1]["tasks"][0]["title"], "First task");
    assert_eq!(board["columns"][1]["tasks"][0]["key"], "WEBS-1");
    assert_eq!(rpc(t, &token, "nope/method", json!({})).await.body["error"]["code"], -32601);
    assert_eq!(rpc(t, &token, "tools/call", json!({"name": "nope"})).await.body["error"]["code"], -32602);
    let (err, msg) = tool(t, &token, "get_task", json!({"task": "WEBS-99"})).await;
    assert!(err && msg.as_str().unwrap().contains("not found"), "{msg}");
    let parse = post_mcp(t, &[("authorization", &auth)], json!("x")).await;
    assert_eq!(parse.body["error"]["code"], -32600);

    // Transport + auth rules.
    let get = t.send(&t.app, Request::builder().uri("/mcp").header("authorization", &auth).body(Body::empty()).unwrap()).await;
    assert_eq!(get.status, StatusCode::METHOD_NOT_ALLOWED);
    let none = post_mcp(t, &[], json!({"jsonrpc":"2.0","id":1,"method":"ping"})).await;
    assert_eq!(none.status, StatusCode::UNAUTHORIZED);
    assert!(none.headers.get("www-authenticate").is_some());
    let cookie_only = post_mcp(t, &[("cookie", &admin)], json!({"jsonrpc":"2.0","id":1,"method":"ping"})).await;
    assert_eq!(cookie_only.status, StatusCode::UNAUTHORIZED, "cookies never authenticate /mcp");
    let bogus = post_mcp(t, &[("authorization", "Bearer arnotes_mcp_AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA")], json!({"jsonrpc":"2.0","id":1,"method":"ping"})).await;
    assert_eq!(bogus.status, StatusCode::UNAUTHORIZED);
    let evil = post_mcp(t, &[("authorization", &auth), ("origin", "https://evil.example")], json!({"jsonrpc":"2.0","id":1,"method":"ping"})).await;
    assert_eq!(evil.status, StatusCode::FORBIDDEN, "foreign browser origins are rejected");
    let own = post_mcp(t, &[("authorization", &auth), ("origin", "http://localhost:3001")], json!({"jsonrpc":"2.0","id":1,"method":"ping"})).await;
    assert_eq!(own.status, StatusCode::OK);
    // The same key works on the REST API (scope rules: agents_tests.rs), but never reaches sign-in.
    let api = t.send(&t.app, Request::builder().uri("/api/workspace").header("host", "localhost:3001").header("authorization", &auth).body(Body::empty()).unwrap()).await;
    assert_eq!(api.status, StatusCode::OK);
    let me = t.send(&t.app, Request::builder().uri("/api/auth/me").header("host", "localhost:3001").header("authorization", &auth).body(Body::empty()).unwrap()).await;
    assert_eq!(me.status, StatusCode::FORBIDDEN);
    // OAuth discovery gets a JSON 404, not the SPA.
    let wk = t.send(&t.app, Request::builder().uri("/.well-known/oauth-protected-resource").body(Body::empty()).unwrap()).await;
    assert_eq!(wk.status, StatusCode::NOT_FOUND);
    // last_used_at is recorded; expired tokens are refused.
    tokio::time::sleep(std::time::Duration::from_millis(100)).await;
    let used: Option<String> = t.exec(|db| db.query_row("SELECT last_used_at FROM mcp_tokens WHERE id=?", [id], |r| r.get(0)).unwrap());
    assert!(used.is_some());
    t.exec(|db| db.execute("UPDATE mcp_tokens SET expires_at=datetime('now','-1 minute') WHERE id=?", [id]).unwrap());
    assert_eq!(rpc(t, &token, "ping", json!({})).await.status, StatusCode::UNAUTHORIZED);
}

#[tokio::test]
async fn mcp_scopes_never_exceed_the_token_or_its_owner() {
    let t = &TestApp::new(92);
    let (group, _, admin, web) = t.workspace("mcpscope").await;
    let res = t.call("POST", "/api/projects", Some(&admin), Some(json!({"name":"Ops","description":"","color":"#3366ff","icon":"globe"}))).await;
    let ops = res.body["id"].as_i64().unwrap();
    t.task(&admin, web, "Web task").await;
    t.task(&admin, ops, "Ops task").await;

    // Specific projects + read-only.
    let (_, ro) = make_token(t, &admin, scopes(json!([web]), "read", json!("none"), "read")).await;
    let names = tool_names(t, &ro).await;
    assert!(!names.iter().any(|n| ["create_task", "update_task", "move_task", "add_comment", "delete_task", "restore_task", "create_project", "list_notes", "get_note", "create_note", "update_note"].contains(&n.as_str())), "{names:?}");
    // Writing to specific projects only: no new projects (they'd be outside the token's scope).
    let (_, picked_projects) = make_token(t, &admin, scopes(json!([web]), "write", json!("none"), "read")).await;
    assert!(!tool_names(t, &picked_projects).await.contains(&"create_project".to_string()));
    let (err, msg) = tool(t, &picked_projects, "create_project", json!({"name": "Nope"})).await;
    assert!(err && msg.as_str().unwrap().contains("specific projects"), "{msg}");
    let (_, projects) = tool(t, &ro, "list_projects", json!({})).await;
    let keys: Vec<&str> = projects["projects"].as_array().unwrap().iter().map(|p| p["key"].as_str().unwrap()).collect();
    assert_eq!(keys, vec!["WEBS"]);
    assert!(tool(t, &ro, "get_board", json!({"project": ops})).await.0, "other project hidden");
    assert!(tool(t, &ro, "get_task", json!({"task": "OPS-1"})).await.0);
    let (_, all) = tool(t, &ro, "list_tasks", json!({})).await;
    assert_eq!(all["total"], 1);
    let (err, msg) = tool(t, &ro, "create_task", json!({"project": "WEBS", "title": "nope"})).await;
    assert!(err && msg.as_str().unwrap().contains("read-only"), "{msg}");
    assert!(tool(t, &ro, "list_notes", json!({})).await.0);
    let (_, found) = tool(t, &ro, "search", json!({"query": "task"})).await;
    let hit_keys: Vec<&str> = found["hits"].as_array().unwrap().iter().filter_map(|h| h["key"].as_str()).collect();
    assert!(hit_keys.contains(&"WEBS-1") && !hit_keys.iter().any(|k| k.starts_with("OPS")), "{found}");

    // Notes: specific notes only; creating needs "all".
    let n1 = t.call("POST", "/api/notes", Some(&admin), Some(json!({"title":"Shared #alpha","visibility":"workspace"}))).await.body["id"].as_i64().unwrap();
    let n2 = t.call("POST", "/api/notes", Some(&admin), Some(json!({"title":"Secret","visibility":"private"}))).await.body["id"].as_i64().unwrap();
    let (_, picked) = make_token(t, &admin, scopes(json!("all"), "read", json!([n1]), "write")).await;
    let names = tool_names(t, &picked).await;
    assert!(names.contains(&"update_note".to_string()) && !names.contains(&"create_note".to_string()));
    let (_, notes) = tool(t, &picked, "list_notes", json!({})).await;
    assert_eq!(notes["notes"].as_array().unwrap().iter().map(|n| n["id"].as_i64().unwrap()).collect::<Vec<_>>(), vec![n1]);
    assert!(tool(t, &picked, "get_note", json!({"note": n2})).await.0);
    assert!(!tool(t, &picked, "update_note", json!({"note": n1, "append_markdown": "more"})).await.0);
    assert!(tool(t, &picked, "update_note", json!({"note": n2, "title": "hacked"})).await.0);
    assert!(tool(t, &picked, "create_note", json!({"title": "x"})).await.0);

    // A Client with an "all + write" token is still read-only on projects and can't read workspace notes.
    let client = t.member("Cleo", "cleo@mcp.example", None);
    t.join(group, client, "Client");
    t.grant(web, client, "viewer");
    let cleo = t.session(client, Some(group));
    let (_, ctok) = make_token(t, &cleo, full()).await;
    assert!(tool(t, &ctok, "create_project", json!({"name": "Client project"})).await.0, "clients can't create projects");
    let (err, msg) = tool(t, &ctok, "create_task", json!({"project": "WEBS", "title": "client task"})).await;
    assert!(err && msg.as_str().unwrap().contains("view-only"), "{msg}");
    assert!(tool(t, &ctok, "move_task", json!({"task": "WEBS-1", "state": "Done"})).await.0);
    assert!(tool(t, &ctok, "get_note", json!({"note": n1})).await.0, "clients never see notes");
    let (_, notes) = tool(t, &ctok, "list_notes", json!({})).await;
    assert!(notes["notes"].as_array().is_none_or(|n| n.is_empty()), "{notes}");
    assert!(!tool(t, &ctok, "get_task", json!({"task": "WEBS-1"})).await.0);
    let (_, ps) = tool(t, &ctok, "list_projects", json!({})).await;
    assert_eq!(ps["projects"][0]["can_edit"], false);
    let (err, msg) = tool(t, &ctok, "create_note", json!({"title": "shared", "visibility": "workspace"})).await;
    assert!(err && msg.as_str().unwrap().contains("admins and members"), "{msg}");
    let (err, _) = tool(t, &ctok, "create_note", json!({"title": "private scratch"})).await;
    assert!(err, "clients can't keep notes at all");
    // People lookups only reach the Client's own roster (Admins + project peers), never staff emails.
    let stranger = t.member("Stella Staff", "stella@mcp.example", None);
    t.join(group, stranger, "Member");
    t.grant(ops, stranger, "editor");
    for who in ["Stella", "stella@mcp.example", &stranger.to_string()] {
        let (err, msg) = tool(t, &ctok, "list_tasks", json!({"assignee": who})).await;
        assert!(err && msg.as_str().unwrap().starts_with("Nobody called"), "{who}: {msg}");
    }
    let (err, msg) = tool(t, &ctok, "list_tasks", json!({"assignee": "S"})).await;
    assert!(err && !msg.as_str().unwrap().contains("Stella Staff"), "{msg}");
    let (err, msg) = tool(t, &ctok, "list_tasks", json!({"assignee": "admin-mcpscope@example.com"})).await;
    assert!(err, "no email lookups for Clients: {msg}");
    assert!(!tool(t, &ctok, "list_tasks", json!({"assignee": "Admin"})).await.0);
    assert!(!tool(t, &ctok, "list_tasks", json!({"assignee": "cleo@mcp.example"})).await.0);
    assert!(!tool(t, &ro, "list_tasks", json!({"assignee": "stella@mcp.example"})).await.0, "employees still look people up by email");

    // Archived projects disappear; leaving the workspace kills the token.
    let (_, full_tok) = make_token(t, &admin, full()).await;
    assert_eq!(t.call("POST", &format!("/api/projects/{ops}/archive"), Some(&admin), Some(json!({}))).await.status, StatusCode::OK);
    let (_, projects) = tool(t, &full_tok, "list_projects", json!({})).await;
    assert_eq!(projects["projects"].as_array().unwrap().len(), 1);
    assert!(tool(t, &full_tok, "get_task", json!({"task": "OPS-1"})).await.0);
    t.exec(|db| db.execute("DELETE FROM group_members WHERE member_id=?", [client]).unwrap());
    assert_eq!(rpc(t, &ctok, "ping", json!({})).await.status, StatusCode::UNAUTHORIZED);
}

#[tokio::test]
async fn mcp_task_and_note_writes_fire_the_usual_events() {
    let t = &TestApp::new(93);
    let (_, admin_id, admin, _) = t.workspace("mcpwrite").await;
    let label = t.call("POST", "/api/labels", Some(&admin), Some(json!({"name":"Bug","color":"#ff0000"}))).await.body["id"].as_i64().unwrap();
    let (_, token) = make_token(t, &admin, full()).await;
    let mut rx = t.state.events.subscribe();

    let (err, created) = tool(t, &token, "create_task", json!({
        "project": "webs", "title": "Fix login", "description_markdown": "Steps:\n\n- [ ] reproduce\n- [x] triage\n\nSee [docs](https://example.com) and [bad](javascript:alert(1))",
        "assignee": "me", "priority": "high", "due_date": "2026-10-01", "labels": ["bug"], "state": "In Progress",
    })).await;
    assert!(!err, "{created}");
    assert_eq!((created["key"].as_str(), created["state"].as_str(), created["assignee"].as_str(), created["priority"].as_str()), (Some("WEBS-1"), Some("In Progress"), Some("Admin"), Some("high")));
    assert_eq!(created["labels"], json!(["Bug"]));
    let id = created["id"].as_i64().unwrap();
    let task = t.exec(|db| tasks::get_task(db, id).unwrap());
    assert_eq!(task.label_ids, vec![label]);
    assert!(task.description.contains("\"taskItem\"") && task.description.contains("https://example.com") && !task.description.contains("javascript:"));
    let events = drain_events(&mut rx);
    assert!(events.iter().any(|(_, v)| v["type"] == "task_changed" && v["task_id"] == id && v["actor_id"] == admin_id), "realtime event as the owner");

    let (_, second) = tool(t, &token, "create_task", json!({"project": "WEBS", "title": "Second"})).await;
    assert_eq!(second["state"], "Todo");
    // Move to Done → state + activity + event; then back to the top of Todo, above WEBS-2.
    let (err, moved) = tool(t, &token, "move_task", json!({"task": "WEBS-1", "state": "done"})).await;
    assert!(!err, "{moved}");
    assert_eq!(moved["state"], "Done");
    let events = drain_events(&mut rx);
    assert!(events.iter().any(|(_, v)| v["type"] == "task_changed" && v["task"]["status"] == "done"));
    let activity: i64 = t.exec(|db| db.query_row("SELECT COUNT(*) FROM task_updates WHERE task_id=? AND content LIKE 'changed status%' AND member_id=?", params![id, admin_id], |r| r.get(0)).unwrap());
    assert_eq!(activity, 1);
    let (err, _) = tool(t, &token, "move_task", json!({"task": "WEBS-1", "state": "Todo", "before": "WEBS-2"})).await;
    assert!(!err);
    let (_, board) = tool(t, &token, "get_board", json!({"project": "WEBS", "state": "Todo"})).await;
    let order: Vec<&str> = board["columns"][0]["tasks"].as_array().unwrap().iter().map(|t| t["key"].as_str().unwrap()).collect();
    assert_eq!(order, vec!["WEBS-1", "WEBS-2"]);

    // update_task (null clears) + get_task renders Markdown back.
    let (err, updated) = tool(t, &token, "update_task", json!({"task": "WEBS-1", "title": "Fix login flow", "assignee": null, "due_date": null, "priority": "low"})).await;
    assert!(!err, "{updated}");
    assert!(updated.get("assignee").is_none() && updated.get("due_date").is_none());
    assert!(tool(t, &token, "update_task", json!({"task": "WEBS-1", "priority": "whenever"})).await.0);
    let (_, comment) = tool(t, &token, "add_comment", json!({"task": "WEBS-1", "markdown": "Looks **good**"})).await;
    assert!(comment["id"].as_i64().is_some());
    assert!(drain_events(&mut rx).iter().any(|(_, v)| v["type"] == "comment" && v["task_id"] == id));
    let (_, full_task) = tool(t, &token, "get_task", json!({"task": "WEBS-1"})).await;
    assert_eq!(full_task["title"], "Fix login flow");
    assert!(full_task["description_markdown"].as_str().unwrap().contains("- [ ] reproduce\n- [x] triage"), "{full_task}");
    assert_eq!(full_task["comments"][0]["markdown"], "Looks **good**");

    // Move to another project (existing move logic: new key, mapped state).
    let res = t.call("POST", "/api/projects", Some(&admin), Some(json!({"name":"Ops","description":"","color":"#3366ff","icon":"globe"}))).await;
    assert_eq!(res.status, StatusCode::OK);
    let (err, moved) = tool(t, &token, "move_task", json!({"task": "WEBS-2", "project": "OPS"})).await;
    assert!(!err, "{moved}");
    assert_eq!((moved["key"].as_str(), moved["state"].as_str()), (Some("OPS-1"), Some("Todo")));

    // Notes: create (tags extracted, event), append, read back.
    let (err, note) = tool(t, &token, "create_note", json!({"title": "Standup", "markdown": "# Notes #meeting\n\n- [ ] follow up", "visibility": "workspace"})).await;
    assert!(!err, "{note}");
    assert_eq!(note["tags"], json!(["meeting"]));
    let nid = note["id"].as_i64().unwrap();
    assert!(drain_events(&mut rx).iter().any(|(_, v)| v["type"] == "note" && v["note"]["id"] == nid));
    let (err, _) = tool(t, &token, "update_note", json!({"note": nid, "append_markdown": "Added #later"})).await;
    assert!(!err);
    let (_, got) = tool(t, &token, "get_note", json!({"note": nid})).await;
    assert_eq!(got["markdown"], "# Notes #meeting\n\n- [ ] follow up\n\nAdded #later");
    assert_eq!(got["tags"], json!(["meeting", "later"]));
    let (_, listed) = tool(t, &token, "list_notes", json!({"tags": ["#later"]})).await;
    assert_eq!(listed["total"], 1);
    let (_, found) = tool(t, &token, "list_notes", json!({"query": "follow"})).await;
    assert_eq!(found["notes"][0]["id"], nid);

    // Create a project, then a task in it.
    let (err, created) = tool(t, &token, "create_project", json!({"name": "Marketing site", "key": "MKT", "description": "Landing pages"})).await;
    assert!(!err, "{created}");
    assert_eq!((created["key"].as_str(), created["name"].as_str()), (Some("MKT"), Some("Marketing site")));
    assert!(!created["states"].as_array().unwrap().is_empty(), "default workflow states");
    let (err, task) = tool(t, &token, "create_task", json!({"project": "MKT", "title": "Hero copy"})).await;
    assert!(!err, "{task}");
    assert_eq!(task["key"], "MKT-1");
    assert!(tool(t, &token, "create_project", json!({"name": "Dup", "key": "MKT"})).await.0, "keys are unique");

    // The author changes who the note is shared with.
    let (err, shared) = tool(t, &token, "update_note", json!({"note": nid, "project": "OPS"})).await;
    assert!(!err, "{shared}");
    assert_eq!(shared["visibility"], "project");
    let (err, private) = tool(t, &token, "update_note", json!({"note": nid, "visibility": "private"})).await;
    assert!(!err, "{private}");
    assert_eq!((private["visibility"].as_str(), private["project_id"].clone()), (Some("private"), Value::Null));
    assert!(tool(t, &token, "update_note", json!({"note": nid, "visibility": "project"})).await.0, "project sharing needs a project");
}

#[tokio::test]
async fn mcp_delete_task_moves_it_to_the_trash() {
    let t = &TestApp::new(97);
    let (_, _, admin, project) = t.workspace("mcpdel").await;
    let parent = t.task(&admin, project, "Parent").await["id"].as_i64().unwrap();
    let child = t.call("POST", "/api/tasks", Some(&admin), Some(json!({"project_id": project, "title": "Child", "parent_id": parent}))).await.body["id"].as_i64().unwrap();
    let (_, token) = make_token(t, &admin, full()).await;
    let deleted = |id: i64| t.exec(|db| db.query_row("SELECT deleted_at IS NOT NULL FROM tasks WHERE id=?", [id], |r| r.get::<_, bool>(0)).unwrap());

    // Deleting a sub-task trashes only it; deleting the parent takes its sub-tasks along.
    let (err, out) = tool(t, &token, "delete_task", json!({"task": child})).await;
    assert!(!err, "{out}");
    assert!(deleted(child) && !deleted(parent));
    let (err, out) = tool(t, &token, "restore_task", json!({"task": child})).await;
    assert!(!err && !deleted(child), "{out}");
    let key: String = t.exec(|db| db.query_row("SELECT p.identifier || '-' || t.seq FROM tasks t JOIN projects p ON p.id=t.project_id WHERE t.id=?", [parent], |r| r.get(0)).unwrap());
    let (err, out) = tool(t, &token, "delete_task", json!({"task": key})).await;
    assert!(!err, "{out}");
    assert_eq!(out["subtasks_trashed"], 1);
    assert!(deleted(parent) && deleted(child), "soft delete keeps the rows");
    let (err, _) = tool(t, &token, "get_task", json!({"task": parent})).await;
    assert!(err, "trashed tasks are gone from reads");
    let (err, msg) = tool(t, &token, "delete_task", json!({"task": parent})).await;
    assert!(err, "{msg}");
    let (err, out) = tool(t, &token, "restore_task", json!({"task": parent})).await;
    assert!(!err && !deleted(parent) && !deleted(child), "{out}");
    let (err, msg) = tool(t, &token, "restore_task", json!({"task": parent})).await;
    assert!(err && msg.to_string().contains("not in the trash"), "{msg}");

    // Unknown or invisible ids are "not found", never "not in the trash" (no probing).
    let (err, msg) = tool(t, &token, "restore_task", json!({"task": 999_999})).await;
    assert!(err && msg.to_string().contains("not found"), "{msg}");

    // Read-only tokens can't delete.
    let (_, ro) = make_token(t, &admin, scopes(json!("all"), "read", json!("none"), "read")).await;
    let (err, _) = tool(t, &ro, "delete_task", json!({"task": parent})).await;
    assert!(err && !deleted(parent));
}

#[tokio::test]
async fn mcp_sets_custom_properties_by_name() {
    let t = &TestApp::new(98);
    let (_, _, admin, project) = t.workspace("mcpprops").await;
    let admin = &admin;
    let field = |body: Value| async move {
        let res = t.call("POST", &format!("/api/projects/{project}/fields"), Some(admin), Some(body)).await;
        assert_eq!(res.status, StatusCode::OK, "{:?}", res.body);
    };
    field(json!({"name": "Asana", "kind": "url"})).await;
    field(json!({"name": "Branch", "kind": "text"})).await;
    field(json!({"name": "Team", "kind": "select", "options": [{"label": "Design", "color": "#ff0000"}, {"label": "Engineering", "color": "#00ff00"}]})).await;
    field(json!({"name": "Hours", "kind": "number"})).await;
    field(json!({"name": "Reviewer", "kind": "person"})).await;
    field(json!({"name": "Blocked", "kind": "checkbox"})).await;
    let (_, token) = make_token(t, admin, full()).await;

    // list_projects tells the agent which properties exist.
    let (_, projects) = tool(t, &token, "list_projects", json!({})).await;
    let props = projects["projects"][0]["properties"].to_string();
    assert!(props.contains("Asana") && props.contains("Engineering"), "{props}");

    let key: String = t.exec(|db| db.query_row("SELECT identifier FROM projects WHERE id=?", [project], |r| r.get(0)).unwrap());
    let (err, created) = tool(t, &token, "create_task", json!({"project": key, "title": "Example", "properties": {
        "asana": "https://app.asana.com/0/0/123", "Branch": "ASANA-123", "Team": "engineering", "Hours": "2.5", "Reviewer": "me", "Blocked": true,
    }})).await;
    assert!(!err, "{created}");
    let task = created["key"].as_str().unwrap().to_string();
    let (_, full_task) = tool(t, &token, "get_task", json!({"task": task})).await;
    let p = &full_task["properties"];
    assert_eq!((p["Asana"].as_str(), p["Branch"].as_str(), p["Team"].as_str(), p["Hours"].as_f64(), p["Blocked"].as_bool()),
        (Some("https://app.asana.com/0/0/123"), Some("ASANA-123"), Some("Engineering"), Some(2.5), Some(true)), "{full_task}");
    assert_eq!(p["Reviewer"].as_str(), Some("Admin"));

    // update_task touches only the named properties; null clears one.
    let (err, out) = tool(t, &token, "update_task", json!({"task": task, "properties": {"Branch": "ASANA-456", "Hours": null}})).await;
    assert!(!err, "{out}");
    let (_, after) = tool(t, &token, "get_task", json!({"task": task})).await;
    assert_eq!((after["properties"]["Branch"].as_str(), after["properties"].get("Hours"), after["properties"]["Team"].as_str()),
        (Some("ASANA-456"), None, Some("Engineering")), "{after}");

    // A whole number given as text is stored like the app stores it (3, not 3.0).
    let (err, out) = tool(t, &token, "update_task", json!({"task": task, "properties": {"Hours": "3"}})).await;
    assert!(!err, "{out}");
    let stored: String = t.exec(|db| db.query_row("SELECT v.value FROM task_field_values v JOIN fields f ON f.id=v.field_id WHERE f.name='Hours'", [], |r| r.get(0)).unwrap());
    assert_eq!(stored, "3");

    // Helpful errors.
    let (err, msg) = tool(t, &token, "update_task", json!({"task": task, "properties": {"Sprint": "1"}})).await;
    assert!(err && msg.to_string().contains("Available"), "{msg}");
    let (err, msg) = tool(t, &token, "update_task", json!({"task": task, "properties": {"Team": "Marketing"}})).await;
    assert!(err && msg.to_string().contains("Options: Design, Engineering"), "{msg}");
    let (err, msg) = tool(t, &token, "update_task", json!({"task": task, "properties": {"Blocked": "yes"}})).await;
    assert!(err && msg.to_string().contains("true or false"), "{msg}");
}

#[tokio::test]
async fn mcp_create_property_needs_the_permission() {
    let t = &TestApp::new(101);
    let (_, _, admin, project) = t.workspace("mcpnewprop").await;
    let key: String = t.exec(|db| db.query_row("SELECT identifier FROM projects WHERE id=?", [project], |r| r.get(0)).unwrap());
    let (_, plain) = make_token(t, &admin, full()).await;
    assert!(!tool_names(t, &plain).await.contains(&"create_property".to_string()));
    let mut scopes = full();
    scopes["manage_properties"] = json!(true);
    let (_, token) = make_token(t, &admin, scopes).await;
    assert!(tool_names(t, &token).await.contains(&"create_property".to_string()));

    let (err, out) = tool(t, &token, "create_property", json!({"project": key, "name": "Team", "kind": "select", "options": ["Design", "Engineering"]})).await;
    assert!(!err, "{out}");
    assert_eq!(out["options"], json!(["Design", "Engineering"]));
    let (err, msg) = tool(t, &token, "create_property", json!({"project": key, "name": "team", "kind": "text"})).await;
    assert!(err && msg.to_string().contains("already exists"), "{msg}");
    let (err, msg) = tool(t, &token, "create_property", json!({"project": key, "name": "Kind", "kind": "select"})).await;
    assert!(err && msg.to_string().contains("options"), "{msg}");
    // The new property can be set right away.
    let (err, created) = tool(t, &token, "create_task", json!({"project": key, "title": "x", "properties": {"Team": "Design"}})).await;
    assert!(!err, "{created}");
}

#[tokio::test]
async fn mcp_properties_refuse_bad_values_and_change_nothing() {
    let t = &TestApp::new(99);
    let (group, _, admin, project) = t.workspace("mcpprops-bad").await;
    let admin = &admin;
    let field = |p: i64, body: Value| async move {
        let res = t.call("POST", &format!("/api/projects/{p}/fields"), Some(admin), Some(body)).await;
        assert_eq!(res.status, StatusCode::OK, "{:?}", res.body);
        res.body["id"].as_i64().unwrap()
    };
    field(project, json!({"name": "Branch", "kind": "text"})).await;
    field(project, json!({"name": "Link", "kind": "url"})).await;
    field(project, json!({"name": "Hours", "kind": "number"})).await;
    field(project, json!({"name": "Launch", "kind": "date"})).await;
    field(project, json!({"name": "Channels", "kind": "multi_select", "options": [{"label": "Mail", "color": "#ff0000"}, {"label": "Social", "color": "#00ff00"}]})).await;
    field(project, json!({"name": "Reviewer", "kind": "person"})).await;
    let other_project = t.call("POST", "/api/projects", Some(admin), Some(json!({"name":"Other","description":"","color":"#ff6600","icon":"globe"}))).await.body["id"].as_i64().unwrap();
    let foreign_field = field(other_project, json!({"name": "Secret", "kind": "text"})).await;
    let (_, token) = make_token(t, admin, full()).await;
    let task = t.task(admin, project, "Target").await["id"].as_i64().unwrap();
    let set = |props: Value| { let token = token.clone(); async move { tool(t, &token, "update_task", json!({"task": task, "properties": props})).await } };
    let props = || async { tool(t, &token, "get_task", json!({"task": task})).await.1["properties"].clone() };

    assert!(!set(json!({"  branch ": "main", "Hours": " 7 ", "channels": "social"})).await.0, "names are trimmed / case-insensitive, one label is a list of one");
    let before = props().await;
    assert_eq!((before["Branch"].as_str(), before["Hours"].as_i64(), before["Channels"].clone()), (Some("main"), Some(7), json!(["Social"])), "{before}");

    let member = t.member("Mia", "mia@mcpprops.test", None);
    t.join(group, member, "Member"); // in the workspace, but not in the project
    for bad in [
        json!("Branch=main"), json!([{"Branch": "x"}]),
        json!({"Hours": "seven"}), json!({"Hours": "1e400"}), json!({"Hours": true}), json!({"Hours": [1]}),
        json!({"Launch": "2026-13-45"}), json!({"Launch": 20260101}), json!({"Launch": "next week"}),
        json!({"Link": "javascript:alert(1)"}), json!({"Link": 42}),
        json!({"Branch": "x".repeat(10_001)}), json!({"Branch": {"nested": true}}),
        json!({"Channels": ["Mail", "Print"]}), json!({"Channels": [1]}),
        json!({"Reviewer": "nobody at all"}), json!({"Reviewer": "mia@mcpprops.test"}), json!({"Reviewer": member}),
        json!({(foreign_field.to_string()): "leak"}), json!({"Secret": "leak"}),
        // A valid change next to a bad one: all or nothing.
        json!({"Branch": "changed", "Hours": "NaN"}),
    ] {
        let (err, msg) = set(bad.clone()).await;
        assert!(err, "{bad} was accepted: {msg}");
    }
    assert_eq!(props().await, before, "failed updates change nothing");
    let foreign_value: i64 = t.exec(|db| db.query_row("SELECT COUNT(*) FROM task_field_values WHERE field_id=?", [foreign_field], |r| r.get(0)).unwrap());
    assert_eq!(foreign_value, 0);

    // A read-only key can't set properties, even on create.
    let (_, ro) = make_token(t, admin, scopes(json!("all"), "read", json!("none"), "read")).await;
    let (err, _) = tool(t, &ro, "update_task", json!({"task": task, "properties": {"Branch": "ro"}})).await;
    assert!(err);
    assert_eq!(props().await, before);
}

#[tokio::test]
async fn mcp_delete_and_restore_edge_cases() {
    let t = &TestApp::new(96);
    let (group, _, admin, project) = t.workspace("mcpdel-edge").await;
    let parent = t.task(&admin, project, "Parent").await["id"].as_i64().unwrap();
    let child = t.call("POST", "/api/tasks", Some(&admin), Some(json!({"project_id": project, "title": "Child", "parent_id": parent}))).await.body["id"].as_i64().unwrap();
    let (_, token) = make_token(t, &admin, full()).await;
    let parent_of = |id: i64| t.exec(|db| db.query_row("SELECT parent_id FROM tasks WHERE id=?", [id], |r| r.get::<_, Option<i64>>(0)).unwrap());
    let deleted = |id: i64| t.exec(|db| db.query_row("SELECT deleted_at IS NOT NULL FROM tasks WHERE id=?", [id], |r| r.get::<_, bool>(0)).unwrap());

    // Odd references: whitespace, '#', lower-case keys work; junk and seq 0 are "not found".
    let key: String = t.exec(|db| db.query_row("SELECT lower(p.identifier) || '-' || t.seq FROM tasks t JOIN projects p ON p.id=t.project_id WHERE t.id=?", [child], |r| r.get(0)).unwrap());
    for junk in ["", "   ", "WEB-", "-1", "0", "WEB-0", "x-y-z", "99999999999999999999"] {
        let (err, msg) = tool(t, &token, "delete_task", json!({"task": junk})).await;
        assert!(err, "{junk:?}: {msg}");
    }
    assert!(!deleted(child) && !deleted(parent));

    // Trash the parent (child goes along), then restore only the child: it comes back detached.
    let (err, out) = tool(t, &token, "delete_task", json!({"task": format!("  #{parent} ")})).await;
    assert!(!err, "{out}");
    let (err, out) = tool(t, &token, "restore_task", json!({"task": key})).await;
    assert!(!err, "{out}");
    assert!(!deleted(child) && deleted(parent));
    assert_eq!(parent_of(child), None, "a sub-task restored without its parent is detached");
    // Restoring the parent later doesn't drag the (already live) child back under it or duplicate it.
    let (err, out) = tool(t, &token, "restore_task", json!({"task": parent})).await;
    assert!(!err && !deleted(parent), "{out}");
    assert_eq!(parent_of(child), None);

    // Project viewers can't trash, even with a full-scope key; archived projects are read-only.
    let viewer = t.member("Vic", "vic@mcpdel.test", None);
    t.join(group, viewer, "Member");
    t.grant(project, viewer, "viewer");
    let vic = t.session(viewer, Some(group));
    let (_, vic_token) = make_token(t, &vic, full()).await;
    let (err, _) = tool(t, &vic_token, "delete_task", json!({"task": parent})).await;
    assert!(err && !deleted(parent));
    assert_eq!(t.call("POST", &format!("/api/projects/{project}/archive"), Some(&admin), None).await.status, StatusCode::OK);
    let (err, _) = tool(t, &token, "delete_task", json!({"task": parent})).await;
    assert!(err && !deleted(parent), "archived project");
}

#[tokio::test]
async fn property_names_are_unique_per_project_everywhere() {
    let t = &TestApp::new(100);
    let (_, _, admin, project) = t.workspace("uniqprops").await;
    let url = format!("/api/projects/{project}/fields");
    let res = t.call("POST", &url, Some(&admin), Some(json!({"name": "Branch", "kind": "text", "options": [{"label": "ignored"}]}))).await;
    assert_eq!(res.status, StatusCode::OK, "{:?}", res.body);
    assert_eq!(res.body["options"], json!([]), "options only for select kinds");
    // Same name (any case / spacing) is refused over REST, also on rename; another project may reuse it.
    assert_eq!(t.call("POST", &url, Some(&admin), Some(json!({"name": "  branch ", "kind": "url"}))).await.status, StatusCode::CONFLICT);
    let other = t.call("POST", &url, Some(&admin), Some(json!({"name": "Asana", "kind": "url"}))).await.body["id"].as_i64().unwrap();
    assert_eq!(t.call("PUT", &format!("/api/fields/{other}"), Some(&admin), Some(json!({"name": "BRANCH"}))).await.status, StatusCode::CONFLICT);
    assert_eq!(t.call("PUT", &format!("/api/fields/{other}"), Some(&admin), Some(json!({"name": "Asana link"}))).await.status, StatusCode::OK);
    let p2 = t.call("POST", "/api/projects", Some(&admin), Some(json!({"name":"Other","description":"","color":"#ff6600","icon":"globe"}))).await.body["id"].as_i64().unwrap();
    assert_eq!(t.call("POST", &format!("/api/projects/{p2}/fields"), Some(&admin), Some(json!({"name": "Branch", "kind": "text"}))).await.status, StatusCode::OK);
    // Concurrent creates of the same name: exactly one wins.
    let (a, b) = tokio::join!(
        t.call("POST", &url, Some(&admin), Some(json!({"name": "Race", "kind": "text"}))),
        t.call("POST", &url, Some(&admin), Some(json!({"name": "race", "kind": "text"}))),
    );
    let mut statuses = vec![a.status, b.status];
    statuses.sort();
    assert_eq!(statuses, vec![StatusCode::OK, StatusCode::CONFLICT]);
}

/// TipTap comment content mentioning a member.
fn mention_doc(member_id: i64, name: &str, text: &str) -> String {
    json!({"type": "doc", "content": [{"type": "paragraph", "content": [
        {"type": "mention", "attrs": {"id": member_id.to_string(), "label": name}}, {"type": "text", "text": format!(" {text}")},
    ]}]}).to_string()
}

#[tokio::test]
async fn mcp_inbox_lists_and_marks_notifications() {
    let t = &TestApp::new(102);
    let (group, admin_id, admin, web) = t.workspace("mcpinbox").await;
    let ops = t.call("POST", "/api/projects", Some(&admin), Some(json!({"name":"Ops","description":"","color":"#3366ff","icon":"globe"}))).await.body["id"].as_i64().unwrap();
    let mia_id = t.member("Mia", "mia@inbox.example", None);
    t.join(group, mia_id, "Member");
    t.grant(web, mia_id, "editor");
    t.grant(ops, mia_id, "editor");
    let mia = t.session(mia_id, Some(group));
    let task = t.task(&admin, web, "Fix login").await["id"].as_i64().unwrap();
    assert_eq!(t.call("PATCH", &format!("/api/tasks/{task}"), Some(&admin), Some(json!({"assignee_id": mia_id}))).await.status, StatusCode::OK);
    let comment = t.call("POST", &format!("/api/tasks/{task}/comments"), Some(&admin), Some(json!({"content": mention_doc(mia_id, "Mia", "can you take a look?")}))).await;
    assert_eq!(comment.status, StatusCode::OK, "{:?}", comment.body);
    let comment_id = comment.body["id"].as_i64().unwrap();
    // A due reminder: assigned to Mia by someone else, due today.
    t.call("POST", "/api/tasks", Some(&admin), Some(json!({"project_id": ops, "title": "Ship it", "assignee_id": mia_id, "due_date": t.exec(|db| db.query_row("SELECT date('now')", [], |r| r.get::<_, String>(0)).unwrap())}))).await;

    let (_, token) = make_token(t, &mia, full()).await;
    let (err, inbox) = tool(t, &token, "list_inbox", json!({})).await;
    assert!(!err, "{inbox}");
    let items = inbox["notifications"].as_array().unwrap();
    let kinds: Vec<&str> = items.iter().map(|n| n["kind"].as_str().unwrap()).collect();
    assert_eq!(inbox["unread"], 4, "{inbox}");
    assert!(kinds.contains(&"assigned") && kinds.contains(&"mentioned") && kinds.contains(&"due_soon"), "{kinds:?}");
    let mention = items.iter().find(|n| n["kind"] == "mentioned").unwrap();
    assert_eq!((mention["task"].as_str(), mention["title"].as_str(), mention["from"].as_str(), mention["source"].as_str()), (Some("WEBS-1"), Some("Fix login"), Some("Admin"), Some("comment")));
    assert_eq!(mention["comment_id"], comment_id);
    assert!(mention["text"].as_str().unwrap().contains("@Mia can you take a look?"), "{mention}");
    assert_eq!(mention["read"], false);
    let due = items.iter().find(|n| n["kind"] == "due_soon").unwrap();
    assert_eq!((due["source"].as_str(), due.get("from")), (Some("today"), None), "a reminder is nobody's action");
    let (_, mentions) = tool(t, &token, "list_inbox", json!({"filter": "mentions"})).await;
    assert_eq!(mentions["notifications"].as_array().unwrap().len(), 1);
    let (_, one) = tool(t, &token, "list_inbox", json!({"limit": 1})).await;
    assert_eq!((one["notifications"].as_array().unwrap().len(), one["unread"].as_i64()), (1, Some(4)));

    // mark_read by id → gone from the unread list, still in "all"; tabs are told.
    let mut rx = t.state.events.subscribe();
    let mention_id = mention["id"].as_i64().unwrap();
    let (err, out) = tool(t, &token, "mark_read", json!({"ids": [mention_id]})).await;
    assert!(!err, "{out}");
    assert_eq!((out["matched"].as_i64(), out["unread"].as_i64()), (Some(1), Some(3)));
    assert!(drain_events(&mut rx).iter().any(|(_, v)| v["type"] == "notification" && v["read_sync"] == true && v["target_member_id"] == mia_id));
    let (_, unread) = tool(t, &token, "list_inbox", json!({})).await;
    assert!(!unread["notifications"].as_array().unwrap().iter().any(|n| n["id"] == mention_id));
    let (_, all) = tool(t, &token, "list_inbox", json!({"filter": "all"})).await;
    assert_eq!(all["notifications"].as_array().unwrap().iter().find(|n| n["id"] == mention_id).unwrap()["read"], true);

    // Archive by id: hidden unless include_archived.
    let assigned_id = items.iter().find(|n| n["kind"] == "assigned" && n["task"] == "OPS-1").unwrap()["id"].as_i64().unwrap();
    let (_, out) = tool(t, &token, "mark_read", json!({"ids": [assigned_id.to_string()], "archive": true})).await;
    assert_eq!(out["unread"], 2);
    let (_, all) = tool(t, &token, "list_inbox", json!({"filter": "all"})).await;
    assert!(!all["notifications"].as_array().unwrap().iter().any(|n| n["id"] == assigned_id));
    let (_, with_archived) = tool(t, &token, "list_inbox", json!({"filter": "all", "include_archived": true})).await;
    assert_eq!(with_archived["notifications"].as_array().unwrap().iter().find(|n| n["id"] == assigned_id).unwrap()["archived"], true);

    // all + unread puts every notification back to unread (archived ones don't count).
    let (_, out) = tool(t, &token, "mark_read", json!({"all": true, "unread": true})).await;
    assert_eq!(out["unread"], 3);
    let (_, out) = tool(t, &token, "mark_read", json!({"all": true})).await;
    assert_eq!(out["unread"], 0);

    // Bad arguments change nothing.
    for (args, needle) in [
        (json!({}), "ids"), (json!({"ids": [1], "all": true}), "not both"), (json!({"all": true, "archive": true}), "Archive by `ids`"),
        (json!({"ids": [1], "archive": true, "unread": true}), "can't be combined"), (json!({"ids": ["x"]}), "notification ids"),
        (json!({"ids": {"a": 1}}), "notification ids"),
    ] {
        let (err, msg) = tool(t, &token, "mark_read", args.clone()).await;
        assert!(err && msg.as_str().unwrap().contains(needle), "{args} → {msg}");
    }
    let (err, msg) = tool(t, &token, "list_inbox", json!({"filter": "everything"})).await;
    assert!(err && msg.as_str().unwrap().contains("filter"), "{msg}");

    // Someone else's notification id is never touched.
    t.call("POST", &format!("/api/tasks/{task}/comments"), Some(&mia), Some(json!({"content": "On it"}))).await;
    let admin_note: i64 = t.exec(|db| db.query_row("SELECT id FROM notifications WHERE member_id=? AND read_at IS NULL", [admin_id], |r| r.get(0)).unwrap());
    let (_, out) = tool(t, &token, "mark_read", json!({"ids": [admin_note]})).await;
    assert_eq!(out["matched"], 0);
    assert!(t.exec(|db| db.query_row("SELECT read_at IS NULL FROM notifications WHERE id=?", [admin_note], |r| r.get::<_, bool>(0)).unwrap()));

    // Read-only tokens read the inbox but can't mark it (like read-only keys on POST /inbox/read).
    let (_, ro) = make_token(t, &mia, scopes(json!("all"), "read", json!("none"), "read")).await;
    assert!(!tool_names(t, &ro).await.contains(&"mark_read".to_string()));
    let (err, msg) = tool(t, &ro, "mark_read", json!({"all": true})).await;
    assert!(err && msg.as_str().unwrap().contains("read-only"), "{msg}");
    assert_eq!(tool(t, &ro, "list_inbox", json!({})).await.1["unread"], 0);

    // A token limited to Ops neither sees nor changes WEBS notifications.
    let (_, out) = tool(t, &token, "mark_read", json!({"all": true, "unread": true})).await;
    assert_eq!(out["unread"], 3);
    let (_, ops_only) = make_token(t, &mia, scopes(json!([ops]), "write", json!("none"), "read")).await;
    let (_, inbox) = tool(t, &ops_only, "list_inbox", json!({"filter": "all"})).await;
    assert!(inbox["notifications"].as_array().unwrap().iter().all(|n| n["task"].as_str().unwrap().starts_with("OPS")), "{inbox}");
    assert_eq!(inbox["unread"], 1);
    let (_, out) = tool(t, &ops_only, "mark_read", json!({"ids": [mention_id]})).await;
    assert_eq!(out["matched"], 0, "out of the token's scope");
    let (_, out) = tool(t, &ops_only, "mark_read", json!({"all": true})).await;
    assert_eq!((out["matched"].as_i64(), out["unread"].as_i64()), (Some(2), Some(0)), "OPS-1's due reminder and its archived assignment");
    let (_, inbox) = tool(t, &token, "list_inbox", json!({})).await;
    assert_eq!(inbox["unread"], 2, "WEBS notifications stayed unread");

    // Notifications of trashed tasks are neither listed nor counted.
    assert_eq!(t.call("DELETE", &format!("/api/tasks/{task}"), Some(&admin), None).await.status, StatusCode::NO_CONTENT);
    let (_, inbox) = tool(t, &token, "list_inbox", json!({"filter": "all"})).await;
    assert!(inbox["notifications"].as_array().unwrap().iter().all(|n| n["task"] != "WEBS-1") && inbox["unread"] == 0, "{inbox}");
    let (_, out) = tool(t, &token, "mark_read", json!({"all": true})).await;
    assert_eq!(out["matched"], 2, "only OPS-1's two");
    assert_eq!(t.call("POST", &format!("/api/tasks/{task}/restore"), Some(&admin), Some(json!({}))).await.status, StatusCode::OK);

    // Losing access to a project hides its notifications.
    t.exec(|db| db.execute("DELETE FROM project_members WHERE project_id=? AND member_id=?", params![web, mia_id]).unwrap());
    let (_, inbox) = tool(t, &token, "list_inbox", json!({"filter": "all"})).await;
    assert!(inbox["notifications"].as_array().unwrap().iter().all(|n| !n["task"].as_str().unwrap().starts_with("WEBS")), "{inbox}");
}

#[tokio::test]
async fn mcp_activity_reports_recent_changes_in_scope() {
    let t = &TestApp::new(103);
    let (group, _, admin, web) = t.workspace("mcpact").await;
    let ops = t.call("POST", "/api/projects", Some(&admin), Some(json!({"name":"Ops","description":"","color":"#3366ff","icon":"globe"}))).await.body["id"].as_i64().unwrap();
    let mia_id = t.member("Mia", "mia@act.example", None);
    t.join(group, mia_id, "Member");
    t.grant(web, mia_id, "editor");
    let mia = t.session(mia_id, Some(group));
    let (_, token) = make_token(t, &admin, full()).await;
    tool(t, &token, "create_task", json!({"project": "WEBS", "title": "Fix login"})).await;
    tool(t, &token, "move_task", json!({"task": "WEBS-1", "state": "In Progress"})).await;
    tool(t, &token, "add_comment", json!({"task": "WEBS-1", "markdown": "Found the **cause**"})).await;
    let web1 = t.exec(|db| db.query_row("SELECT id FROM tasks WHERE project_id=? AND seq=1", [web], |r| r.get::<_, i64>(0)).unwrap());
    assert_eq!(t.call("POST", &format!("/api/tasks/{web1}/updates"), Some(&mia), Some(json!({"content": "On track"}))).await.status, StatusCode::OK);
    t.task(&admin, ops, "Ops task").await;

    let (err, act) = tool(t, &token, "list_activity", json!({})).await;
    assert!(!err, "{act}");
    let items = act["items"].as_array().unwrap();
    let types: Vec<&str> = items.iter().map(|i| i["type"].as_str().unwrap()).collect();
    for want in ["created", "change", "update", "comment"] { assert!(types.contains(&want), "{want} missing: {act}"); }
    let comment = items.iter().find(|i| i["type"] == "comment").unwrap();
    assert_eq!((comment["task"].as_str(), comment["title"].as_str(), comment["who"].as_str(), comment["text"].as_str()), (Some("WEBS-1"), Some("Fix login"), Some("Admin"), Some("Found the **cause**")));
    assert!(comment["comment_id"].as_i64().is_some());
    assert!(items.iter().any(|i| i["type"] == "change" && i["text"].as_str().unwrap().contains("In Progress")), "{act}");
    let update = items.iter().find(|i| i["type"] == "update").unwrap();
    assert_eq!((update["who"].as_str(), update["text"].as_str()), (Some("Mia"), Some("On track")));
    let ats: Vec<&str> = items.iter().map(|i| i["at"].as_str().unwrap()).collect();
    assert!(ats.windows(2).all(|w| w[0] >= w[1]), "newest first: {ats:?}");

    // Filters: type, person, project, task.
    let (_, only) = tool(t, &token, "list_activity", json!({"types": ["comment"]})).await;
    assert!(only["items"].as_array().unwrap().iter().all(|i| i["type"] == "comment"));
    let (_, mine) = tool(t, &token, "list_activity", json!({"person": "Mia"})).await;
    assert_eq!(mine["items"].as_array().unwrap().len(), 1);
    let (_, ops_only) = tool(t, &token, "list_activity", json!({"project": "OPS"})).await;
    assert!(ops_only["items"].as_array().unwrap().iter().all(|i| i["task"] == "OPS-1") && !ops_only["items"].as_array().unwrap().is_empty());
    let (_, one_task) = tool(t, &token, "list_activity", json!({"task": "WEBS-1", "types": ["created"]})).await;
    assert_eq!(one_task["items"].as_array().unwrap().len(), 1);
    let (_, cut) = tool(t, &token, "list_activity", json!({"limit": 1})).await;
    assert_eq!((cut["items"].as_array().unwrap().len(), cut["truncated"].as_bool()), (1, Some(true)));
    assert!(tool(t, &token, "list_activity", json!({"types": ["gossip"]})).await.0);

    // The window: old entries only with a longer `since`; bad values are refused.
    t.exec(|db| db.execute("UPDATE comments SET created_at=datetime('now','-3 days')", []).unwrap());
    let (_, recent) = tool(t, &token, "list_activity", json!({"types": ["comment"]})).await;
    assert!(recent["items"].as_array().unwrap().is_empty());
    for since in ["7d", "96h", "2020-01-01", "2020-01-01T08:30", "2020-01-01T08:30:00Z"] {
        let (err, week) = tool(t, &token, "list_activity", json!({"types": ["comment"], "since": since})).await;
        assert!(!err && week["items"].as_array().unwrap().len() == 1, "{since}: {week}");
    }
    let (_, future) = tool(t, &token, "list_activity", json!({"since": "2999-01-01"})).await;
    assert!(future["items"].as_array().unwrap().is_empty());
    let (_, today) = tool(t, &token, "list_activity", json!({"since": "today"})).await;
    let (_, yesterday) = tool(t, &token, "list_activity", json!({"since": "yesterday"})).await;
    let midnight = t.exec(|db| db.query_row("SELECT datetime('now','start of day')", [], |r| r.get::<_, String>(0)).unwrap());
    assert_eq!(today["since"], json!(midnight));
    assert!(yesterday["since"].as_str().unwrap() < midnight.as_str());
    let (_, offset) = tool(t, &token, "list_activity", json!({"since": "2020-01-01T10:00+02:00"})).await;
    assert_eq!(offset["since"], "2020-01-01 08:00:00");
    for since in ["tomorrow", "24", "-1d", "2026-13-45", "2026-02-30", "2026-10-01T24:00", "2026-10-01T10:60", "2026-10-01T10:00:61", "2026-10-01x", "h", "1e9h"] {
        let (err, msg) = tool(t, &token, "list_activity", json!({"since": since})).await;
        assert!(err && msg.as_str().unwrap().contains("since"), "{since}: {msg}");
    }

    let (err, msg) = tool(t, &token, "list_activity", json!({"task": "WEBS-1", "project": "OPS"})).await;
    assert!(err && msg.as_str().unwrap().contains("not in OPS"), "{msg}");

    // A copy into another project doesn't name the original's key (the log is read by the copy's project).
    let ops1 = t.exec(|db| db.query_row("SELECT id FROM tasks WHERE project_id=? AND seq=1", [ops], |r| r.get::<_, i64>(0)).unwrap());
    assert_eq!(t.call("POST", &format!("/api/tasks/{ops1}/duplicate"), Some(&admin), Some(json!({"project_id": web}))).await.status, StatusCode::OK);
    let (_, copies) = tool(t, &token, "list_activity", json!({"project": "WEBS", "types": ["change"]})).await;
    let texts: Vec<&str> = copies["items"].as_array().unwrap().iter().map(|i| i["text"].as_str().unwrap()).collect();
    assert!(texts.contains(&"duplicated from a task in another project") && !texts.iter().any(|t| t.contains("OPS")), "{texts:?}");

    // Scope: a WEBS-only token never sees Ops; trashed tasks drop out.
    let (_, web_only) = make_token(t, &admin, scopes(json!([web]), "read", json!("none"), "read")).await;
    let (_, act) = tool(t, &web_only, "list_activity", json!({"since": "7d"})).await;
    assert!(act["items"].as_array().unwrap().iter().all(|i| i["task"].as_str().unwrap().starts_with("WEBS")), "{act}");
    assert!(tool(t, &web_only, "list_activity", json!({"project": "OPS"})).await.0);
    assert!(tool(t, &web_only, "list_activity", json!({"task": "OPS-1"})).await.0);
    tool(t, &token, "delete_task", json!({"task": "WEBS-1"})).await;
    tool(t, &token, "delete_task", json!({"task": "WEBS-2"})).await;
    let (_, act) = tool(t, &web_only, "list_activity", json!({"since": "7d"})).await;
    assert!(act["items"].as_array().unwrap().is_empty(), "{act}");
}

#[tokio::test]
async fn mcp_link_and_unlink_tasks() {
    let t = &TestApp::new(104);
    let (group, admin_id, admin, web) = t.workspace("mcplink").await;
    let ops = t.call("POST", "/api/projects", Some(&admin), Some(json!({"name":"Ops","description":"","color":"#3366ff","icon":"globe"}))).await.body["id"].as_i64().unwrap();
    for title in ["Design", "Build", "Test"] { t.task(&admin, web, title).await; }
    t.task(&admin, ops, "Deploy").await;
    let (_, token) = make_token(t, &admin, full()).await;
    let mut rx = t.state.events.subscribe();

    let (err, out) = tool(t, &token, "link_tasks", json!({"task": "WEBS-1", "relation": "blocks", "other": "WEBS-2"})).await;
    assert!(!err, "{out}");
    assert_eq!(out, json!({"task": "WEBS-1", "relation": "blocks", "other": "WEBS-2"}));
    assert!(drain_events(&mut rx).iter().any(|(_, v)| v["type"] == "relation_changed" && v["actor_id"] == admin_id));
    let (_, got) = tool(t, &token, "get_task", json!({"task": "WEBS-2"})).await;
    assert_eq!(got["relations"], json!([{"relation": "blocked by", "task": "WEBS-1", "title": "Design"}]));
    let events: i64 = t.exec(|db| db.query_row("SELECT COUNT(*) FROM task_updates WHERE content LIKE '%blocking WEBS-2' OR content LIKE '%blocked by WEBS-1'", [], |r| r.get(0)).unwrap());
    assert_eq!(events, 2, "activity on both tasks");

    // blocked_by is stored the other way round; loose spellings work; cross-project links are fine.
    let (err, out) = tool(t, &token, "link_tasks", json!({"task": "WEBS-3", "relation": "blocked by", "other": "WEBS-2"})).await;
    assert!(!err, "{out}");
    assert_eq!(out["relation"], "blocked by");
    let (_, got) = tool(t, &token, "get_task", json!({"task": "WEBS-2"})).await;
    assert!(got["relations"].as_array().unwrap().contains(&json!({"relation": "blocks", "task": "WEBS-3", "title": "Test"})), "{got}");
    assert!(!tool(t, &token, "link_tasks", json!({"task": "WEBS-1", "relation": "related", "other": "OPS-1"})).await.0);

    // One link per pair (either direction), no self links, known relations only.
    let (err, msg) = tool(t, &token, "link_tasks", json!({"task": "WEBS-2", "relation": "relates_to", "other": "WEBS-1"})).await;
    assert!(err && msg.as_str().unwrap().contains("already linked"), "{msg}");
    let (err, msg) = tool(t, &token, "link_tasks", json!({"task": "WEBS-1", "relation": "blocks", "other": "WEBS-1"})).await;
    assert!(err && msg.as_str().unwrap().contains("itself"), "{msg}");
    let (err, msg) = tool(t, &token, "link_tasks", json!({"task": "WEBS-1", "relation": "parent_of", "other": "WEBS-3"})).await;
    assert!(err && msg.as_str().unwrap().contains("blocks, blocked_by"), "{msg}");
    assert!(tool(t, &token, "link_tasks", json!({"task": "WEBS-1", "relation": "blocks", "other": "WEBS-99"})).await.0);

    // Unlink from either side; reports what it was from `task`'s point of view.
    let (err, out) = tool(t, &token, "unlink_tasks", json!({"task": "WEBS-2", "other": "WEBS-1"})).await;
    assert!(!err, "{out}");
    assert_eq!(out["unlinked"], json!({"task": "WEBS-2", "relation": "blocked by", "other": "WEBS-1"}), "same words as get_task");
    let (err, msg) = tool(t, &token, "unlink_tasks", json!({"task": "WEBS-2", "other": "WEBS-1"})).await;
    assert!(err && msg.as_str().unwrap().contains("not linked"), "{msg}");
    let left: i64 = t.exec(|db| db.query_row("SELECT COUNT(*) FROM task_relations", [], |r| r.get(0)).unwrap());
    assert_eq!(left, 2);

    // Read-only tokens don't get the tools; a token limited to WEBS can't reach OPS tasks.
    let (_, ro) = make_token(t, &admin, scopes(json!("all"), "read", json!("none"), "read")).await;
    let names = tool_names(t, &ro).await;
    assert!(!names.contains(&"link_tasks".to_string()) && !names.contains(&"unlink_tasks".to_string()));
    assert!(tool(t, &ro, "link_tasks", json!({"task": "WEBS-1", "relation": "blocks", "other": "WEBS-3"})).await.0);
    assert!(tool(t, &ro, "unlink_tasks", json!({"task": "WEBS-1", "other": "OPS-1"})).await.0);
    let (_, web_only) = make_token(t, &admin, scopes(json!([web]), "write", json!("none"), "read")).await;
    let (err, msg) = tool(t, &web_only, "link_tasks", json!({"task": "WEBS-1", "relation": "blocks", "other": "OPS-1"})).await;
    assert!(err && msg.as_str().unwrap().contains("not found"), "{msg}");
    assert!(tool(t, &web_only, "unlink_tasks", json!({"task": "WEBS-1", "other": "OPS-1"})).await.0);

    // A viewer's write token is still limited by the viewer's rights.
    let vic = t.member("Vic", "vic@link.example", None);
    t.join(group, vic, "Member");
    t.grant(web, vic, "viewer");
    let (_, vtok) = make_token(t, &t.session(vic, Some(group)), full()).await;
    let (err, msg) = tool(t, &vtok, "link_tasks", json!({"task": "WEBS-1", "relation": "blocks", "other": "WEBS-3"})).await;
    assert!(err && msg.as_str().unwrap().contains("view-only"), "{msg}");
    let (err, msg) = tool(t, &vtok, "unlink_tasks", json!({"task": "WEBS-3", "other": "WEBS-2"})).await;
    assert!(err && msg.as_str().unwrap().contains("view-only"), "{msg}");
    assert_eq!(t.exec(|db| db.query_row("SELECT COUNT(*) FROM task_relations", [], |r| r.get::<_, i64>(0)).unwrap()), 2);
}

#[tokio::test]
async fn mcp_cycles_follow_the_project_switch() {
    let t = &TestApp::new(105);
    let (_, _, admin, web) = t.workspace("mcpcyc").await;
    let (_, token) = make_token(t, &admin, full()).await;
    let date = |offset: i64| t.exec(|db| db.query_row("SELECT date('now', ?)", [format!("{offset} days")], |r| r.get::<_, String>(0)).unwrap());
    let schema_has_cycle = |tools: &Value, name: &str| tools.as_array().unwrap().iter().find(|t| t["name"] == name).unwrap()["inputSchema"]["properties"].get("cycle").is_some();

    // Off (the default): no cycle tools, no `cycle` argument, refused if sent anyway.
    let names = tool_names(t, &token).await;
    assert!(!names.contains(&"list_cycles".to_string()) && !names.contains(&"create_cycle".to_string()), "{names:?}");
    let listed = rpc(t, &token, "tools/list", json!({})).await.body["result"]["tools"].clone();
    assert!(!schema_has_cycle(&listed, "create_task") && !schema_has_cycle(&listed, "update_task"));
    let (err, msg) = tool(t, &token, "list_cycles", json!({"project": "WEBS"})).await;
    assert!(err && msg.as_str().unwrap().contains("turned off"), "{msg}");
    let (err, msg) = tool(t, &token, "create_task", json!({"project": "WEBS", "title": "x", "cycle": "current"})).await;
    assert!(err && msg.as_str().unwrap().contains("turned off"), "{msg}");
    assert_eq!(t.exec(|db| db.query_row("SELECT COUNT(*) FROM tasks", [], |r| r.get::<_, i64>(0)).unwrap()), 0);

    // On.
    assert_eq!(t.call("PUT", &format!("/api/projects/{web}/cycles-enabled"), Some(&admin), Some(json!({"enabled": true}))).await.status, StatusCode::OK);
    let (_, projects) = tool(t, &token, "list_projects", json!({})).await;
    assert_eq!(projects["projects"][0]["cycles"], json!(true), "{projects}");
    let names = tool_names(t, &token).await;
    assert!(names.contains(&"list_cycles".to_string()) && names.contains(&"create_cycle".to_string()));
    let listed = rpc(t, &token, "tools/list", json!({})).await.body["result"]["tools"].clone();
    assert!(schema_has_cycle(&listed, "create_task") && schema_has_cycle(&listed, "update_task"));
    let (err, s1) = tool(t, &token, "create_cycle", json!({"project": "WEBS", "name": "Sprint 1", "start_date": date(-2), "end_date": date(5)})).await;
    assert!(!err, "{s1}");
    let (_, s2) = tool(t, &token, "create_cycle", json!({"project": "WEBS", "name": "Sprint 2", "start_date": date(6), "end_date": date(12)})).await;
    let (err, msg) = tool(t, &token, "create_cycle", json!({"project": "WEBS", "name": "Backwards", "start_date": date(5), "end_date": date(1)})).await;
    assert!(err && msg.as_str().unwrap().contains("end on or after"), "{msg}");
    assert!(tool(t, &token, "create_cycle", json!({"project": "WEBS", "name": "No dates"})).await.0);

    let (err, task) = tool(t, &token, "create_task", json!({"project": "WEBS", "title": "Login", "cycle": "current"})).await;
    assert!(!err, "{task}");
    assert_eq!(task["cycle"], "Sprint 1");
    let (_, moved) = tool(t, &token, "update_task", json!({"task": "WEBS-1", "cycle": "next"})).await;
    assert_eq!(moved["cycle"], "Sprint 2");
    let (_, by_id) = tool(t, &token, "update_task", json!({"task": "WEBS-1", "cycle": s1["id"]})).await;
    assert_eq!(by_id["cycle"], "Sprint 1");
    let (err, msg) = tool(t, &token, "update_task", json!({"task": "WEBS-1", "cycle": "Sprint 9"})).await;
    assert!(err && msg.as_str().unwrap().contains("Sprint 1") && msg.as_str().unwrap().contains("Sprint 2"), "{msg}");
    tool(t, &token, "create_task", json!({"project": "WEBS", "title": "Done thing", "cycle": "sprint 1", "state": "Done"})).await;

    let (err, cycles) = tool(t, &token, "list_cycles", json!({"project": "WEBS"})).await;
    assert!(!err, "{cycles}");
    let list = cycles["cycles"].as_array().unwrap();
    assert_eq!((list[0]["name"].as_str(), list[0]["status"].as_str(), list[0]["open_tasks"].as_i64(), list[0]["closed_tasks"].as_i64()), (Some("Sprint 1"), Some("current"), Some(1), Some(1)));
    assert_eq!((list[1]["status"].as_str(), list[1]["open_tasks"].as_i64()), (Some("upcoming"), Some(0)));
    assert!(list[0].get("points").is_none(), "no estimates in this project");
    assert!(tool(t, &token, "list_cycles", json!({"project": "NOPE"})).await.0);
    // Points: closed = done + cancelled, like the app's cycle progress.
    t.exec(|db| db.execute("UPDATE projects SET estimate_scale='points' WHERE id=?", [web]).unwrap());
    tool(t, &token, "update_task", json!({"task": "WEBS-1", "estimate": 3})).await;
    tool(t, &token, "update_task", json!({"task": "WEBS-2", "estimate": 2})).await;
    tool(t, &token, "create_task", json!({"project": "WEBS", "title": "Dropped", "cycle": "current", "state": "Cancelled", "estimate": 5})).await;
    let (_, cycles) = tool(t, &token, "list_cycles", json!({"project": "WEBS"})).await;
    assert_eq!((cycles["cycles"][0]["points"].as_i64(), cycles["cycles"][0]["points_done"].as_i64()), (Some(10), Some(7)), "{cycles}");
    let (_, plain) = tool(t, &token, "create_task", json!({"project": "WEBS", "title": "No sprint", "cycle": "none"})).await;
    assert!(plain.get("cycle").is_none(), "{plain}");

    // Clearing; completed cycles take no tasks and are listed on request only.
    let (_, cleared) = tool(t, &token, "update_task", json!({"task": "WEBS-1", "cycle": null})).await;
    assert!(cleared.get("cycle").is_none(), "{cleared}");
    let s2_id = s2["id"].as_i64().unwrap();
    assert_eq!(t.call("POST", &format!("/api/cycles/{s2_id}/complete"), Some(&admin), Some(json!({}))).await.status, StatusCode::OK);
    let (err, msg) = tool(t, &token, "update_task", json!({"task": "WEBS-1", "cycle": "Sprint 2"})).await;
    assert!(err && msg.as_str().unwrap().contains("No open cycle"), "{msg}");
    let (_, cycles) = tool(t, &token, "list_cycles", json!({"project": "WEBS"})).await;
    assert_eq!(cycles["cycles"].as_array().unwrap().len(), 1);
    let (_, cycles) = tool(t, &token, "list_cycles", json!({"project": "WEBS", "include_completed": true})).await;
    assert_eq!(cycles["cycles"][1]["status"], "completed");

    // Read-only tokens may list but not create.
    let (_, ro) = make_token(t, &admin, scopes(json!([web]), "read", json!("none"), "read")).await;
    let names = tool_names(t, &ro).await;
    assert!(names.contains(&"list_cycles".to_string()) && !names.contains(&"create_cycle".to_string()));
    let (err, msg) = tool(t, &ro, "create_cycle", json!({"project": "WEBS", "name": "x", "start_date": date(0), "end_date": date(1)})).await;
    assert!(err && msg.as_str().unwrap().contains("read-only"), "{msg}");

    // Off again: tasks keep their cycle in the database, but MCP neither shows nor takes it.
    tool(t, &token, "update_task", json!({"task": "WEBS-1", "cycle": "current"})).await;
    // A second project without Cycles refuses them while WEBS still takes them.
    let other = t.call("POST", "/api/projects", Some(&admin), Some(json!({"name":"Ops","description":"","color":"#ff6600","icon":"globe","identifier":"OPSX"}))).await.body["id"].as_i64().unwrap();
    let (_, okey) = make_token(t, &admin, full()).await;
    let ops = t.exec(|db| db.query_row("SELECT identifier FROM projects WHERE id=?", [other], |r| r.get::<_, String>(0)).unwrap());
    let (err, msg) = tool(t, &okey, "list_cycles", json!({"project": ops})).await;
    assert!(err && msg.as_str().unwrap().contains("turned off for"), "{msg}");
    let (err, msg) = tool(t, &okey, "create_task", json!({"project": ops, "title": "x", "cycle": "none"})).await;
    assert!(err && msg.as_str().unwrap().contains("turned off for"), "{msg}");
    // A token that only sees projects without Cycles doesn't get the cycle tools listed.
    let (_, scoped) = make_token(t, &admin, scopes(json!([other]), "write", json!("none"), "read")).await;
    let names = tool_names(t, &scoped).await;
    assert!(!names.contains(&"list_cycles".to_string()) && !names.contains(&"create_cycle".to_string()), "{names:?}");
    // Estimates off: stored values are kept but not shown.
    t.exec(|db| db.execute("UPDATE projects SET estimate_scale='off' WHERE id=?", [web]).unwrap());
    let (_, got) = tool(t, &token, "get_task", json!({"task": "WEBS-1"})).await;
    assert!(got.get("estimate").is_none(), "{got}");
    assert!(t.exec(|db| db.query_row("SELECT estimate IS NOT NULL FROM tasks WHERE seq=1", [], |r| r.get::<_, bool>(0)).unwrap()));
    assert_eq!(t.call("PUT", &format!("/api/projects/{web}/cycles-enabled"), Some(&admin), Some(json!({"enabled": false}))).await.status, StatusCode::OK);
    let (_, got) = tool(t, &token, "get_task", json!({"task": "WEBS-1"})).await;
    assert!(got.get("cycle").is_none(), "{got}");
    let (_, board) = tool(t, &token, "get_board", json!({"project": "WEBS", "include_closed": true})).await;
    let (_, listed) = tool(t, &token, "list_tasks", json!({"include_closed": true})).await;
    let (_, act) = tool(t, &token, "list_activity", json!({})).await;
    for out in [&board, &listed, &act] { assert!(!out.to_string().contains("Sprint"), "cycle data while Cycles are off: {out}"); }
    let (err, msg) = tool(t, &token, "update_task", json!({"task": "WEBS-1", "cycle": null})).await;
    assert!(err && msg.as_str().unwrap().contains("turned off"), "{msg}");
    assert!(tool(t, &token, "create_cycle", json!({"project": "WEBS", "name": "x", "start_date": date(0), "end_date": date(1)})).await.0);
    assert!(t.exec(|db| db.query_row("SELECT cycle_id IS NOT NULL FROM tasks WHERE seq=1", [], |r| r.get::<_, bool>(0)).unwrap()));
}

#[tokio::test]
async fn mcp_note_comments() {
    let t = &TestApp::new(106);
    let (group, admin_id, admin, web) = t.workspace("mcpnc").await;
    let mia_id = t.member("Mia", "mia@nc.example", None);
    t.join(group, mia_id, "Member");
    let mia = t.session(mia_id, Some(group));
    let shared = t.call("POST", "/api/notes", Some(&admin), Some(json!({"title":"Plan","visibility":"workspace"}))).await.body["id"].as_i64().unwrap();
    let private = t.call("POST", "/api/notes", Some(&admin), Some(json!({"title":"Diary","visibility":"private"}))).await.body["id"].as_i64().unwrap();
    let (_, token) = make_token(t, &mia, full()).await;
    let mut rx = t.state.events.subscribe();

    let (err, c) = tool(t, &token, "add_note_comment", json!({"note": shared, "text": "  Should we ship Friday?  ", "quote": "ship\non Friday"})).await;
    assert!(!err, "{c}");
    let cid = c["id"].as_i64().unwrap();
    assert!(drain_events(&mut rx).iter().any(|(_, v)| v["type"] == "note_comment" && v["comment"]["id"] == cid && v["actor_id"] == mia_id));
    let (_, note) = tool(t, &token, "get_note", json!({"note": shared})).await;
    assert_eq!(note["comments"], json!([{"id": cid, "author": "Mia", "quote": "ship on Friday", "text": "Should we ship Friday?", "resolved": false, "created_at": note["comments"][0]["created_at"]}]));
    let (_, plain) = tool(t, &token, "add_note_comment", json!({"note": shared, "text": "No quote"})).await;
    let (_, note) = tool(t, &token, "get_note", json!({"note": shared})).await;
    assert!(note["comments"][1].get("quote").is_none(), "{note}");

    // Resolve / reopen: the comment's author, or anyone who can edit the note (the app's rule).
    let (err, out) = tool(t, &token, "resolve_note_comment", json!({"comment": cid})).await;
    assert!(!err, "{out}");
    assert_eq!(out, json!({"id": cid, "note": shared, "resolved": true}));
    let (_, out) = tool(t, &token, "resolve_note_comment", json!({"comment": cid, "resolved": false})).await;
    assert_eq!(out["resolved"], false);
    let (_, admin_tok) = make_token(t, &admin, full()).await;
    assert!(!tool(t, &admin_tok, "resolve_note_comment", json!({"comment": plain["id"]})).await.0);
    let (_, own) = tool(t, &admin_tok, "add_note_comment", json!({"note": shared, "text": "Mine"})).await;
    assert!(!tool(t, &token, "resolve_note_comment", json!({"comment": own["id"]})).await.0, "workspace notes are editable by members");
    // A project note Mia only views: she comments, but can't resolve someone else's comment.
    t.grant(web, mia_id, "viewer");
    let (_, pnote) = tool(t, &admin_tok, "create_note", json!({"title": "Specs", "project": "WEBS"})).await;
    let (_, theirs) = tool(t, &admin_tok, "add_note_comment", json!({"note": pnote["id"], "text": "Admin's"})).await;
    assert!(!tool(t, &token, "add_note_comment", json!({"note": pnote["id"], "text": "Viewer's"})).await.0, "viewers comment");
    let (err, msg) = tool(t, &token, "resolve_note_comment", json!({"comment": theirs["id"]})).await;
    assert!(err && msg.as_str().unwrap().contains("Only people who can edit"), "{msg}");
    assert!(tool(t, &token, "resolve_note_comment", json!({"comment": cid, "resolved": "yes"})).await.0);

    // Invisible notes and their comments look missing; bad input is refused.
    let (err, msg) = tool(t, &token, "add_note_comment", json!({"note": private, "text": "peek"})).await;
    assert!(err && msg.as_str().unwrap().contains("not found"), "{msg}");
    let (_, secret) = tool(t, &admin_tok, "add_note_comment", json!({"note": private, "text": "secret"})).await;
    let (err, msg) = tool(t, &token, "resolve_note_comment", json!({"comment": secret["id"]})).await;
    assert!(err && msg.as_str().unwrap().contains("not found"), "{msg}");
    let (err, msg) = tool(t, &token, "resolve_note_comment", json!({"comment": 999_999})).await;
    assert!(err && msg.as_str().unwrap().contains("not found"), "{msg}");
    assert!(tool(t, &token, "add_note_comment", json!({"note": shared, "text": "   "})).await.0);
    assert!(tool(t, &token, "add_note_comment", json!({"note": shared, "text": "y".repeat(5001)})).await.0);
    assert!(tool(t, &token, "add_note_comment", json!({"note": shared})).await.0);

    // Token scopes: read-only notes → no comment tools; specific notes → others look missing.
    let (_, ro) = make_token(t, &mia, scopes(json!("all"), "write", json!("all"), "read")).await;
    let names = tool_names(t, &ro).await;
    assert!(!names.contains(&"add_note_comment".to_string()) && !names.contains(&"resolve_note_comment".to_string()));
    let (err, msg) = tool(t, &ro, "add_note_comment", json!({"note": shared, "text": "x"})).await;
    assert!(err && msg.as_str().unwrap().contains("read-only for notes"), "{msg}");
    let other = t.call("POST", "/api/notes", Some(&admin), Some(json!({"title":"Other","visibility":"workspace"}))).await.body["id"].as_i64().unwrap();
    let (_, picked) = make_token(t, &mia, scopes(json!("all"), "read", json!([other]), "write")).await;
    assert!(tool(t, &picked, "add_note_comment", json!({"note": shared, "text": "x"})).await.0);
    assert!(tool(t, &picked, "resolve_note_comment", json!({"comment": cid})).await.0);
    assert!(!tool(t, &picked, "add_note_comment", json!({"note": other, "text": "fine"})).await.0);
    let count: i64 = t.exec(|db| db.query_row("SELECT COUNT(*) FROM note_comments WHERE author_id=?", [admin_id], |r| r.get(0)).unwrap());
    assert_eq!(count, 3);
}

/// The REST inbox runs on the functions the MCP tools share (inbox::list_as / update_as).
#[tokio::test]
async fn inbox_rest_endpoints_on_the_shared_functions() {
    let t = &TestApp::new(107);
    let (group, _, admin, web) = t.workspace("restinbox").await;
    let hidden = t.call("POST", "/api/projects", Some(&admin), Some(json!({"name":"Hidden","description":"","color":"#3366ff","icon":"globe"}))).await.body["id"].as_i64().unwrap();
    let bob_id = t.member("Bob", "bob@restinbox.example", None);
    t.join(group, bob_id, "Member");
    t.grant(web, bob_id, "editor");
    let bob = t.session(bob_id, Some(group));
    let a = t.task(&admin, web, "A").await["id"].as_i64().unwrap();
    let b = t.task(&admin, web, "B").await["id"].as_i64().unwrap();
    for id in [a, b] { t.call("PATCH", &format!("/api/tasks/{id}"), Some(&admin), Some(json!({"assignee_id": bob_id}))).await; }
    // 350 newer notifications on a project Bob can't see must not push his visible ones past the 300 limit.
    let secret = t.task(&admin, hidden, "Secret").await["id"].as_i64().unwrap();
    t.exec(|db| for _ in 0..350 {
        db.execute("INSERT INTO notifications(member_id,group_id,task_id,project_id,kind,created_at) VALUES(?,?,?,?,'assigned',datetime('now','+1 hour'))", params![bob_id, group, secret, hidden]).unwrap();
    });
    let inbox = t.call("GET", "/api/inbox", Some(&bob), None).await;
    assert_eq!(inbox.status, StatusCode::OK);
    let ids: Vec<i64> = inbox.body["notifications"].as_array().unwrap().iter().map(|n| n["id"].as_i64().unwrap()).collect();
    assert_eq!((ids.len(), inbox.body["unread"].as_i64()), (2, Some(2)), "{}", inbox.body);
    assert!(inbox.body["notifications"].as_array().unwrap().iter().all(|n| n["task"]["project_id"] == web));
    let count = |c: &str| { let c = c.to_string(); async move { t.call("GET", "/api/inbox/count", Some(&c), None).await.body["unread"].as_i64().unwrap() } };

    // read / unread / archive / unarchive by id, as before.
    let res = t.call("POST", "/api/inbox/read", Some(&bob), Some(json!({"ids": [ids[0]]}))).await;
    assert_eq!((res.status, res.body["unread"].as_i64()), (StatusCode::OK, Some(1)));
    assert_eq!(t.call("POST", "/api/inbox/read", Some(&bob), Some(json!({"ids": [ids[0]], "unread": true}))).await.body["unread"], 2);
    assert_eq!(t.call("POST", "/api/inbox/archive", Some(&bob), Some(json!({"ids": [ids[1]]}))).await.body["unread"], 1);
    let filtered = |q: &'static str| { let bob = bob.clone(); async move { t.call("GET", &format!("/api/inbox?{q}"), Some(&bob), None).await.body["notifications"].as_array().unwrap().len() } };
    assert_eq!((filtered("archived=0").await, filtered("archived=1").await, filtered("archived=all").await, filtered("filter=unread").await), (1, 1, 2, 1));
    assert_eq!(t.call("GET", "/api/inbox?filter=bogus", Some(&bob), None).await.status, StatusCode::BAD_REQUEST);
    assert_eq!(t.call("GET", "/api/inbox?archived=maybe", Some(&bob), None).await.status, StatusCode::BAD_REQUEST);
    let archived_read: bool = t.exec(|db| db.query_row("SELECT read_at IS NOT NULL FROM notifications WHERE id=?", [ids[1]], |r| r.get(0)).unwrap());
    assert!(archived_read, "archiving marks read");
    assert_eq!(t.call("POST", "/api/inbox/unarchive", Some(&bob), Some(json!({"ids": [ids[1]]}))).await.status, StatusCode::OK);
    assert_eq!(filtered("archived=0").await, 2);
    assert_eq!(t.call("POST", "/api/inbox/archive", Some(&bob), Some(json!({"all": true}))).await.status, StatusCode::BAD_REQUEST);
    assert_eq!(t.call("POST", "/api/inbox/read", Some(&bob), Some(json!({"ids": (0..501).collect::<Vec<i64>>()}))).await.status, StatusCode::BAD_REQUEST);

    // read {all} marks everything of the member in this workspace; the count stays over visible projects.
    assert_eq!(t.call("POST", "/api/inbox/read", Some(&bob), Some(json!({"all": true}))).await.body["unread"], 0);
    assert_eq!(count(&bob).await, 0);
    let unread_hidden: i64 = t.exec(|db| db.query_row("SELECT COUNT(*) FROM notifications WHERE member_id=? AND read_at IS NULL", [bob_id], |r| r.get(0)).unwrap());
    assert_eq!(unread_hidden, 0, "like before: `all` is not limited to visible projects");
}

#[tokio::test]
async fn mcp_note_comment_replies_and_inbox() {
    let t = &TestApp::new(188);
    let (group, admin_id, admin, _) = t.workspace("mcpncinbox").await;
    let mia_id = t.member("Mia", "mia@ncinbox.example", None);
    t.join(group, mia_id, "Member");
    let mia = t.session(mia_id, Some(group));
    let shared = t.call("POST", "/api/notes", Some(&admin), Some(json!({"title":"Plan","visibility":"workspace"}))).await.body["id"].as_i64().unwrap();
    let other = t.call("POST", "/api/notes", Some(&admin), Some(json!({"title":"Other","visibility":"workspace"}))).await.body["id"].as_i64().unwrap();
    let top = t.call("POST", &format!("/api/notes/{shared}/comments"), Some(&mia), Some(json!({"body":"Ship Friday?"}))).await.body["id"].as_i64().unwrap();
    let (_, admin_tok) = make_token(t, &admin, full()).await;

    // reply_to: threads the comment; the thread's author gets a note inbox row.
    let (err, out) = tool(t, &admin_tok, "add_note_comment", json!({"note": shared, "text": "Yes", "reply_to": top})).await;
    assert!(!err, "{out}");
    assert_eq!(out["reply_to"].as_i64(), Some(top));
    let (err, msg) = tool(t, &admin_tok, "add_note_comment", json!({"note": other, "text": "x", "reply_to": top})).await;
    assert!(err && msg.as_str().unwrap().contains("not found"), "{msg}");
    assert!(tool(t, &admin_tok, "add_note_comment", json!({"note": shared, "text": "x", "reply_to": "abc"})).await.0);
    let (_, note) = tool(t, &admin_tok, "get_note", json!({"note": shared})).await;
    assert_eq!(note["comments"][1]["reply_to"].as_i64(), Some(top));

    let (_, mia_tok) = make_token(t, &mia, full()).await;
    let (err, inbox) = tool(t, &mia_tok, "list_inbox", json!({})).await;
    assert!(!err, "{inbox}");
    let row = &inbox["notifications"][0];
    assert_eq!((row["kind"].as_str(), row["source"].as_str(), row["note"].as_i64(), row["title"].as_str(), row.get("task")), (Some("commented"), Some("note_reply"), Some(shared), Some("Plan"), None));
    assert_eq!((row["from"].as_str(), inbox["unread"].as_i64()), (Some("Admin"), Some(1)));
    // A token scoped to other notes neither sees nor changes it (and doesn't count it).
    let (_, narrow) = make_token(t, &mia, scopes(json!("all"), "write", json!([other]), "write")).await;
    let (_, scoped) = tool(t, &narrow, "list_inbox", json!({})).await;
    assert_eq!((scoped["notifications"].as_array().unwrap().len(), scoped["unread"].as_i64()), (0, Some(0)));
    let (_, out) = tool(t, &narrow, "mark_read", json!({"ids": [row["id"]]})).await;
    assert_eq!(out["matched"].as_i64(), Some(0));
    let (_, out) = tool(t, &mia_tok, "mark_read", json!({"ids": [row["id"]]})).await;
    assert_eq!((out["matched"].as_i64(), out["unread"].as_i64()), (Some(1), Some(0)));
    let _ = admin_id;
}

#[tokio::test]
async fn mcp_reads_and_writes_duration_properties() {
    let t = &TestApp::new(69);
    let (_, _, admin, project) = t.workspace("mcpdur").await;
    let res = t.call("POST", &format!("/api/projects/{project}/fields"), Some(&admin), Some(json!({"name": "Effort", "kind": "duration"}))).await;
    assert_eq!(res.status, StatusCode::OK, "{:?}", res.body);
    let mut scopes = full();
    scopes["manage_properties"] = json!(true);
    let (_, token) = make_token(t, &admin, scopes).await;
    let key: String = t.exec(|db| db.query_row("SELECT identifier FROM projects WHERE id=?", [project], |r| r.get(0)).unwrap());
    let stored = || -> String { t.exec(|db| db.query_row("SELECT v.value FROM task_field_values v JOIN fields f ON f.id=v.field_id WHERE f.name='Effort'", [], |r| r.get(0)).unwrap()) };

    let (err, created) = tool(t, &token, "create_task", json!({"project": key, "title": "Timed", "properties": {"effort": "2h 30m"}})).await;
    assert!(!err, "{created}");
    assert_eq!(stored(), "150");
    let task = created["key"].as_str().unwrap().to_string();
    let (_, got) = tool(t, &token, "get_task", json!({"task": task})).await;
    assert_eq!(got["properties"]["Effort"], "2h 30m", "{got}");

    for (value, minutes) in [(json!(45), "45"), (json!("200h"), "12000"), (json!("1.5 h"), "90"), (json!(30.0), "30"), (json!("90"), "90")] {
        let (err, out) = tool(t, &token, "update_task", json!({"task": task, "properties": {"Effort": value}})).await;
        assert!(!err, "{value}: {out}");
        assert_eq!(stored(), minutes, "{value}");
    }
    for value in [json!("soon"), json!(-5), json!(1.5), json!(true), json!("100001h"), json!(6_000_001)] {
        let (err, msg) = tool(t, &token, "update_task", json!({"task": task, "properties": {"Effort": value}})).await;
        assert!(err && msg.to_string().contains("duration"), "{value}: {msg}");
    }
    assert_eq!(stored(), "90");

    let (err, out) = tool(t, &token, "create_property", json!({"project": key, "name": "Spent", "kind": "duration"})).await;
    assert!(!err, "{out}");
}
