//! Moving a profile's browser files between this device and storage.
//!
//! Each file is tried a few times. A failure that may pass (the network, a
//! busy server) fails the sync, which the scheduler runs again. A file that
//! can never pass is left out, unless the profile is of no use without it.

use super::client::SyncClient;
use super::encryption;
use super::incoming::{slot, Incoming};
use super::manifest::ManifestFileEntry;
use super::types::*;
use crate::events;
use chrono::{DateTime, Utc};
use futures_util::{FutureExt, StreamExt};
use std::collections::{HashMap, HashSet};
use std::fs;
use std::path::{Component, Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

/// Files moving at a time.
const FILES_AT_ONCE: usize = 32;
/// Files whose URLs are asked for together. A URL lives an hour, so a long
/// sync asks for the next ones only when it gets there.
const URLS_AT_ONCE: usize = 256;
/// The waits between the tries of one file.
const RETRY_WAITS: [Duration; 2] = [Duration::from_millis(500), Duration::from_secs(2)];

/// Files a profile is of no use without: a sync that cannot move one of them
/// stops instead of leaving it out.
const CRITICAL_FILE_PATTERNS: &[&str] = &[
  "os_crypt_key",
  "Cookies",
  "Login Data",
  "Local Storage",
  "Local State",
  "Preferences",
  "Secure Preferences",
  "Web Data",
  "Extension Cookies",
  "cookies.sqlite",
  "key4.db",
  "logins.json",
  "cert9.db",
  "places.sqlite",
  "formhistory.sqlite",
  "permissions.sqlite",
  "prefs.js",
  "storage.sqlite",
];

fn is_critical_file(path: &str) -> bool {
  CRITICAL_FILE_PATTERNS
    .iter()
    .any(|pattern| path.contains(pattern))
}

/// How many failed paths to name before collapsing the rest into a count.
const MAX_LISTED_FAILURES: usize = 10;

/// One failed transfer: the file and the cause.
type Failure = (String, String);

/// The message for critical files that cannot be moved. Whatever breaks a
/// sync usually breaks every file the same way, so it names the first cause
/// once and a few of the files.
fn critical_failure_message(action: &str, failures: &[Failure]) -> String {
  let listed: Vec<&str> = failures
    .iter()
    .take(MAX_LISTED_FAILURES)
    .map(|(path, _)| path.as_str())
    .collect();
  let hidden = failures.len().saturating_sub(listed.len());
  let files = if hidden > 0 {
    format!("{} (and {hidden} more)", listed.join(", "))
  } else {
    listed.join(", ")
  };
  let cause = failures
    .first()
    .map(|(_, cause)| format!(" Cause: {cause}.{}", storage_endpoint_hint(cause)))
    .unwrap_or_default();
  format!("Critical files failed to {action}: {files}.{cause} Sync aborted to prevent data loss.")
}

/// The one fix worth naming when a transfer dies at connect.
///
/// Transfers can go straight to the storage host named in the presigned URL,
/// not through the sync server, so a self-hosted server that signs URLs
/// against an address only it can resolve fails every file here while its own
/// `/health` and `/readyz` stay green. The setting lives on the server, where
/// the person is not looking.
fn storage_endpoint_hint(cause: &str) -> &'static str {
  let cause = cause.to_ascii_lowercase();
  let never_connected = [
    "connection failed",
    "timed out",
    "dns",
    "error sending request",
  ]
  .iter()
  .any(|marker| cause.contains(marker));
  if never_connected {
    " The storage host in the presigned URL could not be reached from this device. \
     On a self-hosted server, set S3_PUBLIC_ENDPOINT to an address this device can reach."
  } else {
    ""
  }
}

/// Whether a path from a manifest may be joined onto a profile directory. The
/// manifest is remote-controlled (a compromised server, a teammate), and an
/// absolute path or one with `..` would write or delete anywhere.
pub(super) fn is_safe_manifest_path(path: &str) -> bool {
  let p = Path::new(path);
  !path.is_empty()
    && !p.is_absolute()
    && p
      .components()
      .all(|c| matches!(c, Component::Normal(_) | Component::CurDir))
}

/// How a resume record names an uploaded file: by its content too, so a file
/// that changed since is sent again.
fn transfer_done_key(file: &ManifestFileEntry) -> String {
  format!("{}\n{}", file.path, file.hash)
}

/// The files an interrupted upload already sent. (A download keeps its files
/// in `incoming` instead.)
#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
struct UploadRecord {
  profile_id: String,
  direction: String,
  started_at: String,
  completed_files: HashSet<String>,
}

impl UploadRecord {
  /// Another device may have replaced a file since.
  const MAX_AGE_HOURS: i64 = 12;

  fn path(profile_dir: &Path) -> PathBuf {
    profile_dir.join(".donut-sync").join("resume-state.json")
  }

