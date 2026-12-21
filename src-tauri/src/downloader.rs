use reqwest::Client;
use serde::{Deserialize, Serialize};
use std::io;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use tokio_util::sync::CancellationToken;

use crate::api_client::ApiClient;
use crate::browser::{create_browser, BrowserType};
use crate::browser_version_manager::DownloadInfo;
use crate::events;
use crate::log_redaction::Plain;

// Maximum time to wait for the next chunk of a streaming download before treating
// the connection as stalled. Converts an indefinite hang into a terminal error so
// the UI can surface it and the caller can move on / retry.
const STREAM_IDLE_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(60);

// Sent on both the asset request and its checksum sidecar so the CDN sees one
// consistent client for the pair.
const DOWNLOAD_USER_AGENT: &str = "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/136.0.0.0 Safari/537.36";

// When each download ("browser-version") last moved: bytes received or
// unpacked. `unless_stalled` reads it.
static LAST_PROGRESS: std::sync::LazyLock<
  Mutex<std::collections::HashMap<String, std::time::Instant>>,
> = std::sync::LazyLock::new(|| Mutex::new(std::collections::HashMap::new()));

// How often `unless_stalled` looks at the progress.
const STALL_CHECK_INTERVAL: std::time::Duration = std::time::Duration::from_secs(5);

/// Record that the download of `browser` `version` moved.
pub(crate) fn note_progress(browser: &str, version: &str) {
  if let Ok(mut moved) = LAST_PROGRESS.lock() {
    moved.insert(format!("{browser}-{version}"), std::time::Instant::now());
  }
}

/// Run `download` until it ends, or until neither its transfer nor its
/// extraction has moved for `stall`; `None` then. A slow connection keeps
/// moving, so only a hang stops it.
pub(crate) async fn unless_stalled<T>(
  download: impl std::future::Future<Output = T>,
  browser: &str,
  version: &str,
  stall: std::time::Duration,
) -> Option<T> {
  let started = std::time::Instant::now();
  let key = format!("{browser}-{version}");
  tokio::pin!(download);
  loop {
    tokio::select! {
      result = &mut download => return Some(result),
      () = tokio::time::sleep(STALL_CHECK_INTERVAL.min(stall)) => {
        let moved = LAST_PROGRESS
          .lock()
          .ok()
          .and_then(|moved| moved.get(&key).copied())
          .filter(|at| *at > started)
          .unwrap_or(started);
        if moved.elapsed() >= stall {
          return None;
        }
      }
    }
  }
}

/// Stop counting `browser` `version` as installed, after the browser itself
/// found files of it missing. The marker keeps the folder from counting; the
/// next download of that version clears it.
pub fn discard_install(browser: &str, version: &str) {
  let dir = crate::app_dirs::binaries_dir().join(browser).join(version);
  if let Err(e) = std::fs::write(dir.join(crate::browser::INSTALLING_MARKER), b"") {
    log::warn!(
      "Incomplete install not marked browser={} version={} err=\"{e}\"",
      Plain(browser),
      Plain(version)
    );
  }
  let registry = crate::downloaded_browsers_registry::DownloadedBrowsersRegistry::instance();
  registry.remove_browser(browser, version);
  if let Err(e) = registry.save() {
    log::warn!(
      "Registry update failed browser={} version={} err=\"{e}\"",
      Plain(browser),
      Plain(version)
    );
  }
  log::warn!(
    "Install incomplete, discarded browser={} version={}",
    Plain(browser),
    Plain(version)
  );
}

/// Remove everything in `dir` but `keep`.
fn remove_all_but(dir: &Path, keep: &Path) -> std::io::Result<()> {
  for entry in std::fs::read_dir(dir)? {
    let entry = entry?;
    let path = entry.path();
    if path == keep {
      continue;
    }
    if entry.file_type()?.is_dir() {
      std::fs::remove_dir_all(&path)?;
    } else {
      std::fs::remove_file(&path)?;
    }
  }
  Ok(())
}

// Global state to track currently downloading browser-version pairs
static DOWNLOADING_BROWSERS: std::sync::LazyLock<
  std::sync::Arc<Mutex<std::collections::HashSet<String>>>,
> = std::sync::LazyLock::new(|| std::sync::Arc::new(Mutex::new(std::collections::HashSet::new())));
static DOWNLOAD_CANCELLATION_TOKENS: std::sync::LazyLock<
  std::sync::Arc<Mutex<std::collections::HashMap<String, CancellationToken>>>,
> = std::sync::LazyLock::new(|| std::sync::Arc::new(Mutex::new(std::collections::HashMap::new())));

/// Clears a browser-version pair from the in-flight download maps on every
/// exit path of `download_browser_full`. A leaked key would permanently report
/// "already being downloaded" for that version until app restart.
struct InFlightDownload(String);

impl Drop for InFlightDownload {
  fn drop(&mut self) {
    if let Ok(mut downloading) = DOWNLOADING_BROWSERS.lock() {
      downloading.remove(&self.0);
    }
    if let Ok(mut tokens) = DOWNLOAD_CANCELLATION_TOKENS.lock() {
      tokens.remove(&self.0);
    }
  }
}

#[derive(Debug, Serialize, Deserialize, Clone)]
pub struct DownloadProgress {
  pub browser: String,
  pub version: String,
  pub downloaded_bytes: u64,
  pub total_bytes: Option<u64>,
  pub percentage: f64,
  pub speed_bytes_per_sec: f64,
  pub eta_seconds: Option<f64>,
  pub stage: String, // "downloading", "extracting", "verifying"
  /// Why an "error" stage happened: a coded backend error or plain text.
  #[serde(skip_serializing_if = "Option::is_none")]
  pub error: Option<String>,
}

impl DownloadProgress {
  /// The terminal event for a download that stopped, so the UI can show why.
  /// A reason without a code becomes `BROWSER_DOWNLOAD_FAILED`: the raw text
  /// (a network library's message) is logged, never shown.
  pub fn failed(browser: &str, version: &str, error: Option<String>) -> Self {
    let error = error.map(|e| {
      if e.starts_with('{') {
        e
      } else {
        crate::backend_error("BROWSER_DOWNLOAD_FAILED")
      }
    });
    Self {
      browser: browser.to_string(),
      version: version.to_string(),
      downloaded_bytes: 0,
      total_bytes: None,
      percentage: 0.0,
      speed_bytes_per_sec: 0.0,
      eta_seconds: None,
      stage: "error".to_string(),
      error,
    }
  }
}

/// What a downloaded archive is checked against.
enum ExpectedArchive {
  /// The SHA-256 the asset's `.sha256` sidecar publishes (Wayfern).
  Sha256(String),
  /// The Cloud Storage metadata of a Chromium snapshot archive.
  Snapshot(crate::engines::snapshots::SnapshotObject),
}

/// A Chromium snapshot archive that matched its metadata, and its digests,
/// for the install record.
pub struct VerifiedSnapshot {
  pub object: crate::engines::snapshots::SnapshotObject,
  pub digests: crate::engines::snapshots::ArchiveDigests,
}

pub struct Downloader {
  client: Client,
  api_client: &'static ApiClient,
  registry: &'static crate::downloaded_browsers_registry::DownloadedBrowsersRegistry,
  version_service: &'static crate::browser_version_manager::BrowserVersionManager,
  extractor: &'static crate::extraction::Extractor,
}

