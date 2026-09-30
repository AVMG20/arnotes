// Security audit regressions: workspace isolation of body ids, Client roster visibility, moved
// tasks, watcher writes, MCP tokens after a password change, search output and relation activity.
use super::*;

/// Two workspaces, each with an Admin and a project: (group, admin cookie, project) ×2.
async fn two_workspaces(t: &TestApp, tag: &str) -> ((i64, i64, String, i64), (i64, i64, String, i64)) {
    (t.workspace(&format!("{tag}-a")).await, t.workspace(&format!("{tag}-b")).await)
}

#[tokio::test]
async fn body_ids_of_another_workspace_are_404_not_400() {
    let t = &TestApp::new(252);
    let ((_, _, a, pa), (_, _, b, pb)) = two_workspaces(t, "oracle").await;
    // Objects in workspace B: a state, a field, a task and a cycle.
    let state_b = t.call("POST", &format!("/api/projects/{pb}/states"), Some(&b), Some(json!({"name":"QA","category":"started"}))).await;
    assert_eq!(state_b.status, StatusCode::OK, "{:?}", state_b.body);
    let field_b = t.call("POST", &format!("/api/projects/{pb}/fields"), Some(&b), Some(json!({"name":"Size","kind":"text"}))).await;
    assert_eq!(field_b.status, StatusCode::OK, "{:?}", field_b.body);
    let task_b = t.task(&b, pb, "Theirs").await;
    let cycle_b = t.call("POST", &format!("/api/projects/{pb}/cycles"), Some(&b), Some(json!({"name":"Sprint 1","start_date":"2030-01-01","end_date":"2030-01-14"}))).await;
    assert_eq!(cycle_b.status, StatusCode::OK, "{:?}", cycle_b.body);
    let (sid, fid, tid, cid) = (state_b.body["id"].as_i64().unwrap(), field_b.body["id"].as_i64().unwrap(), task_b["id"].as_i64().unwrap(), cycle_b.body["id"].as_i64().unwrap());
    let task_a = t.task(&a, pa, "Mine").await;
    let ta = task_a["id"].as_i64().unwrap();

    // Workspace A referencing them: indistinguishable from ids that do not exist.
    for (what, body) in [
        ("state", json!({"project_id":pa,"title":"x","state_id":sid})),
        ("field", json!({"project_id":pa,"title":"x","fields":{fid.to_string():"v"}})),
        ("parent", json!({"project_id":pa,"title":"x","parent_id":tid})),
    ] {
        let res = t.call("POST", "/api/tasks", Some(&a), Some(body)).await;
        assert_eq!(res.status, StatusCode::NOT_FOUND, "create with foreign {what}: {:?}", res.body);
    }
    for (what, body) in [
        ("state", json!({"state_id":sid})), ("field", json!({"fields":{fid.to_string():"v"}})), ("parent", json!({"parent_id":tid})),
    ] {
        let res = t.call("PATCH", &format!("/api/tasks/{ta}"), Some(&a), Some(body)).await;
        assert_eq!(res.status, StatusCode::NOT_FOUND, "patch with foreign {what}: {:?}", res.body);
    }
    let res = t.call("POST", "/api/tasks", Some(&a), Some(json!({"project_id":pa,"title":"x","cycle_id":cid}))).await;
    assert_eq!((res.status, res.body["error"].as_str()), (StatusCode::BAD_REQUEST, Some("Unknown cycle")), "foreign cycle reads like an unknown one");
    let res = t.call("POST", "/api/tasks", Some(&a), Some(json!({"project_id":pa,"title":"x","cycle_id":cid + 1000}))).await;
    assert_eq!((res.status, res.body["error"].as_str()), (StatusCode::BAD_REQUEST, Some("Unknown cycle")));

    // Same workspace, other project: still the helpful 400.
    let res = t.call("POST", "/api/projects", Some(&a), Some(json!({"name":"Second","description":"","color":"#112233","icon":"globe"}))).await;
    let pa2 = res.body["id"].as_i64().unwrap();
    let state_a2 = t.call("POST", &format!("/api/projects/{pa2}/states"), Some(&a), Some(json!({"name":"QA","category":"started"}))).await;
    let res = t.call("PATCH", &format!("/api/tasks/{ta}"), Some(&a), Some(json!({"state_id":state_a2.body["id"]}))).await;
    assert_eq!((res.status, res.body["error"].as_str()), (StatusCode::BAD_REQUEST, Some("State does not belong to this project")));
}

