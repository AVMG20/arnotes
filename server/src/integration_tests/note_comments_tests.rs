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
    assert_eq!((ev.target_member_id, ev.employees_only, ev.project_id), (Some(author), false, None), "private note → author only");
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

    // Project note: read-only viewers (and Clients with access) still comment.
    let by_viewer = cid(&post_comment(t, &viewer_cookie, project_note, json!({"quote":"Spec","body":"Question"})).await);
    let by_client = cid(&post_comment(t, &client_cookie, project_note, json!({"quote":"Spec","body":"From the client"})).await);
    let by_author = cid(&post_comment(t, &author_cookie, project_note, json!({"anchor":"proj_anchor","quote":"Spec","body":"Answer"})).await);
    assert_eq!(post_comment(t, &other_cookie, project_note, json!({"body":"no access"})).await.status, StatusCode::NOT_FOUND);
    let events = drain_events(&mut rx);
    assert!(events.iter().filter(|(_, v)| v["type"] == "note_comment").all(|(e, _)| e.project_id == Some(project)), "project note → project ACL");

    let patch = |c: String, id: i64, body: Value| async move { t.call("PATCH", &format!("/api/note-comments/{id}"), Some(&c), Some(body)).await };
    // Edit body: the comment's author only.
    assert_eq!(patch(author_cookie.clone(), by_viewer, json!({"body":"hijack"})).await.status, StatusCode::FORBIDDEN);
    assert_eq!(patch(admin_cookie.clone(), by_viewer, json!({"body":"hijack"})).await.status, StatusCode::FORBIDDEN);
    let edited = patch(viewer_cookie.clone(), by_viewer, json!({"body":"Better question"})).await;
    assert_eq!((edited.status, edited.body["body"].as_str()), (StatusCode::OK, Some("Better question")));
    assert_eq!(patch(viewer_cookie.clone(), by_viewer, json!({"body":"  "})).await.status, StatusCode::BAD_REQUEST);

    // Resolve / reopen: note editors, or the comment's author.
    assert_eq!(patch(viewer_cookie.clone(), by_author, json!({"resolved":true})).await.status, StatusCode::FORBIDDEN, "viewers can't resolve others' comments");
    assert_eq!(patch(client_cookie.clone(), by_viewer, json!({"resolved":true})).await.status, StatusCode::FORBIDDEN);
    let own = patch(client_cookie.clone(), by_client, json!({"resolved":true})).await;
    assert_eq!((own.status, own.body["resolved_by"].as_i64()), (StatusCode::OK, Some(client)), "own comment");
    assert!(own.body["resolved_at"].is_string());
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
    assert_eq!(del(client_cookie.clone(), by_client).await, StatusCode::NO_CONTENT, "own comment");
    assert_eq!(del(admin_cookie.clone(), by_viewer).await, StatusCode::NO_CONTENT, "Admin, shared note");
    assert_eq!(del(author_cookie.clone(), mine).await, StatusCode::NO_CONTENT);
    assert_eq!(del(author_cookie.clone(), mine).await, StatusCode::NOT_FOUND);
    let events = drain_events(&mut rx);
    assert!(events.iter().any(|(e, v)| v["type"] == "note_comment" && v["deleted"] == true && v["id"].as_i64() == Some(by_other) && v["note_id"].as_i64() == Some(workspace) && e.employees_only));
    assert_eq!(ids(&list(viewer_cookie.clone(), project_note).await), vec![by_author]);
    let _ = (admin, other);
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
