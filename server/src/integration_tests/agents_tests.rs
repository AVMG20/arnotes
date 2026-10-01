// Integration tests for workspace agents (/api/agents) and API keys on the REST API.
use super::*;

async fn with_key(t: &TestApp, method: &str, uri: &str, key: &str, cookie: Option<&str>, body: Option<Value>) -> Res {
    let mut b = Request::builder().method(method).uri(uri).header("host", "localhost:3001").header("authorization", format!("Bearer {key}"));
    if let Some(c) = cookie { b = b.header("cookie", c); }
    if method != "GET" { b = b.header("content-type", "application/json"); }
    t.send(&t.app, b.body(body.map(|v| Body::from(v.to_string())).unwrap_or_else(Body::empty)).unwrap()).await
}

fn agent_body(name: &str, projects: Value, access: &str, listed: bool) -> Value {
    json!({"name": name, "color": "#d97757", "listed": listed, "projects": projects, "access": access, "notes": "none", "notes_access": "read"})
}

async fn make_agent(t: &TestApp, cookie: &str, body: Value) -> (i64, String) {
    let res = t.call("POST", "/api/agents", Some(cookie), Some(body)).await;
    assert_eq!(res.status, StatusCode::OK, "{:?}", res.body);
    (res.body["id"].as_i64().unwrap(), res.body["token"].as_str().unwrap().to_string())
}

async fn personal_key(t: &TestApp, cookie: &str, scopes: Value) -> String {
    let res = t.call("POST", "/api/mcp/tokens", Some(cookie), Some(json!({"name": "Script", "scopes": scopes}))).await;
    assert_eq!(res.status, StatusCode::OK, "{:?}", res.body);
    res.body["token"].as_str().unwrap().to_string()
}

