//! The update feed: publishing, channel resolution, the GitHub-shaped list the
//! desktop updater reads, SHA256SUMS.txt, and the Tauri-style check.

mod common;

use common::TestServer;
use reqwest::{Method, StatusCode};
use serde_json::{Value, json};
use sha2::Digest;

fn hex64(c: char) -> String {
  c.to_string().repeat(64)
}

fn asset(name: &str, c: char, target: Option<(&str, &str)>, signed: bool) -> Value {
  let mut value = json!({
    "name": name,
    "url": format!("https://downloads.example.test/{name}"),
    "size": 1234,
    "sha256": hex64(c),
  });
  if let Some((target, arch)) = target {
    value["target"] = json!(target);
    value["arch"] = json!(arch);
    if signed {
      value["signature"] = json!(format!("sig-for-{name}"));
    }
  }
  value
}

async fn publish(server: &TestServer, token: &str, body: Value) -> (StatusCode, Value) {
  server.post("/api/v1/updates/releases", token, body).await
}

async fn public_get(server: &TestServer, path: &str) -> (StatusCode, Value) {
  server.call(Method::GET, path, None, None).await
}

#[tokio::test]
async fn publishing_needs_server_manage_and_valid_input() {
  let server = TestServer::start().await;
  let root = server.super_admin().await;
  let (_, owner) = server.org_with_owner(&root).await;
  let release = json!({ "channel": "stable", "version": "0.39.0", "assets": [asset("a.dmg", 'a', None, false)] });
  assert_eq!(
    publish(&server, &owner, release.clone()).await.0,
    StatusCode::FORBIDDEN
  );
  assert_eq!(
    server
      .call(
        Method::POST,
        "/api/v1/updates/releases",
        None,
        Some(release.clone())
      )
      .await
      .0,
    StatusCode::UNAUTHORIZED
  );
  let (status, body) = publish(&server, &root, release.clone()).await;
  assert_eq!(status, StatusCode::CREATED, "{body}");
  assert_eq!(body["tag_name"], "v0.39.0");
  assert_eq!(
    publish(&server, &root, release).await.0,
    StatusCode::CONFLICT
  );

  for bad in [
    json!({ "channel": "stable", "version": "0.40.0-beta.1", "assets": [asset("a", 'a', None, false)] }),
    json!({ "channel": "beta", "version": "0.40.0", "assets": [asset("a", 'a', None, false)] }),
    json!({ "channel": "nightly", "version": "0.40.0", "tag_name": "v0.40.0", "assets": [asset("a", 'a', None, false)] }),
    json!({ "channel": "edge", "version": "0.40.0", "assets": [asset("a", 'a', None, false)] }),
    json!({ "channel": "stable", "version": "zero", "assets": [asset("a", 'a', None, false)] }),
    json!({ "channel": "stable", "version": "0.41.0", "assets": [] }),
    json!({ "channel": "stable", "version": "0.41.0", "assets": [{ "name": "x", "url": "https://x.test/x", "size": 1, "sha256": "abc" }] }),
    json!({ "channel": "stable", "version": "0.41.0", "assets": [{ "name": "x", "url": "ftp://x.test/x", "size": 1, "sha256": hex64('a') }] }),
    json!({ "channel": "stable", "version": "0.41.0", "assets": [asset("x", 'a', None, false), asset("x", 'b', None, false)] }),
  ] {
    let (status, body) = publish(&server, &root, bad.clone()).await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY, "{bad} -> {body}");
  }
}

