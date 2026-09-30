// Integration tests for invite management, leaving a workspace and deleting one (workspace_admin.rs).
use super::*;

/// (member id, cookie) of a new member of `group` with the given workspace role.
fn person(t: &TestApp, group: i64, name: &str, role: &str) -> (i64, String) {
    let id = t.member(name, &format!("{}@wsadmin.example", name.to_lowercase()), None);
    t.join(group, id, role);
    (id, t.session(id, Some(group)))
}
async fn invite(t: &TestApp, cookie: &str, group: i64, email: Option<&str>) -> Value {
    let res = t.call("POST", &format!("/api/groups/{group}/invites"), Some(cookie), Some(json!({ "email": email }))).await;
    assert_eq!(res.status, StatusCode::OK, "{:?}", res.body);
    res.body
}
fn invite_id(token: &str) -> i64 { token.split_once('.').unwrap().0.parse().unwrap() }
fn listed(res: &Res) -> Vec<i64> {
    assert_eq!(res.status, StatusCode::OK, "{:?}", res.body);
    res.body.as_array().unwrap().iter().map(|i| i["id"].as_i64().unwrap()).collect()
}
/// The caller's active workspace according to `GET /groups`.
async fn active(t: &TestApp, cookie: &str) -> Option<i64> {
    let res = t.call("GET", "/api/groups", Some(cookie), None).await;
    assert_eq!(res.status, StatusCode::OK, "{:?}", res.body);
    res.body["active_group_id"].as_i64()
}

#[tokio::test]
async fn pending_invites_are_listed_for_admins_only() {
    let t = &TestApp::new(247);
    let (group, _, admin, _) = t.workspace("inv-list").await;
    let (_, member) = person(t, group, "Mia", "Member");
    let (_, client) = person(t, group, "Cleo", "Client");

    let with_email = invite(t, &admin, group, Some("Guest@Example.com")).await;
    let plain = invite(t, &admin, group, None).await;
    let used = invite(t, &admin, group, None).await;
    let expired = invite(t, &admin, group, None).await;
    let (with_email_id, plain_id) = (invite_id(with_email["token"].as_str().unwrap()), invite_id(plain["token"].as_str().unwrap()));
    t.exec(|db| {
        db.execute("UPDATE group_invites SET used_at=datetime('now') WHERE id=?", [invite_id(used["token"].as_str().unwrap())]).unwrap();
        db.execute("UPDATE group_invites SET expires_at=datetime('now','-1 day') WHERE id=?", [invite_id(expired["token"].as_str().unwrap())]).unwrap();
    });

    let res = t.call("GET", &format!("/api/groups/{group}/invites"), Some(&admin), None).await;
    assert_eq!(listed(&res), vec![plain_id, with_email_id], "only unused + unexpired invites, newest first");
    let first = &res.body[1];
    assert_eq!(first["email"], "guest@example.com");
    assert_eq!(first["created_by_name"], "Admin");
    assert!(first["created_at"].is_string() && first["expires_at"].is_string() && first["created_by"].is_i64());
    assert!(res.body[0]["email"].is_null());
    for row in res.body.as_array().unwrap() {
        assert!(row.get("token").is_none() && row.get("token_hash").is_none(), "no way to recover a link: {row}");
    }

    for cookie in [&member, &client] {
        assert_eq!(t.call("GET", &format!("/api/groups/{group}/invites"), Some(cookie), None).await.status, StatusCode::FORBIDDEN);
    }
    assert_eq!(t.call("GET", &format!("/api/groups/{group}/invites"), None, None).await.status, StatusCode::UNAUTHORIZED);
}

