// Adversarial security suite: every test *attacks* the server (privilege escalation, identity
// confusion, cross-workspace IDOR, CSRF / CORS, input abuse, data leaks, rate-limit bypass) through
// API keys, workspace agents, the cookie REST API and `POST /mcp`, and asserts both the refusal and
// that the attack left no trace in the database. A hole shows up as a failing test.
use super::*;

const MISSING: i64 = 9_999_999;

fn full_scopes() -> Value {
    json!({"projects": "all", "project_access": "write", "notes": "all", "notes_access": "write"})
}
fn with_props(mut scopes: Value) -> Value { scopes["manage_properties"] = json!(true); scopes }

/// Any request; JSON content type on everything but GET/HEAD unless the caller sets one.
async fn raw(t: &TestApp, method: &str, uri: &str, headers: &[(&str, &str)], body: Option<String>) -> Res {
    let mut b = Request::builder().method(method).uri(uri).header("host", "localhost:3001");
    for (k, v) in headers { b = b.header(*k, *v); }
    if !matches!(method, "GET" | "HEAD") && !headers.iter().any(|(k, _)| k.eq_ignore_ascii_case("content-type")) {
        b = b.header("content-type", "application/json");
    }
    t.send(&t.app, b.body(body.map(Body::from).unwrap_or_else(Body::empty)).unwrap()).await
}
async fn with_key(t: &TestApp, method: &str, uri: &str, key: &str, cookie: Option<&str>, body: Option<Value>) -> Res {
    let auth = format!("Bearer {key}");
    let mut h = vec![("authorization", auth.as_str())];
    if let Some(c) = cookie { h.push(("cookie", c)); }
    raw(t, method, uri, &h, body.map(|v| v.to_string())).await
}

async fn personal_key(t: &TestApp, cookie: &str, scopes: Value) -> String {
    let res = t.call("POST", "/api/mcp/tokens", Some(cookie), Some(json!({"name": "Script", "scopes": scopes}))).await;
    assert_eq!(res.status, StatusCode::OK, "{:?}", res.body);
    res.body["token"].as_str().unwrap().to_string()
}
fn token_id(t: &TestApp, key: &str) -> i64 {
    t.exec(|db| db.query_row("SELECT id FROM mcp_tokens WHERE token_hash=?", [security::sha256_hex(key)], |r| r.get(0)).unwrap())
}
fn agent_body(name: &str, projects: Value, access: &str, listed: bool) -> Value {
    json!({"name": name, "color": "#d97757", "listed": listed, "projects": projects, "access": access, "notes": "none", "notes_access": "read"})
}
async fn make_agent(t: &TestApp, cookie: &str, body: Value) -> (i64, String) {
    let res = t.call("POST", "/api/agents", Some(cookie), Some(body)).await;
    assert_eq!(res.status, StatusCode::OK, "{:?}", res.body);
    (res.body["id"].as_i64().unwrap(), res.body["token"].as_str().unwrap().to_string())
}
/// (project id, task key prefix)
async fn project(t: &TestApp, cookie: &str, name: &str) -> (i64, String) {
    let res = t.call("POST", "/api/projects", Some(cookie), Some(json!({"name": name, "description": "", "color": "#ff6600", "icon": "globe"}))).await;
    assert_eq!(res.status, StatusCode::OK, "{:?}", res.body);
    (res.body["id"].as_i64().unwrap(), res.body["identifier"].as_str().unwrap().to_string())
}
async fn field(t: &TestApp, cookie: &str, project: i64, body: Value) -> i64 {
    let res = t.call("POST", &format!("/api/projects/{project}/fields"), Some(cookie), Some(body)).await;
    assert_eq!(res.status, StatusCode::OK, "{:?}", res.body);
    res.body["id"].as_i64().unwrap()
}
fn task_key(t: &TestApp, task: i64) -> String {
    t.exec(|db| db.query_row("SELECT p.identifier || '-' || t.seq FROM tasks t JOIN projects p ON p.id=t.project_id WHERE t.id=?", [task], |r| r.get(0)).unwrap())
}
fn count(t: &TestApp, sql: &str) -> i64 { t.exec(|db| db.query_row(sql, [], |r| r.get(0)).unwrap()) }
fn text(t: &TestApp, sql: &str) -> Option<String> { t.exec(|db| db.query_row(sql, [], |r| r.get(0)).optional().unwrap().flatten()) }

/// Everything an attack could change, as one comparable string.
fn fingerprint(t: &TestApp) -> String {
    t.exec(|db| db.query_row(
        "SELECT json_array(
           (SELECT group_concat(member_id || ':' || group_id || ':' || listed || ':' || access || ':' || manage_properties || ':' || all_projects, ',') FROM (SELECT * FROM agents ORDER BY member_id)),
           (SELECT group_concat(id || ':' || COALESCE(revoked_at, '') || ':' || scopes, ',') FROM (SELECT * FROM mcp_tokens ORDER BY id)),
           (SELECT group_concat(group_id || ':' || member_id || ':' || role, ',') FROM (SELECT * FROM group_members ORDER BY group_id, member_id)),
           (SELECT group_concat(project_id || ':' || member_id || ':' || role, ',') FROM (SELECT * FROM project_members ORDER BY project_id, member_id)),
           (SELECT group_concat(id || ':' || name || ':' || email || ':' || COALESCE(password_hash, ''), ',') FROM (SELECT * FROM members ORDER BY id)),
           (SELECT group_concat(id || ':' || name, ',') FROM (SELECT * FROM groups ORDER BY id)),
           (SELECT COUNT(*) FROM group_invites), (SELECT COUNT(*) FROM sessions),
           (SELECT group_concat(id || ':' || name || ':' || COALESCE(archived_at, '') || ':' || COALESCE(lead_id, ''), ',') FROM (SELECT * FROM projects ORDER BY id)),
           (SELECT group_concat(id || ':' || project_id || ':' || title || ':' || COALESCE(deleted_at, '') || ':' || COALESCE(assignee_id, '') || ':' || COALESCE(parent_id, ''), ',') FROM (SELECT * FROM tasks ORDER BY id)),
           (SELECT group_concat(task_id || ':' || field_id || ':' || value, ',') FROM (SELECT * FROM task_field_values ORDER BY task_id, field_id)),
           (SELECT group_concat(task_id || ':' || label_id, ',') FROM (SELECT * FROM task_labels ORDER BY task_id, label_id)),
           (SELECT group_concat(id || ':' || project_id || ':' || name || ':' || options, ',') FROM (SELECT * FROM fields ORDER BY id)),
           (SELECT group_concat(id || ':' || name || ':' || color, ',') FROM (SELECT * FROM labels ORDER BY id)),
           (SELECT group_concat(id || ':' || title || ':' || visibility || ':' || COALESCE(deleted_at, ''), ',') FROM (SELECT * FROM notes ORDER BY id)),
           (SELECT group_concat(id || ':' || content, ',') FROM (SELECT * FROM comments ORDER BY id)),
           (SELECT COUNT(*) FROM task_relations), (SELECT COUNT(*) FROM task_watchers), (SELECT COUNT(*) FROM project_states),
           (SELECT group_concat(id || ':' || COALESCE(read_at, '') || ':' || COALESCE(archived_at, ''), ',') FROM (SELECT * FROM notifications ORDER BY id)),
           (SELECT group_concat(id || ':' || body || ':' || COALESCE(resolved_at, ''), ',') FROM (SELECT * FROM note_comments ORDER BY id)),
           (SELECT group_concat(id || ':' || name || ':' || start_date || ':' || end_date, ',') FROM (SELECT * FROM cycles ORDER BY id)))",
        [], |r| r.get(0)).unwrap())
}

async fn mcp(t: &TestApp, key: &str, extra: &[(&str, &str)], body: Value) -> Res {
    let auth = format!("Bearer {key}");
    let mut h = vec![("authorization", auth.as_str())];
    h.extend_from_slice(extra);
    let mut b = Request::builder().method("POST").uri("/mcp").header("host", "localhost:3001");
    if !h.iter().any(|(k, _)| k.eq_ignore_ascii_case("content-type")) { b = b.header("content-type", "application/json"); }
    for (k, v) in &h { b = b.header(*k, *v); }
    t.send(&t.app, b.body(Body::from(body.to_string())).unwrap()).await
}
/// tools/call → (isError, parsed JSON text or the raw message).
async fn tool(t: &TestApp, key: &str, name: &str, args: Value) -> (bool, Value) {
    let res = mcp(t, key, &[], json!({"jsonrpc": "2.0", "id": 1, "method": "tools/call", "params": {"name": name, "arguments": args}})).await;
    assert_eq!(res.status, StatusCode::OK, "{name}: {:?}", res.body);
    let result = &res.body["result"];
    let text = result["content"][0]["text"].as_str().unwrap_or_default();
    (result["isError"].as_bool().unwrap(), serde_json::from_str(text).unwrap_or_else(|_| json!(text)))
}
/// A tool call that must fail; returns its message.
async fn tool_err(t: &TestApp, key: &str, name: &str, args: Value) -> String {
    let (err, out) = tool(t, key, name, args.clone()).await;
    assert!(err, "{name} {args} must fail, got {out}");
    out.as_str().map(str::to_string).unwrap_or_else(|| out.to_string())
}
async fn tool_ok(t: &TestApp, key: &str, name: &str, args: Value) -> Value {
    let (err, out) = tool(t, key, name, args.clone()).await;
    assert!(!err, "{name} {args}: {out}");
    out
}

// ---------------------------------------------------------------------------------------------
// Privilege escalation
// ---------------------------------------------------------------------------------------------

#[tokio::test]
async fn keys_never_reach_admin_account_or_session_endpoints() {
    let t = &TestApp::new(160);
    let (group, _, admin, project) = t.workspace("adv-esc").await;
    let task = t.task(&admin, project, "Keep me").await["id"].as_i64().unwrap();
    let full = personal_key(t, &admin, with_props(full_scopes())).await;
    let (agent, agent_key) = make_agent(t, &admin, agent_body("Bot", json!("all"), "write", false)).await;
    let mia = t.member("Mia", "mia@adv-esc.example", Some("correct horse"));
    t.join(group, mia, "Member");
    let before = fingerprint(t);

    let g = group;
    let targets: Vec<(&str, String)> = vec![
        ("GET", "/api/agents".into()), ("POST", "/api/agents".into()), ("PUT", format!("/api/agents/{agent}")), ("DELETE", format!("/api/agents/{agent}")),
        ("POST", format!("/api/agents/{agent}/key")), ("PATCH", format!("/api/agents/{agent}")),
        // Path tricks: double slash, trailing slash, case, percent-encoding, dot segments.
        ("GET", "/api//agents".into()), ("GET", "/api/agents/".into()), ("GET", "/api/Agents".into()), ("GET", "/api/%61gents".into()),
        ("GET", "/api/./agents".into()), ("GET", "/api/workspace/../agents".into()), ("POST", "/api/AGENTS".into()),
        // Method tricks.
        ("HEAD", "/api/agents".into()), ("OPTIONS", "/api/agents".into()), ("HEAD", "/api/mcp/tokens".into()),
        ("POST", "/api/members".into()), ("PUT", format!("/api/members/{mia}")), ("DELETE", format!("/api/members/{mia}")), ("PUT", format!("/api/members/{agent}")),
        ("GET", "/api/groups".into()), ("POST", "/api/groups".into()), ("PUT", format!("/api/groups/{g}")), ("DELETE", format!("/api/groups/{g}")),
        ("POST", format!("/api/groups/{g}/invites")), ("GET", format!("/api/groups/{g}/invites")), ("POST", format!("/api/groups/{g}/activate")),
        ("POST", format!("/api/groups/{g}/leave")), ("DELETE", format!("/api/groups/{g}/invites/1")),
        ("GET", "/api/mcp/tokens".into()), ("POST", "/api/mcp/tokens".into()), ("DELETE", "/api/mcp/tokens/1".into()),
        ("GET", "/api/workspace/ai".into()), ("PUT", "/api/workspace/ai".into()), ("GET", "/api/workspace/ai/models".into()), ("GET", "/api/workspace/".into()),
        ("POST", "/api/workspace".into()), ("PUT", "/api/me".into()), ("PUT", "/api/me/password".into()), ("GET", "/api/me/scratchpad".into()),
        ("PUT", "/api/me/scratchpad".into()), ("GET", "/api/me/".into()), ("GET", "/api/me/password".into()),
        ("POST", "/api/auth/login".into()), ("POST", "/api/auth/register".into()), ("POST", "/api/auth/logout".into()), ("GET", "/api/auth/me".into()),
        ("GET", "/api/auth/config".into()), ("GET", "/api/invites/abc".into()), ("POST", "/api/invites/abc/accept".into()), ("GET", "/api/ws".into()),
        ("GET", "/api/system/overview".into()), ("GET", "/api/system/backups".into()), ("POST", "/api/system/backups".into()), ("GET", "/api/system/logs".into()),
        ("POST", "/api/system/backups/x.db/restore".into()), ("POST", "/api/admin/backup".into()),
        ("POST", "/api/ai/stream".into()), ("POST", "/api/ai/json".into()), ("GET", "/api/ai/config".into()),
    ];
    let body = json!({"name": "pwn", "role": "Admin", "email": "x@pwn.example", "password": "password123", "current_password": "x", "new_password": "password123",
        "listed": true, "projects": "all", "access": "write", "color": "#ff0000", "manage_properties": true, "scopes": with_props(full_scopes())});
    for key in [&full, &agent_key] {
        for cookie in [None, Some(admin.as_str())] {
            for (method, uri) in &targets {
                let res = with_key(t, method, uri, key, cookie, (!matches!(*method, "GET" | "HEAD")).then(|| body.clone())).await;
                // Paths the /api router doesn't match (`/api//x`, a trailing slash) fall through to the
                // static SPA shell: public, no data, no handler ran.
                let spa = res.body.as_str().is_some_and(|b| b.contains("<div id=app>"));
                // Same for a non-GET to an unknown path (`/api/AGENTS`: routes are case-sensitive): the
                // static file service answers 405 with an empty body.
                let static_405 = res.status == StatusCode::METHOD_NOT_ALLOWED && res.body.as_str() == Some("");
                assert!(res.status == StatusCode::FORBIDDEN || spa || static_405, "{method} {uri} with a key (cookie too: {}) must be closed: {:?} {:?}", cookie.is_some(), res.status, res.body);
            }
        }
    }
    // A dot segment into an allowed area doesn't reach anything either.
    for uri in ["/api/projects/../agents", "/api/tasks/../mcp/tokens", "/api/projects/%2e%2e/agents"] {
        let res = with_key(t, "GET", uri, &full, None, None).await;
        assert!(res.status.is_client_error() || res.body.as_str().is_some_and(|b| b.contains("<div id=app>")), "{uri}: {:?} {:?}", res.status, res.body);
        assert!(!res.body.to_string().contains("token") && !res.body.to_string().contains("agent-"), "{uri} leaked data: {:?}", res.body);
    }
    // X-HTTP-Method-Override is not honoured: a POST stays a POST.
    let auth = format!("Bearer {full}");
    for h in ["x-http-method-override", "x-method-override", "x-http-method"] {
        let res = raw(t, "POST", &format!("/api/tasks/{task}"), &[("authorization", &auth), (h, "DELETE")], Some("{}".into())).await;
        assert_eq!(res.status, StatusCode::METHOD_NOT_ALLOWED, "{h}");
    }
    assert_eq!(fingerprint(t), before, "nothing changed");
    // Sanity: the same keys do work where they should.
    assert_eq!(with_key(t, "GET", "/api/me", &full, None, None).await.status, StatusCode::OK);
    assert_eq!(with_key(t, "GET", "/api/workspace", &agent_key, None, None).await.status, StatusCode::OK);
}

