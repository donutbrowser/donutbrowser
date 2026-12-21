//! Logical backups of the database with `pg_dump -Fc`, and restores with
//! `pg_restore --clean --single-transaction`.
//!
//! The backup directory is the record: each dump has a JSON manifest beside
//! it with its size and SHA-256. Keeping the record outside the database means
//! a restore cannot erase the list of backups made after the restored one.

use std::path::{Path, PathBuf};
use std::process::Stdio;

use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use tokio::io::AsyncReadExt;
use tokio::process::Command;
use utoipa::ToSchema;
use uuid::Uuid;

#[derive(Clone, Debug, Serialize, Deserialize, ToSchema)]
pub struct BackupManifest {
  pub id: Uuid,
  pub file_name: String,
  pub size_bytes: u64,
  pub sha256: String,
  pub created_at: DateTime<Utc>,
  pub created_by: Option<String>,
  pub pg_dump_version: String,
  pub format: String,
}

pub struct BackupTools<'a> {
  pub database_url: &'a str,
  pub dir: &'a Path,
  pub pg_dump: &'a str,
  pub pg_restore: &'a str,
}

/// libpq environment for the database URL, so the password never appears on
/// a command line (where `ps` would show it).
fn pg_env(database_url: &str) -> anyhow::Result<Vec<(&'static str, String)>> {
  let url = url::Url::parse(database_url)?;
  if !matches!(url.scheme(), "postgres" | "postgresql") {
    anyhow::bail!("DATABASE_URL must be a postgres:// URL");
  }
  let decode = |s: &str| {
    url::form_urlencoded::parse(format!("v={s}").as_bytes())
      .next()
      .map(|(_, v)| v.into_owned())
      .unwrap_or_default()
  };
  let mut env = vec![];
  if let Some(host) = url.host_str() {
    env.push(("PGHOST", host.trim_matches(['[', ']']).to_string()));
  }
  env.push(("PGPORT", url.port().unwrap_or(5432).to_string()));
  if !url.username().is_empty() {
    env.push(("PGUSER", decode(url.username())));
  }
  if let Some(password) = url.password() {
    env.push(("PGPASSWORD", decode(password)));
  }
  let database = url.path().trim_start_matches('/');
  if !database.is_empty() {
    env.push(("PGDATABASE", decode(database)));
  }
  for (key, value) in url.query_pairs() {
    match key.as_ref() {
      "sslmode" => env.push(("PGSSLMODE", value.into_owned())),
      "host" => env.push(("PGHOST", value.into_owned())),
      _ => {}
    }
  }
  Ok(env)
}

async fn tool_version(tool: &str) -> String {
  match Command::new(tool).arg("--version").output().await {
    Ok(out) if out.status.success() => String::from_utf8_lossy(&out.stdout).trim().to_string(),
    _ => "unknown".to_string(),
  }
}

pub async fn file_sha256(path: &Path) -> anyhow::Result<(u64, String)> {
  let mut file = tokio::fs::File::open(path).await?;
  let mut hasher = Sha256::new();
  let mut buffer = vec![0u8; 1 << 16];
  let mut size = 0u64;
  loop {
    let read = file.read(&mut buffer).await?;
    if read == 0 {
      break;
    }
    size += read as u64;
    hasher.update(&buffer[..read]);
  }
  Ok((size, hex::encode(hasher.finalize())))
}

fn manifest_path(dir: &Path, id: Uuid) -> PathBuf {
  dir.join(format!("jft-backup-{id}.json"))
}

