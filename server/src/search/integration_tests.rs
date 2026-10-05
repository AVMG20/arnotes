// Global search (`GET /api/search`, search/mod.rs). Included from integration_tests.rs, so it
// shares the TestApp harness.
use super::*;

impl TestApp {
    async fn search(&self, cookie: &str, query: &str) -> Res {
        let res = self.call("GET", &format!("/api/search?{query}"), Some(cookie), None).await;
        assert_eq!(res.status, StatusCode::OK, "{:?}", res.body);
        res
    }
}

/// `type:id` of every hit, in rank order.
fn hits(res: &Res) -> Vec<String> {
    res.body["hits"].as_array().unwrap().iter().map(|h| format!("{}:{}", h["type"].as_str().unwrap(), h["id"])).collect()
}
fn has(res: &Res, kind: &str, id: i64) -> bool { hits(res).contains(&format!("{kind}:{id}")) }

#[tokio::test]
async fn search_respects_access_rules() {
    let t = &TestApp::new(201);
    let (group, _admin, admin_cookie, p1) = t.workspace("search-acl").await;
    let p2 = t.call("POST", "/api/projects", Some(&admin_cookie), Some(json!({"name":"Secret ops","description":"","color":"#ff6600","icon":"globe"}))).await.body["id"].as_i64().unwrap();
    let member = t.member("Mia", "mia@example.com", None);
    t.join(group, member, "Member");
    t.grant(p1, member, "editor");
    let member_cookie = t.session(member, Some(group));
    let client = t.member("Cleo", "cleo@example.com", None);
    t.join(group, client, "Client");
    t.grant(p1, client, "viewer");
    let client_cookie = t.session(client, Some(group));

    let open_task = t.task(&admin_cookie, p1, "Leaking plumbing").await["id"].as_i64().unwrap();
    let secret_task = t.task(&admin_cookie, p2, "Secret plumbing").await["id"].as_i64().unwrap();
    let comment = t.call("POST", &format!("/api/tasks/{secret_task}/comments"), Some(&admin_cookie), Some(json!({"content":"plumbing budget is huge"}))).await.body["id"].as_i64().unwrap();
    let note = |body: Value| { let c = admin_cookie.clone(); async move { t.call("POST", "/api/notes", Some(&c), Some(body)).await.body["id"].as_i64().unwrap() } };
    let private = note(json!({"title":"Plumbing diary"})).await;
    let workspace = note(json!({"title":"Plumbing handbook","visibility":"workspace"})).await;
    let project_note = note(json!({"title":"Plumbing specs","visibility":"project","project_id":p1})).await;
    // Another workspace with the same words.
    let (_, _, other_cookie, other_project) = t.workspace("search-acl-other").await;
    let foreign = t.task(&other_cookie, other_project, "Foreign plumbing").await["id"].as_i64().unwrap();

    let admin = t.search(&admin_cookie, "q=plumbing").await;
    for (kind, id) in [("task", open_task), ("task", secret_task), ("comment", comment), ("note", private), ("note", workspace), ("note", project_note)] {
        assert!(has(&admin, kind, id), "admin should see {kind}:{id}: {:?}", hits(&admin));
    }
    assert!(!has(&admin, "task", foreign), "other workspace never leaks");
    assert_eq!(admin.body["counts"]["note"], 3);

    let member_res = t.search(&member_cookie, "q=plumbing").await;
    assert!(has(&member_res, "task", open_task) && has(&member_res, "note", workspace) && has(&member_res, "note", project_note));
    assert!(!has(&member_res, "task", secret_task) && !has(&member_res, "comment", comment) && !has(&member_res, "note", private));

    let client_res = t.search(&client_cookie, "q=plumbing").await;
    assert_eq!(hits(&client_res).len(), 1, "{:?}", hits(&client_res));
    assert!(has(&client_res, "task", open_task), "Clients: granted project only, never notes");

    // Trash hides a task and its comments; restore brings them back.
    assert_eq!(t.call("DELETE", &format!("/api/tasks/{secret_task}"), Some(&admin_cookie), None).await.status, StatusCode::NO_CONTENT);
    let res = t.search(&admin_cookie, "q=plumbing").await;
    assert!(!has(&res, "task", secret_task) && !has(&res, "comment", comment));
    assert_eq!(t.call("POST", &format!("/api/tasks/{secret_task}/restore"), Some(&admin_cookie), None).await.status, StatusCode::OK);
    let res = t.search(&admin_cookie, "q=plumbing").await;
    assert!(has(&res, "task", secret_task) && has(&res, "comment", comment));

    // Archived projects disappear (tasks, comments, project notes — for the author too).
    assert_eq!(t.call("POST", &format!("/api/projects/{p1}/archive"), Some(&admin_cookie), None).await.status, StatusCode::OK);
    let res = t.search(&admin_cookie, "q=plumbing").await;
    assert!(!has(&res, "task", open_task) && !has(&res, "note", project_note) && !has(&res, "project", p1));
    assert!(has(&res, "task", secret_task));
    assert_eq!(t.call("POST", &format!("/api/projects/{p1}/restore"), Some(&admin_cookie), None).await.status, StatusCode::OK);
    assert!(has(&t.search(&admin_cookie, "q=plumbing").await, "task", open_task));

    // Trashed notes are gone, project filter limits everything to one project.
    assert_eq!(t.call("DELETE", &format!("/api/notes/{workspace}"), Some(&admin_cookie), None).await.status, StatusCode::NO_CONTENT);
    let res = t.search(&admin_cookie, &format!("q=plumbing&project_id={p1}")).await;
    let mut got = hits(&res);
    got.sort();
    assert_eq!(got, [format!("note:{project_note}"), format!("task:{open_task}")]);

    // Private comments: employees find them, Clients never do.
    let private_comment = t.call("POST", &format!("/api/tasks/{open_task}/comments"), Some(&admin_cookie), Some(json!({"content":"zanzibar","private":true}))).await.body["id"].as_i64().unwrap();
    assert!(has(&t.search(&member_cookie, "q=zanzibar").await, "comment", private_comment));
    assert_eq!(t.search(&client_cookie, "q=zanzibar").await.body["total"], 0);
    assert_eq!(t.call("GET", "/api/search?q=x", None, None).await.status, StatusCode::UNAUTHORIZED);
}

