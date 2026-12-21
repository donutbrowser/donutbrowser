//! Backup and restore round trip with the real pg_dump and pg_restore
//! (JFT_TEST_PG_BIN names their directory; they must match the server's
//! major version or be newer).

mod common;

use common::TestServer;
use reqwest::StatusCode;
use serde_json::json;

#[tokio::test]
async fn backup_then_restore_brings_the_data_back() {
  let server = TestServer::start().await;
  let root = server.super_admin().await;
  let (org, owner) = server.org_with_owner(&root).await;
  let (_, before) = server.create_profile(org, &owner, "kept").await;

  // Only server-level holders of backups.create may dump every organization.
  assert_eq!(
    server.post("/api/v1/backups", &owner, json!({})).await.0,
    StatusCode::FORBIDDEN
  );
  let (status, manifest) = server.post("/api/v1/backups", &root, json!({})).await;
  assert_eq!(status, StatusCode::CREATED, "{manifest}");
  let id = manifest["id"].as_str().unwrap().to_string();
  assert!(manifest["size_bytes"].as_u64().unwrap() > 0);
  assert_eq!(manifest["sha256"].as_str().unwrap().len(), 64);
  assert!(
    manifest["pg_dump_version"]
      .as_str()
      .unwrap()
      .contains("pg_dump")
  );
  let dump = server
    .config
    .backup_dir
    .join(manifest["file_name"].as_str().unwrap());
  let bytes = std::fs::read(&dump).unwrap();
  assert_eq!(&bytes[..5], b"PGDMP", "custom-format dump");
  assert_eq!(jft_server::util::sha256_hex(&bytes), manifest["sha256"]);

  let (_, list) = server.get("/api/v1/backups", &root).await;
  assert_eq!(list[0]["id"], id);

  // Changes after the backup.
  let (_, after) = server.create_profile(org, &owner, "made-later").await;
  server
    .delete(
      &format!(
        "/api/v1/orgs/{org}/profiles/{}",
        before["id"].as_str().unwrap()
      ),
      &owner,
    )
    .await;

  // A restore needs backups.restore, a session and the id repeated.
  let restore = format!("/api/v1/backups/{id}/restore");
  assert_eq!(
    server
      .post(&restore, &owner, json!({ "confirm": id }))
      .await
      .0,
    StatusCode::FORBIDDEN
  );
  let other = uuid::Uuid::new_v4();
  assert_eq!(
    server
      .post(&restore, &root, json!({ "confirm": other }))
      .await
      .0,
    StatusCode::UNPROCESSABLE_ENTITY
  );
  let (status, body) = server.post(&restore, &root, json!({ "confirm": id })).await;
  assert_eq!(status, StatusCode::OK, "{body}");

  let profiles = format!("/api/v1/orgs/{org}/profiles");
  let (status, page) = server.get(&profiles, &owner).await;
  assert_eq!(status, StatusCode::OK, "{page}");
  let names: Vec<&str> = page["items"]
    .as_array()
    .unwrap()
    .iter()
    .map(|p| p["name"].as_str().unwrap())
    .collect();
  assert_eq!(names, ["kept"]);
  assert_eq!(
    server
      .get(
        &format!("{profiles}/{}", after["id"].as_str().unwrap()),
        &owner
      )
      .await
      .0,
    StatusCode::NOT_FOUND
  );
  // The restore itself is in the (restored) log.
  let (_, log) = server
    .get("/api/v1/audit?action=backup.restore", &root)
    .await;
  assert_eq!(log["total"], 1);
  assert_eq!(log["items"][0]["result"], "success");

  // A dump whose bytes no longer match its manifest is refused.
  std::fs::write(&dump, b"PGDMP tampered").unwrap();
  let (status, _) = server.post(&restore, &root, json!({ "confirm": id })).await;
  assert_eq!(status, StatusCode::CONFLICT);

  // Retention keeps the newest and removes dump and manifest of the rest.
  for _ in 0..2 {
    assert_eq!(
      server.post("/api/v1/backups", &root, json!({})).await.0,
      StatusCode::CREATED
    );
  }
  let tools = jft_server::backup::BackupTools {
    database_url: &server.config.database_url,
    dir: &server.config.backup_dir,
    pg_dump: &server.config.pg_dump_path,
    pg_restore: &server.config.pg_restore_path,
  };
  let newest = tools.list().await.unwrap()[0].id;
  let removed = tools.prune(1).await.unwrap();
  assert_eq!(removed.len(), 2);
  assert!(removed.contains(&id.parse().unwrap()));
  let left = tools.list().await.unwrap();
  assert_eq!(left.len(), 1);
  assert_eq!(left[0].id, newest);
  let files = std::fs::read_dir(&server.config.backup_dir)
    .unwrap()
    .count();
  assert_eq!(files, 2, "one dump and its manifest");
  let _ = std::fs::remove_dir_all(&server.config.backup_dir);
}
