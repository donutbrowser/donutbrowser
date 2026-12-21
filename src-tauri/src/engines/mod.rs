//! Browser engines other than Wayfern, and the engine manager.
//!
//! Wayfern stays exactly as it is: its manifest, downloads, terms, token and
//! generation allowance are handled by `wayfern_manager`, `api_client` and
//! `downloader`, and nothing here touches them. This module adds open-source
//! Chromium as a second engine (`BrowserType::Chromium`): snapshot builds from
//! the public Chromium bucket, verified against the bucket's object metadata,
//! or a Chromium already installed on the machine.

pub mod chromium;
pub mod commands;
pub mod install;
#[cfg(test)]
mod isolation_test;
pub mod snapshots;

pub use install::chromium_executable_in;

use snapshots::{ArchiveDigests, SnapshotClient, SnapshotObject};
use std::path::{Path, PathBuf};

fn checksum_unavailable(version: &str) -> String {
  serde_json::json!({
    "code": "BROWSER_CHECKSUM_UNAVAILABLE",
    "params": { "browser": "Chromium", "version": version }
  })
  .to_string()
}

fn snapshot_unavailable(detail: impl std::fmt::Display) -> String {
  crate::backend_error_with_detail("CHROMIUM_SNAPSHOT_UNAVAILABLE", detail)
}

pub(crate) fn platform_unsupported() -> String {
  let (os, arch) = crate::browser_version_manager::host_platform();
  serde_json::json!({
    "code": "ENGINE_PLATFORM_UNSUPPORTED",
    "params": { "engine": "Chromium", "platform": format!("{os}-{arch}") }
  })
  .to_string()
}

/// The snapshot archive of `version` (a revision) for this machine, with the
/// metadata its download is checked against.
pub async fn snapshot_object_for(version: &str) -> Result<SnapshotObject, String> {
  let platform = snapshots::host_platform().ok_or_else(platform_unsupported)?;
  let revision = snapshots::is_revision_version(version)
    .then(|| snapshots::parse_revision(version))
    .flatten()
    .ok_or_else(|| snapshot_unavailable(format!("{version} is not a snapshot revision")))?;
  match SnapshotClient::new().object(&platform, revision).await {
    Ok(Some(object)) => Ok(object),
    Ok(None) => Err(snapshot_unavailable(format!(
      "{}/{revision} has no {}",
      platform.folder, platform.archive
    ))),
    Err(e) => {
      log::warn!("Chromium snapshot metadata unavailable revision={revision} err=\"{e}\"");
      Err(checksum_unavailable(version))
    }
  }
}

/// The newest snapshot for this machine.
pub async fn latest_snapshot() -> Result<SnapshotObject, String> {
  let platform = snapshots::host_platform().ok_or_else(platform_unsupported)?;
  SnapshotClient::new().latest(&platform).await.map_err(|e| {
    log::warn!(
      "Chromium latest snapshot unavailable platform={} err=\"{}\"",
      platform.folder,
      crate::log_redaction::text(&e)
    );
    snapshot_unavailable(e)
  })
}

/// Check a downloaded archive against the metadata it was downloaded for.
/// A mismatch deletes the archive and fails with `BROWSER_CHECKSUM_MISMATCH`.
pub async fn verify_snapshot_archive(
  path: &Path,
  object: &SnapshotObject,
  version: &str,
) -> Result<ArchiveDigests, String> {
  let archive = path.to_path_buf();
  let digests = tokio::task::spawn_blocking(move || snapshots::digest_file(&archive))
    .await
    .map_err(|e| crate::backend_error_with_detail("INTERNAL_ERROR", e))?
    .map_err(|e| crate::backend_error_with_detail("INTERNAL_ERROR", e))?;
  if let Err(mismatch) = snapshots::verify_digests(object, &digests) {
    log::warn!(
      "Checksum mismatch, archive deleted browser=chromium version={version} field={} expected={} actual={}",
      mismatch.field,
      mismatch.expected,
      mismatch.actual
    );
    let _ = std::fs::remove_file(path);
    return Err(
      serde_json::json!({
        "code": "BROWSER_CHECKSUM_MISMATCH",
        "params": { "browser": "Chromium", "version": version }
      })
      .to_string(),
    );
  }
  log::debug!(
    "Checksum verified browser=chromium version={version} md5={} crc32c={} sha256={}",
    digests.md5_base64,
    digests.crc32c_base64,
    digests.sha256_hex
  );
  Ok(digests)
}

/// Record a verified, unpacked snapshot in its version folder.
pub async fn finish_snapshot_install(
  install_dir: PathBuf,
  version: String,
  object: SnapshotObject,
  digests: ArchiveDigests,
) -> Result<install::InstallRecord, String> {
  let platform = snapshots::host_platform().ok_or_else(platform_unsupported)?;
  let record = tokio::task::spawn_blocking(move || {
    install::record_snapshot_install(&install_dir, &version, platform.folder, &object, &digests)
  })
  .await
  .map_err(|e| crate::backend_error_with_detail("INTERNAL_ERROR", e))?
  .map_err(|e| crate::backend_error_with_detail("INTERNAL_ERROR", e))?;
  log::info!(
    "Chromium snapshot recorded version={} revision={} sha256={} signature={:?}",
    record.version,
    record.snapshot.as_ref().map_or(0, |s| s.revision),
    record
      .snapshot
      .as_ref()
      .map_or("-", |s| s.archive_sha256.as_str()),
    record.signature.status
  );
  Ok(record)
}
