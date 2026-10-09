// Integration tests for move/duplicate, task templates and CSV/JSON export + CSV import.
use super::*;
use crate::transfer::{doc_to_text, tests_parse_csv};

/// (member id, cookie) for a workspace member with an optional project role.
fn person(t: &TestApp, group: i64, project: i64, name: &str, role: Option<&str>) -> (i64, String) {
    let id = t.member(name, &format!("{}@example.com", name.to_lowercase()), None);
    t.join(group, id, "Member");
    if let Some(r) = role { t.grant(project, id, r); }
    (id, t.session(id, Some(group)))
}
async fn project(t: &TestApp, cookie: &str, name: &str) -> i64 {
    let res = t.call("POST", "/api/projects", Some(cookie), Some(json!({"name":name,"description":"","color":"#3366ff","icon":"globe"}))).await;
    assert_eq!(res.status, StatusCode::OK, "{:?}", res.body);
    res.body["id"].as_i64().unwrap()
}
async fn field(t: &TestApp, cookie: &str, project: i64, name: &str, kind: &str, options: &[&str]) -> Value {
    let opts: Vec<Value> = options.iter().map(|o| json!({"label":o,"color":"#888888"})).collect();
    let res = t.call("POST", &format!("/api/projects/{project}/fields"), Some(cookie), Some(json!({"name":name,"kind":kind,"options":opts}))).await;
    assert_eq!(res.status, StatusCode::OK, "{:?}", res.body);
    res.body
}
async fn label(t: &TestApp, cookie: &str, name: &str) -> i64 {
    let res = t.call("POST", "/api/labels", Some(cookie), Some(json!({"name":name,"color":"#ff0000"}))).await;
    assert_eq!(res.status, StatusCode::OK, "{:?}", res.body);
    res.body["id"].as_i64().unwrap()
}
async fn create(t: &TestApp, cookie: &str, body: Value) -> Value {
    let res = t.call("POST", "/api/tasks", Some(cookie), Some(body)).await;
    assert_eq!(res.status, StatusCode::OK, "{:?}", res.body);
    res.body
}
async fn rename(t: &TestApp, template: i64, cookie: &str, name: &str) -> Res {
    t.call("PUT", &format!("/api/templates/{template}"), Some(cookie), Some(json!({"name":name}))).await
}
fn live_tasks(t: &TestApp, project: i64) -> Vec<(String, Option<i64>)> {
    t.exec(|db| db.prepare("SELECT title,parent_id FROM tasks WHERE project_id=? AND deleted_at IS NULL ORDER BY id").unwrap()
        .query_map([project], |r| Ok((r.get(0)?, r.get(1)?))).unwrap().collect::<rusqlite::Result<Vec<_>>>().unwrap())
}

#[tokio::test]
async fn duplicate_task_with_subtasks_and_permissions() {
    let t = &TestApp::new(61);
    let (group, _, admin, p1) = t.workspace("dup").await;
    let p2 = project(t, &admin, "Other").await;
    let bug = label(t, &admin, "Bug").await;
    let est = field(t, &admin, p1, "Estimate", "number", &[]).await["id"].as_i64().unwrap();
    let team = field(t, &admin, p1, "Team", "select", &["Design", "Eng"]).await;
    let (team_id, eng) = (team["id"].as_i64().unwrap(), team["options"][1]["id"].clone());
    let (_, viewer) = person(t, group, p1, "Vic", Some("viewer"));
    let (_, editor) = person(t, group, p1, "Ed", Some("editor"));
    let (_, outsider) = person(t, group, p1, "Otto", None);

    let root = create(t, &admin, json!({"project_id":p1,"title":"Ship it","priority":"high","status":"in_progress","label_ids":[bug],"due_date":"2026-12-24",
        "description":"{\"type\":\"doc\"}","fields":{est.to_string():5,team_id.to_string():eng}})).await;
    let root_id = root["id"].as_i64().unwrap();
    let s1 = create(t, &admin, json!({"project_id":p1,"title":"Sub one","parent_id":root_id,"priority":"low"})).await;
    let s2 = create(t, &admin, json!({"project_id":p1,"title":"Sub two","parent_id":root_id})).await;
    create(t, &admin, json!({"project_id":p1,"title":"Grand","parent_id":s1["id"]})).await;

    // Same project: "(copy)", content carried over, sub-tasks (all levels) re-parented onto the copy.
    let res = t.call("POST", &format!("/api/tasks/{root_id}/duplicate"), Some(&admin), Some(json!({}))).await;
    assert_eq!(res.status, StatusCode::OK, "{:?}", res.body);
    let copy = &res.body["task"];
    assert_eq!(copy["title"], "Ship it (copy)");
    assert_ne!(copy["id"], root["id"]);
    assert_eq!((copy["priority"].as_str(), copy["status"].as_str(), copy["due_date"].as_str()), (Some("high"), Some("in_progress"), Some("2026-12-24")));
    assert_eq!(copy["state_id"], root["state_id"]);
    assert_eq!(copy["label_ids"], json!([bug]));
    assert_eq!(copy["fields"][est.to_string()], 5);
    assert_eq!(copy["fields"][team_id.to_string()], eng);
    assert_eq!(copy["seq"], 5);
    let subs = res.body["subtasks"].as_array().unwrap();
    assert_eq!(subs.len(), 3, "sub one, sub two and the grandchild");
    let sub_one_copy = subs.iter().find(|s| s["title"] == "Sub one").unwrap();
    assert_eq!((&sub_one_copy["parent_id"], &sub_one_copy["priority"]), (&copy["id"], &json!("low")));
    assert_eq!(subs.iter().find(|s| s["title"] == "Grand").unwrap()["parent_id"], sub_one_copy["id"]);
    assert_eq!(subs.iter().find(|s| s["title"] == "Sub two").unwrap()["parent_id"], copy["id"]);
    // The original is untouched.
    let all = live_tasks(t, p1);
    assert_eq!(all.len(), 8);
    assert_eq!(all.iter().filter(|(_, parent)| *parent == Some(root_id)).count(), 2);
    let activity = t.call("GET", &format!("/api/tasks/{}/activity", copy["id"]), Some(&admin), None).await;
    assert!(activity.body["updates"].as_array().unwrap().iter().any(|u| u["content"].as_str().unwrap().starts_with("duplicated from ")));

    // Without sub-tasks; trashed sub-tasks are never copied.
    let res = t.call("POST", &format!("/api/tasks/{root_id}/duplicate"), Some(&admin), Some(json!({"include_subtasks":false}))).await;
    assert_eq!(res.body["subtasks"].as_array().unwrap().len(), 0);
    assert_eq!(t.call("DELETE", &format!("/api/tasks/{}", s2["id"]), Some(&admin), None).await.status, StatusCode::NO_CONTENT);
    let res = t.call("POST", &format!("/api/tasks/{root_id}/duplicate"), Some(&admin), Some(json!({}))).await;
    assert_eq!(res.body["subtasks"].as_array().unwrap().len(), 2, "sub one + grandchild");

    // Another project: title unchanged, state by category, the same-named property survives.
    let est2 = field(t, &admin, p2, "estimate", "number", &[]).await["id"].as_i64().unwrap();
    let res = t.call("POST", &format!("/api/tasks/{root_id}/duplicate"), Some(&admin), Some(json!({"project_id":p2}))).await;
    assert_eq!(res.status, StatusCode::OK, "{:?}", res.body);
    let other = &res.body["task"];
    assert_eq!((other["title"].as_str(), other["project_id"].as_i64(), other["status"].as_str()), (Some("Ship it"), Some(p2), Some("in_progress")));
    assert_ne!(other["state_id"], root["state_id"], "a state of the target project");
    assert_eq!(other["fields"][est2.to_string()], 5);
    assert_eq!(other["fields"].as_object().unwrap().len(), 1, "Team has no counterpart in the target");
    assert_eq!(res.body["subtasks"].as_array().unwrap().len(), 2);
    assert!(res.body["subtasks"].as_array().unwrap().iter().all(|s| s["project_id"] == p2));

    // Permissions: viewers can't copy into a project they only view; nobody copies into a project they can't edit.
    let url = format!("/api/tasks/{root_id}/duplicate");
    assert_eq!(t.call("POST", &url, Some(&viewer), Some(json!({}))).await.status, StatusCode::FORBIDDEN);
    assert_eq!(t.call("POST", &url, Some(&outsider), Some(json!({}))).await.status, StatusCode::NOT_FOUND);
    assert_eq!(t.call("POST", &url, Some(&editor), Some(json!({"project_id":p2}))).await.status, StatusCode::NOT_FOUND);
    assert_eq!(t.call("POST", &url, Some(&editor), Some(json!({}))).await.status, StatusCode::OK);
    assert_eq!(t.call("POST", "/api/tasks/999999/duplicate", Some(&admin), Some(json!({}))).await.status, StatusCode::NOT_FOUND);
    assert_eq!(t.call("POST", &url, None, Some(json!({}))).await.status, StatusCode::UNAUTHORIZED);
}