  fn load(profile_dir: &Path, profile_id: &str) -> Self {
    let stored: Option<Self> = fs::read_to_string(Self::path(profile_dir))
      .ok()
      .and_then(|content| serde_json::from_str(&content).ok());
    stored
      .filter(|s| s.profile_id == profile_id && s.direction == "upload")
      .filter(|s| {
        DateTime::parse_from_rfc3339(&s.started_at).is_ok_and(|started| {
          (Utc::now() - started.with_timezone(&Utc)).num_hours() <= Self::MAX_AGE_HOURS
        })
      })
      .unwrap_or_else(|| Self {
        profile_id: profile_id.to_string(),
        direction: "upload".to_string(),
        started_at: Utc::now().to_rfc3339(),
        completed_files: HashSet::new(),
      })
  }

  fn save(&self, profile_dir: &Path) {
    let path = Self::path(profile_dir);
    let saved = path
      .parent()
      .map_or(Ok(()), fs::create_dir_all)
      .and_then(|()| fs::write(&path, serde_json::to_vec(self)?));
    if let Err(e) = saved {
      log::debug!("Upload record not saved err=\"{e}\"");
    }
  }
}

/// Forgets which files an upload sent, once the manifest names them.
pub(super) fn forget_upload_record(profile_dir: &Path) {
  let _ = fs::remove_file(UploadRecord::path(profile_dir));
}

/// Tells the frontend how far a transfer is, a few times a second.
struct Progress {
  profile_id: String,
  profile_name: String,
  phase: &'static str,
  total_files: u64,
  total_bytes: u64,
  completed_files: AtomicU64,
  completed_bytes: AtomicU64,
  failed_count: AtomicU64,
  started: Instant,
  last_emit: Mutex<Option<Instant>>,
}

impl Progress {
  const EVERY: Duration = Duration::from_millis(250);

  fn new(files: &ProfileFiles<'_>, phase: &'static str, all: &[ManifestFileEntry]) -> Self {
    Self {
      profile_id: files.profile_id.to_string(),
      profile_name: files.profile_name.to_string(),
      phase,
      total_files: all.len() as u64,
      total_bytes: all.iter().map(|f| f.size).sum(),
      completed_files: AtomicU64::new(0),
      completed_bytes: AtomicU64::new(0),
      failed_count: AtomicU64::new(0),
      started: Instant::now(),
      last_emit: Mutex::new(None),
    }
  }

  /// Files an earlier try already moved.
  fn skip<'f>(&self, done: impl Iterator<Item = &'f ManifestFileEntry>) -> u64 {
    let mut count = 0;
    for file in done {
      count += 1;
      self.completed_bytes.fetch_add(file.size, Ordering::Relaxed);
    }
    self.completed_files.fetch_add(count, Ordering::Relaxed);
    count
  }

  fn moved(&self, bytes: u64) {
    self.completed_files.fetch_add(1, Ordering::Relaxed);
    self.completed_bytes.fetch_add(bytes, Ordering::Relaxed);
    self.emit_sometimes();
  }

  fn failed(&self) {
    self.completed_files.fetch_add(1, Ordering::Relaxed);
    self.failed_count.fetch_add(1, Ordering::Relaxed);
    self.emit_sometimes();
  }

  fn emit_sometimes(&self) {
    {
      let mut last = self
        .last_emit
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
      if last.is_some_and(|at| at.elapsed() < Self::EVERY) {
        return;
      }
      *last = Some(Instant::now());
    }
    self.emit();
  }

  fn emit(&self) {
    let completed_bytes = self.completed_bytes.load(Ordering::Relaxed);
    let speed = (completed_bytes as f64 / self.started.elapsed().as_secs_f64().max(0.1)) as u64;
    let left = self.total_bytes.saturating_sub(completed_bytes);
    let _ = events::emit(
      "profile-sync-progress",
      serde_json::json!({
        "profile_id": self.profile_id,
        "profile_name": self.profile_name,
        "phase": self.phase,
        "completed_files": self.completed_files.load(Ordering::Relaxed),
        "total_files": self.total_files,
        "completed_bytes": completed_bytes,
        "total_bytes": self.total_bytes,
        "speed_bytes_per_sec": speed,
        "eta_seconds": left.checked_div(speed).unwrap_or(0),
        "failed_count": self.failed_count.load(Ordering::Relaxed),
      }),
    );
  }
}

/// A profile's files, here and in storage.
pub(super) struct ProfileFiles<'a> {
  pub client: &'a SyncClient,
  pub profile_id: &'a str,
  pub profile_name: &'a str,
  pub profile_dir: &'a Path,
  /// Seals the files of an end-to-end encrypted profile.
  pub key: Option<[u8; 32]>,
  /// The team's part of the namespace, or empty.
  pub key_prefix: &'a str,
  pub cancel: &'a Arc<AtomicBool>,
}

/// What an upload left in storage.
#[derive(Debug, Default)]
pub(super) struct Uploaded {
  /// Each file as it was sent.
  pub stored: Vec<ManifestFileEntry>,
  /// Files that can never be sent.
  pub left_out: usize,
}

/// A downloaded file waiting in `incoming`.
#[derive(Debug, PartialEq)]
pub(super) struct Staged {
  pub path: String,
  pub slot: String,
  /// What came down, and what the manifest says.
  pub hash: String,
  pub wanted: String,
}

