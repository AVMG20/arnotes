// Integration tests for cycles + estimates (included from integration_tests.rs).
use super::*;

#[tokio::test]
async fn cycles_permissions_and_assignment() {
    let t = &TestApp::new(40);
    let (group, _, admin, project) = t.workspace("cycles").await;
    let mk = |name: &str, role: &str| { let id = t.member(name, &format!("{name}@cycles.example"), None); t.join(group, id, role); (id, t.session(id, Some(group))) };
    let (viewer, viewer_cookie) = mk("viewer", "Member");
    let (editor, editor_cookie) = mk("editor", "Member");
    let (_, outsider_cookie) = mk("outsider", "Member");
    t.grant(project, viewer, "viewer");
    t.grant(project, editor, "editor");

    let body = json!({"name":"Sprint 1","start_date":"2026-09-01","end_date":"2026-09-14"});
    let uri = format!("/api/projects/{project}/cycles");
    assert_eq!(t.call("POST", &uri, Some(&viewer_cookie), Some(body.clone())).await.status, StatusCode::FORBIDDEN);
    assert_eq!(t.call("POST", &uri, Some(&outsider_cookie), Some(body.clone())).await.status, StatusCode::NOT_FOUND);
    let bad = json!({"name":"Backwards","start_date":"2026-09-14","end_date":"2026-09-01"});
    assert_eq!(t.call("POST", &uri, Some(&editor_cookie), Some(bad)).await.status, StatusCode::BAD_REQUEST);
    let res = t.call("POST", &uri, Some(&editor_cookie), Some(body)).await;
    assert_eq!(res.status, StatusCode::OK, "{:?}", res.body);
    let s1 = res.body["id"].as_i64().unwrap();
    let s2 = t.call("POST", &uri, Some(&admin), Some(json!({"name":"Sprint 2","start_date":"2026-09-15","end_date":"2026-09-28"}))).await.body["id"].as_i64().unwrap();

    // Rename: editor ok, viewer not.
    assert_eq!(t.call("PUT", &format!("/api/cycles/{s1}"), Some(&viewer_cookie), Some(json!({"name":"x"}))).await.status, StatusCode::FORBIDDEN);
    let res = t.call("PUT", &format!("/api/cycles/{s1}"), Some(&editor_cookie), Some(json!({"name":"Sprint one"}))).await;
    assert_eq!((res.status, res.body["name"].as_str()), (StatusCode::OK, Some("Sprint one")));

    // Assign tasks via PATCH; a cycle of another project is rejected.
    let a = t.task(&admin, project, "A").await["id"].as_i64().unwrap();
    let b = t.task(&admin, project, "B").await["id"].as_i64().unwrap();
    let other = t.call("POST", "/api/projects", Some(&admin), Some(json!({"name":"Other","description":"","color":"#ff6600","icon":"globe"}))).await.body["id"].as_i64().unwrap();
    let foreign = t.call("POST", &format!("/api/projects/{other}/cycles"), Some(&admin), Some(json!({"name":"F","start_date":"2026-09-01","end_date":"2026-09-02"}))).await.body["id"].as_i64().unwrap();
    let res = t.call("PATCH", &format!("/api/tasks/{a}"), Some(&editor_cookie), Some(json!({"cycle_id":foreign}))).await;
    assert_eq!(res.status, StatusCode::BAD_REQUEST, "cross-project cycle: {:?}", res.body);
    let res = t.call("POST", "/api/tasks", Some(&admin), Some(json!({"project_id":project,"title":"C","cycle_id":foreign}))).await;
    assert_eq!(res.status, StatusCode::BAD_REQUEST, "cross-project cycle on create");
    for id in [a, b] {
        let res = t.call("PATCH", &format!("/api/tasks/{id}"), Some(&editor_cookie), Some(json!({"cycle_id":s1}))).await;
        assert_eq!((res.status, res.body["cycle_id"].as_i64()), (StatusCode::OK, Some(s1)), "{:?}", res.body);
    }
    // Snapshot carries cycles and scales.
    let ws = t.call("GET", "/api/workspace", Some(&viewer_cookie), None).await;
    assert_eq!(ws.body["cycles"].as_array().unwrap().len(), 2, "only cycles of visible projects");
    assert_eq!(ws.body["estimate_scales"][project.to_string()].as_str(), Some("off"));

    // Complete: done tasks stay, unfinished ones move to Sprint 2.
    t.call("PATCH", &format!("/api/tasks/{a}"), Some(&admin), Some(json!({"status":"done"}))).await;
    assert_eq!(t.call("POST", &format!("/api/cycles/{s1}/complete"), Some(&viewer_cookie), Some(json!({}))).await.status, StatusCode::FORBIDDEN);
    assert_eq!(t.call("POST", &format!("/api/cycles/{s1}/complete"), Some(&editor_cookie), Some(json!({"move_to":foreign}))).await.status, StatusCode::BAD_REQUEST);
    let res = t.call("POST", &format!("/api/cycles/{s1}/complete"), Some(&editor_cookie), Some(json!({"move_to":s2}))).await;
    assert_eq!(res.status, StatusCode::OK, "{:?}", res.body);
    assert_eq!(res.body["moved"].as_i64(), Some(1));
    assert!(res.body["cycle"]["completed_at"].is_string());
    let cycle_of = |id: i64| t.exec(|db| db.query_row("SELECT cycle_id FROM tasks WHERE id=?", [id], |r| r.get::<_, Option<i64>>(0)).unwrap());
    assert_eq!((cycle_of(a), cycle_of(b)), (Some(s1), Some(s2)));
    assert_eq!(t.call("POST", &format!("/api/cycles/{s1}/complete"), Some(&editor_cookie), Some(json!({}))).await.status, StatusCode::BAD_REQUEST, "already completed");
    let res = t.call("PATCH", &format!("/api/tasks/{b}"), Some(&editor_cookie), Some(json!({"cycle_id":s1}))).await;
    assert_eq!(res.status, StatusCode::BAD_REQUEST, "completed cycles take no new tasks");

    // Moving a task to another project drops its cycle.
    let res = t.call("PATCH", &format!("/api/tasks/{b}"), Some(&admin), Some(json!({"project_id":other}))).await;
    assert_eq!((res.status, res.body["cycle_id"].is_null()), (StatusCode::OK, true), "{:?}", res.body);

    // Delete: admin only; tasks are detached.
    assert_eq!(t.call("DELETE", &format!("/api/cycles/{s1}"), Some(&editor_cookie), None).await.status, StatusCode::FORBIDDEN);
    assert_eq!(t.call("DELETE", &format!("/api/cycles/{s1}"), Some(&admin), None).await.status, StatusCode::NO_CONTENT);
    assert_eq!(cycle_of(a), None);
}

