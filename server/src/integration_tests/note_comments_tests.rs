// Integration tests for inline note comments (note_comments.rs): permission matrix, validation,
// realtime audience and cascade with the note.
use super::*;

async fn post_comment(t: &TestApp, cookie: &str, note: i64, body: Value) -> Res {
    t.call("POST", &format!("/api/notes/{note}/comments"), Some(cookie), Some(body)).await
}
fn cid(res: &Res) -> i64 {
    assert_eq!(res.status, StatusCode::OK, "{:?}", res.body);
    res.body["id"].as_i64().unwrap()
}

#[tokio::test]
async fn note_comments_permission_matrix() {
    let t = &TestApp::new(120);
    let (group, admin, admin_cookie, project) = t.workspace("ncomments").await;
    let mk = |name: &str, role: &str| { let id = t.member(name, &format!("{name}@ncomments.example"), None); t.join(group, id, role); (id, t.session(id, Some(group))) };
    let (author, author_cookie) = mk("author", "Member");
    let (other, other_cookie) = mk("other", "Member");
    let (viewer, viewer_cookie) = mk("viewer", "Member");
    let (client, client_cookie) = mk("client", "Client");
    t.grant(project, author, "editor");
    t.grant(project, viewer, "viewer");
    t.grant(project, client, "viewer");
    let (_, _, outsider_cookie, _) = t.workspace("ncomments-elsewhere").await;

    let note = |body: Value| { let c = author_cookie.clone(); async move { t.call("POST", "/api/notes", Some(&c), Some(body)).await.body["id"].as_i64().unwrap() } };
    let private = note(json!({"title":"Mine"})).await;
    let workspace = note(json!({"title":"Team","visibility":"workspace"})).await;
    let project_note = note(json!({"title":"Spec","visibility":"project","project_id":project})).await;
    let list = |c: String, n: i64| async move { t.call("GET", &format!("/api/notes/{n}/comments"), Some(&c), None).await };

    // List + create: anyone who can view the note; everyone else gets 404.
    let mut rx = t.state.events.subscribe();
    let mine = cid(&post_comment(t, &author_cookie, private, json!({"anchor":"anchor_private1","quote":"  some\n text ","body":"  note to self  "})).await);
    let events = drain_events(&mut rx);
    let (ev, v) = events.iter().find(|(_, v)| v["type"] == "note_comment").unwrap();
    assert_eq!((ev.target_member_id, ev.employees_only, ev.project_id), (Some(author), true, None), "private note → author only (never Clients)");
    assert_eq!((v["note_id"].as_i64(), v["comment"]["quote"].as_str(), v["comment"]["body"].as_str()), (Some(private), Some("some text"), Some("note to self")));
    for c in [&other_cookie, &admin_cookie, &client_cookie, &outsider_cookie] {
        assert_eq!(list(c.to_string(), private).await.status, StatusCode::NOT_FOUND);
        assert_eq!(post_comment(t, c, private, json!({"body":"hi"})).await.status, StatusCode::NOT_FOUND);
        assert_eq!(t.call("PATCH", &format!("/api/note-comments/{mine}"), Some(c), Some(json!({"resolved":true}))).await.status, StatusCode::NOT_FOUND);
        assert_eq!(t.call("DELETE", &format!("/api/note-comments/{mine}"), Some(c), None).await.status, StatusCode::NOT_FOUND);
    }

    let by_other = cid(&post_comment(t, &other_cookie, workspace, json!({"anchor":"ws_anchor_1","quote":"Team","body":"Looks good"})).await);
    let by_author_ws = cid(&post_comment(t, &author_cookie, workspace, json!({"body":"unanchored"})).await);
    let events = drain_events(&mut rx);
    assert!(events.iter().filter(|(_, v)| v["type"] == "note_comment").all(|(e, _)| e.employees_only && e.target_member_id.is_none()), "workspace note → employees");
    assert_eq!(list(client_cookie.clone(), workspace).await.status, StatusCode::NOT_FOUND, "Clients never see workspace notes");
    assert_eq!(list(outsider_cookie.clone(), workspace).await.status, StatusCode::NOT_FOUND);
    let listed = list(admin_cookie.clone(), workspace).await;
    assert_eq!(ids(&listed), vec![by_other, by_author_ws]);
    assert_eq!(listed.body[1]["anchor"], Value::Null);

    // Project note: read-only viewers still comment; Clients never see notes, even with project access.
    let by_viewer = cid(&post_comment(t, &viewer_cookie, project_note, json!({"quote":"Spec","body":"Question"})).await);
    assert_eq!(post_comment(t, &client_cookie, project_note, json!({"body":"From the client"})).await.status, StatusCode::NOT_FOUND);
    assert_eq!(list(client_cookie.clone(), project_note).await.status, StatusCode::NOT_FOUND);
    let by_author = cid(&post_comment(t, &author_cookie, project_note, json!({"anchor":"proj_anchor","quote":"Spec","body":"Answer"})).await);
    assert_eq!(post_comment(t, &other_cookie, project_note, json!({"body":"no access"})).await.status, StatusCode::NOT_FOUND);
    let events = drain_events(&mut rx);
    assert!(events.iter().filter(|(_, v)| v["type"] == "note_comment").all(|(e, _)| e.project_id == Some(project) && e.employees_only), "project note → project ACL, employees only");

    let patch = |c: String, id: i64, body: Value| async move { t.call("PATCH", &format!("/api/note-comments/{id}"), Some(&c), Some(body)).await };
    // Edit body: the comment's author only.
    assert_eq!(patch(author_cookie.clone(), by_viewer, json!({"body":"hijack"})).await.status, StatusCode::FORBIDDEN);
    assert_eq!(patch(admin_cookie.clone(), by_viewer, json!({"body":"hijack"})).await.status, StatusCode::FORBIDDEN);
    let edited = patch(viewer_cookie.clone(), by_viewer, json!({"body":"Better question"})).await;
    assert_eq!((edited.status, edited.body["body"].as_str()), (StatusCode::OK, Some("Better question")));
    assert_eq!(patch(viewer_cookie.clone(), by_viewer, json!({"body":"  "})).await.status, StatusCode::BAD_REQUEST);

    // Resolve / reopen: note editors, or the comment's author.
    assert_eq!(patch(viewer_cookie.clone(), by_author, json!({"resolved":true})).await.status, StatusCode::FORBIDDEN, "viewers can't resolve others' comments");
    assert_eq!(patch(client_cookie.clone(), by_viewer, json!({"resolved":true})).await.status, StatusCode::NOT_FOUND);
    let resolved = patch(author_cookie.clone(), by_viewer, json!({"resolved":true})).await;
    assert_eq!((resolved.status, resolved.body["resolved_by"].as_i64()), (StatusCode::OK, Some(author)), "note editor");
    let reopened = patch(admin_cookie.clone(), by_viewer, json!({"resolved":false})).await;
    assert_eq!((reopened.status, reopened.body["resolved_at"].clone(), reopened.body["resolved_by"].clone()), (StatusCode::OK, Value::Null, Value::Null), "Admins edit project notes");
    assert_eq!(patch(other_cookie.clone(), by_author_ws, json!({"resolved":true})).await.status, StatusCode::OK, "any employee edits workspace notes");

    // Delete: the comment's author, the note's author, or an Admin (non-private notes).
    let del = |c: String, id: i64| async move { t.call("DELETE", &format!("/api/note-comments/{id}"), Some(&c), None).await.status };
    assert_eq!(del(viewer_cookie.clone(), by_author).await, StatusCode::FORBIDDEN);
    assert_eq!(del(other_cookie.clone(), by_author_ws).await, StatusCode::FORBIDDEN, "editing rights don't include deleting others' comments");
    assert_eq!(del(author_cookie.clone(), by_other).await, StatusCode::NO_CONTENT, "note author");
    assert_eq!(del(client_cookie.clone(), by_viewer).await, StatusCode::NOT_FOUND);
    assert_eq!(del(admin_cookie.clone(), by_viewer).await, StatusCode::NO_CONTENT, "Admin, shared note");
    assert_eq!(del(author_cookie.clone(), mine).await, StatusCode::NO_CONTENT);
    assert_eq!(del(author_cookie.clone(), mine).await, StatusCode::NOT_FOUND);
    let events = drain_events(&mut rx);
    assert!(events.iter().any(|(e, v)| v["type"] == "note_comment" && v["deleted"] == true && v["id"].as_i64() == Some(by_other) && v["note_id"].as_i64() == Some(workspace) && e.employees_only));
    assert_eq!(ids(&list(viewer_cookie.clone(), project_note).await), vec![by_author]);
    let _ = (admin, other, client);
}

