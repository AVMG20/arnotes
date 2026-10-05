// Integration tests for the per-project property order (property_order.rs).
use super::*;

#[tokio::test]
async fn property_order_permissions_validation_and_deleted_fields() {
    let t = &TestApp::new(240);
    let (group, _, admin, project) = t.workspace("porder").await;
    let mk = |name: &str, role: &str| { let id = t.member(name, &format!("{name}@porder.example"), None); t.join(group, id, role); (id, t.session(id, Some(group))) };
    let (viewer, viewer_cookie) = mk("viewer", "Member");
    let (editor, editor_cookie) = mk("editor", "Member");
    let (_, outsider_cookie) = mk("outsider", "Member");
    t.grant(project, viewer, "viewer");
    t.grant(project, editor, "editor");

    let field = |project: i64, name: &str| {
        let (c, body) = (admin.clone(), json!({"name":name,"kind":"text"}));
        async move { t.call("POST", &format!("/api/projects/{project}/fields"), Some(&c), Some(body)).await.body["id"].as_i64().unwrap() }
    };
    let (f1, f2) = (field(project, "One").await, field(project, "Two").await);
    let other = t.call("POST", "/api/projects", Some(&admin), Some(json!({"name":"Other","description":"","color":"#ff6600","icon":"globe"}))).await.body["id"].as_i64().unwrap();
    let foreign = field(other, "Foreign").await;

    let uri = format!("/api/projects/{project}/property-order");
    let order = json!({"order":["due_date", format!("field:{f2}"), "status", format!("field:{f1}")]});
    let put = |cookie: &str, body: Value| { let (c, uri) = (cookie.to_owned(), uri.clone()); async move { t.call("PUT", &uri, Some(&c), Some(body)).await } };
    let order_in_snapshot = |cookie: &str| {
        let c = cookie.to_owned();
        async move {
            let ws = t.call("GET", "/api/workspace", Some(&c), None).await;
            ws.body["projects"].as_array().unwrap().iter().find(|p| p["id"] == project).unwrap()["property_order"].clone()
        }
    };

    // Default: null.
    assert_eq!(order_in_snapshot(&admin).await, Value::Null);

    // Permissions: admins only; no access = 404.
    assert_eq!(put(&editor_cookie, order.clone()).await.status, StatusCode::FORBIDDEN);
    assert_eq!(put(&viewer_cookie, order.clone()).await.status, StatusCode::FORBIDDEN);
    assert_eq!(put(&outsider_cookie, order.clone()).await.status, StatusCode::NOT_FOUND);
    assert_eq!(order_in_snapshot(&admin).await, Value::Null, "rejected calls change nothing");

    // Validation.
    let too_many: Vec<String> = (0..201).map(|i| format!("field:{}", 1000 + i)).collect();
    for bad in [
        json!({"order":["status","bogus"]}),
        json!({"order":["status","status"]}),
        json!({"order":[format!("field:{foreign}")]}),
        json!({"order":["field:9999999"]}),
        json!({"order":[format!("field:0{f1}")]}),
        json!({"order":too_many}),
    ] {
        let res = put(&admin, bad.clone()).await;
        assert_eq!(res.status, StatusCode::BAD_REQUEST, "{bad}: {:?}", res.body);
    }
    assert_eq!(order_in_snapshot(&admin).await, Value::Null);

    // Save (partial lists are fine) and read back in the snapshot for everyone with access.
    let res = put(&admin, order.clone()).await;
    assert_eq!(res.status, StatusCode::OK, "{:?}", res.body);
    assert_eq!(res.body["property_order"], order["order"]);
    for cookie in [&admin, &editor_cookie, &viewer_cookie] {
        assert_eq!(order_in_snapshot(cookie).await, order["order"]);
    }
    assert_eq!(put(&admin, json!({"order":["cycle"]})).await.status, StatusCode::OK);
    assert_eq!(order_in_snapshot(&admin).await, json!(["cycle"]));

    // A deleted field is ignored on read.
    assert_eq!(put(&admin, order.clone()).await.status, StatusCode::OK);
    let del = t.call("DELETE", &format!("/api/fields/{f2}"), Some(&admin), None).await;
    assert!(del.status.is_success(), "{:?}", del.body);
    let pruned = json!(["due_date", "status", format!("field:{f1}")]);
    assert_eq!(order_in_snapshot(&admin).await, pruned);
    // Project update responses carry the pruned order too.
    let res = t.call("PUT", &format!("/api/projects/{project}"), Some(&admin), Some(json!({"name":"Website","description":"","color":"#ff6600","icon":"globe"}))).await;
    assert_eq!((res.status, res.body["property_order"].clone()), (StatusCode::OK, pruned));

    // null / [] restore the default.
    assert_eq!(put(&admin, json!({"order":null})).await.status, StatusCode::OK);
    assert_eq!(order_in_snapshot(&admin).await, Value::Null);
    assert_eq!(put(&admin, json!({"order":["status"]})).await.status, StatusCode::OK);
    assert_eq!(put(&admin, json!({"order":[]})).await.status, StatusCode::OK);
    assert_eq!(order_in_snapshot(&admin).await, Value::Null);
}