impl BackupTools<'_> {
  pub async fn create(&self, created_by: Option<String>) -> anyhow::Result<BackupManifest> {
    tokio::fs::create_dir_all(self.dir).await?;
    let id = Uuid::new_v4();
    let created_at = Utc::now();
    let file_name = format!(
      "jft-backup-{}-{id}.dump",
      created_at.format("%Y%m%dT%H%M%SZ")
    );
    let partial = self.dir.join(format!("{file_name}.partial"));
    let output = Command::new(self.pg_dump)
      .envs(pg_env(self.database_url)?)
      .args(["--format=custom", "--no-owner", "--no-privileges", "--file"])
      .arg(&partial)
      .stdin(Stdio::null())
      .output()
      .await
      .map_err(|e| anyhow::anyhow!("could not run {}: {e}", self.pg_dump))?;
    if !output.status.success() {
      let _ = tokio::fs::remove_file(&partial).await;
      anyhow::bail!(
        "pg_dump failed ({}): {}",
        output.status,
        String::from_utf8_lossy(&output.stderr).trim()
      );
    }
    let final_path = self.dir.join(&file_name);
    tokio::fs::rename(&partial, &final_path).await?;
    let (size_bytes, sha256) = file_sha256(&final_path).await?;
    let manifest = BackupManifest {
      id,
      file_name,
      size_bytes,
      sha256,
      created_at,
      created_by,
      pg_dump_version: tool_version(self.pg_dump).await,
      format: "pg_dump-custom".to_string(),
    };
    tokio::fs::write(
      manifest_path(self.dir, id),
      serde_json::to_vec_pretty(&manifest)?,
    )
    .await?;
    Ok(manifest)
  }

  pub async fn list(&self) -> anyhow::Result<Vec<BackupManifest>> {
    let mut manifests = Vec::new();
    let mut entries = match tokio::fs::read_dir(self.dir).await {
      Ok(entries) => entries,
      Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(manifests),
      Err(e) => return Err(e.into()),
    };
    while let Some(entry) = entries.next_entry().await? {
      let name = entry.file_name().to_string_lossy().to_string();
      if name.starts_with("jft-backup-") && name.ends_with(".json") {
        let bytes = tokio::fs::read(entry.path()).await?;
        match serde_json::from_slice::<BackupManifest>(&bytes) {
          Ok(manifest) => manifests.push(manifest),
          Err(error) => tracing::warn!(file = %name, error = %error, "Unreadable backup manifest"),
        }
      }
    }
    manifests.sort_by_key(|m| std::cmp::Reverse(m.created_at));
    Ok(manifests)
  }

  /// Keeps the newest `keep` backups and deletes the rest (dump and manifest).
  pub async fn prune(&self, keep: usize) -> anyhow::Result<Vec<Uuid>> {
    let mut removed = Vec::new();
    for manifest in self.list().await?.into_iter().skip(keep) {
      if !manifest.file_name.contains('/') && !manifest.file_name.contains("..") {
        match tokio::fs::remove_file(self.dir.join(&manifest.file_name)).await {
          Ok(()) => {}
          Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
          Err(e) => return Err(e.into()),
        }
      }
      tokio::fs::remove_file(manifest_path(self.dir, manifest.id)).await?;
      removed.push(manifest.id);
    }
    Ok(removed)
  }

  pub async fn get(&self, id: Uuid) -> anyhow::Result<Option<BackupManifest>> {
    match tokio::fs::read(manifest_path(self.dir, id)).await {
      Ok(bytes) => Ok(Some(serde_json::from_slice(&bytes)?)),
      Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
      Err(e) => Err(e.into()),
    }
  }

  /// Checks the dump against its manifest, then replaces the database contents
  /// with it in one transaction: on any error nothing changes.
  /// The dump on disk is the one the manifest describes.
  pub async fn verify(&self, manifest: &BackupManifest) -> anyhow::Result<bool> {
    if manifest.file_name.contains('/') || manifest.file_name.contains("..") {
      anyhow::bail!("invalid backup file name");
    }
    let (size, sha256) = file_sha256(&self.dir.join(&manifest.file_name)).await?;
    Ok(size == manifest.size_bytes && sha256 == manifest.sha256)
  }

  pub async fn restore(&self, manifest: &BackupManifest) -> anyhow::Result<()> {
    if !self.verify(manifest).await? {
      anyhow::bail!("the backup file does not match its manifest (size or SHA-256 differs)");
    }
    let path = self.dir.join(&manifest.file_name);
    let output = Command::new(self.pg_restore)
      .envs(pg_env(self.database_url)?)
      .args([
        "--clean",
        "--if-exists",
        "--single-transaction",
        "--exit-on-error",
        "--no-owner",
        "--no-privileges",
        "--dbname",
      ])
      .arg(
        pg_env(self.database_url)?
          .into_iter()
          .find(|(k, _)| *k == "PGDATABASE")
          .map(|(_, v)| v)
          .unwrap_or_else(|| "postgres".to_string()),
      )
      .arg(&path)
      .stdin(Stdio::null())
      .output()
      .await
      .map_err(|e| anyhow::anyhow!("could not run {}: {e}", self.pg_restore))?;
    if !output.status.success() {
      anyhow::bail!(
        "pg_restore failed ({}): {}",
        output.status,
        String::from_utf8_lossy(&output.stderr).trim()
      );
    }
    Ok(())
  }
}

#[cfg(test)]
mod tests {
  #[test]
  fn database_urls_become_libpq_environment() {
    let env = super::pg_env("postgres://jft:p%40ss@db.internal:5433/jft?sslmode=require").unwrap();
    let get = |k: &str| env.iter().find(|(n, _)| *n == k).map(|(_, v)| v.as_str());
    assert_eq!(get("PGHOST"), Some("db.internal"));
    assert_eq!(get("PGPORT"), Some("5433"));
    assert_eq!(get("PGUSER"), Some("jft"));
    assert_eq!(get("PGPASSWORD"), Some("p@ss"));
    assert_eq!(get("PGDATABASE"), Some("jft"));
    assert_eq!(get("PGSSLMODE"), Some("require"));
    assert!(super::pg_env("mysql://x@y/z").is_err());
  }
}
