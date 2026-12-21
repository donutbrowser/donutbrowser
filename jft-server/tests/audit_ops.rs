//! The audit trail, request ids, unified errors, health, metrics, OpenAPI and
//! migrations from an empty database.

mod common;

use common::{TestServer, error_code, fresh_database};
use reqwest::{Method, StatusCode};
use serde_json::{Value, json};

#[tokio::test]
async fn mutations_leave_audit_entries_with_actor_request_id_ip_and_result() {
  // TCP, so the client address is known.
  let server = TestServer::start_at(|_, _| {}).await;
  let root = server.super_admin().await;
  let (org, owner) = server.org_with_owner(&root).await;
  let (_, auditor) = server.member(org, &owner, "auditor").await;
  let (_, operator) = server.member(org, &owner, "operator").await;

  let response = server
    .http
    .post(format!("{}/api/v1/orgs/{org}/profiles", server.url))
    .bearer_auth(&owner)
    .header("X-Request-Id", "req-test-123")
    .json(&json!({ "name": "audited" }))
    .send()
    .await
    .unwrap();
  assert_eq!(response.status(), StatusCode::CREATED);
  assert_eq!(response.headers()["x-request-id"], "req-test-123");
  let profile: Value = response.json().await.unwrap();

  // A denied attempt is recorded as denied.
  assert_eq!(
    server.create_profile(org, &operator, "nope").await.0,
    StatusCode::FORBIDDEN
  );

  let audit = format!("/api/v1/orgs/{org}/audit");
  let (status, page) = server
    .get(&format!("{audit}?request_id=req-test-123"), &auditor)
    .await;
  assert_eq!(status, StatusCode::OK);
  let entry = &page["items"][0];
  assert_eq!(entry["action"], "profile.create");
  assert_eq!(entry["result"], "success");
  assert_eq!(entry["target_type"], "profile");
  assert_eq!(entry["target_id"], profile["id"]);
  assert_eq!(entry["org_id"], org.to_string());
  assert_eq!(entry["ip"], "127.0.0.1");
  assert_eq!(entry["status"], 201);
  assert!(entry["actor_label"].as_str().unwrap().starts_with("owner-"));
  assert!(entry["actor_user_id"].is_string());

  let (_, denied) = server
    .get(
      &format!("{audit}?result=denied&action=profile.create"),
      &auditor,
    )
    .await;
  assert_eq!(denied["total"], 1);
  assert!(
    denied["items"][0]["actor_label"]
      .as_str()
      .unwrap()
      .starts_with("operator-")
  );

  // Prefix filter and the user creations made above.
  let (_, users) = server.get(&format!("{audit}?action=user."), &auditor).await;
  assert_eq!(users["total"], 2);

  // Reading is audit.view only; the log cannot be changed through the API.
  assert_eq!(server.get(&audit, &operator).await.0, StatusCode::FORBIDDEN);
  assert_eq!(
    server.delete(&audit, &owner).await.0,
    StatusCode::METHOD_NOT_ALLOWED
  );

  // The organization creation is in the server-wide log, visible to the super administrator only.
  let (status, all) = server.get("/api/v1/audit?action=org.create", &root).await;
  assert_eq!(status, StatusCode::OK);
  assert_eq!(all["total"], 1);
  // Failed sign-ins are recorded too.
  server
    .call(
      Method::POST,
      "/api/v1/auth/login",
      None,
      Some(json!({ "email": "ghost@example.test", "password": "x" })),
    )
    .await;
  let (_, logins) = server
    .get("/api/v1/audit?action=auth.login&result=denied", &root)
    .await;
  assert_eq!(logins["total"], 1);
}

