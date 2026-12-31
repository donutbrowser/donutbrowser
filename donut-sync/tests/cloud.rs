//! Donut's own deployment: RS256 sync tokens, team scope from the backend,
//! the plan's profile limit, and the backend's cleanup.

mod common;

use aws_lc_rs::rand::SystemRandom;
use aws_lc_rs::signature::{RSA_PKCS1_SHA256, RsaKeyPair};
use base64::Engine;
use common::{Mock, Server, StorageRequest, bucket, http, post};
use donut_sync::store::Store;
use serde_json::{Value, json};

const PRIVATE_KEY: &str = include_str!("fixtures/test-jwt-private.pem");
const PUBLIC_KEY: &str = include_str!("fixtures/test-jwt-public.pem");
const INTERNAL_KEY: &str = "test-internal-key";

fn now() -> i64 {
  donut_sync::time::now_ms() / 1000
}

fn sign(claims: Value) -> String {
  let b64 = |v: Value| base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(v.to_string());
  let input = format!(
    "{}.{}",
    b64(json!({ "alg": "RS256", "typ": "JWT" })),
    b64(claims)
  );
  let der = donut_sync::jwt::pem_decode(PRIVATE_KEY).unwrap().1;
  let pair = RsaKeyPair::from_pkcs8(&der).unwrap();
  let mut signature = vec![0; pair.public_modulus_len()];
  pair
    .sign(
      &RSA_PKCS1_SHA256,
      &SystemRandom::new(),
      input.as_bytes(),
      &mut signature,
    )
    .unwrap();
  format!(
    "{input}.{}",
    base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(signature)
  )
}

fn sync_token(sub: &str, limit: u32) -> String {
  sign(json!({
    "sub": sub, "prefix": format!("users/{sub}/"), "profileLimit": limit,
    "scope": "sync", "exp": now() + 300,
  }))
}

async fn start(run: &str) -> (Server, Mock) {
  start_on(run, &bucket("cloud")).await
}

async fn start_on(run: &str, bucket: &str) -> (Server, Mock) {
  let owner = format!("owner-{run}");
  let restarting = std::sync::atomic::AtomicU32::new(3);
  let backend = Mock::start(move |path, body| match path {
    "/api/auth/internal/team-scope" => match body["userId"].as_str() {
      Some(user) if user.starts_with("launcher") => (
        200,
        json!({ "ownerId": owner, "teamId": "t1", "teamProfileLimit": 0, "role": "launcher" }).to_string(),
      ),
      Some(user) if user.starts_with("limited") => (
        200,
        json!({ "ownerId": owner, "teamId": "t1", "teamProfileLimit": 0, "role": "member", "groupIds": ["g1"] })
          .to_string(),
      ),
      Some(user) if user.starts_with("ruled") => (
        200,
        json!({
          "ownerId": owner, "teamId": "t1", "teamProfileLimit": 0, "role": "member", "groupIds": null,
          "rules": [{ "scope": "group", "id": "g1", "allow": [], "deny": ["start", "edit"] }],
        })
        .to_string(),
      ),
      Some(user) if user.starts_with("broken") => (500, "boom".to_string()),
      Some(user) if user.starts_with("early") => {
        use std::sync::atomic::Ordering;
        if restarting.try_update(Ordering::SeqCst, Ordering::SeqCst, |n| n.checked_sub(1)).is_ok() {
          return (502, "starting".to_string());
        }
        (200, json!({ "ownerId": owner, "teamId": "t1", "teamProfileLimit": 0, "role": "member" }).to_string())
      }
      _ => (200, String::new()),
    },
    "/api/auth/internal/new-profiles" => match body["accountId"].as_str() {
      Some(user) if user.starts_with("poor") => {
        (402, json!({ "code": "NO_CREDITS", "message": "none left" }).to_string())
      }
      Some(user) if user.starts_with("older") => (404, json!({ "statusCode": 404 }).to_string()),
      Some(user) if user.starts_with("down") => (502, "starting".to_string()),
      _ => (200, "{}".to_string()),
    },
    _ => (200, "{}".to_string()),
  })
  .await;
  // The key with escaped newlines, as a deployment's env var holds it.
  let escaped = PUBLIC_KEY.replace('\n', "\\n");
  let server = Server::start(
    bucket,
    &[
      ("SYNC_TOKEN", None),
      ("SYNC_JWT_PUBLIC_KEY", Some(&escaped)),
      ("BACKEND_INTERNAL_URL", Some(&backend.url)),
      ("BACKEND_INTERNAL_KEY", Some("backend-key")),
      ("INTERNAL_KEY", Some(INTERNAL_KEY)),
    ],
  )
  .await;
  (server, backend)
}