impl Downloader {
  fn new() -> Self {
    Self {
      client: Client::builder()
        .connect_timeout(std::time::Duration::from_secs(30))
        // Per-read idle timeout: if the connection stalls mid-stream with no bytes
        // for this long, the read fails instead of hanging forever. This is the
        // transport-level guard; the streaming loop also wraps each read in an
        // explicit tokio timeout as defense-in-depth.
        .read_timeout(STREAM_IDLE_TIMEOUT)
        .build()
        .unwrap_or_else(|_| Client::new()),
      api_client: ApiClient::instance(),
      registry: crate::downloaded_browsers_registry::DownloadedBrowsersRegistry::instance(),
      version_service: crate::browser_version_manager::BrowserVersionManager::instance(),
      extractor: crate::extraction::Extractor::instance(),
    }
  }

  pub fn instance() -> &'static Downloader {
    &DOWNLOADER
  }

  #[cfg(test)]
  pub fn new_for_test() -> Self {
    Self {
      client: Client::new(),
      api_client: ApiClient::instance(),
      registry: crate::downloaded_browsers_registry::DownloadedBrowsersRegistry::instance(),
      version_service: crate::browser_version_manager::BrowserVersionManager::instance(),
      extractor: crate::extraction::Extractor::instance(),
    }
  }

  #[cfg(test)]
  pub async fn download_file(
    &self,
    download_url: &str,
    dest_path: &Path,
    filename: &str,
  ) -> Result<PathBuf, Box<dyn std::error::Error + Send + Sync>> {
    let file_path = dest_path.join(filename);

    let response = self
      .client
      .get(download_url)
      .header(
        "User-Agent",
        "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36",
      )
      .send()
      .await?;

    if !response.status().is_success() {
      return Err(
        format!(
          "Download failed with HTTP status {}",
          response.status().as_u16()
        )
        .into(),
      );
    }

    let mut file = std::fs::OpenOptions::new()
      .create(true)
      .truncate(true)
      .write(true)
      .open(&file_path)?;

    let mut stream = response.bytes_stream();
    use futures_util::StreamExt;
    while let Some(chunk) = stream.next().await {
      let chunk = chunk?;
      io::copy(&mut chunk.as_ref(), &mut file)?;
    }

    Ok(file_path)
  }

  /// Resolve the actual download URL for browsers that need dynamic asset resolution
  pub async fn resolve_download_url(
    &self,
    browser_type: BrowserType,
    version: &str,
    download_info: &DownloadInfo,
  ) -> Result<String, Box<dyn std::error::Error + Send + Sync>> {
    match browser_type {
      BrowserType::Wayfern => {
        // For Wayfern, get the download URL from version.json
        let version_info = self
          .api_client
          .fetch_wayfern_version_with_caching(true)
          .await?;

        // Never substitute: downloading the current build into the requested
        // version's directory would register a mislabeled install.
        if version_info.version != version {
          return Err(
            serde_json::json!({
              "code": "WAYFERN_VERSION_NOT_AVAILABLE",
              "params": { "requested": version, "current": version_info.version }
            })
            .to_string()
            .into(),
          );
        }

        // Take the build that the local file name was made for, so the name and the bytes always
        // describe the same platform.
        let download_url =
          crate::browser_version_manager::wayfern_slot_of_archive(&download_info.filename, version)
            .and_then(|slot| version_info.downloads.get(slot).cloned().flatten())
            .ok_or_else(|| {
              let (os, arch) = Self::get_platform_info();
              format!(
                "No compatible download found for Wayfern on {os}/{arch}. Available platforms: {}",
                version_info
                  .downloads
                  .iter()
                  .filter_map(|(k, v)| if v.is_some() { Some(k.as_str()) } else { None })
                  .collect::<Vec<_>>()
                  .join(", ")
              )
            })?;

        Ok(download_url)
      }
      // The generation-pinned link of the snapshot archive, so the bytes are
      // exactly the object whose metadata the download is checked against.
      BrowserType::Chromium => Ok(
        crate::engines::snapshot_object_for(version)
          .await?
          .media_link,
      ),
    }
  }

  /// Get platform and architecture information
  fn get_platform_info() -> (String, String) {
    crate::browser_version_manager::host_platform()
  }

  pub async fn download_browser<R: tauri::Runtime>(
    &self,
    _app_handle: &tauri::AppHandle<R>,
    browser_type: BrowserType,
    version: &str,
    download_info: &DownloadInfo,
    dest_path: &Path,
    cancel_token: Option<&CancellationToken>,
  ) -> Result<(PathBuf, Option<VerifiedSnapshot>), Box<dyn std::error::Error + Send + Sync>> {
    let file_path = dest_path.join(&download_info.filename);

    // What the archive is checked against, fetched before the transfer
    // starts: an asset nobody can verify costs one small request to reject
    // here, or a wasted gigabyte to reject later.
    let (download_url, expected) = match browser_type {
      // Every Wayfern asset is published with a `<asset>.sha256` sidecar.
      BrowserType::Wayfern => {
        let download_url = self
          .resolve_download_url(browser_type.clone(), version, download_info)
          .await?;
        let expected_sha256 = self
          .fetch_expected_archive_checksum(&download_url, browser_type.display_name(), version)
          .await?;
        (download_url, ExpectedArchive::Sha256(expected_sha256))
      }
      // A Chromium snapshot has no sidecar; Cloud Storage's own size, MD5 and
      // CRC32C of the object are what it is checked against.
      BrowserType::Chromium => {
        let object = crate::engines::snapshot_object_for(version).await?;
        (object.media_link.clone(), ExpectedArchive::Snapshot(object))
      }
    };

    let file_path = self
      .stream_download(
        browser_type.clone(),
        version,
        &download_url,
        file_path,
        cancel_token,
      )
      .await?;

    // Hashing a multi-gigabyte archive takes seconds, so tell the UI what the
    // pause is for instead of leaving the bar sitting at 100%.
    let _ = events::emit(
      "download-progress",
      &DownloadProgress {
        browser: browser_type.as_str().to_string(),
        version: version.to_string(),
        downloaded_bytes: 0,
        total_bytes: None,
        percentage: 100.0,
        speed_bytes_per_sec: 0.0,
        eta_seconds: None,
        stage: "verifying".to_string(),
        error: None,
      },
    );
    let verified = match expected {
      ExpectedArchive::Sha256(expected_sha256) => {
        verify_archive_checksum(
          &file_path,
          &expected_sha256,
          browser_type.display_name(),
          version,
        )
        .await?;
        None
      }
      ExpectedArchive::Snapshot(object) => {
        let digests = crate::engines::verify_snapshot_archive(&file_path, &object, version).await?;
        Some(VerifiedSnapshot { object, digests })
      }
    };

    Ok((file_path, verified))
  }

  /// Fetch `<asset>.sha256` and return the digest it publishes for the asset.
  /// Every failure mode maps to `BROWSER_CHECKSUM_UNAVAILABLE`; the specifics
  /// go to the log.
  async fn fetch_expected_archive_checksum(
    &self,
    download_url: &str,
    browser: &str,
    version: &str,
  ) -> Result<String, Box<dyn std::error::Error + Send + Sync>> {
    let unavailable = || -> Box<dyn std::error::Error + Send + Sync> {
      serde_json::json!({
        "code": "BROWSER_CHECKSUM_UNAVAILABLE",
        "params": { "browser": browser, "version": version }
      })
      .to_string()
      .into()
    };

    let sidecar_url = checksum_sidecar_url(download_url);
    let response = match self
      .client
      .get(&sidecar_url)
      .header("User-Agent", DOWNLOAD_USER_AGENT)
      .send()
      .await
    {
      Ok(response) if response.status().is_success() => response,
      Ok(response) => {
        log::warn!(
          "Checksum sidecar request failed browser={browser} version={version} status={}",
          response.status().as_u16()
        );
        return Err(unavailable());
      }
      Err(e) => {
        log::warn!(
          "Checksum sidecar request failed browser={browser} version={version} err=\"{}\"",
          crate::log_redaction::text(&e.to_string())
        );
        return Err(crate::system_proxy::explain(&e).map_or_else(unavailable, Into::into));
      }
    };

    let sidecar_text = match response.text().await {
      Ok(text) => text,
      Err(e) => {
        log::warn!("Checksum sidecar read failed browser={browser} version={version} err=\"{e}\"");
        return Err(unavailable());
      }
    };

    let asset_name = asset_filename_from_url(download_url);
    let Some(expected) = crate::checksum::parse_sidecar_digest(&sidecar_text, asset_name) else {
      log::warn!(
        "Checksum sidecar has no digest for the asset browser={browser} version={version} asset={}",
        Plain(asset_name)
      );
      return Err(unavailable());
    };
    Ok(expected)
  }

  async fn stream_download(
    &self,
    browser_type: BrowserType,
    version: &str,
    download_url: &str,
    file_path: PathBuf,
    cancel_token: Option<&CancellationToken>,
  ) -> Result<PathBuf, Box<dyn std::error::Error + Send + Sync>> {
    // In-session resume: a large (~1GB) download over a flaky connection can
    // drop mid-stream. Rather than surfacing the first stall/chunk error as a
    // terminal failure (which forces the user to re-click and risks the CDN
    // answering 200 = full restart), re-issue a ranged GET and keep appending to
    // the same partial file. `existing_size` is re-read from disk each pass so
    // the Range offset always matches the bytes already flushed.
    let max_send_retries = 5u32;
    let mut restarts = StreamRestarts::default();
    let start_time = std::time::Instant::now();

    use futures_util::StreamExt;
    use std::fs::OpenOptions;
    use std::io::Write;

    loop {
      // Determine how much of a partial file we already have on disk.
      let mut existing_size: u64 = std::fs::metadata(&file_path).map(|m| m.len()).unwrap_or(0);

      // Build request with retry logic for transient connect/timeout errors.
      let mut response: Option<reqwest::Response> = None;
      for attempt in 0..=max_send_retries {
        let mut request = self
          .client
          .get(download_url)
          .header("User-Agent", DOWNLOAD_USER_AGENT);

        if existing_size > 0 {
          request = request.header("Range", format!("bytes={existing_size}-"));
        }

        match request.send().await {
          Ok(resp) => {
            log::debug!(
              "Download response status={} content_length={:?} offset={existing_size} attempt={}",
              resp.status().as_u16(),
              resp.content_length(),
              attempt + 1
            );
            if resp.status().as_u16() == 416 && existing_size > 0 {
              // The requested range is past the end of the object. Parse
              // `Content-Range: bytes */total`: if the partial already covers the
              // whole object it is complete (keep it); otherwise it is corrupt or
              // oversized, so discard and restart from scratch.
              let server_total = resp
                .headers()
                .get(reqwest::header::CONTENT_RANGE)
                .and_then(|v| v.to_str().ok())
                .and_then(|s| s.rsplit('/').next())
                .and_then(|t| t.trim().parse::<u64>().ok());
              let partial_is_complete = match server_total {
                Some(total) => existing_size >= total,
                None => true,
              };
              if partial_is_complete {
                log::debug!("Archive already complete bytes={existing_size}");
                return Ok(file_path);
              }
              let _ = std::fs::remove_file(&file_path);
              existing_size = 0;
              log::debug!("Download range refused for an incomplete partial, restarting from 0");
              continue;
            }
            response = Some(resp);
            break;
          }
          Err(e) => {
            // Through a system proxy, a second connect failure in a row means
            // the proxy is the problem. Five more attempts would only keep the
            // bar at 0% for minutes before saying the same thing.
            if attempt > 0 {
              if let Some(proxy_error) = crate::system_proxy::explain(&e) {
                log::warn!(
                  "Download request failed through the system proxy attempt={} err=\"{}\"",
                  attempt + 1,
                  crate::log_redaction::text(&e.to_string())
                );
                return Err(proxy_error.into());
              }
            }
            let is_retryable = e.is_connect() || e.is_timeout() || e.is_request();
            if is_retryable && attempt < max_send_retries {
              let delay = 2u64.pow(attempt.min(4));
              log::debug!(
                "Download request failed attempt={} retry_in_s={delay} err=\"{}\"",
                attempt + 1,
                crate::log_redaction::text(&e.to_string())
              );
              tokio::time::sleep(std::time::Duration::from_secs(delay)).await;
            } else {
              return Err(format!("Download failed after {} attempts: {}", attempt + 1, e).into());
            }
          }
        }
      }
      let response = response.ok_or_else(|| -> Box<dyn std::error::Error + Send + Sync> {
        "Download failed: no response received".into()
      })?;

      // Check if the response is successful (200 OK or 206 Partial Content)
      if !(response.status().is_success() || response.status().as_u16() == 206) {
        return Err(
          format!(
            "Download failed with HTTP status {}",
            response.status().as_u16()
          )
          .into(),
        );
      }

      // Determine total size
      let mut total_size = response.content_length();

      // If resuming (206) and Content-Range is present, parse total
      if response.status().as_u16() == 206 {
        if let Some(content_range) = response.headers().get(reqwest::header::CONTENT_RANGE) {
          if let Ok(cr) = content_range.to_str() {
            // Format: bytes start-end/total
            if let Some(total) = cr
              .rsplit('/')
              .next()
              .and_then(|t| t.trim().parse::<u64>().ok())
            {
              total_size = Some(total);
            }
          }
        } else if let Some(len) = response.headers().get(reqwest::header::CONTENT_LENGTH) {
          // Fallback: total = existing + incoming length
          if let Ok(len_str) = len.to_str() {
            if let Ok(incoming) = len_str.parse::<u64>() {
              total_size = Some(existing_size + incoming);
            }
          }
        }
      } else if existing_size > 0 && response.status().is_success() {
        // Server ignored range or we asked from 0; if 200 and existing file has content, start fresh
        // Truncate existing file so we don't append duplicate bytes
        let _ = std::fs::remove_file(&file_path);
        existing_size = 0;
      }

      // If the existing file already matches the total size, skip the download
      if existing_size > 0 {
        if let Some(total) = total_size {
          if existing_size >= total {
            log::debug!("Archive already complete bytes={existing_size}");
            return Ok(file_path);
          }
        }
      }

      let mut downloaded = existing_size;
      let mut last_update = std::time::Instant::now();

      // Emit initial progress AFTER we've established total size and resume state
      let initial_percentage = match total_size {
        Some(total) if total > 0 => (existing_size as f64 / total as f64) * 100.0,
        _ => 0.0,
      };
      let _ = events::emit(
        "download-progress",
        &DownloadProgress {
          browser: browser_type.as_str().to_string(),
          version: version.to_string(),
          downloaded_bytes: existing_size,
          total_bytes: total_size,
          percentage: initial_percentage,
          speed_bytes_per_sec: 0.0,
          eta_seconds: None,
          stage: "downloading".to_string(),
          error: None,
        },
      );

      // Open file in append mode (resuming) or create new.
      // Wrap in BufWriter with a large buffer to reduce the number of disk writes,
      // which dramatically improves download speed on Windows (NTFS + Defender overhead).
      let raw_file = OpenOptions::new()
        .create(true)
        .append(true)
        .open(&file_path)?;
      let mut file = io::BufWriter::with_capacity(8 * 1024 * 1024, raw_file);
      let mut stream = response.bytes_stream();

      // On a mid-stream failure (idle stall or chunk error) we record it here and,
      // after flushing what we have, decide whether to resume or give up.
      let mut retryable_stream_err: Option<String> = None;

      loop {
        // Wrap each read in an idle timeout so a stalled connection (no bytes flowing)
        // surfaces as a retryable error instead of awaiting forever.
        let next = match tokio::time::timeout(STREAM_IDLE_TIMEOUT, stream.next()).await {
          Ok(item) => item,
          Err(_) => {
            retryable_stream_err = Some(format!(
              "Download stalled: no data received for {}s",
              STREAM_IDLE_TIMEOUT.as_secs()
            ));
            break;
          }
        };
        let Some(chunk) = next else {
          break;
        };
        if let Some(token) = cancel_token {
          if token.is_cancelled() {
            let _ = file.flush();
            drop(file);
            let _ = std::fs::remove_file(&file_path);
            return Err("Download cancelled".into());
          }
        }
        let chunk = match chunk {
          Ok(c) => c,
          Err(e) => {
            retryable_stream_err = Some(format!("Download chunk error: {e}"));
            break;
          }
        };
        file.write_all(&chunk)?;
        downloaded += chunk.len() as u64;

        let now = std::time::Instant::now();
        // Update progress every 100ms to avoid too many events
        if now.duration_since(last_update).as_millis() >= 100 {
          let elapsed = start_time.elapsed().as_secs_f64();
          // Compute speed based only on bytes downloaded in this session to avoid inflated values when resuming
          let downloaded_since_start = downloaded.saturating_sub(existing_size);
          let speed = if elapsed > 0.0 {
            downloaded_since_start as f64 / elapsed
          } else {
            0.0
          };
          let percentage = match total_size {
            Some(total) if total > 0 => (downloaded as f64 / total as f64) * 100.0,
            _ => 0.0,
          };
          let eta = if speed > 0.0 {
            total_size.map(|total| total.saturating_sub(downloaded) as f64 / speed)
          } else {
            None
          };

          note_progress(browser_type.as_str(), version);
          let _ = events::emit(
            "download-progress",
            &DownloadProgress {
              browser: browser_type.as_str().to_string(),
              version: version.to_string(),
              downloaded_bytes: downloaded,
              total_bytes: total_size,
              percentage,
              speed_bytes_per_sec: speed,
              eta_seconds: eta,
              stage: "downloading".to_string(),
              error: None,
            },
          );
          last_update = now;
        }
      }

      // Always flush what we have so a resume (this pass or a later run) starts
      // from the correct on-disk offset.
      file.flush()?;
      drop(file);

      let Some(err) = retryable_stream_err else {
        return Ok(file_path);
      };

      // Re-check cancellation before scheduling a retry.
      if let Some(token) = cancel_token {
        if token.is_cancelled() {
          let _ = std::fs::remove_file(&file_path);
          return Err("Download cancelled".into());
        }
      }
      let Some(restart) = restarts.resume_after(downloaded) else {
        // Keep the partial on disk so a later run (or app restart) can resume.
        return Err(err.into());
      };
      let delay = 2u64.pow(restart.min(4));
      log::debug!(
        "Download stream broke, resuming offset={downloaded} restart={restart}/{} retry_in_s={delay} err=\"{}\"",
        StreamRestarts::LIMIT,
        crate::log_redaction::text(&err.to_string())
      );
      tokio::time::sleep(std::time::Duration::from_secs(delay)).await;
    }
  }

  /// Download a browser binary, verify it, and register it in the downloaded browsers registry
  pub async fn download_browser_full(
    &self,
    app_handle: &tauri::AppHandle,
    browser_str: String,
    version: String,
  ) -> Result<String, Box<dyn std::error::Error + Send + Sync>> {
    // Wayfern's terms govern Wayfern's downloads. Open-source Chromium is not
    // covered by them and does not wait for them.
    let terms_manager = crate::wayfern_terms::WayfernTermsManager::instance();
    if browser_str != "chromium"
      && terms_manager.is_supported_wayfern_downloaded()
      && !terms_manager.is_terms_accepted()
    {
      return Err("Please accept Wayfern Terms and Conditions before downloading browsers".into());
    }

    // Validate the browser type before touching the in-flight maps so a bad
    // request can't leave state behind.
    let browser_type =
      BrowserType::from_str(&browser_str).map_err(|e| format!("Invalid browser type: {e}"))?;
    let browser = create_browser(browser_type.clone());

    // For Wayfern, only the currently published version can be fetched.
    // Requesting any other not-yet-downloaded version is an error — silently
    // substituting the latest would install a version the caller never asked
    // for while the response still echoes the requested one. The fetch must
    // succeed too: proceeding unverified would let resolve_download_url fetch
    // the current build into the requested version's directory (a mislabeled
    // install), and that URL resolution needs the same endpoint anyway.
    if browser_str == "wayfern" && !self.registry.is_browser_downloaded(&browser_str, &version) {
      let info = self
        .api_client
        .fetch_wayfern_version_with_caching(true)
        .await
        .map_err(|e| format!("Failed to determine the current Wayfern version: {e}"))?;
      if info.version != version {
        return Err(
          serde_json::json!({
            "code": "WAYFERN_VERSION_NOT_AVAILABLE",
            "params": { "requested": version, "current": info.version }
          })
          .to_string()
          .into(),
        );
      }
    }

    let started = std::time::Instant::now();
    // Check if this browser-version pair is already being downloaded
    let download_key = format!("{browser_str}-{version}");
    let cancel_token = {
      let mut downloading = DOWNLOADING_BROWSERS.lock().unwrap();
      if downloading.contains(&download_key) {
        return Err(format!("Browser '{browser_str}' version '{version}' is already being downloaded. Please wait for the current download to complete.").into());
      }
      // Mark this browser-version pair as being downloaded
      downloading.insert(download_key.clone());

      let token = CancellationToken::new();
      let mut tokens = DOWNLOAD_CANCELLATION_TOKENS.lock().unwrap();
      tokens.insert(download_key.clone(), token.clone());
      token
    };
    // Cleared on drop, whatever exit path this function takes.
    let _in_flight = InFlightDownload(download_key.clone());

    let binaries_dir = crate::app_dirs::binaries_dir();

    // Check if registry thinks it's downloaded, but also verify files actually exist
    if self.registry.is_browser_downloaded(&browser_str, &version) {
      let actually_exists = browser.is_version_downloaded(&version, &binaries_dir);

      if actually_exists {
        return Ok(version);
      } else {
        // Registry says it's downloaded but files don't exist - clean up registry
        log::info!(
          "Removed stale registry entry browser={} version={}",
          Plain(&browser_str),
          Plain(&version)
        );
        self.registry.remove_browser(&browser_str, &version);
        self
          .registry
          .save()
          .map_err(|e| format!("Failed to save cleaned registry: {e}"))?;
      }
    }

    // Check if browser is supported on current platform before attempting download
    if !self
      .version_service
      .is_browser_supported(&browser_str)
      .unwrap_or(false)
    {
      return Err(
        format!(
          "Browser '{}' is not supported on your platform ({} {}). Supported browsers: {}",
          browser_str,
          std::env::consts::OS,
          std::env::consts::ARCH,
          self.version_service.get_supported_browsers().join(", ")
        )
        .into(),
      );
    }

    let download_info = self
      .version_service
      .get_download_info(&browser_str, &version)
      .map_err(|e| format!("Failed to get download info: {e}"))?;

    // Create browser directory
    let mut browser_dir = binaries_dir.clone();
    browser_dir.push(&browser_str);
    browser_dir.push(&version);

    std::fs::create_dir_all(&browser_dir)
      .map_err(|e| format!("Failed to create browser directory: {e}"))?;

    // Mark download as started (but don't add to registry yet)
    self
      .registry
      .mark_download_started(&browser_str, &version, browser_dir.clone());

    // Attempt to download the archive. If the download fails but an archive with the
    // expected filename already exists (manual download), continue using that file.
    let (download_path, verified_snapshot) = match self
      .download_browser(
        app_handle,
        browser_type.clone(),
        &version,
        &download_info,
        &browser_dir,
        Some(&cancel_token),
      )
      .await
    {
      Ok(downloaded) => downloaded,
      Err(e) => {
        // Do NOT continue with extraction on failed downloads. Partial files may exist but are invalid.
        // Clean registry entry and stop here so the UI can show a single, clear error.
        let _ = self.registry.remove_browser(&browser_str, &version);
        let _ = self.registry.save();

        // Emit a terminal stage so the UI stops spinning. A user cancellation maps to
        // "cancelled"; any other failure (network error, stall timeout, bad status)
        // maps to "error" so the frontend can show a concrete error toast.
        let failure = contextualize("Failed to download browser", e);
        let progress = if cancel_token.is_cancelled() {
          DownloadProgress {
            stage: "cancelled".to_string(),
            ..DownloadProgress::failed(&browser_str, &version, None)
          }
        } else {
          DownloadProgress::failed(&browser_str, &version, Some(failure.to_string()))
        };
        let _ = events::emit("download-progress", &progress);

        return Err(failure);
      }
    };

    // Use the extraction module
    if download_info.is_archive {
      // An attempt that ended after extracting leaves its files here, and the
      // archive's top folder would land beside them as a second copy of the
      // browser. Extract into a folder that holds only the archive.
      if let Err(e) = remove_all_but(&browser_dir, &download_path) {
        log::warn!(
          "Earlier extraction cleanup failed browser={} version={} err=\"{e}\"",
          Plain(&browser_str),
          Plain(&version)
        );
      }
      let marker = browser_dir.join(crate::browser::INSTALLING_MARKER);
      let extraction: Result<(), Box<dyn std::error::Error + Send + Sync>> =
        match std::fs::write(&marker, b"") {
          Err(e) => Err(format!("Failed to mark the install as in progress: {e}").into()),
          Ok(()) => self
            .extractor
            .extract_browser(
              app_handle,
              browser_type.clone(),
              &version,
              &download_path,
              &browser_dir,
            )
            .await
            .and_then(|_| {
              std::fs::remove_file(&marker)
                .map_err(|e| format!("Failed to finish the install: {e}").into())
            }),
        };
      // The archive stays until verification succeeds.
      match extraction {
        Ok(()) => {}
        Err(e) => {
          // The next attempt downloads again. The marker stays when a file
          // cannot be deleted, so the rest never counts as installed.
          if let Err(cleanup) = remove_all_but(&browser_dir, &marker) {
            log::warn!(
              "Failed install cleanup failed browser={} version={} err=\"{cleanup}\"",
              Plain(&browser_str),
              Plain(&version)
            );
          } else {
            let _ = std::fs::remove_dir_all(&browser_dir);
          }

          let _ = self.registry.remove_browser(&browser_str, &version);
          let _ = self.registry.save();

          // Emit error stage so the UI shows a toast
          let progress = DownloadProgress {
            browser: browser_str.clone(),
            version: version.clone(),
            downloaded_bytes: 0,
            total_bytes: None,
            percentage: 0.0,
            speed_bytes_per_sec: 0.0,
            eta_seconds: None,
            stage: "error".to_string(),
            error: None,
          };
          let _ = events::emit("download-progress", &progress);

          return Err(format!("Failed to extract browser: {e}").into());
        }
      }

      // Give filesystem a moment to settle after extraction
      tokio::time::sleep(tokio::time::Duration::from_millis(500)).await;
    }

    // Emit verification progress
    let progress = DownloadProgress {
      browser: browser_str.clone(),
      version: version.clone(),
      downloaded_bytes: 0,
      total_bytes: None,
      percentage: 100.0,
      speed_bytes_per_sec: 0.0,
      eta_seconds: None,
      stage: "verifying".to_string(),
      error: None,
    };
    let _ = events::emit("download-progress", &progress);

    // Verify the browser was downloaded correctly
    // Use the browser's own verification method
    if !browser.is_version_downloaded(&version, &binaries_dir) {
      // Provide detailed error information for debugging
      let browser_dir = binaries_dir.join(&browser_str).join(&version);
      let mut error_details = format!(
        "Browser download completed but verification failed for {} {}. Expected directory: {}",
        browser_str,
        version,
        browser_dir.display()
      );

      // List what files actually exist
      if browser_dir.exists() {
        error_details.push_str("\nFiles found in directory:");
        if let Ok(entries) = std::fs::read_dir(&browser_dir) {
          for entry in entries.flatten() {
            let path = entry.path();
            let file_type = if path.is_dir() { "DIR" } else { "FILE" };
            error_details.push_str(&format!("\n  {} {}", file_type, path.display()));
          }
        } else {
          error_details.push_str("\n  (Could not read directory contents)");
        }
      } else {
        error_details.push_str("\nDirectory does not exist!");
      }

      // Do not delete files on verification failure; keep archive for manual retry.
      let _ = self.registry.remove_browser(&browser_str, &version);
      let _ = self.registry.save();

      // Emit a terminal error stage so the UI shows an error instead of spinning.
      let progress = DownloadProgress {
        browser: browser_str.clone(),
        version: version.clone(),
        downloaded_bytes: 0,
        total_bytes: None,
        percentage: 0.0,
        speed_bytes_per_sec: 0.0,
        eta_seconds: None,
        stage: "error".to_string(),
        error: None,
      };
      let _ = events::emit("download-progress", &progress);

      return Err(error_details.into());
    }

    // A snapshot keeps the record of where it came from and what was checked,
    // next to its files. Without it the install cannot be verified later, so
    // it does not count as installed.
    if let Some(verified) = verified_snapshot {
      if let Err(e) = crate::engines::finish_snapshot_install(
        browser_dir.clone(),
        version.clone(),
        verified.object,
        verified.digests,
      )
      .await
      {
        let _ = std::fs::write(browser_dir.join(crate::browser::INSTALLING_MARKER), b"");
        let _ = self.registry.remove_browser(&browser_str, &version);
        let _ = self.registry.save();
        let _ = events::emit(
          "download-progress",
          DownloadProgress::failed(&browser_str, &version, Some(e.clone())),
        );
        return Err(e.into());
      }
    }

    // Mark completion in registry - only now add to registry after verification
    if let Err(e) =
      self
        .registry
        .mark_download_completed(&browser_str, &version, browser_dir.clone())
    {
      log::warn!(
        "Registry update failed browser={} version={} err=\"{e}\"",
        Plain(&browser_str),
        Plain(&version)
      );
    }
    self
      .registry
      .save()
      .map_err(|e| format!("Failed to save registry: {e}"))?;

    // Now that verification succeeded, remove the archive file if it exists
    if download_info.is_archive {
      let archive_path = browser_dir.join(&download_info.filename);
      if archive_path.exists() {
        if let Err(e) = std::fs::remove_file(&archive_path) {
          log::warn!("Archive delete after install failed err=\"{e}\"");
        }
      }
    }

    log::info!(
      "Browser installed browser={} version={} elapsed_ms={}",
      Plain(&browser_str),
      Plain(&version),
      started.elapsed().as_millis()
    );

    // Emit completion
    let progress = DownloadProgress {
      browser: browser_str.clone(),
      version: version.clone(),
      downloaded_bytes: 0,
      total_bytes: None,
      percentage: 100.0,
      speed_bytes_per_sec: 0.0,
      eta_seconds: Some(0.0),
      stage: "completed".to_string(),
      error: None,
    };
    let _ = events::emit("download-progress", &progress);

    // Auto-update non-running profiles to the latest installed version and cleanup unused binaries
    {
      let app_handle_for_update = app_handle.clone();
      let browser_for_update = browser_str.clone();
      let version_for_update = version.clone();
      tauri::async_runtime::spawn(async move {
        let auto_updater = crate::auto_updater::AutoUpdater::instance();

        // A profile that is open right now cannot be switched to the new binary
        // yet, so it only gets a pending update. That entry has to exist before
        // cleanup runs: cleanup keeps a version only while it is in use or
        // pending, and would otherwise delete what was just downloaded.
        match auto_updater
          .auto_update_profile_versions(
            &app_handle_for_update,
            &browser_for_update,
            &version_for_update,
          )
          .await
        {
          Ok(updated) => {
            if !updated.is_empty() {
              log::info!(
                "Profiles moved to installed browser count={} browser={} version={}",
                updated.len(),
                Plain(&browser_for_update),
                Plain(&version_for_update)
              );
            }
          }
          Err(e) => {
            log::warn!(
              "Moving profiles to installed browser failed browser={} version={} err=\"{e}\"",
              Plain(&browser_for_update),
              Plain(&version_for_update)
            );
          }
        }

        match auto_updater.update_profiles_to_latest_installed(&app_handle_for_update) {
          Ok(updated) => {
            if !updated.is_empty() {
              log::info!(
                "Profiles moved to the latest installed browser count={}",
                updated.len()
              );
            }
          }
          Err(e) => {
            log::warn!("Moving profiles to the latest installed browser failed err=\"{e}\"");
          }
        }

        let registry = crate::downloaded_browsers_registry::DownloadedBrowsersRegistry::instance();
        if let Err(e) = registry.cleanup_unused_binaries() {
          log::warn!("Unused browser cleanup after install failed err=\"{e}\"");
        }
      });
    }

    Ok(version)
  }
}

