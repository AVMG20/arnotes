// In-process integration tests: the real router (`build_app`) on a temp SQLite file, driven with
// `tower::ServiceExt::oneshot`. Run with `cargo test`. Each test uses its own DB and its own fake
// client IP (rate limits are global in-memory buckets keyed by IP/email).
use super::*;
use axum::{body::Body, extract::ConnectInfo, http::Request};
use http_body_util::BodyExt;
use serde_json::{json, Value};
use std::sync::Once;
use tower::ServiceExt;

static INIT: Once = Once::new();
/// Demo-mode starts empty the (process-wide) upload dir: they hold this for writing, tests that
/// check files on disk hold it for reading.
static UPLOADS: tokio::sync::RwLock<()> = tokio::sync::RwLock::const_new(());

fn init_env() {
    INIT.call_once(|| {
        let base = std::env::temp_dir().join(format!("arnotes-tests-{}", std::process::id()));
        let statics = base.join("dist");
        std::fs::create_dir_all(statics.join("assets")).unwrap();
        std::fs::write(statics.join("assets/index-abc.js"), "export {}").unwrap();
        std::fs::write(statics.join("index.html"), "<!doctype html><title>Arnotes</title><div id=app></div>").unwrap();
        // Set once, before anything reads them (config/attachments cache these in OnceLocks).
        std::env::set_var("ARNOTES_UPLOAD_DIR", base.join("uploads"));
        std::env::set_var("ARNOTES_MAX_UPLOAD_MB", "1");
        std::env::set_var("ARNOTES_DEMO", "0");
        std::env::set_var("ARNOTES_BACKUP_DIR", base.join("backups"));
        std::env::set_var("STATIC_DIR", &statics);
    });
}

struct TestApp { app: Router, state: AppState, dir: tempfile::TempDir, ip: [u8; 4] }

struct Res { status: StatusCode, headers: HeaderMap, body: Value }

impl TestApp {
    fn new(ip: u8) -> Self {
        init_env();
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("arnotes.db");
        let state = open_state(path.to_str().unwrap()).unwrap();
        TestApp { app: build_app(state.clone()), state, dir, ip: [10, 1, 0, ip] }
    }
    /// A second server process on the same database file ("restart").
    fn restart(&self) -> Router {
        let path = self.dir.path().join("arnotes.db");
        build_app(open_state(path.to_str().unwrap()).unwrap())
    }

    fn exec<T>(&self, f: impl FnOnce(&Connection) -> T) -> T { f(&self.state.db.writer()) }

    fn member(&self, name: &str, email: &str, password: Option<&str>) -> i64 {
        let hash = password.map(|p| password_hash(p).unwrap()).unwrap_or_default();
        self.exec(|db| {
            db.execute("INSERT INTO members(name,email,color,role,password_hash) VALUES(?,?,'#9b8fe6','Member',?)", params![name, email, hash]).unwrap();
            db.last_insert_rowid()
        })
    }
    fn group(&self, name: &str) -> i64 {
        self.exec(|db| { db.execute("INSERT INTO groups(name) VALUES(?)", [name]).unwrap(); db.last_insert_rowid() })
    }
    fn join(&self, group_id: i64, member_id: i64, role: &str) {
        self.exec(|db| db.execute("INSERT INTO group_members(group_id,member_id,role) VALUES(?,?,?)", params![group_id, member_id, role]).unwrap());
    }
    fn grant(&self, project_id: i64, member_id: i64, role: &str) {
        self.exec(|db| db.execute("INSERT INTO project_members(project_id,member_id,role) VALUES(?,?,?)", params![project_id, member_id, role]).unwrap());
    }
    /// Session cookie for a member with an active group.
    fn session(&self, member_id: i64, group_id: Option<i64>) -> String {
        let token = self.exec(|db| security::create_session(db, member_id, group_id).unwrap());
        format!("arnotes_session={token}")
    }

    async fn send(&self, app: &Router, req: Request<Body>) -> Res {
        let mut req = req;
        req.extensions_mut().insert(ConnectInfo(SocketAddr::from((self.ip, 40000))));
        let res = app.clone().oneshot(req).await.unwrap();
        let status = res.status();
        let headers = res.headers().clone();
        let bytes = res.into_body().collect().await.unwrap().to_bytes();
        let body = serde_json::from_slice(&bytes).unwrap_or_else(|_| Value::String(String::from_utf8_lossy(&bytes).into_owned()));
        Res { status, headers, body }
    }
    async fn call(&self, method: &str, uri: &str, cookie: Option<&str>, body: Option<Value>) -> Res {
        let mut b = Request::builder().method(method).uri(uri).header("host", "localhost:3001");
        if let Some(c) = cookie { b = b.header("cookie", c); }
        if method != "GET" { b = b.header("content-type", "application/json"); }
        let body = body.map(|v| Body::from(v.to_string())).unwrap_or_else(Body::empty);
        self.send(&self.app, b.body(body).unwrap()).await
    }

    /// Workspace with an Admin; returns (group, admin id, admin cookie, project id).
    async fn workspace(&self, tag: &str) -> (i64, i64, String, i64) {
        let group = self.group(&format!("Group {tag}"));
        let admin = self.member("Admin", &format!("admin-{tag}@example.com"), None);
        self.join(group, admin, "Admin");
        let cookie = self.session(admin, Some(group));
        let res = self.call("POST", "/api/projects", Some(&cookie), Some(json!({"name":"Website","description":"","color":"#ff6600","icon":"globe"}))).await;
        assert_eq!(res.status, StatusCode::OK, "{:?}", res.body);
        (group, admin, cookie, res.body["id"].as_i64().unwrap())
    }
    async fn task(&self, cookie: &str, project_id: i64, title: &str) -> Value {
        let res = self.call("POST", "/api/tasks", Some(cookie), Some(json!({"project_id":project_id,"title":title}))).await;
        assert_eq!(res.status, StatusCode::OK, "{:?}", res.body);
        res.body
    }
}

fn cookie_from(res: &Res) -> String {
    let set = res.headers.get("set-cookie").expect("set-cookie").to_str().unwrap();
    set.split(';').next().unwrap().to_string()
}

#[tokio::test]
async fn health_ready_and_spa() {
    let t = &TestApp::new(1);
    let res = t.call("GET", "/api/health", None, None).await;
    assert_eq!(res.status, StatusCode::OK);
    let res = t.call("GET", "/api/ready", None, None).await;
    assert_eq!((res.status, res.body.as_str()), (StatusCode::OK, Some("ready")));
    assert!(res.headers.contains_key("x-request-id"), "request id is generated and echoed");
    let res = t.call("GET", "/login", None, None).await; // SPA fallback
    assert_eq!(res.status, StatusCode::OK);
    assert!(res.body.as_str().unwrap_or_default().contains("<div id=app>"));
    let req = Request::builder().uri("/api/health").header("x-request-id", "abc-123").body(Body::empty()).unwrap();
    let res = t.send(&t.app, req).await;
    assert_eq!(res.headers.get("x-request-id").unwrap(), "abc-123", "incoming request id is propagated");
}

#[tokio::test]
async fn auth_login_logout_and_session_persistence() {
    let t = &TestApp::new(2);
    let id = t.member("Ann", "ann@example.com", Some("correct horse"));
    let res = t.call("POST", "/api/auth/login", None, Some(json!({"email":"ANN@example.com ","password":"wrong password"}))).await;
    assert_eq!(res.status, StatusCode::UNAUTHORIZED);
    let res = t.call("POST", "/api/auth/login", None, Some(json!({"email":"nobody@example.com","password":"whatever1"}))).await;
    assert_eq!(res.status, StatusCode::UNAUTHORIZED);
    let res = t.call("POST", "/api/auth/login", None, Some(json!({"email":"ann@example.com","password":"correct horse"}))).await;
    assert_eq!(res.status, StatusCode::OK, "{:?}", res.body);
    let set = res.headers.get("set-cookie").unwrap().to_str().unwrap().to_string();
    assert!(set.contains("HttpOnly") && set.contains("SameSite=Lax"), "{set}");
    let cookie = cookie_from(&res);

    let me = t.call("GET", "/api/auth/me", Some(&cookie), None).await;
    assert_eq!(me.body["member"]["id"].as_i64(), Some(id));
    // Sessions live in SQLite: a restarted server still knows the cookie.
    let restarted = t.restart();
    let req = Request::builder().uri("/api/auth/me").header("cookie", &cookie).body(Body::empty()).unwrap();
    assert_eq!(t.send(&restarted, req).await.body["member"]["id"].as_i64(), Some(id));

    let res = t.call("POST", "/api/auth/logout", Some(&cookie), None).await;
    assert_eq!(res.status, StatusCode::NO_CONTENT);
    let me = t.call("GET", "/api/auth/me", Some(&cookie), None).await;
    assert!(me.body["member"].is_null(), "session is gone after logout");
    assert_eq!(t.call("GET", "/api/workspace", Some(&cookie), None).await.status, StatusCode::UNAUTHORIZED);
}

#[tokio::test]
async fn login_is_rate_limited_per_email() {
    let t = &TestApp::new(3);
    t.member("Rate", "rate@example.com", Some("correct horse"));
    let mut statuses = Vec::new();
    for _ in 0..11 {
        statuses.push(t.call("POST", "/api/auth/login", None, Some(json!({"email":"rate@example.com","password":"bad password"}))).await.status);
    }
    assert!(statuses[..10].iter().all(|s| *s == StatusCode::UNAUTHORIZED), "{statuses:?}");
    assert_eq!(statuses[10], StatusCode::TOO_MANY_REQUESTS);
    // Even the right password is refused while limited.
    let res = t.call("POST", "/api/auth/login", None, Some(json!({"email":"rate@example.com","password":"correct horse"}))).await;
    assert_eq!(res.status, StatusCode::TOO_MANY_REQUESTS);
}

#[tokio::test]
async fn csrf_origin_and_content_type_are_enforced() {
    let t = &TestApp::new(4);
    let (_, _, cookie, _) = t.workspace("csrf").await;
    let project = json!({"name":"X","description":"","color":"#ff6600","icon":"globe"}).to_string();
    let req = |origin: Option<&str>, content_type: &str| {
        let mut b = Request::builder().method("POST").uri("/api/projects").header("host", "localhost:3001")
            .header("cookie", &cookie).header("content-type", content_type);
        if let Some(o) = origin { b = b.header("origin", o); }
        b.body(Body::from(project.clone())).unwrap()
    };
    assert_eq!(t.send(&t.app, req(Some("https://evil.example"), "application/json")).await.status, StatusCode::FORBIDDEN);
    assert_eq!(t.send(&t.app, req(Some("null"), "application/json")).await.status, StatusCode::FORBIDDEN);
    assert_eq!(t.send(&t.app, req(Some("http://localhost:3001"), "text/plain")).await.status, StatusCode::UNSUPPORTED_MEDIA_TYPE);
    assert_eq!(t.send(&t.app, req(Some("http://localhost:3001"), "application/json")).await.status, StatusCode::OK);
    // Cross-site fetch without Origin header.
    let r = Request::builder().method("POST").uri("/api/projects").header("host", "localhost:3001").header("cookie", &cookie)
        .header("content-type", "application/json").header("sec-fetch-site", "cross-site").body(Body::from(project.clone())).unwrap();
    assert_eq!(t.send(&t.app, r).await.status, StatusCode::FORBIDDEN);
    // Cross-site websocket hijacking.
    let ws = Request::builder().uri("/api/ws").header("host", "localhost:3001").header("cookie", &cookie)
        .header("origin", "https://evil.example").header("connection", "upgrade").header("upgrade", "websocket")
        .header("sec-websocket-version", "13").header("sec-websocket-key", "dGhlIHNhbXBsZSBub25jZQ==").body(Body::empty()).unwrap();
    assert_eq!(t.send(&t.app, ws).await.status, StatusCode::FORBIDDEN);
}