async fn put(
  client: &reqwest::Client,
  server: &Server,
  token: &str,
  key: &str,
  metadata: Value,
) -> (u16, Value) {
  let (status, out) = post(
    client,
    &format!("{}/v1/objects/presign-upload", server.url),
    Some(token),
    json!({ "key": key, "contentType": "application/json", "metadata": metadata }),
  )
  .await;
  if status == 200 {
    let mut request = client
      .put(out["url"].as_str().unwrap())
      .header("content-type", "application/json")
      .body("{}");
    for (name, value) in out["metadata"].as_object().into_iter().flatten() {
      request = request.header(format!("x-amz-meta-{name}"), value.as_str().unwrap());
    }
    let stored = request.send_to_storage().await;
    let status = stored.status();
    assert!(
      status.is_success(),
      "PUT {key}: {status} {}",
      stored.text().await.unwrap()
    );
  }
  (status, out)
}

#[tokio::test]
async fn sync_tokens_scope_requests_and_apply_the_plan() {
  let run = uuid::Uuid::new_v4().simple().to_string()[..8].to_string();
  let (server, backend) = start(&run).await;
  let client = http();
  let user = format!("solo-{run}");
  let token = sync_token(&user, 2);

  let ready: Value = client
    .get(format!("{}/readyz", server.url))
    .send()
    .await
    .unwrap()
    .json()
    .await
    .unwrap();
  assert_eq!(ready, json!({ "status": "ready", "s3": true }));

  // Refused tokens: wrong scope, expired, not yet valid, over-broad prefix.
  for refused in [
    sign(json!({ "sub": user, "scope": "agent", "exp": now() + 300 })),
    sign(json!({ "sub": user, "scope": "sync", "exp": now() - 10 })),
    sign(json!({ "sub": user, "scope": "sync", "nbf": now() + 100 })),
    sign(json!({ "sub": user, "scope": "sync", "prefix": "users/" })),
  ] {
    let (status, body) = post(
      &client,
      &format!("{}/v1/objects/stat", server.url),
      Some(&refused),
      json!({ "key": "k" }),
    )
    .await;
    assert_eq!(status, 401, "{body}");
  }

  assert_eq!(
    put(
      &client,
      &server,
      &token,
      "profiles/p1/metadata.json",
      json!(null)
    )
    .await
    .0,
    200
  );
  assert_eq!(
    put(
      &client,
      &server,
      &token,
      "profiles/p2/metadata.json",
      json!(null)
    )
    .await
    .0,
    200
  );
  let (status, body) = put(
    &client,
    &server,
    &token,
    "profiles/p3/metadata.json",
    json!(null),
  )
  .await;
  assert_eq!(status, 403);
  assert_eq!(
    body,
    json!({
      "message": "Profile limit reached (2). Upgrade your plan for more profiles.",
      "error": "Forbidden",
      "statusCode": 403,
    })
  );
  // Stored profiles and settings keep syncing at the limit.
  assert_eq!(
    put(
      &client,
      &server,
      &token,
      "profiles/p1/files/Default/Cookies",
      json!(null)
    )
    .await
    .0,
    200
  );
  assert_eq!(
    put(&client, &server, &token, "proxies/x.json", json!(null))
      .await
      .0,
    200
  );

  let (_, list) = post(
    &client,
    &format!("{}/v1/objects/list", server.url),
    Some(&token),
    json!({ "prefix": "profiles/" }),
  )
  .await;
  assert_eq!(list["objects"].as_array().unwrap().len(), 3);
  assert!(
    list["objects"][0]["key"]
      .as_str()
      .unwrap()
      .starts_with("profiles/")
  );

  // While the backend cannot say whose namespace it is, the request waits,
  // then is refused.
  let broken = sync_token(&format!("broken-{run}"), 0);
  let (status, _) = post(
    &client,
    &format!("{}/v1/objects/list", server.url),
    Some(&broken),
    json!({ "prefix": "" }),
  )
  .await;
  assert_eq!(status, 503);

  // The requests of a sync share one count of the account's profiles.
  tokio::time::sleep(std::time::Duration::from_secs(6)).await;
  let reports = backend.calls_to("/api/auth/internal/profile-usage");
  assert!(
    (1..=4).contains(&reports.len()),
    "{} reports",
    reports.len()
  );
  assert!(reports.iter().all(|r| r["userId"] == user));
}