#[tokio::test]
async fn search_matching_ranking_and_highlights() {
    let t = &TestApp::new(202);
    let (_, _, cookie, project) = t.workspace("search-rank").await;
    let identifier = t.call("GET", "/api/workspace", Some(&cookie), None).await.body["projects"][0]["identifier"].as_str().unwrap().to_string();
    let first = t.task(&cookie, project, "Fix plumbing in the kitchen").await;
    let second = t.task(&cookie, project, "Order tiles").await["id"].as_i64().unwrap();
    let doc = json!({"type":"doc","content":[{"type":"paragraph","content":[{"type":"text","text":"Bathroom plumbing needs new pipes"}]}]});
    t.call("PATCH", &format!("/api/tasks/{second}"), Some(&cookie), Some(json!({"description": doc.to_string()}))).await;
    let first_id = first["id"].as_i64().unwrap();

    // Exact: title match first, then the description match; highlight segments, never HTML.
    let res = t.search(&cookie, "q=plumbing&types=task").await;
    assert_eq!(hits(&res), [format!("task:{first_id}"), format!("task:{second}")]);
    let top = &res.body["hits"][0];
    assert_eq!(top["key"], format!("{identifier}-{}", first["seq"]));
    assert!(top["title_segments"].as_array().unwrap().iter().any(|s| s["text"] == "plumbing" && s["match"] == true));
    let snippet = &res.body["hits"][1]["snippet_segments"];
    assert!(snippet.as_array().unwrap().iter().any(|s| s["text"] == "plumbing" && s["match"] == true), "{snippet}");
    // Fuzzy (typo) and prefix; fuzzy can be switched off.
    assert_eq!(hits(&t.search(&cookie, "q=plumbng&types=task").await).len(), 2);
    assert_eq!(t.search(&cookie, "q=plumbng&types=task&fuzzy=off").await.body["total"], 0);
    assert_eq!(hits(&t.search(&cookie, "q=kitch").await), [format!("task:{first_id}")]);
    // Task key jumps to the task.
    let res = t.search(&cookie, &format!("q={identifier}-{}", first["seq"])).await;
    assert_eq!(hits(&res)[0], format!("task:{first_id}"));
    // Projects are searchable by name.
    assert!(has(&t.search(&cookie, "q=websit").await, "project", project));
}