#[tokio::test]
async fn clients_only_see_the_people_on_their_projects_and_no_emails() {
    let t = &TestApp::new(252);
    let (group, admin_id, admin, p1) = t.workspace("roster").await;
    let res = t.call("POST", "/api/projects", Some(&admin), Some(json!({"name":"Internal","description":"","color":"#112233","icon":"globe"}))).await;
    let p2 = res.body["id"].as_i64().unwrap();
    let client = t.member("Client Cara", "cara@client.example", None);
    let peer = t.member("Peer Pat", "pat@example.com", None);
    let other_client = t.member("Other Client", "other@client.example", None);
    let hidden_employee = t.member("Hidden Hank", "hank@example.com", None);
    let assignee = t.member("Assignee Al", "al@example.com", None);
    t.join(group, client, "Client"); t.join(group, peer, "Member"); t.join(group, other_client, "Client");
    t.join(group, hidden_employee, "Member"); t.join(group, assignee, "Member");
    t.grant(p1, client, "viewer"); t.grant(p1, peer, "editor"); t.grant(p1, assignee, "editor");
    t.grant(p2, other_client, "viewer"); t.grant(p2, hidden_employee, "editor");
    let task = t.task(&admin, p1, "Assigned").await;
    let res = t.call("PATCH", &format!("/api/tasks/{}", task["id"]), Some(&admin), Some(json!({"assignee_id":assignee}))).await;
    assert_eq!(res.status, StatusCode::OK, "{:?}", res.body);
    // The assignee then loses access: existing assignments are kept, so Clients still learn the name.
    assert_eq!(t.call("DELETE", &format!("/api/projects/{p1}/members/{assignee}"), Some(&admin), None).await.status, StatusCode::NO_CONTENT);

    let cookie = t.session(client, Some(group));
    let res = t.call("GET", "/api/workspace", Some(&cookie), None).await;
    assert_eq!(res.status, StatusCode::OK, "{:?}", res.body);
    let members = res.body["members"].as_array().unwrap();
    let mut ids: Vec<i64> = members.iter().map(|m| m["id"].as_i64().unwrap()).collect();
    ids.sort();
    let mut expected = vec![admin_id, client, peer, assignee];
    expected.sort();
    assert_eq!(ids, expected, "admin (implicit member), self, project peers and the assignee only: {members:?}");
    for m in members {
        let own = m["id"].as_i64() == Some(client);
        assert_eq!(m["email"].as_str().unwrap().is_empty(), !own, "only the Client's own email is present: {m}");
    }
    assert!(res.body["project_members"].as_array().unwrap().iter().all(|pm| pm["project_id"].as_i64() == Some(p1)));

    // Employees still get the whole roster with emails.
    let res = t.call("GET", "/api/workspace", Some(&admin), None).await;
    let members = res.body["members"].as_array().unwrap();
    assert_eq!(members.len(), 6);
    assert!(members.iter().all(|m| !m["email"].as_str().unwrap().is_empty()));
}

#[tokio::test]
async fn moving_a_task_drops_an_assignee_without_access_to_the_destination() {
    let t = &TestApp::new(252);
    let (group, _, admin, p1) = t.workspace("move").await;
    let res = t.call("POST", "/api/projects", Some(&admin), Some(json!({"name":"Dest","description":"","color":"#112233","icon":"globe"}))).await;
    let p2 = res.body["id"].as_i64().unwrap();
    let kept = t.member("Kept", "kept@example.com", None);
    let dropped = t.member("Dropped", "dropped@example.com", None);
    t.join(group, kept, "Member"); t.join(group, dropped, "Member");
    t.grant(p1, kept, "editor"); t.grant(p1, dropped, "editor"); t.grant(p2, kept, "editor");
    let parent = t.task(&admin, p1, "Parent").await;
    let pid = parent["id"].as_i64().unwrap();
    let res = t.call("POST", "/api/tasks", Some(&admin), Some(json!({"project_id":p1,"title":"Child","parent_id":pid,"assignee_id":dropped}))).await;
    assert_eq!(res.status, StatusCode::OK, "{:?}", res.body);
    let child = res.body["id"].as_i64().unwrap();
    assert_eq!(t.call("PATCH", &format!("/api/tasks/{pid}"), Some(&admin), Some(json!({"assignee_id":kept}))).await.status, StatusCode::OK);

    let res = t.call("PATCH", &format!("/api/tasks/{pid}"), Some(&admin), Some(json!({"project_id":p2}))).await;
    assert_eq!(res.status, StatusCode::OK, "{:?}", res.body);
    assert_eq!(res.body["assignee_id"].as_i64(), Some(kept), "an assignee with access to the destination stays");
    let assignee: Option<i64> = t.exec(|db| db.query_row("SELECT assignee_id FROM tasks WHERE id=?", [child], |r| r.get(0)).unwrap());
    assert_eq!(assignee, None, "a sub-task's assignee without access to the destination is dropped");
    let res = t.call("PATCH", &format!("/api/tasks/{pid}"), Some(&admin), Some(json!({"project_id":p1,"assignee_id":dropped}))).await;
    assert_eq!(res.status, StatusCode::OK, "explicit assignee with access: {:?}", res.body);
    let res = t.call("PATCH", &format!("/api/tasks/{pid}"), Some(&admin), Some(json!({"project_id":p2}))).await;
    assert_eq!((res.status, res.body["assignee_id"].as_i64()), (StatusCode::OK, None), "the moved task's own assignee is dropped when they can't see the destination");
}