#[tokio::test]
async fn team_roles_and_groups_guard_the_owner_namespace() {
  let run = uuid::Uuid::new_v4().simple().to_string()[..8].to_string();
  let (server, _backend) = start(&run).await;
  let client = http();
  let owner = sync_token(&format!("owner-{run}"), 0);
  put(
    &client,
    &server,
    &owner,
    "profiles/p1/metadata.json",
    json!({ "group-id": "g1" }),
  )
  .await;
  put(
    &client,
    &server,
    &owner,
    "profiles/p1/manifest.json",
    json!(null),
  )
  .await;
  put(
    &client,
    &server,
    &owner,
    "profiles/p2/metadata.json",
    json!({ "group-id": "g2" }),
  )
  .await;
  put(
    &client,
    &server,
    &owner,
    "profiles/p2/manifest.json",
    json!(null),
  )
  .await;
  put(&client, &server, &owner, "groups/g2.json", json!(null)).await;

  let launcher = sync_token(&format!("launcher-{run}"), 0);
  assert_eq!(
    put(
      &client,
      &server,
      &launcher,
      "profiles/p1/files/Default/Cookies",
      json!(null)
    )
    .await
    .0,
    200
  );
  let (status, body) = put(
    &client,
    &server,
    &launcher,
    "profiles/p1/metadata.json",
    json!(null),
  )
  .await;
  assert_eq!(status, 403);
  assert_eq!(
    body,
    json!({ "code": "TEAM_ROLE_READ_ONLY", "message": "This team role can run profiles but not change them" })
  );

  let limited = sync_token(&format!("limited-{run}"), 0);
  let (_, list) = post(
    &client,
    &format!("{}/v1/objects/list", server.url),
    Some(&limited),
    json!({ "prefix": "" }),
  )
  .await;
  let keys: Vec<&str> = list["objects"]
    .as_array()
    .unwrap()
    .iter()
    .map(|o| o["key"].as_str().unwrap())
    .collect();
  assert!(keys.contains(&"profiles/p1/manifest.json"));
  assert!(!keys.iter().any(|k| k.starts_with("profiles/p2/")));
  assert!(!keys.contains(&"groups/g2.json"));
  let (status, body) = post(
    &client,
    &format!("{}/v1/objects/stat", server.url),
    Some(&limited),
    json!({ "key": "profiles/p2/manifest.json" }),
  )
  .await;
  assert_eq!(status, 403);
  assert_eq!(body["code"], "TEAM_GROUP_ACCESS_DENIED");
}