#[derive(Debug, Default)]
pub(super) struct Fetched {
  pub staged: Vec<Staged>,
  /// Files the manifest names and storage does not have.
  pub missing: Vec<ManifestFileEntry>,
}

/// The tries one file has left.
struct Tries<'a> {
  path: &'a str,
  waits: std::slice::Iter<'static, Duration>,
}

impl<'a> Tries<'a> {
  fn of(path: &'a str) -> Self {
    Self {
      path,
      waits: RETRY_WAITS.iter(),
    }
  }

  /// Waits for the next try, or gives `error` back when another would change
  /// nothing or none is left.
  async fn again(&mut self, error: SyncError) -> SyncResult<()> {
    let Some(wait) = self.waits.next().filter(|_| !error.is_refusal()) else {
      return Err(error);
    };
    log::debug!("File transfer retry path={} err=\"{error}\"", self.path);
    tokio::time::sleep(*wait).await;
    Ok(())
  }
}

/// How one file's transfer ended, when it did not fail the sync.
enum Moved<T> {
  Done(T),
  /// The file is not there to move.
  Absent,
  /// It can never be moved, and why.
  Never(String),
}

impl ProfileFiles<'_> {
  fn stop_if_cancelled(&self) -> SyncResult<()> {
    if self.cancel.load(Ordering::Relaxed) {
      return Err(SyncError::Cancelled);
    }
    Ok(())
  }

  /// Sends `files` to storage.
  pub async fn upload(&self, files: &[ManifestFileEntry]) -> SyncResult<Uploaded> {
    let mut uploaded = Uploaded::default();
    if files.is_empty() {
      return Ok(uploaded);
    }
    let mut record = UploadRecord::load(self.profile_dir, self.profile_id);
    let (done, todo): (Vec<_>, Vec<_>) = files
      .iter()
      .partition(|f| record.completed_files.contains(&transfer_done_key(f)));
    let progress = Progress::new(self, "uploading", files);
    let resumed = progress.skip(done.iter().copied());
    if resumed > 0 {
      log::info!(
        "Profile upload resumed profile={} done={resumed} left={}",
        self.profile_id,
        todo.len()
      );
    }
    uploaded.stored.extend(done.into_iter().cloned());
    progress.emit();

    let mut critical: Vec<Failure> = Vec::new();
    let mut left_out: Vec<Failure> = Vec::new();
    let mut outcome = Ok(());
    'all: for chunk in todo.chunks(URLS_AT_ONCE) {
      let urls = match self.upload_urls(chunk).await {
        Ok(urls) => urls,
        Err(e) => {
          outcome = Err(e);
          break;
        }
      };
      let sends: Vec<_> = chunk
        .iter()
        .map(|&file| self.send(file, &urls).map(move |sent| (file, sent)).boxed())
        .collect();
      let mut sends = futures_util::stream::iter(sends).buffer_unordered(FILES_AT_ONCE);
      while let Some((file, sent)) = sends.next().await {
        match sent {
          Ok(Moved::Done(stored)) => {
            progress.moved(file.size);
            record.completed_files.insert(transfer_done_key(&stored));
            uploaded.stored.push(stored);
          }
          Ok(Moved::Absent) => progress.moved(0),
          Ok(Moved::Never(cause)) => {
            progress.failed();
            if is_critical_file(&file.path) {
              critical.push((file.path.clone(), cause));
            } else {
              left_out.push((file.path.clone(), cause));
            }
          }
          Err(e) => {
            progress.failed();
            outcome = Err(e);
            break 'all;
          }
        }
      }
    }
    record.save(self.profile_dir);
    progress.emit();
    outcome?;
    if !critical.is_empty() {
      return Err(SyncError::IoError(critical_failure_message(
        "upload", &critical,
      )));
    }
    if let Some((_, first)) = left_out.first() {
      log::warn!(
        "Files not uploaded, the stored copies stay profile={} files={} first_err=\"{first}\"",
        self.profile_id,
        left_out.len()
      );
    }
    uploaded.left_out = left_out.len();
    Ok(uploaded)
  }

  /// The upload URL of each file, by storage key.
  async fn upload_urls(
    &self,
    files: &[&ManifestFileEntry],
  ) -> SyncResult<HashMap<String, (String, Option<SealedTransfer>)>> {
    let items = files
      .iter()
      .map(|f| (self.live_key(&f.path), content_type(&f.path)))
      .collect();
    let batch = self.client.presign_upload_batch(items).await?;
    Ok(
      batch
        .items
        .into_iter()
        .map(|item| (item.key, (item.url, item.transfer)))
        .collect(),
    )
  }

  fn live_key(&self, path: &str) -> String {
    format!(
      "{}profiles/{}/files/{path}",
      self.key_prefix, self.profile_id
    )
  }

  /// Sends one file. The entry that comes back describes the bytes sent.
  async fn send(
    &self,
    file: &ManifestFileEntry,
    urls: &HashMap<String, (String, Option<SealedTransfer>)>,
  ) -> SyncResult<Moved<ManifestFileEntry>> {
    let Some((url, transfer)) = urls.get(&self.live_key(&file.path)) else {
      return Err(SyncError::NetworkError(format!(
        "No presigned URL for {}",
        file.path
      )));
    };
    let source = self.profile_dir.join(&file.path);
    let key = self.key;
    let sealed = tokio::task::spawn_blocking(move || {
      let data = fs::read(source)?;
      let hash = blake3::hash(&data).to_hex().to_string();
      let size = data.len() as u64;
      let data = match key {
        Some(key) => encryption::encrypt_bytes(&key, &data).map_err(Unreadable::Broken)?,
        None => data,
      };
      Ok::<_, Unreadable>((data, hash, size))
    })
    .await
    .map_err(|e| SyncError::IoError(format!("File task failed: {e}")))?;
    let (data, hash, size) = match sealed {
      Ok(sealed) => sealed,
      Err(Unreadable::Gone) => return Ok(Moved::Absent),
      Err(Unreadable::Broken(cause)) => return Ok(Moved::Never(cause)),
    };
    let content_type = content_type(&file.path);
    let mut tries = Tries::of(&file.path);
    let sent = loop {
      self.stop_if_cancelled()?;
      let sent = self
        .client
        .upload_bytes(url, transfer.as_ref(), &data, content_type.as_deref())
        .await;
      match sent {
        Ok(()) => break Ok(()),
        Err(e) => {
          if let Err(e) = tries.again(e).await {
            break Err(e);
          }
        }
      }
    };
    match sent {
      Ok(()) => Ok(Moved::Done(ManifestFileEntry {
        size,
        hash,
        object: None,
        ..file.clone()
      })),
      Err(e) if e.is_refusal() => Ok(Moved::Never(e.to_string())),
      Err(e) => Err(e),
    }
  }

  /// Brings `files` down into `incoming`, ready to install.
  pub async fn fetch(&self, files: &[ManifestFileEntry]) -> SyncResult<Fetched> {
    let mut fetched = Fetched::default();
    if files.is_empty() {
      return Ok(fetched);
    }
    if let Some(file) = files.iter().find(|f| !is_safe_manifest_path(&f.path)) {
      return Err(SyncError::InvalidData(format!(
        "Unsafe manifest path {:?}",
        file.path
      )));
    }
    let incoming = Incoming::of(self.profile_dir);
    let (done, todo): (Vec<_>, Vec<_>) = files
      .iter()
      .partition(|f| incoming.holds(&slot(&f.path, &f.hash)));
    let progress = Progress::new(self, "downloading", files);
    let resumed = progress.skip(done.iter().copied());
    if resumed > 0 {
      log::info!(
        "Profile download resumed profile={} done={resumed} left={}",
        self.profile_id,
        todo.len()
      );
    }
    fetched.staged.extend(done.into_iter().map(|f| Staged {
      path: f.path.clone(),
      slot: slot(&f.path, &f.hash),
      hash: f.hash.clone(),
      wanted: f.hash.clone(),
    }));
    progress.emit();

    let mut outcome = Ok(());
    'all: for chunk in todo.chunks(URLS_AT_ONCE) {
      let urls = match self.download_urls(chunk).await {
        Ok(urls) => urls,
        Err(e) => {
          outcome = Err(e);
          break;
        }
      };
      let reads: Vec<_> = chunk
        .iter()
        .map(|&file| {
          let got = self.receive(file, &urls, &incoming);
          got.map(move |got| (file, got)).boxed()
        })
        .collect();
      let mut reads = futures_util::stream::iter(reads).buffer_unordered(FILES_AT_ONCE);
      while let Some((file, got)) = reads.next().await {
        match got {
          Ok(Some(staged)) => {
            progress.moved(file.size);
            fetched.staged.push(staged);
          }
          Ok(None) => {
            progress.failed();
            fetched.missing.push(file.clone());
          }
          Err(e) => {
            progress.failed();
            outcome = Err(e);
            break 'all;
          }
        }
      }
    }
    progress.emit();
    outcome?;
    let critical: Vec<Failure> = fetched
      .missing
      .iter()
      .filter(|f| is_critical_file(&f.path))
      .map(|f| (f.path.clone(), "storage does not have it".to_string()))
      .collect();
    if !critical.is_empty() {
      return Err(SyncError::IoError(critical_failure_message(
        "download", &critical,
      )));
    }
    Ok(fetched)
  }

  async fn download_urls(
    &self,
    files: &[&ManifestFileEntry],
  ) -> SyncResult<HashMap<String, String>> {
    let keys = files
      .iter()
      .map(|f| f.storage_key(self.key_prefix, self.profile_id))
      .collect();
    let batch = self.client.presign_download_batch(keys).await?;
    Ok(
      batch
        .items
        .into_iter()
        .map(|item| (item.key, item.url))
        .collect(),
    )
  }

  /// Brings one file down into `incoming`; `None` when storage has none.
  async fn receive(
    &self,
    file: &ManifestFileEntry,
    urls: &HashMap<String, String>,
    incoming: &Incoming,
  ) -> SyncResult<Option<Staged>> {
    let key = file.storage_key(self.key_prefix, self.profile_id);
    let Some(url) = urls.get(&key) else {
      return Err(SyncError::NetworkError(format!(
        "No presigned URL for {}",
        file.path
      )));
    };
    // A copy whose writer stopped between its files and its manifest serves
    // bytes the manifest does not describe. They are read again in case the
    // object was being replaced; after that they are all there is.
    let mut tries = Tries::of(&file.path);
    let (data, hash) = loop {
      self.stop_if_cancelled()?;
      let error = match self.client.download_bytes(url).await {
        Ok(data) => {
          let (data, hash) = self.open(data).await?;
          if hash == file.hash {
            break (data, hash);
          }
          let differs = SyncError::NetworkError("content differs from the manifest".to_string());
          if tries.again(differs).await.is_err() {
            break (data, hash);
          }
          continue;
        }
        Err(e) => e,
      };
      // Named by its content, an object is only gone when the manifest moved
      // on: the next sync reads the new one.
      if error.http_status() == Some(404) && file.object.is_none() {
        return Ok(None);
      }
      tries.again(error).await?;
    };
    let slot = slot(&file.path, &hash);
    incoming
      .put(&slot, &data)
      .map_err(|e| SyncError::IoError(format!("Failed to keep {}: {e}", file.path)))?;
    Ok(Some(Staged {
      path: file.path.clone(),
      slot,
      hash,
      wanted: file.hash.clone(),
    }))
  }

  /// The plain bytes of a stored file and their hash.
  async fn open(&self, data: Vec<u8>) -> SyncResult<(Vec<u8>, String)> {
    let key = self.key;
    tokio::task::spawn_blocking(move || {
      let data = match key {
        Some(key) => encryption::decrypt_bytes(&key, &data)
          .map_err(|e| SyncError::InvalidData(format!("Failed to decrypt a file: {e}")))?,
        None => data,
      };
      let hash = blake3::hash(&data).to_hex().to_string();
      Ok((data, hash))
    })
    .await
    .map_err(|e| SyncError::IoError(format!("File task failed: {e}")))?
  }
}