/// Offset of a URL's query or fragment, or its length when it has neither.
fn url_path_end(url: &str) -> usize {
  url.find(['?', '#']).unwrap_or(url.len())
}

/// The `<asset>.sha256` published next to every browser asset. Any query or
/// fragment stays at the end so a signed URL keeps working.
fn checksum_sidecar_url(download_url: &str) -> String {
  let (base, suffix) = download_url.split_at(url_path_end(download_url));
  format!("{base}.sha256{suffix}")
}

/// Last path segment of `url`. This is the name a `sha256sum` sidecar records,
/// and it is not the local filename: the local one is built from the running
/// platform, while this one is whatever the publisher called the asset.
fn asset_filename_from_url(url: &str) -> &str {
  url[..url_path_end(url)].rsplit('/').next().unwrap_or("")
}

/// Compare the finished archive against the digest published beside it. A
/// mismatch means the bytes on disk are not the asset the manifest promised,
/// so the file is deleted instead of being handed to the extractor.
async fn verify_archive_checksum(
  file_path: &Path,
  expected: &str,
  browser: &str,
  version: &str,
) -> Result<(), Box<dyn std::error::Error + Send + Sync>> {
  let hash_path = file_path.to_path_buf();
  let actual = tokio::task::spawn_blocking(move || crate::checksum::sha256_file(&hash_path))
    .await
    .map_err(|e| -> Box<dyn std::error::Error + Send + Sync> {
      format!("Checksum task failed: {e}").into()
    })??;

  if actual.eq_ignore_ascii_case(expected) {
    log::debug!("Checksum verified browser={browser} version={version} sha256={actual}");
    return Ok(());
  }

  log::warn!(
    "Checksum mismatch, archive deleted browser={browser} version={version} expected={expected} actual={actual}"
  );
  let _ = std::fs::remove_file(file_path);
  Err(
    serde_json::json!({
      "code": "BROWSER_CHECKSUM_MISMATCH",
      "params": { "browser": browser, "version": version }
    })
    .to_string()
    .into(),
  )
}