#[tokio::test]
async fn revoking_an_invite_makes_its_link_unusable() {
    let t = &TestApp::new(248);
    let (group_a, _, admin_a, _) = t.workspace("inv-a").await;
    let (group_b, _, admin_b, _) = t.workspace("inv-b").await;
    let (_, member_a) = person(t, group_a, "Mia", "Member");
    let guest = t.member("Guest", "guest@wsadmin.example", None);
    let guest_cookie = t.session(guest, None);

    let keep = invite(t, &admin_a, group_a, None).await;
    let doomed = invite(t, &admin_a, group_a, None).await;
    let foreign = invite(t, &admin_b, group_b, None).await;
    let (doomed_token, doomed_id) = (doomed["token"].as_str().unwrap().to_string(), invite_id(doomed["token"].as_str().unwrap()));
    assert_eq!(t.call("GET", &format!("/api/invites/{doomed_token}"), None, None).await.status, StatusCode::OK);

    // Members and other workspaces' admins cannot revoke; a foreign invite id is unknown in this workspace.
    let uri = format!("/api/groups/{group_a}/invites/{doomed_id}");
    assert_eq!(t.call("DELETE", &uri, Some(&member_a), None).await.status, StatusCode::FORBIDDEN);
    assert_eq!(t.call("DELETE", &uri, Some(&admin_b), None).await.status, StatusCode::FORBIDDEN, "admin of another workspace");
    let foreign_id = invite_id(foreign["token"].as_str().unwrap());
    assert_eq!(t.call("DELETE", &format!("/api/groups/{group_a}/invites/{foreign_id}"), Some(&admin_a), None).await.status, StatusCode::NOT_FOUND, "cross-workspace id");
    assert_eq!(t.call("GET", &format!("/api/invites/{}", foreign["token"].as_str().unwrap()), None, None).await.status, StatusCode::OK, "still valid");

    assert_eq!(t.call("DELETE", &uri, Some(&admin_a), None).await.status, StatusCode::NO_CONTENT);
    assert_eq!(t.call("DELETE", &uri, Some(&admin_a), None).await.status, StatusCode::NOT_FOUND, "already revoked");
    assert_eq!(t.call("GET", &format!("/api/invites/{doomed_token}"), None, None).await.status, StatusCode::NOT_FOUND);
    let accept = t.call("POST", &format!("/api/invites/{doomed_token}/accept"), Some(&guest_cookie), None).await;
    assert_eq!(accept.status, StatusCode::NOT_FOUND, "{:?}", accept.body);
    let members: i64 = t.exec(|db| db.query_row("SELECT COUNT(*) FROM group_members WHERE member_id=?", [guest], |r| r.get(0))).unwrap();
    assert_eq!(members, 0);

    assert_eq!(listed(&t.call("GET", &format!("/api/groups/{group_a}/invites"), Some(&admin_a), None).await), vec![invite_id(keep["token"].as_str().unwrap())]);
    assert_eq!(listed(&t.call("GET", &format!("/api/groups/{group_b}/invites"), Some(&admin_b), None).await), vec![foreign_id], "other workspace untouched");
    // The other invite still works.
    let ok = t.call("POST", &format!("/api/invites/{}/accept", keep["token"].as_str().unwrap()), Some(&guest_cookie), None).await;
    assert_eq!(ok.status, StatusCode::OK, "{:?}", ok.body);
    assert!(listed(&t.call("GET", &format!("/api/groups/{group_a}/invites"), Some(&admin_a), None).await).is_empty(), "accepted invites are no longer pending");
}

