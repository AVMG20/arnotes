// The periodic due-reminder sweep (inbox.rs `sweep_due_soon`): reminders are created and announced
// with a targeted realtime `notification` event without anyone reading their inbox.
use super::*;

type Reminder = (Option<i64>, i64, String, i64);

/// `notification` events for due reminders published since the last drain:
/// (target member, task, source, notification id), sorted.
fn reminder_events(rx: &mut tokio::sync::broadcast::Receiver<realtime::Event>) -> Vec<Reminder> {
    let mut out: Vec<Reminder> = drain_events(rx).into_iter()
        .filter(|(_, v)| v["type"] == "notification" && v["kind"] == "due_soon")
        .map(|(e, v)| {
            assert!(v["actor_id"].is_null(), "a reminder is nobody's action: {v}");
            assert_eq!(v["member_id"].as_i64(), e.target_member_id, "{v}");
            (e.target_member_id, v["task_id"].as_i64().unwrap(), v["source"].as_str().unwrap().to_string(), v["notification_id"].as_i64().unwrap())
        }).collect();
    out.sort();
    out
}

#[tokio::test]
async fn due_sweep_creates_and_announces_reminders_once() {
    let t = &TestApp::new(234);
    let (group, admin, admin_cookie, project) = t.workspace("duesweep").await;
    let bob = t.member("Bob", "bob@duesweep.example", None);
    t.join(group, bob, "Member");
    t.grant(project, bob, "editor");
    let bob_cookie = t.session(bob, Some(group));
    let day = |offset: i64| -> String { t.exec(|db| db.query_row("SELECT date('now', ?1 || ' day')", [offset.to_string()], |r| r.get(0)).unwrap()) };
    let sweep = || t.exec(|db| inbox::sweep_due_soon(&t.state, db).unwrap());
    // (member, task, stage, notification id) of every stored reminder, by task.
    let rows = || t.exec(|db| {
        let mut stmt = db.prepare("SELECT member_id,task_id,source,id FROM notifications WHERE kind='due_soon' ORDER BY task_id").unwrap();
        stmt.query_map([], |r| Ok((r.get::<_, i64>(0)?, r.get::<_, i64>(1)?, r.get::<_, String>(2)?, r.get::<_, i64>(3)?))).unwrap().collect::<Result<Vec<_>, _>>().unwrap()
    });
    let stages = |rows: &[(i64, i64, String, i64)]| rows.iter().map(|r| (r.1, r.2.clone())).collect::<Vec<_>>();
    let patch = |cookie: &str, task: i64, body: Value| { let cookie = cookie.to_string(); async move {
        let res = t.call("PATCH", &format!("/api/tasks/{task}"), Some(&cookie), Some(body)).await;
        assert_eq!(res.status, StatusCode::OK, "{:?}", res.body);
    } };
    let new_task = |title: &str| { let title = title.to_string(); let cookie = admin_cookie.clone(); async move { t.task(&cookie, project, &title).await["id"].as_i64().unwrap() } };

    let tomorrow = new_task("Tomorrow").await;
    patch(&admin_cookie, tomorrow, json!({"assignee_id": bob, "due_date": day(1)})).await;
    let late = new_task("Late").await;
    patch(&admin_cookie, late, json!({"assignee_id": bob, "due_date": day(-2)})).await;
    // No reminder: too old, already done, set by the assignee today, and the admin's own date.
    let ancient = new_task("Ancient").await;
    patch(&admin_cookie, ancient, json!({"assignee_id": bob, "due_date": day(-30)})).await;
    let finished = new_task("Finished").await;
    patch(&admin_cookie, finished, json!({"assignee_id": bob, "due_date": day(0), "status": "done"})).await;
    let mine = new_task("Mine").await;
    patch(&admin_cookie, mine, json!({"assignee_id": bob})).await;
    patch(&bob_cookie, mine, json!({"due_date": day(0)})).await;
    let admins = new_task("Admins").await;
    patch(&admin_cookie, admins, json!({"assignee_id": admin, "due_date": day(0)})).await;
    // A task in a project Bob cannot see (assigned behind the API's back): the row exists, but nobody is told.
    let other = t.call("POST", "/api/projects", Some(&admin_cookie), Some(json!({"name":"Hidden","description":"","color":"#ff6600","icon":"globe"}))).await.body["id"].as_i64().unwrap();
    let hidden = t.task(&admin_cookie, other, "Hidden").await["id"].as_i64().unwrap();
    t.exec(|db| db.execute("UPDATE tasks SET assignee_id=?, due_date=date('now','+1 day') WHERE id=?", [bob, hidden]).unwrap());

    t.exec(|db| db.execute("DELETE FROM notifications WHERE kind<>'due_soon'", []).unwrap()); // the "assigned" ones: only reminders count here
    let mut rx = t.state.events.subscribe();
    let _ = drain_events(&mut rx);
    assert_eq!(sweep(), 3, "tomorrow, late, hidden");
    let first = rows();
    assert_eq!(stages(&first), vec![(tomorrow, "tomorrow".to_string()), (late, "overdue".to_string()), (hidden, "tomorrow".to_string())]);
    assert!(first.iter().all(|r| r.0 == bob), "nothing for the admin, who set their own date");
    let mut expected: Vec<Reminder> = first.iter().filter(|r| r.1 != hidden).map(|r| (Some(r.0), r.1, r.2.clone(), r.3)).collect();
    expected.sort();
    assert_eq!(reminder_events(&mut rx), expected, "one targeted event per new visible reminder, carrying its notification id");

    // The unread count is right without the inbox ever having been read, and reading announces nothing more.
    let count = t.call("GET", "/api/inbox/count", Some(&bob_cookie), None).await;
    assert_eq!(count.body["unread"], 2, "{:?}", count.body);
    assert_eq!(reminder_events(&mut rx), vec![]);

    // Unchanged tasks: a second sweep neither inserts nor emits.
    assert_eq!(sweep(), 0);
    assert_eq!(rows(), first);
    assert_eq!(reminder_events(&mut rx), vec![]);

    // The next day: "tomorrow" becomes "today" (a re-staged reminder is announced again and replaces the old row)
    // and my own date reminds me too. Untouched tasks stay silent.
    t.exec(|db| db.execute("UPDATE tasks SET due_date=date('now') WHERE id=?", [tomorrow]).unwrap());
    t.exec(|db| db.execute("UPDATE task_updates SET created_at=datetime(created_at,'-1 day') WHERE task_id=?", [mine]).unwrap());
    assert_eq!(sweep(), 2, "tomorrow→today and mine");
    assert_eq!(stages(&rows()), vec![(tomorrow, "today".to_string()), (late, "overdue".to_string()), (mine, "today".to_string()), (hidden, "tomorrow".to_string())]);
    let events = reminder_events(&mut rx);
    assert_eq!(events.iter().map(|e| (e.1, e.2.as_str())).collect::<Vec<_>>(), vec![(tomorrow, "today"), (mine, "today")]);
    assert!(events.iter().all(|e| e.0 == Some(bob)));
    assert_eq!(sweep(), 0, "and then quiet again");
    assert_eq!(reminder_events(&mut rx), vec![]);

    // Reading the inbox still generates lazily (and announces), so a task the sweep has not seen yet is not missed.
    let lazy = new_task("Lazy").await;
    patch(&admin_cookie, lazy, json!({"assignee_id": bob, "due_date": day(-1)})).await;
    let inbox = t.call("GET", "/api/inbox", Some(&bob_cookie), None).await;
    let listed: Vec<i64> = inbox.body["notifications"].as_array().unwrap().iter().filter(|n| n["kind"] == "due_soon").map(|n| n["task_id"].as_i64().unwrap()).collect();
    assert_eq!(listed.len(), 4, "tomorrow, late, mine, lazy (hidden is not visible): {:?}", inbox.body);
    assert!(listed.contains(&lazy));
    assert_eq!(reminder_events(&mut rx).iter().map(|e| (e.1, e.2.as_str())).collect::<Vec<_>>(), vec![(lazy, "overdue")]);
    assert_eq!(sweep(), 0, "already created by the read");
    assert_eq!(reminder_events(&mut rx), vec![]);
}