#[tokio::test]
async fn a_member_is_held_to_the_rules_and_the_backend_can_ask() {
  let run = uuid::Uuid::new_v4().simple().to_string()[..8].to_string();
  let (server, _backend) = start(&run).await;
  let client = http();
  let owner = sync_token(&format!("owner-{run}"), 0);
  for (id, group) in [("p1", "g1"), ("p2", "g2")] {
    for (path, metadata) in [
      ("metadata.json", json!({ "group-id": group })),
      ("files/Default/Cookies", json!(null)),
    ] {
      let key = format!("profiles/{id}/{path}");
      put(&client, &server, &owner, &key, metadata).await;
    }
  }
  let user = format!("ruled-{run}");
  let ruled = sync_token(&user, 0);
  let download = async |key: &str| {
    let url = format!("{}/v1/objects/presign-download", server.url);
    post(&client, &url, Some(&ruled), json!({ "key": key })).await
  };
  let (status, body) = download("profiles/p1/files/Default/Cookies").await;
  assert_eq!(
    (status, &body["code"], &body["right"]),
    (403, &json!("TEAM_RIGHT_DENIED"), &json!("start"))
  );
  assert_eq!(download("profiles/p1/metadata.json").await.0, 200);
  assert_eq!(download("profiles/p2/files/Default/Cookies").await.0, 200);
  let edit = async |id: &str, group: &str| {
    let key = format!("profiles/{id}/metadata.json");
    put(&client, &server, &ruled, &key, json!({ "group-id": group }))
      .await
      .0
  };
  assert_eq!(edit("p1", "g1").await, 403);
  assert_eq!(edit("p2", "g2").await, 200);

  let ask = async |key: Option<&str>, body: Value| {
    let mut request = client
      .post(format!("{}/v1/internal/team-right", server.url))
      .json(&body);
    if let Some(key) = key {
      request = request.header("x-internal-key", key);
    }
    let response = request.send().await.unwrap();
    let status = response.status().as_u16();
    (status, response.json::<Value>().await.unwrap())
  };
  let start_of =
    |user: &str, id: &str| json!({ "userId": user, "profileId": id, "right": "start" });
  assert_eq!(ask(None, start_of(&user, "p1")).await.0, 401);
  for (user, id, allowed) in [
    (user.as_str(), "p1", false),
    (user.as_str(), "p2", true),
    (format!("owner-{run}").as_str(), "p1", true),
  ] {
    let answer = ask(Some(INTERNAL_KEY), start_of(user, id)).await;
    assert_eq!(answer, (200, json!({ "allowed": allowed })), "{user} {id}");
  }
  for wrong in [
    json!({ "userId": "a/b", "profileId": "p1", "right": "start" }),
    json!({ "userId": "u", "profileId": "p1", "right": "fly" }),
  ] {
    assert_eq!(ask(Some(INTERNAL_KEY), wrong).await.0, 400);
  }
}

#[tokio::test]
async fn a_profile_that_changed_its_group_follows_the_new_rules_at_once() {
  let run = uuid::Uuid::new_v4().simple().to_string()[..8].to_string();
  let (server, _backend) = start(&run).await;
  let client = http();
  let owner = sync_token(&format!("owner-{run}"), 0);
  let user = format!("ruled-{run}");
  let ruled = sync_token(&user, 0);
  let key = "profiles/p1/metadata.json";
  for (group, allowed) in [("g2", true), ("g1", false), ("g2", true), ("g1", false)] {
    let moved = put(&client, &server, &owner, key, json!({ "group-id": group })).await;
    assert_eq!(moved.0, 200);
    let answer = client
      .post(format!("{}/v1/internal/team-right", server.url))
      .header("x-internal-key", INTERNAL_KEY)
      .json(&json!({ "userId": user, "profileId": "p1", "right": "start" }))
      .send()
      .await
      .unwrap()
      .json::<Value>()
      .await
      .unwrap();
    assert_eq!(answer, json!({ "allowed": allowed }), "{group}");
    let url = format!("{}/v1/objects/presign-download", server.url);
    let file = json!({ "key": "profiles/p1/files/Default/Cookies" });
    let status = post(&client, &url, Some(&ruled), file).await.0;
    assert_eq!(status == 200, allowed, "{group} {status}");
  }
}