#[tokio::test]
async fn search_follows_writes_and_tag_filters() {
    let t = &TestApp::new(203);
    let (_, admin, cookie, project) = t.workspace("search-live").await;
    let task = t.task(&cookie, project, "Quarterly report").await["id"].as_i64().unwrap();
    assert!(has(&t.search(&cookie, "q=quarterly").await, "task", task));
    // Rename: visible right after the write (queries catch up with the change log).
    t.call("PATCH", &format!("/api/tasks/{task}"), Some(&cookie), Some(json!({"title":"Annual summary"}))).await;
    assert_eq!(t.search(&cookie, "q=quarterly").await.body["total"], 0);
    assert!(has(&t.search(&cookie, "q=annual").await, "task", task));
    // Comments: create, edit, delete.
    let comment = t.call("POST", &format!("/api/tasks/{task}/comments"), Some(&cookie), Some(json!({"content":"waiting on invoices"}))).await.body["id"].as_i64().unwrap();
    let res = t.search(&cookie, "q=invoices").await;
    assert_eq!(res.body["hits"][0]["task_id"], task);
    assert_eq!(res.body["hits"][0]["title"], "Annual summary");
    t.call("PATCH", &format!("/api/comments/{comment}"), Some(&cookie), Some(json!({"content":"waiting on receipts"}))).await;
    assert!(has(&t.search(&cookie, "q=receipts").await, "comment", comment));
    t.call("DELETE", &format!("/api/comments/{comment}"), Some(&cookie), None).await;
    assert_eq!(t.search(&cookie, "q=receipts").await.body["total"], 0);
    // Assignee name and member renames.
    t.call("PATCH", &format!("/api/tasks/{task}"), Some(&cookie), Some(json!({"assignee_id": admin}))).await;
    t.exec(|db| db.execute("UPDATE members SET name='Bartholomew' WHERE id=?", [admin])).unwrap();
    assert!(has(&t.search(&cookie, "q=bartholomew").await, "task", task));
    // The background indexer applies changes on its own too.
    t.exec(|db| db.execute("UPDATE tasks SET title='Backlog grooming' WHERE id=?", [task])).unwrap();
    let mut applied = false;
    for _ in 0..50 {
        // Only looks at the index (no catch-up), so this waits for the indexer thread.
        if t.state.search.has_title("Backlog grooming") { applied = true; break; }
        tokio::time::sleep(std::time::Duration::from_millis(50)).await;
    }
    assert!(applied, "indexer thread applied the change without a query");

    // Notes with tags: tag filters prefix-expand, all tags must match; tags alone browse.
    let note = |title: &str| { let body = json!({"title": title, "visibility":"workspace"}); let c = cookie.clone(); async move { t.call("POST", "/api/notes", Some(&c), Some(body)).await.body["id"].as_i64().unwrap() } };
    let both = note("Tap water #sanitairkamer #work/client").await;
    let one = note("Shower water #sanitair").await;
    let res = t.search(&cookie, "q=water&tags=sani").await;
    assert_eq!(res.body["total"], 2);
    let res = t.search(&cookie, "q=water&tags=sani,work").await;
    assert_eq!(hits(&res), [format!("note:{both}")]);
    assert_eq!(res.body["hits"][0]["tags"], json!(["sanitairkamer", "work/client"]));
    let res = t.search(&cookie, "tags=%23sanitair&types=note").await;
    assert_eq!(res.body["total"], 2, "tags without text list the tagged notes");
    let _ = one;
    // Note content edits.
    let doc = json!({"type":"doc","content":[{"type":"paragraph","content":[{"type":"text","text":"call the plumber tomorrow"}]}]});
    t.call("PATCH", &format!("/api/notes/{both}"), Some(&cookie), Some(json!({"content": doc.to_string()}))).await;
    assert!(has(&t.search(&cookie, "q=plumber").await, "note", both));
}