#[tokio::test]
async fn estimates_follow_the_project_scale() {
    let t = &TestApp::new(41);
    let (group, _, admin, project) = t.workspace("estimates").await;
    let editor = t.member("ed", "ed@estimates.example", None);
    t.join(group, editor, "Member");
    t.grant(project, editor, "editor");
    let editor_cookie = t.session(editor, Some(group));
    let task = t.task(&admin, project, "Estimate me").await["id"].as_i64().unwrap();
    let admin_ref = &admin;
    let patch = |est: Value| async move { t.call("PATCH", &format!("/api/tasks/{task}"), Some(admin_ref), Some(json!({"estimate":est}))).await };

    assert_eq!(patch(json!(3)).await.status, StatusCode::BAD_REQUEST, "scale off by default");
    let scale_uri = format!("/api/projects/{project}/estimates");
    assert_eq!(t.call("PUT", &scale_uri, Some(&editor_cookie), Some(json!({"scale":"points"}))).await.status, StatusCode::FORBIDDEN, "project admin only");
    assert_eq!(t.call("PUT", &scale_uri, Some(&admin), Some(json!({"scale":"fibonacci"}))).await.status, StatusCode::BAD_REQUEST);
    assert_eq!(t.call("PUT", &scale_uri, Some(&admin), Some(json!({"scale":"points"}))).await.status, StatusCode::OK);

    assert_eq!(patch(json!(4)).await.status, StatusCode::BAD_REQUEST, "not a point value");
    assert_eq!(patch(json!(2.5)).await.status, StatusCode::BAD_REQUEST);
    assert_eq!(patch(json!("5")).await.status, StatusCode::BAD_REQUEST);
    let res = patch(json!(8)).await;
    assert_eq!((res.status, res.body["estimate"].as_i64()), (StatusCode::OK, Some(8)));
    let res = patch(Value::Null).await;
    assert_eq!((res.status, res.body["estimate"].is_null()), (StatusCode::OK, true));

    t.call("PUT", &scale_uri, Some(&admin), Some(json!({"scale":"linear"}))).await;
    assert_eq!(patch(json!(11)).await.status, StatusCode::BAD_REQUEST);
    assert_eq!(patch(json!(4)).await.body["estimate"].as_i64(), Some(4));
    // Create with an estimate; an invalid one is refused.
    let res = t.call("POST", "/api/tasks", Some(&admin), Some(json!({"project_id":project,"title":"x","estimate":7}))).await;
    assert_eq!((res.status, res.body["estimate"].as_i64()), (StatusCode::OK, Some(7)));
    let res = t.call("POST", "/api/tasks", Some(&admin), Some(json!({"project_id":project,"title":"x","estimate":-1}))).await;
    assert_eq!(res.status, StatusCode::BAD_REQUEST);
    // Other PATCHes leave a value that no longer fits the scale alone.
    t.call("PUT", &scale_uri, Some(&admin), Some(json!({"scale":"points"}))).await;
    let res = t.call("PATCH", &format!("/api/tasks/{task}"), Some(&admin), Some(json!({"priority":"high"}))).await;
    assert_eq!((res.status, res.body["estimate"].as_i64()), (StatusCode::OK, Some(4)));
    // Moving to a project with estimates off drops it.
    let other = t.call("POST", "/api/projects", Some(&admin), Some(json!({"name":"Other","description":"","color":"#ff6600","icon":"globe"}))).await.body["id"].as_i64().unwrap();
    let res = t.call("PATCH", &format!("/api/tasks/{task}"), Some(&admin), Some(json!({"project_id":other}))).await;
    assert_eq!((res.status, res.body["estimate"].is_null()), (StatusCode::OK, true));
}

