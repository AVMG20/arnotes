// Inbox snooze (inbox.rs: `snoozed_until` / `resurfaced_at`, wake_snoozed) and the Home "Today"
// pins (today.rs).
use super::*;

/// UTC ISO time `offset` from now (an SQLite modifier like "+1 hour").
fn iso(t: &TestApp, offset: &str) -> String {
    t.exec(|db| db.query_row("SELECT strftime('%Y-%m-%dT%H:%M:%SZ','now',?)", [offset], |r| r.get(0)).unwrap())
}

#[tokio::test]
async fn snooze_hides_until_due_then_resurfaces_unread_on_top() {
    let t = &TestApp::new(186);
    let (group, _admin, admin_cookie, project) = t.workspace("snooze").await;
    let bob = t.member("Bob", "bob@snooze.example", None);
    t.join(group, bob, "Member");
    t.grant(project, bob, "editor");
    let bob_cookie = t.session(bob, Some(group));
    let task = |title: &'static str| { let c = admin_cookie.clone(); async move {
        let id = t.task(&c, project, title).await["id"].as_i64().unwrap();
        assert_eq!(t.call("PATCH", &format!("/api/tasks/{id}"), Some(&c), Some(json!({"assignee_id": bob}))).await.status, StatusCode::OK);
        id
    } };
    let a = task("Alpha").await;
    let b = task("Beta").await;
    assert_eq!(t.call("POST", &format!("/api/tasks/{a}/comments"), Some(&admin_cookie), Some(json!({"content":"ping"}))).await.status, StatusCode::OK);
    let inbox = |q: &'static str| { let c = bob_cookie.clone(); async move { t.call("GET", &format!("/api/inbox?filter=all{q}"), Some(&c), None).await.body } };
    let tasks_of = |body: &Value| body["notifications"].as_array().unwrap().iter().map(|n| n["task_id"].as_i64().unwrap()).collect::<Vec<_>>();
    let ids_of = |body: &Value, task: i64| body["notifications"].as_array().unwrap().iter().filter(|n| n["task_id"] == task).map(|n| n["id"].as_i64().unwrap()).collect::<Vec<_>>();
    let before = inbox("").await;
    assert_eq!(before["unread"], 3, "{before}");
    let a_ids = ids_of(&before, a);
    assert_eq!(a_ids.len(), 2, "assigned + commented");

    // Validation: until is required, parseable, in the future, within a year.
    for until in [None, Some("nope".to_string()), Some(iso(t, "-1 hour")), Some(iso(t, "+400 days"))] {
        let res = t.call("POST", "/api/inbox/snooze", Some(&bob_cookie), Some(json!({"ids": a_ids, "until": until}))).await;
        assert_eq!(res.status, StatusCode::BAD_REQUEST, "{until:?} {:?}", res.body);
    }
    // Someone else's ids match nothing.
    let res = t.call("POST", "/api/inbox/snooze", Some(&admin_cookie), Some(json!({"ids": a_ids, "until": iso(t, "+1 hour")}))).await;
    assert_eq!(res.status, StatusCode::OK);
    assert_eq!(inbox("").await["unread"], 3);

    // Snooze the Alpha row: gone from the list and the count, listed under ?snoozed=1. One id is enough:
    // a snooze widens to the member's other (non-archived) notifications on the same task.
    let res = t.call("POST", "/api/inbox/snooze", Some(&bob_cookie), Some(json!({"ids": [a_ids[0]], "until": iso(t, "+1 hour")}))).await;
    assert_eq!(res.status, StatusCode::OK, "{:?}", res.body);
    assert_eq!(res.body["unread"], 1);
    assert_eq!(tasks_of(&inbox("").await), vec![b]);
    assert_eq!(t.call("GET", "/api/inbox/count", Some(&bob_cookie), None).await.body["unread"], 1);
    let snoozed = inbox("&snoozed=1").await;
    assert_eq!(tasks_of(&snoozed), vec![a, a]);
    assert!(snoozed["notifications"][0]["snoozed_until"].is_string());

    // Time passes: the waker brings it back unread, on top (sorted at the snooze end), and tells Bob only.
    t.exec(|db| db.execute_batch("UPDATE notifications SET created_at=datetime('now','-1 day');
        UPDATE notifications SET snoozed_until=datetime('now','-1 minute'), read_at=datetime('now') WHERE snoozed_until IS NOT NULL").unwrap());
    let mut rx = t.state.events.subscribe();
    assert_eq!(t.exec(|db| inbox::wake_snoozed(&t.state, db, None).unwrap()), 2);
    let events: Vec<_> = drain_events(&mut rx).into_iter().filter(|(_, v)| v["snooze_ended"] == true).collect();
    assert_eq!(events.len(), 1);
    assert_eq!(events[0].0.target_member_id, Some(bob));
    assert_eq!(events[0].1["read_sync"], true, "no toast / desktop alert");
    assert_eq!(t.exec(|db| inbox::wake_snoozed(&t.state, db, None).unwrap()), 0, "idempotent");
    let after = inbox("").await;
    assert_eq!(after["unread"], 3);
    assert_eq!(tasks_of(&after)[..2], [a, a], "resurfaced rows sort first: {after}");
    assert!(after["notifications"][0]["resurfaced_at"].is_string() && after["notifications"][0]["read_at"].is_null());
    assert!(tasks_of(&inbox("&snoozed=1").await).is_empty());

    // New activity on a snoozed task ends the snooze at once.
    t.call("POST", "/api/inbox/snooze", Some(&bob_cookie), Some(json!({"ids": a_ids, "until": iso(t, "+1 day")}))).await;
    assert!(!tasks_of(&inbox("").await).contains(&a));
    assert_eq!(t.call("POST", &format!("/api/tasks/{a}/comments"), Some(&admin_cookie), Some(json!({"content":"again"}))).await.status, StatusCode::OK);
    assert!(tasks_of(&inbox("").await).contains(&a));

    // Unsnooze: back now, unread. Archiving a snoozed row ends the snooze (it lives in Archived).
    let b_ids = ids_of(&inbox("").await, b);
    t.call("POST", "/api/inbox/read", Some(&bob_cookie), Some(json!({"ids": b_ids}))).await;
    t.call("POST", "/api/inbox/snooze", Some(&bob_cookie), Some(json!({"ids": b_ids, "until": iso(t, "+3 hours")}))).await;
    assert!(!tasks_of(&inbox("").await).contains(&b));
    t.exec(|db| db.execute("UPDATE notifications SET created_at=datetime('now','-1 hour'), resurfaced_at=NULL", []).unwrap()); // no same-second ties
    assert_eq!(t.call("POST", "/api/inbox/unsnooze", Some(&bob_cookie), Some(json!({"ids": b_ids}))).await.status, StatusCode::OK);
    let back = inbox("").await;
    assert_eq!(tasks_of(&back)[0], b);
    assert!(back["notifications"][0]["read_at"].is_null());
    t.call("POST", "/api/inbox/snooze", Some(&bob_cookie), Some(json!({"ids": b_ids, "until": iso(t, "+3 hours")}))).await;
    t.call("POST", "/api/inbox/archive", Some(&bob_cookie), Some(json!({"ids": b_ids}))).await;
    assert_eq!(tasks_of(&inbox("&archived=1").await), vec![b]);
    assert!(tasks_of(&inbox("&snoozed=1").await).is_empty());
}

#[tokio::test]
async fn today_pins_are_private_access_checked_and_per_member_realtime() {
    let t = &TestApp::new(187);
    let (group, admin, admin_cookie, project) = t.workspace("today").await;
    let bob = t.member("Bob", "bob@today.example", None);
    t.join(group, bob, "Member");
    t.grant(project, bob, "viewer");
    let bob_cookie = t.session(bob, Some(group));
    let one = t.task(&admin_cookie, project, "One").await["id"].as_i64().unwrap();
    let two = t.task(&admin_cookie, project, "Two").await["id"].as_i64().unwrap();
    let hidden_project = t.call("POST", "/api/projects", Some(&admin_cookie), Some(json!({"name":"Hidden","description":"","color":"#ff6600","icon":"globe"}))).await.body["id"].as_i64().unwrap();
    let hidden = t.task(&admin_cookie, hidden_project, "Hidden").await["id"].as_i64().unwrap();
    let (_, _, other_cookie, other_project) = t.workspace("today-other").await;
    let foreign = t.task(&other_cookie, other_project, "Foreign").await["id"].as_i64().unwrap();
    let pins = |c: &str| { let c = c.to_string(); async move {
        t.call("GET", "/api/me/today", Some(&c), None).await.body["items"].as_array().unwrap().iter()
            .map(|p| (p["task_id"].as_i64().unwrap(), p["day"].as_str().unwrap().to_string())).collect::<Vec<_>>()
    } };
    let pin = |c: &str, task: i64, day: &str| { let (c, day) = (c.to_string(), day.to_string()); async move {
        t.call("PUT", &format!("/api/me/today/{task}"), Some(&c), Some(json!({"day": day}))).await
    } };

    let mut rx = t.state.events.subscribe();
    let res = pin(&bob_cookie, one, "2026-10-02").await;
    assert_eq!(res.status, StatusCode::OK, "{:?}", res.body);
    assert_eq!(pin(&bob_cookie, two, "2026-10-03").await.status, StatusCode::OK);
    let events: Vec<_> = drain_events(&mut rx).into_iter().filter(|(_, v)| v["type"] == "today_changed").collect();
    assert_eq!(events.len(), 2);
    assert!(events.iter().all(|(e, _)| e.target_member_id == Some(bob)), "only Bob's own tabs hear about it");
    assert_eq!(pins(&bob_cookie).await, vec![(one, "2026-10-02".into()), (two, "2026-10-03".into())]);
    assert!(pins(&admin_cookie).await.is_empty(), "private per member");

    // Validation and access: bad days, a project Bob can't see, another workspace, a missing task.
    for day in ["", "2026-13-01", "2026-02-30", "tomorrow", "2026-1-1"] { assert_eq!(pin(&bob_cookie, one, day).await.status, StatusCode::BAD_REQUEST, "{day}"); }
    assert_eq!(pin(&bob_cookie, hidden, "2026-10-03").await.status, StatusCode::NOT_FOUND);
    assert_eq!(pin(&bob_cookie, foreign, "2026-10-03").await.status, StatusCode::NOT_FOUND);
    assert_eq!(pin(&bob_cookie, 999_999, "2026-10-03").await.status, StatusCode::NOT_FOUND);
    // The bulk carry-over skips what Bob can't see, and keeps the order.
    let res = t.call("PUT", "/api/me/today", Some(&bob_cookie), Some(json!({"day": "2026-10-03", "task_ids": [one, hidden, foreign]}))).await;
    assert_eq!(res.status, StatusCode::OK, "{:?}", res.body);
    assert_eq!(pins(&bob_cookie).await, vec![(one, "2026-10-03".into()), (two, "2026-10-03".into())]);
    // Someone else can't remove Bob's pin (it's per member): the admin's delete is a no-op for Bob.
    t.call("DELETE", &format!("/api/me/today/{one}"), Some(&admin_cookie), None).await;
    assert_eq!(pins(&bob_cookie).await.len(), 2);

    // Trashed tasks and lost access hide pins; access back brings them back.
    assert_eq!(t.call("DELETE", &format!("/api/tasks/{two}"), Some(&admin_cookie), None).await.status.is_success(), true);
    assert_eq!(pins(&bob_cookie).await, vec![(one, "2026-10-03".into())]);
    t.exec(|db| db.execute("DELETE FROM project_members WHERE project_id=? AND member_id=?", [project, bob]).unwrap());
    assert!(pins(&bob_cookie).await.is_empty());
    t.grant(project, bob, "viewer");
    assert_eq!(pins(&bob_cookie).await.len(), 1);

    let res = t.call("DELETE", &format!("/api/me/today/{one}"), Some(&bob_cookie), None).await;
    assert_eq!(res.status, StatusCode::OK);
    assert!(res.body["items"].as_array().unwrap().is_empty());
    assert_eq!(t.call("GET", "/api/me/today", None, None).await.status, StatusCode::UNAUTHORIZED);
    let _ = admin;
}