/// Why a local file cannot be sent.
enum Unreadable {
  /// Deleted since the folder was listed.
  Gone,
  Broken(String),
}

impl From<std::io::Error> for Unreadable {
  fn from(e: std::io::Error) -> Self {
    if e.kind() == std::io::ErrorKind::NotFound {
      Self::Gone
    } else {
      Self::Broken(e.to_string())
    }
  }
}

fn content_type(path: &str) -> Option<String> {
  mime_guess::from_path(path).first().map(|m| m.to_string())
}

#[cfg(test)]
mod tests {
  use super::*;
  use serde_json::json;
  use wiremock::matchers::{method, path};
  use wiremock::{Mock, MockServer, ResponseTemplate};

  const ROOT: &str = "profiles/p1/files";

  /// A profile folder and a storage that serves it.
  struct Fixture {
    dir: tempfile::TempDir,
    server: MockServer,
    client: SyncClient,
    cancel: Arc<AtomicBool>,
  }

  /// Answers a batch presign with a URL into `/bucket/` for each key.
  struct Presign(String);

  impl wiremock::Respond for Presign {
    fn respond(&self, request: &wiremock::Request) -> ResponseTemplate {
      let body: serde_json::Value = serde_json::from_slice(&request.body).unwrap();
      let keys: Vec<String> = match (body["items"].as_array(), body["keys"].as_array()) {
        (Some(items), _) => items
          .iter()
          .map(|item| item["key"].as_str().unwrap().to_string())
          .collect(),
        (None, Some(keys)) => keys
          .iter()
          .map(|key| key.as_str().unwrap().to_string())
          .collect(),
        (None, None) => panic!("no keys in {body}"),
      };
      let items: Vec<serde_json::Value> = keys
        .into_iter()
        .map(|key| {
          json!({
            "key": key,
            "url": format!("{}/bucket/{key}", self.0),
            "expiresAt": "2099-01-01T00:00:00Z",
          })
        })
        .collect();
      ResponseTemplate::new(200).set_body_json(json!({ "items": items }))
    }
  }

