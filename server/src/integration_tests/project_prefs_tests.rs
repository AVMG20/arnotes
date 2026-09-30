// Integration tests for favourite projects + the per-user sidebar order (project_prefs.rs).
use super::*;

async fn new_project(t: &TestApp, cookie: &str, name: &str) -> i64 {
    let res = t.call("POST", "/api/projects", Some(cookie), Some(json!({"name":name,"description":"","color":"#ff6600","icon":"globe"}))).await;
    assert_eq!(res.status, StatusCode::OK, "{:?}", res.body);
    res.body["id"].as_i64().unwrap()
}
async fn put_layout(t: &TestApp, cookie: &str, favorites: &[i64], others: &[i64]) -> Res {
    t.call("PUT", "/api/projects/prefs", Some(cookie), Some(json!({"favorites":favorites,"others":others}))).await
}
/// `(project, favorite, position)` rows of the snapshot's `project_prefs`.
async fn prefs(t: &TestApp, cookie: &str) -> Vec<(i64, bool, Option<i64>)> {
    let ws = t.call("GET", "/api/workspace", Some(cookie), None).await;
    assert_eq!(ws.status, StatusCode::OK);
    ws.body["project_prefs"].as_array().unwrap().iter()
        .map(|p| (p["project_id"].as_i64().unwrap(), p["favorite"].as_bool().unwrap(), p["position"].as_i64())).collect()
}
fn count_rows(t: &TestApp, member: i64) -> i64 {
    t.exec(|db| db.query_row("SELECT COUNT(*) FROM member_project_prefs WHERE member_id=?", [member], |r| r.get(0)).unwrap())
}

#[tokio::test]
async fn project_prefs_save_and_read_order_and_favorites() {
    let t = &TestApp::new(243);
    let (_, _, admin, p1) = t.workspace("pprefs1").await;
    let (p2, p3, p4) = (new_project(t, &admin, "Two").await, new_project(t, &admin, "Three").await, new_project(t, &admin, "Four").await);

    assert!(prefs(t, &admin).await.is_empty(), "no saved layout by default");

    let res = put_layout(t, &admin, &[p3, p1], &[p4, p2]).await;
    assert_eq!(res.status, StatusCode::OK, "{:?}", res.body);
    let expected = vec![(p3, true, Some(0)), (p1, true, Some(1)), (p4, false, Some(0)), (p2, false, Some(1))];
    assert_eq!(prefs(t, &admin).await, expected);
    assert_eq!(res.body.as_array().unwrap().len(), 4, "the response is the stored layout");

    // Replaced as a whole: dragging a favourite back to the normal list, reordering the rest.
    assert_eq!(put_layout(t, &admin, &[p3], &[p2, p1, p4]).await.status, StatusCode::OK);
    assert_eq!(prefs(t, &admin).await, vec![(p3, true, Some(0)), (p2, false, Some(0)), (p1, false, Some(1)), (p4, false, Some(2))]);

    // A project that is not named loses its saved place; repeats keep their first place;
    // a project in both lists is a favourite.
    assert_eq!(put_layout(t, &admin, &[p2, p2], &[p2, p1]).await.status, StatusCode::OK);
    assert_eq!(prefs(t, &admin).await, vec![(p2, true, Some(0)), (p1, false, Some(0))]);

    // Empty layout clears everything; too many ids are refused.
    assert_eq!(put_layout(t, &admin, &[], &[]).await.status, StatusCode::OK);
    assert!(prefs(t, &admin).await.is_empty());
    let too_many: Vec<i64> = (1..=2001).collect();
    assert_eq!(put_layout(t, &admin, &too_many, &[]).await.status, StatusCode::BAD_REQUEST);
    assert_eq!(t.call("PUT", "/api/projects/prefs", None, Some(json!({"favorites":[],"others":[]}))).await.status, StatusCode::UNAUTHORIZED);

    // The static route does not shadow project updates.
    assert_eq!(t.call("PUT", &format!("/api/projects/{p1}"), Some(&admin), Some(json!({"name":"Renamed","description":"","color":"#ff6600","icon":"globe"}))).await.status, StatusCode::OK);
}