#[tokio::test]
async fn the_backend_trims_an_account_to_its_plan() {
  let run = uuid::Uuid::new_v4().simple().to_string()[..8].to_string();
  let (server, backend) = start(&run).await;
  let client = http();
  let user = format!("trim-{run}");
  let token = sync_token(&user, 0);
  for id in ["p1", "p2", "p3"] {
    put(
      &client,
      &server,
      &token,
      &format!("profiles/{id}/metadata.json"),
      json!(null),
    )
    .await;
  }
  let cleanup = format!("{}/v1/internal/cleanup-excess-profiles", server.url);
  let refused = client
    .post(&cleanup)
    .json(&json!({ "userId": user, "maxProfiles": 1 }))
    .send()
    .await
    .unwrap();
  assert_eq!(refused.status(), 401);
  for (body, message) in [
    (
      json!({ "userId": "a/b", "maxProfiles": 1 }),
      "Invalid userId",
    ),
    (
      json!({ "userId": user, "maxProfiles": 1.5 }),
      "Invalid maxProfiles",
    ),
  ] {
    let response = client
      .post(&cleanup)
      .header("x-internal-key", INTERNAL_KEY)
      .json(&body)
      .send()
      .await
      .unwrap();
    assert_eq!(response.status(), 400);
    assert_eq!(response.json::<Value>().await.unwrap()["message"], message);
  }
  let trimmed: Value = client
    .post(&cleanup)
    .header("x-internal-key", INTERNAL_KEY)
    .json(&json!({ "userId": user, "maxProfiles": 1 }))
    .send()
    .await
    .unwrap()
    .json()
    .await
    .unwrap();
  assert_eq!(trimmed["remaining"], 1);
  assert_eq!(trimmed["deletedProfiles"].as_array().unwrap().len(), 2);
  let (_, list) = post(
    &client,
    &format!("{}/v1/objects/list", server.url),
    Some(&token),
    json!({ "prefix": "" }),
  )
  .await;
  let tombstones = list["objects"]
    .as_array()
    .unwrap()
    .iter()
    .filter(|o| {
      o["key"]
        .as_str()
        .unwrap()
        .starts_with("tombstones/profiles/")
    })
    .count();
  assert_eq!(tombstones, 2);
  let report = backend.calls_to("/api/auth/internal/profile-usage");
  assert!(report.contains(&json!({ "userId": user, "count": 1 })));

  let delete = format!("{}/v1/internal/delete-account", server.url);
  let ask = async |key: &str, id: &str| {
    let request = client.post(&delete).header("x-internal-key", key);
    let answer = request.json(&json!({ "userId": id })).send().await.unwrap();
    (
      answer.status().as_u16(),
      answer.json::<Value>().await.unwrap(),
    )
  };
  assert_eq!(ask("wrong", &user).await.0, 401);
  for id in ["", "a/b", "..", "."] {
    assert_eq!(ask(INTERNAL_KEY, id).await.0, 400, "{id:?}");
  }
  // One profile and the marks of the two that went.
  let gone = json!({ "deletedObjects": 3 });
  assert_eq!(ask(INTERNAL_KEY, &user).await, (200, gone));
  let (_, list) = post(
    &client,
    &format!("{}/v1/objects/list", server.url),
    Some(&token),
    json!({ "prefix": "" }),
  )
  .await;
  assert_eq!(list["objects"], json!([]));
}