#[tokio::test]
async fn unwatching_someone_requires_their_project_access() {
    let t = &TestApp::new(252);
    let ((group_a, _, a, pa), (_, stranger, _, _)) = two_workspaces(t, "watch").await;
    let editor = t.member("Ed", "ed-watch@example.com", None);
    t.join(group_a, editor, "Member"); t.grant(pa, editor, "editor");
    let task = t.task(&a, pa, "Watched").await;
    let id = task["id"].as_i64().unwrap();
    let ed = t.session(editor, Some(group_a));
    for (method, who) in [("DELETE", stranger), ("PUT", stranger), ("DELETE", 999_999)] {
        let res = t.call(method, &format!("/api/tasks/{id}/watchers/{who}"), Some(&ed), None).await;
        assert_eq!(res.status, StatusCode::BAD_REQUEST, "{method} for {who}: {:?}", res.body);
    }
    let rows: i64 = t.exec(|db| db.query_row("SELECT COUNT(*) FROM task_watchers WHERE member_id=?", [stranger], |r| r.get(0)).unwrap());
    assert_eq!(rows, 0, "no watcher row is ever written for someone outside the workspace");
    // Own subscription and a project member's still work both ways.
    assert_eq!(t.call("DELETE", &format!("/api/tasks/{id}/watchers/{editor}"), Some(&ed), None).await.status, StatusCode::OK);
    assert_eq!(t.call("PUT", &format!("/api/tasks/{id}/watchers/{editor}"), Some(&a), None).await.status, StatusCode::OK);
    assert_eq!(t.call("DELETE", &format!("/api/tasks/{id}/watchers/{editor}"), Some(&a), None).await.status, StatusCode::OK);
}

#[tokio::test]
async fn password_change_revokes_mcp_tokens_and_the_list_spans_workspaces() {
    let t = &TestApp::new(253);
    let group_a = t.group("Alpha");
    let group_b = t.group("Beta");
    let me = t.member("Mia", "mia@example.com", Some("correct horse"));
    t.join(group_a, me, "Admin"); t.join(group_b, me, "Member");
    let in_a = t.session(me, Some(group_a));
    let in_b = t.session(me, Some(group_b));
    let scopes = json!({"projects":"all","project_access":"read","notes":"none","notes_access":"read"});
    let res = t.call("POST", "/api/mcp/tokens", Some(&in_a), Some(json!({"name":"laptop","scopes":scopes}))).await;
    assert_eq!(res.status, StatusCode::OK, "{:?}", res.body);
    let token = res.body["token"].as_str().unwrap().to_string();
    assert_eq!((res.body["group_id"].as_i64(), res.body["group_name"].as_str()), (Some(group_a), Some("Alpha")));

    // Visible (and revocable) from the other workspace too.
    let res = t.call("GET", "/api/mcp/tokens", Some(&in_b), None).await;
    let list = res.body.as_array().unwrap();
    assert_eq!((list.len(), list[0]["group_name"].as_str()), (1, Some("Alpha")), "{:?}", res.body);

    let auth = format!("Bearer {token}");
    let req = |body: Value| Request::builder().method("POST").uri("/mcp").header("host", "localhost:3001").header("content-type", "application/json").header("authorization", &auth).body(Body::from(body.to_string())).unwrap();
    let ping = json!({"jsonrpc":"2.0","id":1,"method":"ping","params":{}});
    assert_eq!(t.send(&t.app, req(ping.clone())).await.status, StatusCode::OK);

    let res = t.call("PUT", "/api/me/password", Some(&in_a), Some(json!({"current":"correct horse","new":"brand new password"}))).await;
    assert_eq!(res.status, StatusCode::NO_CONTENT, "{:?}", res.body);
    assert_eq!(t.send(&t.app, req(ping)).await.status, StatusCode::UNAUTHORIZED, "a bearer token must not outlive the password it was created under");
    assert_eq!(t.call("GET", "/api/mcp/tokens", Some(&in_a), None).await.body.as_array().unwrap().len(), 0);
}