#[tokio::test]
async fn members_and_clients_can_leave_but_not_the_last_admin() {
    let t = &TestApp::new(249);
    let (group, admin, admin_cookie, project) = t.workspace("leave").await;
    let other = t.group("Other home");
    let (mia, mia_cookie) = person(t, group, "Mia", "Member");
    let (cleo, cleo_cookie) = person(t, group, "Cleo", "Client");
    t.join(other, mia, "Member");
    t.grant(project, mia, "editor");
    t.grant(project, cleo, "viewer");
    let mia_second_session = t.session(mia, Some(group));
    // Personal rows in this workspace that leaving must clean up (kept in the other workspace).
    let other_project: i64 = t.exec(|db| {
        db.execute("INSERT INTO projects(name,description,color,icon,identifier,group_id) VALUES('Elsewhere','','#000','rocket','ELS',?)", [other]).unwrap();
        db.last_insert_rowid()
    });
    let task = t.task(&admin_cookie, project, "Mention Mia").await["id"].as_i64().unwrap();
    t.exec(|db| {
        for (g, tag) in [(group, "leave-here"), (other, "leave-other")] {
            db.execute("INSERT INTO mcp_tokens(member_id,group_id,name,token_hash,prefix,scopes) VALUES(?,?,'tok',?,'arnotes_mcp_x','{}')", params![mia, g, tag]).unwrap();
        }
        db.execute("INSERT INTO notifications(member_id,group_id,task_id,project_id,kind) VALUES(?,?,?,?,'mention')", params![mia, group, task, project]).unwrap();
        db.execute("INSERT INTO member_project_prefs(member_id,project_id,favorite,position) VALUES(?,?,1,0),(?,?,1,0)", params![mia, project, mia, other_project]).unwrap();
    });

    // The last Admin is refused, in every way to reach the endpoint.
    let res = t.call("POST", &format!("/api/groups/{group}/leave"), Some(&admin_cookie), None).await;
    assert_eq!(res.status, StatusCode::BAD_REQUEST, "{:?}", res.body);
    assert_eq!(res.body["error"], "A workspace needs at least one Admin");
    assert_eq!(active(t, &admin_cookie).await, Some(group));

    // A Member leaves: membership + project access gone, the active workspace moves to the other one.
    let res = t.call("POST", &format!("/api/groups/{group}/leave"), Some(&mia_cookie), None).await;
    assert_eq!(res.status, StatusCode::OK, "{:?}", res.body);
    assert_eq!(res.body["active_group_id"], other);
    let (gm, pm): (i64, i64) = t.exec(|db| (
        db.query_row("SELECT COUNT(*) FROM group_members WHERE group_id=? AND member_id=?", [group, mia], |r| r.get(0)).unwrap(),
        db.query_row("SELECT COUNT(*) FROM project_members WHERE project_id=? AND member_id=?", [project, mia], |r| r.get(0)).unwrap()));
    assert_eq!((gm, pm), (0, 0));
    let per_group = |sql: &str, g: i64| -> i64 { t.exec(|db| db.query_row(sql, params![mia, g], |r| r.get(0)).unwrap()) };
    let live_tokens = "SELECT COUNT(*) FROM mcp_tokens WHERE member_id=? AND group_id=? AND revoked_at IS NULL";
    let prefs = "SELECT COUNT(*) FROM member_project_prefs mp JOIN projects p ON p.id=mp.project_id WHERE mp.member_id=? AND p.group_id=?";
    assert_eq!(per_group(live_tokens, group), 0, "MCP tokens for the left workspace are revoked");
    assert_eq!(per_group(live_tokens, other), 1, "tokens for other workspaces stay");
    assert_eq!(per_group("SELECT COUNT(*) FROM notifications WHERE member_id=? AND group_id=?", group), 0, "inbox rows of the left workspace are gone");
    assert_eq!((per_group(prefs, group), per_group(prefs, other)), (0, 1), "sidebar prefs only dropped for the left workspace");
    assert_eq!(active(t, &mia_cookie).await, Some(other));
    assert_eq!(active(t, &mia_second_session).await, Some(other), "other sessions of the same person move too");
    let ws = t.call("GET", "/api/workspace", Some(&mia_cookie), None).await;
    assert_eq!(ws.status, StatusCode::OK);
    assert_eq!(ws.body["group"]["id"], other);
    assert_eq!(t.call("POST", &format!("/api/groups/{group}/leave"), Some(&mia_cookie), None).await.status, StatusCode::NOT_FOUND, "no longer a member");
    let members = t.call("GET", "/api/workspace", Some(&admin_cookie), None).await.body["members"].as_array().unwrap().iter().map(|m| m["id"].as_i64().unwrap()).collect::<Vec<_>>();
    assert!(!members.contains(&mia) && members.contains(&cleo) && members.contains(&admin));

    // A Client leaves and has no workspace left: no active workspace, /workspace says so.
    let res = t.call("POST", &format!("/api/groups/{group}/leave"), Some(&cleo_cookie), None).await;
    assert_eq!(res.status, StatusCode::OK, "{:?}", res.body);
    assert!(res.body["active_group_id"].is_null());
    assert_eq!(t.call("GET", "/api/workspace", Some(&cleo_cookie), None).await.status, StatusCode::CONFLICT);
    let pm: i64 = t.exec(|db| db.query_row("SELECT COUNT(*) FROM project_members WHERE member_id=?", [cleo], |r| r.get(0))).unwrap();
    assert_eq!(pm, 0);

    // Once another Admin exists, the first one may leave too.
    let (_, second_admin) = person(t, group, "Sam", "Admin");
    let res = t.call("POST", &format!("/api/groups/{group}/leave"), Some(&admin_cookie), None).await;
    assert_eq!(res.status, StatusCode::OK, "{:?}", res.body);
    assert_eq!(t.call("GET", "/api/workspace", Some(&second_admin), None).await.status, StatusCode::OK);
    assert_eq!(t.call("POST", &format!("/api/groups/{group}/leave"), Some(&second_admin), None).await.status, StatusCode::BAD_REQUEST, "now the last Admin");
}