#[tokio::test]
async fn github_shaped_feed_for_the_desktop_updater() {
  let server = TestServer::start().await;
  let root = server.super_admin().await;
  publish(
    &server,
    &root,
    json!({ "channel": "stable", "version": "0.38.0", "notes": "old", "published_at": "2026-11-01T10:00:00Z",
            "assets": [asset("JFT.Browser_0.38.0_aarch64.dmg", 'a', Some(("darwin", "aarch64")), true)] }),
  )
  .await;
  // Published later but an older version: the feed still lists 0.39.0 first.
  publish(
    &server,
    &root,
    json!({ "channel": "stable", "version": "0.39.0", "name": "JFT Browser 0.39.0", "notes": "## New\n- things",
            "published_at": "2026-12-01T10:00:00Z",
            "assets": [
              asset("JFT.Browser_0.39.0_aarch64.dmg", 'b', Some(("darwin", "aarch64")), true),
              asset("JFT.Browser_0.39.0_x64-setup.exe", 'c', Some(("windows", "x86_64")), true),
            ] }),
  )
  .await;
  publish(
    &server,
    &root,
    json!({ "channel": "stable", "version": "0.38.1", "published_at": "2026-12-10T10:00:00Z",
            "assets": [
              asset("JFT.Browser_0.38.1_aarch64.dmg", 'd', None, false),
              { "name": "SHA256SUMS.txt", "url": "https://cdn.example.test/0.38.1/SHA256SUMS.txt", "size": 100, "sha256": hex64('e') },
            ] }),
  )
  .await;
  publish(
    &server,
    &root,
    json!({ "channel": "beta", "version": "0.40.0-beta.1", "published_at": "2026-12-15T10:00:00Z",
            "assets": [asset("JFT.Browser_0.40.0-beta.1_aarch64.dmg", 'f', Some(("darwin", "aarch64")), true)] }),
  )
  .await;
  publish(
    &server,
    &root,
    json!({ "channel": "nightly", "version": "0.40.0-nightly.20261220", "tag_name": "nightly-20261220-abc1234",
            "published_at": "2026-12-20T03:00:00Z",
            "assets": [asset("JFT.Browser_nightly_aarch64.dmg", '1', Some(("darwin", "aarch64")), true)] }),
  )
  .await;
  publish(
    &server,
    &root,
    json!({ "channel": "nightly", "version": "0.40.0-nightly.20261221", "tag_name": "nightly-20261221-def5678",
            "published_at": "2026-12-21T03:00:00Z",
            "assets": [asset("JFT.Browser_nightly_aarch64.dmg", '2', Some(("darwin", "aarch64")), true)] }),
  )
  .await;

  let (status, stable) = public_get(&server, "/api/v1/updates/releases?channel=stable").await;
  assert_eq!(status, StatusCode::OK);
  let tags: Vec<&str> = stable
    .as_array()
    .unwrap()
    .iter()
    .map(|r| r["tag_name"].as_str().unwrap())
    .collect();
  assert_eq!(tags, ["v0.39.0", "v0.38.1", "v0.38.0"]);
  let latest = &stable[0];
  assert_eq!(latest["name"], "JFT Browser 0.39.0");
  assert_eq!(latest["body"], "## New\n- things");
  assert_eq!(latest["published_at"], "2026-12-01T10:00:00Z");
  assert_eq!(latest["prerelease"], false);
  let assets = latest["assets"].as_array().unwrap();
  let dmg = assets
    .iter()
    .find(|a| a["name"] == "JFT.Browser_0.39.0_aarch64.dmg")
    .unwrap();
  assert_eq!(
    dmg["browser_download_url"],
    "https://downloads.example.test/JFT.Browser_0.39.0_aarch64.dmg"
  );
  assert_eq!(dmg["size"], 1234);
  assert_eq!(dmg["digest"], format!("sha256:{}", hex64('b')));
  // Every release carries SHA256SUMS.txt: the uploaded one, or one the server derives.
  let sums = assets
    .iter()
    .find(|a| a["name"] == "SHA256SUMS.txt")
    .unwrap();
  assert_eq!(
    sums["browser_download_url"],
    "https://jft.example.test/api/v1/updates/releases/v0.39.0/SHA256SUMS.txt"
  );
  let uploaded = stable[1]["assets"]
    .as_array()
    .unwrap()
    .iter()
    .find(|a| a["name"] == "SHA256SUMS.txt")
    .unwrap();
  assert_eq!(
    uploaded["browser_download_url"],
    "https://cdn.example.test/0.38.1/SHA256SUMS.txt"
  );
  assert_eq!(stable[1]["assets"].as_array().unwrap().len(), 2);

  // The derived file lists each asset as the desktop's parser expects, and matches its digest.
  let response = server
    .http
    .get(format!(
      "{}/api/v1/updates/releases/v0.39.0/SHA256SUMS.txt",
      server.url
    ))
    .send()
    .await
    .unwrap();
  assert_eq!(response.status(), StatusCode::OK);
  let text = response.text().await.unwrap();
  assert_eq!(
    text,
    format!(
      "{}  JFT.Browser_0.39.0_aarch64.dmg\n{}  JFT.Browser_0.39.0_x64-setup.exe\n",
      hex64('b'),
      hex64('c')
    )
  );
  assert_eq!(
    sums["digest"],
    format!(
      "sha256:{}",
      hex::encode(sha2::Sha256::digest(text.as_bytes()))
    )
  );
  assert_eq!(sums["size"], text.len());

  let (_, beta) = public_get(&server, "/api/v1/updates/releases?channel=beta").await;
  let tags: Vec<&str> = beta
    .as_array()
    .unwrap()
    .iter()
    .map(|r| r["tag_name"].as_str().unwrap())
    .collect();
  assert_eq!(tags, ["v0.40.0-beta.1", "v0.39.0", "v0.38.1", "v0.38.0"]);
  assert_eq!(beta[0]["prerelease"], true);

  let (_, nightly) = public_get(&server, "/api/v1/updates/releases?channel=nightly").await;
  let tags: Vec<&str> = nightly
    .as_array()
    .unwrap()
    .iter()
    .map(|r| r["tag_name"].as_str().unwrap())
    .collect();
  assert_eq!(
    tags,
    ["nightly-20261221-def5678", "nightly-20261220-abc1234"]
  );
  assert_eq!(nightly[0]["prerelease"], true);

  let (_, default) = public_get(&server, "/api/v1/updates/releases").await;
  assert_eq!(default, stable);
  assert_eq!(
    public_get(&server, "/api/v1/updates/releases?channel=edge")
      .await
      .0,
    StatusCode::UNPROCESSABLE_ENTITY
  );

  // Tauri-style check.
  let check = |path: &str| format!("/api/v1/updates/{path}");
  let (status, update) = public_get(&server, &check("stable/darwin/aarch64?current=0.38.0")).await;
  assert_eq!(status, StatusCode::OK);
  assert_eq!(update["version"], "0.39.0");
  assert_eq!(
    update["signature"],
    "sig-for-JFT.Browser_0.39.0_aarch64.dmg"
  );
  assert_eq!(update["sha256"], hex64('b'));
  assert_eq!(update["pub_date"], "2026-12-01T10:00:00Z");
  let (status, _) = public_get(&server, &check("stable/darwin/aarch64?current=0.39.0")).await;
  assert_eq!(status, StatusCode::NO_CONTENT);
  // No signed asset for this platform in a newer release: up to date.
  let (status, _) = public_get(&server, &check("stable/linux/x86_64?current=0.1.0")).await;
  assert_eq!(status, StatusCode::NO_CONTENT);
  let (status, update) = public_get(&server, &check("stable/windows/x86_64?current=v0.38.0")).await;
  assert_eq!(status, StatusCode::OK);
  assert_eq!(
    update["url"],
    "https://downloads.example.test/JFT.Browser_0.39.0_x64-setup.exe"
  );
  let (_, update) = public_get(&server, &check("beta/darwin/aarch64?current=0.39.0")).await;
  assert_eq!(update["version"], "0.40.0-beta.1");
  let (_, update) = public_get(
    &server,
    &check("nightly/darwin/aarch64?current=nightly-20261220-abc1234"),
  )
  .await;
  assert_eq!(update["tag_name"], "nightly-20261221-def5678");
  let (status, _) = public_get(
    &server,
    &check("nightly/darwin/aarch64?current=nightly-20261221-def5678"),
  )
  .await;
  assert_eq!(status, StatusCode::NO_CONTENT);
  assert_eq!(
    public_get(&server, &check("stable/darwin/aarch64?current=banana"))
      .await
      .0,
    StatusCode::UNPROCESSABLE_ENTITY
  );

  // Withdrawing a release removes it from every feed.
  assert_eq!(
    server
      .delete("/api/v1/updates/releases/v0.39.0", &root)
      .await
      .0,
    StatusCode::NO_CONTENT
  );
  let (_, update) = public_get(&server, &check("stable/darwin/aarch64?current=0.37.0")).await;
  assert_eq!(update["version"], "0.38.0");
}

#[tokio::test]
async fn the_public_feed_is_rate_limited() {
  let server = TestServer::start_with(|c| c.public_rate_limit_per_minute = 3).await;
  for _ in 0..3 {
    assert_eq!(
      public_get(&server, "/api/v1/updates/releases").await.0,
      StatusCode::OK
    );
  }
  let (status, headers, _) = server
    .call_full(Method::GET, "/api/v1/updates/releases", None, None)
    .await;
  assert_eq!(status, StatusCode::TOO_MANY_REQUESTS);
  assert!(headers.contains_key("retry-after"));
}
