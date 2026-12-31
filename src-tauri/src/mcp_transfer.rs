//! Bytes between an MCP agent's own shell and this app, through one-time URLs
//! the relay serves: the agent runs `curl` on the URL a tool answered, so the
//! bytes never pass through a tool call or its result.
//!
//! Out: a file, a download, a screenshot or a held secret is offered; when the
//! agent fetches the URL the relay asks for it and this app sends it.
//! In: the agent uploads to the URL; the relay asks this app to read it, and
//! it is kept under a reference other tools take (a file for `file_upload`, a
//! secret for `secret_to_page`).

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::Mutex;
use std::time::Duration;

use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use tokio::sync::oneshot;

/// How long the relay may take to answer an offer.
const OPEN_REPLY_TIMEOUT: Duration = Duration::from_secs(15);
const CONNECT_TIMEOUT: Duration = Duration::from_secs(20);
/// A leg that moves no byte for this long is abandoned.
const STALL_TIMEOUT: Duration = Duration::from_secs(60);
/// How long a file an agent sent stays here.
const RECEIVED_KEPT: Duration = Duration::from_secs(60 * 60);
const CHUNK_BYTES: usize = 64 * 1024;
const FILE_REF_PREFIX: &str = "file_";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TransferError {
  /// No relay connection, or no transfer policy from it.
  Unavailable,
  TooLarge,
  LimitReached,
  BadRequest,
  /// The relay did not answer the offer in time.
  Timeout,
  /// This holder has no such reference.
  NotFound,
  /// The reference names an upload that has not arrived yet.
  NotReceived,
  Io,
}

impl TransferError {
  pub fn code(self) -> &'static str {
    match self {
      Self::Unavailable => "TRANSFER_UNAVAILABLE",
      Self::TooLarge => "TRANSFER_TOO_LARGE",
      Self::LimitReached => "TRANSFER_LIMIT_REACHED",
      Self::BadRequest => "TRANSFER_BAD_REQUEST",
      Self::Timeout => "TRANSFER_TIMEOUT",
      Self::NotFound => "TRANSFER_NOT_FOUND",
      Self::NotReceived => "TRANSFER_NOT_RECEIVED",
      Self::Io => "TRANSFER_FAILED",
    }
  }

  fn from_relay(code: &str) -> Self {
    match code {
      "TRANSFER_TOO_LARGE" => Self::TooLarge,
      "TRANSFER_LIMIT_REACHED" => Self::LimitReached,
      "TRANSFER_BAD_REQUEST" => Self::BadRequest,
      _ => Self::Unavailable,
    }
  }
}

/// What an out transfer sends.
pub enum Outgoing {
  Bytes(Vec<u8>),
  /// A file on this computer; `delete_after` removes it once the agent has
  /// every byte.
  File {
    path: PathBuf,
    delete_after: bool,
  },
  /// A held secret, read when the agent fetches it.
  Secret {
    reference: String,
  },
}