#[tokio::test]
async fn deleting_a_workspace_needs_an_admin_and_the_exact_name() {
    let t = &TestApp::new(250);
    let (group, _, admin, project) = t.workspace("del-guard").await;
    let other_admin = t.workspace("del-guard-2").await.2;
    let (_, member) = person(t, group, "Mia", "Member");
    let (_, client) = person(t, group, "Cleo", "Client");
    let uri = format!("/api/groups/{group}");
    let name = "Group del-guard";

    for wrong in ["group del-guard", "Group del-guard ", "Group", "", " Group del-guard"] {
        let res = t.call("DELETE", &uri, Some(&admin), Some(json!({ "name": wrong }))).await;
        assert_eq!(res.status, StatusCode::BAD_REQUEST, "{wrong:?}: {:?}", res.body);
    }
    assert_eq!(t.call("DELETE", &uri, Some(&admin), Some(json!({}))).await.status, StatusCode::UNPROCESSABLE_ENTITY, "name is required");
    for cookie in [&member, &client, &other_admin] {
        assert_eq!(t.call("DELETE", &uri, Some(cookie), Some(json!({ "name": name }))).await.status, StatusCode::FORBIDDEN);
    }
    assert_eq!(t.call("DELETE", &uri, None, Some(json!({ "name": name }))).await.status, StatusCode::UNAUTHORIZED);
    let still: i64 = t.exec(|db| db.query_row("SELECT (SELECT COUNT(*) FROM groups WHERE id=?1) + (SELECT COUNT(*) FROM projects WHERE id=?2)", params![group, project], |r| r.get(0))).unwrap();
    assert_eq!(still, 2, "nothing was deleted");
}