#[tokio::test]
async fn a_member_who_asks_during_a_backend_restart_still_reaches_the_team() {
  let run = uuid::Uuid::new_v4().simple().to_string()[..8].to_string();
  let (server, backend) = start(&run).await;
  let client = http();
  let token = sync_token(&format!("early-{run}"), 0);
  let (status, _) = put(
    &client,
    &server,
    &token,
    "profiles/p1/metadata.json",
    json!({}),
  )
  .await;
  assert_eq!(status, 200);
  assert_eq!(
    backend.calls_to("/api/auth/internal/team-scope").len(),
    4,
    "three failures, then the answer"
  );
  // The team's namespace has it.
  let launcher = sync_token(&format!("launcher-{run}"), 0);
  let (status, stat) = post(
    &client,
    &format!("{}/v1/objects/stat", server.url),
    Some(&launcher),
    json!({ "key": "profiles/p1/metadata.json" }),
  )
  .await;
  assert_eq!((status, &stat["exists"]), (200, &json!(true)));
}

#[tokio::test]
async fn a_batch_follows_the_team_role_and_the_groups() {
  let run = uuid::Uuid::new_v4().simple().to_string()[..8].to_string();
  let (server, _backend) = start(&run).await;
  let client = http();
  let owner = sync_token(&format!("owner-{run}"), 0);
  let url = |route: &str| format!("{}/v1/objects/{route}", server.url);
  let upload = async |token: &str, items: &[(&str, Value)]| {
    let mut writer = donut_sync::frames::FrameWriter::new(true).unwrap();
    let mut body = Vec::new();
    for (key, metadata) in items {
      let header = json!({ "key": key, "size": 2, "metadata": metadata });
      body.extend_from_slice(&writer.frame(&header, b"{}").unwrap());
    }
    body.extend_from_slice(&writer.finish().unwrap());
    let response = client
      .post(url("upload-batch"))
      .bearer_auth(token)
      .header("content-type", "application/x-donut-frames")
      .header("content-encoding", "zstd")
      .body(body)
      .send()
      .await
      .unwrap();
    let status = response.status().as_u16();
    (status, response.json::<Value>().await.unwrap())
  };
  let (status, stored) = upload(
    &owner,
    &[
      ("profiles/p1/metadata.json", json!({ "group-id": "g1" })),
      ("profiles/p1/manifest.json", json!(null)),
      (
        "profiles/p2/metadata.json",
        json!({ "group-id": "__ungrouped__" }),
      ),
    ],
  )
  .await;
  assert_eq!(status, 200, "{stored}");
  assert!(
    stored["items"]
      .as_array()
      .unwrap()
      .iter()
      .all(|i| i["ok"] == true)
  );

  let launcher = sync_token(&format!("launcher-{run}"), 0);
  let (status, _) = upload(&launcher, &[("profiles/p1/manifest.json", json!(null))]).await;
  assert_eq!(status, 200);
  let (status, body) = upload(
    &launcher,
    &[
      ("profiles/p1/files/a", json!(null)),
      ("profiles/p1/metadata.json", json!({ "group-id": "g1" })),
    ],
  )
  .await;
  assert_eq!(
    (status, &body["code"]),
    (403, &json!("TEAM_ROLE_READ_ONLY"))
  );

  let limited = sync_token(&format!("limited-{run}"), 0);
  let (_, state) = post(&client, &url("state"), Some(&limited), json!({})).await;
  let groups: Vec<(&str, &Value)> = state["objects"]
    .as_array()
    .unwrap()
    .iter()
    .map(|o| (o["key"].as_str().unwrap(), &o["groupId"]))
    .collect();
  assert_eq!(
    groups,
    [
      ("profiles/p1/manifest.json", &json!(null)),
      ("profiles/p1/metadata.json", &json!("g1")),
    ]
  );
  let (_, state) = post(&client, &url("state"), Some(&owner), json!({})).await;
  assert_eq!(state["objects"][2]["groupId"], "__ungrouped__");
}

