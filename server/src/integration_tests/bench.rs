//! Request timings on a large synthetic workspace (ignored; run with
//! `cargo test --release integration_tests::bench -- --ignored --nocapture`). Includes the test client
//! reading the response back as JSON. `BENCH_DB=/path.db` keeps a copy of the data for query plans.
use super::*;
use std::time::Instant;

#[tokio::test(flavor = "multi_thread")]
#[ignore = "benchmark"]
async fn large_workspace_requests() {
    let t = &TestApp::new(99);
    let (group, admin, cookie, project) = t.workspace("bench").await;
    let member = t.member("One project", "one@bench.example", None);
    t.join(group, member, "Member");
    let member_cookie = t.session(member, Some(group));
    t.exec(|db| {
        db.execute_batch("BEGIN").unwrap();
        for i in 0..20 { db.execute("INSERT INTO projects(group_id,name,identifier) VALUES(?,?,?)", params![group, format!("Project {i}"), format!("P{i}")]).unwrap(); }
        for i in 0..60 { db.execute("INSERT INTO members(name,email,password_hash) VALUES(?,?,'!')", params![format!("M{i}"), format!("m{i}@bench.example")]).unwrap();
            db.execute("INSERT INTO group_members VALUES(?,?,'Member')", params![group, db.last_insert_rowid()]).unwrap(); }
        for i in 0..20 { db.execute("INSERT INTO labels(group_id,name) VALUES(?,?)", params![group, format!("L{i}")]).unwrap(); }
        let projects: Vec<i64> = db.prepare("SELECT id FROM projects ORDER BY id").unwrap().query_map([], |r| r.get(0)).unwrap().map(Result::unwrap).collect();
        let members: Vec<i64> = db.prepare("SELECT id FROM members ORDER BY id").unwrap().query_map([], |r| r.get(0)).unwrap().map(Result::unwrap).collect();
        let labels: Vec<i64> = db.prepare("SELECT id FROM labels ORDER BY id").unwrap().query_map([], |r| r.get(0)).unwrap().map(Result::unwrap).collect();
        db.execute("INSERT INTO project_members(project_id,member_id,role) VALUES(?,?,'editor')", params![project, member]).unwrap();
        let words = ["login", "invoice", "release", "design", "customer", "server", "meeting", "budget", "feature", "import"];
        let para = |n: usize, seed: usize| (0..n).map(|k| words[(k * 7 + seed) % 10]).collect::<Vec<_>>().join(" ");
        for i in 0..20_000usize {
            // Half of the tasks sit in the measured project.
            let p = if i % 2 == 0 { project } else { projects[i % projects.len()] };
            let desc = if i % 3 == 0 { String::new() } else { json!({"type":"doc","content":[{"type":"paragraph","content":[{"type":"text","text":para(if i % 20 == 0 { 1500 } else { 120 }, i)}]}]}).to_string() };
            db.execute("INSERT INTO tasks(project_id,seq,title,description,status,assignee_id,position,created_by,due_date) VALUES(?,?,?,?,?,?,?,?,date('now',?))",
                params![p, i as i64 + 1, para(6, i), desc, ["todo", "in_progress", "done"][i % 3], members[i % members.len()], i as f64 * 1024.0, admin, format!("{} days", i as i64 % 400 - 200)]).unwrap();
            let id = db.last_insert_rowid();
            db.execute("INSERT INTO task_labels VALUES(?,?)", params![id, labels[i % labels.len()]]).unwrap();
            if i % 2 == 0 { db.execute("INSERT INTO comments(task_id,member_id,content) VALUES(?,?,?)", params![id, admin, para(30, i)]).unwrap(); }
            db.execute("INSERT INTO notifications(member_id,group_id,task_id,project_id,kind,read_at) VALUES(?,?,?,?,'assigned',datetime('now'))", params![members[i % members.len()], group, id, p]).unwrap();
        }
        for i in 0..3_000usize {
            let content = json!({"type":"doc","content":[{"type":"paragraph","content":[{"type":"text","text":para(if i % 10 == 0 { 12_000 } else { 1_500 }, i)}]}]}).to_string();
            db.execute("INSERT INTO notes(group_id,author_id,title,content,tags,excerpt,visibility) VALUES(?,?,?,?,'[\"a\"]',?,'workspace')", params![group, admin, para(5, i), content, para(25, i)]).unwrap();
        }
        db.execute_batch("COMMIT").unwrap();
    });
    if let Ok(path) = std::env::var("BENCH_DB") { t.exec(|db| db.execute("VACUUM INTO ?", [path]).unwrap()); }
    let some_task: i64 = t.exec(|db| db.query_row("SELECT id FROM tasks WHERE project_id=? LIMIT 1", [project], |r| r.get(0)).unwrap());
    // Let the search index build first.
    t.call("GET", "/api/search?q=warmup", Some(&cookie), None).await;
    let token = t.call("POST", "/api/mcp/tokens", Some(&cookie), Some(json!({"name":"b","scopes":{"projects":"all","project_access":"write","notes":"all","notes_access":"write"}}))).await.body["token"].as_str().unwrap().to_string();
    let key: String = t.exec(|db| db.query_row("SELECT identifier FROM projects WHERE id=?", [project], |r| r.get(0)).unwrap());

    let time = async |name: &str, n: usize, method: &str, uri: String, cookie: &str, body: Option<Value>| {
        let mut runs = Vec::new();
        for _ in 0..n {
            let started = Instant::now();
            let res = t.call(method, &uri, Some(cookie), body.clone()).await;
            runs.push(started.elapsed().as_secs_f64() * 1000.0);
            assert!(res.status.is_success(), "{name}: {} {:?}", res.status, res.body);
        }
        runs.sort_by(f64::total_cmp);
        println!("{name:<34} median {:>9.2} ms   max {:>9.2} ms", runs[n / 2], runs[n - 1]);
    };
    time("GET /workspace (admin)", 7, "GET", "/api/workspace".into(), &cookie, None).await;
    time("GET /workspace (1 project)", 7, "GET", "/api/workspace".into(), &member_cookie, None).await;
    time("PATCH task position", 21, "PATCH", format!("/api/tasks/{some_task}"), &cookie, Some(json!({"position": 5.0}))).await;
    time("PATCH task state", 21, "PATCH", format!("/api/tasks/{some_task}"), &cookie, Some(json!({"status": "done"}))).await;
    time("POST /tasks", 21, "POST", "/api/tasks".into(), &cookie, Some(json!({"project_id": project, "title": "New"}))).await;
    time("POST comment", 21, "POST", format!("/api/tasks/{some_task}/comments"), &cookie, Some(json!({"content": "hello"}))).await;
    time("GET task activity", 21, "GET", format!("/api/tasks/{some_task}/activity"), &cookie, None).await;
    time("GET /inbox/count", 21, "GET", "/api/inbox/count".into(), &cookie, None).await;
    time("GET /inbox", 11, "GET", "/api/inbox".into(), &cookie, None).await;
    time("GET /notes", 11, "GET", "/api/notes".into(), &cookie, None).await;
    time("GET /notes/tags", 11, "GET", "/api/notes/tags".into(), &cookie, None).await;
    time("GET /search", 11, "GET", "/api/search?q=invoice%20rel".into(), &cookie, None).await;
    time("GET export csv (10k tasks)", 3, "GET", format!("/api/projects/{project}/export?format=csv"), &cookie, None).await;
    let csv = format!("Title\n{}", (0..3000).map(|i| format!("Imported {i}\n")).collect::<String>());
    time("POST import dry run (3k rows)", 3, "POST", format!("/api/projects/{project}/import"), &cookie, Some(json!({"csv": csv, "mapping": {"title": 0}, "dry_run": true}))).await;
    time("POST import (3k rows)", 1, "POST", format!("/api/projects/{project}/import"), &cookie, Some(json!({"csv": csv, "mapping": {"title": 0}}))).await;
    for (tool, args) in [("get_board", json!({"project": key})), ("update_task", json!({"task": some_task, "priority": "high"}))] {
        let mut runs = Vec::new();
        for _ in 0..5 {
            let req = Request::builder().method("POST").uri("/mcp").header("content-type", "application/json").header("authorization", format!("Bearer {token}"))
                .body(Body::from(json!({"jsonrpc":"2.0","id":1,"method":"tools/call","params":{"name":tool,"arguments":args}}).to_string())).unwrap();
            let started = Instant::now();
            let res = t.send(&t.app, req).await;
            runs.push(started.elapsed().as_secs_f64() * 1000.0);
            assert_eq!(res.body["result"]["isError"], json!(false), "{:?}", res.body);
        }
        runs.sort_by(f64::total_cmp);
        println!("{:<34} median {:>9.2} ms", format!("MCP {tool}"), runs[2]);
    }
}
