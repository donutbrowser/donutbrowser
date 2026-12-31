use super::frames;
use super::remote_index::{RemoteIndex, StateAnswer};
use super::types::*;
use reqwest::Client;
use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

/// How long to wait for a storage host to accept a connection.
///
/// This client had no timeouts at all. A host that neither accepts nor refuses,
/// which is what a dropping firewall or a black-holed address looks like, held
/// every attempt for the operating system's own connect backoff: measured at
/// 21 s on Windows and 134 s on Linux. With `MAX_FILE_RETRIES` and its backoff
/// that is minutes for one file, and a profile of two hundred files reports
/// nothing for most of an hour.
///
/// Matches the pre-flight probe, so a host that fails the check fails a
/// transfer the same way and in the same time.
const CONNECT_TIMEOUT: Duration = Duration::from_secs(8);

/// How long a transfer may make no progress at all.
///
/// Deliberately an inactivity timeout and not a deadline on the whole request.
/// Profile files run to tens of megabytes and a slow link is not a broken one,
/// so a total timeout would start failing syncs that were working. This fires
/// only when nothing arrives for a full minute.
const READ_TIMEOUT: Duration = Duration::from_secs(60);

/// Transfers through a sync server's own URLs (a server that encrypts at
/// rest) at a time, across every profile this app syncs: such a server
/// serves 32 per account, and more only wait there. Two devices fit.
const SERVER_TRANSFERS: usize = 16;
static SERVER_TRANSFER_SLOTS: tokio::sync::Semaphore =
  tokio::sync::Semaphore::const_new(SERVER_TRANSFERS);

async fn server_slot() -> tokio::sync::SemaphorePermit<'static> {
  SERVER_TRANSFER_SLOTS
    .acquire()
    .await
    .expect("the semaphore is never closed")
}

/// The path of a sync server's own transfer URLs.
const SERVER_TRANSFER_PATH: &str = "/v1/transfer?";

/// How long a busy answer (503, 429) is tried again before the transfer
/// fails, and the longest single wait.
const BUSY_BUDGET: Duration = Duration::from_secs(300);
const BUSY_WAIT_MAX: Duration = Duration::from_secs(30);

/// What a busy answer asks to wait, in seconds.
fn retry_after(response: &reqwest::Response) -> Option<Duration> {
  response
    .headers()
    .get(reqwest::header::RETRY_AFTER)?
    .to_str()
    .ok()?
    .trim()
    .parse()
    .ok()
    .map(Duration::from_secs)
}

/// Tries per part of an upload in parts. The file's own retries come on top.
const PART_ATTEMPTS: u32 = 3;
const PART_RETRY_DELAY: Duration = Duration::from_secs(1);
/// The size of a file uploaded in parts, which the server checks every part against.
const UPLOAD_LENGTH_HEADER: &str = "x-donut-upload-length";

/// The server's answer to the start of an upload in parts.
#[derive(serde::Deserialize)]
struct PartsStarted {
  upload: String,
  #[serde(rename = "partSize")]
  part_size: u64,
  parts: u64,
}

/// `url` with `pairs` added to its query.
fn with_query(url: &str, pairs: &[(&str, &str)]) -> SyncResult<String> {
  let mut url = reqwest::Url::parse(url)
    .map_err(|e| SyncError::NetworkError(format!("Invalid transfer URL: {e}")))?;
  url.query_pairs_mut().extend_pairs(pairs);
  Ok(url.into())
}

/// Where the bearer token of a sync server's requests comes from.
#[derive(Clone)]
pub enum SyncCredential {
  /// A self-hosted server's own token.
  Fixed(String),
  /// The signed-in account's token for Donut cloud. It lives 15 minutes, so
  /// each request takes the current one.
  Cloud,
  /// The account's token for its own server at this URL.
  Server(String),
  /// Tokens a test hands out: the last one is current, and a refused one is
  /// dropped.
  #[cfg(test)]
  Scripted(std::sync::Arc<std::sync::Mutex<Vec<String>>>),
}

impl SyncCredential {
  async fn token(&self) -> SyncResult<String> {
    let fetched = match self {
      Self::Fixed(token) => return Ok(token.clone()),
      Self::Cloud => crate::cloud_auth::CLOUD_AUTH
        .get_or_refresh_sync_token()
        .await
        .map(|token| token.ok_or(SyncError::NotConfigured)),
      Self::Server(server) => crate::cloud_auth::CLOUD_AUTH
        .server_sync_token(server)
        .await
        .map(Ok),
      #[cfg(test)]
      Self::Scripted(tokens) => {
        return Ok(tokens.lock().unwrap().last().cloned().unwrap_or_default())
      }
    };
    fetched.unwrap_or_else(|e| {
      Err(if engine_setup_is_offline(&e) {
        SyncError::NetworkError(format!("Failed to get sync token: {e}"))
      } else {
        SyncError::AuthError(format!("(401 Unauthorized) Failed to get sync token: {e}"))
      })
    })
  }

  fn same_as(&self, other: &Self) -> bool {
    match (self, other) {
      (Self::Fixed(a), Self::Fixed(b)) | (Self::Server(a), Self::Server(b)) => a == b,
      (Self::Cloud, Self::Cloud) => true,
      _ => false,
    }
  }

  /// Forgets a token the server refused, so the next request gets a new one.
  /// Whether one can come.
  fn refused(&self, token: &str) -> bool {
    match self {
      Self::Fixed(_) => false,
      Self::Cloud => {
        crate::cloud_auth::CloudAuthManager::discard_cloud_sync_token(token);
        true
      }
      Self::Server(_) => {
        crate::cloud_auth::CloudAuthManager::discard_server_sync_token(token);
        true
      }
      #[cfg(test)]
      Self::Scripted(tokens) => {
        let mut tokens = tokens.lock().unwrap();
        if tokens.last().is_some_and(|last| last == token) {
          tokens.pop();
        }
        true
      }
    }
  }
}

/// The answer, when it is a success. A refusal (4xx) is an `AuthError` with
/// the status and the body, a server that failed (5xx) a `NetworkError`.
async fn refused(response: reqwest::Response) -> SyncResult<reqwest::Response> {
  let status = response.status();
  if !status.is_client_error() && !status.is_server_error() {
    return Ok(response);
  }
  let body = response.text().await.unwrap_or_default();
  if let Some(deleted) = SyncError::deleted(status.as_u16(), &body) {
    return Err(deleted);
  }
  Err(if status.is_client_error() {
    SyncError::AuthError(format!("({status}) {body}"))
  } else {
    SyncError::NetworkError(format!("Sync server failed with status {status}: {body}"))
  })
}

async fn json_of<T: serde::de::DeserializeOwned>(response: reqwest::Response) -> SyncResult<T> {
  response
    .json()
    .await
    .map_err(|e| SyncError::SerializationError(e.to_string()))
}