/// What an in transfer becomes.
#[derive(Clone, Debug, PartialEq)]
pub enum Incoming {
  File { name: Option<String> },
  Secret,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Offer {
  pub url: String,
  pub expires_at_ms: u64,
  pub max_bytes: u64,
}

/// A file an agent uploaded, ready for another tool.
#[derive(Debug, Clone, PartialEq)]
pub struct ReceivedFile {
  pub path: PathBuf,
  pub name: Option<String>,
  pub bytes: u64,
  pub sha256: String,
}

enum Side {
  Out {
    outgoing: Outgoing,
    bytes: u64,
  },
  In {
    reference: String,
    kind: Incoming,
    max_bytes: u64,
  },
}

struct Open {
  holder: String,
  side: Side,
  /// The relay forgets an unused URL at this time without saying so.
  expires_at_ms: u64,
}

enum Arrival {
  Pending,
  File(ReceivedFile),
}

struct Received {
  holder: String,
  arrival: Arrival,
  /// When the file came. It is deleted `RECEIVED_KEPT` later.
  came_at_ms: Option<u64>,
}

#[derive(Default)]
struct State {
  /// Offered and not yet fetched, by transfer id.
  open: HashMap<String, Open>,
  /// Offers waiting for the relay's answer, by transfer id.
  answers: HashMap<String, oneshot::Sender<Value>>,
  /// In transfers of files, by the reference the agent was given.
  received: HashMap<String, Received>,
}

static STATE: Mutex<Option<State>> = Mutex::new(None);

fn with_state<T>(f: impl FnOnce(&mut State) -> T) -> T {
  let mut guard = STATE
    .lock()
    .unwrap_or_else(std::sync::PoisonError::into_inner);
  let state = guard.get_or_insert_with(State::default);
  drop_expired(state, now_ms());
  f(state)
}

fn now_ms() -> u64 {
  std::time::SystemTime::now()
    .duration_since(std::time::UNIX_EPOCH)
    .map_or(0, |elapsed| elapsed.as_millis() as u64)
}

/// Forgets offers past their expiry, uploads that never came, and files that
/// nobody needs any more.
fn drop_expired(state: &mut State, now: u64) {
  let expired: Vec<String> = state
    .open
    .iter()
    .filter(|(_, open)| open.expires_at_ms > 0 && open.expires_at_ms < now)
    .map(|(tid, _)| tid.clone())
    .collect();
  for tid in expired {
    if let Some(Open {
      side: Side::In { reference, .. },
      ..
    }) = state.open.remove(&tid)
    {
      if matches!(
        state.received.get(&reference).map(|r| &r.arrival),
        Some(Arrival::Pending)
      ) {
        state.received.remove(&reference);
      }
    }
  }
  state.received.retain(|_, received| {
    let old = received
      .came_at_ms
      .is_some_and(|came| came.saturating_add(RECEIVED_KEPT.as_millis() as u64) <= now);
    if old {
      delete_received(&received.arrival);
    }
    !old
  });
}

fn delete_received(arrival: &Arrival) {
  let Arrival::File(file) = arrival else {
    return;
  };
  let _ = std::fs::remove_file(&file.path);
  if let Some(dir) = file.path.parent() {
    let _ = std::fs::remove_dir(dir);
  }
}

fn hex(bytes: &[u8]) -> String {
  bytes.iter().map(|b| format!("{b:02x}")).collect()
}

pub fn sha256_hex(bytes: &[u8]) -> String {
  hex(&Sha256::digest(bytes))
}

fn received_root() -> PathBuf {
  crate::app_dirs::cache_dir().join("agent-transfers")
}

/// Removes what an earlier run received. Called once at startup.
pub fn sweep_received() {
  let root = received_root();
  match std::fs::remove_dir_all(&root) {
    Ok(()) | Err(_) => {}
  }
}

fn create_private_dir(dir: &std::path::Path) -> std::io::Result<()> {
  std::fs::create_dir_all(dir)?;
  #[cfg(unix)]
  {
    use std::os::unix::fs::PermissionsExt;
    std::fs::set_permissions(dir, std::fs::Permissions::from_mode(0o700))?;
  }
  Ok(())
}

/// Offers `outgoing` (`bytes` long) to the agent of `holder`.
pub async fn offer_out(
  holder: &str,
  outgoing: Outgoing,
  bytes: u64,
) -> Result<Offer, TransferError> {
  let policy = crate::mcp_policy::current()
    .transfer
    .ok_or(TransferError::Unavailable)?;
  if bytes > policy.max_bytes {
    return Err(TransferError::TooLarge);
  }
  let tid = uuid::Uuid::new_v4().to_string();
  let offer = open(&tid, holder, "out", Some(bytes)).await?;
  with_state(|state| {
    state.open.insert(
      tid.clone(),
      Open {
        holder: holder.to_string(),
        side: Side::Out { outgoing, bytes },
        expires_at_ms: offer.expires_at_ms,
      },
    );
  });
  log::debug!("Transfer offered tid={tid} direction=out bytes={bytes}");
  Ok(offer)
}

/// Offers an upload URL to the agent of `holder`; what arrives is kept under
/// `reference`.
pub async fn offer_in(holder: &str, kind: Incoming) -> Result<(Offer, String), TransferError> {
  crate::mcp_policy::current()
    .transfer
    .ok_or(TransferError::Unavailable)?;
  if kind == Incoming::Secret && crate::mcp_policy::current().secrets.is_none() {
    return Err(TransferError::Unavailable);
  }
  let tid = uuid::Uuid::new_v4().to_string();
  let offer = open(&tid, holder, "in", None).await?;
  let reference = match kind {
    Incoming::Secret => crate::mcp_secrets::reserve_ref(),
    Incoming::File { .. } => {
      let bytes: [u8; 8] = rand::random();
      format!("{FILE_REF_PREFIX}{}", hex(&bytes))
    }
  };
  with_state(|state| {
    if matches!(kind, Incoming::File { .. }) {
      state.received.insert(
        reference.clone(),
        Received {
          holder: holder.to_string(),
          arrival: Arrival::Pending,
          came_at_ms: None,
        },
      );
    }
    state.open.insert(
      tid.clone(),
      Open {
        holder: holder.to_string(),
        side: Side::In {
          reference: reference.clone(),
          kind,
          max_bytes: offer.max_bytes,
        },
        expires_at_ms: offer.expires_at_ms,
      },
    );
  });
  log::debug!("Transfer offered tid={tid} direction=in");
  Ok((offer, reference))
}

/// Asks the relay for a URL for transfer `tid`.
async fn open(
  tid: &str,
  holder: &str,
  direction: &str,
  bytes: Option<u64>,
) -> Result<Offer, TransferError> {
  let (sender, receiver) = oneshot::channel();
  with_state(|state| state.answers.insert(tid.to_string(), sender));
  let mut frame = json!({
    "t": "transferOpen",
    "tid": tid,
    "sessionId": holder,
    "direction": direction,
  });
  if let Some(bytes) = bytes {
    frame["bytes"] = json!(bytes);
  }
  if !send(&frame).await {
    with_state(|state| state.answers.remove(tid));
    return Err(TransferError::Unavailable);
  }
  let answer = match tokio::time::timeout(OPEN_REPLY_TIMEOUT, receiver).await {
    Ok(Ok(answer)) => answer,
    Ok(Err(_)) => return Err(TransferError::Unavailable),
    Err(_) => {
      with_state(|state| state.answers.remove(tid));
      return Err(TransferError::Timeout);
    }
  };
  read_answer(&answer)
}

fn read_answer(answer: &Value) -> Result<Offer, TransferError> {
  if let Some(code) = answer.get("error").and_then(Value::as_str) {
    return Err(TransferError::from_relay(code));
  }
  let url = answer
    .get("url")
    .and_then(Value::as_str)
    .filter(|url| url.starts_with("https://") || cfg!(test))
    .ok_or(TransferError::Unavailable)?;
  Ok(Offer {
    url: url.to_string(),
    expires_at_ms: answer
      .get("expiresAt")
      .and_then(Value::as_u64)
      .unwrap_or_default(),
    max_bytes: answer
      .get("maxBytes")
      .and_then(Value::as_u64)
      .unwrap_or_default(),
  })
}

#[cfg(not(test))]
async fn send(frame: &Value) -> bool {
  crate::mcp_remote::send_json(frame).await
}

#[cfg(test)]
static TEST_RELAY: Mutex<Option<tokio::sync::mpsc::UnboundedSender<Value>>> = Mutex::new(None);

#[cfg(test)]
async fn send(frame: &Value) -> bool {
  let relay = TEST_RELAY
    .lock()
    .unwrap_or_else(std::sync::PoisonError::into_inner)
    .clone();
  relay.is_some_and(|relay| relay.send(frame.clone()).is_ok())
}

/// A transfer frame from the relay.
pub(crate) fn on_frame(frame: Value) {
  let tid = frame
    .get("tid")
    .and_then(Value::as_str)
    .unwrap_or_default()
    .to_string();
  match frame.get("t").and_then(Value::as_str) {
    Some("transferOpened") => {
      if let Some(sender) = with_state(|state| state.answers.remove(&tid)) {
        let _ = sender.send(frame);
      }
    }
    Some("transferStart") => {
      let Some(open) = with_state(|state| state.open.remove(&tid)) else {
        log::debug!("Transfer start for an unknown transfer tid={tid}");
        return;
      };
      tokio::spawn(run_leg(tid, open));
    }
    _ => {}
  }
}

/// The relay connection ended: every offer and every waiting answer is void.
pub(crate) fn bridge_closed() {
  let pending = with_state(|state| {
    state.answers.clear();
    let ins: Vec<String> = state
      .open
      .drain()
      .filter_map(|(_, open)| match open.side {
        Side::In { reference, .. } => Some(reference),
        Side::Out { .. } => None,
      })
      .collect();
    for reference in &ins {
      if matches!(
        state.received.get(reference).map(|r| &r.arrival),
        Some(Arrival::Pending)
      ) {
        state.received.remove(reference);
      }
    }
    ins
  });
  if !pending.is_empty() {
    log::debug!(
      "Transfers dropped with the relay connection count={}",
      pending.len()
    );
  }
}

pub fn session_ended(session: &str) {
  let (cancelled, files) = with_state(|state| {
    let cancelled: Vec<String> = state
      .open
      .iter()
      .filter(|(_, open)| open.holder == session)
      .map(|(tid, _)| tid.clone())
      .collect();
    for tid in &cancelled {
      state.open.remove(tid);
    }
    let references: Vec<String> = state
      .received
      .iter()
      .filter(|(_, received)| received.holder == session)
      .map(|(reference, _)| reference.clone())
      .collect();
    let files: Vec<PathBuf> = references
      .iter()
      .filter_map(|reference| match state.received.remove(reference) {
        Some(Received {
          arrival: Arrival::File(file),
          ..
        }) => Some(file.path),
        _ => None,
      })
      .collect();
    (cancelled, files)
  });
  for path in files {
    let _ = std::fs::remove_file(&path);
    if let Some(dir) = path.parent() {
      let _ = std::fs::remove_dir(dir);
    }
  }
  if !cancelled.is_empty() {
    tokio::spawn(async move {
      for tid in cancelled {
        send(&json!({ "t": "transferCancel", "tid": tid })).await;
      }
    });
  }
}

/// The file that an agent of `holder` uploaded under `reference`.
pub fn received_file(holder: &str, reference: &str) -> Result<ReceivedFile, TransferError> {
  with_state(|state| match state.received.get(reference) {
    Some(received) if received.holder == holder => match &received.arrival {
      Arrival::File(file) => Ok(file.clone()),
      Arrival::Pending => Err(TransferError::NotReceived),
    },
    _ => Err(TransferError::NotFound),
  })
}

fn leg_client() -> Result<reqwest::Client, TransferError> {
  reqwest::Client::builder()
    .connect_timeout(CONNECT_TIMEOUT)
    .read_timeout(STALL_TIMEOUT)
    .build()
    .map_err(|_| TransferError::Io)
}

fn leg_url(tid: &str) -> String {
  format!("{}/api/mcp-bridge/transfers/{tid}", relay_base())
}

#[cfg(not(test))]
fn relay_base() -> String {
  crate::cloud_auth::CLOUD_API_URL.to_string()
}

#[cfg(test)]
static RELAY_BASE: Mutex<Option<String>> = Mutex::new(None);

#[cfg(test)]
fn relay_base() -> String {
  RELAY_BASE
    .lock()
    .unwrap_or_else(std::sync::PoisonError::into_inner)
    .clone()
    .unwrap_or_else(|| crate::cloud_auth::CLOUD_API_URL.to_string())
}

#[cfg(test)]
pub fn set_relay_base_for_test(base: Option<String>) {
  *RELAY_BASE
    .lock()
    .unwrap_or_else(std::sync::PoisonError::into_inner) = base;
}

fn bearer() -> Result<String, TransferError> {
  #[cfg(test)]
  if RELAY_BASE
    .lock()
    .unwrap_or_else(std::sync::PoisonError::into_inner)
    .is_some()
  {
    return Ok("test-bearer".to_string());
  }
  crate::remote_session::access_token_for_cdp().map_err(|_| TransferError::Unavailable)
}

async fn run_leg(tid: String, open: Open) {
  let started = std::time::Instant::now();
  let (direction, outcome) = match open.side {
    Side::Out { outgoing, bytes } => ("out", push(&tid, &open.holder, outgoing, bytes).await),
    Side::In {
      reference,
      kind,
      max_bytes,
    } => (
      "in",
      pull(&tid, &open.holder, &reference, kind, max_bytes).await,
    ),
  };
  match outcome {
    Ok(bytes) => log::info!(
      "Transfer done tid={tid} direction={direction} bytes={bytes} elapsed_ms={}",
      started.elapsed().as_millis()
    ),
    Err(e) => log::warn!(
      "Transfer failed tid={tid} direction={direction} code={} elapsed_ms={}",
      e.code(),
      started.elapsed().as_millis()
    ),
  }
}

/// Sends an out transfer's bytes up the relay.
async fn push(
  tid: &str,
  holder: &str,
  outgoing: Outgoing,
  bytes: u64,
) -> Result<u64, TransferError> {
  let (body, delete_after) = match outgoing {
    Outgoing::Bytes(data) => (reqwest::Body::from(data), None),
    Outgoing::Secret { reference } => {
      let data = crate::mcp_secrets::with_value(holder, &reference, <[u8]>::to_vec)
        .map_err(|_| TransferError::NotFound)?;
      (reqwest::Body::from(data), None)
    }
    Outgoing::File { path, delete_after } => {
      let file = tokio::fs::File::open(&path)
        .await
        .map_err(|_| TransferError::Io)?;
      (
        reqwest::Body::wrap_stream(file_chunks(file)),
        delete_after.then_some(path),
      )
    }
  };
  let response = leg_client()?
    .put(leg_url(tid))
    .bearer_auth(bearer()?)
    .header("x-donut-instance", crate::mcp_remote::instance_id())
    .header(reqwest::header::CONTENT_LENGTH, bytes)
    .body(body)
    .send()
    .await
    .map_err(|_| TransferError::Io)?;
  if !response.status().is_success() {
    return Err(TransferError::Io);
  }
  if let Some(path) = delete_after {
    if let Err(e) = std::fs::remove_file(&path) {
      log::warn!("Transferred file not deleted tid={tid} err=\"{e}\"");
    }
  }
  Ok(bytes)
}

fn file_chunks(
  file: tokio::fs::File,
) -> impl futures_util::Stream<Item = Result<Vec<u8>, std::io::Error>> {
  futures_util::stream::unfold(Some(file), |file| async move {
    use tokio::io::AsyncReadExt;
    let mut file = file?;
    let mut buffer = vec![0u8; CHUNK_BYTES];
    match file.read(&mut buffer).await {
      Ok(0) => None,
      Ok(read) => {
        buffer.truncate(read);
        Some((Ok(buffer), Some(file)))
      }
      Err(e) => Some((Err(e), None)),
    }
  })
}

/// Reads an in transfer's bytes down the relay and keeps them.
async fn pull(
  tid: &str,
  holder: &str,
  reference: &str,
  kind: Incoming,
  max_bytes: u64,
) -> Result<u64, TransferError> {
  use futures_util::StreamExt;
  let outcome = async {
    let response = leg_client()?
      .get(leg_url(tid))
      .bearer_auth(bearer()?)
      .header("x-donut-instance", crate::mcp_remote::instance_id())
      .send()
      .await
      .map_err(|_| TransferError::Io)?;
    if !response.status().is_success() {
      return Err(TransferError::Io);
    }
    let cap = match kind {
      Incoming::Secret => crate::mcp_policy::current()
        .secrets
        .map(|policy| policy.max_bytes as u64)
        .ok_or(TransferError::Unavailable)?
        .min(max_bytes.max(1)),
      Incoming::File { .. } => max_bytes,
    };
    let mut hasher = Sha256::new();
    let mut total: u64 = 0;
    let mut memory: Vec<u8> = Vec::new();
    let mut file = None;
    let mut path = None;
    if let Incoming::File { .. } = kind {
      let dir = received_root().join(reference);
      create_private_dir(&dir).map_err(|_| TransferError::Io)?;
      let target = dir.join("data");
      file = Some(std::fs::File::create(&target).map_err(|_| TransferError::Io)?);
      path = Some(target);
    }
    let mut stream = response.bytes_stream();
    while let Some(chunk) = stream.next().await {
      let chunk = chunk.map_err(|_| TransferError::Io)?;
      total += chunk.len() as u64;
      if cap > 0 && total > cap {
        return Err(TransferError::TooLarge);
      }
      hasher.update(&chunk);
      match file.as_mut() {
        Some(file) => {
          use std::io::Write;
          file.write_all(&chunk).map_err(|_| TransferError::Io)?;
        }
        None => memory.extend_from_slice(&chunk),
      }
    }
    let sha256 = hex(&hasher.finalize());
    match kind {
      Incoming::Secret => {
        crate::mcp_secrets::store_as(holder, reference, std::mem::take(&mut memory))
          .map_err(|_| TransferError::TooLarge)?;
      }
      Incoming::File { name } => {
        if let Some(file) = file.take() {
          file.sync_all().map_err(|_| TransferError::Io)?;
        }
        let path = path.clone().ok_or(TransferError::Io)?;
        with_state(|state| {
          if let Some(received) = state.received.get_mut(reference) {
            received.came_at_ms = Some(now_ms());
            received.arrival = Arrival::File(ReceivedFile {
              path,
              name,
              bytes: total,
              sha256,
            });
          }
        });
        tokio::spawn(async {
          tokio::time::sleep(RECEIVED_KEPT).await;
          with_state(|_| ());
        });
      }
    }
    memory.fill(0);
    Ok(total)
  }
  .await;
  if outcome.is_err() {
    with_state(|state| {
      if matches!(
        state.received.get(reference).map(|r| &r.arrival),
        Some(Arrival::Pending)
      ) {
        state.received.remove(reference);
      }
    });
    let _ = std::fs::remove_dir_all(received_root().join(reference));
  }
  outcome
}

#[cfg(test)]
mod tests {
  use super::*;
  use wiremock::matchers::{body_bytes, header, method, path_regex};
  use wiremock::{Mock, MockServer, ResponseTemplate};