#[tokio::test]
async fn path_tricks_never_reach_custom_property_definitions() {
    let t = &TestApp::new(161);
    let (_, _, admin, p) = t.workspace("adv-fields").await;
    let size = field(t, &admin, p, json!({"name": "Size", "kind": "text"})).await;
    let plain = personal_key(t, &admin, full_scopes()).await;
    let props = personal_key(t, &admin, with_props(full_scopes())).await;
    let before = fingerprint(t);
    let create = json!({"name": "pwned", "kind": "text"});
    let creates = [
        format!("/api/projects/{p}/fields/"), format!("/api/projects/{p}/field%73"), format!("/api/projects/{p}//fields"), format!("/api/projects//{p}/fields"),
        format!("/api/projects/{p}/fields?x=1"), format!("/api/projects/{p}/FIELDS"), format!("/api/projects/{p}/fields#frag"), format!("/api/projects/{p}/./fields"),
    ];
    for uri in &creates {
        let res = with_key(t, "POST", uri, &plain, None, Some(create.clone())).await;
        assert!(!res.status.is_success(), "POST {uri} without the property permission: {:?}", res.body);
    }
    let edits = [
        format!("/api/fields/{size}"), format!("/api/fields/{size}/"), format!("/api/%66ields/{size}"), format!("/api//fields/{size}"),
        format!("/api/fields/{size}?a=b"), format!("/api/Fields/{size}"), format!("/api/fields/./{size}"),
    ];
    for uri in &edits {
        for method in ["PUT", "PATCH"] {
            let res = with_key(t, method, uri, &plain, None, Some(json!({"name": "pwned", "options": []}))).await;
            assert!(!res.status.is_success(), "{method} {uri}: {:?}", res.body);
        }
        // Deleting a property (and every value it holds) is app-only, whatever the key may do.
        for key in [&plain, &props] {
            let res = with_key(t, "DELETE", uri, key, Some(&admin), None).await;
            assert!(!res.status.is_success(), "DELETE {uri}: {:?}", res.body);
        }
    }
    // A CSV import can't define properties: the mapping may only name existing ones.
    let res = with_key(t, "POST", &format!("/api/projects/{p}/import"), &plain, None,
        Some(json!({"csv": "Title,Secret\nA,b\n", "mapping": {"title": 0, "fields": {MISSING.to_string(): 1}}}))).await;
    assert_eq!(res.status, StatusCode::BAD_REQUEST, "{:?}", res.body);
    // MCP: no permission, no tool.
    let msg = tool_err(t, &plain, "create_property", json!({"project": p, "name": "Branch", "kind": "text"})).await;
    assert!(msg.contains("may not create custom properties"), "{msg}");
    assert_eq!(fingerprint(t), before, "no property was created, renamed or deleted");
}

#[tokio::test]
async fn nobody_but_admins_changes_agents_and_agents_cannot_promote_themselves() {
    let t = &TestApp::new(162);
    let (group, admin_id, admin, p) = t.workspace("adv-agents").await;
    let (bot, bot_key) = make_agent(t, &admin, agent_body("Bot", json!("all"), "write", false)).await;
    let mia = t.member("Mia", "mia@adv-agents.example", None);
    t.join(group, mia, "Member");
    t.grant(p, mia, "admin"); // a project admin, but not a workspace Admin
    let mia_cookie = t.session(mia, Some(group));
    let cleo = t.member("Cleo", "cleo@adv-agents.example", None);
    t.join(group, cleo, "Client");
    let cleo_cookie = t.session(cleo, Some(group));
    let mia_key = personal_key(t, &mia_cookie, full_scopes()).await;
    let before = fingerprint(t);

    let visible = agent_body("Bot", json!("all"), "write", true);
    let mut promote = visible.clone();
    promote["manage_properties"] = json!(true);
    for cookie in [&mia_cookie, &cleo_cookie] {
        assert_eq!(t.call("GET", "/api/agents", Some(cookie), None).await.status, StatusCode::FORBIDDEN);
        assert_eq!(t.call("POST", "/api/agents", Some(cookie), Some(visible.clone())).await.status, StatusCode::FORBIDDEN);
        assert_eq!(t.call("PUT", &format!("/api/agents/{bot}"), Some(cookie), Some(visible.clone())).await.status, StatusCode::FORBIDDEN, "making a hidden agent visible");
        assert_eq!(t.call("PUT", &format!("/api/agents/{bot}"), Some(cookie), Some(promote.clone())).await.status, StatusCode::FORBIDDEN);
        assert_eq!(t.call("POST", &format!("/api/agents/{bot}/key"), Some(cookie), None).await.status, StatusCode::FORBIDDEN, "stealing a fresh key");
        assert_eq!(t.call("DELETE", &format!("/api/agents/{bot}"), Some(cookie), None).await.status, StatusCode::FORBIDDEN);
        assert_eq!(t.call("PUT", &format!("/api/members/{bot}"), Some(cookie), Some(json!({"role": "Admin"}))).await.status, StatusCode::FORBIDDEN);
    }
    // Even an Admin can't turn an agent into a workspace Admin or Client.
    for role in ["Admin", "Client"] {
        assert_eq!(t.call("PUT", &format!("/api/members/{bot}"), Some(&admin), Some(json!({"role": role}))).await.status, StatusCode::BAD_REQUEST);
    }
    // The agent itself: no settings, no keys, no role changes, no project promotion.
    for key in [&bot_key, &mia_key] {
        for (method, uri, body) in [
            ("PUT", format!("/api/agents/{bot}"), promote.clone()),
            ("POST", format!("/api/agents/{bot}/key"), json!({})),
            ("POST", "/api/agents".to_string(), promote.clone()),
            ("PUT", format!("/api/members/{bot}"), json!({"role": "Admin"})),
            ("POST", "/api/mcp/tokens".to_string(), json!({"name": "spare", "scopes": with_props(full_scopes())})),
            ("PUT", "/api/me".to_string(), json!({"name": "Admin", "color": "#ff0000"})),
        ] {
            assert_eq!(with_key(t, method, &uri, key, None, Some(body)).await.status, StatusCode::FORBIDDEN, "{method} {uri}");
        }
    }
    // An editor agent can't make itself (or anyone) project admin.
    let res = with_key(t, "PUT", &format!("/api/projects/{p}/members/{bot}"), &bot_key, None, Some(json!({"role": "admin"}))).await;
    assert_eq!(res.status, StatusCode::FORBIDDEN, "{:?}", res.body);
    let res = with_key(t, "POST", &format!("/api/projects/{p}/members"), &bot_key, None, Some(json!({"member_id": bot, "role": "admin"}))).await;
    assert_eq!(res.status, StatusCode::FORBIDDEN, "{:?}", res.body);
    let res = with_key(t, "DELETE", &format!("/api/projects/{p}/members/{admin_id}"), &bot_key, None, None).await;
    assert_eq!(res.status, StatusCode::FORBIDDEN, "{:?}", res.body);
    assert_eq!(fingerprint(t), before, "agent settings, keys and roles unchanged");
}

#[tokio::test]
async fn read_only_keys_cannot_write_through_any_door() {
    let t = &TestApp::new(163);
    let (group, admin_id, admin, p) = t.workspace("adv-ro").await;
    let task = t.task(&admin, p, "Original").await["id"].as_i64().unwrap();
    let comment = t.call("POST", &format!("/api/tasks/{task}/comments"), Some(&admin), Some(json!({"content": "hi"}))).await.body["id"].as_i64().unwrap();
    let note = t.call("POST", "/api/notes", Some(&admin), Some(json!({"title": "Doc", "visibility": "workspace"}))).await.body["id"].as_i64().unwrap();
    let ro = personal_key(t, &admin, with_props(json!({"projects": "all", "project_access": "read", "notes": "all", "notes_access": "read"}))).await;
    let (_, ro_agent) = make_agent(t, &admin, agent_body("Reader", json!("all"), "read", true)).await;
    // Something for every MCP write to touch: an unread notification, a relation partner, a note comment, Cycles on.
    let other = t.task(&admin, p, "Other").await["id"].as_i64().unwrap();
    let mia = t.member("Mia", "mia@adv-ro.example", None);
    t.join(group, mia, "Member");
    t.grant(p, mia, "editor");
    let mia_cookie = t.session(mia, Some(group));
    t.exec(|db| db.execute("UPDATE groups SET cycles_enabled=1 WHERE id=?", [group]).unwrap());
    t.call("POST", &format!("/api/tasks/{task}/comments"), Some(&mia_cookie), Some(json!({"content": "for the admin's inbox"}))).await;
    let note_comment = t.call("POST", &format!("/api/notes/{note}/comments"), Some(&admin), Some(json!({"body": "open"}))).await.body["id"].as_i64().unwrap();
    // Linked, so unlink_tasks would really remove something if its gate broke.
    assert_eq!(t.call("POST", &format!("/api/tasks/{task}/relations"), Some(&admin), Some(json!({"related_id": other, "kind": "relates_to"}))).await.status, StatusCode::OK);
    let before = fingerprint(t);

    let project_body = json!({"name": "X", "description": "", "color": "#ff6600", "icon": "globe"});
    let writes: Vec<(&str, String, Value)> = vec![
        ("POST", "/api/tasks".into(), json!({"project_id": p, "title": "x"})),
        ("PATCH", format!("/api/tasks/{task}"), json!({"title": "pwned"})),
        ("DELETE", format!("/api/tasks/{task}"), json!({})),
        ("POST", format!("/api/tasks/{task}/restore"), json!({})),
        ("DELETE", format!("/api/tasks/{task}/permanent"), json!({})),
        ("POST", format!("/api/tasks/{task}/comments"), json!({"content": "x"})),
        ("PATCH", format!("/api/comments/{comment}"), json!({"content": "pwned"})),
        ("DELETE", format!("/api/comments/{comment}"), json!({})),
        ("POST", format!("/api/comments/{comment}/reactions"), json!({"emoji": "👍"})),
        ("POST", "/api/labels".into(), json!({"name": "x", "color": "#ff0000"})),
        ("POST", "/api/projects".into(), project_body.clone()),
        ("PUT", format!("/api/projects/{p}"), project_body.clone()),
        ("DELETE", format!("/api/projects/{p}"), json!({})),
        ("POST", format!("/api/projects/{p}/archive"), json!({})),
        ("POST", format!("/api/projects/{p}/import"), json!({"csv": "Title\nx\n", "mapping": {"title": 0}})),
        ("POST", format!("/api/projects/{p}/fields"), json!({"name": "x", "kind": "text"})),
        ("PUT", format!("/api/projects/{p}/property-order"), json!({"order": []})),
        ("POST", format!("/api/projects/{p}/states"), json!({"name": "x", "category": "started", "color": "#ff0000"})),
        ("POST", format!("/api/projects/{p}/views"), json!({"name": "x"})),
        ("POST", format!("/api/projects/{p}/members"), json!({"member_id": admin_id, "role": "viewer"})),
        ("POST", format!("/api/tasks/{task}/duplicate"), json!({})),
        ("PUT", format!("/api/tasks/{task}/private-description"), json!({"content": "x"})),
        ("POST", format!("/api/tasks/{task}/updates"), json!({"content": "x"})),
        ("PUT", format!("/api/tasks/{task}/watchers/{admin_id}"), json!({})),
        ("POST", format!("/api/tasks/{task}/relations"), json!({"related_id": task, "kind": "relates_to"})),
        ("POST", "/api/notes".into(), json!({"title": "x"})),
        ("PATCH", format!("/api/notes/{note}"), json!({"title": "pwned"})),
        ("DELETE", format!("/api/notes/{note}"), json!({})),
        ("POST", format!("/api/notes/{note}/comments"), json!({"content": "x"})),
        ("POST", "/api/inbox/read".into(), json!({})),
        ("PUT", "/api/projects/prefs".into(), json!({})),
    ];
    for key in [&ro, &ro_agent] {
        for (method, uri, body) in &writes {
            let res = with_key(t, method, uri, key, Some(&admin), Some(body.clone())).await;
            assert_eq!(res.status, StatusCode::FORBIDDEN, "read-only key: {method} {uri}: {:?}", res.body);
        }
        // MCP: write tools are neither listed nor callable.
        let listed = mcp(t, key, &[], json!({"jsonrpc": "2.0", "id": 1, "method": "tools/list"})).await;
        let names: Vec<&str> = listed.body["result"]["tools"].as_array().unwrap().iter().map(|t| t["name"].as_str().unwrap()).collect();
        let key_task = task_key(t, task);
        for (name, args) in [
            ("create_task", json!({"project": p, "title": "x"})), ("update_task", json!({"task": key_task, "title": "pwned"})),
            ("move_task", json!({"task": key_task, "state": "done"})), ("add_comment", json!({"task": key_task, "markdown": "x"})),
            ("delete_task", json!({"task": key_task})), ("restore_task", json!({"task": key_task})), ("create_project", json!({"name": "X"})),
            ("create_property", json!({"project": p, "name": "X", "kind": "text"})), ("create_note", json!({"title": "x"})),
            ("update_note", json!({"note": note, "title": "pwned"})),
            ("mark_read", json!({"all": true})), ("link_tasks", json!({"task": task_key(t, other), "relation": "blocks", "other": key_task})),
            ("unlink_tasks", json!({"task": key_task, "other": task_key(t, other)})),
            ("create_cycle", json!({"project": p, "name": "x", "start_date": "2026-01-01", "end_date": "2026-01-02"})),
            ("add_note_comment", json!({"note": note, "text": "x"})), ("resolve_note_comment", json!({"comment": note_comment})),
        ] {
            assert!(!names.contains(&name), "{name} listed for a read-only key: {names:?}");
            tool_err(t, key, name, args).await;
        }
    }
    assert_eq!(fingerprint(t), before, "read-only keys changed nothing");
}