#[tokio::test]
async fn note_comments_validation_and_cascade() {
    let t = &TestApp::new(121);
    let (group, _admin, admin_cookie, project) = t.workspace("ncascade").await;
    let member = t.member("m", "m@ncascade.example", None);
    t.join(group, member, "Member");
    t.grant(project, member, "editor");
    let cookie = t.session(member, Some(group));
    let note = t.call("POST", "/api/notes", Some(&cookie), Some(json!({"title":"Doc","visibility":"workspace"}))).await.body["id"].as_i64().unwrap();

    for (body, why) in [
        (json!({"body":""}), "empty body"),
        (json!({"body":"x".repeat(5001)}), "body too long"),
        (json!({"anchor":"short","body":"x"}), "anchor too short"),
        (json!({"anchor":"bad anchor!","body":"x"}), "anchor charset"),
        (json!({"anchor":"a".repeat(41),"body":"x"}), "anchor too long"),
        (json!({"quote":"x"}), "missing body"),
    ] {
        let status = post_comment(t, &cookie, note, body).await.status;
        assert!(status == StatusCode::BAD_REQUEST || status == StatusCode::UNPROCESSABLE_ENTITY, "{why}: {status}");
    }
    let long = post_comment(t, &cookie, note, json!({"anchor":"dup_anchor","quote":"q".repeat(900),"body":"ok"})).await;
    assert_eq!(long.body["quote"].as_str().unwrap().chars().count(), 500, "quotes are cut, not refused");
    assert_eq!(post_comment(t, &cookie, note, json!({"anchor":"dup_anchor","body":"again"})).await.status, StatusCode::CONFLICT);
    let first = cid(&long);
    let unchanged = t.call("PATCH", &format!("/api/note-comments/{first}"), Some(&cookie), Some(json!({}))).await;
    assert_eq!((unchanged.status, unchanged.body["id"].as_i64()), (StatusCode::OK, Some(first)));
    assert_eq!(post_comment(t, &cookie, 999_999, json!({"body":"x"})).await.status, StatusCode::NOT_FOUND);

    // Trashed note: comments are hidden (404) and come back with the note.
    assert_eq!(t.call("DELETE", &format!("/api/notes/{note}"), Some(&cookie), None).await.status, StatusCode::NO_CONTENT);
    assert_eq!(t.call("GET", &format!("/api/notes/{note}/comments"), Some(&cookie), None).await.status, StatusCode::NOT_FOUND);
    assert_eq!(post_comment(t, &cookie, note, json!({"body":"x"})).await.status, StatusCode::NOT_FOUND);
    assert_eq!(t.call("PATCH", &format!("/api/note-comments/{first}"), Some(&cookie), Some(json!({"resolved":true}))).await.status, StatusCode::NOT_FOUND);
    assert_eq!(t.call("POST", &format!("/api/notes/{note}/restore"), Some(&cookie), None).await.status, StatusCode::OK);
    assert_eq!(ids(&t.call("GET", &format!("/api/notes/{note}/comments"), Some(&cookie), None).await), vec![first]);

    // Project notes of an archived project are hidden too.
    let pnote = t.call("POST", "/api/notes", Some(&cookie), Some(json!({"title":"P","visibility":"project","project_id":project}))).await.body["id"].as_i64().unwrap();
    let pc = cid(&post_comment(t, &cookie, pnote, json!({"body":"on project"})).await);
    assert_eq!(t.call("POST", &format!("/api/projects/{project}/archive"), Some(&admin_cookie), Some(json!({}))).await.status, StatusCode::OK);
    assert_eq!(t.call("GET", &format!("/api/notes/{pnote}/comments"), Some(&cookie), None).await.status, StatusCode::NOT_FOUND);
    assert_eq!(t.call("DELETE", &format!("/api/note-comments/{pc}"), Some(&cookie), None).await.status, StatusCode::NOT_FOUND);

    // Purge: rows cascade with the note.
    let count = |id: i64| t.exec(|db| db.query_row("SELECT COUNT(*) FROM note_comments WHERE note_id=?", [id], |r| r.get::<_, i64>(0)).unwrap());
    assert_eq!(count(note), 1);
    t.call("DELETE", &format!("/api/notes/{note}"), Some(&cookie), None).await;
    assert_eq!(t.call("DELETE", &format!("/api/notes/{note}/permanent"), Some(&cookie), None).await.status, StatusCode::NO_CONTENT);
    assert_eq!(count(note), 0);
}