/// The largest file a batch takes.
const BATCH_ITEM: usize = 1024 * 1024;

/// How long a route the server did not have is not asked for again.
const ASK_AGAIN: Duration = Duration::from_secs(3600);

static CURRENT: Mutex<Option<SyncClient>> = Mutex::new(None);

/// What a download brought: the bytes, and which version they are.
pub struct Downloaded {
  pub data: Vec<u8>,
  pub etag: Option<String>,
}

#[derive(Clone)]
pub struct SyncClient {
  client: Client,
  base_url: String,
  credential: SyncCredential,
  /// What the server holds, while a subscription keeps it current.
  pub index: Arc<RemoteIndex>,
  /// The newer routes this server does not have, and when it said so: an
  /// updated server is asked again after a while.
  missing_routes: Arc<Mutex<HashMap<&'static str, Instant>>>,
  /// Set once the server answered `state`, which came with all of them.
  speaks_new_protocol: Arc<AtomicBool>,
}

/// One file of an upload batch.
pub struct BatchItem {
  pub key: String,
  pub data: Vec<u8>,
  pub content_type: Option<String>,
  pub metadata: Option<HashMap<String, String>>,
  /// Checked by servers with batches only.
  pub expected: Expected,
}

/// How a file of a download batch came.
#[derive(Debug, PartialEq)]
pub enum BatchFile {
  Data(Vec<u8>),
  Missing,
  /// Too large for a batch: it has to be fetched on its own.
  TooLarge,
}

/// A change of a profile's published files (`publish-profile`).
#[derive(Debug, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Publish {
  pub profile_root: String,
  pub manifest_object: String,
  pub content_type: &'static str,
  /// The manifest this change was made against; `None` leaves it unchecked,
  /// `Some(None)` wants there to be none.
  #[serde(skip_serializing_if = "Option::is_none")]
  pub expected: Expected,
  pub copies: Vec<PublishCopy>,
  pub deletes: Vec<String>,
}

#[derive(Debug, serde::Serialize)]
pub struct PublishCopy {
  pub from: String,
  pub to: String,
}

#[derive(Debug, serde::Deserialize)]
pub struct Published {
  pub etag: Option<String>,
  #[serde(default)]
  pub failed: u64,
}

impl SyncClient {
  pub fn new(base_url: String, token: String) -> Self {
    Self::with_credential(base_url, SyncCredential::Fixed(token))
  }

  pub fn with_credential(base_url: String, credential: SyncCredential) -> Self {
    Self {
      client: Client::builder()
        .connect_timeout(CONNECT_TIMEOUT)
        .read_timeout(READ_TIMEOUT)
        .build()
        // A builder failure here means the TLS backend did not start. The
        // default client cannot transfer either, so fall back and let the first
        // real request report it, rather than making this constructor fallible
        // for a condition no caller can act on.
        .unwrap_or_default(),
      base_url: base_url.trim_end_matches('/').to_string(),
      credential,
      index: Arc::default(),
      missing_routes: Arc::default(),
      speaks_new_protocol: Arc::default(),
    }
  }

  /// The app's client for this server and credential. Every sync pass asks
  /// for one, and a new one each time would open its own connection.
  pub fn shared(base_url: String, credential: SyncCredential) -> Self {
    let mut current = CURRENT
      .lock()
      .unwrap_or_else(std::sync::PoisonError::into_inner);
    if let Some(client) = current.as_ref().filter(|client| {
      client.base_url == base_url.trim_end_matches('/') && client.credential.same_as(&credential)
    }) {
      return client.clone();
    }
    let client = Self::with_credential(base_url, credential);
    *current = Some(client.clone());
    client
  }

  /// Forgets the app's client and what it knows: another account may sign in.
  pub fn forget_shared() {
    *CURRENT
      .lock()
      .unwrap_or_else(std::sync::PoisonError::into_inner) = None;
  }

  fn url(&self, path: &str) -> String {
    format!("{}/v1/objects/{}", self.base_url, path)
  }

  /// Sends `build()` with the current token. A token the server refuses is
  /// replaced and the request sent once more: an account's token can expire
  /// during a long sync or a lease, and the server's clock decides when.
  async fn authed(
    &self,
    build: impl Fn() -> reqwest::RequestBuilder,
  ) -> SyncResult<reqwest::Response> {
    let build = &build;
    let send = |token: String| async move {
      build()
        .bearer_auth(token)
        .send()
        .await
        .map_err(|e| SyncError::NetworkError(e.to_string()))
    };
    let token = self.credential.token().await?;
    let response = send(token.clone()).await?;
    if response.status() != reqwest::StatusCode::UNAUTHORIZED || !self.credential.refused(&token) {
      return Ok(response);
    }
    let fresh = self.credential.token().await?;
    if fresh == token {
      return Ok(response);
    }
    log::debug!("Sync token refused, sent again with a new one");
    send(fresh).await
  }

  /// POSTs `body` to an object route and reads the JSON answer.
  async fn post_object<B: serde::Serialize, T: serde::de::DeserializeOwned>(
    &self,
    route: &str,
    body: &B,
  ) -> SyncResult<T> {
    let url = self.url(route);
    let response = self.authed(|| self.client.post(&url).json(body)).await?;
    json_of(refused(response).await?).await
  }

  /// Whether the server may have a newer route.
  pub fn may_have(&self, route: &'static str) -> bool {
    self
      .missing_routes
      .lock()
      .unwrap_or_else(std::sync::PoisonError::into_inner)
      .get(route)
      .is_none_or(|said| said.elapsed() > ASK_AGAIN)
  }

  /// Sends a request to a newer route. `None` when the server is older and
  /// does not have it: the caller goes the old way. A busy server is waited
  /// for as a transfer is.
  async fn newer_route(
    &self,
    route: &'static str,
    build: impl Fn(&str) -> reqwest::RequestBuilder,
  ) -> SyncResult<Option<reqwest::Response>> {
    if !self.may_have(route) {
      return Ok(None);
    }
    let url = self.url(route);
    let started = Instant::now();
    let mut backoff = Duration::from_secs(1);
    let response = loop {
      let response = self.authed(|| build(&url)).await?;
      let busy = matches!(response.status().as_u16(), 429 | 503);
      let wait = retry_after(&response).unwrap_or(backoff).min(BUSY_WAIT_MAX);
      if !busy || started.elapsed() + wait > BUSY_BUDGET {
        break response;
      }
      log::debug!(
        "Sync server busy route={route} wait_ms={}",
        wait.as_millis()
      );
      tokio::time::sleep(wait).await;
      backoff = (backoff * 2).min(BUSY_WAIT_MAX);
    };
    // A proxy in front of the server can refuse a body this large. The old
    // way sends files on their own, so it still works there.
    let refused = [
      reqwest::StatusCode::NOT_FOUND,
      reqwest::StatusCode::PAYLOAD_TOO_LARGE,
    ];
    if refused.contains(&response.status()) {
      log::debug!(
        "Sync server does not take route={route} status={}",
        response.status().as_u16()
      );
      self
        .missing_routes
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .insert(route, Instant::now());
      return Ok(None);
    }
    Ok(Some(response))
  }

