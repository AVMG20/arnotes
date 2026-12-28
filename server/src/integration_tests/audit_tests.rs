// Regression tests for the 2026-12-28 backend audit: one per bug, named after what must hold.
use super::*;

async fn project(t: &TestApp, cookie: &str, name: &str) -> i64 {
    let res = t.call("POST", "/api/projects", Some(cookie), Some(json!({"name":name,"description":"","color":"#3366ff","icon":"globe"}))).await;
    assert_eq!(res.status, StatusCode::OK, "{:?}", res.body);
    res.body["id"].as_i64().unwrap()
}
fn person(t: &TestApp, group: i64, name: &str, projects: &[(i64, &str)]) -> (i64, String) {
    let id = t.member(name, &format!("{name}@audit.example"), None);
    t.join(group, id, "Member");
    for (p, role) in projects { t.grant(*p, id, role); }
    (id, t.session(id, Some(group)))
}
async fn patch(t: &TestApp, cookie: &str, task: i64, body: Value) -> Res { t.call("PATCH", &format!("/api/tasks/{task}"), Some(cookie), Some(body)).await }
fn count(t: &TestApp, sql: &str) -> i64 { t.exec(|db| db.query_row(sql, [], |r| r.get(0)).unwrap()) }

#[tokio::test]
async fn a_restart_adds_no_demo_labels_or_properties() {
    let t = &TestApp::new(25);
    let (_, _, cookie, project) = t.workspace("restart").await;
    t.task(&cookie, project, "Real work").await;
    let _ = t.restart();
    let rows = |table: &str| count(t, &format!("SELECT COUNT(*) FROM {table}"));
    assert_eq!((rows("labels"), rows("task_labels"), rows("fields"), rows("task_field_values")), (0, 0, 0, 0), "a workspace without labels / properties stays that way");
}

#[tokio::test]
async fn events_go_out_after_the_commit_and_never_for_a_failed_write() {
    let t = &TestApp::new(26);
    let (group, admin, _, project) = t.workspace("outbox").await;
    let mut rx = t.state.events.subscribe();
    let event = json!({"type":"label_changed","group_id":group,"actor_id":admin});
    let (st, e) = (t.state.clone(), event.clone());
    let failed: Result<(), ApiError> = t.state.write_tx(move |db| {
        db.execute("UPDATE projects SET name='Half done' WHERE id=?", [project])?;
        st.emit(e);
        Err(bad_request("too late"))
    }).await;
    assert!(failed.is_err() && drain_events(&mut rx).is_empty(), "nobody hears of a change that was rolled back");
    let (st, mut inside, e) = (t.state.clone(), t.state.events.subscribe(), event.clone());
    t.state.write_tx(move |_| { st.emit(e); assert!(inside.try_recv().is_err(), "not before the commit"); Ok(()) }).await.unwrap();
    assert_eq!(drain_events(&mut rx).into_iter().map(|(_, v)| v).collect::<Vec<_>>(), vec![event]);
    t.state.emit(json!({"type":"label_changed","group_id":group}));
    assert_eq!(drain_events(&mut rx).len(), 1, "outside a transaction: at once");
}

#[tokio::test]
async fn a_move_tells_people_who_lose_sight_of_the_task() {
    let t = &TestApp::new(27);
    let (group, _, admin, web) = t.workspace("moveaway").await;
    let secret = project(t, &admin, "Secret").await;
    let (web_only, _) = person(t, group, "webonly", &[(web, "viewer")]);
    person(t, group, "both", &[(web, "editor"), (secret, "viewer")]);
    let task = t.task(&admin, web, "Parent").await["id"].as_i64().unwrap();
    let sub = t.call("POST", "/api/tasks", Some(&admin), Some(json!({"project_id":web,"title":"Sub","parent_id":task}))).await.body["id"].as_i64().unwrap();
    let mut rx = t.state.events.subscribe();
    assert_eq!(patch(t, &admin, task, json!({"project_id": secret})).await.status, StatusCode::OK);
    let mut gone: Vec<_> = drain_events(&mut rx).into_iter().filter(|(_, v)| v["type"] == "task_deleted")
        .map(|(e, v)| (e.target_member_id, e.project_id, v["task_id"].as_i64().unwrap(), v.get("task").is_some())).collect();
    gone.sort();
    assert_eq!(gone, vec![(Some(web_only), Some(web), task, false), (Some(web_only), Some(web), sub, false)], "only them, and without the task's content");
}