#[tokio::test]
async fn groups_are_isolated() {
    let t = &TestApp::new(5);
    let (_, _, cookie_a, project_a) = t.workspace("a").await;
    let (_, _, cookie_b, project_b) = t.workspace("b").await;
    let task_b = t.task(&cookie_b, project_b, "Secret").await;
    let task_b = task_b["id"].as_i64().unwrap();

    let ws = t.call("GET", "/api/workspace", Some(&cookie_a), None).await;
    assert_eq!(ws.status, StatusCode::OK);
    let ids: Vec<i64> = ws.body["projects"].as_array().unwrap().iter().map(|p| p["id"].as_i64().unwrap()).collect();
    assert_eq!(ids, vec![project_a]);
    assert!(ws.body["tasks"].as_array().unwrap().iter().all(|t| t["project_id"].as_i64() == Some(project_a)));

    assert_eq!(t.call("PATCH", &format!("/api/tasks/{task_b}"), Some(&cookie_a), Some(json!({"title":"pwned"}))).await.status, StatusCode::NOT_FOUND);
    assert_eq!(t.call("GET", &format!("/api/tasks/{task_b}/activity"), Some(&cookie_a), None).await.status, StatusCode::NOT_FOUND);
    assert_eq!(t.call("POST", "/api/tasks", Some(&cookie_a), Some(json!({"project_id":project_b,"title":"x"}))).await.status, StatusCode::NOT_FOUND);
    assert_eq!(t.call("PUT", &format!("/api/projects/{project_b}"), Some(&cookie_a), Some(json!({"name":"x","description":"","color":"#ff6600","icon":"globe"}))).await.status, StatusCode::NOT_FOUND);
}

#[tokio::test]
async fn project_roles_viewer_editor_admin_client() {
    let t = &TestApp::new(6);
    let (group, _, admin_cookie, project) = t.workspace("roles").await;
    let task = t.task(&admin_cookie, project, "Task").await["id"].as_i64().unwrap();
    let mk = |name: &str, role: &str| { let id = t.member(name, &format!("{name}@roles.example"), None); t.join(group, id, role); (id, t.session(id, Some(group))) };
    let (viewer, viewer_cookie) = mk("viewer", "Member");
    let (editor, editor_cookie) = mk("editor", "Member");
    let (_, outsider_cookie) = mk("outsider", "Member");
    let (client, client_cookie) = mk("client", "Client");
    t.grant(project, viewer, "viewer");
    t.grant(project, editor, "editor");
    // Granting a Client more than viewer is refused by the API…
    let res = t.call("POST", &format!("/api/projects/{project}/members"), Some(&admin_cookie), Some(json!({"member_id":client,"role":"editor"}))).await;
    assert_eq!(res.status, StatusCode::BAD_REQUEST, "{:?}", res.body);
    // …and even a stored editor row is clamped to viewer.
    t.grant(project, client, "editor");

    let patch = |cookie: String| async move { t.call("PATCH", &format!("/api/tasks/{task}"), Some(&cookie), Some(json!({"priority":"high"}))).await.status };
    assert_eq!(patch(admin_cookie.clone()).await, StatusCode::OK, "workspace Admin = implicit project admin");
    assert_eq!(patch(editor_cookie.clone()).await, StatusCode::OK);
    assert_eq!(patch(viewer_cookie.clone()).await, StatusCode::FORBIDDEN);
    assert_eq!(patch(client_cookie.clone()).await, StatusCode::FORBIDDEN);
    assert_eq!(patch(outsider_cookie.clone()).await, StatusCode::NOT_FOUND, "no access = 404, existence not leaked");

    // Viewers and clients may comment.
    for cookie in [&viewer_cookie, &client_cookie] {
        let res = t.call("POST", &format!("/api/tasks/{task}/comments"), Some(cookie), Some(json!({"content":"hello"}))).await;
        assert_eq!(res.status, StatusCode::OK, "{:?}", res.body);
    }
    // Private comments: employees only. Clients can't post, see, reply to or react to them.
    let res = t.call("POST", &format!("/api/tasks/{task}/comments"), Some(&client_cookie), Some(json!({"content":"psst","private":true}))).await;
    assert_eq!(res.status, StatusCode::FORBIDDEN);
    let private = t.call("POST", &format!("/api/tasks/{task}/comments"), Some(&viewer_cookie), Some(json!({"content":"internal","private":true}))).await;
    assert_eq!(private.body["private"], true, "{:?}", private.body);
    let private = private.body["id"].as_i64().unwrap();
    let reply = t.call("POST", &format!("/api/tasks/{task}/comments"), Some(&admin_cookie), Some(json!({"content":"re","parent_id":private}))).await;
    assert_eq!(reply.body["private"], true, "a reply inherits its thread's privacy");
    let ids = |cookie: String| async move {
        t.call("GET", &format!("/api/tasks/{task}/activity"), Some(&cookie), None).await.body["comments"].as_array().unwrap().iter().map(|c| c["id"].as_i64().unwrap()).collect::<Vec<_>>()
    };
    assert!(ids(editor_cookie.clone()).await.contains(&private));
    assert!(!ids(client_cookie.clone()).await.contains(&private));
    assert_eq!(t.call("POST", &format!("/api/tasks/{task}/comments"), Some(&client_cookie), Some(json!({"content":"x","parent_id":private}))).await.status, StatusCode::BAD_REQUEST);
    assert_eq!(t.call("POST", &format!("/api/comments/{private}/reactions"), Some(&client_cookie), Some(json!({"emoji":"👍"}))).await.status, StatusCode::NOT_FOUND);
    // Project settings are admin-only.
    let field = json!({"name":"Estimate","kind":"number"});
    assert_eq!(t.call("POST", &format!("/api/projects/{project}/fields"), Some(&editor_cookie), Some(field.clone())).await.status, StatusCode::FORBIDDEN);
    // The outsider does not see the project in the snapshot.
    let ws = t.call("GET", "/api/workspace", Some(&outsider_cookie), None).await;
    assert!(ws.body["projects"].as_array().unwrap().is_empty());
}

#[tokio::test]
async fn task_patch_null_vs_missing() {
    let t = &TestApp::new(7);
    let (_, admin, cookie, project) = t.workspace("patch").await;
    let task = t.task(&cookie, project, "Semantics").await["id"].as_i64().unwrap();
    let url = format!("/api/tasks/{task}");
    let res = t.call("PATCH", &url, Some(&cookie), Some(json!({"due_date":"2026-10-01","assignee_id":admin,"start_date":"2026-09-30"}))).await;
    assert_eq!(res.status, StatusCode::OK, "{:?}", res.body);
    // Missing keys are untouched.
    let res = t.call("PATCH", &url, Some(&cookie), Some(json!({"title":"Renamed"}))).await;
    assert_eq!(res.body["title"], "Renamed");
    assert_eq!(res.body["due_date"], "2026-10-01");
    assert_eq!(res.body["assignee_id"].as_i64(), Some(admin));
    // Explicit null clears only that key.
    let res = t.call("PATCH", &url, Some(&cookie), Some(json!({"due_date":null}))).await;
    assert_eq!(res.status, StatusCode::OK);
    assert!(res.body["due_date"].is_null());
    assert_eq!(res.body["start_date"], "2026-09-30");
    assert_eq!(res.body["assignee_id"].as_i64(), Some(admin));
    // Invalid values are rejected without partial writes.
    let res = t.call("PATCH", &url, Some(&cookie), Some(json!({"title":"Should not stick","due_date":"2026-13-45"}))).await;
    assert_eq!(res.status, StatusCode::BAD_REQUEST);
    let ws = t.call("GET", "/api/workspace", Some(&cookie), None).await;
    let stored = ws.body["tasks"].as_array().unwrap().iter().find(|x| x["id"].as_i64() == Some(task)).unwrap().clone();
    assert_eq!(stored["title"], "Renamed");
    assert_eq!(t.call("PATCH", &url, Some(&cookie), Some(json!({"title":""}))).await.status, StatusCode::BAD_REQUEST);
    assert_eq!(t.call("PATCH", &url, Some(&cookie), Some(json!({"parent_id":task}))).await.status, StatusCode::BAD_REQUEST);
}

#[tokio::test]
async fn custom_field_values_are_validated() {
    let t = &TestApp::new(8);
    let (_, _, cookie, project) = t.workspace("fields").await;
    let task = t.task(&cookie, project, "Fields").await["id"].as_i64().unwrap();
    let mk = |body: Value| { let c = cookie.clone(); async move { t.call("POST", &format!("/api/projects/{project}/fields"), Some(&c), Some(body)).await } };
    let select = mk(json!({"name":"Size","kind":"select","options":[{"id":"s","label":"Small","color":"#00ff00"},{"id":"l","label":"Large"}]})).await;
    assert_eq!(select.status, StatusCode::OK, "{:?}", select.body);
    let select = select.body["id"].as_i64().unwrap();
    let number = mk(json!({"name":"Points","kind":"number"})).await.body["id"].as_i64().unwrap();
    let link = mk(json!({"name":"Link","kind":"url"})).await.body["id"].as_i64().unwrap();
    assert_eq!(mk(json!({"name":"Bad","kind":"formula"})).await.status, StatusCode::BAD_REQUEST);

    let patch = |fields: Value| { let c = cookie.clone(); async move { t.call("PATCH", &format!("/api/tasks/{task}"), Some(&c), Some(json!({"fields": fields}))).await } };
    assert_eq!(patch(json!({select.to_string(): "xl"})).await.status, StatusCode::BAD_REQUEST);
    assert_eq!(patch(json!({number.to_string(): "abc"})).await.status, StatusCode::BAD_REQUEST);
    assert_eq!(patch(json!({link.to_string(): "javascript:alert(1)"})).await.status, StatusCode::BAD_REQUEST);
    assert_eq!(patch(json!({"999999": 1})).await.status, StatusCode::NOT_FOUND);
    let ok = patch(json!({select.to_string(): "l", number.to_string(): 3, link.to_string(): "https://example.com"})).await;
    assert_eq!(ok.status, StatusCode::OK, "{:?}", ok.body);
    assert_eq!(ok.body["fields"][select.to_string()], "l");
    let cleared = patch(json!({number.to_string(): null})).await;
    assert!(cleared.body["fields"].get(number.to_string()).is_none());
    assert_eq!(cleared.body["fields"][select.to_string()], "l");
}

#[tokio::test]
async fn attachment_size_limit() {
    let t = &TestApp::new(9);
    let (_, _, cookie, project) = t.workspace("files").await;
    let task = t.task(&cookie, project, "Files").await["id"].as_i64().unwrap();
    let upload = |bytes: usize| {
        let boundary = "arnotesboundary";
        let mut body = format!("--{boundary}\r\nContent-Disposition: form-data; name=\"file\"; filename=\"a.txt\"\r\nContent-Type: text/plain\r\n\r\n").into_bytes();
        body.extend(std::iter::repeat_n(b'x', bytes));
        body.extend(format!("\r\n--{boundary}--\r\n").into_bytes());
        Request::builder().method("POST").uri(format!("/api/tasks/{task}/attachments")).header("host", "localhost:3001")
            .header("cookie", &cookie).header("content-type", format!("multipart/form-data; boundary={boundary}"))
            .body(Body::from(body)).unwrap()
    };
    let ok = t.send(&t.app, upload(10_000)).await;
    assert_eq!(ok.status, StatusCode::OK, "{:?}", ok.body);
    assert_eq!(ok.body[0]["size"].as_i64(), Some(10_000));
    let too_big = t.send(&t.app, upload(1024 * 1024 + 10)).await; // ARNOTES_MAX_UPLOAD_MB=1 in tests
    assert_eq!(too_big.status, StatusCode::PAYLOAD_TOO_LARGE, "{:?}", too_big.body);
    let list = t.call("GET", &format!("/api/tasks/{task}/attachments"), Some(&cookie), None).await;
    assert_eq!(list.body.as_array().unwrap().len(), 1, "the oversized file was not stored");
}