/// Prefix the calling context onto a bare message, but leave an already-coded
/// backend error alone: `wrap_backend_error` only passes a payload through
/// when it still starts with `{`, so prefixing one would strip the code and
/// the frontend would fall back to the untranslated INTERNAL_ERROR text.
fn contextualize(
  context: &str,
  e: impl std::fmt::Display,
) -> Box<dyn std::error::Error + Send + Sync> {
  let msg = e.to_string();
  if msg.starts_with('{') {
    msg.into()
  } else {
    format!("{context}: {msg}").into()
  }
}

/// Check if a specific browser-version pair is currently being downloaded
pub fn is_downloading(browser: &str, version: &str) -> bool {
  let download_key = format!("{browser}-{version}");
  let downloading = DOWNLOADING_BROWSERS.lock().unwrap();
  downloading.contains(&download_key)
}

/// Wait until no download of a browser-version pair runs, and answer whether
/// that version is installed then.
pub async fn wait_for_download(browser: &str, version: &str) -> bool {
  while is_downloading(browser, version) {
    tokio::time::sleep(std::time::Duration::from_millis(500)).await;
  }
  crate::downloaded_browsers_registry::DownloadedBrowsersRegistry::instance()
    .is_browser_downloaded(browser, version)
}

/// Test-only: mark a browser-version pair as in flight so guards that consult
/// `is_downloading` can be exercised without running a real download. Clear it
/// again with `clear_download_state_for_browser`.
#[cfg(test)]
pub fn mark_downloading_for_test(browser: &str, version: &str) {
  DOWNLOADING_BROWSERS
    .lock()
    .unwrap()
    .insert(format!("{browser}-{version}"));
}