#[tokio::test]
async fn move_task_maps_state_fields_subtasks_and_keeps_attachments() {
    let t = &TestApp::new(62);
    let (group, _, admin, p1) = t.workspace("move").await;
    let p2 = project(t, &admin, "Target").await;
    // p1 has a custom "started" state; p2 only the defaults.
    let testing = t.call("POST", &format!("/api/projects/{p1}/states"), Some(&admin), Some(json!({"name":"Testing","category":"started"}))).await;
    assert_eq!(testing.status, StatusCode::OK, "{:?}", testing.body);
    let keep = label(t, &admin, "Keep").await;
    let team1 = field(t, &admin, p1, "Team", "select", &["Design", "Eng"]).await;
    let notes1 = field(t, &admin, p1, "Notes", "text", &[]).await["id"].as_i64().unwrap();
    let only1 = field(t, &admin, p1, "Only here", "number", &[]).await["id"].as_i64().unwrap();
    let team2 = field(t, &admin, p2, "TEAM", "select", &["eng", "Ops"]).await;
    let notes2 = field(t, &admin, p2, "Notes", "number", &[]).await["id"].as_i64().unwrap();

    let task = create(t, &admin, json!({"project_id":p1,"title":"Movable","state_id":testing.body["id"],"label_ids":[keep],
        "fields":{team1["id"].as_i64().unwrap().to_string():team1["options"][1]["id"],notes1.to_string():"hello",only1.to_string():3}})).await;
    let id = task["id"].as_i64().unwrap();
    assert_eq!(task["status"], "in_progress");
    let child = create(t, &admin, json!({"project_id":p1,"title":"Child","parent_id":id,"status":"done"})).await;
    t.exec(|db| db.execute("INSERT INTO attachments(task_id,member_id,filename,mime,size,storage_key) VALUES(?,NULL,'a.txt','text/plain',3,'movekey1')", [id]).unwrap());

    // Permissions: moving needs editor on the source task's project and on the destination.
    let (ed, editor) = person(t, group, p1, "Ed", Some("editor"));
    let (_, mover) = person(t, group, p2, "Mo", Some("editor")); // editor of p2, viewer of p1
    t.grant(p1, t.exec(|db| db.query_row("SELECT id FROM members WHERE email='mo@example.com'", [], |r| r.get::<_, i64>(0)).unwrap()), "viewer");
    let url = format!("/api/tasks/{id}");
    assert_eq!(t.call("PATCH", &url, Some(&editor), Some(json!({"project_id":p2}))).await.status, StatusCode::NOT_FOUND, "no access to the destination");
    assert_eq!(t.call("PATCH", &url, Some(&mover), Some(json!({"project_id":p2}))).await.status, StatusCode::FORBIDDEN, "viewer of the source");
    t.grant(p2, ed, "viewer");
    assert_eq!(t.call("PATCH", &url, Some(&editor), Some(json!({"project_id":p2}))).await.status, StatusCode::FORBIDDEN, "viewer of the destination");
    assert_eq!(live_tasks(t, p1).len(), 2, "nothing moved by the failed attempts");

    let res = t.call("PATCH", &url, Some(&admin), Some(json!({"project_id":p2}))).await;
    assert_eq!(res.status, StatusCode::OK, "{:?}", res.body);
    let moved = &res.body;
    assert_eq!((moved["project_id"].as_i64(), moved["status"].as_str()), (Some(p2), Some("in_progress")));
    let state_row: (i64, String, String) = t.exec(|db| db.query_row("SELECT project_id,name,category FROM project_states WHERE id=?", [moved["state_id"].as_i64().unwrap()],
        |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?))).unwrap());
    assert_eq!(state_row, (p2, "In Progress".to_string(), "started".to_string()), "a custom state maps to the target's state of the same category");
    assert_eq!(moved["label_ids"], json!([keep]), "labels are workspace-wide and stay");
    assert_eq!(moved["attachments"], 1, "attachments stay with the task");
    // Team follows by property name (case-insensitive) + option label; Notes changed kind and "Only here" has no counterpart.
    let fields = moved["fields"].as_object().unwrap();
    assert_eq!(fields.len(), 1, "{fields:?}");
    assert_eq!(fields[&team2["id"].as_i64().unwrap().to_string()], team2["options"][0]["id"]);
    assert!(!fields.contains_key(&notes2.to_string()));
    // The sub-task moved along and stayed closed.
    let sub: (i64, Option<i64>, String) = t.exec(|db| db.query_row("SELECT project_id,parent_id,status FROM tasks WHERE id=?", [child["id"].as_i64().unwrap()],
        |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?))).unwrap());
    assert_eq!(sub, (p2, Some(id), "done".to_string()));
    assert_eq!(live_tasks(t, p1).len(), 0);
    let activity = t.call("GET", &format!("/api/tasks/{id}/activity"), Some(&admin), None).await;
    assert!(activity.body["updates"].as_array().unwrap().iter().any(|u| u["content"] == "moved to Target"));
    let files = t.call("GET", &format!("/api/tasks/{id}/attachments"), Some(&admin), None).await;
    assert_eq!(files.body.as_array().unwrap().len(), 1);
}