#[tokio::test]
async fn mentions_notify_the_inbox() {
    let t = &TestApp::new(10);
    let (group, _, admin_cookie, project) = t.workspace("inbox").await;
    let bob = t.member("Bob", "bob@inbox.example", None);
    t.join(group, bob, "Member");
    t.grant(project, bob, "editor");
    let carol = t.member("Carol", "carol@inbox.example", None); // no project access
    t.join(group, carol, "Member");
    let bob_cookie = t.session(bob, Some(group));
    let carol_cookie = t.session(carol, Some(group));
    let task = t.task(&admin_cookie, project, "Mention me").await["id"].as_i64().unwrap();
    let mention = |id: i64, label: &str| json!({"type":"mention","attrs":{"id":id.to_string(),"label":label}});
    let doc = json!({"type":"doc","content":[{"type":"paragraph","content":[{"type":"text","text":"ping "}, mention(bob, "Bob"), mention(carol, "Carol")]}]});
    let res = t.call("POST", &format!("/api/tasks/{task}/comments"), Some(&admin_cookie), Some(json!({"content": doc.to_string()}))).await;
    assert_eq!(res.status, StatusCode::OK, "{:?}", res.body);

    let inbox = t.call("GET", "/api/inbox", Some(&bob_cookie), None).await;
    assert_eq!(inbox.status, StatusCode::OK, "{:?}", inbox.body);
    let items = inbox.body["notifications"].as_array().unwrap();
    assert!(items.iter().any(|n| n["kind"] == "mentioned" && n["task_id"].as_i64() == Some(task)), "{items:?}");
    assert!(items.iter().all(|n| n["snippet"].as_str().unwrap_or_default().contains("@Bob")));
    assert_eq!(t.call("GET", "/api/inbox/count", Some(&bob_cookie), None).await.body["unread"].as_i64(), Some(1));
    // No project access → no notification; the actor never notifies themselves.
    assert_eq!(t.call("GET", "/api/inbox/count", Some(&carol_cookie), None).await.body["unread"].as_i64(), Some(0));
    assert_eq!(t.call("GET", "/api/inbox/count", Some(&admin_cookie), None).await.body["unread"].as_i64(), Some(0));
}

#[tokio::test]
async fn private_comments_never_reach_clients() {
    let t = &TestApp::new(13);
    let (group, _, admin_cookie, project) = t.workspace("private").await;
    let bob = t.member("Bob", "bob@private.example", None);
    t.join(group, bob, "Member");
    t.grant(project, bob, "editor");
    let cleo = t.member("Cleo", "cleo@private.example", None);
    t.join(group, cleo, "Client");
    t.grant(project, cleo, "viewer");
    let (bob_cookie, cleo_cookie) = (t.session(bob, Some(group)), t.session(cleo, Some(group)));
    let task = t.task(&admin_cookie, project, "Internal").await["id"].as_i64().unwrap();
    let mention = |id: i64, label: &str| json!({"type":"mention","attrs":{"id":id.to_string(),"label":label}});
    let doc = json!({"type":"doc","content":[{"type":"paragraph","content":[mention(bob, "Bob"), mention(cleo, "Cleo")]}]});
    let res = t.call("POST", &format!("/api/tasks/{task}/comments"), Some(&admin_cookie), Some(json!({"content": doc.to_string(), "private": true}))).await;
    assert_eq!(res.status, StatusCode::OK, "{:?}", res.body);
    let comment = res.body["id"].as_i64().unwrap();

    // The mentioned Client gets no notification and is not subscribed; the Member is notified.
    assert_eq!(t.call("GET", "/api/inbox/count", Some(&cleo_cookie), None).await.body["unread"].as_i64(), Some(0));
    let watchers = t.call("GET", &format!("/api/tasks/{task}/watchers"), Some(&admin_cookie), None).await.body["member_ids"].clone();
    assert!(!watchers.as_array().unwrap().contains(&json!(cleo)), "{watchers:?}");
    assert_eq!(t.call("GET", "/api/inbox/count", Some(&bob_cookie), None).await.body["unread"].as_i64(), Some(1));

    // A Client can't edit or delete it either.
    assert_eq!(t.call("PATCH", &format!("/api/comments/{comment}"), Some(&cleo_cookie), Some(json!({"content":"x"}))).await.status, StatusCode::NOT_FOUND);
    assert_eq!(t.call("DELETE", &format!("/api/comments/{comment}"), Some(&cleo_cookie), None).await.status, StatusCode::NOT_FOUND);

    // Demoted to Client: the notification about the private comment goes, and so does the comment.
    let res = t.call("PUT", &format!("/api/members/{bob}"), Some(&admin_cookie), Some(json!({"role":"Client"}))).await;
    assert_eq!(res.status, StatusCode::OK, "{:?}", res.body);
    assert_eq!(t.call("GET", "/api/inbox", Some(&bob_cookie), None).await.body["notifications"].as_array().unwrap().len(), 0);
    let comments = t.call("GET", &format!("/api/tasks/{task}/activity"), Some(&bob_cookie), None).await.body["comments"].clone();
    assert_eq!(comments.as_array().unwrap().len(), 0, "{comments:?}");
}

#[tokio::test]
async fn due_reminders_skip_the_day_i_set_the_date_and_follow_the_stages() {
    let t = &TestApp::new(241);
    let (group, admin, admin_cookie, project) = t.workspace("duesoon").await;
    let bob = t.member("Bob", "bob@duesoon.example", None);
    t.join(group, bob, "Member");
    t.grant(project, bob, "editor");
    let bob_cookie = t.session(bob, Some(group));
    let day = |offset: i64| -> String { t.exec(|db| db.query_row("SELECT date('now', ?1 || ' day')", [offset.to_string()], |r| r.get(0)).unwrap()) };
    let patch = |cookie: &str, task: i64, body: serde_json::Value| (cookie.to_string(), format!("/api/tasks/{task}"), body);
    let mut steps = Vec::new();
    // Someone else sets tomorrow → "tomorrow" reminder right away.
    let theirs = t.task(&admin_cookie, project, "Theirs").await["id"].as_i64().unwrap();
    steps.push(patch(&admin_cookie, theirs, json!({"assignee_id": bob, "due_date": day(1)})));
    // I set tomorrow myself → nothing today.
    let mine = t.task(&admin_cookie, project, "Mine").await["id"].as_i64().unwrap();
    steps.push(patch(&admin_cookie, mine, json!({"assignee_id": bob})));
    steps.push(patch(&bob_cookie, mine, json!({"due_date": day(1)})));
    // I set it myself yesterday, due today → "today".
    let yesterday = t.task(&admin_cookie, project, "Yesterday").await["id"].as_i64().unwrap();
    steps.push(patch(&admin_cookie, yesterday, json!({"assignee_id": bob})));
    steps.push(patch(&bob_cookie, yesterday, json!({"due_date": day(0)})));
    // Due two days ago, set by someone else → "overdue"; a month ago → too old, nothing.
    let late = t.task(&admin_cookie, project, "Late").await["id"].as_i64().unwrap();
    steps.push(patch(&admin_cookie, late, json!({"assignee_id": bob, "due_date": day(-2)})));
    let ancient = t.task(&admin_cookie, project, "Ancient").await["id"].as_i64().unwrap();
    steps.push(patch(&admin_cookie, ancient, json!({"assignee_id": bob, "due_date": day(-30)})));
    for (cookie, path, body) in steps {
        let res = t.call("PATCH", &path, Some(&cookie), Some(body)).await;
        assert_eq!(res.status, StatusCode::OK, "{:?}", res.body);
    }
    t.exec(|db| db.execute("UPDATE task_updates SET created_at=datetime('now','-1 day') WHERE task_id=? AND content LIKE 'set due date to %'", [yesterday]).unwrap());
    // Created by me with a date today and assigned to me → nothing today.
    let created = t.call("POST", "/api/tasks", Some(&admin_cookie), Some(json!({"project_id": project, "title": "Created", "assignee_id": admin, "due_date": day(0)}))).await;
    assert_eq!(created.status, StatusCode::OK, "{:?}", created.body);

    let reminders = |cookie: &str| {
        let cookie = cookie.to_string();
        async move {
            let body = t.call("GET", "/api/inbox", Some(&cookie), None).await.body;
            let mut out: Vec<(i64, String)> = body["notifications"].as_array().unwrap().iter().filter(|n| n["kind"] == "due_soon")
                .map(|n| (n["task_id"].as_i64().unwrap(), n["source"].as_str().unwrap().to_string())).collect();
            out.sort();
            out
        }
    };
    let expected = |v: &[(i64, &str)]| { let mut v: Vec<_> = v.iter().map(|(id, s)| (*id, s.to_string())).collect(); v.sort(); v };
    assert_eq!(reminders(&bob_cookie).await, expected(&[(theirs, "tomorrow"), (yesterday, "today"), (late, "overdue")]));
    assert!(reminders(&admin_cookie).await.is_empty());

    // The next day: my own date now reminds me, and "tomorrow" becomes "today" (replacing, not adding).
    t.exec(|db| db.execute("UPDATE task_updates SET created_at=datetime(created_at,'-1 day') WHERE task_id IN (?1,?2)", [mine, theirs]).unwrap());
    t.exec(|db| db.execute("UPDATE tasks SET due_date=date('now') WHERE id IN (?1,?2)", [mine, theirs]).unwrap());
    assert_eq!(reminders(&bob_cookie).await, expected(&[(mine, "today"), (theirs, "today"), (yesterday, "today"), (late, "overdue")]));
    assert_eq!(reminders(&bob_cookie).await.len(), 4, "no duplicates on the next read");
}

#[tokio::test]
async fn admin_backup_writes_a_snapshot() {
    let t = &TestApp::new(11);
    let first = t.member("Owner", "owner@backup.example", None); // lowest id = instance admin
    let other = t.member("Other", "other@backup.example", None);
    let res = t.call("POST", "/api/admin/backup", Some(&t.session(other, None)), None).await;
    assert_eq!(res.status, StatusCode::FORBIDDEN);
    let res = t.call("POST", "/api/admin/backup", Some(&t.session(first, None)), None).await;
    assert_eq!(res.status, StatusCode::OK, "{:?}", res.body);
    let file = res.body["file"].as_str().unwrap();
    assert!(file.starts_with("arnotes-") && file.ends_with(".db"), "{file}");
    let path = backup::backup_dir(t.state.db.path()).join(file);
    let copy = Connection::open(&path).unwrap();
    let n: i64 = copy.query_row("SELECT COUNT(*) FROM members", [], |r| r.get(0)).unwrap();
    assert_eq!(n, 2);
}