  /// A relay that answers every offer with a URL, and records the offers.
  fn fake_relay() -> tokio::sync::mpsc::UnboundedReceiver<Value> {
    let (to_relay, mut relay) = tokio::sync::mpsc::unbounded_channel::<Value>();
    let (seen, offers) = tokio::sync::mpsc::unbounded_channel::<Value>();
    *TEST_RELAY.lock().unwrap() = Some(to_relay);
    tokio::spawn(async move {
      while let Some(frame) = relay.recv().await {
        if frame["t"] == "transferOpen" {
          on_frame(json!({
            "t": "transferOpened",
            "tid": frame["tid"],
            "url": format!("https://relay.test/api/mcp-transfer/{}", frame["tid"].as_str().unwrap()),
            "expiresAt": now_ms() + 60_000,
            "maxBytes": 1_000u64,
          }));
        }
        let _ = seen.send(frame);
      }
    });
    offers
  }

  fn policy() {
    crate::mcp_policy::set_for_test(Some(crate::mcp_policy::BridgePolicy {
      transfer: Some(crate::mcp_policy::TransferPolicy {
        ttl_seconds: 60,
        max_bytes: 1_000,
        max_open: 4,
      }),
      secrets: Some(crate::mcp_policy::SecretPolicy {
        ttl_seconds: 60,
        max_per_session: 4,
        max_bytes: 64,
      }),
      ..Default::default()
    }));
  }