#[tokio::test]
async fn errors_share_one_shape() {
  let server = TestServer::start().await;
  let root = server.super_admin().await;
  for (method, path, body) in [
    (Method::GET, "/api/v1/nope", None),
    (Method::DELETE, "/api/v1/health", None),
    (Method::POST, "/api/v1/auth/login", Some("{not json")),
    (Method::GET, "/api/v1/orgs/not-a-uuid", None),
  ] {
    let mut request = server
      .http
      .request(method.clone(), format!("{}{path}", server.url))
      .bearer_auth(&root);
    if let Some(body) = body {
      request = request
        .header("content-type", "application/json")
        .body(body);
    }
    let response = request.send().await.unwrap();
    let status = response.status();
    let header_id = response.headers()["x-request-id"]
      .to_str()
      .unwrap()
      .to_string();
    let body: Value = response.json().await.unwrap();
    assert!(status.is_client_error(), "{method} {path}: {status}");
    assert!(body["error"]["code"].is_string(), "{method} {path}: {body}");
    assert!(body["error"]["message"].is_string());
    assert_eq!(
      body["error"]["request_id"],
      header_id.as_str(),
      "{method} {path}"
    );
  }
  let (status, body) = server
    .call(
      Method::POST,
      "/api/v1/auth/login",
      None,
      Some(json!({ "email": 5 })),
    )
    .await;
  assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);
  assert_eq!(error_code(&body), "validation_failed");
}

#[tokio::test]
async fn health_ready_version_metrics_and_openapi() {
  let server = TestServer::start().await;
  let (status, body) = server.call(Method::GET, "/api/v1/health", None, None).await;
  assert_eq!(
    (status, body["status"].as_str()),
    (StatusCode::OK, Some("ok"))
  );
  let (status, body) = server.call(Method::GET, "/api/v1/ready", None, None).await;
  assert_eq!(status, StatusCode::OK, "{body}");
  assert_eq!(body["database"], "ok");
  let (_, version) = server
    .call(Method::GET, "/api/v1/version", None, None)
    .await;
  assert_eq!(version["license"], "AGPL-3.0");
  assert_eq!(
    version["source_url"],
    "https://github.com/JFT-git/donutbrowser"
  );

  let root = server.super_admin().await;
  server.get("/api/v1/auth/me", &root).await;
  let metrics = server
    .http
    .get(format!("{}/metrics", server.url))
    .send()
    .await
    .unwrap()
    .text()
    .await
    .unwrap();
  for name in [
    "jft_http_requests_total",
    "jft_http_request_duration_seconds_bucket",
    "jft_active_sessions 1",
    "jft_db_pool_connections",
    "jft_logins_total{result=\"success\"} 1",
    "jft_running_profiles 0",
  ] {
    assert!(metrics.contains(name), "metrics lack {name}");
  }

  let (status, spec) = server
    .call(Method::GET, "/api/v1/openapi.json", None, None)
    .await;
  assert_eq!(status, StatusCode::OK);
  assert!(spec["openapi"].as_str().unwrap().starts_with("3."));
  let paths = spec["paths"].as_object().unwrap();
  for path in [
    "/api/v1/auth/login",
    "/api/v1/orgs/{org_id}/profiles",
    "/api/v1/orgs/{org_id}/quotas",
    "/api/v1/sync/token",
    "/api/v1/updates/releases",
    "/api/v1/updates/{channel}/{target}/{arch}",
    "/api/v1/backups/{backup_id}/restore",
    "/api/v1/orgs/{org_id}/audit",
  ] {
    assert!(paths.contains_key(path), "OpenAPI lacks {path}");
  }
  assert!(paths.len() >= 50, "only {} paths documented", paths.len());
  let docs = server
    .http
    .get(format!("{}/api/docs/", server.url))
    .send()
    .await
    .unwrap();
  assert_eq!(docs.status(), StatusCode::OK);
  assert!(docs.text().await.unwrap().contains("swagger"));
}