/// Everything a workspace can own, created through the API where the payload is simple and by SQL
/// otherwise. Returns the attachment file paths.
async fn populate(t: &TestApp, cookie: &str, group: i64, admin: i64, project: i64, tag: &str) -> Vec<std::path::PathBuf> {
    let label = t.call("POST", "/api/labels", Some(cookie), Some(json!({"name":format!("Bug {tag}"),"color":"#ff0000"}))).await.body["id"].as_i64().unwrap();
    let task = t.task(cookie, project, &format!("Parent {tag}")).await["id"].as_i64().unwrap();
    let other_task = t.task(cookie, project, &format!("Sibling {tag}")).await["id"].as_i64().unwrap();
    let sub = t.call("POST", "/api/tasks", Some(cookie), Some(json!({"project_id":project,"title":"Sub","parent_id":task}))).await;
    assert_eq!(sub.status, StatusCode::OK, "{:?}", sub.body);
    let patched = t.call("PATCH", &format!("/api/tasks/{task}"), Some(cookie), Some(json!({"label_ids":[label]}))).await;
    assert_eq!(patched.status, StatusCode::OK, "{:?}", patched.body);
    let trashed = t.task(cookie, project, "Trashed").await["id"].as_i64().unwrap();
    assert_eq!(t.call("DELETE", &format!("/api/tasks/{trashed}"), Some(cookie), None).await.status, StatusCode::NO_CONTENT);
    let note = t.call("POST", "/api/notes", Some(cookie), Some(json!({"title":format!("Note {tag}"),"visibility":"workspace"}))).await.body["id"].as_i64().unwrap();
    t.call("POST", "/api/notes", Some(cookie), Some(json!({"title":"In project","visibility":"project","project_id":project}))).await;
    invite(t, cookie, group, None).await;

    let mut files = Vec::new();
    for (uri, name) in [(format!("/api/tasks/{task}/attachments"), "task.txt"), (format!("/api/notes/{note}/attachments"), "note.txt")] {
        let up = t.send(&t.app, multipart_req(&uri, cookie, name, format!("content {tag} {name}").as_bytes())).await;
        assert_eq!(up.status, StatusCode::OK, "{:?}", up.body);
    }
    let keys: Vec<String> = t.exec(|db| {
        let mut keys: Vec<String> = db.prepare("SELECT a.storage_key FROM attachments a JOIN tasks t ON t.id=a.task_id JOIN projects p ON p.id=t.project_id WHERE p.group_id=?").unwrap()
            .query_map([group], |r| r.get(0)).unwrap().collect::<rusqlite::Result<_>>().unwrap();
        keys.extend(db.prepare("SELECT a.storage_key FROM note_attachments a JOIN notes n ON n.id=a.note_id WHERE n.group_id=?").unwrap()
            .query_map([group], |r| r.get::<_, String>(0)).unwrap().collect::<rusqlite::Result<Vec<_>>>().unwrap());
        keys
    });
    for key in keys { files.push(attachments::config().dir.join(key)); }

    t.exec(|db| {
        let run = |sql: &str, p: &[&dyn rusqlite::ToSql]| { db.execute(sql, p).unwrap_or_else(|e| panic!("{sql}: {e}")); };
        let (group, admin, project, task, other_task, note) = (group, admin, project, task, other_task, note);
        run("INSERT INTO comments(task_id,member_id,content) VALUES(?,?,'hello')", params![task, admin]);
        let comment = db.last_insert_rowid();
        run("INSERT INTO comment_reactions(comment_id,member_id,emoji) VALUES(?,?,'x')", params![comment, admin]);
        run("INSERT INTO comments(task_id,member_id,content,parent_id) VALUES(?,?,'reply',?)", params![task, admin, comment]);
        run("INSERT INTO task_private_descriptions(task_id,content) VALUES(?,'secret')", params![task]);
        run("INSERT INTO fields(project_id,name,kind) VALUES(?,'Estimate','number')", params![project]);
        let field = db.last_insert_rowid();
        run("INSERT INTO task_field_values(task_id,field_id,value) VALUES(?,?,'3')", params![task, field]);
        run("INSERT OR REPLACE INTO task_watchers(task_id,member_id) VALUES(?,?)", params![task, admin]);
        run("INSERT INTO task_relations(task_id,related_id,kind) VALUES(?,?,'blocks')", params![task, other_task]);
        run("INSERT INTO cycles(project_id,name,start_date,end_date) VALUES(?,'Sprint','2026-01-01','2026-01-14')", params![project]);
        run("INSERT INTO saved_views(project_id,owner_id,name) VALUES(?,?,'My view')", params![project, admin]);
        run("INSERT INTO task_templates(project_id,name) VALUES(?,'Template')", params![project]);
        run("INSERT INTO group_ai_settings(group_id,api_key,model) VALUES(?,'k','m')", params![group]);
        run("INSERT INTO mcp_tokens(member_id,group_id,name,token_hash,prefix,scopes) VALUES(?,?,'tok',?,'arnotes_mcp_x','{\"projects\":[1]}')", params![admin, group, format!("hash-{tag}")]);
        run("INSERT INTO notifications(member_id,group_id,task_id,project_id,kind) VALUES(?,?,?,?,'mention')", params![admin, group, task, project]);
        run("INSERT INTO note_comments(note_id,author_id,body) VALUES(?,?,'nc')", params![note, admin]);
        run("INSERT INTO member_project_prefs(member_id,project_id,favorite,position) VALUES(?,?,1,0)", params![admin, project]);
    });
    files
}

