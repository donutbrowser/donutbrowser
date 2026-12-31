//! Many small objects in one request: `upload-batch` and `download-batch`. A
//! profile has hundreds of small files, and one request for each costs a round
//! trip.

use std::collections::HashMap;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Duration;

use bytes::Bytes;
use futures_util::{Stream, StreamExt};
use http_body_util::{BodyExt, StreamBody};
use hyper::body::{Frame as BodyFrame, Incoming};
use hyper::http::request::Parts;
use hyper::{Response, header};
use serde_json::{Map, Value, json};
use tokio::sync::{OwnedSemaphorePermit, Semaphore};

use super::access::Change;
use super::{SyncService, sanitize_metadata};
use crate::auth::{Mode, UserContext};
use crate::error::ApiError;
use crate::expected::Expected;
use crate::frames::{
  Frame, FrameError, FrameReader, FrameWriter, MAX_BODY, MAX_ITEM, MAX_ITEMS, MEDIA_TYPE,
};
use crate::http::{BoxError, ResBody, drain, error_response, json_response};
use crate::jsval::{Body, field_of};
use crate::log;
use crate::slots::{SLOT_WAIT, Slot};
use crate::store::StoreError;
use crate::transfer::{busy, content_length, header_text};

const CONTEXT: &str = "Batches";
/// Objects written or read at a time for one batch.
const CONCURRENCY: usize = 16;
/// A body that sends nothing for this long is dropped, and one that is not
/// whole by `BODY_TIME`.
const BODY_IDLE: Duration = Duration::from_secs(60);
const BODY_TIME: Duration = Duration::from_secs(600);
/// Object bytes all batches together keep in memory.
const MEMORY: usize = 512 * 1024 * 1024;
const MEMORY_UNIT: usize = 1024;
/// A body reserves its memory in steps of this much.
const MEMORY_STEP: usize = 1024 * 1024;
/// Header bytes of a downloaded item besides its key.
const ITEM_OVERHEAD: usize = 64;
const DEFAULT_CONTENT_TYPE: &str = "application/octet-stream";
const ENCODING_HEADER: &str = "x-donut-encoding";

/// Room for the bytes of batches under way.
pub struct Memory(Arc<Semaphore>);

impl Default for Memory {
  fn default() -> Self {
    Self(Arc::new(Semaphore::new(MEMORY / MEMORY_UNIT)))
  }
}

impl Memory {
  /// `None` when no room came free in time.
  async fn reserve(&self, bytes: usize) -> Option<OwnedSemaphorePermit> {
    let units = bytes.div_ceil(MEMORY_UNIT) as u32;
    tokio::time::timeout(SLOT_WAIT, self.0.clone().acquire_many_owned(units))
      .await
      .ok()?
      .ok()
  }
}

enum ReadError {
  Refused(ApiError),
  Busy,
}

impl From<FrameError> for ReadError {
  fn from(error: FrameError) -> Self {
    Self::Refused(match error {
      FrameError::TooLarge(message) => ApiError::with_message(413, message),
      FrameError::Invalid(message) => ApiError::bad_request(message),
    })
  }
}

fn cut_off() -> ReadError {
  FrameError::Invalid("the body was cut off").into()
}

