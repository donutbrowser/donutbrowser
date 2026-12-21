//! Quotas are enforced on the server, inside transactions, also under
//! concurrent requests.

mod common;

use std::time::Duration;

use common::{TestServer, error_code};
use reqwest::StatusCode;
use serde_json::json;

#[tokio::test]
async fn org_limit_50_refuses_the_51st_profile_and_cannot_be_raised_by_the_org() {
  let server = TestServer::start().await;
  let root = server.super_admin().await;
  let (org, owner) = server.org_with_owner(&root).await;
  server.set_org_quota(&root, org, "profiles", 50).await;
  for i in 0..50 {
    let (status, body) = server.create_profile(org, &owner, &format!("p{i}")).await;
    assert_eq!(status, StatusCode::CREATED, "profile {i}: {body}");
  }
  let (status, body) = server.create_profile(org, &owner, "p50").await;
  assert_eq!(status, StatusCode::FORBIDDEN);
  assert_eq!(error_code(&body), "quota_exceeded");
  assert_eq!(body["error"]["details"]["limit"], 50);
  assert_eq!(body["error"]["details"]["usage"], 50);
  assert_eq!(body["error"]["details"]["scope"], "org");

  // The organization cannot raise its own limit...
  let quotas = format!("/api/v1/orgs/{org}/quotas");
  let (status, _) = server
    .put(
      &quotas,
      &owner,
      json!({ "scope": "org", "kind": "profiles", "limit": 100 }),
    )
    .await;
  assert_eq!(status, StatusCode::FORBIDDEN);
  // ...nor subdivide above it.
  let (_, me) = server.get("/api/v1/auth/me", &owner).await;
  let (status, body) = server
    .put(
      &quotas,
      &owner,
      json!({ "scope": "user", "scope_id": me["id"], "kind": "profiles", "limit": 51 }),
    )
    .await;
  assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY, "{body}");
  let (status, _) = server
    .put(
      &quotas,
      &owner,
      json!({ "scope": "user", "scope_id": me["id"], "kind": "profiles", "limit": 50 }),
    )
    .await;
  assert_eq!(status, StatusCode::OK);
  assert_eq!(
    server.create_profile(org, &owner, "still-no").await.0,
    StatusCode::FORBIDDEN
  );

  let (_, usage) = server
    .get(&format!("/api/v1/orgs/{org}/usage"), &owner)
    .await;
  let line = usage
    .as_array()
    .unwrap()
    .iter()
    .find(|l| l["kind"] == "profiles")
    .unwrap();
  assert_eq!(line["limit"], 50);
  assert_eq!(line["usage"], 50);

  // The super administrator can raise it; the owner's own user limit still holds.
  server.set_org_quota(&root, org, "profiles", 51).await;
  let (status, body) = server.create_profile(org, &owner, "p51").await;
  assert_eq!(status, StatusCode::FORBIDDEN);
  assert_eq!(body["error"]["details"]["scope"], "user");
  let (_, quotas_list) = server.get(&quotas, &owner).await;
  let user_quota = quotas_list
    .as_array()
    .unwrap()
    .iter()
    .find(|q| q["scope"] == "user")
    .unwrap()["id"]
    .as_str()
    .unwrap()
    .to_string();
  assert_eq!(
    server
      .delete(&format!("{quotas}/{user_quota}"), &owner)
      .await
      .0,
    StatusCode::NO_CONTENT
  );
  assert_eq!(
    server.create_profile(org, &owner, "p51").await.0,
    StatusCode::CREATED
  );
}