#[tokio::test]
async fn cycles_of_archived_projects_are_hidden() {
    let t = &TestApp::new(42);
    let (_, _, admin, project) = t.workspace("cyclearch").await;
    let cycle = t.call("POST", &format!("/api/projects/{project}/cycles"), Some(&admin), Some(json!({"name":"S1","start_date":"2026-09-01","end_date":"2026-09-14"}))).await.body["id"].as_i64().unwrap();
    assert_eq!(t.call("PUT", &format!("/api/projects/{project}/estimates"), Some(&admin), Some(json!({"scale":"points"}))).await.status, StatusCode::OK);
    let ws = t.call("GET", "/api/workspace", Some(&admin), None).await.body;
    assert_eq!(ws["cycles"].as_array().unwrap().len(), 1);

    assert_eq!(t.call("POST", &format!("/api/projects/{project}/archive"), Some(&admin), Some(json!({}))).await.status, StatusCode::OK);
    let ws = t.call("GET", "/api/workspace", Some(&admin), None).await.body;
    assert!(ws["cycles"].as_array().unwrap().is_empty(), "{:?}", ws["cycles"]);
    assert!(ws["estimate_scales"].as_object().unwrap().is_empty(), "{:?}", ws["estimate_scales"]);
    assert_eq!(t.call("PUT", &format!("/api/cycles/{cycle}"), Some(&admin), Some(json!({"name":"x"}))).await.status, StatusCode::NOT_FOUND);
    assert_eq!(t.call("POST", &format!("/api/cycles/{cycle}/complete"), Some(&admin), Some(json!({}))).await.status, StatusCode::NOT_FOUND);
    assert_eq!(t.call("DELETE", &format!("/api/cycles/{cycle}"), Some(&admin), None).await.status, StatusCode::NOT_FOUND);
    assert_eq!(t.call("POST", &format!("/api/projects/{project}/cycles"), Some(&admin), Some(json!({"name":"S2","start_date":"2026-09-15","end_date":"2026-09-28"}))).await.status, StatusCode::NOT_FOUND);
    assert_eq!(t.call("PUT", &format!("/api/projects/{project}/estimates"), Some(&admin), Some(json!({"scale":"off"}))).await.status, StatusCode::NOT_FOUND);

    assert_eq!(t.call("POST", &format!("/api/projects/{project}/restore"), Some(&admin), Some(json!({}))).await.status, StatusCode::OK);
    let ws = t.call("GET", "/api/workspace", Some(&admin), None).await.body;
    assert_eq!(ws["cycles"][0]["id"].as_i64(), Some(cycle));
    assert_eq!(ws["estimate_scales"][project.to_string()], "points");
}