#[tokio::test]
async fn project_scoped_tokens_stay_inside_their_projects() {
    let t = &TestApp::new(164);
    let (_, _, admin, p) = t.workspace("adv-scope").await;
    let (q, q_key) = project(t, &admin, "Secret").await;
    let pt = t.task(&admin, p, "Visible").await["id"].as_i64().unwrap();
    let qt = t.task(&admin, q, "Hidden zebrafish").await["id"].as_i64().unwrap();
    let gone = t.task(&admin, q, "Trashed zebrafish").await["id"].as_i64().unwrap();
    assert_eq!(t.call("DELETE", &format!("/api/tasks/{gone}"), Some(&admin), None).await.status, StatusCode::NO_CONTENT);
    t.call("POST", &format!("/api/tasks/{qt}/comments"), Some(&admin), Some(json!({"content": "zebrafish comment"}))).await;
    let code = field(t, &admin, q, json!({"name": "Code", "kind": "text"})).await;
    assert_eq!(t.call("PATCH", &format!("/api/tasks/{qt}"), Some(&admin), Some(json!({"fields": {code.to_string(): "zebravalue"}}))).await.status, StatusCode::OK);
    let qnote = t.call("POST", "/api/notes", Some(&admin), Some(json!({"title": "Zebra plans", "visibility": "project", "project_id": q}))).await.body["id"].as_i64().unwrap();
    let scoped = personal_key(t, &admin, with_props(json!({"projects": [p], "project_access": "write", "notes": "all", "notes_access": "write"}))).await;
    let (pk, qk, gk) = (task_key(t, pt), task_key(t, qt), task_key(t, gone));
    let before = fingerprint(t);

    // REST: project-scoped keys are MCP-only, so none of its scope checks can be skipped there.
    for (method, uri) in [("GET", "/api/workspace".to_string()), ("GET", "/api/search?q=zebrafish".into()), ("GET", format!("/api/tasks/{qt}/activity")),
                          ("GET", format!("/api/notes/{qnote}")), ("POST", "/api/tasks".into())] {
        let res = with_key(t, method, &uri, &scoped, Some(&admin), (method == "POST").then(|| json!({"project_id": p, "title": "x"}))).await;
        assert_eq!(res.status, StatusCode::FORBIDDEN, "{method} {uri}");
    }
    // MCP reads.
    let listed = tool_ok(t, &scoped, "list_projects", json!({})).await;
    let ids: Vec<i64> = listed["projects"].as_array().unwrap().iter().map(|p| p["id"].as_i64().unwrap()).collect();
    assert_eq!(ids, vec![p]);
    for r in [json!(q), json!(q_key), json!("Secret"), json!(q.to_string())] {
        tool_err(t, &scoped, "get_board", json!({"project": r})).await;
        tool_err(t, &scoped, "list_tasks", json!({"project": r})).await;
        tool_err(t, &scoped, "search", json!({"query": "zebrafish", "project": r})).await;
    }
    let all = tool_ok(t, &scoped, "list_tasks", json!({"include_closed": true})).await;
    assert_eq!(all["total"], 1, "{all}");
    for query in ["zebrafish", "zebravalue", "Zebra plans", "Secret"] {
        let found = tool_ok(t, &scoped, "search", json!({"query": query})).await;
        assert_eq!(found["total"], 0, "{query}: {found}");
    }
    tool_err(t, &scoped, "get_note", json!({"note": qnote})).await;
    let notes = tool_ok(t, &scoped, "list_notes", json!({})).await;
    assert_eq!(notes["total"], 0, "{notes}");
    // Existence never leaks: a hidden task reads exactly like a missing one.
    for r in [qk.clone(), qt.to_string()] {
        let hidden = tool_err(t, &scoped, "get_task", json!({"task": r})).await;
        let missing = tool_err(t, &scoped, "get_task", json!({"task": "ZZZZ-77"})).await;
        assert_eq!(hidden.replacen(&r, "?", 1), missing.replacen("ZZZZ-77", "?", 1));
    }
    let hidden = tool_err(t, &scoped, "restore_task", json!({"task": gk})).await;
    let missing = tool_err(t, &scoped, "restore_task", json!({"task": "ZZZZ-99"})).await;
    assert_eq!(hidden.replacen(&gk, "?", 1), missing.replacen("ZZZZ-99", "?", 1), "trash state of an invisible task leaks");
    // MCP writes.
    for (name, args) in [
        ("create_task", json!({"project": q, "title": "x"})),
        ("create_task", json!({"project": p, "title": "x", "parent": qk})),
        ("update_task", json!({"task": qk, "title": "pwned"})),
        ("update_task", json!({"task": pk, "properties": {"Code": "x"}})),
        ("move_task", json!({"task": pk, "project": q})),
        ("move_task", json!({"task": pk, "project": q_key, "state": "done"})),
        ("move_task", json!({"task": pk, "before": qk})),
        ("add_comment", json!({"task": qk, "markdown": "x"})),
        ("delete_task", json!({"task": qk})),
        ("restore_task", json!({"task": gk})),
        ("create_property", json!({"project": q, "name": "Leak", "kind": "text"})),
        ("create_project", json!({"name": "Escape"})),
        ("create_note", json!({"title": "x", "visibility": "project", "project": q})),
        ("update_note", json!({"note": qnote, "title": "pwned"})),
    ] {
        tool_err(t, &scoped, name, args).await;
    }
    assert_eq!(fingerprint(t), before, "nothing outside the token's project changed");
}

#[tokio::test]
async fn custom_property_rules_hold_for_keys_and_agents() {
    let t = &TestApp::new(165);
    let (group, admin_id, admin, p) = t.workspace("adv-props").await;
    let size = field(t, &admin, p, json!({"name": "Size", "kind": "text"})).await;
    let admin_props = personal_key(t, &admin, with_props(full_scopes())).await;
    let create = |name: &str| json!({"name": name, "kind": "text"});

    // A Member who is only a project editor: the key permission doesn't make them a project admin.
    let mia = t.member("Mia", "mia@adv-props.example", None);
    t.join(group, mia, "Member");
    t.grant(p, mia, "editor");
    let mia_cookie = t.session(mia, Some(group));
    let mia_key = personal_key(t, &mia_cookie, with_props(full_scopes())).await;
    assert_eq!(with_key(t, "POST", &format!("/api/projects/{p}/fields"), &mia_key, None, Some(create("Mine"))).await.status, StatusCode::FORBIDDEN);
    assert_eq!(with_key(t, "PUT", &format!("/api/fields/{size}"), &mia_key, None, Some(json!({"name": "pwned"}))).await.status, StatusCode::FORBIDDEN);
    tool_err(t, &mia_key, "create_property", json!({"project": p, "name": "Mine", "kind": "text"})).await;

    // An agent without the permission can't, even after being made project admin.
    let (bot, bot_key) = make_agent(t, &admin, agent_body("Bot", json!("all"), "write", true)).await;
    assert_eq!(t.call("PUT", &format!("/api/projects/{p}/members/{bot}"), Some(&admin), Some(json!({"role": "admin"}))).await.status, StatusCode::OK);
    assert_eq!(with_key(t, "POST", &format!("/api/projects/{p}/fields"), &bot_key, None, Some(create("Bot"))).await.status, StatusCode::FORBIDDEN);
    assert_eq!(with_key(t, "PUT", &format!("/api/fields/{size}"), &bot_key, None, Some(json!({"name": "pwned"}))).await.status, StatusCode::FORBIDDEN);
    tool_err(t, &bot_key, "create_property", json!({"project": p, "name": "Bot", "kind": "text"})).await;

    // An agent with the permission, limited to `p`, stays out of `q` and other workspaces.
    let (q, _) = project(t, &admin, "Quiet").await;
    let qf = field(t, &admin, q, json!({"name": "Q", "kind": "text"})).await;
    let mut body = agent_body("Props", json!([p]), "write", true);
    body["manage_properties"] = json!(true);
    let (_, props_key) = make_agent(t, &admin, body).await;
    assert_eq!(with_key(t, "POST", &format!("/api/projects/{q}/fields"), &props_key, None, Some(create("Leak"))).await.status, StatusCode::NOT_FOUND);
    assert_eq!(with_key(t, "PUT", &format!("/api/fields/{qf}"), &props_key, None, Some(json!({"name": "pwned"}))).await.status, StatusCode::NOT_FOUND);
    tool_err(t, &props_key, "create_property", json!({"project": q, "name": "Leak", "kind": "text"})).await;
    let (_, _, other_admin, op) = t.workspace("adv-props-b").await;
    let of = field(t, &other_admin, op, json!({"name": "Theirs", "kind": "text"})).await;
    for key in [&props_key, &admin_props] {
        assert_eq!(with_key(t, "PUT", &format!("/api/fields/{of}"), key, None, Some(json!({"name": "pwned"}))).await.status, StatusCode::NOT_FOUND);
        assert_eq!(with_key(t, "POST", &format!("/api/projects/{op}/fields"), key, None, Some(create("Leak"))).await.status, StatusCode::NOT_FOUND);
        tool_err(t, key, "create_property", json!({"project": op, "name": "Leak", "kind": "text"})).await;
        // Deleting is app-only for every key.
        for f in [size, qf, of] {
            assert_eq!(with_key(t, "DELETE", &format!("/api/fields/{f}"), key, Some(&admin), None).await.status, StatusCode::FORBIDDEN);
        }
    }
    // In its own project it may edit (the permission works), never delete.
    assert_eq!(with_key(t, "PUT", &format!("/api/fields/{size}"), &props_key, None, Some(json!({"name": "Size 2"}))).await.status, StatusCode::OK);

    // A demoted Admin's key follows the new role: no access to a project they don't belong to.
    let boss = t.member("Boss", "boss@adv-props.example", None);
    t.join(group, boss, "Admin");
    let boss_cookie = t.session(boss, Some(group));
    let (r, _) = project(t, &boss_cookie, "Roadmap").await;
    assert_eq!(with_key(t, "POST", &format!("/api/projects/{r}/fields"), &admin_props, None, Some(create("Before"))).await.status, StatusCode::OK);
    assert_eq!(t.call("PUT", &format!("/api/members/{admin_id}"), Some(&boss_cookie), Some(json!({"role": "Member"}))).await.status, StatusCode::OK);
    assert_eq!(with_key(t, "POST", &format!("/api/projects/{r}/fields"), &admin_props, None, Some(create("After"))).await.status, StatusCode::NOT_FOUND);

    let names = |project: i64| text(t, &format!("SELECT group_concat(name, ',') FROM (SELECT name FROM fields WHERE project_id={project} ORDER BY id)"));
    assert_eq!((names(p).as_deref(), names(q).as_deref(), names(op).as_deref(), names(r).as_deref()),
        (Some("Size 2"), Some("Q"), Some("Theirs"), Some("Before")));
}