#[tokio::test]
async fn instance_admin_page_backups_and_restore() {
    let t = &TestApp::new(242);
    let first = t.member("Owner", "owner@system.example", None); // lowest id = instance admin
    let other = t.member("Other", "other@system.example", None);
    let (admin, user) = (t.session(first, None), t.session(other, None));
    let g = t.group("Acme");
    t.join(g, first, "Admin");
    t.join(g, other, "Member");

    // Only instance admins; /auth/me tells the app whether to show the Admin button.
    assert_eq!(t.call("GET", "/api/system/overview", Some(&user), None).await.status, StatusCode::FORBIDDEN);
    assert_eq!(t.call("GET", "/api/system/backups", Some(&user), None).await.status, StatusCode::FORBIDDEN);
    assert_eq!(t.call("GET", "/api/system/overview", None, None).await.status, StatusCode::UNAUTHORIZED);
    assert_eq!(t.call("GET", "/api/auth/me", Some(&admin), None).await.body["instance_admin"], true);
    assert!(t.call("GET", "/api/auth/me", Some(&user), None).await.body.get("instance_admin").is_none());

    let res = t.call("GET", "/api/system/overview", Some(&admin), None).await;
    assert_eq!(res.status, StatusCode::OK, "{:?}", res.body);
    assert_eq!((res.body["workspaces"][0]["name"].as_str(), res.body["workspaces"][0]["members"].as_i64()), (Some("Acme"), Some(2)));
    assert_eq!(res.body["users"].as_array().unwrap().len(), 2);
    assert_eq!((res.body["users"][0]["admin"].as_bool(), res.body["users"][1]["workspaces"][0]["role"].as_str()), (Some(true), Some("Member")));

    // Back up now, list, download.
    let res = t.call("POST", "/api/system/backups", Some(&admin), None).await;
    assert_eq!(res.status, StatusCode::OK, "{:?}", res.body);
    let file = res.body["file"].as_str().unwrap().to_string();
    let list = t.call("GET", "/api/system/backups", Some(&admin), None).await;
    assert_eq!(list.body[0]["file"], file.as_str());
    let dl = t.call("GET", &format!("/api/system/backups/{file}"), Some(&admin), None).await;
    assert_eq!(dl.status, StatusCode::OK);
    assert!(dl.headers.get("content-disposition").unwrap().to_str().unwrap().contains(&file));
    assert!(dl.body.as_str().unwrap().starts_with("SQLite format 3"));
    assert_eq!(t.call("GET", "/api/system/backups/..%2Farnotes.db", Some(&admin), None).await.status, StatusCode::NOT_FOUND);
    assert_eq!(t.call("GET", "/api/system/backups/arnotes.db", Some(&admin), None).await.status, StatusCode::NOT_FOUND);

    // Uploads must be healthy Arnotes databases.
    let upload = |bytes: Vec<u8>| {
        let boundary = "arnotesboundary";
        let mut body = format!("--{boundary}\r\nContent-Disposition: form-data; name=\"file\"; filename=\"x.db\"\r\nContent-Type: application/octet-stream\r\n\r\n").into_bytes();
        body.extend(bytes);
        body.extend(format!("\r\n--{boundary}--\r\n").into_bytes());
        Request::builder().method("POST").uri("/api/system/restore").header("host", "localhost:3001").header("cookie", &admin)
            .header("content-type", format!("multipart/form-data; boundary={boundary}")).body(Body::from(body)).unwrap()
    };
    let res = t.send(&t.app, upload(b"not a database at all, sorry".to_vec())).await;
    assert_eq!(res.status, StatusCode::BAD_REQUEST, "{:?}", res.body);
    let snapshot = std::fs::read(backup::backup_dir(t.state.db.path()).join(&file)).unwrap();
    let res = t.send(&t.app, upload(snapshot)).await;
    assert_eq!((res.status, res.body["restarting"].as_bool()), (StatusCode::OK, Some(true)), "a real backup is accepted: {:?}", res.body);

    // Restore the snapshot: parked, applied on the next start; the data from after the backup is gone
    // but kept in a pre-restore copy.
    t.member("Later", "later@system.example", None);
    let res = t.call("POST", &format!("/api/system/backups/{file}/restore"), Some(&user), None).await;
    assert_eq!(res.status, StatusCode::FORBIDDEN);
    let res = t.call("POST", &format!("/api/system/backups/{file}/restore"), Some(&admin), None).await;
    assert_eq!((res.status, res.body["restarting"].as_bool()), (StatusCode::OK, Some(true)), "{:?}", res.body);
    let restarted = t.restart();
    let res = t.send(&restarted, Request::builder().uri("/api/system/overview").header("host", "localhost:3001").header("cookie", &admin).body(Body::empty()).unwrap()).await;
    assert_eq!(res.status, StatusCode::OK, "{:?}", res.body);
    assert_eq!(res.body["users"].as_array().unwrap().len(), 2, "back to the snapshot");
    let list = t.send(&restarted, Request::builder().uri("/api/system/backups").header("host", "localhost:3001").header("cookie", &admin).body(Body::empty()).unwrap()).await;
    let pre: Vec<&Value> = list.body.as_array().unwrap().iter().filter(|b| b["pre_restore"] == true).collect();
    assert_eq!(pre.len(), 1, "{:?}", list.body);
    let copy = Connection::open(backup::backup_dir(t.state.db.path()).join(pre[0]["file"].as_str().unwrap())).unwrap();
    assert_eq!(copy.query_row("SELECT COUNT(*) FROM members", [], |r| r.get::<_, i64>(0)).unwrap(), 3, "the replaced data is kept");

    // Logs: instance admins only; filters are validated.
    assert_eq!(t.call("GET", "/api/system/logs", Some(&user), None).await.status, StatusCode::FORBIDDEN);
    let res = t.call("GET", "/api/system/logs?level=error&q=nothing-matches-this&limit=5", Some(&admin), None).await;
    assert_eq!(res.status, StatusCode::OK, "{:?}", res.body);
    assert!(res.body["lines"].as_array().unwrap().is_empty() && res.body["errors"].is_u64());
}

#[tokio::test]
async fn readers_cannot_write() {
    let t = &TestApp::new(12);
    let err = t.state.read(|db| Ok(db.execute("INSERT INTO groups(name) VALUES('x')", [])?)).await;
    assert!(err.is_err(), "reader connections are query_only");
    let n = t.state.write_tx(|db| {
        db.execute("INSERT INTO groups(name) VALUES('a')", [])?;
        Err::<(), _>(bad_request("rollback"))
    }).await;
    assert!(n.is_err());
    let count = t.state.read(|db| Ok(db.query_row("SELECT COUNT(*) FROM groups WHERE name='a'", [], |r| r.get::<_, i64>(0))?)).await.unwrap();
    assert_eq!(count, 0, "write_tx rolls back on Err");
}

// ---------- ARNOTES_DEMO ----------
// `open_state_with` takes the demo flag directly (instead of reading the process-wide
// `ARNOTES_DEMO` env var) so these can run concurrently with every other test.

#[tokio::test]
async fn demo_login_works_only_in_demo_mode() {
    let _uploads = UPLOADS.write().await;
    init_env();
    let login = |ip: u8, app: &Router, email: &str, password: &str| {
        let mut req = Request::builder().method("POST").uri("/api/auth/login").header("host", "localhost:3001")
            .header("content-type", "application/json")
            .body(Body::from(json!({"email": email, "password": password}).to_string())).unwrap();
        req.extensions_mut().insert(ConnectInfo(SocketAddr::from(([10, 9, 0, ip], 40000))));
        app.clone().oneshot(req)
    };

    // Demo mode: /auth/config advertises it, and both seeded accounts sign in with the fixed
    // demo password.
    let demo_dir = tempfile::tempdir().unwrap();
    let demo_state = open_state_with(demo_dir.path().join("arnotes.db").to_str().unwrap(), true).unwrap();
    let demo_app = build_app(demo_state.clone());
    let mut cfg_req = Request::builder().uri("/api/auth/config").header("host", "localhost:3001").body(Body::empty()).unwrap();
    cfg_req.extensions_mut().insert(ConnectInfo(SocketAddr::from(([10, 9, 0, 1], 40000))));
    let cfg = demo_app.clone().oneshot(cfg_req).await.unwrap();
    let cfg_body: Value = serde_json::from_slice(&cfg.into_body().collect().await.unwrap().to_bytes()).unwrap();
    assert_eq!(cfg_body["demo"], true);
    let res = login(2, &demo_app, "olivia@arnotes.team", "arnotes-demo").await.unwrap();
    assert_eq!(res.status(), StatusCode::OK, "team member demo login");
    let res = login(3, &demo_app, "client@arnotes.team", "arnotes-demo").await.unwrap();
    assert_eq!(res.status(), StatusCode::OK, "client demo login");

    // Production (no ARNOTES_DEMO): nothing was seeded, so the same credentials don't exist.
    let prod = &TestApp::new(94);
    let cfg = prod.call("GET", "/api/auth/config", None, None).await;
    assert_eq!(cfg.body["demo"], false);
    let res = login(4, &prod.app, "olivia@arnotes.team", "arnotes-demo").await.unwrap();
    assert_eq!(res.status(), StatusCode::UNAUTHORIZED, "no demo account outside demo mode");
}

#[tokio::test]
async fn production_start_never_seeds_demo_data() {
    let t = &TestApp::new(95);
    let members: i64 = t.exec(|db| db.query_row("SELECT COUNT(*) FROM members", [], |r| r.get(0))).unwrap();
    let projects: i64 = t.exec(|db| db.query_row("SELECT COUNT(*) FROM projects", [], |r| r.get(0))).unwrap();
    assert_eq!((members, projects), (0, 0), "a production start must never seed demo data");
}

#[tokio::test]
async fn demo_start_wipes_pre_existing_data() {
    let _uploads = UPLOADS.write().await;
    init_env();
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("arnotes.db");
    let path = path.to_str().unwrap();

    // A real (non-demo) instance with real data...
    {
        let state = open_state_with(path, false).unwrap();
        state.db.writer().execute(
            "INSERT INTO members(name,email,color,role,password_hash) VALUES('Real User','real@example.com','#123456','Admin','x')",
            [],
        ).unwrap();
        let count: i64 = state.db.writer().query_row("SELECT COUNT(*) FROM members", [], |r| r.get(0)).unwrap();
        assert_eq!(count, 1);
        // Dropped at the end of this block, closing every connection so the file can be replaced.
    }

    // ...started again with ARNOTES_DEMO on wipes it completely and reseeds the demo workspace fresh.
    let state = open_state_with(path, true).unwrap();
    let app = build_app(state.clone());
    let real: i64 = state.db.writer().query_row("SELECT COUNT(*) FROM members WHERE email='real@example.com'", [], |r| r.get(0)).unwrap();
    assert_eq!(real, 0, "pre-existing data must be wiped when demo mode starts");
    let olivia: i64 = state.db.writer().query_row("SELECT COUNT(*) FROM members WHERE email='olivia@arnotes.team'", [], |r| r.get(0)).unwrap();
    assert_eq!(olivia, 1, "demo workspace must be reseeded fresh");

    let mut req = Request::builder().method("POST").uri("/api/auth/login").header("host", "localhost:3001")
        .header("content-type", "application/json")
        .body(Body::from(json!({"email":"olivia@arnotes.team","password":"arnotes-demo"}).to_string())).unwrap();
    req.extensions_mut().insert(ConnectInfo(SocketAddr::from(([10, 9, 0, 5], 40000))));
    let res = app.oneshot(req).await.unwrap();
    assert_eq!(res.status(), StatusCode::OK, "seeded demo account can sign in after the wipe+reseed");
}

// ---------- Notes (notes.rs) + AI (ai.rs) ----------

fn multipart_req(uri: &str, cookie: &str, filename: &str, bytes: &[u8]) -> Request<Body> {
    let boundary = "arnotesboundary";
    let mut body = format!("--{boundary}\r\nContent-Disposition: form-data; name=\"file\"; filename=\"{filename}\"\r\nContent-Type: application/octet-stream\r\n\r\n").into_bytes();
    body.extend_from_slice(bytes);
    body.extend(format!("\r\n--{boundary}--\r\n").into_bytes());
    Request::builder().method("POST").uri(uri).header("host", "localhost:3001").header("cookie", cookie)
        .header("content-type", format!("multipart/form-data; boundary={boundary}")).body(Body::from(body)).unwrap()
}