#[tokio::test]
async fn agents_are_members_that_cannot_sign_in() {
    let t = &TestApp::new(140);
    let (group, _, admin, project) = t.workspace("agents").await;
    let (id, key) = make_agent(t, &admin, agent_body("Claude", json!("all"), "write", true)).await;
    assert!(key.starts_with("arnotes_mcp_"));

    // Listed agent: a workspace member flagged as agent, with editor access to every project, also new ones.
    let ws = t.call("GET", "/api/workspace", Some(&admin), None).await;
    let me = ws.body["members"].as_array().unwrap().iter().find(|m| m["id"] == id).unwrap().clone();
    assert_eq!((me["agent"].as_bool(), me.get("hidden"), me["role"].as_str()), (Some(true), None, Some("Member")));
    let row = |p: i64| t.exec(|db| db.query_row("SELECT role FROM project_members WHERE project_id=? AND member_id=?", params![p, id], |r| r.get::<_, String>(0)).optional().unwrap());
    assert_eq!(row(project).as_deref(), Some("editor"));
    let p2 = t.call("POST", "/api/projects", Some(&admin), Some(json!({"name":"Second","description":"","color":"#ff6600","icon":"globe"}))).await.body["id"].as_i64().unwrap();
    assert_eq!(row(p2).as_deref(), Some("editor"), "all-projects agents join new projects");

    // It can't log in, and its role can't be changed from the members page.
    let email: String = t.exec(|db| db.query_row("SELECT email FROM members WHERE id=?", [id], |r| r.get(0)).unwrap());
    for password in ["!", "", "password123"] {
        let res = t.call("POST", "/api/auth/login", None, Some(json!({"email": email, "password": password}))).await;
        assert_eq!(res.status, StatusCode::UNAUTHORIZED);
    }
    let res = t.call("PUT", &format!("/api/members/{id}"), Some(&admin), Some(json!({"role":"Admin"}))).await;
    assert_eq!(res.status, StatusCode::BAD_REQUEST);

    // Admins only; the list never contains the key.
    let member = t.member("Mia", "mia@agents.example", None);
    t.join(group, member, "Member");
    let mia = t.session(member, Some(group));
    assert_eq!(t.call("GET", "/api/agents", Some(&mia), None).await.status, StatusCode::FORBIDDEN);
    assert_eq!(t.call("POST", "/api/agents", Some(&mia), Some(agent_body("Rogue", json!("all"), "write", true))).await.status, StatusCode::FORBIDDEN);
    let list = t.call("GET", "/api/agents", Some(&admin), None).await;
    assert_eq!(list.body.as_array().unwrap().len(), 1);
    assert!(!list.body.to_string().contains(&key) && list.body[0]["key"]["prefix"].as_str().is_some());

    // Its key works over MCP and REST, acting as the agent.
    let res = with_key(t, "POST", "/api/tasks", &key, None, Some(json!({"project_id": project, "title": "From Claude"}))).await;
    assert_eq!(res.status, StatusCode::OK, "{:?}", res.body);
    let task = res.body["id"].as_i64().unwrap();
    let created_by: i64 = t.exec(|db| db.query_row("SELECT created_by FROM tasks WHERE id=?", [task], |r| r.get(0)).unwrap());
    assert_eq!(created_by, id);

    // Hide it: gone from pickers (can't be assigned), still in the snapshot as hidden.
    let res = t.call("PUT", &format!("/api/agents/{id}"), Some(&admin), Some(agent_body("Claude", json!("all"), "write", false))).await;
    assert_eq!(res.status, StatusCode::OK, "{:?}", res.body);
    let ws = t.call("GET", "/api/workspace", Some(&admin), None).await;
    assert!(ws.body["members"].as_array().unwrap().iter().any(|m| m["id"] == id && m["hidden"] == true));
    let res = t.call("PATCH", &format!("/api/tasks/{task}"), Some(&admin), Some(json!({"assignee_id": id}))).await;
    assert_eq!(res.status, StatusCode::BAD_REQUEST, "hidden agents can't be assigned");

    // Specific projects + read-only: access follows, the key turns read-only, the old key keeps working.
    let res = t.call("PUT", &format!("/api/agents/{id}"), Some(&admin), Some(agent_body("Claude", json!([project]), "read", true))).await;
    assert_eq!(res.body["project_ids"], json!([project]));
    assert_eq!((row(project).as_deref(), row(p2)), (Some("viewer"), None));
    assert_eq!(with_key(t, "GET", "/api/workspace", &key, None, None).await.status, StatusCode::OK);
    let res = with_key(t, "POST", "/api/tasks", &key, None, Some(json!({"project_id": project, "title": "Nope"}))).await;
    assert_eq!(res.status, StatusCode::FORBIDDEN);

    // A new key revokes the old one; deleting the agent removes it from the workspace.
    let res = t.call("POST", &format!("/api/agents/{id}/key"), Some(&admin), None).await;
    let key2 = res.body["token"].as_str().unwrap().to_string();
    assert_eq!(with_key(t, "GET", "/api/workspace", &key, None, None).await.status, StatusCode::UNAUTHORIZED);
    assert_eq!(with_key(t, "GET", "/api/workspace", &key2, None, None).await.status, StatusCode::OK);
    assert_eq!(t.call("DELETE", &format!("/api/agents/{id}"), Some(&admin), None).await.status, StatusCode::NO_CONTENT);
    assert_eq!(with_key(t, "GET", "/api/workspace", &key2, None, None).await.status, StatusCode::UNAUTHORIZED);
    assert!(t.call("GET", "/api/agents", Some(&admin), None).await.body.as_array().unwrap().is_empty());
    assert_eq!(row(project), None);

    // Agents of another workspace are invisible.
    let (_, _, other_admin, _) = t.workspace("agents-other").await;
    let (other, _) = make_agent(t, &other_admin, agent_body("Codex", json!("all"), "write", true)).await;
    assert_eq!(t.call("PUT", &format!("/api/agents/{other}"), Some(&admin), Some(agent_body("Mine", json!("all"), "write", true))).await.status, StatusCode::NOT_FOUND);
    assert_eq!(t.call("DELETE", &format!("/api/agents/{other}"), Some(&admin), None).await.status, StatusCode::NOT_FOUND);
    let res = t.call("POST", "/api/agents", Some(&admin), Some(agent_body("Bad", json!([999_999]), "write", true))).await;
    assert_eq!(res.status, StatusCode::BAD_REQUEST, "projects must be in this workspace");
}