/// Reads a whole batch, with the memory it holds.
async fn read_frames<B>(
  body: &mut B,
  zstd: bool,
  memory: &Memory,
) -> Result<(Vec<Frame>, Option<OwnedSemaphorePermit>), ReadError>
where
  B: hyper::body::Body<Data = Bytes> + Unpin,
{
  let mut reader =
    FrameReader::new(zstd).map_err(|e| ReadError::Refused(ApiError::Internal(e.to_string())))?;
  let mut held: Option<OwnedSemaphorePermit> = None;
  let deadline = tokio::time::Instant::now() + BODY_TIME;
  loop {
    let idle = tokio::time::timeout(BODY_IDLE, body.frame());
    let chunk = match tokio::time::timeout_at(deadline, idle).await {
      Ok(Ok(Some(Ok(chunk)))) => chunk,
      Ok(Ok(None)) => return Ok((reader.finish()?, held)),
      _ => return Err(cut_off()),
    };
    let Some(data) = chunk.data_ref() else {
      continue;
    };
    let mut rest: &[u8] = data;
    while !rest.is_empty() || reader.holds_more() {
      rest = reader.push(rest)?;
      let room = held.as_ref().map_or(0, |held| held.num_permits()) * MEMORY_UNIT;
      if reader.decoded() > room {
        let more = memory.reserve(MEMORY_STEP).await.ok_or(ReadError::Busy)?;
        match &mut held {
          Some(held) => held.merge(more),
          None => held = Some(more),
        }
      }
    }
  }
}

struct Upload {
  key: String,
  /// The version it replaces, when the caller wants that checked.
  expected: Option<Expected>,
  scoped: String,
  content_type: String,
  metadata: Vec<(String, String)>,
  bytes: Vec<u8>,
  /// The earlier item with this key and these bytes: one write serves both.
  same_as: Option<usize>,
}

enum WriteError {
  /// It is not the version the caller changed.
  Changed,
  Storage(StoreError),
}

struct Download {
  header: Value,
  bytes: Vec<u8>,
  _memory: Option<OwnedSemaphorePermit>,
}

impl Download {
  fn without_bytes(key: &str, why: &str, value: Value) -> Self {
    let mut header = Map::new();
    header.insert("key".to_string(), json!(key));
    header.insert("size".to_string(), json!(0));
    header.insert(why.to_string(), value);
    Self {
      header: Value::Object(header),
      bytes: Vec::new(),
      _memory: None,
    }
  }
}

/// The keys of a `download-batch` body.
fn keys_of(body: &Body) -> Result<Vec<String>, ApiError> {
  let invalid = |status| {
    let message = format!("keys must be an array of at most {MAX_ITEMS} keys");
    ApiError::with_message(status, &message)
  };
  let keys = body
    .optional_field("keys")
    .as_array()
    .ok_or_else(|| invalid(400))?;
  if keys.len() > MAX_ITEMS {
    return Err(invalid(413));
  }
  keys
    .iter()
    .map(|key| key.as_str().map(str::to_string))
    .collect::<Option<_>>()
    .ok_or_else(|| invalid(400))
}

impl SyncService {
  /// The batch's items, once every one of them may be written.
  async fn check_uploads(
    &self,
    ctx: &UserContext,
    frames: Vec<Frame>,
  ) -> Result<Vec<Upload>, ApiError> {
    let mut uploads: Vec<Upload> = Vec::with_capacity(frames.len());
    let mut seen: HashMap<String, usize> = HashMap::new();
    for Frame { header, bytes } in frames {
      let header = Value::Object(header);
      let key = field_of(&header, "key")
        .as_str()
        .filter(|key| !key.is_empty())
        .ok_or_else(|| ApiError::bad_request("an item has no key"))?;
      let expected = Expected::parse(field_of(&header, "expected"))?;
      // Files with the same content share a key, and some apps send each one.
      // Different bytes, written at the same time: either could win.
      let same_as = seen.get(key).copied();
      if let Some(first) = same_as.map(|first| &uploads[first])
        && (expected.is_some() || first.expected.is_some() || first.bytes != bytes)
      {
        return Err(ApiError::bad_request("a key is in the batch twice"));
      }
      seen.entry(key.to_string()).or_insert(uploads.len());
      let scoped = self.scope_str(ctx, key);
      self.validate_write_access(ctx, Some(&scoped))?;
      let metadata = sanitize_metadata(field_of(&header, "metadata"));
      self
        .assert_change(ctx, Some(&scoped), Change::Put(metadata.as_deref()))
        .await?;
      uploads.push(Upload {
        key: key.to_string(),
        expected,
        scoped,
        content_type: field_of(&header, "contentType")
          .as_str()
          .unwrap_or(DEFAULT_CONTENT_TYPE)
          .to_string(),
        metadata: metadata.unwrap_or_default(),
        bytes,
        same_as,
      });
    }
    self
      .refuse_deleted(uploads.iter().map(|u| u.scoped.as_str()))
      .await?;
    let keys: Vec<Option<String>> = uploads.iter().map(|u| Some(u.scoped.clone())).collect();
    self.check_profiles(ctx, &keys).await?;
    Ok(uploads)
  }