#[tokio::test]
async fn task_numbers_are_never_reused() {
    let t = &TestApp::new(28);
    let (_, _, admin, web) = t.workspace("seq").await;
    let ops = project(t, &admin, "Ops").await;
    let first = t.task(&admin, web, "One").await;
    let two = t.task(&admin, web, "Two").await;
    assert_eq!((first["seq"].as_i64(), two["seq"].as_i64()), (Some(1), Some(2)));
    assert_eq!(patch(t, &admin, two["id"].as_i64().unwrap(), json!({"project_id": ops})).await.body["seq"], 1);
    let three = t.task(&admin, web, "Three").await;
    assert_eq!(three["seq"], 3, "WEBS-2 was moved away: its number must not name another task");
    let id = three["id"].as_i64().unwrap();
    assert_eq!(t.call("DELETE", &format!("/api/tasks/{id}"), Some(&admin), None).await.status, StatusCode::NO_CONTENT);
    assert_eq!(t.call("DELETE", &format!("/api/tasks/{id}/permanent"), Some(&admin), None).await.status, StatusCode::NO_CONTENT);
    assert_eq!(t.task(&admin, web, "Four").await["seq"], 4);
    // Upgrading a database without the counter starts it at the highest number in use.
    t.exec(|db| db.execute("ALTER TABLE projects DROP COLUMN last_seq", []).unwrap());
    let _ = t.restart();
    assert_eq!(count(t, &format!("SELECT last_seq FROM projects WHERE id={web}")), 4);
}

#[tokio::test]
async fn a_column_with_only_trashed_tasks_can_be_deleted() {
    let t = &TestApp::new(29);
    let (_, _, admin, web) = t.workspace("trashedstate").await;
    let state = t.call("POST", &format!("/api/projects/{web}/states"), Some(&admin), Some(json!({"name":"Testing","category":"started"}))).await.body["id"].as_i64().unwrap();
    let mk = async |title: &str| t.call("POST", "/api/tasks", Some(&admin), Some(json!({"project_id":web,"title":title,"state_id":state}))).await.body["id"].as_i64().unwrap();
    let (trashed, live) = (mk("Trashed").await, mk("Live").await);
    t.call("DELETE", &format!("/api/tasks/{trashed}"), Some(&admin), None).await;
    let res = t.call("DELETE", &format!("/api/states/{state}"), Some(&admin), None).await;
    assert_eq!((res.status, res.body["error"].as_str()), (StatusCode::BAD_REQUEST, Some("Choose a state to move its 1 task to")), "only the visible task counts");
    t.call("DELETE", &format!("/api/tasks/{live}"), Some(&admin), None).await;
    let res = t.call("DELETE", &format!("/api/states/{state}"), Some(&admin), None).await;
    assert_eq!(res.status, StatusCode::NO_CONTENT, "{:?}", res.body);
    let restored = t.call("POST", &format!("/api/tasks/{trashed}/restore"), Some(&admin), None).await;
    assert_eq!((restored.status, restored.body["status"].as_str()), (StatusCode::OK, Some("in_progress")), "back in the closest column");
}