/// `(table, predicate over ?1 = group id)` for every table that hangs off a workspace.
const OWNED: &[(&str, &str)] = &[
    ("group_members", "group_id=?1"), ("group_invites", "group_id=?1"), ("labels", "group_id=?1"), ("group_ai_settings", "group_id=?1"),
    ("mcp_tokens", "group_id=?1"), ("notifications", "group_id=?1"), ("notes", "group_id=?1"), ("projects", "group_id=?1"),
    ("fields", "project_id IN (SELECT id FROM projects WHERE group_id=?1)"),
    ("project_members", "project_id IN (SELECT id FROM projects WHERE group_id=?1)"),
    ("project_states", "project_id IN (SELECT id FROM projects WHERE group_id=?1)"),
    ("cycles", "project_id IN (SELECT id FROM projects WHERE group_id=?1)"),
    ("saved_views", "project_id IN (SELECT id FROM projects WHERE group_id=?1)"),
    ("task_templates", "project_id IN (SELECT id FROM projects WHERE group_id=?1)"),
    ("member_project_prefs", "project_id IN (SELECT id FROM projects WHERE group_id=?1)"),
    ("tasks", "project_id IN (SELECT id FROM projects WHERE group_id=?1)"),
    ("task_labels", "task_id IN (SELECT t.id FROM tasks t JOIN projects p ON p.id=t.project_id WHERE p.group_id=?1)"),
    ("task_field_values", "task_id IN (SELECT t.id FROM tasks t JOIN projects p ON p.id=t.project_id WHERE p.group_id=?1)"),
    ("task_private_descriptions", "task_id IN (SELECT t.id FROM tasks t JOIN projects p ON p.id=t.project_id WHERE p.group_id=?1)"),
    ("task_updates", "task_id IN (SELECT t.id FROM tasks t JOIN projects p ON p.id=t.project_id WHERE p.group_id=?1)"),
    ("comments", "task_id IN (SELECT t.id FROM tasks t JOIN projects p ON p.id=t.project_id WHERE p.group_id=?1)"),
    ("comment_reactions", "comment_id IN (SELECT c.id FROM comments c JOIN tasks t ON t.id=c.task_id JOIN projects p ON p.id=t.project_id WHERE p.group_id=?1)"),
    ("attachments", "task_id IN (SELECT t.id FROM tasks t JOIN projects p ON p.id=t.project_id WHERE p.group_id=?1)"),
    ("task_watchers", "task_id IN (SELECT t.id FROM tasks t JOIN projects p ON p.id=t.project_id WHERE p.group_id=?1)"),
    ("task_relations", "task_id IN (SELECT t.id FROM tasks t JOIN projects p ON p.id=t.project_id WHERE p.group_id=?1)"),
    ("note_comments", "note_id IN (SELECT id FROM notes WHERE group_id=?1)"),
    ("note_attachments", "note_id IN (SELECT id FROM notes WHERE group_id=?1)"),
];
/// Rows per table for one workspace.
fn counts(t: &TestApp, group: i64) -> Vec<(&'static str, i64)> {
    t.exec(|db| OWNED.iter().map(|(table, pred)| (*table, db.query_row(&format!("SELECT COUNT(*) FROM {table} WHERE {pred}"), [group], |r| r.get(0)).unwrap())).collect())
}
/// Rows per table in the whole database (catches orphans that belong to no workspace any more).
fn totals(t: &TestApp) -> Vec<(&'static str, i64)> {
    t.exec(|db| OWNED.iter().map(|(table, _)| (*table, db.query_row(&format!("SELECT COUNT(*) FROM {table}"), [], |r| r.get(0)).unwrap())).collect())
}