#[tokio::test]
async fn api_keys_on_the_rest_api_follow_their_scope() {
    let t = &TestApp::new(141);
    let (group, _, admin, project) = t.workspace("restkeys").await;
    t.task(&admin, project, "Existing").await;
    let full = personal_key(t, &admin, json!({"projects":"all","project_access":"write","notes":"all","notes_access":"write"})).await;
    let read = personal_key(t, &admin, json!({"projects":"all","project_access":"read","notes":"none","notes_access":"read"})).await;
    let scoped = personal_key(t, &admin, json!({"projects":[project],"project_access":"write","notes":"none","notes_access":"read"})).await;

    // Full key: reads and writes like the owner, notes included; no cookie needed, no Origin needed.
    let ws = with_key(t, "GET", "/api/workspace", &full, None, None).await;
    assert_eq!(ws.status, StatusCode::OK);
    assert_eq!(ws.body["tasks"].as_array().unwrap().len(), 1);
    assert_eq!(with_key(t, "POST", "/api/tasks", &full, None, Some(json!({"project_id": project, "title": "Imported"}))).await.status, StatusCode::OK);
    assert_eq!(with_key(t, "POST", "/api/notes", &full, None, Some(json!({"title": "Imported note"}))).await.status, StatusCode::OK);
    assert_eq!(with_key(t, "GET", "/api/search?q=Imported", &full, None, None).await.status, StatusCode::OK);

    // Never: sign-in, workspaces, invites, members, keys, agents, AI, system, profile writes, websocket.
    for (method, uri) in [
        ("GET", "/api/mcp/tokens"), ("POST", "/api/mcp/tokens"), ("GET", "/api/agents"), ("POST", "/api/agents"), ("POST", "/api/groups"),
        ("GET", "/api/groups"), ("POST", "/api/members"), ("PUT", "/api/me"), ("PUT", "/api/me/password"), ("GET", "/api/workspace/ai"),
        ("POST", "/api/auth/logout"), ("GET", "/api/auth/me"), ("POST", "/api/auth/login"), ("GET", "/api/ws"), ("GET", "/api/system/overview"),
        ("POST", "/api/ai/stream"), ("GET", "/api/me/scratchpad"), ("POST", "/api/invites/abc/accept"),
    ] {
        let res = with_key(t, method, uri, &full, None, if method == "GET" { None } else { Some(json!({})) }).await;
        assert_eq!(res.status, StatusCode::FORBIDDEN, "{method} {uri} must be closed to API keys: {:?}", res.body);
    }
    assert_eq!(with_key(t, "GET", "/api/health", &full, None, None).await.status, StatusCode::OK);

    // Read-only key: GET only, and no notes / search without note scope.
    assert_eq!(with_key(t, "GET", "/api/workspace", &read, None, None).await.status, StatusCode::OK);
    assert_eq!(with_key(t, "POST", "/api/tasks", &read, None, Some(json!({"project_id": project, "title": "x"}))).await.status, StatusCode::FORBIDDEN);
    assert_eq!(with_key(t, "GET", "/api/notes", &read, None, None).await.status, StatusCode::FORBIDDEN);
    assert_eq!(with_key(t, "GET", "/api/search?q=x", &read, None, None).await.status, StatusCode::FORBIDDEN);

    // Project-scoped keys are MCP-only.
    assert_eq!(with_key(t, "GET", "/api/workspace", &scoped, None, None).await.status, StatusCode::FORBIDDEN);

    // A bad key is a 401 even with a valid session cookie next to it (the cookie is never used).
    let res = with_key(t, "GET", "/api/workspace", "arnotes_mcp_nope", Some(&admin), None).await;
    assert_eq!(res.status, StatusCode::UNAUTHORIZED);
    // A key of a member who left the workspace stops working.
    let member = t.member("Leaver", "leaver@keys.example", None);
    t.join(group, member, "Member");
    t.grant(project, member, "editor");
    let leaver = t.session(member, Some(group));
    let res = t.call("POST", "/api/mcp/tokens", Some(&leaver), Some(json!({"name": "x", "scopes": {"projects":"all","project_access":"write","notes":"none","notes_access":"read"}}))).await;
    let leaver_key = res.body["token"].as_str().unwrap().to_string();
    assert_eq!(with_key(t, "GET", "/api/workspace", &leaver_key, None, None).await.status, StatusCode::OK);
    assert_eq!(t.call("DELETE", &format!("/api/members/{member}"), Some(&admin), None).await.status, StatusCode::NO_CONTENT);
    assert_eq!(with_key(t, "GET", "/api/workspace", &leaver_key, None, None).await.status, StatusCode::UNAUTHORIZED);
}