/// A TipTap comment body: `text` then a mention node per (id, label).
fn mention_body(text: &str, people: &[(i64, &str)]) -> String {
    let mut content = vec![json!({"type":"text","text":text})];
    for (id, label) in people { content.push(json!({"type":"mention","attrs":{"id":id.to_string(),"label":label}})); content.push(json!({"type":"text","text":" "})); }
    json!({"type":"doc","content":[{"type":"paragraph","content":content}]}).to_string()
}
async fn inbox(t: &TestApp, cookie: &str, query: &str) -> Res { t.call("GET", &format!("/api/inbox?{query}"), Some(cookie), None).await }
fn note_rows(res: &Res) -> Vec<Value> {
    res.body["notifications"].as_array().unwrap_or_else(|| panic!("{:?}", res.body)).iter().filter(|n| !n["note_id"].is_null()).cloned().collect()
}

#[tokio::test]
async fn note_comment_replies_and_mentions_reach_the_inbox() {
    let t = &TestApp::new(186);
    let (group, _admin, admin_cookie, project) = t.workspace("ncinbox").await;
    let mk = |name: &str, role: &str| { let id = t.member(name, &format!("{name}@ncinbox.example"), None); t.join(group, id, role); (id, t.session(id, Some(group))) };
    let (author, author_cookie) = mk("Author", "Member");
    let (olivia, olivia_cookie) = mk("Olivia", "Member");
    let (lana, lana_cookie) = mk("Lana", "Member");
    let (client, client_cookie) = mk("Client", "Client");
    t.grant(project, author, "editor");
    t.grant(project, client, "viewer");
    let note = |body: Value| { let c = author_cookie.clone(); async move { t.call("POST", "/api/notes", Some(&c), Some(body)).await.body["id"].as_i64().unwrap() } };
    let team = note(json!({"title":"Team plan","visibility":"workspace"})).await;

    // A mention notifies (never the author themselves, never a Client who can't see notes).
    let mut rx = t.state.events.subscribe();
    let body = mention_body("Ping ", &[(olivia, "Olivia"), (author, "Author"), (client, "Client")]);
    let top = cid(&post_comment(t, &author_cookie, team, json!({"anchor":"inbox_anchor1","quote":"plan","body":body})).await);
    let events = drain_events(&mut rx);
    let notes: Vec<_> = events.iter().filter(|(_, v)| v["type"] == "notification").collect();
    assert_eq!(notes.len(), 1, "{:?}", notes.iter().map(|(_, v)| v).collect::<Vec<_>>());
    let (ev, v) = notes[0];
    assert_eq!((ev.target_member_id, ev.project_id), (Some(olivia), None), "targeted, no project ACL");
    assert_eq!((v["kind"].as_str(), v["source"].as_str(), v["note_id"].as_i64(), v["comment_id"].as_i64()), (Some("mentioned"), Some("note_comment"), Some(team), Some(top)));
    let list = inbox(t, &olivia_cookie, "filter=all").await;
    let rows = note_rows(&list);
    assert_eq!(rows.len(), 1);
    assert_eq!((rows[0]["note"]["title"].as_str(), rows[0]["note"]["id"].as_i64(), rows[0]["task"].clone(), rows[0]["task_id"].clone(), rows[0]["project_id"].clone()),
        (Some("Team plan"), Some(team), Value::Null, Value::Null, Value::Null));
    assert_eq!(rows[0]["snippet"].as_str(), Some("Ping @Olivia @Author @Client"));
    assert_eq!(list.body["unread"].as_i64(), Some(1));
    assert_eq!(t.call("GET", "/api/inbox/count", Some(&olivia_cookie), None).await.body["unread"].as_i64(), Some(1));
    assert_eq!(note_rows(&inbox(t, &olivia_cookie, "filter=mentions").await).len(), 1, "mentions tab");
    assert!(note_rows(&inbox(t, &client_cookie, "filter=all").await).is_empty());
    assert!(note_rows(&inbox(t, &author_cookie, "filter=all").await).is_empty());

    // Replies: one level; the thread's author and earlier repliers hear about them (`commented`).
    let reply = post_comment(t, &olivia_cookie, team, json!({"body":"On it","parent_id":top,"anchor":"ignored_anchor","quote":"ignored"})).await;
    assert_eq!((reply.body["parent_id"].as_i64(), reply.body["anchor"].clone(), reply.body["quote"].as_str()), (Some(top), Value::Null, Some("")));
    let nested = post_comment(t, &lana_cookie, team, json!({"body":"Me too","parent_id":cid(&reply)})).await;
    assert_eq!(nested.body["parent_id"].as_i64(), Some(top), "a reply to a reply joins the thread");
    let res = t.call("PATCH", &format!("/api/note-comments/{}", cid(&reply)), Some(&olivia_cookie), Some(json!({"resolved":true}))).await;
    assert_eq!(res.status, StatusCode::BAD_REQUEST, "resolve is about the thread, not a reply");
    let author_rows = note_rows(&inbox(t, &author_cookie, "filter=all").await);
    assert_eq!(author_rows.len(), 1, "collapsed: one unread `commented` per note");
    assert_eq!((author_rows[0]["kind"].as_str(), author_rows[0]["source"].as_str(), author_rows[0]["comment_id"].as_i64(), author_rows[0]["actor_id"].as_i64()),
        (Some("commented"), Some("note_reply"), Some(cid(&nested)), Some(lana)));
    let olivia_rows = note_rows(&inbox(t, &olivia_cookie, "filter=all").await);
    assert_eq!(olivia_rows.iter().map(|r| r["kind"].as_str().unwrap()).collect::<Vec<_>>(), vec!["commented", "mentioned"]);
    assert!(note_rows(&inbox(t, &lana_cookie, "filter=all").await).is_empty(), "Lana wasn't in the thread before");
    let other_note = note(json!({"title":"Other","visibility":"workspace"})).await;
    let stray = post_comment(t, &olivia_cookie, other_note, json!({"body":"x","parent_id":top})).await;
    assert_eq!(stray.status, StatusCode::BAD_REQUEST, "parent on another note");

    // Read / archive work on note rows; the unread count follows.
    let ids: Vec<i64> = olivia_rows.iter().map(|r| r["id"].as_i64().unwrap()).collect();
    let res = t.call("POST", "/api/inbox/read", Some(&olivia_cookie), Some(json!({"ids": [ids[0]]}))).await;
    assert_eq!(res.body["unread"].as_i64(), Some(1));
    let res = t.call("POST", "/api/inbox/archive", Some(&olivia_cookie), Some(json!({"ids": ids}))).await;
    assert_eq!(res.body["unread"].as_i64(), Some(0));
    assert_eq!(note_rows(&inbox(t, &olivia_cookie, "archived=1").await).len(), 2);

    // Edits notify only added mentions.
    let edit = |id: i64, body: String| { let c = author_cookie.clone(); async move { t.call("PATCH", &format!("/api/note-comments/{id}"), Some(&c), Some(json!({"body": body}))).await } };
    assert_eq!(edit(top, mention_body("Ping ", &[(olivia, "Olivia"), (lana, "Lana")])).await.status, StatusCode::OK);
    let lana_rows = note_rows(&inbox(t, &lana_cookie, "filter=all").await);
    assert_eq!((lana_rows.len(), lana_rows[0]["kind"].as_str()), (1, Some("mentioned")));
    assert!(note_rows(&inbox(t, &olivia_cookie, "filter=all").await).is_empty(), "Olivia was mentioned before (and archived it)");

    // Visibility: a trashed note hides its rows (count too); restoring brings them back.
    assert_eq!(t.call("DELETE", &format!("/api/notes/{team}"), Some(&author_cookie), None).await.status, StatusCode::NO_CONTENT);
    assert!(note_rows(&inbox(t, &lana_cookie, "filter=all").await).is_empty());
    assert_eq!(t.call("GET", "/api/inbox/count", Some(&lana_cookie), None).await.body["unread"].as_i64(), Some(0));
    assert_eq!(t.call("POST", &format!("/api/notes/{team}/restore"), Some(&author_cookie), None).await.status, StatusCode::OK);
    assert_eq!(t.call("GET", "/api/inbox/count", Some(&lana_cookie), None).await.body["unread"].as_i64(), Some(1));

    // Nobody who can't see the note is notified: private notes, project notes without access.
    let private = note(json!({"title":"Mine"})).await;
    post_comment(t, &author_cookie, private, json!({"body": mention_body("hey ", &[(olivia, "Olivia")])})).await;
    let spec = note(json!({"title":"Spec","visibility":"project","project_id":project})).await;
    post_comment(t, &author_cookie, spec, json!({"body": mention_body("hey ", &[(olivia, "Olivia")])})).await;
    assert!(note_rows(&inbox(t, &olivia_cookie, "filter=all").await).is_empty());
    // Losing access later hides existing rows.
    t.grant(project, olivia, "viewer");
    post_comment(t, &author_cookie, spec, json!({"body": mention_body("now ", &[(olivia, "Olivia")])})).await;
    assert_eq!(note_rows(&inbox(t, &olivia_cookie, "filter=all").await).len(), 1);
    t.exec(|db| db.execute("DELETE FROM project_members WHERE project_id=? AND member_id=?", params![project, olivia]).unwrap());
    assert!(note_rows(&inbox(t, &olivia_cookie, "filter=all").await).is_empty());
    assert_eq!(t.call("GET", "/api/inbox/count", Some(&olivia_cookie), None).await.body["unread"].as_i64(), Some(0));

    // Task notifications are unaffected: a task mention lists next to note rows, and deleting a task
    // comment never takes a note notification with the same comment id.
    let task = t.task(&admin_cookie, project, "Ship it").await["id"].as_i64().unwrap();
    t.grant(project, lana, "editor");
    let res = t.call("POST", &format!("/api/tasks/{task}/comments"), Some(&admin_cookie), Some(json!({"content": mention_body("see ", &[(lana, "Lana")])}))).await;
    assert_eq!(res.status, StatusCode::OK, "{:?}", res.body);
    let all = inbox(t, &lana_cookie, "filter=all").await;
    let task_row = all.body["notifications"].as_array().unwrap().iter().find(|n| n["task_id"].as_i64() == Some(task)).cloned().unwrap();
    assert_eq!((task_row["note"].clone(), task_row["task"]["title"].as_str()), (Value::Null, Some("Ship it")));
    assert_eq!(note_rows(&all).len(), 1);
    t.exec(|db| crate::inbox::on_comment_deleted(db, top));
    assert_eq!(note_rows(&inbox(t, &lana_cookie, "filter=all").await).len(), 1);

    // Snoozed note rows stay hidden until new activity on the note ends the snooze (like tasks).
    let snoozed = t.call("POST", "/api/inbox/snooze", Some(&author_cookie), Some(json!({"ids": [note_rows(&inbox(t, &author_cookie, "filter=all").await)[0]["id"]], "until": t.exec(|db| db.query_row("SELECT strftime('%Y-%m-%dT%H:%M:%SZ','now','+3 day')", [], |r| r.get::<_, String>(0)).unwrap())}))).await;
    assert_eq!(snoozed.status, StatusCode::OK, "{:?}", snoozed.body);
    assert!(note_rows(&inbox(t, &author_cookie, "filter=all").await).is_empty());
    assert_eq!(note_rows(&inbox(t, &author_cookie, "snoozed=1").await).len(), 1);
    post_comment(t, &olivia_cookie, team, json!({"body":"One more thing","parent_id":top})).await;
    let woke = note_rows(&inbox(t, &author_cookie, "filter=all").await);
    assert_eq!((woke.len(), woke[0]["snoozed_until"].clone()), (1, Value::Null), "new reply ends the snooze");
    assert!(note_rows(&inbox(t, &author_cookie, "snoozed=1").await).is_empty());
    // Deleting a thread removes its replies and their notifications.
    let mut rx = t.state.events.subscribe();
    assert_eq!(t.call("DELETE", &format!("/api/note-comments/{top}"), Some(&author_cookie), None).await.status, StatusCode::NO_CONTENT);
    let deleted: Vec<i64> = drain_events(&mut rx).iter().filter(|(_, v)| v["type"] == "note_comment" && v["deleted"] == true).map(|(_, v)| v["id"].as_i64().unwrap()).collect();
    assert_eq!(deleted.len(), 4, "thread + 3 replies");
    assert!(note_rows(&inbox(t, &lana_cookie, "filter=all").await).is_empty());
    assert!(note_rows(&inbox(t, &author_cookie, "filter=all&archived=all").await).is_empty());
    assert_eq!(ids_of(&t.call("GET", &format!("/api/notes/{team}/comments"), Some(&author_cookie), None).await), Vec::<i64>::new());
}
fn ids_of(res: &Res) -> Vec<i64> { res.body.as_array().unwrap().iter().map(|c| c["id"].as_i64().unwrap()).collect() }