#[tokio::test]
async fn project_limited_agents_never_change_workspace_wide_things() {
    let t = &TestApp::new(166);
    let (_, _, admin, p) = t.workspace("adv-labels").await;
    let label = t.call("POST", "/api/labels", Some(&admin), Some(json!({"name": "existing", "color": "#ff0000"}))).await.body["id"].as_i64().unwrap();
    let (_, key) = make_agent(t, &admin, agent_body("Importer", json!([p]), "write", true)).await;
    let before = fingerprint(t);

    assert_eq!(with_key(t, "POST", "/api/labels", &key, None, Some(json!({"name": "new", "color": "#00ff00"}))).await.status, StatusCode::FORBIDDEN);
    assert_eq!(with_key(t, "PUT", &format!("/api/labels/{label}"), &key, None, Some(json!({"name": "renamed", "color": "#00ff00"}))).await.status, StatusCode::FORBIDDEN);
    assert_eq!(with_key(t, "DELETE", &format!("/api/labels/{label}"), &key, None, None).await.status, StatusCode::FORBIDDEN);
    assert_eq!(with_key(t, "POST", "/api/projects", &key, None, Some(json!({"name": "Mine", "description": "", "color": "#ff6600", "icon": "globe"}))).await.status, StatusCode::FORBIDDEN);
    tool_err(t, &key, "create_project", json!({"name": "Mine"})).await;
    tool_err(t, &key, "create_task", json!({"project": p, "title": "x", "labels": ["brand-new"]})).await;
    // The CSV import's "create missing labels" is a workspace-wide label change too.
    for dry_run in [true, false] {
        let res = with_key(t, "POST", &format!("/api/projects/{p}/import"), &key, None, Some(json!({
            "csv": "Title,Labels\nImported,brand-new\n", "mapping": {"title": 0, "labels": 1}, "create_labels": true, "dry_run": dry_run}))).await;
        assert_eq!(res.status, StatusCode::FORBIDDEN, "import with create_labels (dry run {dry_run}): {:?}", res.body);
    }
    assert_eq!(fingerprint(t), before, "no labels, projects or tasks were created");
    // Importing with existing labels still works for it.
    let res = with_key(t, "POST", &format!("/api/projects/{p}/import"), &key, None, Some(json!({
        "csv": "Title,Labels\nImported,existing\n", "mapping": {"title": 0, "labels": 1}}))).await;
    assert_eq!((res.status, res.body["created"].as_i64()), (StatusCode::OK, Some(1)), "{:?}", res.body);
    // An all-projects agent may create labels while importing (like it may via /labels).
    let (_, wide) = make_agent(t, &admin, agent_body("Wide", json!("all"), "write", true)).await;
    let res = with_key(t, "POST", &format!("/api/projects/{p}/import"), &wide, None, Some(json!({
        "csv": "Title,Labels\nWide,brand-new\n", "mapping": {"title": 0, "labels": 1}, "create_labels": true}))).await;
    assert_eq!((res.status, res.body["labels_created"].as_i64()), (StatusCode::OK, Some(1)), "{:?}", res.body);
}

// ---------------------------------------------------------------------------------------------
// Identity confusion
// ---------------------------------------------------------------------------------------------

#[tokio::test]
async fn dead_malformed_and_foreign_keys_never_authenticate() {
    let t = &TestApp::new(167);
    let (group, _, admin, p) = t.workspace("adv-dead").await;
    let task = t.task(&admin, p, "Target").await["id"].as_i64().unwrap();
    let real = personal_key(t, &admin, full_scopes()).await;
    let create = json!({"project_id": p, "title": "Ghost"});
    let before = fingerprint(t);
    let ping = json!({"jsonrpc": "2.0", "id": 1, "method": "ping"});

    let garbage = vec![
        "arnotes_".to_string(), "arnotes_mcp_".into(), format!("arnotes_mcp_{}", "A".repeat(43)), format!("arnotes_mcp_{}=", "A".repeat(42)),
        format!("arnotes_mcp_{}", "A".repeat(10_000)), "arnotes_mcp_' OR '1'='1".into(), "arnotes_session".into(), format!("{real}x"),
        real[..real.len() - 1].to_string(), format!("{real} {real}"), real.replace("arnotes_mcp_", "arnotes_api_"), format!("arnotes_mcp_{}", "%00".repeat(15)),
    ];
    for g in &garbage {
        // With the victim's cookie next to it: the cookie is never used as a fallback.
        assert_eq!(with_key(t, "POST", "/api/tasks", g, Some(&admin), Some(create.clone())).await.status, StatusCode::UNAUTHORIZED, "{g}");
        assert_eq!(with_key(t, "GET", "/api/workspace", g, Some(&admin), None).await.status, StatusCode::UNAUTHORIZED, "{g}");
        assert_eq!(with_key(t, "POST", "/api/tasks", g, Some(&admin), Some(create.clone())).await.headers.get("access-control-allow-credentials"), None);
        assert_eq!(mcp(t, g, &[("cookie", &admin)], ping.clone()).await.status, StatusCode::UNAUTHORIZED, "{g}");
    }
    // Other places a key could hide: another scheme, the query string, the session cookie, a second header.
    let basic = format!("Basic {real}");
    assert_eq!(raw(t, "GET", "/api/workspace", &[("authorization", &basic)], None).await.status, StatusCode::UNAUTHORIZED);
    assert_eq!(raw(t, "GET", &format!("/api/workspace?access_token={real}"), &[], None).await.status, StatusCode::UNAUTHORIZED);
    assert_eq!(raw(t, "GET", &format!("/api/workspace?api_key={real}"), &[], None).await.status, StatusCode::UNAUTHORIZED);
    assert_eq!(raw(t, "GET", "/api/workspace", &[("cookie", &format!("arnotes_session={real}"))], None).await.status, StatusCode::UNAUTHORIZED);
    let second = format!("Bearer {real}");
    assert_eq!(raw(t, "GET", "/api/workspace", &[("authorization", "Bearer sso.proxy.token"), ("authorization", &second)], None).await.status, StatusCode::UNAUTHORIZED);
    // Not our prefix (an SSO proxy's token): the cookie session applies, CSRF rules included.
    let upper = format!("Bearer {}", real.to_uppercase());
    assert_eq!(raw(t, "GET", "/api/workspace", &[("authorization", &upper), ("cookie", &admin)], None).await.status, StatusCode::OK);
    let res = raw(t, "POST", "/api/tasks", &[("authorization", &upper), ("cookie", &admin), ("origin", "https://evil.example")], Some(create.to_string())).await;
    assert_eq!(res.status, StatusCode::FORBIDDEN, "a foreign bearer must not switch off the Origin check");
    assert_eq!(fingerprint(t), before);

    // Expired.
    let expiring = personal_key(t, &admin, full_scopes()).await;
    let expiring_id = token_id(t, &expiring);
    t.exec(|db| db.execute("UPDATE mcp_tokens SET expires_at=datetime('now','-1 second') WHERE id=?", [expiring_id]).unwrap());
    assert_eq!(with_key(t, "GET", "/api/workspace", &expiring, None, None).await.status, StatusCode::UNAUTHORIZED);
    assert_eq!(mcp(t, &expiring, &[], ping.clone()).await.status, StatusCode::UNAUTHORIZED);
    // Revoked.
    let revoked = personal_key(t, &admin, full_scopes()).await;
    assert_eq!(t.call("DELETE", &format!("/api/mcp/tokens/{}", token_id(t, &revoked)), Some(&admin), None).await.status, StatusCode::NO_CONTENT);
    assert_eq!(with_key(t, "GET", "/api/workspace", &revoked, None, None).await.status, StatusCode::UNAUTHORIZED);
    assert_eq!(mcp(t, &revoked, &[], ping.clone()).await.status, StatusCode::UNAUTHORIZED);
    // A removed member's key stays dead after they are let back in.
    let leo = t.member("Leo", "leo@adv-dead.example", None);
    t.join(group, leo, "Member");
    t.grant(p, leo, "editor");
    let leo_key = personal_key(t, &t.session(leo, Some(group)), full_scopes()).await;
    assert_eq!(t.call("DELETE", &format!("/api/members/{leo}"), Some(&admin), None).await.status, StatusCode::NO_CONTENT);
    t.join(group, leo, "Member");
    t.grant(p, leo, "editor");
    assert_eq!(with_key(t, "GET", "/api/workspace", &leo_key, None, None).await.status, StatusCode::UNAUTHORIZED);
    assert_eq!(mcp(t, &leo_key, &[], ping.clone()).await.status, StatusCode::UNAUTHORIZED);
    // A deleted agent's key, also after an agent with the same name is created again.
    let (bot, bot_key) = make_agent(t, &admin, agent_body("Bot", json!("all"), "write", true)).await;
    assert_eq!(t.call("DELETE", &format!("/api/agents/{bot}"), Some(&admin), None).await.status, StatusCode::NO_CONTENT);
    make_agent(t, &admin, agent_body("Bot", json!("all"), "write", true)).await;
    assert_eq!(with_key(t, "POST", "/api/tasks", &bot_key, None, Some(create.clone())).await.status, StatusCode::UNAUTHORIZED);
    assert_eq!(mcp(t, &bot_key, &[], ping.clone()).await.status, StatusCode::UNAUTHORIZED);

    // A key of another workspace (same person) acts there, never in the cookie's workspace.
    let (gb, admin_b, admin_b_cookie, pb) = t.workspace("adv-dead-b").await;
    t.join(group, admin_b, "Admin");
    let b_key = personal_key(t, &admin_b_cookie, full_scopes()).await;
    let a_cookie_of_b = t.session(admin_b, Some(group));
    let ws = with_key(t, "GET", "/api/workspace", &b_key, Some(&a_cookie_of_b), None).await;
    let ids: Vec<i64> = ws.body["projects"].as_array().unwrap().iter().map(|p| p["id"].as_i64().unwrap()).collect();
    assert_eq!(ids, vec![pb]);
    assert_eq!(with_key(t, "PATCH", &format!("/api/tasks/{task}"), &b_key, Some(&a_cookie_of_b), Some(json!({"title": "pwned"}))).await.status, StatusCode::NOT_FOUND);
    tool_err(t, &b_key, "get_task", json!({"task": task})).await;
    // Deleting that workspace kills its keys.
    let res = t.call("DELETE", &format!("/api/groups/{gb}"), Some(&admin_b_cookie), Some(json!({"name": "Group adv-dead-b"}))).await;
    assert_eq!(res.status, StatusCode::OK, "{:?}", res.body);
    assert_eq!(with_key(t, "GET", "/api/workspace", &b_key, None, None).await.status, StatusCode::UNAUTHORIZED);
    assert_eq!(mcp(t, &b_key, &[], ping.clone()).await.status, StatusCode::UNAUTHORIZED);
    assert_eq!(count(t, &format!("SELECT COUNT(*) FROM mcp_tokens WHERE group_id={gb}")), 0);
    assert_eq!(text(t, &format!("SELECT title FROM tasks WHERE id={task}")).as_deref(), Some("Target"));
    assert_eq!(count(t, "SELECT COUNT(*) FROM tasks WHERE title='Ghost'"), 0);
}

#[tokio::test]
async fn agents_can_never_sign_in_or_be_claimed() {
    let t = &TestApp::new(168);
    let (group, _, admin, _) = t.workspace("adv-signin").await;
    let (bot, _) = make_agent(t, &admin, agent_body("Bot", json!("all"), "write", true)).await;
    let email: String = text(t, &format!("SELECT email FROM members WHERE id={bot}")).unwrap();
    let before = fingerprint(t);
    for password in ["", "!", "password123", email.as_str(), "Bot"] {
        let res = t.call("POST", "/api/auth/login", None, Some(json!({"email": email, "password": password}))).await;
        assert_eq!(res.status, StatusCode::UNAUTHORIZED, "{password:?}");
        assert!(res.headers.get("set-cookie").is_none());
    }
    // Claiming the address: sign-up, sign-up with an invite for it, creating it as a member.
    let invite = t.call("POST", &format!("/api/groups/{group}/invites"), Some(&admin), Some(json!({"email": email}))).await;
    assert_eq!(invite.status, StatusCode::OK, "{:?}", invite.body);
    let token = invite.body["token"].as_str().unwrap().to_string();
    let after_invite = fingerprint(t);
    for body in [
        json!({"name": "Thief", "email": email, "password": "password123"}),
        json!({"name": "Thief", "email": email.to_uppercase(), "password": "password123"}),
        json!({"name": "Thief", "email": format!(" {email} "), "password": "password123", "invite": token}),
    ] {
        let res = t.call("POST", "/api/auth/register", None, Some(body)).await;
        assert!(!res.status.is_success() && res.headers.get("set-cookie").is_none(), "{:?}", res.body);
    }
    assert_eq!(t.call("POST", &format!("/api/invites/{token}/accept"), None, Some(json!({}))).await.status, StatusCode::UNAUTHORIZED);
    let res = t.call("POST", "/api/members", Some(&admin), Some(json!({"name": "Thief", "email": email, "color": "#ff0000", "role": "Admin", "password": "password123"}))).await;
    assert_eq!(res.status, StatusCode::CONFLICT);
    assert_eq!(fingerprint(t), after_invite, "the agent account is untouched");
    assert_ne!(before, after_invite); // (only the invite row was added)
    assert_eq!(text(t, &format!("SELECT password_hash FROM members WHERE id={bot}")).as_deref(), Some("!"));
    assert_eq!(count(t, &format!("SELECT COUNT(*) FROM sessions WHERE member_id={bot}")), 0);
}

// ---------------------------------------------------------------------------------------------
// Cross-workspace IDOR / existence oracles
// ---------------------------------------------------------------------------------------------

/// Error bodies with both probed ids masked, so "exists elsewhere" and "doesn't exist" compare equal
/// (both, because a small id can also appear in unrelated text such as "line 1 column 15").
fn masked(res: &Res, a: i64, b: i64) -> (StatusCode, String) { (res.status, mask_num(&mask_num(&res.body.to_string(), a), b)) }
/// Replaces `n` where it stands as a whole number (not inside a longer one, e.g. a column offset).
fn mask_num(s: &str, n: i64) -> String {
    let (needle, mut out, mut rest) = (n.to_string(), String::new(), s);
    while let Some(i) = rest.find(&needle) {
        let end = i + needle.len();
        let digit_before = rest[..i].chars().next_back().is_some_and(|c| c.is_ascii_digit());
        let digit_after = rest[end..].chars().next().is_some_and(|c| c.is_ascii_digit());
        out.push_str(&rest[..i]);
        out.push_str(if digit_before || digit_after { &needle } else { "ID" });
        rest = &rest[end..];
    }
    out + rest
}