#[tokio::test]
async fn hidden_properties_permissions_validation_and_deleted_fields() {
    let t = &TestApp::new(255);
    let (group, _, admin, project) = t.workspace("phidden").await;
    let editor = t.member("editor", "editor@phidden.example", None);
    t.join(group, editor, "Member");
    t.grant(project, editor, "editor");
    let editor_cookie = t.session(editor, Some(group));
    let field = t.call("POST", &format!("/api/projects/{project}/fields"), Some(&admin), Some(json!({"name":"Branch","kind":"text"}))).await.body["id"].as_i64().unwrap();
    let uri = format!("/api/projects/{project}/hidden-properties");
    let hidden_in_snapshot = || async {
        let ws = t.call("GET", "/api/workspace", Some(&admin), None).await;
        ws.body["projects"].as_array().unwrap().iter().find(|p| p["id"] == project).unwrap()["hidden_properties"].clone()
    };

    assert_eq!(hidden_in_snapshot().await, json!([]), "nothing hidden by default");
    let body = json!({"hidden":["due_date", format!("field:{field}")]});
    assert_eq!(t.call("PUT", &uri, Some(&editor_cookie), Some(body.clone())).await.status, StatusCode::FORBIDDEN);
    for bad in [json!({"hidden":["bogus"]}), json!({"hidden":["status","status"]}), json!({"hidden":["field:9999999"]}), json!({"hidden":["estimate"]}), json!({"key":"cycle","hide":true})] {
        assert_eq!(t.call("PUT", &uri, Some(&admin), Some(bad.clone())).await.status, StatusCode::BAD_REQUEST, "{bad}");
    }
    let res = t.call("PUT", &uri, Some(&admin), Some(body.clone())).await;
    assert_eq!((res.status, res.body["hidden_properties"].clone()), (StatusCode::OK, body["hidden"].clone()));
    assert_eq!(hidden_in_snapshot().await, body["hidden"]);

    // A deleted field drops out; null shows everything again.
    assert!(t.call("DELETE", &format!("/api/fields/{field}"), Some(&admin), None).await.status.is_success());
    assert_eq!(hidden_in_snapshot().await, json!(["due_date"]));

    // Per-key toggles apply against the stored list (no lost updates between quick toggles).
    let res = t.call("PUT", &uri, Some(&admin), Some(json!({"key":"priority","hide":true}))).await;
    assert_eq!((res.status, res.body["hidden_properties"].clone()), (StatusCode::OK, json!(["due_date", "priority"])));
    assert_eq!(t.call("PUT", &uri, Some(&admin), Some(json!({"key":"due_date","hide":false}))).await.body["hidden_properties"], json!(["priority"]));
    assert_eq!(t.call("PUT", &uri, Some(&admin), Some(json!({"key":"priority","hide":true}))).await.body["hidden_properties"], json!(["priority"]), "idempotent");
    assert_eq!(t.call("PUT", &uri, Some(&admin), Some(json!({"key":"bogus","hide":true}))).await.status, StatusCode::BAD_REQUEST);
    assert_eq!(t.call("PUT", &uri, Some(&admin), Some(json!({"key":"priority"}))).await.status, StatusCode::BAD_REQUEST);
    assert_eq!(t.call("PUT", &uri, Some(&editor_cookie), Some(json!({"key":"status","hide":true}))).await.status, StatusCode::FORBIDDEN);
    assert_eq!(hidden_in_snapshot().await, json!(["priority"]));
    assert_eq!(t.call("PUT", &uri, Some(&admin), Some(json!({"hidden":null}))).await.status, StatusCode::OK);
    assert_eq!(hidden_in_snapshot().await, json!([]));
}