  impl Fixture {
    async fn new() -> Self {
      let server = MockServer::start().await;
      for route in ["presign-upload-batch", "presign-download-batch"] {
        Mock::given(method("POST"))
          .and(path(format!("/v1/objects/{route}")))
          .respond_with(Presign(server.uri()))
          .mount(&server)
          .await;
      }
      Self {
        dir: tempfile::TempDir::new().unwrap(),
        client: SyncClient::new(server.uri(), "token".to_string()),
        server,
        cancel: Arc::default(),
      }
    }

    fn files(&self) -> ProfileFiles<'_> {
      ProfileFiles {
        client: &self.client,
        profile_id: "p1",
        profile_name: "p1",
        profile_dir: self.dir.path(),
        key: None,
        key_prefix: "",
        cancel: &self.cancel,
      }
    }

    fn write(&self, path: &str, content: &str) -> ManifestFileEntry {
      let target = self.dir.path().join(path);
      fs::create_dir_all(target.parent().unwrap()).unwrap();
      fs::write(target, content).unwrap();
      entry(path, content)
    }

    fn read(&self, path: &str) -> Option<String> {
      fs::read_to_string(self.dir.path().join(path)).ok()
    }

    async fn answer(&self, verb: &str, file: &str, answer: ResponseTemplate) {
      Mock::given(method(verb))
        .and(path(format!("/bucket/{ROOT}/{file}")))
        .respond_with(answer)
        .mount(&self.server)
        .await;
    }