/// Clear all in-progress download bookkeeping for a browser.
///
/// Used as a last-resort cleanup when a download future is abandoned (e.g. dropped
/// by an outer timeout) before its own error path could run. Matches by the
/// `"{browser}-"` key prefix rather than an exact version so no stuck key is left
/// behind even when the caller doesn't know which version was actually in flight.
pub fn clear_download_state_for_browser(browser: &str) {
  let prefix = format!("{browser}-");
  {
    let mut downloading = DOWNLOADING_BROWSERS.lock().unwrap();
    downloading.retain(|key| !key.starts_with(&prefix));
  }
  {
    let mut tokens = DOWNLOAD_CANCELLATION_TOKENS.lock().unwrap();
    tokens.retain(|key, _| !key.starts_with(&prefix));
  }
}

#[tauri::command]
pub async fn download_browser(
  app_handle: tauri::AppHandle,
  browser_str: String,
  version: String,
) -> Result<String, String> {
  let downloader = Downloader::instance();
  let browser = Plain(&browser_str).to_string();
  let requested = Plain(&version).to_string();
  downloader
    .download_browser_full(&app_handle, browser_str, version)
    .await
    .map_err(|e| {
      let err = e.to_string();
      if err.contains("Download cancelled") {
        log::info!("Browser download cancelled browser={browser} version={requested}");
      } else if err.contains("is already being downloaded") {
        log::info!(
          "Browser download skipped, already running browser={browser} version={requested}"
        );
      } else {
        log::error!(
          "Browser download failed browser={browser} version={requested} err=\"{}\"",
          crate::log_redaction::text(&err)
        );
      }
      crate::wrap_backend_error(e, "Failed to download browser")
    })
}