  /// Asks what the server holds and takes it into the index. Returns the
  /// keys that are new or changed, or `None` from an older server.
  pub async fn load_state(&self, since: Option<&str>) -> SyncResult<Option<Vec<String>>> {
    let body = match since {
      Some(cursor) => serde_json::json!({ "since": cursor }),
      None => serde_json::json!({}),
    };
    let Some(response) = self
      .newer_route("state", |url| self.client.post(url).json(&body))
      .await?
    else {
      return Ok(None);
    };
    let answer: StateAnswer = json_of(refused(response).await?).await?;
    self.speaks_new_protocol.store(true, Ordering::Relaxed);
    Ok(Some(self.index.take(answer)))
  }

  /// Stores small files with one request. `None` from an older server; else
  /// how each one went, in order.
  pub async fn upload_batch(
    &self,
    items: &[BatchItem],
    compress: bool,
  ) -> SyncResult<Option<Vec<SyncResult<()>>>> {
    #[derive(serde::Serialize)]
    #[serde(rename_all = "camelCase")]
    struct Header<'a> {
      key: &'a str,
      size: usize,
      #[serde(skip_serializing_if = "Option::is_none")]
      content_type: Option<&'a str>,
      #[serde(skip_serializing_if = "Option::is_none")]
      metadata: Option<&'a HashMap<String, String>>,
      #[serde(skip_serializing_if = "Option::is_none")]
      expected: Option<&'a Option<String>>,
    }
    #[derive(serde::Deserialize)]
    struct Answer {
      items: Vec<Stored>,
    }
    #[derive(serde::Deserialize)]
    struct Stored {
      ok: bool,
      #[serde(default)]
      status: u16,
      #[serde(default)]
      message: String,
    }
    if !self.may_have("upload-batch") {
      return Ok(None);
    }
    let mut body = Vec::with_capacity(items.iter().map(|i| i.data.len() + 256).sum());
    for item in items {
      self.index.writing(&item.key);
      let header = Header {
        key: &item.key,
        size: item.data.len(),
        content_type: item.content_type.as_deref(),
        metadata: item.metadata.as_ref(),
        expected: item.expected.as_ref(),
      };
      frames::push(&mut body, &header, &item.data)?;
    }
    if compress {
      body = frames::compress(&body)?;
    }
    let body = hyper::body::Bytes::from(body);
    let _slot = server_slot().await;
    let sent = self
      .newer_route("upload-batch", |url| {
        let request = self
          .client
          .post(url)
          .header("Content-Type", frames::MEDIA_TYPE)
          .body(body.clone());
        match compress {
          true => request.header("Content-Encoding", "zstd"),
          false => request,
        }
      })
      .await?;
    let Some(response) = sent else {
      return Ok(None);
    };
    let answer: Answer = json_of(refused(response).await?).await?;
    if answer.items.len() != items.len() {
      return Err(SyncError::NetworkError(
        "The sync server answered for other files".to_string(),
      ));
    }
    let results = answer.items.into_iter().map(|item| match item {
      Stored { ok: true, .. } => Ok(()),
      Stored { status: 412, .. } => Err(SyncError::ConflictError(item.message)),
      // Only a deleted profile answers so for one file of many.
      Stored { status: 410, .. } => Err(SyncError::Deleted),
      Stored { status, .. } => Err(SyncError::NetworkError(format!(
        "Upload failed with status {status}: {}",
        item.message
      ))),
    });
    Ok(Some(results.collect()))
  }

  /// Fetches small files with one request, by key. `None` from an older
  /// server. A file the server failed to read is an error.
  pub async fn download_batch(
    &self,
    keys: &[String],
  ) -> SyncResult<Option<HashMap<String, BatchFile>>> {
    #[derive(serde::Deserialize)]
    #[serde(rename_all = "camelCase")]
    struct Header {
      #[serde(default)]
      key: String,
      #[serde(default)]
      size: u64,
      #[serde(default)]
      missing: bool,
      #[serde(default)]
      too_large: bool,
      error: Option<String>,
      #[serde(default)]
      end: bool,
    }
    if !self.may_have("download-batch") {
      return Ok(None);
    }
    let body = serde_json::json!({ "keys": keys, "zstd": true });
    let _slot = server_slot().await;
    let sent = self
      .newer_route("download-batch", |url| self.client.post(url).json(&body))
      .await?;
    let Some(response) = sent else {
      return Ok(None);
    };
    let response = refused(response).await?;
    let compressed = response
      .headers()
      .get(frames::ENCODING_HEADER)
      .is_some_and(|encoding| encoding == "zstd");
    let body = response
      .bytes()
      .await
      .map_err(|e| SyncError::NetworkError(e.to_string()))?;
    let mut files = HashMap::new();
    let mut complete = false;
    for (header, data) in frames::read_all(&body, compressed, |h: &Header| h.size)? {
      if header.end {
        complete = true;
        break;
      }
      if let Some(error) = header.error {
        return Err(SyncError::NetworkError(format!(
          "The sync server could not read a file: {error}"
        )));
      }
      let file = match (header.missing, header.too_large) {
        (true, _) => BatchFile::Missing,
        (_, true) => BatchFile::TooLarge,
        _ => BatchFile::Data(data),
      };
      files.insert(header.key, file);
    }
    if !complete {
      return Err(SyncError::NetworkError(
        "The sync server gave an incomplete batch".to_string(),
      ));
    }
    Ok(Some(files))
  }

  /// Switches a profile to new files. `None` from an older server. A
  /// `ConflictError` when another device changed the profile first.
  pub async fn publish(&self, change: &Publish) -> SyncResult<Option<Published>> {
    self
      .index
      .writing(&format!("{}manifest.json", change.profile_root));
    let Some(response) = self
      .newer_route("publish-profile", |url| self.client.post(url).json(change))
      .await?
    else {
      return Ok(None);
    };
    if response.status() == reqwest::StatusCode::CONFLICT {
      return Err(SyncError::ConflictError(
        "Another device changed the profile first".to_string(),
      ));
    }
    json_of(refused(response).await?).await.map(Some)
  }

  /// Whether the server switches a profile to new files in one write. An
  /// upload has to know before its first file.
  pub async fn can_publish(&self) -> bool {
    let speaks_new = self.speaks_new_protocol.load(Ordering::Relaxed)
      || (self.may_have("state") && matches!(self.load_state(None).await, Ok(Some(_))));
    speaks_new && self.may_have("publish-profile")
  }

  /// Stores one small object: with one request where the server can.
  pub async fn put_small(&self, item: BatchItem) -> SyncResult<()> {
    let item = [item];
    if item[0].data.len() <= BATCH_ITEM {
      if let Some(mut results) = self.upload_batch(&item, false).await? {
        return results.pop().unwrap_or(Ok(()));
      }
    }
    let [item] = item;
    let presign = self
      .presign_upload_with_metadata(&item.key, item.content_type.as_deref(), item.metadata)
      .await?;
    self
      .upload_bytes_with_metadata(
        &presign.url,
        presign.transfer.as_ref(),
        &item.data,
        item.content_type.as_deref(),
        presign.metadata.as_ref(),
      )
      .await
  }

  /// Fetches one small object; `None` when storage has none.
  pub async fn get_small(&self, key: &str) -> SyncResult<Option<Vec<u8>>> {
    let keys = [key.to_string()];
    if let Some(mut files) = self.download_batch(&keys).await? {
      match files.remove(key) {
        Some(BatchFile::Data(data)) => return Ok(Some(data)),
        Some(BatchFile::Missing) | None => return Ok(None),
        Some(BatchFile::TooLarge) => {}
      }
    }
    let presign = self.presign_download(key).await?;
    match self.download(&presign.url).await {
      Ok(downloaded) => Ok(Some(downloaded.data)),
      Err(e) if e.http_status() == Some(404) => Ok(None),
      Err(e) => Err(e),
    }
  }

  /// What storage holds under `key`. While the index is current this asks
  /// nobody.
  pub async fn stat(&self, key: &str) -> SyncResult<StatResponse> {
    match self.index.look(key) {
      Some(known) => Ok(known),
      None => self.stat_now(key).await,
    }
  }

  /// `stat` from the server itself, for what cannot be undone.
  pub async fn stat_now(&self, key: &str) -> SyncResult<StatResponse> {
    self
      .post_object(
        "stat",
        &StatRequest {
          key: key.to_string(),
        },
      )
      .await
  }

  pub async fn presign_upload(
    &self,
    key: &str,
    content_type: Option<&str>,
  ) -> SyncResult<PresignUploadResponse> {
    self
      .presign_upload_with_metadata(key, content_type, None)
      .await
  }

  /// Presign an upload, asking the server to sign `metadata` into the object as
  /// `x-amz-meta-*`. The response echoes the metadata the server actually signed
  /// (empty/None on older servers); the caller must send exactly that back on
  /// the PUT via `upload_bytes_with_metadata`.
  pub async fn presign_upload_with_metadata(
    &self,
    key: &str,
    content_type: Option<&str>,
    metadata: Option<std::collections::HashMap<String, String>>,
  ) -> SyncResult<PresignUploadResponse> {
    self.index.writing(key);
    self
      .post_object(
        "presign-upload",
        &PresignUploadRequest {
          key: key.to_string(),
          content_type: content_type.map(|s| s.to_string()),
          expires_in: Some(3600),
          metadata,
        },
      )
      .await
  }

  pub async fn presign_download(&self, key: &str) -> SyncResult<PresignDownloadResponse> {
    self
      .post_object(
        "presign-download",
        &PresignDownloadRequest {
          key: key.to_string(),
          expires_in: Some(3600),
        },
      )
      .await
  }

  pub async fn delete(&self, key: &str, tombstone_key: Option<&str>) -> SyncResult<DeleteResponse> {
    self.index.writing(key);
    if let Some(tombstone) = tombstone_key {
      self.index.writing(tombstone);
    }
    self
      .post_object(
        "delete",
        &DeleteRequest {
          key: key.to_string(),
          tombstone_key: tombstone_key.map(|s| s.to_string()),
          deleted_at: Some(chrono::Utc::now().to_rfc3339()),
        },
      )
      .await
  }

  pub async fn list(&self, prefix: &str) -> SyncResult<ListResponse> {
    self.list_page(prefix, None).await
  }

  async fn list_page(
    &self,
    prefix: &str,
    continuation_token: Option<String>,
  ) -> SyncResult<ListResponse> {
    self
      .post_object(
        "list",
        &ListRequest {
          prefix: prefix.to_string(),
          max_keys: Some(1000),
          continuation_token,
        },
      )
      .await
  }

  /// The keys under `prefix`, without a request while the index is current.
  /// It lists settings, manifests and metadata only, no browser files.
  pub async fn keys_under(&self, prefix: &str) -> SyncResult<Vec<String>> {
    if let Some(keys) = self.index.keys_under(prefix) {
      return Ok(keys);
    }
    let listed = self.list_all(prefix).await?;
    Ok(listed.into_iter().map(|object| object.key).collect())
  }

  /// List all objects under a prefix, paginating through all results
  pub async fn list_all(&self, prefix: &str) -> SyncResult<Vec<ListObject>> {
    let mut all_objects = Vec::new();
    let mut continuation_token: Option<String> = None;

    loop {
      let response = self.list_page(prefix, continuation_token).await?;
      all_objects.extend(response.objects);

      if !response.is_truncated {
        break;
      }
      continuation_token = response.next_continuation_token;
      if continuation_token.is_none() {
        break;
      }
    }

    Ok(all_objects)
  }

  /// Uploads to a presign answer: through `transfer` when the server offers
  /// it, else to `presigned_url`.
  pub async fn upload_bytes(
    &self,
    presigned_url: &str,
    transfer: Option<&SealedTransfer>,
    data: &[u8],
    content_type: Option<&str>,
  ) -> SyncResult<()> {
    self
      .upload_bytes_with_metadata(presigned_url, transfer, data, content_type, None)
      .await
  }

  /// `upload_bytes`, sending `metadata` as `x-amz-meta-*` headers. These MUST
  /// be exactly the metadata the presign signed (from
  /// `PresignUploadResponse::metadata`) or the upload is refused.
  pub async fn upload_bytes_with_metadata(
    &self,
    presigned_url: &str,
    transfer: Option<&SealedTransfer>,
    data: &[u8],
    content_type: Option<&str>,
    metadata: Option<&std::collections::HashMap<String, String>>,
  ) -> SyncResult<()> {
    let _slot = match transfer {
      Some(_) => Some(server_slot().await),
      None => None,
    };
    match transfer {
      Some(transfer) if data.len() as u64 > transfer.part_size => {
        self
          .upload_in_parts(transfer, data, content_type, metadata)
          .await
      }
      Some(transfer) => {
        self
          .put_once(&transfer.url, data, content_type, metadata)
          .await
      }
      None => {
        self
          .put_once(presigned_url, data, content_type, metadata)
          .await
      }
    }
  }

  fn with_upload_headers(
    mut req: reqwest::RequestBuilder,
    content_type: Option<&str>,
    metadata: Option<&std::collections::HashMap<String, String>>,
  ) -> reqwest::RequestBuilder {
    if let Some(ct) = content_type {
      req = req.header("Content-Type", ct);
    }
    for (k, v) in metadata.into_iter().flatten() {
      req = req.header(format!("x-amz-meta-{k}"), v);
    }
    req
  }

  /// Sends `build()`. For a sync server's own transfer URL, again while the
  /// answer is busy (503, 429), waiting what Retry-After asks or a growing
  /// backoff, for at most `BUSY_BUDGET`: that server limits transfers per
  /// account. Storage's own answers go back at once, to the file's retries.
  async fn send_patiently(
    &self,
    url: &str,
    build: impl Fn() -> reqwest::RequestBuilder,
  ) -> SyncResult<reqwest::Response> {
    let patient = url.contains(SERVER_TRANSFER_PATH);
    let started = std::time::Instant::now();
    let mut backoff = Duration::from_secs(1);
    loop {
      // The storage host here may come from a presigned URL, so on a
      // self-hosted server it is whatever the server signed against,
      // frequently an address only the server can resolve. `reqwest`'s own
      // Display collapses that to "error sending request"; report the
      // innermost cause and the host it names.
      let response = build()
        .send()
        .await
        .map_err(|e| SyncError::NetworkError(super::preflight::transport_reason_for(url, &e)))?;
      let busy = matches!(response.status().as_u16(), 429 | 503);
      let wait = retry_after(&response).unwrap_or(backoff).min(BUSY_WAIT_MAX);
      if !patient || !busy || started.elapsed() + wait > BUSY_BUDGET {
        return Ok(response);
      }
      log::debug!("Transfer busy, waiting wait_ms={}", wait.as_millis());
      tokio::time::sleep(wait).await;
      backoff = (backoff * 2).min(BUSY_WAIT_MAX);
    }
  }

  /// Sends a request of an upload in parts; any answer but a success is an
  /// error carrying the server's own words.
  async fn send_part_request(
    &self,
    url: &str,
    build: impl Fn() -> reqwest::RequestBuilder,
  ) -> SyncResult<reqwest::Response> {
    let response = self.send_patiently(url, build).await?;
    if !response.status().is_success() {
      let status = response.status();
      let body = response.text().await.unwrap_or_default();
      if let Some(deleted) = SyncError::deleted(status.as_u16(), &body) {
        return Err(deleted);
      }
      return Err(SyncError::NetworkError(format!(
        "Upload failed with status {status}: {body}"
      )));
    }
    Ok(response)
  }

  /// The server's protocol for files larger than one request may carry:
  /// start with the size, send each part (retried on its own), then join
  /// them. A failure aborts the upload, so storage keeps nothing half done.
  async fn upload_in_parts(
    &self,
    transfer: &SealedTransfer,
    data: &[u8],
    content_type: Option<&str>,
    metadata: Option<&std::collections::HashMap<String, String>>,
  ) -> SyncResult<()> {
    let start = || {
      Self::with_upload_headers(
        self
          .client
          .post(&transfer.url)
          .header(UPLOAD_LENGTH_HEADER, data.len().to_string())
          .header("Content-Length", "0"),
        content_type,
        metadata,
      )
    };
    let started: PartsStarted = self
      .send_part_request(&transfer.url, start)
      .await?
      .json()
      .await
      .map_err(|e| SyncError::SerializationError(e.to_string()))?;
    let outcome = self.send_parts(transfer, &started, data).await;
    if outcome.is_err() {
      let abort = with_query(&transfer.url, &[("upload", &started.upload)])?;
      if let Err(e) = self.client.delete(&abort).send().await {
        log::debug!("Upload abort failed err=\"{e}\"");
      }
    }
    outcome
  }

  async fn send_parts(
    &self,
    transfer: &SealedTransfer,
    started: &PartsStarted,
    data: &[u8],
  ) -> SyncResult<()> {
    let part_size = usize::try_from(started.part_size)
      .ok()
      .filter(|size| *size > 0)
      .ok_or_else(|| SyncError::InvalidData("The server gave no part size".to_string()))?;
    let chunks: Vec<&[u8]> = data.chunks(part_size).collect();
    if chunks.len() as u64 != started.parts {
      return Err(SyncError::InvalidData(format!(
        "The server expects {} parts, the file has {}",
        started.parts,
        chunks.len()
      )));
    }
    let mut etags = Vec::with_capacity(chunks.len());
    for (index, chunk) in chunks.iter().enumerate() {
      let number = (index + 1).to_string();
      let url = with_query(
        &transfer.url,
        &[("upload", &started.upload), ("part", &number)],
      )?;
      let mut attempt = 0;
      let etag = loop {
        attempt += 1;
        let req = || {
          self
            .client
            .put(&url)
            .header("Content-Length", chunk.len().to_string())
            .body(chunk.to_vec())
        };
        match self.send_part_request(&url, req).await {
          Ok(response) => {
            break response
              .headers()
              .get("etag")
              .and_then(|v| v.to_str().ok())
              .map(str::to_string)
              .ok_or_else(|| {
                SyncError::InvalidData(format!("Part {number} came back without an ETag"))
              })?;
          }
          Err(e) if attempt >= PART_ATTEMPTS => return Err(e),
          Err(e) => {
            log::debug!("Part retry part={number} attempt={attempt} err=\"{e}\"");
            tokio::time::sleep(PART_RETRY_DELAY * attempt).await;
          }
        }
      };
      etags.push(etag);
    }
    let complete = with_query(
      &transfer.url,
      &[("upload", &started.upload), ("op", "complete")],
    )?;
    let req = || {
      self
        .client
        .post(&complete)
        .json(&serde_json::json!({ "parts": etags }))
    };
    self.send_part_request(&complete, req).await.map(|_| ())
  }

  /// One PUT, as S3 takes it.
  async fn put_once(
    &self,
    presigned_url: &str,
    data: &[u8],
    content_type: Option<&str>,
    metadata: Option<&std::collections::HashMap<String, String>>,
  ) -> SyncResult<()> {
    let req = || {
      Self::with_upload_headers(
        self
          .client
          .put(presigned_url)
          .header("Content-Length", data.len().to_string())
          .body(data.to_vec()),
        content_type,
        metadata,
      )
    };
    let response = self.send_patiently(presigned_url, req).await?;

    if !response.status().is_success() {
      let status = response.status();
      let body = response.text().await.unwrap_or_default();
      if let Some(deleted) = SyncError::deleted(status.as_u16(), &body) {
        return Err(deleted);
      }
      return Err(SyncError::NetworkError(format!(
        "Upload failed with status {status}: {body}"
      )));
    }

    Ok(())
  }

  pub async fn download_bytes(&self, presigned_url: &str) -> SyncResult<Vec<u8>> {
    self
      .download(presigned_url)
      .await
      .map(|downloaded| downloaded.data)
  }

  pub async fn download(&self, presigned_url: &str) -> SyncResult<Downloaded> {
    let _slot = match presigned_url.contains(SERVER_TRANSFER_PATH) {
      true => Some(server_slot().await),
      false => None,
    };
    let response = self
      .send_patiently(presigned_url, || self.client.get(presigned_url))
      .await?;

    if !response.status().is_success() {
      return Err(SyncError::NetworkError(format!(
        "Download failed with status: {}",
        response.status()
      )));
    }

    let etag = response
      .headers()
      .get(reqwest::header::ETAG)
      .and_then(|etag| etag.to_str().ok())
      .map(str::to_string);
    let data = response
      .bytes()
      .await
      .map_err(|e| SyncError::NetworkError(e.to_string()))?;
    Ok(Downloaded {
      data: data.into(),
      etag,
    })
  }

  pub async fn presign_upload_batch(
    &self,
    items: Vec<(String, Option<String>)>,
  ) -> SyncResult<PresignUploadBatchResponse> {
    let chunk_size = 500;
    let mut all_items = Vec::new();

    for chunk in items.chunks(chunk_size) {
      let request = PresignUploadBatchRequest {
        items: chunk
          .iter()
          .map(|(key, content_type)| PresignUploadBatchItem {
            key: key.clone(),
            content_type: content_type.clone(),
          })
          .collect(),
        expires_in: Some(3600),
      };

      let batch_response: PresignUploadBatchResponse =
        self.post_object("presign-upload-batch", &request).await?;

      all_items.extend(batch_response.items);
    }

    Ok(PresignUploadBatchResponse { items: all_items })
  }

  pub async fn presign_download_batch(
    &self,
    keys: Vec<String>,
  ) -> SyncResult<PresignDownloadBatchResponse> {
    let chunk_size = 500;
    let mut all_items = Vec::new();

    for chunk in keys.chunks(chunk_size) {
      let request = PresignDownloadBatchRequest {
        keys: chunk.to_vec(),
        expires_in: Some(3600),
      };

      let batch_response: PresignDownloadBatchResponse =
        self.post_object("presign-download-batch", &request).await?;

      all_items.extend(batch_response.items);
    }

    Ok(PresignDownloadBatchResponse { items: all_items })
  }

  pub async fn delete_prefix(
    &self,
    prefix: &str,
    tombstone_key: Option<&str>,
  ) -> SyncResult<DeletePrefixResponse> {
    self.index.deleting_under(prefix);
    if let Some(tombstone) = tombstone_key {
      self.index.writing(tombstone);
    }
    self
      .post_object(
        "delete-prefix",
        &DeletePrefixRequest {
          prefix: prefix.to_string(),
          tombstone_key: tombstone_key.map(|s| s.to_string()),
          deleted_at: Some(chrono::Utc::now().to_rfc3339()),
        },
      )
      .await
  }

  async fn post_json<B: serde::Serialize, T: serde::de::DeserializeOwned>(
    &self,
    path: &str,
    body: &B,
  ) -> SyncResult<T> {
    let url = self.url(path);
    let response = self.authed(|| self.client.post(&url).json(body)).await?;
    json_of(refused(response).await?).await
  }

  /// A call to the server's profile lease routes (`/v1/locks/<route>`): the
  /// status and the JSON body, or `Null` for a body that is not JSON. Only a
  /// failure to reach the server is an error.
  pub async fn lease(
    &self,
    route: &str,
    body: &serde_json::Value,
  ) -> SyncResult<(u16, serde_json::Value)> {
    let url = format!("{}/v1/locks/{route}", self.base_url);
    let response = self
      .authed(|| {
        self
          .client
          .post(&url)
          .timeout(Duration::from_secs(20))
          .json(body)
      })
      .await?;
    let status = response.status().as_u16();
    let text = response.text().await.unwrap_or_default();
    Ok((
      status,
      serde_json::from_str(&text).unwrap_or(serde_json::Value::Null),
    ))
  }

  pub async fn snapshots_list(
    &self,
    profile_root: &str,
  ) -> SyncResult<Vec<super::restore_points::RestorePoint>> {
    #[derive(serde::Deserialize)]
    struct Listed {
      snapshots: Vec<super::restore_points::RestorePoint>,
    }
    let listed: Listed = self
      .post_json(
        "snapshots/list",
        &serde_json::json!({ "profileRoot": profile_root }),
      )
      .await?;
    Ok(listed.snapshots)
  }

  pub async fn snapshots_create(
    &self,
    profile_root: &str,
    kind: &str,
  ) -> SyncResult<super::restore_points::RestorePoint> {
    self
      .post_json(
        "snapshots/create",
        &serde_json::json!({ "profileRoot": profile_root, "kind": kind }),
      )
      .await
  }

  pub async fn snapshots_delete(&self, profile_root: &str, id: &str) -> SyncResult<()> {
    let _: serde_json::Value = self
      .post_json(
        "snapshots/delete",
        &serde_json::json!({ "profileRoot": profile_root, "id": id }),
      )
      .await?;
    Ok(())
  }

  pub async fn snapshots_restore_files(&self, profile_root: &str, id: &str) -> SyncResult<()> {
    let _: serde_json::Value = self
      .post_json(
        "snapshots/restore-files",
        &serde_json::json!({ "profileRoot": profile_root, "id": id }),
      )
      .await?;
    Ok(())
  }
}