    async fn requests(&self, file: &str) -> usize {
      let wanted = format!("/bucket/{ROOT}/{file}");
      let requests = self.server.received_requests().await.unwrap();
      requests.iter().filter(|r| r.url.path() == wanted).count()
    }
  }

  fn entry(path: &str, content: &str) -> ManifestFileEntry {
    ManifestFileEntry {
      path: path.to_string(),
      size: content.len() as u64,
      mtime: 0,
      hash: blake3::hash(content.as_bytes()).to_hex().to_string(),
      object: None,
    }
  }

  fn ok(content: &'static str) -> ResponseTemplate {
    ResponseTemplate::new(200).set_body_bytes(content)
  }

  /// The failure that used to pass: the manifest then named a file storage
  /// did not have, and the other devices deleted theirs.
  #[tokio::test]
  async fn a_file_that_may_still_go_up_fails_the_upload() {
    let fixture = Fixture::new().await;
    let files = [
      fixture.write("IndexedDB/a", "a"),
      fixture.write("IndexedDB/b", "b"),
    ];
    fixture.answer("PUT", "IndexedDB/a", ok("")).await;
    fixture
      .answer("PUT", "IndexedDB/b", ResponseTemplate::new(500))
      .await;
    let error = fixture.files().upload(&files).await.unwrap_err();
    assert_eq!(error.http_status(), Some(500), "{error}");
    assert_eq!(fixture.requests("IndexedDB/b").await, 3);

    // The next try sends only what is left.
    fixture.server.reset().await;
    Mock::given(method("POST"))
      .respond_with(Presign(fixture.server.uri()))
      .mount(&fixture.server)
      .await;
    fixture.answer("PUT", "IndexedDB/b", ok("")).await;
    let uploaded = fixture.files().upload(&files).await.unwrap();
    assert_eq!(uploaded.stored.len(), 2);
    assert_eq!(uploaded.left_out, 0);
  }

  #[tokio::test]
  async fn a_file_storage_refuses_is_left_out_unless_it_is_critical() {
    let fixture = Fixture::new().await;
    let large = fixture.write("IndexedDB/large", "x");
    let cookies = fixture.write("Default/Cookies", "x");
    for file in ["IndexedDB/large", "Default/Cookies"] {
      fixture
        .answer("PUT", file, ResponseTemplate::new(413))
        .await;
    }
    let uploaded = fixture.files().upload(&[large]).await.unwrap();
    assert!(uploaded.stored.is_empty());
    assert_eq!(uploaded.left_out, 1);
    assert_eq!(fixture.requests("IndexedDB/large").await, 1, "no retry");

    let error = fixture.files().upload(&[cookies]).await.unwrap_err();
    assert!(error.to_string().contains("Default/Cookies"), "{error}");
  }

  #[tokio::test]
  async fn a_file_gone_before_its_upload_is_not_named_as_stored() {
    let fixture = Fixture::new().await;
    let gone = entry("IndexedDB/gone", "x");
    let uploaded = fixture.files().upload(&[gone]).await.unwrap();
    assert!(uploaded.stored.is_empty());
    assert_eq!(uploaded.left_out, 0);
  }

  #[tokio::test]
  async fn a_download_that_fails_changes_no_file_and_goes_on_later() {
    let fixture = Fixture::new().await;
    fixture.write("IndexedDB/a", "old");
    let wanted = [entry("IndexedDB/a", "new"), entry("IndexedDB/b", "b")];
    fixture.answer("GET", "IndexedDB/a", ok("new")).await;
    fixture
      .answer("GET", "IndexedDB/b", ResponseTemplate::new(500))
      .await;
    assert!(fixture.files().fetch(&wanted).await.is_err());
    assert_eq!(fixture.read("IndexedDB/a").unwrap(), "old");
    assert_eq!(fixture.read("IndexedDB/b"), None);
    assert_eq!(fixture.requests("IndexedDB/a").await, 1);

    fixture.server.reset().await;
    Mock::given(method("POST"))
      .respond_with(Presign(fixture.server.uri()))
      .mount(&fixture.server)
      .await;
    fixture.answer("GET", "IndexedDB/b", ok("b")).await;
    let fetched = fixture.files().fetch(&wanted).await.unwrap();
    assert_eq!(fetched.staged.len(), 2);
    assert_eq!(fixture.requests("IndexedDB/a").await, 0, "kept from before");
    super::super::profile_sync::install(fixture.dir.path(), fetched, Vec::new()).unwrap();
    assert_eq!(fixture.read("IndexedDB/a").unwrap(), "new");
    assert_eq!(fixture.read("IndexedDB/b").unwrap(), "b");
  }

  #[tokio::test]
  async fn a_file_storage_lost_is_reported_and_a_critical_one_stops_the_sync() {
    let fixture = Fixture::new().await;
    for file in ["IndexedDB/a", "os_crypt_key"] {
      fixture
        .answer("GET", file, ResponseTemplate::new(404))
        .await;
    }
    let fetched = fixture
      .files()
      .fetch(&[entry("IndexedDB/a", "a")])
      .await
      .unwrap();
    assert_eq!(fetched.missing.len(), 1);
    assert!(fetched.staged.is_empty());
    let error = fixture
      .files()
      .fetch(&[entry("os_crypt_key", "k")])
      .await
      .unwrap_err();
    assert!(error.to_string().contains("os_crypt_key"), "{error}");
  }

  #[tokio::test]
  async fn stored_bytes_that_differ_are_read_again_and_then_taken() {
    let fixture = Fixture::new().await;
    fixture.answer("GET", "Default/Cookies", ok("stored")).await;
    let wanted = entry("Default/Cookies", "manifest");
    let fetched = fixture
      .files()
      .fetch(std::slice::from_ref(&wanted))
      .await
      .unwrap();
    assert_eq!(fixture.requests("Default/Cookies").await, 3);
    assert_eq!(fetched.staged[0].wanted, wanted.hash);
    assert_eq!(fetched.staged[0].hash, entry("", "stored").hash);
  }

  #[tokio::test]
  async fn an_entry_with_an_object_is_read_from_it() {
    let fixture = Fixture::new().await;
    fixture.answer("GET", ".objects/abc", ok("stored")).await;
    let mut wanted = entry("Default/Cookies", "stored");
    wanted.object = Some("files/.objects/abc".to_string());
    let fetched = fixture.files().fetch(&[wanted]).await.unwrap();
    assert_eq!(fetched.staged[0].path, "Default/Cookies");

    // Gone means the manifest moved on, not that the file is lost.
    let mut stale = entry("Default/Other", "stored");
    stale.object = Some("files/.objects/gone".to_string());
    fixture
      .answer("GET", ".objects/gone", ResponseTemplate::new(404))
      .await;
    assert!(fixture.files().fetch(&[stale]).await.is_err());
  }

  #[tokio::test]
  async fn a_cancelled_transfer_stops() {
    let fixture = Fixture::new().await;
    fixture.cancel.store(true, Ordering::SeqCst);
    let file = fixture.write("a", "a");
    let upload = fixture.files().upload(std::slice::from_ref(&file)).await;
    assert!(matches!(upload, Err(SyncError::Cancelled)));
    let fetch = fixture.files().fetch(&[entry("b", "b")]).await;
    assert!(matches!(fetch, Err(SyncError::Cancelled)));
  }

  /// The whole of issue 534, at the only place the user ever sees it.
  ///
  /// A self-hosted server signs every presigned URL against the address it uses
  /// for storage itself. In the documented compose file that is a Docker
  /// service name, so the server is healthy, `/health` and `/readyz` are green,
  /// and the client cannot open a single one of the URLs it is handed. The
  /// reporters got a list of file names, no host and no setting, and there was
  /// nothing in it to act on.
  ///
  /// The message has to carry three things: which files, which host refused
  /// them, and which setting fixes it.
  #[test]
  fn a_transfer_failure_names_the_host_and_the_setting_that_fixes_it() {
    // Exactly the text the transfer path now produces. The trailing host comes
    // from `preflight::transport_reason_for`, which the two transfer call sites
    // in `client.rs` use.
    let cause = "connection failed: No such host is known. (os error 11001) \
                 (storage host minio:9000)";
    let failures = vec![
      ("profile/Default/Cookies".to_string(), cause.to_string()),
      ("profile/Default/Login Data".to_string(), cause.to_string()),
      ("profile/Local State".to_string(), cause.to_string()),
    ];

    let message = critical_failure_message("upload", &failures);

    assert!(
      message.contains("minio:9000"),
      "the reader has to learn which host refused the transfer: {message}"
    );
    assert!(
      message.contains("S3_PUBLIC_ENDPOINT"),
      "the setting that fixes it lives on the server, so the message has to \
       name it: {message}"
    );
    assert!(
      message.contains("profile/Default/Cookies"),
      "the affected files still belong in the message: {message}"
    );
  }

  /// The same guarantee, but driven through the real transfer path instead of a
  /// hand-written cause string.
  ///
  /// The test above pins the message builder. This one pins the join: that an
  /// upload which cannot reach its host actually produces a cause carrying that
  /// host. Dropping back to a reason that omits the host, which is how this
  /// shipped for months, breaks this test and not the one above.
  ///
  /// No server is involved. `.invalid` never resolves (RFC 2606), so the
  /// failure is the real one, offline and deterministic.
  #[tokio::test]
  async fn an_unreachable_storage_host_survives_the_whole_way_to_the_message() {
    let client = SyncClient::new("http://127.0.0.1:1".to_string(), "unused".to_string());
    let presigned = "https://donut-storage.invalid:9000/bucket/profiles/p1/Cookies\
                     ?X-Amz-Signature=deadbeef";

    let error = client
      .upload_bytes(presigned, None, b"payload", None)
      .await
      .expect_err("a host that cannot resolve must not report a successful upload");

    let message = critical_failure_message(
      "upload",
      &[("profile/Default/Cookies".to_string(), error.to_string())],
    );

    assert!(
      message.contains("donut-storage.invalid:9000"),
      "the host has to survive from the transfer to the message: {message}"
    );
    assert!(
      message.contains("S3_PUBLIC_ENDPOINT"),
      "an unreachable storage host has one fix, and it is on the server: {message}"
    );
    assert!(
      !message.contains("X-Amz-Signature"),
      "the signature must never reach the message: {message}"
    );
  }

  /// The hint is for a transfer that never connected. A server that answered
  /// and refused is a different problem with a different fix, and pointing that
  /// user at their storage endpoint would send them the wrong way.
  #[test]
  fn a_rejected_transfer_is_not_blamed_on_the_storage_endpoint() {
    let failures = vec![(
      "profile/Default/Cookies".to_string(),
      "Upload failed with status 403 Forbidden: SignatureDoesNotMatch".to_string(),
    )];

    let message = critical_failure_message("upload", &failures);

    assert!(message.contains("SignatureDoesNotMatch"), "{message}");
    assert!(
      !message.contains("S3_PUBLIC_ENDPOINT"),
      "a 403 is not an unreachable host: {message}"
    );
  }

  #[test]
  fn test_critical_failure_message_carries_the_cause() {
    // A self-hosted server that hands out unreachable presigned URLs fails
    // every file with the same connect error. Naming only the files told the
    // user nothing about why, which is what made this undiagnosable.
    let failures = vec![
      (
        "Default/Cookies".to_string(),
        "Failed to upload Default/Cookies after 3 retries: error sending request".to_string(),
      ),
      ("Local State".to_string(), "same".to_string()),
    ];

    let message = critical_failure_message("upload", &failures);
    assert!(message.contains("Default/Cookies"));
    assert!(message.contains("Local State"));
    assert!(message.contains("Cause: Failed to upload Default/Cookies"));
    assert!(message.contains("Sync aborted to prevent data loss."));
  }

  #[test]
  fn test_critical_failure_message_collapses_long_lists() {
    let failures: Vec<(String, String)> = (0..25)
      .map(|i| (format!("file-{i}"), "connect error".to_string()))
      .collect();

    let message = critical_failure_message("download", &failures);
    assert!(message.contains("file-0"));
    assert!(message.contains(&format!("file-{}", MAX_LISTED_FAILURES - 1)));
    assert!(!message.contains(&format!("file-{MAX_LISTED_FAILURES}")));
    assert!(message.contains("(and 15 more)"));
    assert!(message.contains("failed to download"));
  }

  #[test]
  fn test_critical_failure_message_names_the_storage_endpoint_fix() {
    // A self-hosted server that signs presigned URLs against a container-only
    // host fails every transfer at connect while the server itself looks
    // healthy. Naming the file and the socket error is not enough to find the
    // setting that fixes it.
    let failures = vec![(
      "Default/Cookies".to_string(),
      "Failed to upload Default/Cookies after 3 retries: connection failed: \
       failed to lookup address information for minio"
        .to_string(),
    )];

    let message = critical_failure_message("upload", &failures);
    assert!(message.contains("S3_PUBLIC_ENDPOINT"), "{message}");
    assert!(message.contains("could not be reached from this device"));
    assert!(message.contains("Sync aborted to prevent data loss."));
  }

  #[test]
  fn test_critical_failure_message_omits_the_hint_for_non_transport_causes() {
    // A rejected signature or a full disk is not a routing problem, and
    // pointing those users at S3_PUBLIC_ENDPOINT sends them the wrong way.
    for cause in [
      "Upload failed with status 403: SignatureDoesNotMatch",
      "Upload failed with status 507: quota exceeded",
      "No space left on device",
    ] {
      let failures = vec![("Default/Cookies".to_string(), cause.to_string())];
      let message = critical_failure_message("upload", &failures);
      assert!(
        !message.contains("S3_PUBLIC_ENDPOINT"),
        "hint must not fire for: {cause}"
      );
    }
  }

  #[test]
  fn test_is_safe_manifest_path() {
    // Legitimate profile-relative paths are accepted.
    assert!(is_safe_manifest_path("Local State"));
    assert!(is_safe_manifest_path("Default/Cookies"));
    assert!(is_safe_manifest_path("Default/Secure Preferences"));
    assert!(is_safe_manifest_path(
      "Default/Extensions/abc/1.0_0/manifest.json"
    ));
    assert!(is_safe_manifest_path("./Default/Preferences"));

    // Traversal / absolute / escaping paths are rejected.
    assert!(!is_safe_manifest_path(""));
    assert!(!is_safe_manifest_path("../../../.zshrc"));
    assert!(!is_safe_manifest_path("Default/../../evil"));
    assert!(!is_safe_manifest_path(
      "/Users/victim/Library/LaunchAgents/evil.plist"
    ));
    #[cfg(windows)]
    assert!(!is_safe_manifest_path(r"C:\Windows\System32\evil.dll"));
  }
}