#[tokio::test]
async fn concurrent_creates_never_exceed_the_limit() {
  let server = TestServer::start().await;
  let root = server.super_admin().await;
  let (org, owner) = server.org_with_owner(&root).await;
  server.set_org_quota(&root, org, "profiles", 50).await;
  let mut handles = Vec::new();
  for i in 0..80 {
    let http = server.http.clone();
    let url = format!("{}/api/v1/orgs/{org}/profiles", server.url);
    let token = owner.clone();
    handles.push(tokio::spawn(async move {
      http
        .post(url)
        .bearer_auth(token)
        .json(&json!({ "name": format!("race{i}") }))
        .send()
        .await
        .unwrap()
        .status()
    }));
  }
  let mut created = 0;
  let mut refused = 0;
  for handle in handles {
    match handle.await.unwrap() {
      StatusCode::CREATED => created += 1,
      StatusCode::FORBIDDEN => refused += 1,
      other => panic!("unexpected status {other}"),
    }
  }
  assert_eq!((created, refused), (50, 30));
  let (count,): (i64,) = sqlx::query_as("SELECT count(*) FROM profiles WHERE org_id = $1")
    .bind(org)
    .fetch_one(&server.db)
    .await
    .unwrap();
  assert_eq!(count, 50);
}

#[tokio::test]
async fn concurrent_launch_quota_and_lease_expiry() {
  let server = TestServer::start_with(|c| c.lease_ttl = Duration::from_secs(4)).await;
  let root = server.super_admin().await;
  let (org, owner) = server.org_with_owner(&root).await;
  server
    .set_org_quota(&root, org, "concurrent_profiles", 2)
    .await;
  let mut ids = Vec::new();
  for i in 0..3 {
    let (_, p) = server.create_profile(org, &owner, &format!("run{i}")).await;
    ids.push(p["id"].as_str().unwrap().to_string());
  }
  let launch = |id: &str| format!("/api/v1/orgs/{org}/profiles/{id}/launch");
  let (status, first) = server.post(&launch(&ids[0]), &owner, json!({})).await;
  assert_eq!(status, StatusCode::CREATED);
  assert_eq!(
    server.post(&launch(&ids[0]), &owner, json!({})).await.0,
    StatusCode::CONFLICT
  );
  assert_eq!(
    server.post(&launch(&ids[1]), &owner, json!({})).await.0,
    StatusCode::CREATED
  );
  let (status, body) = server.post(&launch(&ids[2]), &owner, json!({})).await;
  assert_eq!(status, StatusCode::FORBIDDEN);
  assert_eq!(body["error"]["details"]["kind"], "concurrent_profiles");

  // Stopping frees a slot.
  let (status, _) = server
    .post(
      &format!("/api/v1/orgs/{org}/profiles/{}/stop", ids[0]),
      &owner,
      json!({ "launch_id": first["id"] }),
    )
    .await;
  assert_eq!(status, StatusCode::OK);
  assert_eq!(
    server.post(&launch(&ids[2]), &owner, json!({})).await.0,
    StatusCode::CREATED
  );
  let (_, running) = server
    .get(&format!("/api/v1/orgs/{org}/launches"), &owner)
    .await;
  assert_eq!(running.as_array().unwrap().len(), 2);

  // A lease whose heartbeat stops expires (TTL 4 s here) and frees its slot.
  tokio::time::sleep(Duration::from_millis(4200)).await;
  let (_, running) = server
    .get(&format!("/api/v1/orgs/{org}/launches"), &owner)
    .await;
  assert_eq!(running.as_array().unwrap().len(), 0);
  assert_eq!(
    server.post(&launch(&ids[0]), &owner, json!({})).await.0,
    StatusCode::CREATED
  );
}

#[tokio::test]
async fn heartbeat_keeps_a_lease_alive() {
  let server = TestServer::start_with(|c| c.lease_ttl = Duration::from_secs(2)).await;
  let root = server.super_admin().await;
  let (org, owner) = server.org_with_owner(&root).await;
  let (_, p) = server.create_profile(org, &owner, "hb").await;
  let base = format!("/api/v1/orgs/{org}/profiles/{}", p["id"].as_str().unwrap());
  let (_, launch) = server
    .post(&format!("{base}/launch"), &owner, json!({}))
    .await;
  for _ in 0..3 {
    tokio::time::sleep(Duration::from_millis(1000)).await;
    let (status, _) = server
      .post(
        &format!("{base}/heartbeat"),
        &owner,
        json!({ "launch_id": launch["id"] }),
      )
      .await;
    assert_eq!(status, StatusCode::OK);
  }
  let (_, profile) = server.get(&base, &owner).await;
  assert_eq!(profile["running"], true);
}

