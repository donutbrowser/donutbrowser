//! End to end with the real, unmodified donut-sync and an S3 server.
//!
//! Ignored by default because it needs both running pieces:
//!
//! ```sh
//! rclone serve s3 /tmp/jft-s3 --addr 127.0.0.1:8988 --auth-key e2ekey,e2esecret \
//!   --force-path-style --vfs-cache-mode writes &
//! (cd ../donut-sync && cargo build)
//! JFT_E2E_DONUT_SYNC_BIN=../donut-sync/target/debug/donut-sync \
//! JFT_E2E_S3_ENDPOINT=http://127.0.0.1:8988 JFT_E2E_S3_KEY=e2ekey JFT_E2E_S3_SECRET=e2esecret \
//! JFT_E2E_S3_DATA_DIR=/tmp/jft-s3 \
//!   cargo test --test donut_sync_e2e -- --ignored --nocapture
//! ```

mod common;

use std::path::PathBuf;
use std::process::Stdio;
use std::time::Duration;

use common::{BACKEND_KEY, SYNC_PUBLIC_KEY, TestServer};
use reqwest::StatusCode;
use serde_json::{Value, json};
use uuid::Uuid;

struct DonutSync {
  url: String,
  child: tokio::process::Child,
}

impl Drop for DonutSync {
  fn drop(&mut self) {
    let _ = self.child.start_kill();
  }
}

fn env(name: &str) -> String {
  std::env::var(name)
    .unwrap_or_else(|_| panic!("{name} is required for this test (see the file header)"))
}

async fn start_donut_sync(jft_url: &str, bucket: &str) -> DonutSync {
  let port = {
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    listener.local_addr().unwrap().port()
  };
  let workdir = std::env::temp_dir().join(format!("jft-e2e-{}", Uuid::new_v4().simple()));
  std::fs::create_dir_all(&workdir).unwrap();
  let child = tokio::process::Command::new(env("JFT_E2E_DONUT_SYNC_BIN"))
    .current_dir(&workdir)
    .env_clear()
    .env("PATH", std::env::var("PATH").unwrap_or_default())
    .env("PORT", port.to_string())
    // As a deployment holds it: one line with escaped newlines.
    .env(
      "SYNC_JWT_PUBLIC_KEY",
      SYNC_PUBLIC_KEY.trim().replace('\n', "\\n"),
    )
    .env("BACKEND_INTERNAL_URL", jft_url)
    .env("BACKEND_INTERNAL_KEY", BACKEND_KEY)
    .env("S3_ENDPOINT", env("JFT_E2E_S3_ENDPOINT"))
    .env("S3_ACCESS_KEY_ID", env("JFT_E2E_S3_KEY"))
    .env("S3_SECRET_ACCESS_KEY", env("JFT_E2E_S3_SECRET"))
    .env("S3_BUCKET", bucket)
    .env("S3_FORCE_PATH_STYLE", "true")
    .stdout(Stdio::inherit())
    .stderr(Stdio::inherit())
    .spawn()
    .expect("start donut-sync");
  let url = format!("http://127.0.0.1:{port}");
  let http = reqwest::Client::new();
  for _ in 0..100 {
    if let Ok(response) = http.get(format!("{url}/health")).send().await
      && response.status().is_success()
    {
      return DonutSync { url, child };
    }
    tokio::time::sleep(Duration::from_millis(100)).await;
  }
  panic!("donut-sync did not become healthy");
}

struct Device {
  http: reqwest::Client,
  sync_url: String,
  token: String,
}

impl Device {
  async fn call(&self, route: &str, body: Value) -> (StatusCode, Value) {
    let response = self
      .http
      .post(format!("{}/v1/objects/{route}", self.sync_url))
      .bearer_auth(&self.token)
      .json(&body)
      .send()
      .await
      .unwrap();
    let status = response.status();
    (status, response.json().await.unwrap_or(Value::Null))
  }