#[tokio::test]
async fn templates_create_use_and_permissions() {
    let t = &TestApp::new(63);
    let (group, _, admin, p1) = t.workspace("tpl").await;
    let (_, viewer) = person(t, group, p1, "Vic", Some("viewer"));
    let (_, ed1) = person(t, group, p1, "Ed", Some("editor"));
    let (_, ed2) = person(t, group, p1, "Flo", Some("editor"));
    let (_, outsider) = person(t, group, p1, "Otto", None);
    let ops = label(t, &admin, "Ops").await;
    let est = field(t, &admin, p1, "Estimate", "number", &[]).await["id"].as_i64().unwrap();

    let source = create(t, &admin, json!({"project_id":p1,"title":"Release checklist","priority":"urgent","status":"done","label_ids":[ops],
        "due_date":"2026-01-01","fields":{est.to_string():8}})).await;
    let sid = source["id"].as_i64().unwrap();
    create(t, &admin, json!({"project_id":p1,"title":"Tag the build","parent_id":sid})).await;
    create(t, &admin, json!({"project_id":p1,"title":"Announce","parent_id":sid,"priority":"high"})).await;

    // Save as template (editor+); viewers and outsiders can't even list.
    let url = format!("/api/projects/{p1}/templates");
    assert_eq!(t.call("POST", &url, Some(&viewer), Some(json!({"name":"X","task_id":sid}))).await.status, StatusCode::FORBIDDEN);
    assert_eq!(t.call("GET", &url, Some(&viewer), None).await.status, StatusCode::FORBIDDEN);
    assert_eq!(t.call("GET", &url, Some(&outsider), None).await.status, StatusCode::NOT_FOUND);
    let res = t.call("POST", &url, Some(&ed1), Some(json!({"name":"  Release  ","task_id":sid}))).await;
    assert_eq!(res.status, StatusCode::OK, "{:?}", res.body);
    let tid = res.body["id"].as_i64().unwrap();
    assert_eq!(res.body["name"], "Release");
    let payload = &res.body["payload"];
    assert_eq!((payload["title"].as_str(), payload["priority"].as_str(), payload["status"].as_str()), (Some("Release checklist"), Some("urgent"), Some("todo")), "closed tasks reset to open");
    assert_eq!(payload["subtasks"].as_array().unwrap().len(), 2);
    assert!(payload["due_in_days"].is_null(), "dates are not part of a task-derived template");
    assert_eq!(t.call("GET", &url, Some(&ed2), None).await.body.as_array().unwrap().len(), 1);

    // Hand-written templates are validated.
    assert_eq!(t.call("POST", &url, Some(&admin), Some(json!({"name":"Bad","payload":{"priority":"nope"}}))).await.status, StatusCode::BAD_REQUEST);
    assert_eq!(t.call("POST", &url, Some(&admin), Some(json!({"name":"Bad","payload":{"label_ids":[424242]}}))).await.status, StatusCode::BAD_REQUEST);
    assert_eq!(t.call("POST", &url, Some(&admin), Some(json!({"name":"","payload":{}}))).await.status, StatusCode::BAD_REQUEST);
    assert_eq!(t.call("POST", &url, Some(&admin), Some(json!({"name":"Bad","task_id":424242}))).await.status, StatusCode::NOT_FOUND);
    let manual = t.call("POST", &url, Some(&admin), Some(json!({"name":"Weekly","payload":{"due_in_days":7,"subtasks":[{"title":"Prep"}]}}))).await;
    assert_eq!(manual.status, StatusCode::OK, "{:?}", manual.body);
    let manual_id = manual.body["id"].as_i64().unwrap();

    // Use: a task with sub-tasks; the title falls back to the template name and can be overridden.
    let used = t.call("POST", &format!("/api/templates/{tid}/use"), Some(&ed2), Some(json!({"title":"Release 2.0"}))).await;
    assert_eq!(used.status, StatusCode::OK, "{:?}", used.body);
    let task = &used.body["task"];
    assert_eq!((task["title"].as_str(), task["priority"].as_str(), task["status"].as_str()), (Some("Release 2.0"), Some("urgent"), Some("todo")));
    assert_eq!(task["label_ids"], json!([ops]));
    assert_eq!(task["fields"][est.to_string()], 8);
    assert_eq!(used.body["subtasks"].as_array().unwrap().len(), 2);
    assert_eq!(used.body["subtasks"][1]["priority"], "high");
    assert_eq!(used.body["subtasks"][0]["parent_id"], task["id"]);
    let weekly = t.call("POST", &format!("/api/templates/{manual_id}/use"), Some(&admin), Some(json!({}))).await;
    assert_eq!(weekly.body["task"]["title"], "Weekly");
    assert!(weekly.body["task"]["due_date"].as_str().is_some_and(|d| d.len() == 10), "due in 7 days → a date");
    assert_eq!(t.call("POST", &format!("/api/templates/{tid}/use"), Some(&viewer), Some(json!({}))).await.status, StatusCode::FORBIDDEN);
    assert_eq!(t.call("POST", &format!("/api/templates/{tid}/use"), Some(&outsider), Some(json!({}))).await.status, StatusCode::NOT_FOUND);

    // Stale references are skipped at use time (deleted label / property).
    t.call("DELETE", &format!("/api/labels/{ops}"), Some(&admin), None).await;
    t.call("DELETE", &format!("/api/fields/{est}"), Some(&admin), None).await;
    let used = t.call("POST", &format!("/api/templates/{tid}/use"), Some(&ed1), Some(json!({}))).await;
    assert_eq!(used.status, StatusCode::OK, "{:?}", used.body);
    assert_eq!(used.body["task"]["label_ids"], json!([]));
    assert_eq!(used.body["task"]["fields"], json!({}));

    // Edit / delete: the creator or a project admin only.
    assert_eq!(rename(t, tid, &ed2, "Hijack").await.status, StatusCode::FORBIDDEN);
    assert_eq!(rename(t, tid, &viewer, "Hijack").await.status, StatusCode::FORBIDDEN);
    assert_eq!(rename(t, tid, &outsider, "Hijack").await.status, StatusCode::NOT_FOUND);
    let renamed = rename(t, tid, &ed1, "Release v2").await;
    assert_eq!((renamed.status, renamed.body["name"].as_str()), (StatusCode::OK, Some("Release v2")));
    assert_eq!(renamed.body["payload"]["subtasks"].as_array().unwrap().len(), 2, "payload kept when only renaming");
    assert_eq!(t.call("DELETE", &format!("/api/templates/{tid}"), Some(&ed2), None).await.status, StatusCode::FORBIDDEN);
    assert_eq!(t.call("DELETE", &format!("/api/templates/{tid}"), Some(&ed1), None).await.status, StatusCode::NO_CONTENT);
    assert_eq!(t.call("DELETE", &format!("/api/templates/{manual_id}"), Some(&admin), None).await.status, StatusCode::NO_CONTENT);
    assert_eq!(t.call("GET", &url, Some(&admin), None).await.body.as_array().unwrap().len(), 0);
    assert_eq!(t.call("POST", &format!("/api/templates/{tid}/use"), Some(&admin), Some(json!({}))).await.status, StatusCode::NOT_FOUND);
}