#[tokio::test]
async fn foreign_ids_are_indistinguishable_from_missing_ones() {
    let t = &TestApp::new(169);
    let (_, _, a, pa) = t.workspace("adv-idor-a").await;
    let (_, b_admin, b, pb) = t.workspace("adv-idor-b").await;
    // Both workspaces get a "Website" project (key WEBS); give B's its own key, so B's task keys
    // really are foreign to A (A's key would otherwise resolve its own WEBS-1).
    t.exec(|db| db.execute("UPDATE projects SET identifier='BWEB' WHERE id=?", [pb]).unwrap());
    let ta = t.task(&a, pa, "Mine").await["id"].as_i64().unwrap();
    let tb = t.task(&b, pb, "Theirs").await["id"].as_i64().unwrap();
    let tb_trash = t.task(&b, pb, "Trashed").await["id"].as_i64().unwrap();
    assert_eq!(t.call("DELETE", &format!("/api/tasks/{tb_trash}"), Some(&b), None).await.status, StatusCode::NO_CONTENT);
    let cb = t.call("POST", &format!("/api/tasks/{tb}/comments"), Some(&b), Some(json!({"content": "secret"}))).await.body["id"].as_i64().unwrap();
    let fb = field(t, &b, pb, json!({"name": "Secret", "kind": "text"})).await;
    let nb = t.call("POST", "/api/notes", Some(&b), Some(json!({"title": "Secret note", "visibility": "workspace"}))).await.body["id"].as_i64().unwrap();
    let lb = t.call("POST", "/api/labels", Some(&b), Some(json!({"name": "secret", "color": "#ff0000"}))).await.body["id"].as_i64().unwrap();
    let (ab, _) = make_agent(t, &b, agent_body("Their bot", json!("all"), "write", true)).await;
    let key = personal_key(t, &a, with_props(full_scopes())).await;
    let a_admin = count(t, "SELECT id FROM members WHERE email='admin-adv-idor-a@example.com'");
    let before = fingerprint(t);

    let project_body = json!({"name": "pwned", "description": "", "color": "#ff6600", "icon": "globe"});
    // Foreign ids in the path.
    let paths: Vec<(&str, &str, i64, Option<Value>)> = vec![
        ("PATCH", "/api/tasks/ID", tb, Some(json!({"title": "pwned"}))),
        ("DELETE", "/api/tasks/ID", tb, None),
        ("POST", "/api/tasks/ID/restore", tb_trash, Some(json!({}))),
        ("DELETE", "/api/tasks/ID/permanent", tb_trash, None),
        ("GET", "/api/tasks/ID/activity", tb, None),
        ("POST", "/api/tasks/ID/comments", tb, Some(json!({"content": "x"}))),
        ("POST", "/api/tasks/ID/duplicate", tb, Some(json!({}))),
        ("GET", "/api/tasks/ID/watchers", tb, None),
        ("PUT", "/api/tasks/ID/watchers/0", tb, Some(json!({}))),
        ("GET", "/api/tasks/ID/attachments", tb, None),
        ("GET", "/api/tasks/ID/private-description", tb, None),
        ("POST", "/api/tasks/ID/relations", tb, Some(json!({"related_id": ta, "kind": "relates_to"}))),
        ("POST", "/api/tasks/ID/updates", tb, Some(json!({"body": "x", "content": "x"}))),
        ("PUT", "/api/fields/ID", fb, Some(json!({"name": "pwned"}))),
        ("PATCH", "/api/comments/ID", cb, Some(json!({"content": "pwned"}))),
        ("DELETE", "/api/comments/ID", cb, None),
        ("POST", "/api/comments/ID/reactions", cb, Some(json!({"emoji": "👍"}))),
        ("GET", "/api/notes/ID", nb, None),
        ("PATCH", "/api/notes/ID", nb, Some(json!({"title": "pwned"}))),
        ("DELETE", "/api/notes/ID", nb, None),
        ("POST", "/api/notes/ID/restore", nb, Some(json!({}))),
        ("GET", "/api/notes/ID/comments", nb, None),
        ("POST", "/api/notes/ID/comments", nb, Some(json!({"content": "x"}))),
        ("PUT", "/api/labels/ID", lb, Some(json!({"name": "pwned", "color": "#00ff00"}))),
        ("DELETE", "/api/labels/ID", lb, None),
        ("PUT", "/api/projects/ID", pb, Some(project_body.clone())),
        ("DELETE", "/api/projects/ID", pb, None),
        ("POST", "/api/projects/ID/fields", pb, Some(json!({"name": "x", "kind": "text"}))),
        ("GET", "/api/projects/ID/export", pb, None),
        ("POST", "/api/projects/ID/import", pb, Some(json!({"csv": "Title\nx\n", "mapping": {"title": 0}}))),
        ("GET", "/api/projects/ID/trash", pb, None),
        ("POST", "/api/projects/ID/archive", pb, Some(json!({}))),
        ("POST", "/api/projects/ID/restore", pb, Some(json!({}))),
        ("POST", "/api/projects/ID/members", pb, Some(json!({"member_id": a_admin, "role": "admin"}))),
        ("GET", "/api/projects/ID/templates", pb, None),
        ("POST", "/api/projects/ID/states", pb, Some(json!({"name": "x", "category": "started", "color": "#ff0000"}))),
        ("PUT", "/api/projects/ID/property-order", pb, Some(json!({"order": []}))),
    ];
    let auth = format!("Bearer {key}");
    for (method, tpl, id, body) in &paths {
        for via in ["key", "cookie"] {
            let send = |uri: String| {
                let headers: Vec<(&str, &str)> = if via == "key" { vec![("authorization", auth.as_str())] } else { vec![("cookie", a.as_str())] };
                let body = body.as_ref().map(|b| b.to_string());
                async move { raw(t, method, &uri, &headers, body).await }
            };
            let foreign = send(tpl.replace("ID", &id.to_string())).await;
            let missing = send(tpl.replace("ID", &MISSING.to_string())).await;
            assert!(foreign.status.is_client_error(), "{method} {tpl} ({via}) with a foreign id: {:?} {:?}", foreign.status, foreign.body);
            assert_eq!(masked(&foreign, *id, MISSING), masked(&missing, *id, MISSING), "{method} {tpl} ({via}) is an existence oracle");
        }
    }
    // Agents of another workspace (Admin endpoints, cookie only).
    for (method, uri) in [("PUT", "/api/agents/ID"), ("DELETE", "/api/agents/ID"), ("POST", "/api/agents/ID/key"), ("PUT", "/api/members/ID"), ("DELETE", "/api/members/ID")] {
        let body = Some(json!({"name": "Mine", "color": "#d97757", "projects": "all", "access": "write", "role": "Admin"}));
        let foreign = t.call(method, &uri.replace("ID", &ab.to_string()), Some(&a), body.clone()).await;
        let missing = t.call(method, &uri.replace("ID", &MISSING.to_string()), Some(&a), body).await;
        assert!(foreign.status.is_client_error(), "{method} {uri}: {:?}", foreign.status);
        assert_eq!(masked(&foreign, ab, MISSING), masked(&missing, ab, MISSING), "{method} {uri}");
    }
    // Foreign ids inside bodies of our own resources.
    let bodies: Vec<(&str, String, Value, Value)> = vec![
        ("POST", "/api/tasks".into(), json!({"project_id": pb, "title": "x"}), json!({"project_id": MISSING, "title": "x"})),
        ("POST", "/api/tasks".into(), json!({"project_id": pa, "title": "x", "parent_id": tb}), json!({"project_id": pa, "title": "x", "parent_id": MISSING})),
        ("POST", "/api/tasks".into(), json!({"project_id": pa, "title": "x", "label_ids": [lb]}), json!({"project_id": pa, "title": "x", "label_ids": [MISSING]})),
        ("POST", "/api/tasks".into(), json!({"project_id": pa, "title": "x", "assignee_id": b_admin}), json!({"project_id": pa, "title": "x", "assignee_id": MISSING})),
        ("POST", "/api/tasks".into(), json!({"project_id": pa, "title": "x", "fields": {fb.to_string(): "x"}}), json!({"project_id": pa, "title": "x", "fields": {MISSING.to_string(): "x"}})),
        ("PATCH", format!("/api/tasks/{ta}"), json!({"project_id": pb}), json!({"project_id": MISSING})),
        ("PATCH", format!("/api/tasks/{ta}"), json!({"assignee_id": b_admin}), json!({"assignee_id": MISSING})),
        ("PATCH", format!("/api/tasks/{ta}"), json!({"assignee_id": ab}), json!({"assignee_id": MISSING})),
        ("PATCH", format!("/api/tasks/{ta}"), json!({"fields": {fb.to_string(): "x"}}), json!({"fields": {MISSING.to_string(): "x"}})),
        ("PATCH", format!("/api/tasks/{ta}"), json!({"label_ids": [lb]}), json!({"label_ids": [MISSING]})),
        ("PATCH", format!("/api/tasks/{ta}"), json!({"parent_id": tb}), json!({"parent_id": MISSING})),
        ("POST", format!("/api/tasks/{ta}/relations"), json!({"related_id": tb, "kind": "blocks"}), json!({"related_id": MISSING, "kind": "blocks"})),
        ("POST", format!("/api/tasks/{ta}/duplicate"), json!({"project_id": pb}), json!({"project_id": MISSING})),
        ("POST", format!("/api/tasks/{ta}/comments"), json!({"content": "x", "parent_id": cb}), json!({"content": "x", "parent_id": MISSING})),
        ("POST", format!("/api/projects/{pa}/members"), json!({"member_id": b_admin, "role": "editor"}), json!({"member_id": MISSING, "role": "editor"})),
        ("POST", "/api/notes".into(), json!({"title": "x", "visibility": "project", "project_id": pb}), json!({"title": "x", "visibility": "project", "project_id": MISSING})),
        ("PUT", format!("/api/projects/{pa}"), json!({"name": "Website", "description": "", "color": "#ff6600", "icon": "globe", "lead_id": b_admin}),
            json!({"name": "Website", "description": "", "color": "#ff6600", "icon": "globe", "lead_id": MISSING})),
        ("POST", "/api/projects".into(), json!({"name": "New", "description": "", "color": "#ff6600", "icon": "globe", "lead_id": b_admin}),
            json!({"name": "New", "description": "", "color": "#ff6600", "icon": "globe", "lead_id": MISSING})),
    ];
    for (method, uri, foreign_body, missing_body) in &bodies {
        let foreign = with_key(t, method, uri, &key, None, Some(foreign_body.clone())).await;
        let missing = with_key(t, method, uri, &key, None, Some(missing_body.clone())).await;
        assert!(foreign.status.is_client_error(), "{method} {uri} {foreign_body}: {:?} {:?}", foreign.status, foreign.body);
        let mask = |r: &Res| (r.status, [b_admin, ab, pb, tb, lb, fb, cb, MISSING].iter().fold(r.body.to_string(), |s, id| mask_num(&s, *id)));
        assert_eq!(mask(&foreign), mask(&missing), "{method} {uri} {foreign_body} is an existence oracle");
    }
    // Watchers path with a foreign member.
    let foreign = with_key(t, "PUT", &format!("/api/tasks/{ta}/watchers/{b_admin}"), &key, None, Some(json!({}))).await;
    let missing = with_key(t, "PUT", &format!("/api/tasks/{ta}/watchers/{MISSING}"), &key, None, Some(json!({}))).await;
    assert!(foreign.status.is_client_error());
    assert_eq!(masked(&foreign, b_admin, MISSING), masked(&missing, b_admin, MISSING));

    // MCP: the same through every id-taking tool.
    let ka = task_key(t, ta);
    for (name, foreign_args, missing_args, ids) in [
        ("get_task", json!({"task": tb}), json!({"task": MISSING}), vec![tb]),
        ("get_task", json!({"task": task_key(t, tb)}), json!({"task": "ZZZZ-1"}), vec![]),
        ("restore_task", json!({"task": tb_trash}), json!({"task": MISSING}), vec![tb_trash]),
        ("update_task", json!({"task": tb, "title": "pwned"}), json!({"task": MISSING, "title": "pwned"}), vec![tb]),
        ("delete_task", json!({"task": tb}), json!({"task": MISSING}), vec![tb]),
        ("add_comment", json!({"task": tb, "markdown": "x"}), json!({"task": MISSING, "markdown": "x"}), vec![tb]),
        ("get_note", json!({"note": nb}), json!({"note": MISSING}), vec![nb]),
        ("update_note", json!({"note": nb, "title": "pwned"}), json!({"note": MISSING, "title": "pwned"}), vec![nb]),
        ("get_board", json!({"project": pb}), json!({"project": MISSING}), vec![pb]),
        ("create_task", json!({"project": pb, "title": "x"}), json!({"project": MISSING, "title": "x"}), vec![pb]),
        ("create_task", json!({"project": pa, "title": "x", "parent": tb}), json!({"project": pa, "title": "x", "parent": MISSING}), vec![tb]),
        ("create_property", json!({"project": pb, "name": "x", "kind": "text"}), json!({"project": MISSING, "name": "x", "kind": "text"}), vec![pb]),
        ("update_task", json!({"task": ka, "assignee": "admin-adv-idor-b@example.com"}), json!({"task": ka, "assignee": "nobody@example.com"}), vec![]),
        ("update_task", json!({"task": ka, "assignee": b_admin.to_string()}), json!({"task": ka, "assignee": MISSING.to_string()}), vec![b_admin]),
        ("update_task", json!({"task": ka, "labels": ["secret"]}), json!({"task": ka, "labels": ["nothing"]}), vec![]),
        ("move_task", json!({"task": ka, "project": pb}), json!({"task": ka, "project": MISSING}), vec![pb]),
        ("search", json!({"query": "x", "project": pb}), json!({"query": "x", "project": MISSING}), vec![pb]),
    ] {
        let mask = |m: String| {
            let mut m = m.replace("admin-adv-idor-b@example.com", "REF").replace("nobody@example.com", "REF").replace("ZZZZ-1", "REF")
                .replace("\"secret\"", "\"REF\"").replace("\"nothing\"", "\"REF\"").replace(&task_key(t, tb), "REF");
            for id in ids.iter().chain([&MISSING]) { m = mask_num(&m, *id); }
            m
        };
        let foreign = tool_err(t, &key, name, foreign_args).await;
        let missing = tool_err(t, &key, name, missing_args).await;
        assert_eq!(mask(foreign), mask(missing), "{name} is an existence oracle");
    }
    let listed = tool_ok(t, &key, "list_projects", json!({})).await;
    assert!(!listed.to_string().contains("adv-idor-b") && !listed.to_string().contains("Their bot"), "{listed}");
    assert_eq!(tool_ok(t, &key, "search", json!({"query": "Theirs secret"})).await["total"], 0);
    assert_eq!(fingerprint(t), before, "nothing in either workspace changed");
}