#[tokio::test]
async fn metrics_token_protects_metrics() {
  let server =
    TestServer::start_with(|c| c.metrics_token = Some("scrape-secret".to_string())).await;
  let response = server
    .http
    .get(format!("{}/metrics", server.url))
    .send()
    .await
    .unwrap();
  assert_eq!(response.status(), StatusCode::UNAUTHORIZED);
  let response = server
    .http
    .get(format!("{}/metrics", server.url))
    .bearer_auth("scrape-secret")
    .send()
    .await
    .unwrap();
  assert_eq!(response.status(), StatusCode::OK);
}

#[tokio::test]
async fn migrations_apply_to_an_empty_database_and_are_idempotent() {
  let (_, pool) = fresh_database().await;
  let (tables,): (i64,) =
    sqlx::query_as("SELECT count(*) FROM information_schema.tables WHERE table_schema = 'public'")
      .fetch_one(&pool)
      .await
      .unwrap();
  assert_eq!(tables, 0);
  jft_server::db::migrate(&pool).await.unwrap();
  jft_server::db::migrate(&pool).await.unwrap();
  let (applied,): (i64,) = sqlx::query_as("SELECT count(*) FROM _sqlx_migrations WHERE success")
    .fetch_one(&pool)
    .await
    .unwrap();
  assert_eq!(applied, jft_server::db::MIGRATOR.iter().count() as i64);
  for table in [
    "users",
    "organizations",
    "profiles",
    "quotas",
    "audit_log",
    "releases",
    "api_keys",
    "sessions",
  ] {
    let (exists,): (bool,) = sqlx::query_as("SELECT to_regclass($1) IS NOT NULL")
      .bind(format!("public.{table}"))
      .fetch_one(&pool)
      .await
      .unwrap();
    assert!(exists, "{table} missing");
  }
}

#[tokio::test]
async fn devices_register_list_and_revoke() {
  let server = TestServer::start().await;
  let root = server.super_admin().await;
  let (org, owner) = server.org_with_owner(&root).await;
  let (_, member) = server.member(org, &owner, "operator").await;
  let devices = format!("/api/v1/orgs/{org}/devices");
  let (status, device) = server
    .post(
      &devices,
      &member,
      json!({ "name": "work laptop", "platform": "macos", "app_version": "0.39.0" }),
    )
    .await;
  assert_eq!(status, StatusCode::CREATED);
  let id = device["id"].as_str().unwrap();
  let (status, beat) = server
    .post(
      &format!("{devices}/{id}/heartbeat"),
      &member,
      json!({ "app_version": "0.39.1" }),
    )
    .await;
  assert_eq!(status, StatusCode::OK);
  assert_eq!(beat["app_version"], "0.39.1");
  // Sessions bound to the device end with it.
  let (_, me) = server.get("/api/v1/auth/me", &member).await;
  let (status, tokens) = server
    .call(
      Method::POST,
      "/api/v1/auth/login",
      None,
      Some(json!({ "email": me["email"], "password": common::PASSWORD, "device_id": id })),
    )
    .await;
  assert_eq!(status, StatusCode::OK);
  let device_token = tokens["access_token"].as_str().unwrap().to_string();
  let (_, mine) = server.get(&devices, &member).await;
  assert_eq!(mine.as_array().unwrap().len(), 1);
  let (_, all) = server.get(&devices, &owner).await;
  assert_eq!(all.as_array().unwrap().len(), 1);
  assert_eq!(
    server.delete(&format!("{devices}/{id}"), &owner).await.0,
    StatusCode::NO_CONTENT
  );
  assert_eq!(
    server.get("/api/v1/auth/me", &device_token).await.0,
    StatusCode::UNAUTHORIZED
  );
  assert_eq!(
    server.get("/api/v1/auth/me", &member).await.0,
    StatusCode::OK
  );
  // Heartbeats are not audited when they succeed.
  let (count,): (i64,) =
    sqlx::query_as("SELECT count(*) FROM audit_log WHERE action = 'device.heartbeat'")
      .fetch_one(&server.db)
      .await
      .unwrap();
  assert_eq!(count, 0);
}