#[tokio::test]
async fn deleted_options_and_labels_do_not_block_later_edits() {
    let t = &TestApp::new(30);
    let (_, _, admin, web) = t.workspace("staleopts").await;
    let field = t.call("POST", &format!("/api/projects/{web}/fields"), Some(&admin), Some(json!({"name":"Areas","kind":"multi_select","options":[
        {"id":"aa","label":"A","color":"#888888"},{"id":"bb","label":"B","color":"#888888"},{"id":"cc","label":"C","color":"#888888"}]}))).await.body["id"].as_i64().unwrap();
    let label = t.call("POST", "/api/labels", Some(&admin), Some(json!({"name":"Old","color":"#ff0000"}))).await.body["id"].as_i64().unwrap();
    let key = field.to_string();
    let task = t.call("POST", "/api/tasks", Some(&admin), Some(json!({"project_id":web,"title":"T","fields":{&key:["aa","bb"]},"label_ids":[label]}))).await.body["id"].as_i64().unwrap();
    let template = t.call("POST", &format!("/api/projects/{web}/templates"), Some(&admin), Some(json!({"name":"Tpl","task_id":task}))).await;
    assert_eq!(template.status, StatusCode::OK, "{:?}", template.body);
    // Option B and the label go.
    let res = t.call("PUT", &format!("/api/fields/{field}"), Some(&admin), Some(json!({"options":[{"id":"aa","label":"A"},{"id":"cc","label":"C"}]}))).await;
    assert_eq!(res.status, StatusCode::OK, "{:?}", res.body);
    t.call("DELETE", &format!("/api/labels/{label}"), Some(&admin), None).await;

    // The client sends the stored list (with the leftover B) plus C.
    let res = patch(t, &admin, task, json!({"fields":{&key:["aa","bb","cc"]}})).await;
    assert_eq!((res.status, &res.body["fields"][&key]), (StatusCode::OK, &json!(["aa","cc"])), "{:?}", res.body);
    assert_eq!(patch(t, &admin, task, json!({"fields":{&key:["aa","bb"]}})).await.status, StatusCode::BAD_REQUEST, "B can't be picked again");

    // Editing the template sends its whole payload back.
    let mut payload = template.body["payload"].clone();
    payload["title"] = json!("New title");
    let uri = format!("/api/templates/{}", template.body["id"]);
    let res = t.call("PUT", &uri, Some(&admin), Some(json!({"payload":payload}))).await;
    assert_eq!(res.status, StatusCode::OK, "{:?}", res.body);
    assert_eq!((res.body["payload"]["title"].as_str(), &res.body["payload"]["label_ids"], &res.body["payload"]["fields"]), (Some("New title"), &json!([]), &json!({})));
    payload["label_ids"] = json!([label]);
    assert_eq!(t.call("PUT", &uri, Some(&admin), Some(json!({"payload":payload}))).await.status, StatusCode::BAD_REQUEST, "a new unknown label is still refused");

    // Save as template from a task that still holds the deleted option.
    t.exec(|db| db.execute("UPDATE task_field_values SET value='[\"bb\"]' WHERE task_id=?", [task]).unwrap());
    let res = t.call("POST", &format!("/api/projects/{web}/templates"), Some(&admin), Some(json!({"name":"Again","task_id":task}))).await;
    assert_eq!((res.status, &res.body["payload"]["fields"]), (StatusCode::OK, &json!({})), "{:?}", res.body);
}

#[tokio::test]
async fn updating_a_project_without_a_key_keeps_the_key() {
    let t = &TestApp::new(31);
    let (_, _, admin, web) = t.workspace("keepkey").await;
    let put = async |body: Value| t.call("PUT", &format!("/api/projects/{web}"), Some(&admin), Some(body)).await;
    let res = put(json!({"name":"Site","description":"","color":"#ff6600","icon":"globe","identifier":"web"})).await;
    assert_eq!(res.body["identifier"], "WEB");
    let res = put(json!({"name":"Totally different name","description":"x","color":"#ff6600","icon":"globe"})).await;
    assert_eq!((res.body["name"].as_str(), res.body["identifier"].as_str()), (Some("Totally different name"), Some("WEB")), "every task key would change otherwise");
}

#[tokio::test]
async fn dates_must_exist_on_the_calendar() {
    let t = &TestApp::new(32);
    let (_, _, admin, web) = t.workspace("caldates").await;
    let task = t.task(&admin, web, "T").await["id"].as_i64().unwrap();
    for bad in ["2027-02-29", "2026-02-31", "2026-04-31", "2026-00-01", "2026-1-1"] {
        assert_eq!(patch(t, &admin, task, json!({"due_date": bad})).await.status, StatusCode::BAD_REQUEST, "{bad}");
        assert_eq!(t.call("POST", "/api/tasks", Some(&admin), Some(json!({"project_id":web,"title":"x","start_date":bad}))).await.status, StatusCode::BAD_REQUEST, "{bad}");
        assert_eq!(t.call("POST", &format!("/api/projects/{web}/cycles"), Some(&admin), Some(json!({"name":"C","start_date":"2026-01-01","end_date":bad}))).await.status, StatusCode::BAD_REQUEST, "{bad}");
    }
    assert_eq!(patch(t, &admin, task, json!({"due_date": "2028-02-29"})).await.body["due_date"], "2028-02-29");
}