  async fn write_uploads(
    &self,
    ctx: &UserContext,
    uploads: Vec<Upload>,
  ) -> Result<Value, ApiError> {
    let mut written = self.index.writes();
    for upload in &uploads {
      written.add(&upload.scoped);
    }
    let keys: Vec<String> = uploads.iter().map(|u| u.scoped.clone()).collect();
    let any_profile = uploads.iter().any(|u| u.key.starts_with("profiles/"));
    let same_as: Vec<Option<usize>> = uploads.iter().map(|u| u.same_as).collect();
    let outcomes: Vec<(String, Result<Option<String>, WriteError>)> =
      futures_util::stream::iter(uploads)
        .map(|upload| async move {
          let key = upload.key.clone();
          let outcome = match upload.same_as {
            Some(_) => Ok(None),
            None => self.write_upload(upload).await,
          };
          (key, outcome)
        })
        .buffered(CONCURRENCY)
        .collect()
        .await;
    self.keep_deleted(keys.iter().map(String::as_str)).await?;
    if ctx.mode == Mode::Cloud && any_profile {
      self.report_profile_usage_async(ctx);
    }
    written.record().await;
    let mut failures = Failures::default();
    let mut items: Vec<Value> = outcomes
      .into_iter()
      .map(|(key, outcome)| match outcome {
        Ok(Some(etag)) => json!({ "key": key, "ok": true, "etag": etag }),
        Ok(None) => json!({ "key": key, "ok": true }),
        Err(WriteError::Changed) => {
          json!({ "key": key, "ok": false, "status": 412, "message": "Another device changed it first" })
        }
        Err(WriteError::Storage(e)) => {
          failures.add(&e);
          json!({ "key": key, "ok": false, "status": 500, "message": "Storage did not store this item" })
        }
      })
      .collect();
    for (at, first) in same_as.into_iter().enumerate() {
      if let Some(first) = first {
        items[at] = items[first].clone();
      }
    }
    failures.log("Batch not stored whole");
    Ok(json!({ "items": items }))
  }

  async fn write_upload(&self, upload: Upload) -> Result<Option<String>, WriteError> {
    let lock;
    let _held = match &upload.expected {
      Some(expected) => {
        lock = self.write_locks.lock_for(&upload.scoped);
        let held = lock.lock().await;
        let current = match self.store.head_object(&upload.scoped).await {
          Ok(head) => Some(head),
          Err(StoreError::NotFound) => None,
          Err(e) => return Err(WriteError::Storage(e)),
        };
        if !expected.is(current.as_ref()) {
          return Err(WriteError::Changed);
        }
        Some(held)
      }
      None => None,
    };
    self
      .store
      .put_object(
        &upload.scoped,
        upload.bytes,
        &upload.content_type,
        &upload.metadata,
      )
      .await
      .map_err(WriteError::Storage)
  }

  /// The scoped keys of a download, once every one of them may be read.
  async fn check_downloads(
    &self,
    ctx: &UserContext,
    body: &Body,
  ) -> Result<Vec<(String, String)>, ApiError> {
    let keys: Vec<(String, String)> = keys_of(body)?
      .into_iter()
      .map(|key| {
        let scoped = self.scope_str(ctx, &key);
        (key, scoped)
      })
      .collect();
    for (_, scoped) in &keys {
      self.validate_key_access(ctx, Some(scoped))?;
    }
    self
      .assert_reachable(ctx, keys.iter().map(|(_, scoped)| Some(scoped.as_str())))
      .await?;
    Ok(keys)
  }