#[tauri::command]
pub async fn cancel_download(browser_str: String, version: String) -> Result<(), String> {
  let download_key = format!("{browser_str}-{version}");
  let token = {
    let tokens = DOWNLOAD_CANCELLATION_TOKENS.lock().unwrap();
    tokens.get(&download_key).cloned()
  };

  if let Some(token) = token {
    token.cancel();
    Ok(())
  } else {
    Err(format!(
      "No active download found for {browser_str} {version}"
    ))
  }
}

/// Resumes of a download whose stream broke. A pass that got further than any
/// before starts the count again, so a link that drops every few minutes
/// still finishes a 2 GB archive; passes that get no further give up.
#[derive(Default)]
struct StreamRestarts {
  furthest: u64,
  since_progress: u32,
}

impl StreamRestarts {
  const LIMIT: u32 = 5;

  /// The number of this resume after a break with `reached` bytes on disk,
  /// or `None` to give up.
  fn resume_after(&mut self, reached: u64) -> Option<u32> {
    if reached > self.furthest {
      self.furthest = reached;
      self.since_progress = 0;
    }
    if self.since_progress >= Self::LIMIT {
      return None;
    }
    self.since_progress += 1;
    Some(self.since_progress)
  }
}

// Global singleton instance
static DOWNLOADER: std::sync::LazyLock<Downloader> = std::sync::LazyLock::new(Downloader::new);

