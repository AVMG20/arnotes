// Integration tests for the personal Home scratchpad (scratchpad.rs): round-trip, private per member,
// separate per workspace, the 100 KB cap, and sessions required.
use super::*;

const DOC: &str = r#"{"type":"doc","content":[{"type":"bulletList","content":[{"type":"listItem","content":[{"type":"paragraph","content":[{"type":"text","text":"tmrw livegang"}]}]}]}]}"#;

#[tokio::test]
async fn scratchpad_round_trips_for_the_signed_in_member() {
    let t = &TestApp::new(230);
    let (group, _admin, cookie, _project) = t.workspace("pad").await;

    let res = t.call("GET", "/api/me/scratchpad", Some(&cookie), None).await;
    assert_eq!(res.status, StatusCode::OK, "{:?}", res.body);
    assert_eq!((res.body["content"].as_str(), res.body["updated_at"].is_null()), (Some(""), true), "empty until saved");

    let res = t.call("PUT", "/api/me/scratchpad", Some(&cookie), Some(json!({"content": DOC}))).await;
    assert_eq!(res.status, StatusCode::OK, "{:?}", res.body);
    assert_eq!(res.body["content"], DOC);
    assert!(res.body["updated_at"].is_string());

    let res = t.call("GET", "/api/me/scratchpad", Some(&cookie), None).await;
    assert_eq!(res.body["content"], DOC);

    // Overwrite (upsert), and a Client may keep one too (it's only their own text).
    assert_eq!(t.call("PUT", "/api/me/scratchpad", Some(&cookie), Some(json!({"content": ""}))).await.status, StatusCode::OK);
    assert_eq!(t.call("GET", "/api/me/scratchpad", Some(&cookie), None).await.body["content"], "");
    let client = t.member("Client", "client-pad@example.com", None);
    t.join(group, client, "Client");
    let client_cookie = t.session(client, Some(group));
    assert_eq!(t.call("PUT", "/api/me/scratchpad", Some(&client_cookie), Some(json!({"content": "mine"}))).await.status, StatusCode::OK);
    assert_eq!(t.call("GET", "/api/me/scratchpad", Some(&client_cookie), None).await.body["content"], "mine");

    // Validation + the size cap (100 KB of content).
    assert!(t.call("PUT", "/api/me/scratchpad", Some(&cookie), Some(json!({"nope": 1}))).await.status.is_client_error());
    let res = t.call("PUT", "/api/me/scratchpad", Some(&cookie), Some(json!({"content": "x".repeat(100 * 1024 + 1)}))).await;
    assert_eq!(res.status, StatusCode::BAD_REQUEST);
    assert_eq!(t.call("PUT", "/api/me/scratchpad", Some(&cookie), Some(json!({"content": "x".repeat(100 * 1024)}))).await.status, StatusCode::OK);
}

#[tokio::test]
async fn scratchpad_is_private_per_member_and_per_workspace() {
    let t = &TestApp::new(231);
    let (group_a, admin, admin_a, _project) = t.workspace("pad-a").await;
    let colleague = t.member("Colleague", "colleague-pad@example.com", None);
    t.join(group_a, colleague, "Member");
    let colleague_cookie = t.session(colleague, Some(group_a));

    assert_eq!(t.call("PUT", "/api/me/scratchpad", Some(&admin_a), Some(json!({"content": "admin notes"}))).await.status, StatusCode::OK);
    assert_eq!(t.call("GET", "/api/me/scratchpad", Some(&colleague_cookie), None).await.body["content"], "", "not shared with teammates");
    assert_eq!(t.call("PUT", "/api/me/scratchpad", Some(&colleague_cookie), Some(json!({"content": "colleague notes"}))).await.status, StatusCode::OK);
    assert_eq!(t.call("GET", "/api/me/scratchpad", Some(&admin_a), None).await.body["content"], "admin notes");

    // Same person, second workspace: a separate scratchpad.
    let group_b = t.group("Pad B");
    t.join(group_b, admin, "Member");
    let admin_b = t.session(admin, Some(group_b));
    assert_eq!(t.call("GET", "/api/me/scratchpad", Some(&admin_b), None).await.body["content"], "");
    assert_eq!(t.call("PUT", "/api/me/scratchpad", Some(&admin_b), Some(json!({"content": "workspace b"}))).await.status, StatusCode::OK);
    assert_eq!(t.call("GET", "/api/me/scratchpad", Some(&admin_a), None).await.body["content"], "admin notes");
    assert_eq!(t.call("GET", "/api/me/scratchpad", Some(&admin_b), None).await.body["content"], "workspace b");
}

#[tokio::test]
async fn scratchpad_requires_a_session() {
    let t = &TestApp::new(232);
    let _ = t.workspace("pad-anon").await;
    assert_eq!(t.call("GET", "/api/me/scratchpad", None, None).await.status, StatusCode::UNAUTHORIZED);
    assert_eq!(t.call("PUT", "/api/me/scratchpad", None, Some(json!({"content": "x"}))).await.status, StatusCode::UNAUTHORIZED);
    assert_eq!(t.call("PUT", "/api/me/scratchpad", Some("arnotes_session=bogus"), Some(json!({"content": "x"}))).await.status, StatusCode::UNAUTHORIZED);
}