#[tokio::test]
async fn agent_audit_fixes() {
    let t = &TestApp::new(142);
    let (group, _, admin, project) = t.workspace("agentfix").await;
    let row = |p: i64, m: i64| t.exec(|db| db.query_row("SELECT role FROM project_members WHERE project_id=? AND member_id=?", params![p, m], |r| r.get::<_, String>(0)).optional().unwrap());

    // Narrowing an agent covers archived projects too, so restoring one can't widen it again.
    let (id, key) = make_agent(t, &admin, agent_body("Claude", json!("all"), "write", true)).await;
    let secret = t.call("POST", "/api/projects", Some(&admin), Some(json!({"name":"Secret","description":"","color":"#ff6600","icon":"globe"}))).await.body["id"].as_i64().unwrap();
    assert_eq!(t.call("POST", &format!("/api/projects/{secret}/archive"), Some(&admin), None).await.status, StatusCode::OK);
    t.call("PUT", &format!("/api/agents/{id}"), Some(&admin), Some(agent_body("Claude", json!([project]), "read", true))).await;
    assert_eq!(row(secret, id), None);
    assert_eq!(t.call("POST", &format!("/api/projects/{secret}/restore"), Some(&admin), None).await.status, StatusCode::OK);
    let ws = with_key(t, "GET", "/api/workspace", &key, None, None).await;
    assert_eq!(ws.body["projects"].as_array().unwrap().len(), 1);

    // An agent limited to specific projects can't make workspace-wide changes.
    t.call("PUT", &format!("/api/agents/{id}"), Some(&admin), Some(agent_body("Claude", json!([project]), "write", true))).await;
    let res = with_key(t, "POST", "/api/labels", &key, None, Some(json!({"name": "x", "color": "#ff0000"}))).await;
    assert_eq!(res.status, StatusCode::FORBIDDEN, "{:?}", res.body);
    let res = with_key(t, "POST", "/api/projects", &key, None, Some(json!({"name":"Mine","description":"","color":"#ff6600","icon":"globe"}))).await;
    assert_eq!(res.status, StatusCode::FORBIDDEN);

    // A hidden agent may still take its own task; nobody else can hand it one.
    t.call("PUT", &format!("/api/agents/{id}"), Some(&admin), Some(agent_body("Claude", json!([project]), "write", false))).await;
    let res = with_key(t, "POST", "/api/tasks", &key, None, Some(json!({"project_id": project, "title": "Mine", "assignee_id": id}))).await;
    assert_eq!(res.status, StatusCode::OK, "{:?}", res.body);
    let res = t.call("POST", "/api/tasks", Some(&admin), Some(json!({"project_id": project, "title": "Theirs", "assignee_id": id}))).await;
    assert_eq!(res.status, StatusCode::BAD_REQUEST);
    // Saving a template from its task drops the hidden assignee instead of failing.
    let task = res_id(&with_key(t, "GET", "/api/workspace", &key, None, None).await, "Mine");
    let res = t.call("POST", &format!("/api/projects/{project}/templates"), Some(&admin), Some(json!({"name": "T", "task_id": task}))).await;
    assert_eq!(res.status, StatusCode::OK, "{:?}", res.body);

    // Nor can anyone else put it in a person property, or import tasks assigned to it by email.
    let field = t.call("POST", &format!("/api/projects/{project}/fields"), Some(&admin), Some(json!({"name": "Owner", "kind": "person"}))).await.body["id"].as_i64().unwrap();
    let res = t.call("PATCH", &format!("/api/tasks/{task}"), Some(&admin), Some(json!({"fields": {field.to_string(): id}}))).await;
    assert_eq!(res.status, StatusCode::BAD_REQUEST, "{:?}", res.body);
    let email: String = t.exec(|db| db.query_row("SELECT email FROM members WHERE id=?", [id], |r| r.get(0)).unwrap());
    let csv = format!("Title,Assignee\nImported,{email}\n");
    let res = t.call("POST", &format!("/api/projects/{project}/import"), Some(&admin), Some(json!({"csv": csv, "mapping": {"title": 0, "assignee": 1}}))).await;
    let assigned: i64 = t.exec(|db| db.query_row("SELECT COUNT(*) FROM tasks WHERE title='Imported' AND assignee_id=?", [id], |r| r.get(0)).unwrap());
    assert_eq!(res.status, StatusCode::OK, "{:?}", res.body);
    assert_eq!(assigned, 0, "import must not assign a hidden agent: {:?}", res.body);

    // A bearer token that isn't ours (an SSO proxy's) leaves the cookie session working.
    let res = with_key(t, "GET", "/api/workspace", "eyJhbGciOiJIUzI1NiJ9.proxy", Some(&admin), None).await;
    assert_eq!(res.status, StatusCode::OK);

    // Removed agents stay out of every workspace after a restart (no legacy fold-in).
    assert_eq!(t.call("DELETE", &format!("/api/agents/{id}"), Some(&admin), None).await.status, StatusCode::NO_CONTENT);
    let _ = t.restart();
    let (groups, memberships): (i64, i64) = t.exec(|db| (
        db.query_row("SELECT COUNT(*) FROM groups", [], |r| r.get(0)).unwrap(),
        db.query_row("SELECT COUNT(*) FROM group_members WHERE member_id=?", [id], |r| r.get(0)).unwrap(),
    ));
    assert_eq!((groups, memberships), (1, 0));
    let _ = group;
}

fn res_id(ws: &Res, title: &str) -> i64 {
    ws.body["tasks"].as_array().unwrap().iter().find(|t| t["title"] == title).unwrap()["id"].as_i64().unwrap()
}