/// A member's stream ends once the backend says the access changed, and goes
/// on while the backend does not answer.
#[tokio::test]
async fn an_open_stream_ends_with_the_access_it_was_opened_with() {
  use donut_sync::auth::{Guard, Mode, Standing, TeamRole, UserContext};
  use donut_sync::backend::Backend;
  use donut_sync::http::AppState;
  use donut_sync::subscribe::{Subscriber, spawn};
  use donut_sync::sync::{SyncOptions, SyncService};
  use std::sync::Arc;
  use std::time::Duration;

  common::wait_for_s3().await;
  let backend = Mock::start(|_, body| match body["userId"].as_str().unwrap() {
    "down" => (500, String::new()),
    "gone" => (200, String::new()),
    _ => (
      200,
      json!({ "ownerId": "o", "role": "member", "groupIds": ["g1"] }).to_string(),
    ),
  })
  .await;
  let member = |sub: &str| UserContext {
    mode: Mode::Cloud,
    prefix: "users/o/".to_string(),
    profile_limit: 0.0,
    sub: Some(sub.to_string()),
    team_role: Some(TeamRole::Member),
    group_ids: Some(vec!["g1".to_string()]),
    rules: None,
  };
  let guard = Guard::new(
    None,
    None,
    Some(Arc::new(Backend::new(backend.url.clone(), "k".to_string()))),
    None,
  );
  assert_eq!(guard.standing(&member("still"), None).await, Standing::Same);
  assert_eq!(
    guard.standing(&member("gone"), None).await,
    Standing::Changed
  );
  let every_group = UserContext {
    group_ids: None,
    ..member("still")
  };
  assert_eq!(guard.standing(&every_group, None).await, Standing::Changed);
  let alone = UserContext {
    team_role: None,
    group_ids: None,
    rules: None,
    prefix: "users/gone/".to_string(),
    ..member("gone")
  };
  assert_eq!(guard.standing(&alone, None).await, Standing::Same);

  let name = bucket("standing");
  let store = Arc::new(common::raw_store(&name));
  let presigner = donut_sync::s3::Presigner::new(
    donut_sync::s3::Location::parse(common::S3_ENDPOINT, &name, true).unwrap(),
    donut_sync::sigv4::Credentials {
      access_key_id: "a".to_string(),
      secret_access_key: "s".to_string(),
    },
    "us-east-1".to_string(),
  );
  let sync = Arc::new(SyncService::new(
    store,
    SyncOptions {
      presigner,
      transfer: None,
      public_endpoint: common::S3_ENDPOINT.to_string(),
      public_endpoint_configured: true,
      cloud: true,
      backend: None,
    },
  ));
  sync.ensure_bucket_exists().await.unwrap();
  let state = Arc::new(AppState {
    guard,
    sync,
    internal_key: None,
    account_url: None,
  });
  let mut streams = Vec::new();
  for sub in ["gone", "still"] {
    let subscriber = Subscriber {
      ctx: member(sub),
      authorization: None,
      since: Some(String::new()),
    };
    let mut rx = spawn(state.clone(), subscriber);
    assert_eq!(&rx.recv().await.unwrap()[..], b"\n");
    assert!(String::from_utf8_lossy(&rx.recv().await.unwrap()).contains("resync"));
    streams.push(rx);
  }
  tokio::time::sleep(Duration::from_millis(100)).await;
  tokio::time::pause();
  tokio::time::advance(Duration::from_secs(301)).await;
  tokio::time::resume();
  let mut still = streams.pop().unwrap();
  let mut gone = streams.pop().unwrap();
  tokio::time::timeout(Duration::from_secs(10), async {
    while gone.recv().await.is_some() {}
  })
  .await
  .expect("the stream of a removed member goes on");
  while still.try_recv().is_ok() {}
  assert!(!still.is_closed());
}