  async fn wait_for(mut ready: impl FnMut() -> bool) {
    for _ in 0..200 {
      if ready() {
        return;
      }
      tokio::time::sleep(std::time::Duration::from_millis(10)).await;
    }
    panic!("timed out");
  }

  #[tokio::test]
  async fn bytes_go_out_and_come_in_through_the_relay_legs() {
    policy();
    let server = MockServer::start().await;
    set_relay_base_for_test(Some(server.uri()));
    let mut offers = fake_relay();
    let session = uuid::Uuid::new_v4().to_string();

    Mock::given(method("PUT"))
      .and(path_regex("^/api/mcp-bridge/transfers/.+$"))
      .and(header("content-length", "5"))
      .and(body_bytes(b"hello".to_vec()))
      .respond_with(ResponseTemplate::new(204))
      .expect(1)
      .mount(&server)
      .await;
    let offer = offer_out(&session, Outgoing::Bytes(b"hello".to_vec()), 5)
      .await
      .unwrap();
    assert!(offer
      .url
      .starts_with("https://relay.test/api/mcp-transfer/"));
    let opened = offers.recv().await.unwrap();
    assert_eq!(opened["direction"], "out");
    assert_eq!(opened["bytes"], 5);
    assert_eq!(opened["sessionId"], session.as_str());
    on_frame(json!({ "t": "transferStart", "tid": opened["tid"] }));

    Mock::given(method("GET"))
      .and(path_regex("^/api/mcp-bridge/transfers/.+$"))
      .respond_with(ResponseTemplate::new(200).set_body_bytes(b"upload".to_vec()))
      .mount(&server)
      .await;
    let (_, reference) = offer_in(
      &session,
      Incoming::File {
        name: Some("a.txt".into()),
      },
    )
    .await
    .unwrap();
    assert_eq!(
      received_file(&session, &reference),
      Err(TransferError::NotReceived)
    );
    let opened = offers.recv().await.unwrap();
    on_frame(json!({ "t": "transferStart", "tid": opened["tid"] }));
    wait_for(|| received_file(&session, &reference).is_ok()).await;
    let file = received_file(&session, &reference).unwrap();
    assert_eq!(std::fs::read(&file.path).unwrap(), b"upload");
    assert_eq!(file.bytes, 6);
    assert_eq!(file.sha256, sha256_hex(b"upload"));
    assert_eq!(file.name.as_deref(), Some("a.txt"));

    let (_, secret) = offer_in(&session, Incoming::Secret).await.unwrap();
    let opened = offers.recv().await.unwrap();
    on_frame(json!({ "t": "transferStart", "tid": opened["tid"] }));
    wait_for(|| crate::mcp_secrets::length(&session, &secret).is_ok()).await;
    assert_eq!(crate::mcp_secrets::length(&session, &secret), Ok(6));

    session_ended(&session);
    crate::mcp_secrets::session_ended(&session);
    assert!(!file.path.exists());
    server.verify().await;
    set_relay_base_for_test(None);
  }