#[tokio::test]
async fn search_finds_custom_property_values() {
    let t = &TestApp::new(209);
    let (_, _, admin, project) = t.workspace("search-props").await;
    let admin = &admin;
    let task = t.task(admin, project, "Bypass proof print").await["id"].as_i64().unwrap();
    let field = |body: Value| async move {
        let res = t.call("POST", &format!("/api/projects/{project}/fields"), Some(admin), Some(body)).await;
        assert_eq!(res.status, StatusCode::OK, "{:?}", res.body);
        res.body
    };
    let asana = field(json!({"name": "Asana", "kind": "text"})).await["id"].as_i64().unwrap();
    let team = field(json!({"name": "Team", "kind": "select", "options": [{"label": "Marketing", "color": "#ff0000"}]})).await;
    let (team_id, option) = (team["id"].as_i64().unwrap(), team["options"][0]["id"].as_str().unwrap().to_string());
    let patch = |fields: Value| async move {
        let res = t.call("PATCH", &format!("/api/tasks/{task}"), Some(admin), Some(json!({"fields": fields}))).await;
        assert_eq!(res.status, StatusCode::OK, "{:?}", res.body);
    };
    patch(json!({asana.to_string(): "ASANA-1214087720644885", team_id.to_string(): option})).await;

    // Text values and select labels are found, and show up in the snippet.
    let res = t.search(admin, "q=1214087720644885").await;
    assert!(has(&res, "task", task), "{:?}", res.body);
    assert!(res.body["hits"][0]["snippet_segments"].to_string().contains("1214087720644885"));
    assert!(has(&t.search(admin, "q=marketing").await, "task", task));
    // Digits from the end or the middle of the value find it too (the whole number is highlighted).
    assert!(has(&t.search(admin, "q=0877").await, "task", task));
    let res = t.search(admin, "q=4885").await;
    assert!(has(&res, "task", task), "{:?}", res.body);
    assert!(res.body["hits"][0]["snippet_segments"].to_string().contains(r#"{"match":true,"text":"1214087720644885"}"#), "{:?}", res.body);
    // Renaming the option, changing and clearing the value are picked up.
    let opts = json!({"options": [{"id": option, "label": "Growth", "color": "#ff0000"}]});
    assert_eq!(t.call("PUT", &format!("/api/fields/{team_id}"), Some(admin), Some(opts)).await.status, StatusCode::OK);
    assert!(has(&t.search(admin, "q=growth").await, "task", task));
    assert!(!has(&t.search(admin, "q=marketing").await, "task", task));
    patch(json!({asana.to_string(): "ASANA-99887766"})).await;
    assert!(!has(&t.search(admin, "q=1214087720644885").await, "task", task));
    assert!(has(&t.search(admin, "q=99887766").await, "task", task));
    assert!(has(&t.search(admin, "q=766").await, "task", task));
    assert!(!has(&t.search(admin, "q=4885").await, "task", task));
    patch(json!({asana.to_string(): null})).await;
    assert!(!has(&t.search(admin, "q=99887766").await, "task", task));
    // Deleting the property (its values go by ON DELETE CASCADE) drops them from the index too.
    assert_eq!(t.call("DELETE", &format!("/api/fields/{team_id}"), Some(admin), None).await.status, StatusCode::NO_CONTENT);
    assert!(!has(&t.search(admin, "q=growth").await, "task", task));
}

#[tokio::test]
async fn custom_property_search_edge_cases() {
    let t = &TestApp::new(210);
    let (_, _, admin, project) = t.workspace("search-props-edge").await;
    let admin = &admin;
    let field = |p: i64, body: Value| async move {
        let res = t.call("POST", &format!("/api/projects/{p}/fields"), Some(admin), Some(body)).await;
        assert_eq!(res.status, StatusCode::OK, "{:?}", res.body);
        res.body
    };
    let patch = |task: i64, body: Value| async move {
        let res = t.call("PATCH", &format!("/api/tasks/{task}"), Some(admin), Some(body)).await;
        assert_eq!(res.status, StatusCode::OK, "{:?}", res.body);
    };
    let found = |q: &'static str, task: i64| async move { has(&t.search(admin, &format!("q={q}")).await, "task", task) };
    let task = t.task(admin, project, "Quarterly report").await["id"].as_i64().unwrap();
    let other = t.task(admin, project, "Unrelated chore").await["id"].as_i64().unwrap();

    // Multi-select: every chosen label is indexed; renaming one option reindexes.
    let tags = field(project, json!({"name": "Channels", "kind": "multi_select", "options": [
        {"label": "Newsletter", "color": "#ff0000"}, {"label": "Podcast", "color": "#00ff00"}, {"label": "Billboard", "color": "#0000ff"}]})).await;
    let (tags_id, opt) = (tags["id"].as_i64().unwrap(), |i: usize| tags["options"][i]["id"].as_str().unwrap().to_string());
    patch(task, json!({"fields": {tags_id.to_string(): [opt(0), opt(1)]}})).await;
    assert!(found("newsletter", task).await && found("podcast", task).await && !found("billboard", task).await);
    let renamed = json!({"options": [{"id": opt(0), "label": "Mailing", "color": "#ff0000"}, {"id": opt(1), "label": "Podcast", "color": "#00ff00"}, {"id": opt(2), "label": "Billboard", "color": "#0000ff"}]});
    assert_eq!(t.call("PUT", &format!("/api/fields/{tags_id}"), Some(admin), Some(renamed)).await.status, StatusCode::OK);
    assert!(found("mailing", task).await && !found("newsletter", task).await);

    // Numbers are words; person, date and checkbox values are not indexed.
    let budget = field(project, json!({"name": "Budget", "kind": "number"})).await["id"].as_i64().unwrap();
    let launch = field(project, json!({"name": "Launch", "kind": "date"})).await["id"].as_i64().unwrap();
    let done = field(project, json!({"name": "Signed off", "kind": "checkbox"})).await["id"].as_i64().unwrap();
    patch(task, json!({"fields": {budget.to_string(): 734912, launch.to_string(): "2031-07-19", done.to_string(): true}})).await;
    assert!(found("734912", task).await);
    assert!(!found("2031", task).await && !found("true", task).await);

    // Trashed tasks drop out with their values; a restore brings them back.
    assert_eq!(t.call("DELETE", &format!("/api/tasks/{task}"), Some(admin), None).await.status, StatusCode::NO_CONTENT);
    assert!(!found("734912", task).await);
    assert_eq!(t.call("POST", &format!("/api/tasks/{task}/restore"), Some(admin), None).await.status, StatusCode::OK);
    assert!(found("734912", task).await);

    // Moving to a project without a matching property drops its values from the task (and the index);
    // a matching property (same name + kind) carries them over.
    let target = t.call("POST", "/api/projects", Some(admin), Some(json!({"name":"Archive box","description":"","color":"#ff6600","icon":"globe"}))).await.body["id"].as_i64().unwrap();
    field(target, json!({"name": "budget", "kind": "number"})).await;
    patch(task, json!({"project_id": target})).await;
    assert!(found("734912", task).await, "carried over by name");
    assert!(!found("podcast", task).await, "no Channels property in the target");

    // A corrupt stored value or option list (written outside the API) never breaks indexing.
    t.exec(|db| {
        db.execute("INSERT INTO task_field_values(task_id, field_id, value) VALUES(?, ?, 'not json {')", params![other, budget]).unwrap();
        db.execute("UPDATE fields SET options='[{broken' WHERE id=?", [tags_id]).unwrap();
        db.execute("UPDATE tasks SET title='Unrelated chore again' WHERE id=?", [other]).unwrap();
    });
    assert!(found("again", other).await);
    assert!(found("734912", task).await);
}