#[tokio::test]
async fn profile_listing_filters_sorts_and_pages() {
  let server = TestServer::start().await;
  let root = server.super_admin().await;
  let (org, owner) = server.org_with_owner(&root).await;
  let profiles = format!("/api/v1/orgs/{org}/profiles");
  let (_, group) = server
    .post(
      &format!("/api/v1/orgs/{org}/groups"),
      &owner,
      json!({ "name": "team" }),
    )
    .await;
  for i in 0..12 {
    let body = json!({
      "name": format!("shop-{i:02}"),
      "browser": if i % 2 == 0 { "wayfern" } else { "camoufox" },
      "tags": if i < 3 { json!(["vip"]) } else { json!([]) },
      "group_id": if i < 5 { group["id"].clone() } else { Value::Null },
      "storage_bytes": i * 10,
    });
    assert_eq!(
      server.post(&profiles, &owner, body).await.0,
      StatusCode::CREATED
    );
  }
  let (_, page) = server
    .get(
      &format!("{profiles}?per_page=5&page=3&sort=name&order=asc"),
      &owner,
    )
    .await;
  assert_eq!(page["total"], 12);
  assert_eq!(page["items"].as_array().unwrap().len(), 2);
  assert_eq!(page["items"][0]["name"], "shop-10");
  let (_, page) = server.get(&format!("{profiles}?tag=vip"), &owner).await;
  assert_eq!(page["total"], 3);
  let (_, page) = server
    .get(&format!("{profiles}?browser=camoufox"), &owner)
    .await;
  assert_eq!(page["total"], 6);
  let (_, page) = server
    .get(
      &format!("{profiles}?group_id={}", group["id"].as_str().unwrap()),
      &owner,
    )
    .await;
  assert_eq!(page["total"], 5);
  let (_, page) = server
    .get(&format!("{profiles}?ungrouped=true&q=shop-1"), &owner)
    .await;
  assert_eq!(page["total"], 2);
  let (_, page) = server
    .get(
      &format!("{profiles}?sort=storage_bytes&order=desc&per_page=1"),
      &owner,
    )
    .await;
  assert_eq!(page["items"][0]["storage_bytes"], 110);
  let (status, _) = server
    .get(&format!("{profiles}?sort=password"), &owner)
    .await;
  assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);
  let (_, page) = server
    .get(
      &format!("{profiles}?q=%27%3B%20DROP%20TABLE%20profiles%3B--"),
      &owner,
    )
    .await;
  assert_eq!(page["total"], 0);
  let (_, page) = server.get(&profiles, &owner).await;
  assert_eq!(page["total"], 12);
}

#[cfg(unix)]
#[tokio::test]
async fn serves_on_a_unix_socket() {
  let (url, pool) = fresh_database().await;
  jft_server::db::migrate(&pool).await.unwrap();
  let state = jft_server::AppState::new(common::test_config(url), pool).unwrap();
  let path = std::env::temp_dir().join(format!("jft-{}.sock", uuid::Uuid::new_v4().simple()));
  let listener = tokio::net::UnixListener::bind(&path).unwrap();
  let (tx, rx) = tokio::sync::oneshot::channel::<()>();
  tokio::spawn(jft_server::serve_unix(listener, state, async {
    let _ = rx.await;
  }));
  let client = reqwest::Client::builder()
    .unix_socket(path.clone())
    .build()
    .unwrap();
  let response = client
    .get("http://localhost/api/v1/ready")
    .send()
    .await
    .unwrap();
  assert_eq!(response.status(), StatusCode::OK);
  let body: Value = client
    .post("http://localhost/api/v1/auth/login")
    .json(&json!({ "email": "a@example.test", "password": "x" }))
    .send()
    .await
    .unwrap()
    .json()
    .await
    .unwrap();
  assert_eq!(error_code(&body), "invalid_credentials");
  let _ = tx.send(());
  let _ = std::fs::remove_file(&path);
}
