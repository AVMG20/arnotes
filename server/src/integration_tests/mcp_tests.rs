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