// ---------------------------------------------------------------------------------------------
// CSRF / CORS
// ---------------------------------------------------------------------------------------------

#[tokio::test]
async fn cross_origin_requests_never_ride_the_session_cookie() {
    let t = &TestApp::new(170);
    let (group, _, admin, p) = t.workspace("adv-cors").await;
    let task = t.task(&admin, p, "Target").await["id"].as_i64().unwrap();
    let mallory = t.member("Mallory", "mallory@adv-cors.example", None);
    t.join(group, mallory, "Member");
    t.grant(p, mallory, "editor");
    let mallory_key = personal_key(t, &t.session(mallory, Some(group)), full_scopes()).await;
    let before = fingerprint(t);

    let json_body = json!({"project_id": p, "title": "CSRF"}).to_string();
    let multipart = "--x\r\nContent-Disposition: form-data; name=\"file\"; filename=\"a.txt\"\r\nContent-Type: text/plain\r\n\r\nhi\r\n--x--\r\n".to_string();
    let attempts: Vec<(String, &str, String)> = vec![
        ("/api/tasks".into(), "application/json", json_body.clone()),
        ("/api/tasks".into(), "text/plain", json_body.clone()),
        ("/api/tasks".into(), "text/plain;charset=UTF-8", json_body.clone()),
        ("/api/tasks".into(), "application/x-www-form-urlencoded", "project_id=1&title=CSRF".into()),
        (format!("/api/tasks/{task}/attachments"), "multipart/form-data; boundary=x", multipart.clone()),
        ("/api/system/restore".into(), "multipart/form-data; boundary=x", multipart.clone()),
        ("/api/members".into(), "application/json", json!({"name": "x", "email": "x@evil.example", "color": "#ff0000", "role": "Admin", "password": "password123"}).to_string()),
        ("/api/mcp/tokens".into(), "application/json", json!({"name": "stolen", "scopes": full_scopes()}).to_string()),
    ];
    let origins = ["https://evil.example", "null", "http://localhost:3001.evil.example", "http://evil.example/localhost:3001",
                   "http://localhost:3001@evil.example", "http://localhost:3002", "localhost:3001", "file://"];
    for (uri, ct, body) in &attempts {
        for origin in origins {
            let res = raw(t, "POST", uri, &[("cookie", &admin), ("origin", origin), ("content-type", ct)], Some(body.clone())).await;
            assert_eq!(res.status, StatusCode::FORBIDDEN, "POST {uri} ({ct}) from {origin}: {:?}", res.body);
            assert!(res.headers.get("access-control-allow-origin").is_none());
        }
        for site in ["cross-site", "same-site"] {
            let res = raw(t, "POST", uri, &[("cookie", &admin), ("sec-fetch-site", site), ("content-type", ct)], Some(body.clone())).await;
            assert_eq!(res.status, StatusCode::FORBIDDEN, "POST {uri} ({ct}) sec-fetch-site {site}");
        }
    }
    // Preflights: any origin may send the key header, but credentials are never allowed and the
    // origin is never echoed (so a credentialed cross-origin fetch fails in the browser).
    for path in ["/api/tasks", "/api/agents", "/api/auth/login", "/api/me/password", "/api/mcp/tokens"] {
        let pre = raw(t, "OPTIONS", path, &[("origin", "https://evil.example"), ("access-control-request-method", "POST"),
            ("access-control-request-headers", "content-type, cookie")], None).await;
        assert_eq!(pre.status, StatusCode::NO_CONTENT);
        assert_eq!(pre.headers.get("access-control-allow-origin").unwrap(), "*");
        assert!(pre.headers.get("access-control-allow-credentials").is_none(), "{path}");
        assert!(!pre.headers.get("access-control-allow-headers").unwrap().to_str().unwrap().contains("cookie"));
    }
    // Cookie reads cross-origin get no CORS headers (the browser keeps the response from the page).
    let res = raw(t, "GET", "/api/workspace", &[("cookie", &admin), ("origin", "https://evil.example")], None).await;
    assert!(res.headers.get("access-control-allow-origin").is_none() && res.headers.get("access-control-allow-credentials").is_none());
    // A bogus key next to the victim's cookie, cross-origin: 401, not the victim.
    let res = raw(t, "POST", "/api/tasks", &[("cookie", &admin), ("origin", "https://evil.example"), ("authorization", "Bearer arnotes_mcp_forged")], Some(json_body.clone())).await;
    assert_eq!(res.status, StatusCode::UNAUTHORIZED);
    // Mallory's own key next to the victim's cookie acts as Mallory.
    let auth = format!("Bearer {mallory_key}");
    let res = raw(t, "PUT", &format!("/api/projects/{p}/members/{mallory}"), &[("cookie", &admin), ("origin", "https://evil.example"), ("authorization", &auth)],
        Some(json!({"role": "admin"}).to_string())).await;
    assert_eq!(res.status, StatusCode::FORBIDDEN, "the key, not the admin cookie, decides");
    assert!(res.headers.get("access-control-allow-credentials").is_none());
    assert_eq!(fingerprint(t), before, "no cross-origin write landed");
    let res = raw(t, "POST", "/api/tasks", &[("cookie", &admin), ("origin", "https://evil.example"), ("authorization", &auth)], Some(json_body.clone())).await;
    assert_eq!(res.status, StatusCode::OK, "{:?}", res.body);
    assert_eq!(res.body["created_by"].as_i64(), Some(mallory));
    // MCP: no cookies, no foreign browser origins.
    let ping = json!({"jsonrpc": "2.0", "id": 1, "method": "ping"});
    let res = t.send(&t.app, Request::builder().method("POST").uri("/mcp").header("host", "localhost:3001").header("cookie", &admin)
        .header("content-type", "application/json").body(Body::from(ping.to_string())).unwrap()).await;
    assert_eq!(res.status, StatusCode::UNAUTHORIZED);
    for origin in ["https://evil.example", "null", "http://localhost:3001.evil.example"] {
        assert_eq!(mcp(t, &mallory_key, &[("origin", origin)], ping.clone()).await.status, StatusCode::FORBIDDEN, "{origin}");
    }
}

// ---------------------------------------------------------------------------------------------
// Input abuse
// ---------------------------------------------------------------------------------------------

#[tokio::test]
async fn hostile_property_definitions_and_values_are_rejected() {
    let t = &TestApp::new(171);
    let (group, _, admin, p) = t.workspace("adv-input").await;
    let task = t.task(&admin, p, "Target").await["id"].as_i64().unwrap();
    let url = format!("/api/projects/{p}/fields");
    let options = |n: usize| (0..n).map(|i| json!({"label": format!("o{i}")})).collect::<Vec<_>>();
    for body in [
        json!({"name": "x".repeat(100_000), "kind": "text"}), json!({"name": "x".repeat(101), "kind": "text"}), json!({"name": "", "kind": "text"}),
        json!({"name": "   ", "kind": "text"}), json!({"name": "bell\u{7}", "kind": "text"}), json!({"name": "line\nbreak", "kind": "text"}),
        json!({"name": "nul\u{0}", "kind": "text"}), json!({"name": "esc\u{1b}[31m", "kind": "text"}), json!({"name": "ok", "kind": "script"}),
        json!({"name": "ok", "kind": "TEXT"}), json!({"name": "ok", "kind": {"nested": true}}), json!({"name": ["array"], "kind": "text"}),
        json!({"name": 42, "kind": "text"}), json!({"name": "ok", "kind": "select", "options": options(101)}),
        json!({"name": "ok", "kind": "select", "options": [{"id": "a\"><script>", "label": "x"}]}),
        json!({"name": "ok", "kind": "select", "options": [{"id": "dup", "label": "x"}, {"id": "dup", "label": "y"}]}),
        json!({"name": "ok", "kind": "select", "options": [{"label": "x", "color": "javascript:alert(1)"}]}),
        json!({"name": "ok", "kind": "select", "options": [{"label": "x", "color": "#ff000"}]}),
        json!({"name": "ok", "kind": "select", "options": [{"label": "x".repeat(101)}]}),
        json!({"name": "ok", "kind": "select", "options": [{"label": "tab\there"}]}),
        json!({"name": "ok", "kind": "select", "options": [{"label": ""}]}),
        json!({"name": "ok", "kind": "select", "options": [{"id": "x".repeat(33), "label": "x"}]}),
        json!({"name": "ok", "kind": "select", "options": "a,b"}),
    ] {
        let res = t.call("POST", &url, Some(&admin), Some(body.clone())).await;
        assert!(matches!(res.status.as_u16(), 400 | 422), "{body}: {:?}", res.status);
    }
    assert_eq!(count(t, "SELECT COUNT(*) FROM fields"), 0);
    // Unicode is fine, markup is stored as plain data.
    let res = t.call("POST", &url, Some(&admin), Some(json!({"name": "Größe 🚀 大小", "kind": "select",
        "options": [{"id": "a", "label": "<img src=x onerror=alert(1)>"}, {"id": "b", "label": "B"}]}))).await;
    assert_eq!(res.status, StatusCode::OK);
    assert_eq!(res.body["options"][0]["label"], "<img src=x onerror=alert(1)>");
    let select = res.body["id"].as_i64().unwrap();
    let admin_ref = &admin;
    let id = |kind: &str| { let body = json!({"name": kind, "kind": kind, "options": [{"id": "a", "label": "A"}, {"id": "b", "label": "B"}]}); async move { field(t, admin_ref, p, body).await } };
    let (text_f, number, link, check, date, multi, person) = (id("text").await, id("number").await, id("url").await, id("checkbox").await, id("date").await, id("multi_select").await, id("person").await);
    let (_, _, _, other_p) = t.workspace("adv-input-b").await;
    let outsider: i64 = count(t, "SELECT id FROM members WHERE email='admin-adv-input-b@example.com'");
    let other_field = field(t, &admin, { let (q, _) = project(t, &admin, "Other").await; q }, json!({"name": "Elsewhere", "kind": "text"})).await;
    let _ = other_p;
    let before = fingerprint(t);
    let bad: Vec<(i64, Value)> = vec![
        (text_f, json!("x".repeat(10_001))), (text_f, json!("bad\u{1}")), (text_f, json!({"nested": {"deep": 1}})), (text_f, json!(42)), (text_f, json!(["a"])),
        (number, json!("5")), (number, json!("NaN")), (number, json!("Infinity")), (number, json!({"n": 1})), (number, json!(true)), (number, json!([1])),
        (link, json!("javascript:alert(1)")), (link, json!(" JaVaScRiPt:alert(1)")), (link, json!("data:text/html,<script>alert(1)</script>")),
        (link, json!("vbscript:msgbox")), (link, json!("https://ok.example/\njavascript:x")), (link, json!("//evil.example")),
        (link, json!(format!("https://{}", "a".repeat(2050)))), (link, json!("file:///etc/passwd")), (link, json!(42)),
        (check, json!("true")), (check, json!(1)), (date, json!("2024-13-01")), (date, json!("2024-01-32")), (date, json!("yesterday")),
        (date, json!("2024-01-01T00:00:00Z")), (date, json!("'; DROP TABLE tasks; --")), (select, json!("zzz")), (select, json!(["a"])), (select, json!(1)),
        (multi, json!("a")), (multi, json!(["a", "b", "a"])), (multi, json!(["zzz"])), (multi, json!([1])), (person, json!("1")),
        (person, json!(MISSING)), (person, json!(outsider)), (other_field, json!("x")), (MISSING, json!("x")),
    ];
    for (f, v) in &bad {
        let res = t.call("PATCH", &format!("/api/tasks/{task}"), Some(&admin), Some(json!({"fields": {f.to_string(): v}}))).await;
        assert!(matches!(res.status.as_u16(), 400 | 404 | 422), "field {f} = {v}: {:?} {:?}", res.status, res.body);
    }
    for key in ["abc", "-1", "1.5", ""] {
        let res = t.call("PATCH", &format!("/api/tasks/{task}"), Some(&admin), Some(json!({"fields": {key: "x"}}))).await;
        assert!(res.status.is_client_error(), "field key {key:?}: {:?}", res.status);
    }
    let many: serde_json::Map<String, Value> = (0..201).map(|i| (i.to_string(), json!("x"))).collect();
    assert_eq!(t.call("POST", "/api/tasks", Some(&admin), Some(json!({"project_id": p, "title": "x", "fields": many}))).await.status, StatusCode::BAD_REQUEST);
    assert_eq!(fingerprint(t), before, "no hostile value was stored");

    // MCP: numbers given as text must be real numbers; "NaN" / "inf" must not silently clear a value.
    let key = personal_key(t, &admin, with_props(full_scopes())).await;
    assert_eq!(t.call("PATCH", &format!("/api/tasks/{task}"), Some(&admin), Some(json!({"fields": {number.to_string(): 5}}))).await.status, StatusCode::OK);
    let tk = task_key(t, task);
    for v in [json!("NaN"), json!("nan"), json!("inf"), json!("-Infinity"), json!("1e999"), json!("five"), json!({"n": 1}), json!(true)] {
        tool_err(t, &key, "update_task", json!({"task": tk, "properties": {"number": v}})).await;
    }
    let stored = text(t, &format!("SELECT value FROM task_field_values WHERE task_id={task} AND field_id={number}"));
    assert_eq!(stored.as_deref(), Some("5"), "the number survived");
    for (name, args) in [
        ("update_task", json!({"task": tk, "properties": ["number", 1]})),
        ("update_task", json!({"task": tk, "properties": {"x".repeat(10_000): "y"}})),
        ("update_task", json!({"task": tk, "properties": {"url": "javascript:alert(1)"}})),
        ("update_task", json!({"task": tk, "properties": {"text": "x".repeat(10_001)}})),
        ("update_task", json!({"task": tk, "properties": {"select": "zzz"}})),
        ("update_task", json!({"task": tk, "properties": {"person": "admin-adv-input-b@example.com"}})),
        ("create_property", json!({"project": p, "name": "bad\u{7}", "kind": "text"})),
        ("create_property", json!({"project": p, "name": "x".repeat(100_000), "kind": "text"})),
        ("create_property", json!({"project": p, "name": "Opts", "kind": "select", "options": (0..101).map(|i| format!("o{i}")).collect::<Vec<_>>()})),
        ("create_property", json!({"project": p, "name": "Opts", "kind": "select", "options": ["ok", "tab\there"]})),
        ("create_property", json!({"project": p, "name": "Opts", "kind": "javascript"})),
        ("create_property", json!({"project": p, "name": "text", "kind": "text"})),
    ] {
        tool_err(t, &key, name, args).await;
    }
    let _ = group;

    // Descriptions: huge input refused, unsafe links and raw HTML never become markup.
    assert_eq!(t.call("POST", "/api/tasks", Some(&admin), Some(json!({"project_id": p, "title": "x".repeat(100_000)}))).await.status, StatusCode::BAD_REQUEST);
    let res = with_key(t, "POST", "/api/tasks", &key, None, Some(json!({"project_id": p, "title": "x", "description_markdown": "x".repeat(100_001)}))).await;
    assert_eq!(res.status, StatusCode::BAD_REQUEST);
    let evil = "[click](javascript:alert(1)) [d](data:text/html,x) [v](vbscript:x) ![i](javascript:alert(2))\n\n<script>alert(3)</script>\n\n<img src=x onerror=alert(4)>\n\n<a href=\"javascript:alert(5)\">a</a>";
    let res = with_key(t, "POST", "/api/tasks", &key, None, Some(json!({"project_id": p, "title": "Links", "description_markdown": evil}))).await;
    assert_eq!(res.status, StatusCode::OK, "{:?}", res.body);
    let desc = res.body["description"].as_str().unwrap();
    assert!(!desc.contains("\"href\"") && !desc.contains("\"html") && !desc.contains("\"image\""), "{desc}");
    let (_, out) = tool(t, &key, "create_task", json!({"project": p, "title": "Links", "description_markdown": evil})).await;
    let desc: String = text(t, &format!("SELECT description FROM tasks WHERE id=(SELECT MAX(id) FROM tasks)")).unwrap();
    assert!(!desc.contains("\"href\""), "{out} {desc}");
    // Pathological JSON: deep nesting and bodies over the limit fail cleanly.
    let deep = format!("{{\"project_id\":{p},\"title\":\"x\",\"description\":{}{}}}", "[".repeat(100_000), "]".repeat(100_000));
    let res = raw(t, "POST", "/api/tasks", &[("cookie", &admin)], Some(deep.clone())).await;
    assert!(matches!(res.status.as_u16(), 400 | 413 | 422), "{:?}", res.status);
    let huge = json!({"project_id": p, "title": "x", "description": "x".repeat(1_100_000)});
    assert_eq!(t.call("POST", "/api/tasks", Some(&admin), Some(huge)).await.status, StatusCode::PAYLOAD_TOO_LARGE);
    let res = mcp(t, &key, &[], json!({"jsonrpc": "2.0", "id": 1, "method": "tools/call", "params": {"name": "create_task", "arguments": {"project": p, "title": "x", "description_markdown": "x".repeat(1_100_000)}}})).await;
    assert_eq!(res.status, StatusCode::PAYLOAD_TOO_LARGE);
    let res = t.send(&t.app, Request::builder().method("POST").uri("/mcp").header("host", "localhost:3001").header("content-type", "application/json")
        .header("authorization", format!("Bearer {key}")).body(Body::from(deep)).unwrap()).await;
    assert_eq!((res.status, res.body["error"]["code"].as_i64()), (StatusCode::BAD_REQUEST, Some(-32700)));
    assert_eq!(count(t, "SELECT COUNT(*) FROM tasks WHERE title='x'"), 0);
}