#[tokio::test]
async fn notifications_rebuild_keeps_rows_and_columns() {
    // A database from before note notifications: NOT NULL task_id / project_id, an extra column.
    let t = &TestApp::new(187);
    let (group, admin, admin_cookie, project) = t.workspace("ncrebuild").await;
    let task = t.task(&admin_cookie, project, "Old").await["id"].as_i64().unwrap();
    t.exec(|db| {
        db.execute_batch("DROP TABLE notifications;
            CREATE TABLE notifications (id INTEGER PRIMARY KEY AUTOINCREMENT, member_id INTEGER NOT NULL REFERENCES members(id) ON DELETE CASCADE,
              group_id INTEGER NOT NULL REFERENCES groups(id) ON DELETE CASCADE, task_id INTEGER NOT NULL REFERENCES tasks(id) ON DELETE CASCADE,
              project_id INTEGER NOT NULL, actor_id INTEGER REFERENCES members(id) ON DELETE SET NULL, kind TEXT NOT NULL, source TEXT NOT NULL DEFAULT '',
              comment_id INTEGER, snippet TEXT NOT NULL DEFAULT '', created_at TEXT NOT NULL DEFAULT (datetime('now')), read_at TEXT, archived_at TEXT, extra TEXT);
            CREATE INDEX idx_notifications_member ON notifications(member_id,group_id,id);").unwrap();
        db.execute("INSERT INTO notifications(member_id,group_id,task_id,project_id,kind,extra) VALUES(?,?,?,?,'assigned','kept')", params![admin, group, task, project]).unwrap();
        // A deleted row with a higher id: its id must not be handed out again after the rebuild.
        db.execute("INSERT INTO notifications(id,member_id,group_id,task_id,project_id,kind) VALUES(500,?,?,?,?,'assigned')", params![admin, group, task, project]).unwrap();
        db.execute("DELETE FROM notifications WHERE id=500", []).unwrap();
        crate::note_comments::init_schema(db).unwrap();
        crate::note_comments::init_schema(db).unwrap(); // idempotent
        let (n, extra): (i64, String) = db.query_row("SELECT COUNT(*), MAX(extra) FROM notifications", [], |r| Ok((r.get(0)?, r.get(1)?))).unwrap();
        assert_eq!((n, extra.as_str()), (1, "kept"));
        let nullable: i64 = db.query_row("SELECT COUNT(*) FROM pragma_table_info('notifications') WHERE name IN ('task_id','project_id') AND \"notnull\"=0", [], |r| r.get(0)).unwrap();
        assert_eq!(nullable, 2);
        assert!(crate::db::has_column(db, "notifications", "note_id").unwrap());
        let idx: i64 = db.query_row("SELECT COUNT(*) FROM sqlite_master WHERE type='index' AND name='idx_notifications_member'", [], |r| r.get(0)).unwrap();
        assert_eq!(idx, 1, "indexes are recreated");
        db.execute("INSERT INTO notifications(member_id,group_id,task_id,project_id,kind) VALUES(?,?,?,?,'assigned')", params![admin, group, task, project]).unwrap();
        assert_eq!(db.last_insert_rowid(), 501, "AUTOINCREMENT counter survives the rebuild");
        let fk: i64 = db.query_row("PRAGMA foreign_keys", [], |r| r.get(0)).unwrap();
        assert_eq!(fk, 1, "foreign keys back on");
    });
}