#[tokio::test]
async fn mcp_batches_are_rate_limited_per_message() {
    let t = &TestApp::new(253);
    let (_, _, admin, _) = t.workspace("mcpbatch").await;
    let scopes = json!({"projects":"all","project_access":"read","notes":"none","notes_access":"read"});
    let res = t.call("POST", "/api/mcp/tokens", Some(&admin), Some(json!({"name":"batch","scopes":scopes}))).await;
    let token = res.body["token"].as_str().unwrap().to_string();
    let auth = format!("Bearer {token}");
    let batch: Vec<Value> = (0..20).map(|i| json!({"jsonrpc":"2.0","id":i,"method":"ping","params":{}})).collect();
    let mut statuses = Vec::new();
    for _ in 0..8 { // 8 × 20 = 160 messages > the 120 burst
        let req = Request::builder().method("POST").uri("/mcp").header("host", "localhost:3001").header("content-type", "application/json").header("authorization", &auth).body(Body::from(Value::Array(batch.clone()).to_string())).unwrap();
        statuses.push(t.send(&t.app, req).await.status);
    }
    assert!(statuses.contains(&StatusCode::TOO_MANY_REQUESTS), "{statuses:?}");
}

#[tokio::test]
async fn search_hits_carry_no_score_and_relation_activity_names_no_foreign_project() {
    let t = &TestApp::new(254);
    let (group, _, admin, p1) = t.workspace("relact").await;
    let res = t.call("POST", "/api/projects", Some(&admin), Some(json!({"name":"Secret Client","description":"","color":"#112233","icon":"globe","identifier":"ACME"}))).await;
    let p2 = res.body["id"].as_i64().unwrap();
    let a = t.task(&admin, p1, "Visible zebra task").await;
    let b = t.task(&admin, p2, "Hidden task").await;
    let (ida, idb) = (a["id"].as_i64().unwrap(), b["id"].as_i64().unwrap());
    let res = t.call("POST", &format!("/api/tasks/{ida}/relations"), Some(&admin), Some(json!({"related_id":idb,"kind":"blocked_by"}))).await;
    assert_eq!(res.status, StatusCode::OK, "{:?}", res.body);
    let viewer = t.member("View", "view-relact@example.com", None);
    t.join(group, viewer, "Client"); t.grant(p1, viewer, "viewer");
    let cookie = t.session(viewer, Some(group));
    let res = t.call("GET", &format!("/api/tasks/{ida}/activity"), Some(&cookie), None).await;
    assert_eq!(res.status, StatusCode::OK);
    let text = res.body.to_string();
    assert!(text.contains("blocked by a task in another project"), "{text}");
    assert!(!text.contains("ACME"), "the other project's identifier must not appear: {text}");
    // Same-project relations keep the handy keys.
    let c = t.task(&admin, p1, "Sibling").await;
    let res = t.call("POST", &format!("/api/tasks/{ida}/relations"), Some(&admin), Some(json!({"related_id":c["id"],"kind":"relates_to"}))).await;
    assert_eq!(res.status, StatusCode::OK, "{:?}", res.body);
    let text = t.call("GET", &format!("/api/tasks/{ida}/activity"), Some(&cookie), None).await.body.to_string();
    let key_c: String = t.exec(|db| db.query_row("SELECT p.identifier||'-'||t.seq FROM tasks t JOIN projects p ON p.id=t.project_id WHERE t.id=?", [c["id"].as_i64().unwrap()], |r| r.get(0)).unwrap());
    assert!(text.contains(&format!("related task {key_c}")), "{text}");

    let res = t.call("GET", "/api/search?q=zebra", Some(&cookie), None).await;
    assert_eq!(res.status, StatusCode::OK, "{:?}", res.body);
    let hits = res.body["hits"].as_array().unwrap();
    assert_eq!(hits.len(), 1, "{:?}", res.body);
    assert!(hits[0].get("score").is_none(), "no ranking score in the output: {:?}", hits[0]);
}