#[tokio::test]
async fn deleting_a_workspace_removes_everything_in_it_and_nothing_else() {
    let _uploads = UPLOADS.read().await;
    let t = &TestApp::new(251);
    let (doomed, admin, admin_cookie, project) = t.workspace("doomed").await;
    let (survivor, other_admin, other_cookie, other_project) = t.workspace("survivor").await;
    let (mia, mia_cookie) = person(t, doomed, "Mia", "Member");
    let (solo, solo_cookie) = person(t, doomed, "Solo", "Member");
    t.join(survivor, mia, "Member");
    t.join(survivor, admin, "Member"); // the deleting admin also belongs to the survivor
    t.grant(project, mia, "editor");
    let admin_second_session = t.session(admin, Some(doomed));
    let _ = (solo, other_admin);

    let doomed_files = populate(t, &admin_cookie, doomed, admin, project, "doomed").await;
    let survivor_files = populate(t, &other_cookie, survivor, other_admin, other_project, "survivor").await;
    assert_eq!(doomed_files.len(), 2);
    assert!(doomed_files.iter().chain(&survivor_files).all(|p| p.is_file()), "uploaded files exist");
    let before = (counts(t, doomed), counts(t, survivor), totals(t));
    for (table, n) in &before.0 { assert!(*n > 0, "test data for {table} (doomed)"); }
    for (table, n) in &before.1 { assert!(*n > 0, "test data for {table} (survivor)"); }
    let mut rx = t.state.events.subscribe();

    let res = t.call("DELETE", &format!("/api/groups/{doomed}"), Some(&admin_cookie), Some(json!({"name":"Group doomed"}))).await;
    assert_eq!(res.status, StatusCode::OK, "{:?}", res.body);
    assert_eq!(res.body["active_group_id"], survivor, "the caller lands in their other workspace");

    // Rows: the workspace is gone from every table, the other one is untouched, nothing is orphaned.
    assert!(counts(t, doomed).iter().all(|(_, n)| *n == 0), "{:?}", counts(t, doomed));
    assert_eq!(counts(t, survivor), before.1, "other workspace untouched");
    for ((table, total), (_, kept)) in totals(t).iter().zip(&before.1) { assert_eq!(total, kept, "orphan rows in {table}"); }
    let (groups, fts, queued): (i64, i64, i64) = t.exec(|db| (
        db.query_row("SELECT COUNT(*) FROM groups WHERE id=?", [doomed], |r| r.get(0)).unwrap(),
        db.query_row("SELECT COUNT(*) FROM notes_fts", [], |r| r.get(0)).unwrap(),
        db.query_row("SELECT COUNT(*) FROM attachment_trash", [], |r| r.get(0)).unwrap()));
    assert_eq!(groups, 0);
    let survivor_notes = before.1.iter().find(|(table, _)| *table == "notes").unwrap().1;
    assert_eq!(fts, survivor_notes, "search index rows of the deleted notes are gone");
    assert_eq!(queued, 0, "file trash queue drained");
    // Files: the deleted workspace's are gone, the other workspace's stay.
    assert!(doomed_files.iter().all(|p| !p.exists()), "attachment files removed from disk");
    assert!(survivor_files.iter().all(|p| p.is_file()), "other workspace's files untouched");
    // Members, sessions.
    let members: i64 = t.exec(|db| db.query_row("SELECT COUNT(*) FROM members", [], |r| r.get(0))).unwrap();
    assert_eq!(members, 4, "accounts are not deleted");
    assert_eq!(active(t, &admin_cookie).await, Some(survivor));
    assert_eq!(active(t, &admin_second_session).await, Some(survivor), "other sessions move too");
    assert_eq!(active(t, &mia_cookie).await, Some(survivor), "member with another workspace");
    assert_eq!(active(t, &solo_cookie).await, None, "member with no other workspace");
    assert_eq!(t.call("GET", "/api/workspace", Some(&solo_cookie), None).await.status, StatusCode::CONFLICT);
    let ws = t.call("GET", "/api/workspace", Some(&mia_cookie), None).await;
    assert_eq!((ws.status, &ws.body["group"]["id"]), (StatusCode::OK, &json!(survivor)));
    // The other workspace still works.
    assert_eq!(t.call("GET", "/api/workspace", Some(&other_cookie), None).await.status, StatusCode::OK);
    // Realtime: members of the deleted workspace hear about it (the event carries the group id).
    let events = drain_json(&mut rx);
    assert!(events.iter().any(|e| e["type"] == "group_deleted" && e["group_id"] == doomed && e["actor_id"] == admin), "{events:?}");
    // The workspace cannot be deleted twice.
    assert_eq!(t.call("DELETE", &format!("/api/groups/{doomed}"), Some(&admin_cookie), Some(json!({"name":"Group doomed"}))).await.status, StatusCode::FORBIDDEN);
}