#[tokio::test]
async fn cycles_workspace_toggle() {
    let t = &TestApp::new(43);
    let (group, _, admin, _) = t.workspace("cyclesoff").await;
    let member = t.member("plain", "plain@cyclesoff.example", None);
    t.join(group, member, "Member");
    let member_cookie = t.session(member, Some(group));
    let uri = format!("/api/groups/{group}");

    // Off by default, in the snapshot and in the groups list.
    let ws = t.call("GET", "/api/workspace", Some(&admin), None).await.body;
    assert_eq!(ws["group"]["cycles_enabled"], json!(false));
    let list = t.call("GET", "/api/groups", Some(&admin), None).await.body;
    assert_eq!(list["groups"][0]["cycles_enabled"], json!(false));

    // Non-admins cannot change it; an empty update is a 400.
    assert_eq!(t.call("PUT", &uri, Some(&member_cookie), Some(json!({"cycles_enabled":true}))).await.status, StatusCode::FORBIDDEN);
    assert_eq!(t.call("GET", "/api/workspace", Some(&admin), None).await.body["group"]["cycles_enabled"], json!(false));
    assert_eq!(t.call("PUT", &uri, Some(&admin), Some(json!({}))).await.status, StatusCode::BAD_REQUEST);

    // Admin toggles on; the name is untouched, other members see the flag.
    let name = ws["group"]["name"].clone();
    let res = t.call("PUT", &uri, Some(&admin), Some(json!({"cycles_enabled":true}))).await;
    assert_eq!((res.status, res.body["cycles_enabled"].clone(), res.body["name"].clone()), (StatusCode::OK, json!(true), name), "{:?}", res.body);
    assert_eq!(t.call("GET", "/api/workspace", Some(&member_cookie), None).await.body["group"]["cycles_enabled"], json!(true));

    // Renaming alone keeps the flag; toggling off again works.
    let res = t.call("PUT", &uri, Some(&admin), Some(json!({"name":"Renamed"}))).await;
    assert_eq!((res.status, res.body["cycles_enabled"].clone()), (StatusCode::OK, json!(true)));
    let res = t.call("PUT", &uri, Some(&admin), Some(json!({"cycles_enabled":false}))).await;
    assert_eq!((res.status, res.body["cycles_enabled"].clone(), res.body["name"].clone()), (StatusCode::OK, json!(false), json!("Renamed")));
}

#[tokio::test]
async fn done_button_workspace_toggle() {
    let t = &TestApp::new(44);
    let (group, _, admin, _) = t.workspace("donebtn").await;
    let member = t.member("plain", "plain@donebtn.example", None);
    t.join(group, member, "Member");
    let member_cookie = t.session(member, Some(group));
    let uri = format!("/api/groups/{group}");

    // On by default, in the snapshot and in the groups list.
    assert_eq!(t.call("GET", "/api/workspace", Some(&admin), None).await.body["group"]["done_button"], json!(true));
    assert_eq!(t.call("GET", "/api/groups", Some(&admin), None).await.body["groups"][0]["done_button"], json!(true));

    // Non-admins cannot change it.
    assert_eq!(t.call("PUT", &uri, Some(&member_cookie), Some(json!({"done_button":false}))).await.status, StatusCode::FORBIDDEN);
    assert_eq!(t.call("GET", "/api/workspace", Some(&member_cookie), None).await.body["group"]["done_button"], json!(true));

    // Admin toggles off; it persists and leaves cycles untouched.
    let res = t.call("PUT", &uri, Some(&admin), Some(json!({"done_button":false}))).await;
    assert_eq!((res.status, res.body["done_button"].clone(), res.body["cycles_enabled"].clone()), (StatusCode::OK, json!(false), json!(false)), "{:?}", res.body);
    assert_eq!(t.call("GET", "/api/workspace", Some(&member_cookie), None).await.body["group"]["done_button"], json!(false));
    let res = t.call("PUT", &uri, Some(&admin), Some(json!({"name":"Renamed"}))).await;
    assert_eq!((res.status, res.body["done_button"].clone()), (StatusCode::OK, json!(false)));
    let res = t.call("PUT", &uri, Some(&admin), Some(json!({"done_button":true}))).await;
    assert_eq!((res.status, res.body["done_button"].clone()), (StatusCode::OK, json!(true)));
}