#[tokio::test]
async fn api_keys_are_never_listed_and_mcp_keeps_its_client() {
    let t = &TestApp::new(143);
    let (_, _, admin, _) = t.workspace("agentkinds").await;
    let mut body = agent_body("Asana import", json!("all"), "write", true);
    body["kind"] = json!("api");
    let res = t.call("POST", "/api/agents", Some(&admin), Some(body)).await;
    assert_eq!((res.body["kind"].as_str(), res.body["client"].as_str(), res.body["listed"].as_bool()), (Some("api"), Some(""), Some(false)));
    let mut body = agent_body("Codex", json!("all"), "write", true);
    body["client"] = json!("codex");
    let res = t.call("POST", "/api/agents", Some(&admin), Some(body)).await;
    assert_eq!((res.body["kind"].as_str(), res.body["client"].as_str(), res.body["listed"].as_bool()), (Some("mcp"), Some("codex"), Some(true)));
    // An update that leaves kind/client out keeps the stored ones (an older client).
    let api_id: i64 = t.exec(|db| db.query_row("SELECT member_id FROM agents WHERE kind='api'", [], |r| r.get(0)).unwrap());
    let res = t.call("PUT", &format!("/api/agents/{api_id}"), Some(&admin), Some(json!({"name": "Asana import", "color": "#64748b", "listed": true, "projects": "all", "access": "write"}))).await;
    assert_eq!((res.body["kind"].as_str(), res.body["listed"].as_bool()), (Some("api"), Some(false)), "{:?}", res.body);
    let mut body = agent_body("Bad", json!("all"), "write", true);
    body["kind"] = json!("webhook");
    assert_eq!(t.call("POST", "/api/agents", Some(&admin), Some(body)).await.status, StatusCode::BAD_REQUEST);
}

#[tokio::test]
async fn api_keys_work_cross_origin_but_cookies_do_not() {
    let t = &TestApp::new(144);
    let (_, _, admin, project) = t.workspace("cors").await;
    let key = personal_key(t, &admin, json!({"projects":"all","project_access":"write","notes":"none","notes_access":"read"})).await;
    let asana = "https://app.asana.com";

    // Preflight: allowed for the key header, never with credentials.
    let pre = t.send(&t.app, Request::builder().method("OPTIONS").uri("/api/tasks").header("host", "localhost:3001").header("origin", asana)
        .header("access-control-request-method", "POST").header("access-control-request-headers", "authorization, content-type").body(Body::empty()).unwrap()).await;
    assert_eq!(pre.status, StatusCode::NO_CONTENT);
    assert_eq!(pre.headers.get("access-control-allow-origin").unwrap(), "*");
    assert!(pre.headers.get("access-control-allow-headers").unwrap().to_str().unwrap().contains("authorization"));
    assert!(pre.headers.get("access-control-allow-credentials").is_none());

    // A keyed write from another origin works (Markdown description converted) and is readable.
    let res = t.send(&t.app, Request::builder().method("POST").uri("/api/tasks").header("host", "localhost:3001").header("origin", asana)
        .header("authorization", format!("Bearer {key}")).header("content-type", "application/json")
        .body(Body::from(json!({"project_id": project, "title": "From Asana", "description_markdown": "Hello **world**\n\n- one\n- two"}).to_string())).unwrap()).await;
    assert_eq!(res.status, StatusCode::OK, "{:?}", res.body);
    assert_eq!(res.headers.get("access-control-allow-origin").unwrap(), "*");
    let desc = res.body["description"].as_str().unwrap();
    assert!(desc.contains("\"bold\"") && desc.contains("bulletList"), "{desc}");

    // The same write with the session cookie instead of a key is still refused cross-origin.
    let res = t.send(&t.app, Request::builder().method("POST").uri("/api/tasks").header("host", "localhost:3001").header("origin", asana)
        .header("cookie", &admin).header("content-type", "application/json")
        .body(Body::from(json!({"project_id": project, "title": "Nope"}).to_string())).unwrap()).await;
    assert_eq!(res.status, StatusCode::FORBIDDEN);
    assert!(res.headers.get("access-control-allow-origin").is_none());
}