  /// One item of a download. `room` is what the body may still hold.
  async fn read_download(
    &self,
    key: &str,
    scoped: &str,
    room: &AtomicUsize,
  ) -> Result<Download, StoreError> {
    let too_large = || Download::without_bytes(key, "tooLarge", json!(true));
    let object = match self.store.get_object(scoped).await {
      Ok(object) => object,
      Err(StoreError::NotFound) => {
        return Ok(Download::without_bytes(key, "missing", json!(true)));
      }
      Err(e) => return Err(e),
    };
    let size = object.head.content_length.unwrap_or(MAX_ITEM as u64);
    if size > MAX_ITEM as u64 {
      return Ok(too_large());
    }
    let size = size as usize;
    if room
      .try_update(Ordering::SeqCst, Ordering::SeqCst, |room| {
        room.checked_sub(size)
      })
      .is_err()
    {
      return Ok(too_large());
    }
    let memory = self.batch_memory.reserve(size).await.ok_or_else(|| {
      StoreError::Transport("no memory came free for a downloaded item".to_string())
    })?;
    let mut bytes = Vec::with_capacity(size);
    let mut chunks = object.body;
    while let Some(chunk) = chunks.next().await {
      bytes.extend_from_slice(&chunk?);
      if bytes.len() > size {
        break;
      }
    }
    if object.head.content_length.is_some() && bytes.len() != size {
      return Err(StoreError::Transport(format!(
        "the object has {} bytes, not {size}",
        bytes.len()
      )));
    }
    if bytes.len() > size {
      return Ok(too_large());
    }
    Ok(Download {
      header: json!({ "key": key, "size": bytes.len() }),
      bytes,
      _memory: Some(memory),
    })
  }

  /// A download's body: each item as it arrives, then the end.
  fn downloads(
    self: &Arc<Self>,
    keys: Vec<(String, String)>,
    zstd: bool,
    slot: Slot,
  ) -> std::io::Result<impl Stream<Item = Result<Bytes, BoxError>> + Send + 'static> {
    let headers: usize = keys
      .iter()
      .map(|(key, _)| json!(key).to_string().len() + ITEM_OVERHEAD)
      .sum();
    let room = Arc::new(AtomicUsize::new(
      MAX_BODY.saturating_sub(headers + ITEM_OVERHEAD),
    ));
    let sync = self.clone();
    let items = futures_util::stream::iter(keys)
      .map(move |(key, scoped)| {
        let (sync, room) = (sync.clone(), room.clone());
        async move {
          let outcome = sync.read_download(&key, &scoped, &room).await;
          Some((key, outcome))
        }
      })
      .buffer_unordered(CONCURRENCY)
      .chain(futures_util::stream::once(async { None }));
    let mut writer = Some(FrameWriter::new(zstd)?);
    let mut failures = Failures::default();
    Ok(items.map(move |item| {
      // Held until the body is sent.
      let _slot = &slot;
      let Some(mut frames) = writer.take() else {
        return Err(BoxError::from("the batch already ended"));
      };
      let Some((key, outcome)) = item else {
        failures.log("Batch not read whole");
        let mut last = frames
          .frame(&json!({ "end": true, "size": 0 }), &[])?
          .to_vec();
        last.extend_from_slice(&frames.finish()?);
        return Ok(Bytes::from(last));
      };
      let item = outcome.unwrap_or_else(|e| {
        failures.add(&e);
        Download::without_bytes(&key, "error", json!("Storage did not give this item"))
      });
      let sent = frames.frame(&item.header, &item.bytes)?;
      writer = Some(frames);
      Ok(sent)
    }))
  }
}

/// What went wrong with a batch's items, for one log line.
#[derive(Default)]
struct Failures {
  count: usize,
  first: Option<String>,
}

impl Failures {
  fn add(&mut self, error: &StoreError) {
    self.count += 1;
    self.first.get_or_insert_with(|| error.to_string());
  }