fn ids(res: &Res) -> Vec<i64> {
    let mut v: Vec<i64> = res.body.as_array().unwrap_or_else(|| panic!("{:?}", res.body)).iter().map(|n| n["id"].as_i64().unwrap()).collect();
    v.sort();
    v
}

/// Drains every event published so far.
fn drain_events(rx: &mut tokio::sync::broadcast::Receiver<realtime::Event>) -> Vec<(realtime::Event, Value)> {
    let mut out = Vec::new();
    while let Ok(e) = rx.try_recv() {
        if let realtime::Payload::Json(text) = &e.payload { let v: Value = serde_json::from_str(text).unwrap(); out.push((e.clone(), v)); }
    }
    out
}

#[tokio::test]
async fn notes_visibility_and_edit_matrix() {
    let t = &TestApp::new(20);
    let (group, admin, admin_cookie, project) = t.workspace("notes").await;
    let mk = |name: &str, role: &str| { let id = t.member(name, &format!("{name}@notes.example"), None); t.join(group, id, role); (id, t.session(id, Some(group))) };
    let (author, author_cookie) = mk("author", "Member");
    let (_, other_cookie) = mk("other", "Member");
    let (viewer, viewer_cookie) = mk("viewer", "Member");
    let (client, client_cookie) = mk("client", "Client");
    t.grant(project, author, "editor");
    t.grant(project, viewer, "viewer");
    t.grant(project, client, "viewer");
    let (_, _, outsider_cookie, _) = t.workspace("elsewhere").await;

    let mut rx = t.state.events.subscribe();
    let create = |body: Value| { let c = author_cookie.clone(); async move { t.call("POST", "/api/notes", Some(&c), Some(body)).await } };
    let private = create(json!({"title":"Mine"})).await;
    assert_eq!(private.status, StatusCode::OK, "{:?}", private.body);
    assert_eq!((private.body["visibility"].as_str(), private.body["can_edit"].as_bool()), (Some("private"), Some(true)));
    let workspace = create(json!({"title":"Team","visibility":"workspace"})).await.body["id"].as_i64().unwrap();
    let project_note = create(json!({"title":"Spec","visibility":"project","project_id":project})).await.body["id"].as_i64().unwrap();
    let private = private.body["id"].as_i64().unwrap();

    // Realtime audience: private → author only, workspace → employees, project → project ACL; never Clients.
    let events = drain_events(&mut rx);
    let audience = |id: i64| events.iter().find(|(_, v)| v["type"] == "note" && v["note"]["id"].as_i64() == Some(id)).map(|(e, _)| (e.target_member_id, e.employees_only, e.project_id)).unwrap();
    assert_eq!(audience(private), (Some(author), true, None));
    assert_eq!(audience(workspace), (None, true, None));
    assert_eq!(audience(project_note), (None, true, Some(project)));

    let list = |c: String| async move { ids(&t.call("GET", "/api/notes", Some(&c), None).await) };
    assert_eq!(list(author_cookie.clone()).await, vec![private, workspace, project_note]);
    assert_eq!(list(other_cookie.clone()).await, vec![workspace], "no project access, never someone else's private note");
    assert_eq!(list(viewer_cookie.clone()).await, vec![workspace, project_note]);
    assert_eq!(t.call("GET", "/api/notes", Some(&client_cookie), None).await.status, StatusCode::FORBIDDEN, "Clients never get notes, not even project notes");
    assert_eq!(list(admin_cookie.clone()).await, vec![workspace, project_note], "Admins see every non-private note");
    assert!(list(outsider_cookie.clone()).await.is_empty());

    let get = |c: String, id: i64| async move { t.call("GET", &format!("/api/notes/{id}"), Some(&c), None).await };
    assert_eq!(get(other_cookie.clone(), private).await.status, StatusCode::NOT_FOUND);
    assert_eq!(get(outsider_cookie.clone(), workspace).await.status, StatusCode::NOT_FOUND);
    assert_eq!(get(client_cookie.clone(), workspace).await.status, StatusCode::FORBIDDEN);
    assert_eq!(get(other_cookie.clone(), workspace).await.body["can_edit"], true);
    assert_eq!(get(viewer_cookie.clone(), project_note).await.body["can_edit"], false);
    assert_eq!(get(client_cookie.clone(), project_note).await.status, StatusCode::FORBIDDEN);
    assert_eq!(get(admin_cookie.clone(), project_note).await.body["can_edit"], true);

    let patch = |c: String, id: i64, body: Value| async move { t.call("PATCH", &format!("/api/notes/{id}"), Some(&c), Some(body)).await.status };
    assert_eq!(patch(other_cookie.clone(), workspace, json!({"content":"edited by a teammate"})).await, StatusCode::OK);
    assert_eq!(patch(viewer_cookie.clone(), project_note, json!({"title":"x"})).await, StatusCode::FORBIDDEN, "project viewers are read-only");
    assert_eq!(patch(client_cookie.clone(), project_note, json!({"title":"x"})).await, StatusCode::FORBIDDEN);
    assert_eq!(patch(other_cookie.clone(), private, json!({"title":"x"})).await, StatusCode::NOT_FOUND);
    assert_eq!(patch(admin_cookie.clone(), project_note, json!({"pinned":true})).await, StatusCode::OK);
    // Visibility: only the author — an Admin who sees a shared note can't unshare it (they'd lose it too); targets are validated.
    assert_eq!(patch(other_cookie.clone(), workspace, json!({"visibility":"private"})).await, StatusCode::FORBIDDEN);
    assert_eq!(patch(admin_cookie.clone(), project_note, json!({"visibility":"private"})).await, StatusCode::FORBIDDEN);
    assert_eq!(patch(admin_cookie.clone(), workspace, json!({"project_id":project})).await, StatusCode::FORBIDDEN);
    assert_eq!(patch(author_cookie.clone(), private, json!({"visibility":"project"})).await, StatusCode::BAD_REQUEST, "project notes need a project");
    let _ = drain_events(&mut rx);
    assert_eq!(patch(author_cookie.clone(), workspace, json!({"project_id":project})).await, StatusCode::OK, "project_id implies project visibility");
    let events = drain_events(&mut rx);
    assert!(events.iter().any(|(e, v)| v["deleted"] == true && v["id"].as_i64() == Some(workspace) && e.employees_only), "old audience is told the note left");
    assert!(events.iter().any(|(e, v)| v["note"]["id"].as_i64() == Some(workspace) && e.project_id == Some(project)));
    assert_eq!(list(other_cookie.clone()).await, Vec::<i64>::new());
    assert_eq!(patch(author_cookie.clone(), workspace, json!({"visibility":"workspace"})).await, StatusCode::OK);
    assert_eq!(get(author_cookie.clone(), workspace).await.body["project_id"], Value::Null);

    // Clients never use notes.
    assert_eq!(t.call("POST", "/api/notes", Some(&client_cookie), Some(json!({"visibility":"workspace"}))).await.status, StatusCode::FORBIDDEN);
    assert_eq!(t.call("POST", "/api/notes", Some(&client_cookie), Some(json!({"visibility":"project","project_id":project}))).await.status, StatusCode::FORBIDDEN);
    assert_eq!(t.call("POST", "/api/notes", Some(&client_cookie), Some(json!({"title":"client scratch"}))).await.status, StatusCode::FORBIDDEN);
    for path in ["/api/notes/tags", "/api/notes/trash", "/api/notes/search?q=spec"] {
        assert_eq!(t.call("GET", path, Some(&client_cookie), None).await.status, StatusCode::FORBIDDEN, "{path}");
    }
    // Viewers cannot file notes under a project they can't edit.
    assert_eq!(t.call("POST", "/api/notes", Some(&viewer_cookie), Some(json!({"visibility":"project","project_id":project}))).await.status, StatusCode::FORBIDDEN);

    // Delete: author, or an Admin for non-private notes; never someone else's private note.
    let del = |c: String, id: i64| async move { t.call("DELETE", &format!("/api/notes/{id}"), Some(&c), None).await.status };
    assert_eq!(del(other_cookie.clone(), workspace).await, StatusCode::FORBIDDEN);
    assert_eq!(del(admin_cookie.clone(), private).await, StatusCode::NOT_FOUND);
    assert_eq!(del(admin_cookie.clone(), workspace).await, StatusCode::NO_CONTENT);
    let _ = admin;

    // Deleting a project keeps its notes as private notes of their author.
    assert_eq!(t.call("DELETE", &format!("/api/projects/{project}"), Some(&admin_cookie), None).await.status, StatusCode::NO_CONTENT);
    let kept = get(author_cookie.clone(), project_note).await;
    assert_eq!((kept.body["visibility"].as_str(), kept.body["project_id"].as_i64()), (Some("private"), None));
    assert_eq!(get(viewer_cookie.clone(), project_note).await.status, StatusCode::NOT_FOUND);
}

#[tokio::test]
async fn notes_tags_search_and_trash() {
    let t = &TestApp::new(21);
    let (group, _, cookie, _) = t.workspace("kb").await;
    let bob = t.member("Bob", "bob@kb.example", None);
    t.join(group, bob, "Member");
    let bob_cookie = t.session(bob, Some(group));
    let text = |s: &str| json!({"type":"text","text":s});
    let doc = json!({"type":"doc","content":[
        {"type":"paragraph","content":[text("Roadmap for #Design and #café, see #work/client/ "), {"type":"text","text":"#notatag","marks":[{"type":"code"}]}]},
        {"type":"codeBlock","content":[text("#fenced")]},
        {"type":"paragraph","content":[text("mail a#b http://x.io/#frag #日本語 #Design")]},
    ]});
    let res = t.call("POST", "/api/notes", Some(&cookie), Some(json!({"title":"Q3 #planning","content":doc.to_string(),"visibility":"workspace"}))).await;
    assert_eq!(res.status, StatusCode::OK, "{:?}", res.body);
    assert_eq!(res.body["tags"], json!(["planning","design","café","work/client","日本語"]));
    assert!(res.body["excerpt"].as_str().unwrap().starts_with("Roadmap for #Design"));
    let id = res.body["id"].as_i64().unwrap();
    // Tags are recomputed on every write (title only here).
    let res = t.call("PATCH", &format!("/api/notes/{id}"), Some(&cookie), Some(json!({"title":"Q3 #Roadmap"}))).await;
    assert_eq!(res.body["tags"][0], "roadmap");
    assert!(!res.body["tags"].as_array().unwrap().contains(&json!("planning")));
    t.call("POST", "/api/notes", Some(&cookie), Some(json!({"title":"Other","content":"legacy plain text with #design","visibility":"workspace"}))).await;
    t.call("POST", "/api/notes", Some(&cookie), Some(json!({"title":"Secret","content":"roadmapping #hidden"}))).await; // private

    let tags = t.call("GET", "/api/notes/tags", Some(&bob_cookie), None).await;
    assert_eq!(tags.body[0], json!({"tag":"design","count":2}), "{:?}", tags.body);
    assert!(!tags.body.as_array().unwrap().iter().any(|x| x["tag"] == "hidden"), "tags of invisible notes are not counted");

    let search = |c: String, q: &str| { let q = q.to_string(); async move { t.call("GET", &format!("/api/notes/search?q={q}"), Some(&c), None).await } };
    let hits = search(bob_cookie.clone(), "roadm").await;
    assert_eq!(hits.status, StatusCode::OK, "{:?}", hits.body);
    assert_eq!(ids(&hits), vec![id], "prefix match; the private note is not visible to Bob");
    assert!(hits.body[0]["snippet"].as_str().unwrap().contains('\u{1}'), "{:?}", hits.body);
    assert_eq!(ids(&search(cookie.clone(), "roadm").await).len(), 2, "the author finds their private note too");
    assert_eq!(ids(&search(bob_cookie.clone(), "cafe%20design").await), vec![id], "diacritics folded, all words required");
    assert!(ids(&search(bob_cookie.clone(), "%22%22").await).is_empty());

    // Soft delete → hidden everywhere, in the trash; restore; purge.
    assert_eq!(t.call("DELETE", &format!("/api/notes/{id}"), Some(&cookie), None).await.status, StatusCode::NO_CONTENT);
    assert!(!ids(&t.call("GET", "/api/notes", Some(&cookie), None).await).contains(&id));
    assert!(ids(&search(bob_cookie.clone(), "roadm").await).is_empty());
    assert_eq!(t.call("GET", &format!("/api/notes/{id}"), Some(&cookie), None).await.status, StatusCode::NOT_FOUND);
    let trash = t.call("GET", "/api/notes/trash", Some(&cookie), None).await;
    assert_eq!(ids(&trash), vec![id]);
    assert!(trash.body[0]["deleted_at"].is_string());
    assert!(ids(&t.call("GET", "/api/notes/trash", Some(&bob_cookie), None).await).is_empty(), "members only see their own trash");
    assert_eq!(t.call("POST", &format!("/api/notes/{id}/restore"), Some(&bob_cookie), None).await.status, StatusCode::NOT_FOUND);
    let restored = t.call("POST", &format!("/api/notes/{id}/restore"), Some(&cookie), None).await;
    assert_eq!(restored.status, StatusCode::OK, "{:?}", restored.body);
    assert_eq!(ids(&search(bob_cookie.clone(), "roadm").await), vec![id]);
    assert_eq!(t.call("DELETE", &format!("/api/notes/{id}/permanent"), Some(&cookie), None).await.status, StatusCode::BAD_REQUEST, "trash first");
    t.call("DELETE", &format!("/api/notes/{id}"), Some(&cookie), None).await;
    assert_eq!(t.call("DELETE", &format!("/api/notes/{id}/permanent"), Some(&cookie), None).await.status, StatusCode::NO_CONTENT);
    assert!(ids(&t.call("GET", "/api/notes/trash", Some(&cookie), None).await).is_empty());
    let fts: i64 = t.exec(|db| db.query_row("SELECT COUNT(*) FROM notes_fts WHERE rowid=?", [id], |r| r.get(0))).unwrap();
    assert_eq!(fts, 0, "the search index follows permanent deletes");
    // Old trash is purged by the background job.
    let old = t.call("POST", "/api/notes", Some(&cookie), Some(json!({"title":"Old"}))).await.body["id"].as_i64().unwrap();
    t.exec(|db| db.execute("UPDATE notes SET deleted_at=datetime('now','-31 days') WHERE id=?", [old])).unwrap();
    assert_eq!(t.exec(|db| notes::purge_expired(db, 30)).unwrap(), 1);
}

