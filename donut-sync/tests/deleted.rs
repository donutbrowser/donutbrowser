//! A deleted profile stays deleted: the binary against the compose S3 server.

mod common;

use common::{
  SYNC_TOKEN, Server, StorageRequest, fresh_bucket, http, post, raw_store, run_command, storage_env,
};
use donut_sync::store::{ListInput, Store};
use serde_json::{Value, json};

const KEY: &str = "k1:BwcHBwcHBwcHBwcHBwcHBwcHBwcHBwcHBwcHBwcHBwc=";
const MARK: &str = "tombstones/profiles/p1.json";

async fn call(server: &Server, route: &str, body: Value) -> (u16, Value) {
  let url = format!("{}/v1/objects/{route}", server.url);
  post(&http(), &url, Some(SYNC_TOKEN), body).await
}

async fn presign(server: &Server, key: &str) -> Value {
  let (status, answer) = call(server, "presign-upload", json!({ "key": key })).await;
  assert_eq!(status, 200, "{answer}");
  answer
}

async fn put(url: &str, body: &str) -> u16 {
  http()
    .put(url)
    .header("Content-Length", body.len().to_string())
    .body(body.to_string())
    .send_to_storage()
    .await
    .status()
    .as_u16()
}

async fn delete_profile(server: &Server) -> Value {
  let request = json!({ "prefix": "profiles/p1/", "tombstoneKey": MARK });
  let (status, answer) = call(server, "delete-prefix", request).await;
  assert_eq!(status, 200, "{answer}");
  answer
}

/// What storage holds, without this server's own objects.
async fn keys(bucket: &str) -> Vec<String> {
  let page = raw_store(bucket)
    .list_objects_v2(&ListInput::default())
    .await
    .unwrap();
  page
    .contents
    .into_iter()
    .map(|object| object.key)
    .filter(|key| !key.starts_with(".donut-sync"))
    .collect()
}

/// A device uploads a profile's files when the profile is deleted. The URLs
/// it holds are from before the deletion.
#[tokio::test]
async fn an_upload_that_arrives_after_the_deletion_is_not_stored() {
  let bucket = fresh_bucket("late").await;
  let server = Server::start(&bucket, &[("SYNC_AT_REST_KEY", Some(KEY))]).await;
  let first = presign(&server, "profiles/p1/files/first").await;
  let late = presign(&server, "profiles/p1/files/late").await;
  let url = |answer: &Value| answer["transfer"]["url"].as_str().unwrap().to_string();
  assert_eq!(put(&url(&first), "x").await, 200);

  let answer = delete_profile(&server).await;
  assert_eq!(
    answer,
    json!({ "deletedCount": 1, "tombstoneCreated": true })
  );
  assert_eq!(put(&url(&late), "x").await, 410);
  assert_eq!(keys(&bucket).await, [MARK]);

  let request = json!({ "key": "profiles/p1/metadata.json" });
  let (status, refused) = call(&server, "presign-upload", request).await;
  assert_eq!((status, &refused["code"]), (410, &json!("PROFILE_DELETED")));

  // Sync is turned on again: the app removes the mark first.
  let (_, answer) = call(&server, "delete", json!({ "key": MARK })).await;
  assert_eq!(answer["deleted"], json!(true));
  assert_eq!(put(&url(&late), "x").await, 200);
  assert_eq!(keys(&bucket).await, ["profiles/p1/files/late"]);
}

/// The marks of a server without encryption at rest: every upload goes
/// straight to storage, and the server notes to look again.
#[tokio::test]
async fn a_deletion_is_noted_to_be_checked_again() {
  let bucket = fresh_bucket("noted").await;
  let server = Server::start(&bucket, &[]).await;
  let answer = presign(&server, "profiles/p1/files/a").await;
  assert_eq!(put(answer["url"].as_str().unwrap(), "x").await, 200);
  delete_profile(&server).await;
  let due = raw_store(&bucket)
    .list_objects_v2(&ListInput {
      prefix: Some(".donut-sync-at-rest/deleted/".to_string()),
      ..ListInput::default()
    })
    .await
    .unwrap();
  assert_eq!(due.contents.len(), 2);
  // A device's listing never shows them.
  let (_, listed) = call(&server, "list", json!({ "prefix": "" })).await;
  let listed: Vec<&str> = listed["objects"]
    .as_array()
    .unwrap()
    .iter()
    .map(|object| object["key"].as_str().unwrap())
    .collect();
  assert_eq!(listed, [MARK]);
}

#[tokio::test]
async fn the_command_for_leftovers_leaves_a_deletion_of_today_alone() {
  let bucket = fresh_bucket("leftover").await;
  let store = raw_store(&bucket);
  if store.head_bucket().await.is_err() {
    store.create_bucket().await.unwrap();
  }
  for key in [MARK, "profiles/p1/files/a", "profiles/p2/manifest.json"] {
    store
      .put_object(key, b"x".to_vec(), "text/plain", &[])
      .await
      .unwrap();
  }
  let env = storage_env(&bucket);
  let env: Vec<(&str, &str)> = env.iter().map(|(k, v)| (*k, v.as_str())).collect();
  let (code, out) = run_command(&["remove-leftovers", "--remove"], &env);
  assert_eq!(code, 0, "{out}");
  assert!(out.contains("deleted profiles=0"), "{out}");
  assert!(
    out.contains("stored_again=0 deleted_or_written_in_the_last_day=1"),
    "{out}"
  );
  assert_eq!(keys(&bucket).await.len(), 3);
  let (code, _) = run_command(&["remove-leftovers", "--all"], &env);
  assert_eq!(code, 2);
}