#[tokio::test]
async fn creating_custom_properties_needs_the_key_permission() {
    let t = &TestApp::new(148);
    let (_, _, admin, project) = t.workspace("props").await;
    let field = json!({"name": "Branch", "kind": "text"});
    let fields_url = format!("/api/projects/{project}/fields");

    // Personal keys: off by default; with the permission the owner's admin rights apply.
    let plain = personal_key(t, &admin, json!({"projects":"all","project_access":"write","notes":"none","notes_access":"read"})).await;
    assert_eq!(with_key(t, "POST", &fields_url, &plain, None, Some(field.clone())).await.status, StatusCode::FORBIDDEN);
    let props = personal_key(t, &admin, json!({"projects":"all","project_access":"write","notes":"none","notes_access":"read","manage_properties":true})).await;
    let res = with_key(t, "POST", &fields_url, &props, None, Some(field.clone())).await;
    assert_eq!(res.status, StatusCode::OK, "{:?}", res.body);
    let id = res.body["id"].as_i64().unwrap();
    assert_eq!(with_key(t, "PUT", &format!("/api/fields/{id}"), &props, None, Some(json!({"name": "Git branch"}))).await.status, StatusCode::OK);
    assert_eq!(with_key(t, "DELETE", &format!("/api/fields/{id}"), &props, None, None).await.status, StatusCode::FORBIDDEN, "deleting is app-only");
    // Read-only keys can't hold the permission.
    let ro = personal_key(t, &admin, json!({"projects":"all","project_access":"read","notes":"none","notes_access":"read","manage_properties":true})).await;
    let list = t.call("GET", "/api/mcp/tokens", Some(&admin), None).await;
    assert!(list.body.as_array().unwrap().iter().all(|k| k["scopes"]["project_access"] == "write" || k["scopes"].get("manage_properties").is_none()));
    assert_eq!(with_key(t, "POST", &fields_url, &ro, None, Some(json!({"name": "X", "kind": "text"}))).await.status, StatusCode::FORBIDDEN);

    // Agents are project editors: only the permission lets them add properties.
    let (_, without) = make_agent(t, &admin, agent_body("Claude", json!("all"), "write", true)).await;
    assert_eq!(with_key(t, "POST", &fields_url, &without, None, Some(json!({"name": "A", "kind": "text"}))).await.status, StatusCode::FORBIDDEN);
    let mut body = agent_body("Codex", json!("all"), "write", true);
    body["manage_properties"] = json!(true);
    let res = t.call("POST", "/api/agents", Some(&admin), Some(body)).await;
    assert_eq!(res.body["manage_properties"], true);
    let (agent, with) = (res.body["id"].as_i64().unwrap(), res.body["token"].as_str().unwrap().to_string());
    let res = with_key(t, "POST", &fields_url, &with, None, Some(json!({"name": "Asana", "kind": "url"}))).await;
    assert_eq!(res.status, StatusCode::OK, "{:?}", res.body);
    // An update without the flag keeps it; read-only turns it off.
    let res = t.call("PUT", &format!("/api/agents/{agent}"), Some(&admin), Some(agent_body("Codex", json!("all"), "write", true))).await;
    assert_eq!(res.body["manage_properties"], true);
    let res = t.call("PUT", &format!("/api/agents/{agent}"), Some(&admin), Some(agent_body("Codex", json!("all"), "read", true))).await;
    assert_eq!(res.body["manage_properties"], false);
    assert_eq!(with_key(t, "POST", &fields_url, &with, None, Some(json!({"name": "B", "kind": "text"}))).await.status, StatusCode::FORBIDDEN);
}