#[tokio::test]
async fn project_prefs_ignore_inaccessible_projects_and_hide_revoked_ones() {
    let t = &TestApp::new(244);
    let (group, _, admin, open) = t.workspace("pprefs2").await;
    let (granted, hidden) = (new_project(t, &admin, "Granted").await, new_project(t, &admin, "Hidden").await);
    let member = t.member("Mem", "mem@pprefs2.example", None);
    t.join(group, member, "Member");
    let cookie = t.session(member, Some(group));
    t.grant(open, member, "viewer");
    t.grant(granted, member, "editor");

    // Another workspace's project, a project without access, and an id that does not exist.
    let (_, _, other_admin, foreign) = t.workspace("pprefs2-other").await;
    assert_ne!(foreign, 0);
    let res = put_layout(t, &cookie, &[hidden, foreign, 999_999, granted], &[open]).await;
    assert_eq!(res.status, StatusCode::OK, "{:?}", res.body);
    assert_eq!(prefs(t, &cookie).await, vec![(granted, true, Some(0)), (open, false, Some(0))]);
    assert_eq!(count_rows(t, member), 2, "nothing is stored for inaccessible projects");
    let stored: i64 = t.exec(|db| db.query_row("SELECT COUNT(*) FROM member_project_prefs WHERE project_id IN (?,?)", [hidden, foreign], |r| r.get(0)).unwrap());
    assert_eq!(stored, 0);
    assert!(prefs(t, &other_admin).await.is_empty());

    // An admin sees every project of their workspace, but not another workspace's.
    assert_eq!(put_layout(t, &admin, &[hidden, foreign], &[]).await.status, StatusCode::OK);
    assert_eq!(prefs(t, &admin).await, vec![(hidden, true, Some(0))]);

    // Revoked access hides the preference (the row stays, so re-granting restores it).
    let res = t.call("DELETE", &format!("/api/projects/{granted}/members/{member}"), Some(&admin), None).await;
    assert!(res.status.is_success(), "{:?}", res.body);
    assert_eq!(prefs(t, &cookie).await, vec![(open, false, Some(0))]);
    t.grant(granted, member, "editor");
    assert_eq!(prefs(t, &cookie).await, vec![(granted, true, Some(0)), (open, false, Some(0))]);
}

#[tokio::test]
async fn project_prefs_cascade_with_projects_and_members() {
    let t = &TestApp::new(245);
    let (group, _, admin, p1) = t.workspace("pprefs3").await;
    let p2 = new_project(t, &admin, "Two").await;
    let member = t.member("Mem", "mem@pprefs3.example", None);
    t.join(group, member, "Member");
    let cookie = t.session(member, Some(group));
    t.grant(p1, member, "editor");
    t.grant(p2, member, "editor");
    assert_eq!(put_layout(t, &cookie, &[p1], &[p2]).await.status, StatusCode::OK);
    assert_eq!(put_layout(t, &admin, &[p2], &[p1]).await.status, StatusCode::OK);
    let rows = |project: i64| -> i64 { t.exec(|db| db.query_row("SELECT COUNT(*) FROM member_project_prefs WHERE project_id=?", [project], |r| r.get(0)).unwrap()) };
    assert_eq!((rows(p1), rows(p2)), (2, 2));

    // Deleting a project removes its rows for everyone; the rest of the layout stays.
    let res = t.call("DELETE", &format!("/api/projects/{p1}"), Some(&admin), None).await;
    assert!(res.status.is_success(), "{:?}", res.body);
    assert_eq!((rows(p1), rows(p2)), (0, 2));
    assert_eq!(prefs(t, &cookie).await, vec![(p2, false, Some(0))]);

    // Removing the member from the workspace removes their layout there.
    let res = t.call("DELETE", &format!("/api/members/{member}"), Some(&admin), None).await;
    assert!(res.status.is_success(), "{:?}", res.body);
    assert_eq!(count_rows(t, member), 0);
    assert_eq!(rows(p2), 1, "the admin's row is untouched");

    // Deleting the account cascades too (foreign key).
    let other = t.member("Gone", "gone@pprefs3.example", None);
    t.join(group, other, "Member");
    t.grant(p2, other, "viewer");
    assert_eq!(put_layout(t, &t.session(other, Some(group)), &[p2], &[]).await.status, StatusCode::OK);
    assert_eq!(count_rows(t, other), 1);
    t.exec(|db| db.execute("DELETE FROM members WHERE id=?", [other]).unwrap());
    assert_eq!(count_rows(t, other), 0);
}

#[tokio::test]
async fn project_prefs_are_per_user_and_per_workspace() {
    let t = &TestApp::new(246);
    let (group, admin_id, admin, p1) = t.workspace("pprefs4").await;
    let p2 = new_project(t, &admin, "Two").await;
    let ann = t.member("Ann", "ann@pprefs4.example", None);
    t.join(group, ann, "Member");
    let ann_cookie = t.session(ann, Some(group));
    t.grant(p1, ann, "editor");
    t.grant(p2, ann, "editor");

    assert_eq!(put_layout(t, &admin, &[p2], &[p1]).await.status, StatusCode::OK);
    assert!(prefs(t, &ann_cookie).await.is_empty(), "someone else's layout is not mine");
    assert_eq!(put_layout(t, &ann_cookie, &[p1], &[p2]).await.status, StatusCode::OK);
    assert_eq!(prefs(t, &admin).await, vec![(p2, true, Some(0)), (p1, false, Some(0))]);
    assert_eq!(prefs(t, &ann_cookie).await, vec![(p1, true, Some(0)), (p2, false, Some(0))]);

    // The same account in a second workspace has its own layout; saving there leaves the first alone.
    let group2 = t.group("Second");
    t.join(group2, admin_id, "Admin");
    let admin2 = t.session(admin_id, Some(group2));
    let q1 = new_project(t, &admin2, "Elsewhere").await;
    assert!(prefs(t, &admin2).await.is_empty());
    assert_eq!(put_layout(t, &admin2, &[], &[q1]).await.status, StatusCode::OK);
    assert_eq!(prefs(t, &admin2).await, vec![(q1, false, Some(0))]);
    assert_eq!(prefs(t, &admin).await, vec![(p2, true, Some(0)), (p1, false, Some(0))], "saving in workspace 2 keeps workspace 1's layout");
}