/// The first write of a profile asks the backend once. What is stored
/// already never asks, whatever the backend would say.
#[tokio::test]
async fn a_new_profile_is_the_backends_to_let_in() {
  const ROUTE: &str = "/api/auth/internal/new-profiles";
  let run = donut_sync::time::now_ms().to_string();
  let bucket = bucket("cloud");
  let (server, backend) = start_on(&run, &bucket).await;
  let client = http();
  let put_as = |sub: String, key: &'static str| {
    let (client, server) = (&client, &server);
    async move {
      let token = sync_token(&sub, 0);
      put(client, server, &token, key, json!(null)).await
    }
  };

  let rich = format!("rich-{run}");
  let writes = futures_util::future::join_all((0..8).map(|i| {
    let key: &'static str = Box::leak(format!("profiles/p1/files/{i}").into_boxed_str());
    put_as(rich.clone(), key)
  }))
  .await;
  assert!(writes.iter().all(|(status, _)| *status == 200));
  assert_eq!(
    put_as(rich.clone(), "profiles/p1/manifest.json").await.0,
    200
  );
  assert_eq!(put_as(rich.clone(), "groups/g1.json").await.0, 200);
  assert_eq!(
    backend.calls_to(ROUTE),
    [json!({ "accountId": rich, "userId": rich, "profileIds": ["p1"] })]
  );

  let poor = format!("poor-{run}");
  assert_eq!(
    put_as(poor.clone(), "profiles/p1/manifest.json").await,
    (402, json!({ "code": "NO_CREDITS", "message": "none left" }))
  );
  let known = format!("poor-stored-{run}");
  let direct = format!("users/{known}/profiles/old/manifest.json");
  common::raw_store(&bucket)
    .put_object(&direct, b"{}".to_vec(), "application/json", &[])
    .await
    .unwrap();
  assert_eq!(put_as(known, "profiles/old/files/Cookies").await.0, 200);

  assert_eq!(
    put_as(format!("older-{run}"), "profiles/p1/manifest.json")
      .await
      .0,
    200
  );
  let (status, body) = put_as(format!("down-{run}"), "profiles/p1/manifest.json").await;
  assert_eq!(
    (status, body["code"].as_str()),
    (503, Some("CLOUD_PROFILES_UNAVAILABLE"))
  );
}

#[tokio::test]
async fn the_backend_reads_what_an_account_stores() {
  let run = donut_sync::time::now_ms().to_string();
  let (server, _backend) = start(&run).await;
  let client = http();
  let user = format!("sizes-{run}");
  let token = sync_token(&user, 0);
  put(
    &client,
    &server,
    &token,
    "profiles/p1/manifest.json",
    json!(null),
  )
  .await;
  let url = format!("{}/v1/internal/stored-profiles", server.url);
  let ask = |key: &'static str, body: Value| {
    client
      .post(&url)
      .header("x-internal-key", key)
      .json(&body)
      .send()
  };
  let refused = ask("wrong", json!({ "userId": user })).await.unwrap();
  assert_eq!(refused.status().as_u16(), 401);
  let bad = ask(INTERNAL_KEY, json!({ "userId": "../x" }))
    .await
    .unwrap();
  assert_eq!(bad.status().as_u16(), 400);
  // The write went straight to storage, so the server finds it a moment later.
  let mut answer = Value::Null;
  for _ in 0..100 {
    let read = ask(INTERNAL_KEY, json!({ "userId": user })).await.unwrap();
    answer = read.json().await.unwrap();
    if answer["profiles"][0].is_object() {
      break;
    }
    tokio::time::sleep(std::time::Duration::from_millis(100)).await;
  }
  let profile = &answer["profiles"][0];
  assert_eq!(
    (profile["id"].as_str(), profile["bytes"].as_u64()),
    (Some("p1"), Some(2))
  );
  let known = json!([{ "id": "p1", "etag": profile["etag"] }]);
  let answer: Value = ask(INTERNAL_KEY, json!({ "userId": user, "known": known }))
    .await
    .unwrap()
    .json()
    .await
    .unwrap();
  assert_eq!(
    answer,
    json!({ "profiles": [{ "id": "p1", "etag": profile["etag"] }] })
  );
}