#[tokio::test]
async fn agent_settings_reject_bad_input() {
    let t = &TestApp::new(145);
    let (group, _, admin, project) = t.workspace("agentbad").await;
    let admin = &admin;
    let create = |body: Value| async move { t.call("POST", "/api/agents", Some(admin), Some(body)).await };
    let bad = |mut body: Value, key: &str, value: Value| { body[key] = value; body };
    let base = agent_body("Bot", json!("all"), "write", true);

    for (key, value) in [
        ("name", json!("   ")), ("name", json!("x".repeat(61))), ("name", json!("tab\tname")),
        ("color", json!("red")), ("color", json!("#12345")), ("kind", json!("bot")), ("client", json!("gemini")),
        ("projects", json!([])), ("projects", json!([999_999])), ("projects", json!("some")), ("access", json!("admin")),
    ] {
        let res = create(bad(base.clone(), key, value.clone())).await;
        assert!(res.status.is_client_error(), "{key} = {value}: {:?}", res.body);
    }
    // Projects of another workspace or archived ones can't be picked.
    let (_, _, other_admin, foreign) = t.workspace("agentbad-other").await;
    assert_eq!(create(agent_body("Bot", json!([foreign]), "write", true)).await.status, StatusCode::BAD_REQUEST);
    let archived = t.call("POST", "/api/projects", Some(admin), Some(json!({"name":"Old","description":"","color":"#ff6600","icon":"globe"}))).await.body["id"].as_i64().unwrap();
    assert_eq!(t.call("POST", &format!("/api/projects/{archived}/archive"), Some(admin), None).await.status, StatusCode::OK);
    assert_eq!(create(agent_body("Bot", json!([archived]), "write", true)).await.status, StatusCode::BAD_REQUEST);
    assert_eq!(t.exec(|db| db.query_row("SELECT COUNT(*) FROM agents", [], |r| r.get::<_, i64>(0)).unwrap()), 0, "failed creates leave nothing behind");

    // Duplicate ids collapse; an API key is never listed; "no notes" can't carry note write access.
    let res = create(json!({"name": "Script", "color": "#64748b", "kind": "api", "listed": true, "projects": [project, project], "access": "write", "notes": "none", "notes_access": "write"})).await;
    assert_eq!(res.status, StatusCode::OK, "{:?}", res.body);
    assert_eq!((res.body["project_ids"].clone(), res.body["listed"].as_bool(), res.body["notes_access"].as_str(), res.body["client"].as_str()),
        (json!([project]), Some(false), Some("read"), Some("")));

    // Only workspace Admins manage agents; ids of people (not agents) are 404s.
    let member = t.member("Mia", "mia@agentbad.test", None);
    t.join(group, member, "Member");
    let mia = t.session(member, Some(group));
    assert_eq!(t.call("GET", "/api/agents", Some(&mia), None).await.status, StatusCode::FORBIDDEN);
    assert_eq!(t.call("POST", "/api/agents", Some(&mia), Some(base.clone())).await.status, StatusCode::FORBIDDEN);
    for (method, uri) in [("PUT", format!("/api/agents/{member}")), ("DELETE", format!("/api/agents/{member}")), ("POST", format!("/api/agents/{member}/key"))] {
        let res = t.call(method, &uri, Some(admin), if method == "PUT" { Some(base.clone()) } else { None }).await;
        assert_eq!(res.status, StatusCode::NOT_FOUND, "{method} {uri}: {:?}", res.body);
    }
    // ... and an agent of another workspace is a 404 too.
    let other = t.call("POST", "/api/agents", Some(&other_admin), Some(base.clone())).await.body["id"].as_i64().unwrap();
    assert_eq!(t.call("PUT", &format!("/api/agents/{other}"), Some(admin), Some(base.clone())).await.status, StatusCode::NOT_FOUND);
    assert_eq!(t.call("DELETE", &format!("/api/agents/{other}"), Some(admin), None).await.status, StatusCode::NOT_FOUND);

    // Up to 20 per workspace; removing one frees a slot.
    let mut last = 0;
    for i in 1..20 { last = make_agent(t, admin, agent_body(&format!("Bot {i}"), json!("all"), "read", false)).await.0; }
    let res = create(base.clone()).await;
    assert_eq!(res.status, StatusCode::BAD_REQUEST, "{:?}", res.body);
    assert_eq!(t.call("DELETE", &format!("/api/agents/{last}"), Some(admin), None).await.status, StatusCode::NO_CONTENT);
    assert_eq!(create(base).await.status, StatusCode::OK);
    // A removed agent's id is gone for good (no update, no key).
    assert_eq!(t.call("POST", &format!("/api/agents/{last}/key"), Some(admin), None).await.status, StatusCode::NOT_FOUND);
}