// ---------------------------------------------------------------------------------------------
// Data leaks
// ---------------------------------------------------------------------------------------------

fn total(res: &Res) -> i64 { res.body["total"].as_i64().unwrap_or(-1) }

#[tokio::test]
async fn search_never_leaks_custom_property_values() {
    let t = &TestApp::new(172);
    let (group, _, admin, p) = t.workspace("adv-search").await;
    let (q, _) = project(t, &admin, "Secret").await;
    let pt = t.task(&admin, p, "Open task").await["id"].as_i64().unwrap();
    let qt = t.task(&admin, q, "Closed task").await["id"].as_i64().unwrap();
    let fp = field(t, &admin, p, json!({"name": "Note", "kind": "text"})).await;
    let fq = field(t, &admin, q, json!({"name": "Code", "kind": "text"})).await;
    let sq = field(t, &admin, q, json!({"name": "Tier", "kind": "select", "options": [{"id": "n", "label": "narwhaloption"}]})).await;
    let set = |task: i64, fields: Value| {
        let (uri, cookie) = (format!("/api/tasks/{task}"), admin.clone());
        async move { t.call("PATCH", &uri, Some(&cookie), Some(json!({"fields": fields}))).await }
    };
    assert_eq!(set(pt, json!({fp.to_string(): "wombatvalue"})).await.status, StatusCode::OK);
    assert_eq!(set(qt, json!({fq.to_string(): "quokkavalue", sq.to_string(): "n"})).await.status, StatusCode::OK);
    let mia = t.member("Mia", "mia@adv-search.example", None);
    t.join(group, mia, "Member");
    t.grant(p, mia, "viewer");
    let mia_cookie = t.session(mia, Some(group));
    let mia_key = personal_key(t, &mia_cookie, full_scopes()).await;
    let cleo = t.member("Cleo", "cleo@adv-search.example", None);
    t.join(group, cleo, "Client");
    t.grant(p, cleo, "viewer");
    let cleo_cookie = t.session(cleo, Some(group));
    let scoped = personal_key(t, &admin, json!({"projects": [p], "project_access": "read", "notes": "all", "notes_access": "read"})).await;
    let (_, _, other, _) = t.workspace("adv-search-b").await;
    let search = |cookie: String, q: &str| { let uri = format!("/api/search?q={q}"); async move { t.call("GET", &uri, Some(&cookie), None).await } };

    // Sanity: the values are indexed and found by those who may see them.
    assert_eq!(total(&search(admin.clone(), "quokkavalue").await), 1);
    assert_eq!(total(&search(admin.clone(), "narwhaloption").await), 1);
    assert_eq!(total(&search(mia_cookie.clone(), "wombatvalue").await), 1);
    for word in ["quokkavalue", "narwhaloption", "quokka", "narwhal"] {
        for (who, cookie) in [("member without access", &mia_cookie), ("client", &cleo_cookie), ("other workspace", &other)] {
            let res = search(cookie.clone(), word).await;
            assert_eq!(total(&res), 0, "{who} finds {word}: {:?}", res.body);
            assert!(res.body["counts"].as_object().is_none_or(|c| c.values().all(|v| v == 0)), "{who}: counts leak {:?}", res.body["counts"]);
        }
        assert_eq!(total(&with_key(t, "GET", &format!("/api/search?q={word}"), &mia_key, None, None).await), 0, "{word} via key");
        assert_eq!(tool_ok(t, &mia_key, "search", json!({"query": word})).await["total"], 0, "{word} via MCP");
        assert_eq!(tool_ok(t, &scoped, "search", json!({"query": word})).await["total"], 0, "{word} via a project-scoped token");
    }
    // Gone from search when the task is trashed, its project archived, the value's property deleted.
    assert_eq!(t.call("DELETE", &format!("/api/tasks/{qt}"), Some(&admin), None).await.status, StatusCode::NO_CONTENT);
    assert_eq!(total(&search(admin.clone(), "quokkavalue").await), 0, "trashed");
    assert_eq!(t.call("POST", &format!("/api/tasks/{qt}/restore"), Some(&admin), None).await.status, StatusCode::OK);
    assert_eq!(total(&search(admin.clone(), "quokkavalue").await), 1);
    assert_eq!(t.call("POST", &format!("/api/projects/{q}/archive"), Some(&admin), None).await.status, StatusCode::OK);
    assert_eq!(total(&search(admin.clone(), "quokkavalue").await), 0, "archived");
    assert_eq!(t.call("POST", &format!("/api/projects/{q}/restore"), Some(&admin), None).await.status, StatusCode::OK);
    let res = t.call("PUT", &format!("/api/fields/{sq}"), Some(&admin), Some(json!({"options": [{"id": "n", "label": "dolphin"}]}))).await;
    assert_eq!(res.status, StatusCode::OK);
    assert_eq!(total(&search(admin.clone(), "narwhaloption").await), 0, "renamed option label");
    assert_eq!(t.call("DELETE", &format!("/api/fields/{fq}"), Some(&admin), None).await.status, StatusCode::NO_CONTENT);
    assert_eq!(total(&search(admin.clone(), "quokkavalue").await), 0, "deleted property");
    // A project moved out of reach takes its values along.
    assert_eq!(t.call("DELETE", &format!("/api/projects/{p}/members/{mia}"), Some(&admin), None).await.status, StatusCode::NO_CONTENT);
    assert_eq!(total(&search(mia_cookie.clone(), "wombatvalue").await), 0, "access removed");
}

#[tokio::test]
async fn hidden_agents_stay_hidden_and_unassignable() {
    let t = &TestApp::new(174);
    let (group, _, admin, p) = t.workspace("adv-hidden").await;
    let task = t.task(&admin, p, "Target").await["id"].as_i64().unwrap();
    let person = field(t, &admin, p, json!({"name": "Owner", "kind": "person"})).await;
    let (bot, _) = make_agent(t, &admin, agent_body("Shadowbot", json!("all"), "write", false)).await;
    let email: String = text(t, &format!("SELECT email FROM members WHERE id={bot}")).unwrap();
    let mia = t.member("Mia", "mia@adv-hidden.example", None);
    t.join(group, mia, "Member");
    t.grant(p, mia, "admin");
    let mia_cookie = t.session(mia, Some(group));
    let mia_key = personal_key(t, &mia_cookie, full_scopes()).await;
    let cleo = t.member("Cleo", "cleo@adv-hidden.example", None);
    t.join(group, cleo, "Client");
    t.grant(p, cleo, "viewer");
    let cleo_cookie = t.session(cleo, Some(group));
    let before = fingerprint(t);

    for (method, uri, body) in [
        ("PATCH", format!("/api/tasks/{task}"), json!({"assignee_id": bot})),
        ("PATCH", format!("/api/tasks/{task}"), json!({"fields": {person.to_string(): bot}})),
        ("POST", "/api/tasks".to_string(), json!({"project_id": p, "title": "x", "assignee_id": bot})),
        ("PUT", format!("/api/tasks/{task}/watchers/{bot}"), json!({})),
    ] {
        for res in [t.call(method, &uri, Some(&mia_cookie), Some(body.clone())).await, with_key(t, method, &uri, &mia_key, None, Some(body.clone())).await] {
            assert_eq!(res.status, StatusCode::BAD_REQUEST, "{method} {uri} {body}: {:?}", res.body);
        }
    }
    let tk = task_key(t, task);
    for r in ["Shadowbot", "shadow", email.as_str(), &bot.to_string()] {
        tool_err(t, &mia_key, "update_task", json!({"task": tk, "assignee": r})).await;
        tool_err(t, &mia_key, "update_task", json!({"task": tk, "properties": {"Owner": r}})).await;
        tool_err(t, &mia_key, "create_task", json!({"project": p, "title": "x", "assignee": r})).await;
        tool_err(t, &mia_key, "list_tasks", json!({"assignee": r})).await;
    }
    let listed = tool_ok(t, &mia_key, "list_projects", json!({})).await.to_string();
    assert!(!listed.contains("Shadowbot") && !listed.contains(&email), "{listed}");
    // A CSV import can't hand it work either.
    let res = with_key(t, "POST", &format!("/api/projects/{p}/import"), &mia_key, None,
        Some(json!({"csv": format!("Title,Owner\nx,{email}\n"), "mapping": {"title": 0, "assignee": 1, "fields": {person.to_string(): 1}}}))).await;
    assert_eq!((res.status, res.body["created"].as_i64()), (StatusCode::OK, Some(0)), "{:?}", res.body);
    // Clients never see anyone's email, the agent's included.
    let ws = t.call("GET", "/api/workspace", Some(&cleo_cookie), None).await;
    assert!(!ws.body["members"].to_string().contains(&email));
    assert_eq!(fingerprint(t), before);
}