  /// presign-upload, then the PUT to storage with the signed metadata.
  async fn upload(&self, key: &str, group: Option<&str>, content: &str) -> (StatusCode, Value) {
    let metadata = match group {
      Some(group) => json!({ "updated-at": "1700000000", "group-id": group }),
      None => json!({ "updated-at": "1700000000" }),
    };
    let (status, signed) = self
      .call(
        "presign-upload",
        json!({ "key": key, "metadata": metadata }),
      )
      .await;
    if status != StatusCode::OK {
      return (status, signed);
    }
    let mut put = self
      .http
      .put(signed["url"].as_str().unwrap())
      .body(content.to_string());
    if let Some(headers) = signed["metadata"].as_object() {
      for (name, value) in headers {
        put = put.header(format!("x-amz-meta-{name}"), value.as_str().unwrap());
      }
    }
    let stored = put.send().await.unwrap();
    assert!(
      stored.status().is_success(),
      "storage PUT failed: {}",
      stored.status()
    );
    (status, signed)
  }

  async fn keys(&self, prefix: &str) -> Vec<String> {
    let (status, body) = self.call("list", json!({ "prefix": prefix })).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    body["objects"]
      .as_array()
      .unwrap()
      .iter()
      .map(|o| o["key"].as_str().unwrap().to_string())
      .collect()
  }
}

async fn device(server: &TestServer, sync_url: &str, user_token: &str) -> Device {
  let (status, issued) = server
    .post("/api/v1/sync/token", user_token, json!({}))
    .await;
  assert_eq!(status, StatusCode::OK, "{issued}");
  Device {
    http: reqwest::Client::new(),
    sync_url: sync_url.to_string(),
    token: issued["token"].as_str().unwrap().to_string(),
  }
}