#[tokio::test]
async fn export_csv_json_is_injection_safe_and_round_trips() {
    let t = &TestApp::new(64);
    let (group, admin_id, admin, p1) = t.workspace("exp").await;
    let (_, viewer) = person(t, group, p1, "Vic", Some("viewer"));
    let (_, outsider) = person(t, group, p1, "Otto", None);
    let bug = label(t, &admin, "Bug").await;
    let team = field(t, &admin, p1, "Team", "select", &["Design", "Eng"]).await;
    let score = field(t, &admin, p1, "Score", "number", &[]).await["id"].as_i64().unwrap();

    let evil = ["=HYPERLINK(\"http://evil.example\",\"x\")", "+1+1", "-2+3", "@SUM(A1)"];
    for title in evil { create(t, &admin, json!({"project_id":p1,"title":title})).await; }
    let description = json!({"type":"doc","content":[
        {"type":"paragraph","content":[{"type":"text","text":"=cmd|' /C calc'!A0"}]},
        {"type":"paragraph","content":[{"type":"text","text":"second line"}]}]}).to_string();
    let rich = create(t, &admin, json!({"project_id":p1,"title":"Comma, \"quote\" and more","priority":"urgent","assignee_id":admin_id,"due_date":"2026-10-31","label_ids":[bug],
        "description":description,"fields":{team["id"].as_i64().unwrap().to_string():team["options"][0]["id"],score.to_string():-4}})).await;
    let gone = create(t, &admin, json!({"project_id":p1,"title":"Trashed"})).await;
    t.call("DELETE", &format!("/api/tasks/{}", gone["id"]), Some(&admin), None).await;
    create(t, &admin, json!({"project_id":p1,"title":"Child","parent_id":rich["id"]})).await;

    let res = t.call("GET", &format!("/api/projects/{p1}/export?format=csv"), Some(&admin), None).await;
    assert_eq!(res.status, StatusCode::OK);
    assert!(res.headers.get("content-type").unwrap().to_str().unwrap().starts_with("text/csv"));
    let disposition = res.headers.get("content-disposition").unwrap().to_str().unwrap();
    assert!(disposition.starts_with("attachment; filename=\"") && disposition.ends_with("-tasks.csv\""), "{disposition}");
    let csv = res.body.as_str().unwrap();
    assert!(csv.starts_with("\u{feff}Key,Title,Description,Status,Priority,Assignee,Start date,Due date,Labels,Parent,Created,Completed,Team,Score\r\n"), "{csv}");
    assert!(!csv.contains("Trashed"), "trashed tasks are not exported");
    // Every dangerous cell is quote-prefixed: no cell starts with a formula character.
    let parsed = tests_parse_csv(csv);
    for row in &parsed { for cell in row { assert!(!cell.starts_with(['=', '+', '-', '@']), "unsafe cell {cell:?}"); } }
    let data: Vec<&Vec<String>> = parsed.iter().skip(1).collect();
    assert_eq!(data.len(), 6);
    let titles: Vec<&str> = data.iter().map(|r| r[1].as_str()).collect();
    assert_eq!(&titles[..4], &["'=HYPERLINK(\"http://evil.example\",\"x\")", "'+1+1", "'-2+3", "'@SUM(A1)"]);
    let rich_row = data.iter().find(|r| r[1].starts_with("Comma")).unwrap();
    assert_eq!(rich_row[1], "Comma, \"quote\" and more");
    assert_eq!(rich_row[2], "'=cmd|' /C calc'!A0\nsecond line");
    assert_eq!((rich_row[3].as_str(), rich_row[4].as_str(), rich_row[5].as_str(), rich_row[7].as_str(), rich_row[8].as_str()), ("Todo", "urgent", "admin-exp@example.com", "2026-10-31", "Bug"));
    assert_eq!((rich_row[12].as_str(), rich_row[13].as_str()), ("Design", "'-4"));
    assert_eq!(data.iter().find(|r| r[1] == "Child").unwrap()[9], rich_row[0], "parent column holds the parent's key");

    // JSON export: raw values (no CSV escaping), description as plain text plus the original document.
    let res = t.call("GET", &format!("/api/projects/{p1}/export?format=json"), Some(&viewer), None).await;
    assert_eq!(res.status, StatusCode::OK, "viewers may export what they can read");
    assert!(res.headers.get("content-disposition").unwrap().to_str().unwrap().contains("attachment"));
    assert_eq!(res.body["tasks"].as_array().unwrap().len(), 6);
    assert_eq!(res.body["project"]["name"], "Website");
    assert_eq!(res.body["tasks"][0]["title"], evil[0]);
    let rich_json = res.body["tasks"].as_array().unwrap().iter().find(|x| x["title"].as_str().unwrap().starts_with("Comma")).unwrap();
    assert_eq!(rich_json["description"], "=cmd|' /C calc'!A0\nsecond line");
    assert_eq!((&rich_json["fields"]["Team"], &rich_json["fields"]["Score"]), (&json!("Design"), &json!(-4)));
    assert!(rich_json["description_doc"]["content"].is_array());
    assert_eq!(rich_json["assignee"], "admin-exp@example.com");

    // Clients never see other members' email addresses: people are exported by name.
    let client_id = t.member("Cleo", "cleo@example.com", None);
    t.join(group, client_id, "Client");
    t.grant(p1, client_id, "viewer");
    let client = t.session(client_id, Some(group));
    let res = t.call("GET", &format!("/api/projects/{p1}/export?format=csv"), Some(&client), None).await;
    assert_eq!(res.status, StatusCode::OK);
    let client_csv = res.body.as_str().unwrap();
    assert!(!client_csv.contains("admin-exp@example.com"), "{client_csv}");
    assert_eq!(tests_parse_csv(client_csv).iter().find(|r| r[1].starts_with("Comma")).unwrap()[5], "Admin");

    assert_eq!(t.call("GET", &format!("/api/projects/{p1}/export?format=xml"), Some(&admin), None).await.status, StatusCode::BAD_REQUEST);
    assert_eq!(t.call("GET", &format!("/api/projects/{p1}/export"), Some(&outsider), None).await.status, StatusCode::NOT_FOUND);
    assert_eq!(t.call("GET", &format!("/api/projects/{p1}/export"), None, None).await.status, StatusCode::UNAUTHORIZED);

    // Round trip: importing the export into a fresh project restores the original (unescaped) values.
    let p2 = project(t, &admin, "Copy").await;
    field(t, &admin, p2, "Team", "select", &["Design", "Eng"]).await;
    field(t, &admin, p2, "Score", "number", &[]).await;
    let import_url = format!("/api/projects/{p2}/import");
    let probe = t.call("POST", &import_url, Some(&admin), Some(json!({"csv":csv}))).await;
    assert_eq!((probe.status, probe.body["created"].as_i64()), (StatusCode::OK, Some(0)), "{:?}", probe.body);
    let mapping = probe.body["suggested"].clone();
    let done = t.call("POST", &import_url, Some(&admin), Some(json!({"csv":csv,"mapping":mapping,"create_labels":true}))).await;
    assert_eq!((done.status, done.body["created"].as_i64(), done.body["skipped"].as_i64()), (StatusCode::OK, Some(6), Some(0)), "{:?}", done.body);
    let mut imported: Vec<String> = live_tasks(t, p2).into_iter().map(|(title, _)| title).collect();
    imported.sort();
    let mut want: Vec<String> = evil.iter().map(|s| s.to_string()).chain(["Comma, \"quote\" and more".to_string(), "Child".to_string()]).collect();
    want.sort();
    assert_eq!(imported, want);
    let (desc, priority, score_value): (String, String, String) = t.exec(|db| db.query_row(
        "SELECT description,priority,(SELECT value FROM task_field_values v WHERE v.task_id=tasks.id AND v.field_id=(SELECT id FROM fields WHERE project_id=? AND name='Score')) FROM tasks WHERE project_id=? AND title LIKE 'Comma%'",
        params![p2, p2], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?))).unwrap());
    assert_eq!((priority.as_str(), score_value.as_str()), ("urgent", "-4"));
    assert_eq!(doc_to_text(&desc), "=cmd|' /C calc'!A0\nsecond line");
}