#[tokio::test]
async fn keys_follow_the_owners_current_role() {
    let t = &TestApp::new(175);
    let (group, _, admin, p) = t.workspace("adv-role").await;
    let task = t.task(&admin, p, "Target").await["id"].as_i64().unwrap();
    let mia = t.member("Mia", "mia@adv-role.example", None);
    t.join(group, mia, "Member");
    t.grant(p, mia, "editor");
    let mia_key = personal_key(t, &t.session(mia, Some(group)), with_props(full_scopes())).await;
    assert_eq!(with_key(t, "PATCH", &format!("/api/tasks/{task}"), &mia_key, None, Some(json!({"title": "Edited"}))).await.status, StatusCode::OK);
    // Demoted to Client: project rows clamp to viewer, the key turns read-only with them.
    assert_eq!(t.call("PUT", &format!("/api/members/{mia}"), Some(&admin), Some(json!({"role": "Client"}))).await.status, StatusCode::OK);
    let before = fingerprint(t);
    let tk = task_key(t, task);
    assert_eq!(with_key(t, "PATCH", &format!("/api/tasks/{task}"), &mia_key, None, Some(json!({"title": "pwned"}))).await.status, StatusCode::FORBIDDEN);
    assert_eq!(with_key(t, "POST", "/api/tasks", &mia_key, None, Some(json!({"project_id": p, "title": "x"}))).await.status, StatusCode::FORBIDDEN);
    assert_eq!(with_key(t, "POST", "/api/projects", &mia_key, None, Some(json!({"name": "x", "description": "", "color": "#ff6600", "icon": "globe"}))).await.status, StatusCode::FORBIDDEN);
    assert_eq!(with_key(t, "POST", "/api/labels", &mia_key, None, Some(json!({"name": "x", "color": "#ff0000"}))).await.status, StatusCode::FORBIDDEN);
    let notes = with_key(t, "GET", "/api/notes", &mia_key, None, None).await;
    assert!(notes.status == StatusCode::FORBIDDEN || notes.body.as_array().is_some_and(Vec::is_empty), "Clients see no notes: {:?}", notes.body);
    for (name, args) in [("update_task", json!({"task": tk, "title": "pwned"})), ("create_task", json!({"project": p, "title": "x"})),
                         ("create_project", json!({"name": "x"})), ("create_property", json!({"project": p, "name": "x", "kind": "text"})),
                         ("create_note", json!({"title": "x"}))] {
        tool_err(t, &mia_key, name, args).await;
    }
    assert_eq!(fingerprint(t), before);
    // Removed from the project: not even visible.
    t.exec(|db| db.execute("DELETE FROM project_members WHERE member_id=?", [mia]).unwrap());
    assert_eq!(with_key(t, "GET", &format!("/api/tasks/{task}/activity"), &mia_key, None, None).await.status, StatusCode::NOT_FOUND);
    tool_err(t, &mia_key, "get_task", json!({"task": tk})).await;
}

#[tokio::test]
async fn note_scoped_tokens_only_see_their_notes() {
    let t = &TestApp::new(177);
    let (_, _, admin, p) = t.workspace("adv-notes").await;
    let (q, _) = project(t, &admin, "Secret").await;
    let note = |body: Value| { let c = admin.clone(); async move { t.call("POST", "/api/notes", Some(&c), Some(body)).await.body["id"].as_i64().unwrap() } };
    let mine = note(json!({"title": "Allowed walrus", "visibility": "workspace"})).await;
    let other = note(json!({"title": "Forbidden walrus", "visibility": "private"})).await;
    let qnote = note(json!({"title": "Project walrus", "visibility": "project", "project_id": q})).await;
    let listed = personal_key(t, &admin, json!({"projects": "all", "project_access": "write", "notes": [mine], "notes_access": "write"})).await;
    let all_notes_p = personal_key(t, &admin, json!({"projects": [p], "project_access": "write", "notes": "all", "notes_access": "write"})).await;
    let before = fingerprint(t);

    for (method, uri) in [("GET", "/api/notes".to_string()), ("GET", format!("/api/notes/{mine}")), ("GET", format!("/api/notes/{other}")),
                          ("GET", "/api/search?q=walrus".into()), ("GET", "/api/notes/search?q=walrus".into()), ("GET", "/api/notes/tags".into())] {
        assert_eq!(with_key(t, method, &uri, &listed, None, None).await.status, StatusCode::FORBIDDEN, "{uri}: specific notes are MCP-only");
    }
    let found = tool_ok(t, &listed, "list_notes", json!({})).await;
    assert_eq!(found["total"], 1, "{found}");
    assert_eq!(tool_ok(t, &listed, "list_notes", json!({"query": "walrus"})).await["total"], 1);
    assert_eq!(tool_ok(t, &listed, "search", json!({"query": "walrus", "types": ["note"]})).await["total"], 1);
    for n in [other, qnote] {
        tool_err(t, &listed, "get_note", json!({"note": n})).await;
        tool_err(t, &listed, "update_note", json!({"note": n, "title": "pwned"})).await;
    }
    tool_err(t, &listed, "create_note", json!({"title": "x"})).await;
    // "All notes" with a project-scoped token: notes of other projects stay out.
    tool_err(t, &all_notes_p, "get_note", json!({"note": qnote})).await;
    tool_err(t, &all_notes_p, "update_note", json!({"note": qnote, "append_markdown": "pwned"})).await;
    tool_err(t, &all_notes_p, "update_note", json!({"note": mine, "visibility": "project", "project": q})).await;
    let found = tool_ok(t, &all_notes_p, "search", json!({"query": "walrus", "types": ["note"]})).await;
    assert!(!found.to_string().contains("Project walrus"), "{found}");
    assert_eq!(fingerprint(t), before);
}

// ---------------------------------------------------------------------------------------------
// Rate limits and the MCP protocol
// ---------------------------------------------------------------------------------------------

/// Empties a rate-limit bucket right now (no time-dependent flakiness in the checks that follow).
fn drain(bucket: &str, capacity: f64, per_sec: f64) { while security::limiter().hit(bucket, capacity, per_sec).is_ok() {} }

#[tokio::test]
async fn rate_limits_hold_across_keys_cookies_and_batches() {
    let t = &TestApp::new(173);
    let (_, admin_id, admin, p) = t.workspace("adv-rate").await;
    let task = t.task(&admin, p, "Target").await["id"].as_i64().unwrap();
    let key = personal_key(t, &admin, full_scopes()).await;
    // Every key up front: creating one is a cookie write, and the cookie's bucket gets drained below.
    let (reader, bot, fresh) = (personal_key(t, &admin, full_scopes()).await, personal_key(t, &admin, full_scopes()).await, personal_key(t, &admin, full_scopes()).await);
    let db = t.state.db.path().display().to_string();
    let patch = |i: usize| Some(json!({"title": format!("t{i}")}));

    // Writes with a key: ~180 burst, then 429 with Retry-After.
    let mut ok = 0;
    let mut limited = None;
    for i in 0..260 {
        let res = with_key(t, "PATCH", &format!("/api/tasks/{task}"), &key, None, patch(i)).await;
        if res.status == StatusCode::OK { ok += 1 } else { limited = Some(res); break }
    }
    let limited = limited.expect("the write limit kicks in");
    assert_eq!(limited.status, StatusCode::TOO_MANY_REQUESTS);
    assert!(limited.headers.contains_key("retry-after"));
    assert!((175..=200).contains(&ok), "{ok} writes before the limit");
    let key_bucket = format!("write:{db}:{admin_id}:{}", &security::sha256_hex(&key)[..16]);
    drain(&key_bucket, 180.0, 3.0);
    // The cookie next to the key doesn't open the key's bucket, nor does re-spelling the header.
    assert_eq!(with_key(t, "PATCH", &format!("/api/tasks/{task}"), &key, Some(&admin), patch(0)).await.status, StatusCode::TOO_MANY_REQUESTS);
    let spaced = format!("bEaReR    {key}   ");
    assert_eq!(raw(t, "PATCH", &format!("/api/tasks/{task}"), &[("authorization", &spaced)], patch(0).map(|v| v.to_string())).await.status, StatusCode::TOO_MANY_REQUESTS);
    // By design the owner's own session keeps a separate bucket (an import can't lock them out of the UI)…
    assert_eq!(t.call("PATCH", &format!("/api/tasks/{task}"), Some(&admin), patch(1)).await.status, StatusCode::OK);
    // …but that bucket is per member: a foreign bearer token doesn't give the cookie a fresh one.
    drain(&format!("write:{db}:{admin_id}:"), 180.0, 3.0);
    assert_eq!(t.call("PATCH", &format!("/api/tasks/{task}"), Some(&admin), patch(2)).await.status, StatusCode::TOO_MANY_REQUESTS);
    let res = raw(t, "PATCH", &format!("/api/tasks/{task}"), &[("cookie", &admin), ("authorization", "Bearer eyJhbGciOiJIUzI1NiJ9.sso")], patch(3).map(|v| v.to_string())).await;
    assert_eq!(res.status, StatusCode::TOO_MANY_REQUESTS);

    // Reads with a key: 300 burst per key, shared by reads and writes.
    let mut ok = 0;
    let mut hit_limit = false;
    for _ in 0..400 {
        let res = with_key(t, "GET", "/api/me", &reader, None, None).await;
        if res.status == StatusCode::OK { ok += 1 } else { assert_eq!(res.status, StatusCode::TOO_MANY_REQUESTS); hit_limit = true; break }
    }
    assert!(hit_limit && (295..=340).contains(&ok), "{ok} reads before the limit");
    drain(&format!("api:{db}:{}", token_id(t, &reader)), 300.0, 5.0);
    assert_eq!(with_key(t, "POST", "/api/tasks", &reader, None, Some(json!({"project_id": p, "title": "x"}))).await.status, StatusCode::TOO_MANY_REQUESTS);
    assert_eq!(count(t, "SELECT COUNT(*) FROM tasks WHERE title='x'"), 0);

    // MCP: a batch is charged per message.
    let batch = |n: usize| json!((0..n).map(|i| json!({"jsonrpc": "2.0", "id": i, "method": "ping"})).collect::<Vec<_>>());
    for round in 0..6 {
        let res = mcp(t, &bot, &[], batch(20)).await;
        assert_eq!(res.status, StatusCode::OK, "round {round}");
        assert_eq!(res.body.as_array().map(Vec::len), Some(20));
    }
    assert_eq!(mcp(t, &bot, &[], batch(20)).await.status, StatusCode::TOO_MANY_REQUESTS, "120 messages per burst, batched or not");
    drain(&format!("mcp:{db}:{}", token_id(t, &bot)), 120.0, 2.0);
    let ping = json!({"jsonrpc": "2.0", "id": 1, "method": "ping"});
    assert_eq!(mcp(t, &bot, &[("cookie", &admin)], ping.clone()).await.status, StatusCode::TOO_MANY_REQUESTS);

    // Search: one bucket per member, whether through the cookie, a key or MCP.
    let search_bucket = format!("search:{db}:{admin_id}");
    drain(&search_bucket, 60.0, 10.0);
    assert_eq!(t.call("GET", "/api/search?q=target", Some(&admin), None).await.status, StatusCode::TOO_MANY_REQUESTS);
    drain(&search_bucket, 60.0, 10.0);
    assert_eq!(with_key(t, "GET", "/api/search?q=target", &fresh, None, None).await.status, StatusCode::TOO_MANY_REQUESTS);
    drain(&search_bucket, 60.0, 10.0);
    let msg = tool_err(t, &fresh, "search", json!({"query": "target"})).await;
    assert!(msg.contains("Too many"), "{msg}");
}

#[tokio::test]
async fn mcp_protocol_abuse_executes_nothing() {
    let t = &TestApp::new(176);
    let (_, _, admin, p) = t.workspace("adv-proto").await;
    let key = personal_key(t, &admin, with_props(full_scopes())).await;
    let before = fingerprint(t);
    let call = |id: Option<i64>, title: &str| {
        let mut m = json!({"jsonrpc": "2.0", "method": "tools/call", "params": {"name": "create_task", "arguments": {"project": p, "title": title}}});
        if let Some(id) = id { m["id"] = json!(id); }
        m
    };
    // A tools/call sent as a notification (no id) is never executed.
    let res = mcp(t, &key, &[], call(None, "Notified")).await;
    assert_eq!(res.status, StatusCode::ACCEPTED);
    // Oversized batch: refused as a whole.
    let res = mcp(t, &key, &[], json!((0..21).map(|i| call(Some(i), "Batched")).collect::<Vec<_>>())).await;
    assert_eq!(res.body["error"]["code"], -32600, "{:?}", res.body);
    // Wrong jsonrpc version, arguments that aren't an object, prototype-ish tool names.
    let mut old = call(Some(1), "Old");
    old["jsonrpc"] = json!("1.0");
    assert_eq!(mcp(t, &key, &[], old).await.body["error"]["code"], -32600);
    let res = mcp(t, &key, &[], json!({"jsonrpc": "2.0", "id": 1, "method": "tools/call", "params": {"name": "create_task", "arguments": [p, "Array"]}})).await;
    assert_eq!(res.body["error"]["code"], -32602);
    for name in ["__proto__", "constructor", "create_task ", "CREATE_TASK", "../create_task", ""] {
        let res = mcp(t, &key, &[], json!({"jsonrpc": "2.0", "id": 1, "method": "tools/call", "params": {"name": name, "arguments": {"project": p, "title": "Proto"}}})).await;
        assert_eq!(res.body["error"]["code"], -32602, "{name:?}");
    }
    // Transport: content type, protocol version, method.
    let msg = call(Some(1), "Transport");
    let res = mcp(t, &key, &[("content-type", "text/plain")], msg.clone()).await;
    assert_eq!(res.status, StatusCode::UNSUPPORTED_MEDIA_TYPE);
    assert_eq!(mcp(t, &key, &[("mcp-protocol-version", "1999-01-01")], msg.clone()).await.status, StatusCode::BAD_REQUEST);
    let res = t.send(&t.app, Request::builder().method("PUT").uri("/mcp").header("host", "localhost:3001").header("authorization", format!("Bearer {key}"))
        .header("content-type", "application/json").body(Body::from(msg.to_string())).unwrap()).await;
    assert!(res.status.is_client_error());
    // Responses and garbage in a batch don't run anything either.
    let res = mcp(t, &key, &[], json!([{"jsonrpc": "2.0", "id": 5, "result": {}}, 42, "x", null, [call(Some(9), "Nested")]])).await;
    assert_eq!(res.status, StatusCode::OK);
    assert_eq!(fingerprint(t), before, "no tool ran");
    // A mixed batch runs exactly its requests.
    let res = mcp(t, &key, &[], json!([call(Some(1), "Real"), call(None, "Notified")])).await;
    assert_eq!(res.body.as_array().map(Vec::len), Some(1), "{:?}", res.body);
    assert_eq!(count(t, "SELECT COUNT(*) FROM tasks WHERE title='Real'"), 1);
    assert_eq!(count(t, "SELECT COUNT(*) FROM tasks WHERE title<>'Real'"), 0);
}