  #[test]
  fn an_offer_answer_is_read_or_refused() {
    assert_eq!(
      read_answer(&json!({
        "t": "transferOpened",
        "tid": "x",
        "url": "https://api.example.test/api/mcp-transfer/abc",
        "expiresAt": 1_700_000_000_000u64,
        "maxBytes": 10u64
      })),
      Ok(Offer {
        url: "https://api.example.test/api/mcp-transfer/abc".to_string(),
        expires_at_ms: 1_700_000_000_000,
        max_bytes: 10
      })
    );
    assert_eq!(
      read_answer(&json!({ "tid": "x", "error": "TRANSFER_TOO_LARGE" })),
      Err(TransferError::TooLarge)
    );
    assert_eq!(
      read_answer(&json!({ "tid": "x", "error": "SOMETHING_NEW" })),
      Err(TransferError::Unavailable)
    );
    assert_eq!(read_answer(&json!({})), Err(TransferError::Unavailable));
  }

  #[test]
  fn an_expired_offer_and_its_upload_are_forgotten() {
    let mut state = State::default();
    state.received.insert(
      "file_ab".to_string(),
      Received {
        holder: "s".to_string(),
        arrival: Arrival::Pending,
        came_at_ms: None,
      },
    );
    state.open.insert(
      "t".to_string(),
      Open {
        holder: "s".to_string(),
        side: Side::In {
          reference: "file_ab".to_string(),
          kind: Incoming::File { name: None },
          max_bytes: 1,
        },
        expires_at_ms: 100,
      },
    );
    drop_expired(&mut state, 99);
    assert!(state.open.contains_key("t"));
    drop_expired(&mut state, 101);
    assert!(state.open.is_empty());
    assert!(state.received.is_empty());
  }