#[tokio::test]
#[ignore = "needs a donut-sync binary and an S3 server; see the file header"]
async fn donut_sync_authorizes_jft_users() {
  // TCP: donut-sync calls this server's team-scope endpoint.
  let server = TestServer::start_at(|_, _| {}).await;
  let bucket = format!("jft-e2e-{}", &Uuid::new_v4().simple().to_string()[..12]);
  let sync = start_donut_sync(&server.url, &bucket).await;

  let root = server.super_admin().await;
  let (org, owner) = server.org_with_owner(&root).await;
  server.set_org_quota(&root, org, "profiles", 2).await;
  let groups = format!("/api/v1/orgs/{org}/groups");
  let (_, g1) = server
    .post(
      &groups,
      &owner,
      json!({ "name": "one", "external_id": "desk-g1" }),
    )
    .await;
  server
    .post(
      &groups,
      &owner,
      json!({ "name": "two", "external_id": "desk-g2" }),
    )
    .await;
  let (_, manager) = server.member(org, &owner, "manager").await;
  let (operator_id, operator) = server.member(org, &owner, "operator").await;
  let (limited_id, limited) = server.member(org, &owner, "manager").await;
  let (reader_id, reader) = server.member(org, &owner, "read_only").await;
  let _ = g1;
  // The limited manager reaches only group two.
  let (_, g2_list) = server.get(&groups, &owner).await;
  let g2 = g2_list
    .as_array()
    .unwrap()
    .iter()
    .find(|g| g["external_id"] == "desk-g2")
    .unwrap()["id"]
    .clone();
  server
    .put(
      &format!("/api/v1/orgs/{org}/users/{limited_id}/groups"),
      &owner,
      json!({ "group_ids": [g2] }),
    )
    .await;

  let owner_device = device(&server, &sync.url, &owner).await;
  let manager_device = device(&server, &sync.url, &manager).await;
  let operator_device = device(&server, &sync.url, &operator).await;
  let limited_device = device(&server, &sync.url, &limited).await;
  let reader_device = device(&server, &sync.url, &reader).await;

  // The owner writes a profile in group one; it lands in the organization's namespace.
  assert_eq!(
    owner_device
      .upload("profiles/p1/metadata.json", Some("desk-g1"), "{}")
      .await
      .0,
    StatusCode::OK
  );
  assert_eq!(
    owner_device
      .upload("profiles/p1/files/a.txt", None, "a")
      .await
      .0,
    StatusCode::OK
  );
  if let Ok(data_dir) = std::env::var("JFT_E2E_S3_DATA_DIR") {
    let stored = PathBuf::from(data_dir)
      .join(&bucket)
      .join(format!("users/{org}/profiles/p1/metadata.json"));
    // rclone's VFS writes back after a short delay.
    for _ in 0..100 {
      if stored.exists() {
        break;
      }
      tokio::time::sleep(Duration::from_millis(100)).await;
    }
    assert!(stored.exists(), "expected {}", stored.display());
    println!("verified object on disk: {}", stored.display());
  }

  // Another member of the organization sees the same objects.
  let keys = manager_device.keys("profiles/").await;
  assert!(
    keys.contains(&"profiles/p1/metadata.json".to_string()),
    "{keys:?}"
  );
  assert!(keys.contains(&"profiles/p1/files/a.txt".to_string()));

  // An operator is a launcher: session files yes, settings no.
  let (status, body) = operator_device
    .upload("profiles/p1/metadata.json", Some("desk-g1"), "{}")
    .await;
  assert_eq!(status, StatusCode::FORBIDDEN, "{body}");
  assert_eq!(body["code"], "TEAM_ROLE_READ_ONLY");
  assert_eq!(
    operator_device
      .upload("profiles/p1/files/b.txt", None, "b")
      .await
      .0,
    StatusCode::OK
  );

  // A member limited to group two does not see group one's profile.
  let keys = limited_device.keys("profiles/").await;
  assert!(keys.is_empty(), "{keys:?}");
  let (status, _) = limited_device
    .upload("profiles/p9/metadata.json", Some("desk-g1"), "{}")
    .await;
  assert_eq!(status, StatusCode::FORBIDDEN);

  // The organization's profile limit (2) holds in donut-sync too.
  assert_eq!(
    owner_device
      .upload("profiles/p2/metadata.json", Some("desk-g1"), "{}")
      .await
      .0,
    StatusCode::OK
  );
  let (status, body) = owner_device
    .upload("profiles/p3/metadata.json", Some("desk-g1"), "{}")
    .await;
  assert_eq!(status, StatusCode::FORBIDDEN, "{body}");
  assert!(
    body["message"]
      .as_str()
      .unwrap_or("")
      .contains("Profile limit reached (2)"),
    "{body}"
  );

  // donut-sync reports the namespace's profile count back. It counts what is
  // stored when a profile key is presigned, so one more write counts p2.
  assert_eq!(
    owner_device
      .upload("profiles/p2/files/x.txt", None, "x")
      .await
      .0,
    StatusCode::OK
  );
  let mut reported = Value::Null;
  for _ in 0..50 {
    let (_, organization) = server.get(&format!("/api/v1/orgs/{org}"), &owner).await;
    reported = organization["synced_profile_count"].clone();
    if reported == 2 {
      break;
    }
    tokio::time::sleep(Duration::from_millis(100)).await;
  }
  assert_eq!(reported, 2);

  // A well-formed token signed by another key is refused.
  let (_, me) = server.get("/api/v1/auth/me", &owner).await;
  let other_key =
    jft_server::auth::tokens::SyncSigner::from_pem(include_str!("fixtures/test-idp-private.pem"))
      .unwrap();
  let now = jsonwebtoken::get_current_timestamp();
  let forged_token = other_key
    .sign(&jft_server::auth::tokens::SyncClaims {
      sub: me["id"].as_str().unwrap().to_string(),
      scope: "sync".to_string(),
      prefix: format!("users/{org}/"),
      profile_limit: 0,
      iat: now,
      nbf: now,
      exp: now + 300,
      iss: "attacker".to_string(),
      jti: Uuid::new_v4(),
      org: None,
      device: None,
    })
    .unwrap();
  let forged = Device {
    http: reqwest::Client::new(),
    sync_url: sync.url.clone(),
    token: forged_token,
  };
  assert_eq!(
    forged
      .call("list", json!({ "prefix": "profiles/" }))
      .await
      .0,
    StatusCode::UNAUTHORIZED
  );

  // Disabling a member cuts them off from the organization's data while their
  // token is still valid: at once for a member donut-sync has not cached...
  server
    .patch(
      &format!("/api/v1/orgs/{org}/users/{reader_id}"),
      &owner,
      json!({ "is_active": false }),
    )
    .await;
  assert!(reader_device.keys("profiles/").await.is_empty());
  // ...and within donut-sync's 30 s team-scope cache for one it has.
  assert!(!operator_device.keys("profiles/").await.is_empty());
  server
    .patch(
      &format!("/api/v1/orgs/{org}/users/{operator_id}"),
      &owner,
      json!({ "is_active": false }),
    )
    .await;
  tokio::time::sleep(Duration::from_secs(31)).await;
  let keys = operator_device.keys("profiles/").await;
  assert!(keys.is_empty(), "still sees {keys:?}");
  println!("donut-sync e2e passed: org={org} bucket={bucket}");
}