#[tokio::test]
async fn import_csv_is_validated_server_side() {
    let t = &TestApp::new(65);
    let (group, _, admin, p1) = t.workspace("imp").await;
    let (_, viewer) = person(t, group, p1, "Vic", Some("viewer"));
    let (_, outsider) = person(t, group, p1, "Otto", None);
    let (_, editor) = person(t, group, p1, "Ed", Some("editor"));
    let p_other = project(t, &admin, "Elsewhere").await;
    person(t, group, p_other, "Nia", Some("editor")); // workspace member without access to p1
    label(t, &admin, "Existing").await;
    let team = field(t, &admin, p1, "Team", "select", &["Design", "Eng"]).await;
    let team_id = team["id"].as_i64().unwrap().to_string();
    let url = format!("/api/projects/{p1}/import");

    // Row numbers: the header is row 1.
    let csv = "Title;Description;State;Priority;Owner;Due;Tags;Team\n\
        Good one;\"line 1\nline 2\";In Progress;high;ed@example.com;2026-11-05;Existing, Fresh;Eng\n\
        Second;;done;;;;;\n\
        ;no title;;;;;;\n\
        Bad status;;Someday;;;;;\n\
        Bad prio;;;asap;;;;\n\
        Bad date;;;;;2026-02-30;;\n\
        Bad owner;;;;nobody@example.com;;;\n\
        No access;;;;nia@example.com;;;\n\
        Bad team;;;;;;;Nope\n\
        Bad label;;;;;;Unknown;\n\
        =SUM(A1);;;;;;;\n";

    // Step 1: parse only → columns, sample and a mapping guessed from the header names.
    let probe = t.call("POST", &url, Some(&editor), Some(json!({"csv":csv}))).await;
    assert_eq!(probe.status, StatusCode::OK, "{:?}", probe.body);
    assert_eq!(probe.body["columns"], json!(["Title", "Description", "State", "Priority", "Owner", "Due", "Tags", "Team"]));
    assert_eq!((probe.body["total"].as_i64(), probe.body["sample"].as_array().unwrap().len()), (Some(11), 5));
    let mapping = probe.body["suggested"].clone();
    let m = |k: &str| mapping[k].as_i64();
    assert_eq!((m("title"), m("description"), m("status"), m("priority"), m("assignee"), m("due_date"), m("labels")), (Some(0), Some(1), Some(2), Some(3), Some(4), Some(5), Some(6)));
    assert_eq!(mapping["fields"][&team_id], 7);
    assert_eq!(live_tasks(t, p1).len(), 0);

    // Step 2: a dry run reports every problem and writes nothing (unknown labels are errors by default).
    let dry = t.call("POST", &url, Some(&editor), Some(json!({"csv":csv,"mapping":mapping,"dry_run":true}))).await;
    assert_eq!(dry.status, StatusCode::OK, "{:?}", dry.body);
    assert_eq!((dry.body["created"].as_i64(), dry.body["skipped"].as_i64(), dry.body["dry_run"].as_bool()), (Some(2), Some(9), Some(true)), "{:?}", dry.body);
    let errors = dry.body["errors"].as_array().unwrap();
    assert_eq!(errors.iter().map(|e| e["row"].as_i64().unwrap()).collect::<Vec<_>>(), vec![2, 4, 5, 6, 7, 8, 9, 10, 11]);
    let msg = |row: i64| errors.iter().find(|e| e["row"] == row).unwrap()["message"].as_str().unwrap().to_lowercase();
    for (row, needle) in [(2, "label"), (4, "title"), (5, "status"), (6, "priority"), (7, "due date"), (8, "nobody@example.com"), (9, "no access"), (10, "team"), (11, "label")] {
        assert!(msg(row).contains(needle), "row {row}: {}", msg(row));
    }
    assert_eq!(live_tasks(t, p1).len(), 0, "dry run writes nothing");
    let labels = |t: &TestApp| t.exec(|db| db.query_row::<i64, _, _>("SELECT COUNT(*) FROM labels", [], |r| r.get(0)).unwrap());
    assert_eq!(labels(t), 1);

    // Step 3: the real import creates only the valid rows.
    let res = t.call("POST", &url, Some(&editor), Some(json!({"csv":csv,"mapping":mapping}))).await;
    assert_eq!((res.body["created"].as_i64(), res.body["skipped"].as_i64()), (Some(2), Some(9)), "{:?}", res.body);
    assert_eq!(live_tasks(t, p1).len(), 2);
    t.exec(|db| db.execute("DELETE FROM tasks", []).unwrap());
    let res = t.call("POST", &url, Some(&editor), Some(json!({"csv":csv,"mapping":mapping,"create_labels":true}))).await;
    assert_eq!((res.status, res.body["created"].as_i64(), res.body["skipped"].as_i64(), res.body["labels_created"].as_i64()), (StatusCode::OK, Some(4), Some(7), Some(2)), "{:?}", res.body);
    assert_eq!(labels(t), 3);
    let ws = t.call("GET", "/api/workspace", Some(&admin), None).await;
    let task_of = |title: &str| ws.body["tasks"].as_array().unwrap().iter().find(|x| x["title"] == title).cloned().unwrap_or_else(|| panic!("no task {title}"));
    let good = task_of("Good one");
    assert_eq!((good["status"].as_str(), good["priority"].as_str(), good["due_date"].as_str()), (Some("in_progress"), Some("high"), Some("2026-11-05")));
    assert_eq!(good["label_ids"].as_array().unwrap().len(), 2);
    assert_eq!(good["fields"][&team_id], team["options"][1]["id"]);
    let desc: String = t.exec(|db| db.query_row("SELECT description FROM tasks WHERE id=?", [good["id"].as_i64().unwrap()], |r| r.get(0)).unwrap());
    assert_eq!(doc_to_text(&desc), "line 1\nline 2");
    assert_eq!(task_of("Second")["status"], "done");
    task_of("=SUM(A1)"); // stored as plain text...
    let export = t.call("GET", &format!("/api/projects/{p1}/export"), Some(&admin), None).await;
    assert_eq!(export.body.as_str().unwrap().matches("'=SUM(A1)").count(), 1, "...and escaped again on export");

    // Whole-request problems are 400s; access rules apply (dry runs too).
    let bad = |body: Value| t.call("POST", &url, Some(&admin), Some(body));
    assert_eq!(bad(json!({"csv":""})).await.status, StatusCode::BAD_REQUEST);
    assert_eq!(bad(json!({"csv":"a,b\n\"unterminated"})).await.status, StatusCode::BAD_REQUEST);
    assert_eq!(bad(json!({"csv":"a,b\n1,2","mapping":{"description":0}})).await.status, StatusCode::BAD_REQUEST, "title must be mapped");
    assert_eq!(bad(json!({"csv":"a,b\n1,2","mapping":{"title":5}})).await.status, StatusCode::BAD_REQUEST, "column out of range");
    assert_eq!(bad(json!({"csv":"a,b\n1,2","mapping":{"title":0,"fields":{"999999":1}}})).await.status, StatusCode::BAD_REQUEST, "unknown property");
    let many = format!("t\n{}", "x\n".repeat(5001));
    assert_eq!(bad(json!({"csv":many})).await.status, StatusCode::BAD_REQUEST, "row cap");
    let simple = json!({"csv":"Title\nX","mapping":{"title":0}});
    assert_eq!(t.call("POST", &url, Some(&viewer), Some(simple.clone())).await.status, StatusCode::FORBIDDEN);
    assert_eq!(t.call("POST", &url, Some(&viewer), Some(json!({"csv":"Title\nX","dry_run":true}))).await.status, StatusCode::FORBIDDEN);
    assert_eq!(t.call("POST", &url, Some(&outsider), Some(simple.clone())).await.status, StatusCode::NOT_FOUND);
    assert_eq!(t.call("POST", &url, None, Some(simple)).await.status, StatusCode::UNAUTHORIZED);
}