#[tokio::test]
async fn note_attachments_upload_download_and_cleanup() {
    let _uploads = UPLOADS.read().await;
    let t = &TestApp::new(22);
    let (group, _, admin_cookie, project) = t.workspace("noteatt").await;
    let mk = |name: &str, role: &str| { let id = t.member(name, &format!("{name}@noteatt.example"), None); t.join(group, id, role); (id, t.session(id, Some(group))) };
    let (_, other_cookie) = mk("other", "Member");
    let (viewer, viewer_cookie) = mk("viewer", "Member");
    t.grant(project, viewer, "viewer");
    let private = t.call("POST", "/api/notes", Some(&admin_cookie), Some(json!({"title":"Private"}))).await.body["id"].as_i64().unwrap();
    let shared = t.call("POST", "/api/notes", Some(&admin_cookie), Some(json!({"visibility":"project","project_id":project}))).await.body["id"].as_i64().unwrap();

    let png = b"\x89PNG\r\n\x1a\n0000000000000000";
    let up = t.send(&t.app, multipart_req(&format!("/api/notes/{private}/attachments"), &admin_cookie, "shot.png", png)).await;
    assert_eq!(up.status, StatusCode::OK, "{:?}", up.body);
    assert_eq!((up.body["name"].as_str(), up.body["mime"].as_str(), up.body["size"].as_i64()), (Some("shot.png"), Some("image/png"), Some(png.len() as i64)));
    let url = up.body["url"].as_str().unwrap().to_string();
    assert!(url.starts_with("/api/note-attachments/"));
    let html = t.send(&t.app, multipart_req(&format!("/api/notes/{shared}/attachments"), &admin_cookie, "x.html", b"<script>alert(1)</script>")).await;
    let html_url = html.body["url"].as_str().unwrap().to_string();

    let get = |c: String, u: String| async move { t.call("GET", &u, Some(&c), None).await };
    let ok = get(admin_cookie.clone(), url.clone()).await;
    assert_eq!(ok.status, StatusCode::OK);
    assert_eq!(ok.headers["content-type"], "image/png");
    assert!(ok.headers["content-disposition"].to_str().unwrap().starts_with("inline"));
    assert_eq!(ok.headers["x-content-type-options"], "nosniff");
    assert!(ok.headers["content-security-policy"].to_str().unwrap().starts_with("sandbox"));
    assert_eq!(get(other_cookie.clone(), url.clone()).await.status, StatusCode::NOT_FOUND, "private note → 404 for others");
    let script = get(viewer_cookie.clone(), html_url.clone()).await;
    assert_eq!(script.status, StatusCode::OK, "project viewers can read attachments");
    assert_eq!(script.headers["content-type"], "application/octet-stream");
    assert!(script.headers["content-disposition"].to_str().unwrap().starts_with("attachment"));
    // Uploading needs edit rights.
    let denied = t.send(&t.app, multipart_req(&format!("/api/notes/{shared}/attachments"), &viewer_cookie, "a.txt", b"hi")).await;
    assert_eq!(denied.status, StatusCode::FORBIDDEN);
    let denied = t.send(&t.app, multipart_req(&format!("/api/notes/{private}/attachments"), &other_cookie, "a.txt", b"hi")).await;
    assert_eq!(denied.status, StatusCode::NOT_FOUND);
    let too_big = t.send(&t.app, multipart_req(&format!("/api/notes/{private}/attachments"), &admin_cookie, "big.bin", &vec![0u8; 1024 * 1024 + 10])).await;
    assert_eq!(too_big.status, StatusCode::PAYLOAD_TOO_LARGE);

    // Permanent delete removes the files from disk.
    let key: String = t.exec(|db| db.query_row("SELECT storage_key FROM note_attachments WHERE note_id=?", [private], |r| r.get(0))).unwrap();
    let path = attachments::config().dir.join(&key);
    assert!(path.exists());
    t.call("DELETE", &format!("/api/notes/{private}"), Some(&admin_cookie), None).await;
    assert_eq!(get(admin_cookie.clone(), url.clone()).await.status, StatusCode::OK, "still viewable from the trash by its author");
    assert_eq!(t.call("DELETE", &format!("/api/notes/{private}/permanent"), Some(&admin_cookie), None).await.status, StatusCode::NO_CONTENT);
    assert!(!path.exists(), "file deleted with the note");
    assert_eq!(get(admin_cookie.clone(), url).await.status, StatusCode::NOT_FOUND);
    let queued: i64 = t.exec(|db| db.query_row("SELECT COUNT(*) FROM attachment_trash WHERE storage_key=?", [&key], |r| r.get(0))).unwrap();
    assert_eq!(queued, 0, "nothing left in the file trash queue");
}

#[tokio::test]
async fn ai_is_disabled_without_config_and_employees_only() {
    let t = &TestApp::new(23);
    let (group, _, cookie, _) = t.workspace("ai").await;
    let client = t.member("Client", "client@ai.example", None);
    t.join(group, client, "Client");
    let client_cookie = t.session(client, Some(group));
    assert_eq!(t.call("GET", "/api/ai/config", None, None).await.status, StatusCode::UNAUTHORIZED);
    let cfg = t.call("GET", "/api/ai/config", Some(&cookie), None).await;
    assert_eq!(cfg.body, json!({"enabled": false, "model": null}));
    let body = json!({"action":"improve","text":"hello"});
    let res = t.call("POST", "/api/ai/stream", Some(&cookie), Some(body.clone())).await;
    assert_eq!(res.status, StatusCode::SERVICE_UNAVAILABLE);
    assert!(res.body["error"].is_string());
    assert_eq!(t.call("POST", "/api/ai/json", Some(&cookie), Some(json!({"action":"title","context":"x"}))).await.status, StatusCode::SERVICE_UNAVAILABLE);
    assert_eq!(t.call("POST", "/api/ai/stream", Some(&client_cookie), Some(body)).await.status, StatusCode::FORBIDDEN);
    assert_eq!(t.call("POST", "/api/ai/json", Some(&client_cookie), Some(json!({"action":"title","context":"x"}))).await.status, StatusCode::FORBIDDEN);
}

#[tokio::test]
async fn ai_proxies_an_openai_compatible_upstream() {
    use std::sync::{Arc, Mutex};
    let t = &TestApp::new(24);
    let (group, admin, cookie, _) = t.workspace("aiup").await;
    let seen: Arc<Mutex<Vec<(String, Value)>>> = Arc::default();
    let log = seen.clone();
    // Fake provider: SSE for streams (with a comment, a role-only chunk and CRLFs), JSON otherwise.
    let upstream = Router::new().route("/v1/chat/completions", post(move |headers: HeaderMap, Json(body): Json<Value>| {
        let log = log.clone();
        async move {
            let auth = headers.get("authorization").and_then(|v| v.to_str().ok()).unwrap_or_default().to_string();
            log.lock().unwrap().push((auth, body.clone()));
            if body["stream"] == true {
                let sse = ": OPENROUTER PROCESSING\n\n\
                    data: {\"choices\":[{\"delta\":{\"role\":\"assistant\"}}]}\r\n\r\n\
                    data: {\"choices\":[{\"delta\":{\"content\":\"## Hello\"}}]}\n\n\
                    data: {\"choices\":[{\"delta\":{\"content\":\" wörld\"}}]}\n\ndata: [DONE]\n\n";
                ([(header::CONTENT_TYPE, "text/event-stream")], sse.to_string()).into_response()
            } else {
                let content = "```json\n{\"tags\":[\"Design\",\"#UX\",\"not ok!\"]}\n```";
                Json(json!({"choices":[{"message":{"content":content}}]})).into_response()
            }
        }
    }));
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    tokio::spawn(async move { axum::serve(listener, upstream).await.unwrap() });
    let mut state = t.state.clone();
    state.ai = ai::AiConfig::for_tests(&format!("http://{addr}/v1/"));
    t.exec(|db| db.execute("INSERT INTO group_ai_settings(group_id, api_key, model) VALUES(?, 'sk-test', 'test/model')", [group]).unwrap());
    let app = build_app(state);
    let call = |uri: &str, body: Value| Request::builder().method("POST").uri(uri).header("host", "localhost:3001").header("cookie", &cookie)
        .header("content-type", "application/json").body(Body::from(body.to_string())).unwrap();

    let cfg = t.send(&app, Request::builder().uri("/api/ai/config").header("cookie", &cookie).body(Body::empty()).unwrap()).await;
    assert_eq!(cfg.body, json!({"enabled": true, "model": "test/model"}));
    let res = t.send(&app, call("/api/ai/stream", json!({"action":"summarize","context":"Long note","language":"English"}))).await;
    assert_eq!(res.status, StatusCode::OK, "{:?}", res.body);
    assert_eq!(res.headers["content-type"], "text/plain; charset=utf-8");
    assert_eq!(res.body, Value::String("## Hello wörld".into()), "only content deltas are forwarded");
    {
        let seen = seen.lock().unwrap();
        let (auth, body) = &seen[0];
        assert_eq!(auth, "Bearer sk-test");
        assert_eq!(body["model"], "test/model");
        assert_eq!(body["messages"][0]["role"], "system");
        assert!(body["messages"][1]["content"].as_str().unwrap().contains("<text>\nLong note\n</text>"));
    }
    let res = t.send(&app, call("/api/ai/stream", json!({"action":"improve"}))).await;
    assert_eq!(res.status, StatusCode::BAD_REQUEST, "rewrite actions need text");
    let res = t.send(&app, call("/api/ai/json", json!({"action":"suggest-tags","context":"A note about design"}))).await;
    assert_eq!(res.status, StatusCode::OK, "{:?}", res.body);
    assert_eq!(res.body, json!({"tags":["design","ux"]}), "validated + sanitized");
    assert_eq!(t.send(&app, call("/api/ai/json", json!({"action":"nope","context":"x"}))).await.status, StatusCode::BAD_REQUEST);

    // Per-member rate limit (30 burst): exhaust the bucket directly, the next request is refused.
    while security::limiter().hit(&format!("ai:{admin}"), 30.0, 0.5).is_ok() {}
    assert_eq!(t.send(&app, call("/api/ai/stream", json!({"action":"improve","text":"x"}))).await.status, StatusCode::TOO_MANY_REQUESTS);
    let _ = group;
}