  #[test]
  fn a_received_file_goes_an_hour_after_it_came() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("file_kept").join("data");
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(&path, b"abc").unwrap();
    let mut state = State::default();
    state.received.insert(
      "file_kept".to_string(),
      Received {
        holder: "a".to_string(),
        arrival: Arrival::File(ReceivedFile {
          path: path.clone(),
          name: None,
          bytes: 3,
          sha256: String::new(),
        }),
        came_at_ms: Some(1_000),
      },
    );
    let hour = RECEIVED_KEPT.as_millis() as u64;
    drop_expired(&mut state, hour);
    assert!(state.received.contains_key("file_kept") && path.exists());
    drop_expired(&mut state, hour + 1_000);
    assert!(state.received.is_empty() && !path.exists());
  }

  #[test]
  fn a_received_file_is_its_holders_only() {
    let reference = "file_00112233aabbccdd";
    with_state(|state| {
      state.received.insert(
        reference.to_string(),
        Received {
          holder: "a".to_string(),
          arrival: Arrival::Pending,
          came_at_ms: None,
        },
      );
    });
    assert_eq!(
      received_file("a", reference),
      Err(TransferError::NotReceived)
    );
    assert_eq!(received_file("b", reference), Err(TransferError::NotFound));
    session_ended("a");
    assert_eq!(received_file("a", reference), Err(TransferError::NotFound));
  }
}