#[tokio::test]
async fn move_and_duplicate_carry_cycles_and_estimates() {
    let t = &TestApp::new(66);
    let (_, _, admin, p1) = t.workspace("dupcycle").await;
    let p_off = project(t, &admin, "No estimates").await;
    let p_lin = project(t, &admin, "Linear").await;
    for (p, scale) in [(p1, "points"), (p_lin, "linear")] {
        assert_eq!(t.call("PUT", &format!("/api/projects/{p}/estimates"), Some(&admin), Some(json!({"scale":scale}))).await.status, StatusCode::OK);
    }
    let cycle = t.call("POST", &format!("/api/projects/{p1}/cycles"), Some(&admin), Some(json!({"name":"S1","start_date":"2026-09-01","end_date":"2026-09-14"}))).await.body["id"].as_i64().unwrap();
    let root = create(t, &admin, json!({"project_id":p1,"title":"Root","estimate":8,"cycle_id":cycle})).await["id"].as_i64().unwrap();
    create(t, &admin, json!({"project_id":p1,"title":"Child","parent_id":root,"estimate":3,"cycle_id":cycle})).await;
    let admin_ref = &admin;
    let dup = |target: i64| async move { t.call("POST", &format!("/api/tasks/{root}/duplicate"), Some(admin_ref), Some(json!({"project_id":target}))).await };

    // Same project: estimate and (open) cycle are kept.
    let res = dup(p1).await;
    assert_eq!(res.status, StatusCode::OK, "{:?}", res.body);
    assert_eq!((res.body["task"]["estimate"].as_i64(), res.body["task"]["cycle_id"].as_i64()), (Some(8), Some(cycle)));
    assert_eq!((res.body["subtasks"][0]["estimate"].as_i64(), res.body["subtasks"][0]["cycle_id"].as_i64()), (Some(3), Some(cycle)));
    // Another project: cycle cleared; estimate kept only if it fits the target scale.
    let res = dup(p_lin).await;
    assert_eq!((res.body["task"]["estimate"].as_i64(), res.body["task"]["cycle_id"].as_i64()), (Some(8), None), "8 fits the 0–10 scale");
    assert_eq!((res.body["subtasks"][0]["estimate"].as_i64(), res.body["subtasks"][0]["cycle_id"].as_i64()), (Some(3), None));
    let res = dup(p_off).await;
    assert_eq!((res.body["task"]["estimate"].as_i64(), res.body["subtasks"][0]["estimate"].as_i64()), (None, None));
    // A completed cycle takes no new tasks, not even copies.
    assert_eq!(t.call("POST", &format!("/api/cycles/{cycle}/complete"), Some(&admin), Some(json!({"move_to":null}))).await.status, StatusCode::OK);
    let done = create(t, &admin, json!({"project_id":p1,"title":"Done","status":"done"})).await["id"].as_i64().unwrap();
    t.exec(|db| db.execute("UPDATE tasks SET cycle_id=? WHERE id=?", [cycle, done]).unwrap());
    let res = t.call("POST", &format!("/api/tasks/{done}/duplicate"), Some(&admin), Some(json!({}))).await;
    assert_eq!(res.body["task"]["cycle_id"], Value::Null, "{:?}", res.body);

    // Move: the task and its sub-tasks leave the cycle; estimates that don't fit are dropped.
    let mv = create(t, &admin, json!({"project_id":p1,"title":"Mover","estimate":13})).await["id"].as_i64().unwrap();
    let kid = create(t, &admin, json!({"project_id":p1,"title":"Kid","parent_id":mv,"estimate":2})).await["id"].as_i64().unwrap();
    t.exec(|db| db.execute("UPDATE tasks SET cycle_id=? WHERE id IN (?,?)", [cycle, mv, kid]).unwrap());
    let res = t.call("PATCH", &format!("/api/tasks/{mv}"), Some(&admin), Some(json!({"project_id":p_lin}))).await;
    assert_eq!(res.status, StatusCode::OK, "{:?}", res.body);
    assert_eq!((res.body["estimate"].as_i64(), res.body["cycle_id"].as_i64()), (None, None));
    let kid_row: (i64, Option<i64>, Option<i64>) = t.exec(|db| db.query_row("SELECT project_id,estimate,cycle_id FROM tasks WHERE id=?", [kid], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?))).unwrap());
    assert_eq!(kid_row, (p_lin, Some(2), None));
}