#[tokio::test]
async fn user_group_and_device_level_limits() {
  let server = TestServer::start().await;
  let root = server.super_admin().await;
  let (org, owner) = server.org_with_owner(&root).await;
  let (manager, manager_token) = server.member(org, &owner, "manager").await;
  let quotas = format!("/api/v1/orgs/{org}/quotas");

  // User level.
  let (status, _) = server
    .put(
      &quotas,
      &owner,
      json!({ "scope": "user", "scope_id": manager, "kind": "profiles", "limit": 1 }),
    )
    .await;
  assert_eq!(status, StatusCode::OK);
  assert_eq!(
    server.create_profile(org, &manager_token, "a").await.0,
    StatusCode::CREATED
  );
  let (status, body) = server.create_profile(org, &manager_token, "b").await;
  assert_eq!(status, StatusCode::FORBIDDEN);
  assert_eq!(body["error"]["details"]["scope"], "user");
  assert_eq!(
    server
      .create_profile(org, &owner, "owner-unaffected")
      .await
      .0,
    StatusCode::CREATED
  );

  // Group level.
  let (_, group) = server
    .post(
      &format!("/api/v1/orgs/{org}/groups"),
      &owner,
      json!({ "name": "g" }),
    )
    .await;
  let (status, _) = server
    .put(
      &quotas,
      &owner,
      json!({ "scope": "group", "scope_id": group["id"], "kind": "profiles", "limit": 1 }),
    )
    .await;
  assert_eq!(status, StatusCode::OK);
  let profiles = format!("/api/v1/orgs/{org}/profiles");
  assert_eq!(
    server
      .post(
        &profiles,
        &owner,
        json!({ "name": "g1", "group_id": group["id"] })
      )
      .await
      .0,
    StatusCode::CREATED
  );
  let (status, body) = server
    .post(
      &profiles,
      &owner,
      json!({ "name": "g2", "group_id": group["id"] }),
    )
    .await;
  assert_eq!(status, StatusCode::FORBIDDEN);
  assert_eq!(body["error"]["details"]["scope"], "group");
  // Moving a profile into the full group is refused too.
  let (_, loose) = server.create_profile(org, &owner, "loose").await;
  let (status, _) = server
    .patch(
      &format!("{profiles}/{}", loose["id"].as_str().unwrap()),
      &owner,
      json!({ "group_id": group["id"] }),
    )
    .await;
  assert_eq!(status, StatusCode::FORBIDDEN);

  // Devices per user.
  let (status, _) = server
    .put(
      &quotas,
      &owner,
      json!({ "scope": "user", "scope_id": manager, "kind": "devices", "limit": 1 }),
    )
    .await;
  assert_eq!(status, StatusCode::OK);
  let devices = format!("/api/v1/orgs/{org}/devices");
  let (status, device) = server
    .post(
      &devices,
      &manager_token,
      json!({ "name": "laptop", "platform": "macos" }),
    )
    .await;
  assert_eq!(status, StatusCode::CREATED);
  assert_eq!(
    server
      .post(&devices, &manager_token, json!({ "name": "second" }))
      .await
      .0,
    StatusCode::FORBIDDEN
  );

  // Concurrent launches per device.
  let (status, _) = server
    .put(&quotas, &owner, json!({ "scope": "device", "scope_id": device["id"], "kind": "concurrent_profiles", "limit": 1 }))
    .await;
  assert_eq!(status, StatusCode::OK);
  let (_, a) = server.create_profile(org, &owner, "d1").await;
  let (_, b) = server.create_profile(org, &owner, "d2").await;
  let launch = |p: &serde_json::Value| format!("{profiles}/{}/launch", p["id"].as_str().unwrap());
  assert_eq!(
    server
      .post(
        &launch(&a),
        &manager_token,
        json!({ "device_id": device["id"] })
      )
      .await
      .0,
    StatusCode::CREATED
  );
  let (status, body) = server
    .post(
      &launch(&b),
      &manager_token,
      json!({ "device_id": device["id"] }),
    )
    .await;
  assert_eq!(status, StatusCode::FORBIDDEN);
  assert_eq!(body["error"]["details"]["scope"], "device");

  // A kind that does not exist at a level is refused.
  let (status, _) = server
    .put(
      &quotas,
      &owner,
      json!({ "scope": "group", "scope_id": group["id"], "kind": "users", "limit": 1 }),
    )
    .await;
  assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);
}