  fn log(&self, what: &str) {
    if let Some(first) = &self.first {
      log::error(
        CONTEXT,
        &format!("{what} failed={} err=\"{first}\"", self.count),
      );
    }
  }
}

/// Whether the frames are compressed; `Err` for a body that is not frames.
fn frames_encoding(parts: &Parts) -> Result<bool, ApiError> {
  let text = |name| {
    header_text(parts, name)
      .map(|v| v.trim().to_ascii_lowercase())
      .unwrap_or_default()
  };
  let media_type = text(header::CONTENT_TYPE);
  if media_type.split(';').next().map(str::trim_end) != Some(MEDIA_TYPE) {
    return Err(ApiError::with_message(
      415,
      &format!("the body must be {MEDIA_TYPE}"),
    ));
  }
  match text(header::CONTENT_ENCODING).as_str() {
    "" | "identity" => Ok(false),
    "zstd" => Ok(true),
    _ => Err(ApiError::with_message(
      415,
      "the content encoding must be zstd or none",
    )),
  }
}

/// `POST /v1/objects/upload-batch`.
pub async fn serve_upload(
  sync: &Arc<SyncService>,
  ctx: UserContext,
  parts: &Parts,
  mut body: Incoming,
) -> Response<ResBody> {
  let refused = async |body, error| {
    drain(body).await;
    error_response(error)
  };
  let zstd = match frames_encoding(parts) {
    Ok(zstd) => zstd,
    Err(e) => return refused(body, e).await,
  };
  if content_length(parts).is_some_and(|length| length > MAX_BODY as u64) {
    let error = ApiError::with_message(413, "the body is too large");
    return refused(body, error).await;
  }
  let Some(slot) = sync.slots.acquire(&ctx.prefix, SLOT_WAIT).await else {
    drain(body).await;
    return busy();
  };
  let (frames, memory) = match read_frames(&mut body, zstd, &sync.batch_memory).await {
    Ok(read) => read,
    Err(ReadError::Busy) => {
      drain(body).await;
      return busy();
    }
    Err(ReadError::Refused(e)) => return refused(body, e).await,
  };
  let uploads = match sync.check_uploads(&ctx, frames).await {
    Ok(uploads) => uploads,
    Err(e) => return error_response(e),
  };
  // Goes on when the client leaves: half a batch is no use to it.
  let sync = sync.clone();
  let stored = tokio::spawn(async move {
    let _held = (slot, memory);
    sync.write_uploads(&ctx, uploads).await
  });
  match stored.await {
    Ok(Ok(answer)) => json_response(200, &answer),
    Ok(Err(e)) => error_response(e),
    Err(e) => error_response(ApiError::Internal(e.to_string())),
  }
}

/// `POST /v1/objects/download-batch`.
pub async fn serve_download(
  sync: &Arc<SyncService>,
  ctx: &UserContext,
  body: &Body,
) -> Response<ResBody> {
  let keys = match sync.check_downloads(ctx, body).await {
    Ok(keys) => keys,
    Err(e) => return error_response(e),
  };
  let zstd = matches!(
    body.optional_field("zstd"),
    crate::jsval::Field::Value(Value::Bool(true))
  );
  let Some(slot) = sync.slots.acquire(&ctx.prefix, SLOT_WAIT).await else {
    return busy();
  };
  let items = match sync.downloads(keys, zstd, slot) {
    Ok(items) => items,
    Err(e) => return error_response(ApiError::Internal(e.to_string())),
  };
  let mut response = Response::builder().header(header::CONTENT_TYPE, MEDIA_TYPE);
  if zstd {
    response = response.header(ENCODING_HEADER, "zstd");
  }
  response
    .body(StreamBody::new(items.map(|chunk| chunk.map(BodyFrame::data))).boxed_unsync())
    .expect("static response parts are valid")
}

#[cfg(test)]
#[path = "batches_tests.rs"]
mod tests;