#[tokio::test]
async fn a_task_never_becomes_its_own_ancestor_however_deep() {
    let t = &TestApp::new(33);
    let (_, _, admin, web) = t.workspace("deepnest").await;
    let root = t.task(&admin, web, "Root").await["id"].as_i64().unwrap();
    let deepest = t.exec(|db| (0..100).fold(root, |parent, i| {
        db.execute("INSERT INTO tasks(project_id,seq,parent_id,title) VALUES(?,?,?,'n')", params![web, i + 2, parent]).unwrap();
        db.last_insert_rowid()
    }));
    let res = patch(t, &admin, root, json!({"parent_id": deepest})).await;
    assert_eq!((res.status, res.body["error"].as_str()), (StatusCode::BAD_REQUEST, Some("A task cannot be nested under its own subtask")));
}

#[tokio::test(flavor = "multi_thread")]
async fn concurrent_note_appends_all_survive() {
    let t = &TestApp::new(34);
    let (_, _, admin, _) = t.workspace("append").await;
    let note = t.call("POST", "/api/notes", Some(&admin), Some(json!({"title":"Log"}))).await.body["id"].as_i64().unwrap();
    let token = t.call("POST", "/api/mcp/tokens", Some(&admin), Some(json!({"name":"a","scopes":{"projects":"all","project_access":"write","notes":"all","notes_access":"write"}}))).await.body["token"].as_str().unwrap().to_string();
    let calls = (0..20).map(|i| {
        let req = Request::builder().method("POST").uri("/mcp").header("content-type", "application/json").header("authorization", format!("Bearer {token}"))
            .body(Body::from(json!({"jsonrpc":"2.0","id":1,"method":"tools/call","params":{"name":"update_note","arguments":{"note":note,"append_markdown":format!("line-{i}.")}}}).to_string())).unwrap();
        tokio::spawn(t.app.clone().oneshot(req))
    }).collect::<Vec<_>>();
    for c in calls { assert_eq!(c.await.unwrap().unwrap().status(), StatusCode::OK); }
    let content = t.call("GET", &format!("/api/notes/{note}"), Some(&admin), None).await.body["content"].as_str().unwrap().to_string();
    let missing: Vec<i32> = (0..20).filter(|i| !content.contains(&format!("line-{i}."))).collect();
    assert!(missing.is_empty(), "lost appends: {missing:?}");
}

#[tokio::test]
async fn hostile_markdown_does_not_take_the_server_down() {
    let t = &TestApp::new(35);
    let (_, _, admin, web) = t.workspace("deepmd").await;
    let res = t.call("POST", "/api/tasks", Some(&admin), Some(json!({"project_id":web,"title":"Deep","description_markdown":format!("{} still here", ">".repeat(90_000))}))).await;
    assert_eq!(res.status, StatusCode::OK, "{:?}", res.body);
    assert!(res.body["description"].as_str().unwrap().contains("still here"));
}

/// Runs `f` while another thread holds the writer, as a long write would.
async fn while_writing<T>(t: &TestApp, f: impl std::future::Future<Output = T>) -> T {
    let (db, (locked, is_locked), (done, is_done)) = (t.state.db.clone(), std::sync::mpsc::channel(), std::sync::mpsc::channel::<()>());
    let holder = std::thread::spawn(move || { let _writer = db.writer(); locked.send(()).unwrap(); let _ = is_done.recv(); });
    is_locked.recv().unwrap();
    let out = tokio::time::timeout(std::time::Duration::from_secs(5), f).await;
    drop(done);
    holder.join().unwrap();
    out.expect("must not wait for the writer")
}

#[tokio::test]
async fn inbox_reads_and_import_previews_do_not_wait_for_the_writer() {
    let t = &TestApp::new(36);
    let (_, _, admin, web) = t.workspace("nowriter").await;
    t.task(&admin, web, "T").await;
    while_writing(t, async {
        assert_eq!(t.call("GET", "/api/inbox/count", Some(&admin), None).await.body["unread"], 0);
        assert_eq!(t.call("GET", "/api/inbox", Some(&admin), None).await.status, StatusCode::OK);
        // The import dialog's preview (POST, but it writes nothing).
        let res = t.call("POST", &format!("/api/projects/{web}/import"), Some(&admin), Some(json!({"csv":"Title\nA\nB","mapping":{"title":0},"dry_run":true}))).await;
        assert_eq!((res.status, res.body["created"].as_i64()), (StatusCode::OK, Some(2)));
    }).await;
}