// --- Backend hardening: write rate limit, password limit, project archive ---------------------

#[tokio::test]
async fn writes_are_rate_limited_per_member() {
    let t = &TestApp::new(200);
    let (group, _, cookie, project) = t.workspace("wlimit").await;
    let task = t.task(&cookie, project, "Task").await["id"].as_i64().unwrap();
    let other = t.member("other", "other@wlimit.example", None);
    t.join(group, other, "Admin");
    let other_cookie = t.session(other, Some(group));

    let mut ok = 0;
    let mut limited = None;
    for i in 0..300 {
        let res = t.call("PATCH", &format!("/api/tasks/{task}"), Some(&cookie), Some(json!({"title": format!("t{i}")}))).await;
        if res.status == StatusCode::TOO_MANY_REQUESTS { limited = Some(res); break; }
        assert_eq!(res.status, StatusCode::OK, "{:?}", res.body);
        ok += 1;
    }
    let limited = limited.expect("burst of 180 writes must end in a 429");
    assert!((160..=200).contains(&ok), "burst allowance (project + task creation count too), got {ok}");
    assert!(limited.body["error"].as_str().unwrap().contains("Too many requests"), "{:?}", limited.body);
    assert!(limited.headers.get("retry-after").is_some());
    // Reads are never limited, and other members have their own bucket.
    assert_eq!(t.call("GET", "/api/workspace", Some(&cookie), None).await.status, StatusCode::OK);
    assert_eq!(t.call("PATCH", &format!("/api/tasks/{task}"), Some(&other_cookie), Some(json!({"title":"other"}))).await.status, StatusCode::OK);
}

#[tokio::test]
async fn password_changes_are_rate_limited() {
    let t = &TestApp::new(201);
    let id = t.member("Pat", "pat@pw.example", Some("correct horse"));
    let group = t.group("PW");
    t.join(group, id, "Member");
    let cookie = t.session(id, Some(group));
    let mut statuses = Vec::new();
    for _ in 0..7 {
        statuses.push(t.call("PUT", "/api/me/password", Some(&cookie), Some(json!({"current":"wrong password","new":"brand new password"}))).await.status);
    }
    assert_eq!(&statuses[..5], &[StatusCode::BAD_REQUEST; 5], "{statuses:?}");
    assert_eq!(&statuses[5..], &[StatusCode::TOO_MANY_REQUESTS; 2], "{statuses:?}");
    // Even the right password is refused while limited.
    let res = t.call("PUT", "/api/me/password", Some(&cookie), Some(json!({"current":"correct horse","new":"brand new password"}))).await;
    assert_eq!(res.status, StatusCode::TOO_MANY_REQUESTS);
    assert!(res.body["error"].is_string());
}

#[tokio::test]
async fn password_change_still_works_and_keeps_current_session() {
    let t = &TestApp::new(202);
    let id = t.member("Pat", "pat@pw2.example", Some("correct horse"));
    let group = t.group("PW2");
    t.join(group, id, "Member");
    let cookie = t.session(id, Some(group));
    let other_session = t.session(id, Some(group));
    let res = t.call("PUT", "/api/me/password", Some(&cookie), Some(json!({"current":"correct horse","new":"brand new password"}))).await;
    assert_eq!(res.status, StatusCode::NO_CONTENT, "{:?}", res.body);
    assert_eq!(t.call("GET", "/api/workspace", Some(&cookie), None).await.status, StatusCode::OK);
    assert_eq!(t.call("GET", "/api/workspace", Some(&other_session), None).await.status, StatusCode::UNAUTHORIZED);
    let login = t.call("POST", "/api/auth/login", None, Some(json!({"email":"pat@pw2.example","password":"brand new password"}))).await;
    assert_eq!(login.status, StatusCode::OK);
}

fn drain_json(rx: &mut tokio::sync::broadcast::Receiver<realtime::Event>) -> Vec<Value> {
    let mut out = Vec::new();
    while let Ok(ev) = rx.try_recv() {
        if let realtime::Payload::Json(s) = ev.payload { out.push(serde_json::from_str(&s).unwrap()); }
    }
    out
}

#[tokio::test]
async fn archive_hides_project_and_restore_brings_it_back() {
    let t = &TestApp::new(203);
    let (group, _, admin, project) = t.workspace("arch").await;
    let task = t.task(&admin, project, "Keep me").await["id"].as_i64().unwrap();
    let editor = t.member("editor", "editor@arch.example", None);
    t.join(group, editor, "Member");
    t.grant(project, editor, "editor");
    let editor_cookie = t.session(editor, Some(group));
    let mut rx = t.state.events.subscribe();

    let project_ids = |ws: &Value| ws["projects"].as_array().unwrap().iter().map(|p| p["id"].as_i64().unwrap()).collect::<Vec<_>>();
    assert_eq!(project_ids(&t.call("GET", "/api/workspace", Some(&editor_cookie), None).await.body), vec![project]);

    let res = t.call("POST", &format!("/api/projects/{project}/archive"), Some(&admin), Some(json!({}))).await;
    assert_eq!(res.status, StatusCode::OK, "{:?}", res.body);
    assert_eq!((res.body["id"].as_i64(), res.body["task_count"].as_i64()), (Some(project), Some(1)));
    assert!(res.body["archived_at"].is_string());
    assert!(drain_json(&mut rx).iter().any(|e| e["type"] == "project_archived" && e["project_id"] == project && e["group_id"] == group));

    // Gone from the snapshot (tasks too), for admins and members alike; endpoints answer 404.
    for cookie in [&admin, &editor_cookie] {
        let ws = t.call("GET", "/api/workspace", Some(cookie), None).await;
        assert!(project_ids(&ws.body).is_empty(), "{:?}", ws.body["projects"]);
        assert!(ws.body["tasks"].as_array().unwrap().is_empty());
    }
    assert_eq!(t.call("PATCH", &format!("/api/tasks/{task}"), Some(&admin), Some(json!({"title":"x"}))).await.status, StatusCode::NOT_FOUND);
    assert_eq!(t.call("POST", "/api/tasks", Some(&admin), Some(json!({"project_id":project,"title":"x"}))).await.status, StatusCode::NOT_FOUND);
    assert_eq!(t.call("PUT", &format!("/api/projects/{project}"), Some(&admin), Some(json!({"name":"x","description":"","color":"#ff6600","icon":"globe"}))).await.status, StatusCode::NOT_FOUND);
    assert_eq!(t.call("POST", &format!("/api/projects/{project}/archive"), Some(&admin), Some(json!({}))).await.status, StatusCode::NOT_FOUND, "already archived");

    // Listed for the admin only.
    let list = t.call("GET", "/api/projects/archived", Some(&admin), None).await;
    assert_eq!(list.status, StatusCode::OK);
    assert_eq!(list.body.as_array().unwrap().len(), 1);
    assert_eq!(list.body[0]["name"], "Website");
    assert_eq!(t.call("GET", "/api/projects/archived", Some(&editor_cookie), None).await.body, json!([]));

    // Restore.
    assert_eq!(t.call("POST", &format!("/api/projects/{project}/restore"), Some(&editor_cookie), Some(json!({}))).await.status, StatusCode::FORBIDDEN);
    let res = t.call("POST", &format!("/api/projects/{project}/restore"), Some(&admin), Some(json!({}))).await;
    assert_eq!((res.status, res.body["id"].as_i64()), (StatusCode::OK, Some(project)), "{:?}", res.body);
    assert!(drain_json(&mut rx).iter().any(|e| e["type"] == "project_restored" && e["project_id"] == project));
    assert_eq!(t.call("POST", &format!("/api/projects/{project}/restore"), Some(&admin), Some(json!({}))).await.status, StatusCode::BAD_REQUEST, "not archived");
    for cookie in [&admin, &editor_cookie] {
        let ws = t.call("GET", "/api/workspace", Some(cookie), None).await;
        assert_eq!(project_ids(&ws.body), vec![project]);
        assert_eq!(ws.body["tasks"].as_array().unwrap().len(), 1);
    }
    assert_eq!(t.call("GET", "/api/projects/archived", Some(&admin), None).await.body, json!([]));
    assert_eq!(t.call("PATCH", &format!("/api/tasks/{task}"), Some(&editor_cookie), Some(json!({"title":"back"}))).await.status, StatusCode::OK);
}

#[tokio::test]
async fn archive_permissions_and_permanent_delete() {
    let t = &TestApp::new(204);
    let (group, _, admin, project) = t.workspace("archperm").await;
    let mk = |name: &str, role: &str| { let id = t.member(name, &format!("{name}@archperm.example"), None); t.join(group, id, role); (id, t.session(id, Some(group))) };
    let (viewer, viewer_cookie) = mk("viewer", "Member");
    let (editor, editor_cookie) = mk("editor", "Member");
    let (padmin, padmin_cookie) = mk("padmin", "Member");
    let (_, outsider_cookie) = mk("outsider", "Member");
    let (client, client_cookie) = mk("client", "Client");
    t.grant(project, viewer, "viewer");
    t.grant(project, editor, "editor");
    t.grant(project, padmin, "admin");
    t.grant(project, client, "viewer");
    let archive = format!("/api/projects/{project}/archive");

    for (cookie, expected) in [(&viewer_cookie, StatusCode::FORBIDDEN), (&editor_cookie, StatusCode::FORBIDDEN), (&client_cookie, StatusCode::FORBIDDEN), (&outsider_cookie, StatusCode::NOT_FOUND)] {
        assert_eq!(t.call("POST", &archive, Some(cookie), Some(json!({}))).await.status, expected);
    }
    assert_eq!(t.call("POST", &archive, None, Some(json!({}))).await.status, StatusCode::UNAUTHORIZED);
    // Nothing changed after the refused attempts.
    assert_eq!(t.call("GET", "/api/workspace", Some(&viewer_cookie), None).await.body["projects"].as_array().unwrap().len(), 1);

    // A project admin (not a workspace Admin) can archive and sees it in the archived list.
    assert_eq!(t.call("POST", &archive, Some(&padmin_cookie), Some(json!({}))).await.status, StatusCode::OK);
    assert_eq!(t.call("GET", "/api/projects/archived", Some(&padmin_cookie), None).await.body.as_array().unwrap().len(), 1);
    // Non-admins never see it in the list and can neither restore nor delete it (403 for members
    // of the project, 404 for outsiders).
    for (cookie, expected) in [(&viewer_cookie, StatusCode::FORBIDDEN), (&editor_cookie, StatusCode::FORBIDDEN), (&client_cookie, StatusCode::FORBIDDEN), (&outsider_cookie, StatusCode::NOT_FOUND)] {
        assert_eq!(t.call("GET", "/api/projects/archived", Some(cookie), None).await.body, json!([]));
        assert_eq!(t.call("POST", &format!("/api/projects/{project}/restore"), Some(cookie), Some(json!({}))).await.status, expected);
        assert_eq!(t.call("DELETE", &format!("/api/projects/{project}"), Some(cookie), None).await.status, expected);
    }
    // Groups are isolated for archived projects too.
    let (_, _, other_admin, _) = t.workspace("archperm2").await;
    assert_eq!(t.call("GET", "/api/projects/archived", Some(&other_admin), None).await.body, json!([]));
    assert_eq!(t.call("DELETE", &format!("/api/projects/{project}"), Some(&other_admin), None).await.status, StatusCode::NOT_FOUND);

    // Permanent delete works on an archived project and removes it for good.
    let mut rx = t.state.events.subscribe();
    assert_eq!(t.call("DELETE", &format!("/api/projects/{project}"), Some(&admin), None).await.status, StatusCode::NO_CONTENT);
    assert!(drain_json(&mut rx).iter().any(|e| e["type"] == "project_deleted" && e["project_id"] == project));
    assert_eq!(t.call("GET", "/api/projects/archived", Some(&admin), None).await.body, json!([]));
    assert_eq!(t.call("POST", &format!("/api/projects/{project}/restore"), Some(&admin), Some(json!({}))).await.status, StatusCode::NOT_FOUND);
}