#[tokio::test]
async fn archived_projects_have_no_transfer_endpoints() {
    let t = &TestApp::new(67);
    let (_, _, admin, p1) = t.workspace("transarch").await;
    let p2 = project(t, &admin, "Target").await;
    let task = create(t, &admin, json!({"project_id":p1,"title":"Stay"})).await["id"].as_i64().unwrap();
    let tpl = t.call("POST", &format!("/api/projects/{p2}/templates"), Some(&admin), Some(json!({"name":"T"}))).await;
    assert_eq!(tpl.status, StatusCode::OK, "{:?}", tpl.body);
    let tpl = tpl.body["id"].as_i64().unwrap();
    assert_eq!(t.call("POST", &format!("/api/projects/{p2}/archive"), Some(&admin), Some(json!({}))).await.status, StatusCode::OK);

    // An archived project is neither a move nor a duplicate target.
    assert_eq!(t.call("PATCH", &format!("/api/tasks/{task}"), Some(&admin), Some(json!({"project_id":p2}))).await.status, StatusCode::NOT_FOUND);
    assert_eq!(t.call("POST", &format!("/api/tasks/{task}/duplicate"), Some(&admin), Some(json!({"project_id":p2}))).await.status, StatusCode::NOT_FOUND);
    // Export / import / templates answer 404.
    for format in ["csv", "json"] {
        assert_eq!(t.call("GET", &format!("/api/projects/{p2}/export?format={format}"), Some(&admin), None).await.status, StatusCode::NOT_FOUND);
    }
    assert_eq!(t.call("POST", &format!("/api/projects/{p2}/import"), Some(&admin), Some(json!({"csv":"Title\nx\n"}))).await.status, StatusCode::NOT_FOUND);
    assert_eq!(t.call("GET", &format!("/api/projects/{p2}/templates"), Some(&admin), None).await.status, StatusCode::NOT_FOUND);
    assert_eq!(t.call("POST", &format!("/api/templates/{tpl}/use"), Some(&admin), Some(json!({}))).await.status, StatusCode::NOT_FOUND);
    // Restored → usable again.
    assert_eq!(t.call("POST", &format!("/api/projects/{p2}/restore"), Some(&admin), Some(json!({}))).await.status, StatusCode::OK);
    assert_eq!(t.call("GET", &format!("/api/projects/{p2}/export?format=csv"), Some(&admin), None).await.status, StatusCode::OK);
}