/// Databases migrated from the pre-groups schema have `projects.group_id` WITHOUT `ON DELETE CASCADE`
/// (db.rs legacy `ALTER TABLE projects ADD COLUMN group_id INTEGER REFERENCES groups(id)`); deleting a
/// workspace has to remove its projects explicitly. Rebuilds `projects` that way (SQLite's 12-step
/// table rebuild: foreign keys off, `legacy_alter_table` so children keep pointing at "projects").
#[tokio::test]
async fn delete_workspace_on_a_legacy_schema_without_project_cascade() {
    let t = &TestApp::new(233);
    let (group, _, admin, project) = t.workspace("legacy").await;
    t.task(&admin, project, "Left behind").await;
    t.exec(|db| {
        let (sql, extras): (String, Vec<String>) = (
            db.query_row("SELECT sql FROM sqlite_master WHERE type='table' AND name='projects'", [], |r| r.get(0)).unwrap(),
            db.prepare("SELECT sql FROM sqlite_master WHERE tbl_name='projects' AND type IN ('index','trigger') AND sql IS NOT NULL").unwrap()
                .query_map([], |r| r.get(0)).unwrap().collect::<Result<_, _>>().unwrap(),
        );
        let legacy = sql.replace("REFERENCES groups(id) ON DELETE CASCADE", "REFERENCES groups(id)").replacen("projects", "projects_legacy", 1);
        assert!(!legacy.contains("groups(id) ON DELETE CASCADE"), "the cascade is gone: {legacy}");
        db.execute_batch("PRAGMA foreign_keys=OFF; PRAGMA legacy_alter_table=ON;").unwrap();
        db.execute_batch(&format!(
            "BEGIN; {legacy}; INSERT INTO projects_legacy SELECT * FROM projects; DROP TABLE projects; ALTER TABLE projects_legacy RENAME TO projects; COMMIT;")).unwrap();
        for extra in extras { db.execute_batch(&extra).unwrap(); }
        db.execute_batch("PRAGMA legacy_alter_table=OFF; PRAGMA foreign_keys=ON;").unwrap();
        let fk: i64 = db.query_row("SELECT COUNT(*) FROM pragma_foreign_key_check", [], |r| r.get(0)).unwrap();
        assert_eq!(fk, 0, "rebuilt schema is consistent");
        let cascade: i64 = db.query_row("SELECT COUNT(*) FROM pragma_foreign_key_list('projects') WHERE \"from\"='group_id' AND on_delete='CASCADE'", [], |r| r.get(0)).unwrap();
        assert_eq!(cascade, 0, "projects.group_id no longer cascades");
    });
    // Sanity: the legacy schema really blocks a plain group delete.
    assert!(t.exec(|db| db.execute("DELETE FROM groups WHERE id=?", [group])).is_err(), "FK without cascade refuses");

    let res = t.call("DELETE", &format!("/api/groups/{group}"), Some(&admin), Some(json!({"name":"Group legacy"}))).await;
    assert_eq!(res.status, StatusCode::OK, "{:?}", res.body);
    t.exec(|db| {
        for (table, sql) in [("groups", "id=?1"), ("projects", "group_id=?1"), ("tasks", "project_id IN (SELECT id FROM projects WHERE group_id=?1) OR project_id=?2")] {
            let n: i64 = if table == "tasks" {
                db.query_row(&format!("SELECT COUNT(*) FROM tasks WHERE {sql}"), params![group, project], |r| r.get(0)).unwrap()
            } else {
                db.query_row(&format!("SELECT COUNT(*) FROM {table} WHERE {sql}"), [group], |r| r.get(0)).unwrap()
            };
            assert_eq!(n, 0, "{table} rows left");
        }
    });
}