#[cfg(test)]
mod tests {
  use super::*;

  use tempfile::TempDir;
  use wiremock::matchers::{method, path};
  use wiremock::{Mock, MockServer, ResponseTemplate};

  #[test]
  fn a_failed_event_carries_a_code_never_raw_text() {
    let raw = DownloadProgress::failed(
      "wayfern",
      "1",
      Some("error sending request for url (https://example.test)".into()),
    );
    assert_eq!(
      raw.error.as_deref(),
      Some(r#"{"code":"BROWSER_DOWNLOAD_FAILED"}"#)
    );
    let coded = crate::backend_error("SYSTEM_PROXY_UNREACHABLE");
    let kept = DownloadProgress::failed("wayfern", "1", Some(coded.clone()));
    assert_eq!(kept.error, Some(coded));
    assert_eq!(DownloadProgress::failed("wayfern", "1", None).error, None);
  }

  #[tokio::test]
  async fn a_slow_download_that_keeps_moving_is_not_cut_off() {
    let stall = std::time::Duration::from_millis(300);
    let slow = async {
      for _ in 0..20 {
        note_progress("stall-test", "moving");
        tokio::time::sleep(std::time::Duration::from_millis(50)).await;
      }
      "done"
    };
    assert_eq!(
      unless_stalled(slow, "stall-test", "moving", stall).await,
      Some("done"),
      "a second of steady progress outlives a 300 ms stall limit"
    );

    let hung = tokio::time::sleep(std::time::Duration::from_secs(5));
    let started = std::time::Instant::now();
    assert_eq!(
      unless_stalled(hung, "stall-test", "hung", stall).await,
      None
    );
    assert!(started.elapsed() < std::time::Duration::from_secs(2));
  }

  #[test]
  fn a_download_resumes_while_each_break_gets_further() {
    let mut restarts = StreamRestarts::default();
    for reached in 1..=20 {
      assert_eq!(restarts.resume_after(reached * 1_000), Some(1));
    }
    for n in 2..=StreamRestarts::LIMIT {
      assert_eq!(restarts.resume_after(20_000), Some(n));
    }
    assert_eq!(restarts.resume_after(20_000), None);
    assert_eq!(
      restarts.resume_after(5_000),
      None,
      "a restart from 0 is no progress"
    );
    assert_eq!(restarts.resume_after(20_001), Some(1));
  }

  #[test]
  fn only_the_archive_is_left_before_extraction() {
    let dir = TempDir::new().unwrap();
    let archive = dir.path().join("wayfern.tar.xz");
    std::fs::write(&archive, b"archive").unwrap();
    std::fs::write(dir.path().join("chrome"), b"earlier").unwrap();
    std::fs::create_dir_all(dir.path().join("wayfern-1-linux-x64-portable/locales")).unwrap();

    remove_all_but(dir.path(), &archive).unwrap();

    let left: Vec<_> = std::fs::read_dir(dir.path())
      .unwrap()
      .map(|entry| entry.unwrap().path())
      .collect();
    assert_eq!(left, vec![archive]);
  }

  #[tokio::test]
  async fn test_download_file_with_progress() {
    let server = MockServer::start().await;
    let downloader = Downloader::new_for_test();

    let temp_dir = TempDir::new().unwrap();
    let dest_path = temp_dir.path();

    let test_content = b"This is a test file content for download simulation";

    Mock::given(method("GET"))
      .and(path("/test-download"))
      .respond_with(
        ResponseTemplate::new(200)
          .set_body_bytes(test_content)
          .insert_header("content-length", test_content.len().to_string())
          .insert_header("content-type", "application/octet-stream"),
      )
      .mount(&server)
      .await;

    let download_url = format!("{}/test-download", server.uri());

    let result = downloader
      .download_file(&download_url, dest_path, "test-file.dmg")
      .await;

    assert!(result.is_ok());
    let downloaded_file = result.unwrap();
    assert!(downloaded_file.exists());

    let downloaded_content = std::fs::read(&downloaded_file).unwrap();
    assert_eq!(downloaded_content, test_content);
  }

  #[tokio::test]
  async fn test_download_file_network_error() {
    let server = MockServer::start().await;
    let downloader = Downloader::new_for_test();

    let temp_dir = TempDir::new().unwrap();
    let dest_path = temp_dir.path();

    Mock::given(method("GET"))
      .and(path("/missing-file"))
      .respond_with(ResponseTemplate::new(404))
      .mount(&server)
      .await;

    let download_url = format!("{}/missing-file", server.uri());

    let result = downloader
      .download_file(&download_url, dest_path, "missing-file.dmg")
      .await;

    assert!(result.is_err());
  }

  #[tokio::test]
  async fn test_download_file_chunked_response() {
    let server = MockServer::start().await;
    let downloader = Downloader::new_for_test();

    let temp_dir = TempDir::new().unwrap();
    let dest_path = temp_dir.path();

    let test_content = vec![42u8; 1024]; // 1KB of data

    Mock::given(method("GET"))
      .and(path("/chunked-download"))
      .respond_with(
        ResponseTemplate::new(200)
          .set_body_bytes(test_content.clone())
          .insert_header("content-length", test_content.len().to_string())
          .insert_header("content-type", "application/octet-stream"),
      )
      .mount(&server)
      .await;

    let download_url = format!("{}/chunked-download", server.uri());

    let result = downloader
      .download_file(&download_url, dest_path, "chunked-file.dmg")
      .await;

    assert!(result.is_ok());
    let downloaded_file = result.unwrap();
    assert!(downloaded_file.exists());

    let downloaded_content = std::fs::read(&downloaded_file).unwrap();
    assert_eq!(downloaded_content.len(), test_content.len());
  }

  // Stand-in archive body for the checksum tests. Digests are computed from
  // it rather than hardcoded, so the fixture and the assertion cannot drift.
  const ARCHIVE_BODY: &[u8] = b"wayfern archive bytes";

  fn digest_of(bytes: &[u8]) -> String {
    let temp_dir = TempDir::new().unwrap();
    let path = temp_dir.path().join("archive.zip");
    std::fs::write(&path, bytes).unwrap();
    crate::checksum::sha256_file(&path).unwrap()
  }

  #[test]
  fn test_checksum_sidecar_url_appends_to_the_asset_path() {
    assert_eq!(
      checksum_sidecar_url("https://download.wayfern.com/wayfern-151_windows_x64.zip"),
      "https://download.wayfern.com/wayfern-151_windows_x64.zip.sha256"
    );
    // A signed URL keeps its query, so the sidecar stays reachable.
    assert_eq!(
      checksum_sidecar_url("https://cdn.example.com/a.zip?token=abc&exp=1"),
      "https://cdn.example.com/a.zip.sha256?token=abc&exp=1"
    );
    assert_eq!(
      checksum_sidecar_url("https://cdn.example.com/a.zip#frag"),
      "https://cdn.example.com/a.zip.sha256#frag"
    );
  }

  #[test]
  fn test_asset_filename_from_url_takes_the_publisher_name() {
    // Deliberately different from the local filename, which is built from the
    // running platform and would never match a sidecar entry.
    assert_eq!(
      asset_filename_from_url("https://download.wayfern.com/wayfern-151.0.7922.71_windows_x64.zip"),
      "wayfern-151.0.7922.71_windows_x64.zip"
    );
    assert_eq!(
      asset_filename_from_url("https://cdn.example.com/dir/a.tar.xz?token=abc"),
      "a.tar.xz"
    );
    assert_eq!(asset_filename_from_url("https://cdn.example.com/"), "");
  }

  #[tokio::test]
  async fn test_fetch_expected_archive_checksum_reads_the_sidecar() {
    let server = MockServer::start().await;
    let downloader = Downloader::new_for_test();
    let digest = digest_of(ARCHIVE_BODY);

    Mock::given(method("GET"))
      .and(path("/wayfern-151_windows_x64.zip.sha256"))
      .respond_with(
        ResponseTemplate::new(200)
          .set_body_string(format!("{digest}  wayfern-151_windows_x64.zip\n")),
      )
      .mount(&server)
      .await;

    let url = format!("{}/wayfern-151_windows_x64.zip", server.uri());
    let expected = downloader
      .fetch_expected_archive_checksum(&url, "wayfern", "151")
      .await
      .expect("sidecar should resolve");

    assert_eq!(expected, digest);
  }

  #[tokio::test]
  async fn test_fetch_expected_archive_checksum_fails_when_the_sidecar_is_missing() {
    let server = MockServer::start().await;
    let downloader = Downloader::new_for_test();

    Mock::given(method("GET"))
      .and(path("/wayfern-151_windows_x64.zip.sha256"))
      .respond_with(ResponseTemplate::new(404))
      .mount(&server)
      .await;

    let url = format!("{}/wayfern-151_windows_x64.zip", server.uri());
    let error = downloader
      .fetch_expected_archive_checksum(&url, "wayfern", "151")
      .await
      .expect_err("an unverifiable asset must not be downloaded")
      .to_string();

    assert!(
      error.contains("BROWSER_CHECKSUM_UNAVAILABLE") && error.contains("151"),
      "expected a coded, translatable error, got: {error}"
    );
  }

  #[tokio::test]
  async fn test_fetch_expected_archive_checksum_rejects_a_sidecar_without_a_digest() {
    let server = MockServer::start().await;
    let downloader = Downloader::new_for_test();

    // A CDN that answers 200 with an error page must not be read as a digest.
    Mock::given(method("GET"))
      .and(path("/wayfern-151_windows_x64.zip.sha256"))
      .respond_with(ResponseTemplate::new(200).set_body_string("<!doctype html><title>404</title>"))
      .mount(&server)
      .await;

    let url = format!("{}/wayfern-151_windows_x64.zip", server.uri());
    let error = downloader
      .fetch_expected_archive_checksum(&url, "wayfern", "151")
      .await
      .expect_err("an unparsable sidecar must not pass")
      .to_string();

    assert!(
      error.contains("BROWSER_CHECKSUM_UNAVAILABLE"),
      "expected a coded error, got: {error}"
    );
  }

  #[tokio::test]
  async fn test_verify_archive_checksum_accepts_a_matching_digest() {
    let temp_dir = TempDir::new().unwrap();
    let archive = temp_dir.path().join("wayfern.zip");
    std::fs::write(&archive, ARCHIVE_BODY).unwrap();
    let digest = crate::checksum::sha256_file(&archive).unwrap();

    // Case is normalized on both sides, so an uppercase sidecar still matches.
    verify_archive_checksum(
      &archive,
      &digest.to_ascii_uppercase(),
      "wayfern",
      "151.0.7922.71",
    )
    .await
    .expect("a matching digest should verify");

    assert!(archive.exists(), "a verified archive must be kept");
  }

  #[tokio::test]
  async fn test_verify_archive_checksum_rejects_and_deletes_a_mismatch() {
    let temp_dir = TempDir::new().unwrap();
    let archive = temp_dir.path().join("wayfern.zip");
    // The file on disk is the wrong asset entirely, which is what a mislinked
    // manifest slot delivers, while the sidecar describes the right one.
    std::fs::write(&archive, b"a macOS disk image, not a windows zip").unwrap();
    let expected = digest_of(ARCHIVE_BODY);

    let error = verify_archive_checksum(&archive, &expected, "wayfern", "151.0.7922.71")
      .await
      .expect_err("a mismatched digest must fail")
      .to_string();

    assert!(
      error.contains("BROWSER_CHECKSUM_MISMATCH") && error.contains("151.0.7922.71"),
      "expected a coded, translatable error, got: {error}"
    );
    assert!(
      !archive.exists(),
      "an archive that failed verification must be deleted, not extracted"
    );
  }

  #[test]
  fn test_contextualize_preserves_a_coded_backend_error() {
    // A coded payload must survive untouched: wrap_backend_error only passes
    // it through while it still starts with '{'.
    let coded = r#"{"code":"BROWSER_CHECKSUM_MISMATCH","params":{"browser":"wayfern"}}"#;
    assert_eq!(
      contextualize("Failed to download browser", coded).to_string(),
      coded
    );

    // A bare message still gets its context.
    assert_eq!(
      contextualize("Failed to download browser", "connection reset").to_string(),
      "Failed to download browser: connection reset"
    );
  }

  #[test]
  fn test_clear_download_state_for_browser_removes_stuck_keys() {
    // Simulate a download future that was abandoned without running its own cleanup,
    // leaving stuck bookkeeping for a version that differs from the requested one.
    let key = "wayfern-1.2.3-resolved".to_string();
    {
      let mut downloading = DOWNLOADING_BROWSERS.lock().unwrap();
      downloading.insert(key.clone());
    }
    {
      let mut tokens = DOWNLOAD_CANCELLATION_TOKENS.lock().unwrap();
      tokens.insert(key.clone(), CancellationToken::new());
    }

    // A different browser's in-progress state must be left untouched.
    let other = "chromium-9.9.9".to_string();
    {
      let mut downloading = DOWNLOADING_BROWSERS.lock().unwrap();
      downloading.insert(other.clone());
    }

    clear_download_state_for_browser("wayfern");

    assert!(
      !is_downloading("wayfern", "1.2.3-resolved"),
      "stuck wayfern key should be cleared even when version differs from request"
    );
    {
      let tokens = DOWNLOAD_CANCELLATION_TOKENS.lock().unwrap();
      assert!(
        !tokens.contains_key(&key),
        "stuck wayfern cancellation token should be cleared"
      );
    }
    assert!(
      is_downloading("chromium", "9.9.9"),
      "unrelated browser's download state must be preserved"
    );

    // Cleanup so we don't leak global state into other tests.
    clear_download_state_for_browser("wayfern");
    clear_download_state_for_browser("chromium");
  }

  #[tokio::test]
  async fn a_waiter_returns_when_the_running_download_ends() {
    let root = tempfile::tempdir().unwrap();
    let _guard = crate::app_dirs::set_test_data_dir(root.path().to_path_buf());
    let key = "waited-browser-1.0".to_string();
    DOWNLOADING_BROWSERS.lock().unwrap().insert(key.clone());
    let download = tokio::spawn(async move {
      tokio::time::sleep(std::time::Duration::from_millis(100)).await;
      drop(InFlightDownload(key));
    });
    assert!(!wait_for_download("waited-browser", "1.0").await);
    assert!(!is_downloading("waited-browser", "1.0"));
    download.await.unwrap();
  }
}