#[tokio::test]
async fn duration_property_validates_and_round_trips_through_csv() {
    let t = &TestApp::new(68);
    let (_, _, admin, p1) = t.workspace("dur").await;
    let spent = field(t, &admin, p1, "Time spent", "duration", &[]).await;
    assert_eq!(spent["kind"], "duration");
    let fid = spent["id"].as_i64().unwrap().to_string();
    let task = create(t, &admin, json!({"project_id":p1,"title":"Timed","fields":{&fid: 150}})).await;
    assert_eq!(task["fields"][&fid], 150);
    let id = task["id"].as_i64().unwrap();

    // Only whole, non-negative minutes up to 100 000 h are stored.
    for v in [json!(-1), json!(1.5), json!("2h"), json!(true), json!([1]), json!(6_000_001)] {
        let res = t.call("PATCH", &format!("/api/tasks/{id}"), Some(&admin), Some(json!({"fields": {&fid: v}}))).await;
        assert_eq!(res.status, StatusCode::BAD_REQUEST, "{v}: {:?}", res.body);
    }
    let res = t.call("PATCH", &format!("/api/tasks/{id}"), Some(&admin), Some(json!({"fields": {&fid: 12_000}}))).await;
    assert_eq!(res.status, StatusCode::OK, "{:?}", res.body);
    let event: String = t.exec(|db| db.query_row("SELECT content FROM task_updates WHERE task_id=? AND kind='event' ORDER BY id DESC LIMIT 1", [id], |r| r.get(0)).unwrap());
    assert_eq!(event, "set Time spent to 200h");
    let res = t.call("PATCH", &format!("/api/tasks/{id}"), Some(&admin), Some(json!({"fields": {&fid: 150}}))).await;
    assert_eq!(res.status, StatusCode::OK);

    // Export shows the human form; importing it (and other spellings) gives minutes back.
    let csv = t.call("GET", &format!("/api/projects/{p1}/export?format=csv"), Some(&admin), None).await.body.as_str().unwrap().to_string();
    let rows = tests_parse_csv(&csv);
    assert_eq!(rows[0].last().map(String::as_str), Some("Time spent"));
    assert_eq!(rows[1].last().map(String::as_str), Some("2h 30m"));
    let json_export = t.call("GET", &format!("/api/projects/{p1}/export?format=json"), Some(&admin), None).await;
    assert_eq!(json_export.body["tasks"][0]["fields"]["Time spent"], "2h 30m");

    let p2 = project(t, &admin, "Copy").await;
    let target = field(t, &admin, p2, "Time spent", "duration", &[]).await["id"].as_i64().unwrap().to_string();
    // "90" has no unit (bare minutes from another tool?) and is rejected rather than read as 90h.
    let import = "Title,Time spent\nA,2h 30m\nB,45m\nC,1.5h\nD,2:15\nE,3h\nF,\nG,soon\nH,90\n";
    let res = t.call("POST", &format!("/api/projects/{p2}/import"), Some(&admin), Some(json!({"csv":import,"mapping":{"title":0,"fields":{&target:1}}}))).await;
    assert_eq!((res.status, res.body["created"].as_i64(), res.body["skipped"].as_i64()), (StatusCode::OK, Some(6), Some(2)), "{:?}", res.body);
    assert!(res.body["errors"][1]["message"].as_str().unwrap().contains("unit"), "{:?}", res.body);
    assert!(res.body["errors"][0]["message"].as_str().unwrap().contains("duration"), "{:?}", res.body);
    let ws = t.call("GET", "/api/workspace", Some(&admin), None).await;
    let value = |title: &str| ws.body["tasks"].as_array().unwrap().iter().find(|x| x["title"] == title).unwrap()["fields"].get(&target).cloned();
    assert_eq!(["A", "B", "C", "D", "E", "F"].map(value), [Some(json!(150)), Some(json!(45)), Some(json!(90)), Some(json!(135)), Some(json!(180)), None]);
}