#[tokio::test]
async fn users_network_storage_and_task_quotas() {
  let server = TestServer::start().await;
  let root = server.super_admin().await;
  let (org, owner) = server.org_with_owner(&root).await;
  // The owner already counts as one user.
  server.set_org_quota(&root, org, "users", 2).await;
  server.member(org, &owner, "read_only").await;
  let (status, body) = server
    .post(
      &format!("/api/v1/orgs/{org}/users"),
      &owner,
      json!({ "email": "third@example.test", "password": common::PASSWORD, "role": "read_only" }),
    )
    .await;
  assert_eq!(status, StatusCode::FORBIDDEN);
  assert_eq!(body["error"]["details"]["kind"], "users");

  server
    .set_org_quota(&root, org, "network_connections", 1)
    .await;
  let network = format!("/api/v1/orgs/{org}/network-connections");
  assert_eq!(
    server
      .post(&network, &owner, json!({ "name": "a", "kind": "http" }))
      .await
      .0,
    StatusCode::CREATED
  );
  assert_eq!(
    server
      .post(&network, &owner, json!({ "name": "b", "kind": "http" }))
      .await
      .0,
    StatusCode::FORBIDDEN
  );
  // Secrets are refused, not silently dropped.
  let (status, _) = server
    .post(
      &network,
      &root,
      json!({ "name": "c", "kind": "http", "password": "hunter2" }),
    )
    .await;
  assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);

  server
    .set_org_quota(&root, org, "storage_bytes", 1000)
    .await;
  let profiles = format!("/api/v1/orgs/{org}/profiles");
  let (status, big) = server
    .post(
      &profiles,
      &owner,
      json!({ "name": "big", "storage_bytes": 900 }),
    )
    .await;
  assert_eq!(status, StatusCode::CREATED);
  assert_eq!(
    server
      .post(
        &profiles,
        &owner,
        json!({ "name": "more", "storage_bytes": 200 })
      )
      .await
      .0,
    StatusCode::FORBIDDEN
  );
  let (status, _) = server
    .patch(
      &format!("{profiles}/{}", big["id"].as_str().unwrap()),
      &owner,
      json!({ "storage_bytes": 1001 }),
    )
    .await;
  assert_eq!(status, StatusCode::FORBIDDEN);

  server.set_org_quota(&root, org, "parallel_tasks", 1).await;
  let tasks = format!("/api/v1/orgs/{org}/tasks");
  let (status, task) = server
    .post(&tasks, &owner, json!({ "name": "batch" }))
    .await;
  assert_eq!(status, StatusCode::CREATED);
  assert_eq!(
    server
      .post(&tasks, &owner, json!({ "name": "second" }))
      .await
      .0,
    StatusCode::FORBIDDEN
  );
  let (status, _) = server
    .post(
      &format!("{tasks}/{}/finish", task["id"].as_str().unwrap()),
      &owner,
      json!({ "status": "succeeded" }),
    )
    .await;
  assert_eq!(status, StatusCode::OK);
  assert_eq!(
    server
      .post(&tasks, &owner, json!({ "name": "third" }))
      .await
      .0,
    StatusCode::CREATED
  );
}