#[tokio::test]
async fn an_aborted_restore_upload_leaves_no_file_behind() {
    let t = &TestApp::new(37);
    let (_, _, admin, _) = t.workspace("restoreup").await; // first account = instance admin
    let cut_off = "--b\r\nContent-Disposition: form-data; name=\"file\"; filename=\"x.db\"\r\n\r\nSQLite format 3 and then the connection drops";
    let req = Request::builder().method("POST").uri("/api/system/restore").header("host", "localhost:3001").header("cookie", &admin)
        .header("content-type", "multipart/form-data; boundary=b").body(Body::from(cut_off)).unwrap();
    assert_eq!(t.send(&t.app, req).await.status, StatusCode::BAD_REQUEST);
    let left: Vec<String> = std::fs::read_dir(t.dir.path()).unwrap().flatten().map(|e| e.file_name().to_string_lossy().into_owned()).filter(|n| n.contains("restore")).collect();
    assert!(left.is_empty(), "{left:?}");
}

/// Hot lookups must stay index seeks: without them a create costs milliseconds and a 3,000-row
/// import held the writer for 48 s in a 10,000-task project.
#[tokio::test]
async fn hot_queries_use_their_indexes() {
    let t = &TestApp::new(38);
    let plan = |sql: &str| t.exec(|db| db.prepare(&format!("EXPLAIN QUERY PLAN {sql}")).unwrap().query_map([], |r| r.get::<_, String>(3)).unwrap().map(Result::unwrap).collect::<Vec<_>>().join(" | "));
    for (sql, index) in [
        ("SELECT COALESCE(MAX(seq),0) FROM tasks WHERE project_id=1", "COVERING INDEX idx_tasks_project_seq"),
        ("SELECT COALESCE(MAX(position),0)+1024.0 FROM tasks WHERE state_id=1", "COVERING INDEX idx_tasks_state_position"),
        ("SELECT id FROM tasks WHERE assignee_id=1 AND due_date IS NOT NULL AND due_date>=date('now','-7 day') AND due_date<=date('now','+1 day')", "idx_tasks_assignee_due"),
        ("SELECT id FROM notifications WHERE member_id=1 AND group_id=1 AND task_id=1 AND read_at IS NULL AND archived_at IS NULL ORDER BY id DESC LIMIT 1", "idx_notifications_unread"),
        ("DELETE FROM notifications WHERE comment_id=1 AND note_id IS NULL", "idx_notifications_comment"),
    ] {
        let plan = plan(sql);
        assert!(plan.contains(index), "{sql}: {plan}");
    }
}

#[tokio::test]
async fn live_drafts_follow_a_task_to_its_new_project() {
    let t = &TestApp::new(39);
    let (group, admin_id, admin, web) = t.workspace("draftmove").await;
    let secret = project(t, &admin, "Secret").await;
    let task = t.task(&admin, web, "T").await["id"].as_i64().unwrap();
    let mut socket = realtime::TestSocket::open(admin_id, group, "Admin");
    let draft = json!({"type":"draft","task_id":task,"field":"title","content":"typing"});
    let mut rx = t.state.events.subscribe();
    socket.send(&t.state, draft.clone());
    assert_eq!(patch(t, &admin, task, json!({"project_id": secret})).await.status, StatusCode::OK);
    socket.send(&t.state, draft);
    let audiences: Vec<_> = drain_events(&mut rx).into_iter().filter(|(_, v)| v["type"] == "draft").map(|(e, _)| e.project_id).collect();
    assert_eq!(audiences, vec![Some(web), Some(secret)], "the old project's members must not keep reading along");
}

#[tokio::test]
async fn a_missing_asset_is_a_404_and_never_cached_as_a_script() {
    let t = &TestApp::new(70);
    let ok = t.call("GET", "/assets/index-abc.js", None, None).await;
    assert_eq!(ok.status, StatusCode::OK);
    assert!(ok.headers["cache-control"].to_str().unwrap().contains("immutable"));
    let gone = t.call("GET", "/assets/index-old.js", None, None).await;
    assert_eq!(gone.status, StatusCode::NOT_FOUND);
    assert_eq!(gone.headers["cache-control"], "no-cache");
    assert_eq!(t.call("GET", "/invite/abc", None, None).await.status, StatusCode::OK, "deep links still get the app");
}