#[tokio::test]
async fn project_notes_of_archived_projects_are_invisible() {
    let t = &TestApp::new(205);
    let (group, _, admin, project) = t.workspace("archnotes").await;
    let author = t.member("author", "author@archnotes.example", None);
    t.join(group, author, "Member");
    t.grant(project, author, "editor");
    let author_cookie = t.session(author, Some(group));
    let create = |body: Value| { let c = author_cookie.clone(); async move { t.call("POST", "/api/notes", Some(&c), Some(body)).await.body["id"].as_i64().unwrap() } };
    let shared = create(json!({"title":"Spec #archtag","visibility":"project","project_id":project})).await;
    let trashed = create(json!({"title":"Old spec","visibility":"project","project_id":project})).await;
    let private = create(json!({"title":"Mine #archtag"})).await;
    assert_eq!(t.call("DELETE", &format!("/api/notes/{trashed}"), Some(&author_cookie), None).await.status, StatusCode::NO_CONTENT);

    assert_eq!(t.call("POST", &format!("/api/projects/{project}/archive"), Some(&admin), Some(json!({}))).await.status, StatusCode::OK);
    // Gone for everyone (the author and workspace Admins included), like the project's tasks.
    for cookie in [&admin, &author_cookie] {
        let list = t.call("GET", "/api/notes", Some(cookie), None).await;
        assert!(!ids(&list).contains(&shared), "{:?}", list.body);
        assert_eq!(t.call("GET", &format!("/api/notes/{shared}"), Some(cookie), None).await.status, StatusCode::NOT_FOUND);
        assert_eq!(t.call("PATCH", &format!("/api/notes/{shared}"), Some(cookie), Some(json!({"title":"x"}))).await.status, StatusCode::NOT_FOUND);
        assert!(ids(&t.call("GET", "/api/notes/search?q=spec", Some(cookie), None).await).is_empty());
        assert!(ids(&t.call("GET", "/api/notes/trash", Some(cookie), None).await).is_empty());
        assert_eq!(t.call("POST", &format!("/api/notes/{trashed}/restore"), Some(cookie), Some(json!({}))).await.status, StatusCode::NOT_FOUND);
    }
    assert_eq!(ids(&t.call("GET", "/api/notes", Some(&author_cookie), None).await), vec![private], "private notes stay");
    let tags = t.call("GET", "/api/notes/tags", Some(&author_cookie), None).await;
    assert_eq!(tags.body, json!([{"tag":"archtag","count":1}]), "tag counts skip hidden notes");

    // Restoring the project brings them back.
    assert_eq!(t.call("POST", &format!("/api/projects/{project}/restore"), Some(&admin), Some(json!({}))).await.status, StatusCode::OK);
    assert_eq!(ids(&t.call("GET", "/api/notes", Some(&author_cookie), None).await), vec![shared, private]);
    assert_eq!(t.call("GET", &format!("/api/notes/{shared}"), Some(&admin), None).await.status, StatusCode::OK);
    assert_eq!(ids(&t.call("GET", "/api/notes/trash", Some(&author_cookie), None).await), vec![trashed]);
}

// Cycles + estimates (cycles.rs); uses the TestApp helpers above.
#[path = "cycles_tests.rs"]
mod cycles_tests;

// Move / duplicate, templates, export / import (own file to keep this one merge-friendly).
mod transfer_tests;
#[path = "search/integration_tests.rs"]
mod search_tests;

// Personal MCP tokens + the MCP endpoint (mcp/).
mod mcp_tests;

// Inline note comments (note_comments.rs).
mod note_comments_tests;

// Workspace AI settings + per-workspace AI resolution (ai_settings.rs, ai.rs).
mod ai_settings_tests;
// Per-project property order (property_order.rs).
mod property_order_tests;
// Favourite projects + per-user sidebar order (project_prefs.rs).
mod project_prefs_tests;
// Personal Home scratchpad (scratchpad.rs).
mod scratchpad_tests;
// Security audit regressions (workspace isolation of body ids, Client roster, watchers, MCP tokens, search output).
mod security_audit_tests;

// Security audit: anonymous callers get 401 everywhere except the public routes — even with a
// malformed body (the session check runs before body parsing), and even for routes whose
// handler would otherwise fail validation first.
#[tokio::test]
async fn anonymous_requests_are_rejected_everywhere() {
    let t = &TestApp::new(205);
    let (_group, _admin, cookie, project) = t.workspace("anon").await;
    let task = t.task(&cookie, project, "Secret task").await["id"].as_i64().unwrap();
    let routes: &[(&str, String)] = &[
        ("GET", "/api/workspace".into()), ("GET", "/api/groups".into()), ("GET", "/api/me".into()), ("GET", "/api/inbox".into()),
        ("GET", "/api/notes".into()), ("GET", "/api/notes/1".into()), ("GET", "/api/notes/tags".into()), ("GET", "/api/search?q=secret".into()),
        ("GET", format!("/api/tasks/{task}/activity")), ("GET", format!("/api/tasks/{task}/attachments")),
        ("GET", "/api/attachments/1".into()), ("GET", "/api/note-attachments/1".into()), ("GET", format!("/api/projects/{project}/export?format=json")),
        ("GET", "/api/projects/archived".into()), ("GET", "/api/mcp/tokens".into()), ("GET", "/api/workspace/ai".into()), ("GET", "/api/ai/config".into()),
        ("POST", "/api/projects".into()), ("PUT", format!("/api/projects/{project}")), ("PATCH", format!("/api/tasks/{task}")),
        ("POST", "/api/tasks".into()), ("DELETE", format!("/api/tasks/{task}")), ("POST", "/api/groups".into()), ("POST", "/api/notes".into()),
    ];
    for (method, uri) in routes {
        let res = t.call(method, uri, None, if *method == "GET" { None } else { Some(json!({"bogus": true})) }).await;
        assert_eq!(res.status, StatusCode::UNAUTHORIZED, "{method} {uri} must require a session");
    }
    for uri in ["/api/auth/config", "/api/auth/me", "/api/health", "/api/ready"] {
        assert_eq!(t.call("GET", uri, None, None).await.status, StatusCode::OK, "{uri} stays public");
    }
    let res = t.call("GET", "/api/invites/not-a-real-token", None, None).await;
    assert_ne!(res.status, StatusCode::UNAUTHORIZED, "invite lookups stay public");
}

// Invite management, leaving and deleting a workspace (workspace_admin.rs).
mod workspace_admin_tests;

// The periodic due-reminder sweep (inbox.rs).
mod due_sweep_tests;

// Workspace agents and API keys on the REST API (agents.rs, mcp/tokens.rs rest_gate).
mod agents_tests;

// Regressions found by the 2026-12-28 backend audit.
mod audit_tests;
// Request timings on a large workspace (ignored).
mod bench;

// Adversarial security suite: attacks on API keys, agents, MCP, CORS/CSRF, IDOR and search.
mod adversarial_tests;

// Inbox snooze (inbox.rs) + Home "Today" pins (today.rs).
mod snooze_today_tests;

// Snapshot without descriptions (tasks.rs `summarize_descriptions`) + GET /tasks/{id} + JSON compression.
#[tokio::test]
async fn snapshot_leaves_descriptions_out_and_json_is_compressed() {
    let t = TestApp::new(77);
    let (_, _, cookie, project) = t.workspace("desc").await;
    let doc = json!({"type":"doc","content":[{"type":"taskList","content":[
        {"type":"taskItem","attrs":{"checked":true},"content":[{"type":"paragraph","content":[{"type":"text","text":"a"}]}]},
        {"type":"taskItem","attrs":{"checked":false},"content":[{"type":"paragraph","content":[{"type":"text","text":"b"}]}]}]}]}).to_string();
    let res = t.call("POST", "/api/tasks", Some(&cookie), Some(json!({"project_id":project,"title":"With checklist","description":doc}))).await;
    assert_eq!(res.status, StatusCode::OK, "{:?}", res.body);
    assert_eq!(res.body["description"], doc); // full task outside the snapshot
    assert!(res.body.get("has_description").is_none());
    let id = res.body["id"].as_i64().unwrap();
    let plain = t.task(&cookie, project, "Plain").await["id"].as_i64().unwrap();

    let ws = t.call("GET", "/api/workspace", Some(&cookie), None).await;
    let tasks = ws.body["tasks"].as_array().unwrap();
    let get = |id: i64| tasks.iter().find(|x| x["id"] == id).unwrap().clone();
    assert_eq!(get(id)["description"], "");
    assert_eq!(get(id)["has_description"], true);
    assert_eq!(get(id)["checklist"], json!([1, 2]));
    assert_eq!(get(plain)["has_description"], false);
    assert!(get(plain).get("checklist").is_none());

    let full = t.call("GET", &format!("/api/tasks/{id}"), Some(&cookie), None).await;
    assert_eq!(full.status, StatusCode::OK);
    assert_eq!(full.body["description"], doc);
    // Other workspaces / trashed tasks: 404.
    let (_, _, other, _) = t.workspace("desc-other").await;
    assert_eq!(t.call("GET", &format!("/api/tasks/{id}"), Some(&other), None).await.status, StatusCode::NOT_FOUND);
    assert_eq!(t.call("DELETE", &format!("/api/tasks/{plain}"), Some(&cookie), None).await.status, StatusCode::NO_CONTENT);
    assert_eq!(t.call("GET", &format!("/api/tasks/{plain}"), Some(&cookie), None).await.status, StatusCode::NOT_FOUND);

    // JSON is compressed when asked for; small bodies and non-JSON aren't.
    for _ in 0..30 { t.task(&cookie, project, "Padding task to make the snapshot larger than a kilobyte").await; }
    let req = |enc: &str| Request::builder().method("GET").uri("/api/workspace").header("host", "localhost:3001").header("cookie", &cookie).header("accept-encoding", enc).body(Body::empty()).unwrap();
    for enc in ["gzip", "br"] {
        let mut r = req(enc);
        r.extensions_mut().insert(ConnectInfo(SocketAddr::from(([10, 1, 0, 77], 40000))));
        let res = t.app.clone().oneshot(r).await.unwrap();
        assert_eq!(res.status(), StatusCode::OK);
        assert_eq!(res.headers().get("content-encoding").unwrap(), enc);
    }
    let me = t.call("GET", "/api/auth/me", Some(&cookie), None).await;
    assert!(me.headers.get("content-encoding").is_none()); // no accept-encoding sent
}