#[cfg(test)]
mod tests {
  use super::*;
  use std::collections::HashMap;
  use wiremock::matchers::{body_bytes, body_json, header, method, path, query_param};
  use wiremock::{Mock, MockServer, ResponseTemplate};

  fn client() -> SyncClient {
    SyncClient::new("http://127.0.0.1:1".to_string(), "unused".to_string())
  }

  fn transfer(server: &MockServer, part_size: u64) -> SealedTransfer {
    SealedTransfer {
      url: format!("{}/v1/transfer?key=k&expires=1&sig=s", server.uri()),
      part_size,
    }
  }

  fn meta() -> HashMap<String, String> {
    HashMap::from([("updated-at".to_string(), "7".to_string())])
  }

  /// Answers 401 to `refused` and the stat of a present object to `accepted`.
  async fn server_accepting(accepted: &str, refused: &str) -> MockServer {
    let server = MockServer::start().await;
    Mock::given(method("POST"))
      .and(path("/v1/objects/stat"))
      .and(header(
        "authorization",
        format!("Bearer {refused}").as_str(),
      ))
      .respond_with(ResponseTemplate::new(401).set_body_json(serde_json::json!({
        "message": "Invalid sync token or JWT",
      })))
      .mount(&server)
      .await;
    Mock::given(method("POST"))
      .and(path("/v1/objects/stat"))
      .and(header(
        "authorization",
        format!("Bearer {accepted}").as_str(),
      ))
      .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
        "exists": true,
      })))
      .mount(&server)
      .await;
    server
  }

  #[tokio::test]
  async fn an_expired_account_token_is_replaced_and_the_request_sent_again() {
    let server = server_accepting("fresh", "expired").await;
    let tokens = std::sync::Arc::new(std::sync::Mutex::new(vec![
      "fresh".to_string(),
      "expired".to_string(),
    ]));
    let client =
      SyncClient::with_credential(server.uri(), SyncCredential::Scripted(tokens.clone()));

    assert!(client.stat("k").await.unwrap().exists);
    assert_eq!(*tokens.lock().unwrap(), vec!["fresh".to_string()]);
    // The next request starts with the new token.
    assert!(client.stat("k").await.unwrap().exists);
    assert_eq!(server.received_requests().await.unwrap().len(), 3);
  }

  #[tokio::test]
  async fn a_refusal_with_no_new_token_to_try_is_reported() {
    let server = server_accepting("fresh", "expired").await;
    let scripted = SyncClient::with_credential(
      server.uri(),
      SyncCredential::Scripted(std::sync::Arc::new(std::sync::Mutex::new(vec![
        "expired".to_string(),
        "expired".to_string(),
      ]))),
    );
    let fixed = SyncClient::new(server.uri(), "expired".to_string());

    for client in [scripted, fixed] {
      let refused = client.stat("k").await.unwrap_err();
      assert_eq!(refused.user_code().0, "SYNC_AUTH_FAILED");
    }
    assert_eq!(server.received_requests().await.unwrap().len(), 2);
  }

  #[tokio::test]
  async fn without_a_transfer_the_presigned_url_takes_the_file() {
    let server = MockServer::start().await;
    Mock::given(method("PUT"))
      .and(path("/bucket/k"))
      .and(body_bytes(b"data".to_vec()))
      .respond_with(ResponseTemplate::new(200))
      .expect(1)
      .mount(&server)
      .await;
    client()
      .upload_bytes(&format!("{}/bucket/k", server.uri()), None, b"data", None)
      .await
      .unwrap();
  }

  #[tokio::test]
  async fn a_file_within_one_part_goes_through_the_server_in_one_request() {
    let server = MockServer::start().await;
    Mock::given(method("PUT"))
      .and(path("/v1/transfer"))
      .and(header("x-amz-meta-updated-at", "7"))
      .and(header("content-type", "application/json"))
      .and(body_bytes(b"data".to_vec()))
      .respond_with(ResponseTemplate::new(200))
      .expect(1)
      .mount(&server)
      .await;
    client()
      .upload_bytes_with_metadata(
        "https://storage.invalid/never",
        Some(&transfer(&server, 4)),
        b"data",
        Some("application/json"),
        Some(&meta()),
      )
      .await
      .unwrap();
  }

  #[tokio::test]
  async fn a_larger_file_goes_up_in_parts_and_a_failed_part_is_sent_again() {
    let server = MockServer::start().await;
    Mock::given(method("POST"))
      .and(path("/v1/transfer"))
      .and(header("x-donut-upload-length", "10"))
      .and(header("x-amz-meta-updated-at", "7"))
      .respond_with(
        ResponseTemplate::new(200)
          .set_body_json(serde_json::json!({ "upload": "T.1", "partSize": 4, "parts": 3 })),
      )
      .expect(1)
      .mount(&server)
      .await;
    for (part, body) in [("1", &b"0123"[..]), ("2", b"4567"), ("3", b"89")] {
      if part == "2" {
        Mock::given(method("PUT"))
          .and(query_param("part", part))
          .respond_with(ResponseTemplate::new(503))
          .up_to_n_times(1)
          .with_priority(1)
          .mount(&server)
          .await;
      }
      Mock::given(method("PUT"))
        .and(query_param("upload", "T.1"))
        .and(query_param("part", part))
        .and(query_param("key", "k"))
        .and(body_bytes(body.to_vec()))
        .respond_with(ResponseTemplate::new(200).insert_header("etag", format!("\"e{part}\"")))
        .expect(1)
        .mount(&server)
        .await;
    }
    Mock::given(method("POST"))
      .and(query_param("op", "complete"))
      .and(query_param("upload", "T.1"))
      .and(body_json(
        serde_json::json!({ "parts": ["\"e1\"", "\"e2\"", "\"e3\""] }),
      ))
      .respond_with(ResponseTemplate::new(200))
      .expect(1)
      .mount(&server)
      .await;
    client()
      .upload_bytes_with_metadata(
        "https://storage.invalid/never",
        Some(&transfer(&server, 4)),
        b"0123456789",
        None,
        Some(&meta()),
      )
      .await
      .unwrap();
  }

  #[tokio::test]
  async fn a_part_that_keeps_failing_aborts_the_upload() {
    let server = MockServer::start().await;
    Mock::given(method("POST"))
      .and(path("/v1/transfer"))
      .respond_with(
        ResponseTemplate::new(200)
          .set_body_json(serde_json::json!({ "upload": "T.2", "partSize": 4, "parts": 2 })),
      )
      .mount(&server)
      .await;
    Mock::given(method("PUT"))
      .respond_with(ResponseTemplate::new(500).set_body_string("no"))
      .expect(u64::from(PART_ATTEMPTS))
      .mount(&server)
      .await;
    Mock::given(method("DELETE"))
      .and(query_param("upload", "T.2"))
      .respond_with(ResponseTemplate::new(204))
      .expect(1)
      .mount(&server)
      .await;
    let error = client()
      .upload_bytes(
        "https://storage.invalid/never",
        Some(&transfer(&server, 4)),
        b"01234567",
        None,
      )
      .await
      .unwrap_err();
    assert!(error.to_string().contains("500"), "{error}");
  }

  #[tokio::test]
  async fn a_part_count_that_disagrees_with_the_file_is_refused_before_sending() {
    let server = MockServer::start().await;
    Mock::given(method("POST"))
      .respond_with(
        ResponseTemplate::new(200)
          .set_body_json(serde_json::json!({ "upload": "T.3", "partSize": 4, "parts": 5 })),
      )
      .mount(&server)
      .await;
    Mock::given(method("DELETE"))
      .respond_with(ResponseTemplate::new(204))
      .expect(1)
      .mount(&server)
      .await;
    assert!(client()
      .upload_bytes(
        "https://x.invalid",
        Some(&transfer(&server, 4)),
        b"0123456",
        None
      )
      .await
      .is_err());
  }

  #[tokio::test]
  async fn a_busy_server_is_waited_for_as_it_asks() {
    let server = MockServer::start().await;
    Mock::given(method("GET"))
      .respond_with(ResponseTemplate::new(503).insert_header("retry-after", "1"))
      .up_to_n_times(2)
      .with_priority(1)
      .mount(&server)
      .await;
    Mock::given(method("GET"))
      .respond_with(ResponseTemplate::new(200).set_body_bytes(b"done".to_vec()))
      .expect(1)
      .mount(&server)
      .await;
    let started = std::time::Instant::now();
    let url = format!("{}/v1/transfer?key=k&expires=1&sig=s", server.uri());
    assert_eq!(client().download_bytes(&url).await.unwrap(), b"done");
    assert!(
      started.elapsed() >= Duration::from_secs(2),
      "waited Retry-After twice"
    );
  }

  #[tokio::test]
  async fn a_busy_storage_url_fails_at_once_for_the_file_retries() {
    let server = MockServer::start().await;
    Mock::given(method("GET"))
      .respond_with(ResponseTemplate::new(503).insert_header("retry-after", "30"))
      .expect(1)
      .mount(&server)
      .await;
    let url = format!("{}/bucket/k?X-Amz-Signature=s", server.uri());
    assert!(client().download_bytes(&url).await.is_err());
  }

  async fn answering(route: &str, answer: ResponseTemplate) -> (MockServer, SyncClient) {
    let server = MockServer::start().await;
    Mock::given(method("POST"))
      .and(path(format!("/v1/objects/{route}")))
      .respond_with(answer)
      .mount(&server)
      .await;
    let client = SyncClient::new(server.uri(), "token".to_string());
    (server, client)
  }

  #[tokio::test]
  async fn state_fills_the_index_and_later_stats_ask_nobody() {
    let (server, client) = answering(
      "state",
      ResponseTemplate::new(200).set_body_json(serde_json::json!({
        "cursor": "i.4",
        "full": true,
        "objects": [{
          "key": "profiles/p/metadata.json",
          "etag": "\"e\"",
          "lastModified": "2026-01-01T00:00:00.000Z",
          "size": 9,
          "updatedAt": 7,
          "groupId": "__ungrouped__",
        }],
        "deleted": [],
      })),
    )
    .await;
    assert!(client.can_publish().await);
    let stat = client.stat("profiles/p/metadata.json").await.unwrap();
    assert_eq!(stat.etag.as_deref(), Some("\"e\""));
    let metadata = stat.metadata.unwrap();
    assert_eq!(metadata["updated-at"], "7");
    assert_eq!(metadata["group-id"], "__ungrouped__");
    assert!(!client.stat("proxies/none.json").await.unwrap().exists);
    assert_eq!(
      client.keys_under("profiles/").await.unwrap(),
      ["profiles/p/metadata.json"]
    );
    assert_eq!(server.received_requests().await.unwrap().len(), 1);
  }

  #[tokio::test]
  async fn an_older_server_is_not_asked_for_a_new_route_again() {
    let (server, client) = answering("other", ResponseTemplate::new(200)).await;
    assert!(!client.can_publish().await);
    assert!(!client.can_publish().await);
    assert!(client.load_state(None).await.unwrap().is_none());
    assert_eq!(server.received_requests().await.unwrap().len(), 1);
  }

  #[tokio::test]
  async fn a_proxy_that_limits_bodies_turns_batches_off() {
    let (server, client) = answering("upload-batch", ResponseTemplate::new(413)).await;
    let item = || BatchItem {
      key: "k".to_string(),
      data: b"data".to_vec(),
      content_type: None,
      metadata: None,
      expected: None,
    };
    assert!(client
      .upload_batch(&[item()], false)
      .await
      .unwrap()
      .is_none());
    assert!(!client.may_have("upload-batch"));
    assert!(client.may_have("download-batch"));
    assert_eq!(server.received_requests().await.unwrap().len(), 1);
  }

  #[tokio::test]
  async fn a_publish_over_another_device_s_change_is_a_conflict() {
    let (server, client) = answering(
      "publish-profile",
      ResponseTemplate::new(409).set_body_json(serde_json::json!({ "code": "MANIFEST_CHANGED" })),
    )
    .await;
    let change = |expected| Publish {
      profile_root: "profiles/p/".to_string(),
      manifest_object: "files/.objects/m".to_string(),
      content_type: "application/json",
      expected,
      copies: Vec::new(),
      deletes: Vec::new(),
    };
    for expected in [None, Some(None), Some(Some("\"e\"".to_string()))] {
      let refused = client.publish(&change(expected)).await;
      assert!(matches!(refused, Err(SyncError::ConflictError(_))));
    }
    let sent: Vec<serde_json::Value> = server
      .received_requests()
      .await
      .unwrap()
      .iter()
      .map(|r| serde_json::from_slice(&r.body).unwrap())
      .collect();
    assert!(sent[0].get("expected").is_none(), "unchecked");
    assert!(sent[1]["expected"].is_null() && sent[1].get("expected").is_some());
    assert_eq!(sent[2]["expected"], "\"e\"");
  }

  #[tokio::test]
  async fn a_checked_file_another_device_changed_is_a_conflict() {
    let (server, client) = answering(
      "upload-batch",
      ResponseTemplate::new(200).set_body_json(serde_json::json!({
        "items": [{ "ok": false, "status": 412, "message": "changed" }],
      })),
    )
    .await;
    for expected in [None, Some(None), Some(Some("\"e\"".to_string()))] {
      let item = BatchItem {
        key: "proxies/p.json".to_string(),
        data: b"x".to_vec(),
        content_type: None,
        metadata: None,
        expected,
      };
      let refused = client.put_small(item).await;
      assert!(matches!(refused, Err(SyncError::ConflictError(_))));
    }
    let sent: Vec<serde_json::Value> = server
      .received_requests()
      .await
      .unwrap()
      .iter()
      .map(|r| {
        frames::read_all(&r.body, false, |header: &serde_json::Value| {
          header["size"].as_u64().unwrap()
        })
        .unwrap()[0]
          .0
          .clone()
      })
      .collect();
    assert!(sent[0].get("expected").is_none(), "unchecked");
    assert!(sent[1]["expected"].is_null() && sent[1].get("expected").is_some());
    assert_eq!(sent[2]["expected"], "\"e\"");
  }

  #[tokio::test]
  async fn a_batch_answer_that_was_cut_off_is_no_answer() {
    let mut body = Vec::new();
    let header = serde_json::json!({ "key": "a", "size": 1 });
    frames::push(&mut body, &header, b"x").unwrap();
    let (_server, client) = answering(
      "download-batch",
      ResponseTemplate::new(200).set_body_bytes(body),
    )
    .await;
    let cut = client.download_batch(&["a".to_string()]).await;
    assert!(matches!(cut, Err(SyncError::NetworkError(_))));
  }

  #[test]
  fn answers_from_servers_that_do_not_seal_have_no_transfer() {
    let old: PresignUploadResponse =
      serde_json::from_str(r#"{"url":"u","expiresAt":"t"}"#).unwrap();
    assert_eq!(old.transfer, None);
    let new: PresignUploadBatchItemResponse = serde_json::from_str(
      r#"{"key":"k","url":"u","expiresAt":"t","transfer":{"url":"v","partSize":8388608}}"#,
    )
    .unwrap();
    assert_eq!(
      new.transfer,
      Some(SealedTransfer {
        url: "v".to_string(),
        part_size: 8_388_608
      })
    );
  }
}