#[tokio::test]
async fn agent_settings_changes_reach_the_live_key() {
    let t = &TestApp::new(146);
    let (_, _, admin, project) = t.workspace("agentlive").await;
    let (id, key) = make_agent(t, &admin, agent_body("Claude", json!("all"), "write", true)).await;
    let write = || async { with_key(t, "POST", "/api/tasks", &key, None, Some(json!({"project_id": project, "title": "By key"}))).await.status };
    assert_eq!(write().await, StatusCode::OK);

    // Read-only: the same key stops writing at once; back to edit: it writes again.
    t.call("PUT", &format!("/api/agents/{id}"), Some(&admin), Some(agent_body("Claude", json!("all"), "read", true))).await;
    assert_eq!(write().await, StatusCode::FORBIDDEN);
    let role = |p: i64| -> String { t.exec(|db| db.query_row("SELECT role FROM project_members WHERE project_id=? AND member_id=?", params![p, id], |r| r.get(0)).unwrap()) };
    assert_eq!(role(project), "viewer");
    t.call("PUT", &format!("/api/agents/{id}"), Some(&admin), Some(agent_body("Claude", json!("all"), "write", true))).await;
    assert_eq!(write().await, StatusCode::OK);

    // A project the agent created stays admin while it may edit (sync never demotes it to editor).
    let own = with_key(t, "POST", "/api/projects", &key, None, Some(json!({"name":"Agent's","description":"","color":"#ff6600","icon":"globe"}))).await;
    assert_eq!(own.status, StatusCode::OK, "{:?}", own.body);
    let own = own.body["id"].as_i64().unwrap();
    t.call("PUT", &format!("/api/agents/{id}"), Some(&admin), Some(agent_body("Claude 2", json!("all"), "write", true))).await;
    assert_eq!(role(own), "admin");
    // Renaming reaches the snapshot (authorship).
    let ws = t.call("GET", "/api/workspace", Some(&admin), None).await;
    assert!(ws.body["members"].as_array().unwrap().iter().any(|m| m["id"] == id && m["name"] == "Claude 2"));

    // Hidden while it still holds tasks: they stay assigned, it stays in the snapshot as hidden.
    let task = with_key(t, "POST", "/api/tasks", &key, None, Some(json!({"project_id": project, "title": "Mine", "assignee_id": id}))).await.body["id"].as_i64().unwrap();
    t.call("PUT", &format!("/api/agents/{id}"), Some(&admin), Some(agent_body("Claude 2", json!("all"), "write", false))).await;
    let ws = t.call("GET", "/api/workspace", Some(&admin), None).await;
    let me = ws.body["members"].as_array().unwrap().iter().find(|m| m["id"] == id).unwrap().clone();
    assert_eq!((me["agent"].as_bool(), me["hidden"].as_bool()), (Some(true), Some(true)));
    assert!(ws.body["tasks"].as_array().unwrap().iter().any(|x| x["id"] == task && x["assignee_id"] == id));
    // Others may still edit the task, resending the existing assignee (not a new assignment).
    let res = t.call("PATCH", &format!("/api/tasks/{task}"), Some(&admin), Some(json!({"title": "Renamed", "assignee_id": id}))).await;
    assert_eq!(res.status, StatusCode::OK, "{:?}", res.body);

    // A copy is a new assignment: duplicating its task drops the hidden agent as assignee and person
    // value (the agent's own copy keeps both).
    let field = t.call("POST", &format!("/api/projects/{project}/fields"), Some(&admin), Some(json!({"name": "Owner", "kind": "person"}))).await.body["id"].as_i64().unwrap();
    let res = with_key(t, "PATCH", &format!("/api/tasks/{task}"), &key, None, Some(json!({"fields": {field.to_string(): id}}))).await;
    assert_eq!(res.status, StatusCode::OK, "{:?}", res.body);
    let copy = t.call("POST", &format!("/api/tasks/{task}/duplicate"), Some(&admin), Some(json!({}))).await;
    assert_eq!(copy.status, StatusCode::OK, "{:?}", copy.body);
    assert_eq!((copy.body["task"]["assignee_id"].clone(), copy.body["task"]["fields"].get(field.to_string())), (Value::Null, None), "{:?}", copy.body);
    let own_copy = with_key(t, "POST", &format!("/api/tasks/{task}/duplicate"), &key, None, Some(json!({}))).await;
    assert_eq!((own_copy.body["task"]["assignee_id"].clone(), own_copy.body["task"]["fields"][field.to_string()].clone()), (json!(id), json!(id)), "{:?}", own_copy.body);
}

#[tokio::test]
async fn description_markdown_edge_cases() {
    let t = &TestApp::new(147);
    let (_, _, admin, project) = t.workspace("descmd").await;
    let create = |body: Value| { let admin = admin.clone(); async move { t.call("POST", "/api/tasks", Some(&admin), Some(body)).await } };

    // Works for cookie sessions too; an explicit description wins; empty / whitespace Markdown is fine.
    let res = create(json!({"project_id": project, "title": "Md", "description_markdown": "# Heading\n\n| a | b |\n|---|---|\n| 1 | 2 |"})).await;
    assert_eq!(res.status, StatusCode::OK, "{:?}", res.body);
    let desc = res.body["description"].as_str().unwrap();
    assert!(desc.contains("heading") && !desc.contains("\"table\""), "task descriptions have no tables: {desc}");
    let doc = json!({"type": "doc", "content": [{"type": "paragraph", "content": [{"type": "text", "text": "Rich"}]}]}).to_string();
    let res = create(json!({"project_id": project, "title": "Both", "description": doc, "description_markdown": "**ignored**"})).await;
    assert_eq!(res.body["description"].as_str(), Some(doc.as_str()));
    for md in ["", "   \n\n  "] {
        let res = create(json!({"project_id": project, "title": "Blank", "description_markdown": md})).await;
        assert_eq!(res.status, StatusCode::OK, "{md:?}: {:?}", res.body);
    }
    // Raw HTML / script stays text; oversize input is refused before anything is written.
    let res = create(json!({"project_id": project, "title": "Html", "description_markdown": "<script>alert(1)</script> [x](javascript:alert(1))"})).await;
    assert_eq!(res.status, StatusCode::OK, "{:?}", res.body);
    let desc = res.body["description"].as_str().unwrap();
    assert!(!desc.contains("\"href\"") && desc.contains("<script>"), "plain text, never a link or markup: {desc}");
    let res = create(json!({"project_id": project, "title": "Huge", "description_markdown": "a".repeat(100_001)})).await;
    assert_eq!(res.status, StatusCode::BAD_REQUEST);
    let res = create(json!({"project_id": project, "title": "Wrong type", "description_markdown": 42})).await;
    assert!(res.status.is_client_error());
    let huge: i64 = t.exec(|db| db.query_row("SELECT COUNT(*) FROM tasks WHERE title IN ('Huge', 'Wrong type')", [], |r| r.get(0)).unwrap());
    assert_eq!(huge, 0);
}
