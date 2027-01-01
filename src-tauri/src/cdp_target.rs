//! Where a profile's browser actually is, and how to talk to it.
//!
//! Until this module existed, every automation tool answered "where is this
//! browser?" by reading a LOCAL debugging port out of the LOCAL profile
//! directory. A profile launched on a remote host has no local port and no
//! local process, so a customer who paid for remote execution could start a
//! session and then do nothing with it — the one thing the feature exists for.
//!
//! There is exactly one resolver here, [`resolve`], and one connection type,
//! [`CdpConnection`]. Tools ask for a target and get either a page socket on
//! this machine or a relayed socket to a remote browser; nothing above this
//! module branches on which. That is deliberate: a parallel set of remote-only
//! tools would drift from the local ones within a release.
//!
//! The remote arm reaches the cloud API with the USER's own access token, and
//! never holds any credential or hostname belonging to the machine the browser
//! runs on. That boundary is why this is a relay and not a direct connection.

use crate::log_redaction::ShortId;
use crate::profile::types::BrowserProfile;
use serde_json::Value;
use std::time::Duration;
use tokio::net::TcpStream;
use tokio_tungstenite::tungstenite::client::IntoClientRequest;
use tokio_tungstenite::tungstenite::handshake::client::Request as WsRequest;
use tokio_tungstenite::tungstenite::protocol::WebSocketConfig;
use tokio_tungstenite::tungstenite::Message;
use tokio_tungstenite::{MaybeTlsStream, WebSocketStream};

/// How long the WebSocket handshake may take.
///
/// A remote attach crosses several networks before it reaches the browser, so
/// this is far longer than a loopback connect needs. Waiting longer than the
/// server does can only report a timeout the server already reported.
const CONNECT_TIMEOUT: Duration = Duration::from_secs(20);

/// How long one CDP command may wait for its reply.
///
/// Without a cap, a browser that never answers holds the caller until the
/// socket dies — a bounded wait remotely, indefinitely on loopback. An
/// automation client that hangs is worse than one that fails.
const COMMAND_TIMEOUT: Duration = Duration::from_secs(60);

/// Attempts at establishing a connection before giving up.
const CONNECT_ATTEMPTS: u32 = 3;

/// Delay before the second connect attempt; doubles for the third.
const CONNECT_RETRY_BASE: Duration = Duration::from_millis(400);

/// Ceiling on a relayed CDP message.
///
/// Matches the frame cap the remote endpoint enforces. Lower, and a screenshot
/// the server was willing to carry is dropped on arrival; higher buys nothing,
/// because the frame never crosses the network in the first place.
const REMOTE_MAX_MESSAGE_BYTES: usize = 16 * 1024 * 1024;

/// Command ids for the two messages the remote arm sends before any tool does.
///
/// Held far above anything a caller uses, so a late reply to the attach
/// handshake can never be mistaken for a tool's answer: both travel on one
/// socket, the handshake on the BROWSER session and every tool on the page
/// session.
const HANDSHAKE_GET_TARGETS_ID: u64 = 9_000_001;
const HANDSHAKE_ATTACH_ID: u64 = 9_000_002;

/// Where a profile's browser is, and what is needed to reach it.
#[derive(Debug, Clone)]
pub enum CdpTarget {
  /// A browser on this machine. The URL is a PAGE-level socket, so commands
  /// carry no CDP session id.
  Local { ws_url: String },
  /// A browser running remotely, reached through the cloud API. The remote
  /// endpoint exposes a BROWSER-level socket, so the connection attaches to a
  /// page and stamps every subsequent message with the resulting session id.
  Remote {
    ws_url: String,
    bearer: String,
    session_id: String,
  },
}

impl CdpTarget {
  /// True when this browser is on a remote host rather than this machine.
  pub fn is_remote(&self) -> bool {
    matches!(self, Self::Remote { .. })
  }

  /// A short label for logs and errors. Never carries the credential.
  pub fn describe(&self) -> String {
    match self {
      Self::Local { .. } => "local browser".to_string(),
      Self::Remote { session_id, .. } => format!("remote session {}", ShortId(session_id)),
    }
  }
}

/// Why a target could not be reached, or a command could not be run.
///
/// The variants exist so a caller can tell "come back when it is up" from "that
/// credential is no good" from "the socket broke". Collapsing them into one
/// string is how a session that is merely still provisioning gets reported as a
/// broken one.
#[derive(Debug)]
pub enum CdpError {
  /// Nothing is listening, or the browser could not be reached.
  Unreachable(String),
  /// The credential was refused.
  Unauthorized(String),
  /// The session exists but is not in a state that can be driven.
  NotDrivable(String),
  /// The socket broke, or a reply never arrived.
  Transport(String),
  /// The browser answered with a CDP `error` object.
  Protocol(String),
  /// A native dialog is open on the page. The page runs nothing else until it
  /// is answered, so the command was not sent, or its reply cannot come.
  DialogOpen(crate::page_dialog::OpenDialog),
}

impl std::fmt::Display for CdpError {
  fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
    match self {
      Self::Unreachable(m) => write!(f, "browser unreachable: {m}"),
      Self::Unauthorized(m) => write!(f, "not authorised to drive this browser: {m}"),
      Self::NotDrivable(m) => write!(f, "browser is not drivable yet: {m}"),
      Self::Transport(m) => write!(f, "CDP transport failed: {m}"),
      Self::Protocol(m) => write!(f, "CDP error: {m}"),
      Self::DialogOpen(dialog) => f.write_str(&dialog.refusal()),
    }
  }
}

impl CdpError {
  /// Whether a fresh connection attempt could plausibly succeed.
  ///
  /// A refused credential and a session that is still provisioning are answers,
  /// not failures. Retrying either spends the caller's time and counts against
  /// the session's attachment budget — so the retry can make the next honest
  /// attempt fail too.
  fn is_retryable(&self) -> bool {
    matches!(self, Self::Unreachable(_) | Self::Transport(_))
  }

  /// Whether the browser does not know the command (JSON-RPC -32601), as a
  /// build older than the command answers.
  pub fn is_unknown_method(&self) -> bool {
    let Self::Protocol(error) = self else {
      return false;
    };
    serde_json::from_str::<Value>(error)
      .ok()
      .and_then(|error| error.get("code").and_then(Value::as_i64))
      == Some(-32601)
  }
}

/// Why a profile could not be resolved to a browser at all.
#[derive(Debug)]
pub enum ResolveError {
  /// The profile is not one this app can drive.
  Unsupported(String),
  /// Neither a local process nor a live remote session.
  NotRunning(String),
  /// A remote session exists but its endpoint could not be read.
  Endpoint(String),
  /// The tab the call is bound to is closed.
  TabGone(String),
}

impl std::fmt::Display for ResolveError {
  fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
    match self {
      Self::Unsupported(m) | Self::NotRunning(m) | Self::Endpoint(m) => write!(f, "{m}"),
      Self::TabGone(tab) => write!(f, "{}", crate::mcp_tab_scope::gone_error(tab)),
    }
  }
}

/// Whether the caller is willing to wait for a browser that is still coming up.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Patience {
  /// One attempt, used to decide local-vs-remote without stalling.
  Immediate,
  /// The full retry budget, used once the answer is known to be local.
  WaitForLaunch,
}

impl Patience {
  fn attempts(self, waiting: u32) -> u32 {
    match self {
      Self::Immediate => 1,
      Self::WaitForLaunch => waiting,
    }
  }
}

/// Find the browser for `profile`, wherever it is running.
///
/// Local wins when both look possible: the profile lock makes a genuine overlap
/// impossible, and a browser on this machine is free to drive while a relayed
/// one crosses two networks.
///
/// The local check is deliberately split in two. One cheap probe decides the
/// arm, so a profile running remotely is not held behind twenty-five seconds of
/// local retries; only once remote has been ruled out does the local probe
/// spend its full budget waiting for a browser that is still starting. The same
/// split covers a stale `process_id` left by a crash — nothing answers on the
/// recorded port, so the remote session is found instead of a dead one.
pub async fn resolve(profile: &BrowserProfile) -> Result<CdpTarget, ResolveError> {
  if profile.browser != "wayfern" {
    return Err(ResolveError::Unsupported(format!(
      "Profile '{}' runs {}, which cannot be driven over CDP",
      profile.name, profile.browser
    )));
  }

  let has_local_process = profile.process_id.is_some();

  if has_local_process {
    if let Some(ws_url) = local_page_ws_url(profile, Patience::Immediate).await? {
      return Ok(CdpTarget::Local { ws_url });
    }
  }

  if let Some(target) = remote_target(profile).await? {
    bind_remote_tab(&profile.id.to_string(), &target).await?;
    return Ok(target);
  }

  if has_local_process {
    return match local_page_ws_url(profile, Patience::WaitForLaunch).await? {
      Some(ws_url) => Ok(CdpTarget::Local { ws_url }),
      None => Err(ResolveError::NotRunning(format!(
        "No CDP connection available for profile '{}'. Make sure the browser is running.",
        profile.name
      ))),
    };
  }

  Err(ResolveError::NotRunning(format!(
    "Profile '{}' is not running",
    profile.name
  )))
}

/// Points the cloud session's tools at the tab the running call is bound to.
async fn bind_remote_tab(profile_id: &str, target: &CdpTarget) -> Result<(), ResolveError> {
  use crate::mcp_tab_scope::{note_used, wanted, Wanted};
  match wanted(profile_id) {
    Wanted::Tab(tab) => {
      if crate::page_dialog::remote_page(target).as_deref() != Some(tab.as_str()) {
        crate::page_dialog::pin_remote_page(target, &tab)
          .await
          .map_err(|_| ResolveError::TabGone(tab.clone()))?;
      }
      note_used(profile_id, &tab);
    }
    Wanted::Any => {
      if let Some(tab) = crate::page_dialog::remote_page(target) {
        note_used(profile_id, &tab);
      }
    }
  }
  Ok(())
}

/// The relay to the live cloud session that holds `profile`, if one does.
pub async fn remote_target(profile: &BrowserProfile) -> Result<Option<CdpTarget>, ResolveError> {
  let Some(session) =
    crate::remote_session::live_session_for_profile(&profile.id.to_string()).await
  else {
    return Ok(None);
  };
  let endpoint = crate::remote_session::cdp_endpoint(&session.session_id)
    .await
    .map_err(|e| ResolveError::Endpoint(e.to_string()))?;
  let bearer = crate::remote_session::access_token_for_cdp().map_err(ResolveError::Endpoint)?;
  log::debug!(
    "Driving profile through remote session profile={} session={}",
    profile.id,
    ShortId(&session.session_id)
  );
  Ok(Some(CdpTarget::Remote {
    ws_url: endpoint.ws_url,
    bearer,
    session_id: session.session_id,
  }))
}

/// The debugging port a locally launched browser registered for this profile.
async fn local_cdp_port(profile: &BrowserProfile, patience: Patience) -> Option<u16> {
  // Port info is written once the process is up, so a tool called straight
  // after a launch has to wait for it.
  for attempt in 0..patience.attempts(10) {
    if attempt > 0 {
      tokio::time::sleep(Duration::from_secs(1)).await;
    }
    if let Some(port) = crate::wayfern_manager::WayfernManager::instance()
      .cdp_port_for_profile(profile)
      .await
    {
      return Some(port);
    }
  }
  None
}

/// A BROWSER-level socket on a locally running browser, for a client that
/// attaches to every tab itself. `None` when the profile's browser is not
/// running on this machine.
pub async fn connect_local_browser(profile: &BrowserProfile) -> Option<CdpConnection> {
  profile.process_id?;
  let port = local_cdp_port(profile, Patience::Immediate).await?;
  let version: Value = reqwest::Client::new()
    .get(format!("http://127.0.0.1:{port}/json/version"))
    .timeout(Duration::from_secs(3))
    .send()
    .await
    .ok()?
    .json()
    .await
    .ok()?;
  let request = version
    .get("webSocketDebuggerUrl")
    .and_then(Value::as_str)?
    .into_client_request()
    .ok()?;
  dial(request, None).await.ok().map(CdpConnection::new)
}

/// A page-level socket on a locally running browser.
///
/// Returns `None` rather than an error: a miss is how the resolver decides the
/// browser is not local, and a port whose process has since died answers
/// nothing, which is exactly the signal that decision needs.
async fn local_page_ws_url(
  profile: &BrowserProfile,
  patience: Patience,
) -> Result<Option<String>, ResolveError> {
  let Some(port) = local_cdp_port(profile, patience).await else {
    return Ok(None);
  };
  let listing = format!("http://127.0.0.1:{port}/json");
  let client = reqwest::Client::new();

  let mut last_err = String::new();
  for attempt in 0..patience.attempts(15) {
    if attempt > 0 {
      tokio::time::sleep(Duration::from_secs(1)).await;
    }
    match client
      .get(&listing)
      .timeout(Duration::from_secs(3))
      .send()
      .await
    {
      Ok(response) => match response.json::<Vec<Value>>().await {
        Ok(targets) => {
          if let Some(ws_url) = choose_local_page(&profile.id.to_string(), &targets)? {
            return Ok(Some(ws_url));
          }
          last_err = "no page target found in browser".to_string();
        }
        Err(e) => last_err = format!("failed to parse CDP targets: {e}"),
      },
      Err(e) => last_err = format!("failed to reach the browser's CDP endpoint: {e}"),
    }
  }

  if patience == Patience::WaitForLaunch {
    log::warn!("Local CDP discovery gave up cdp_port={port} err=\"{last_err}\"");
  }
  Ok(None)
}

/// The page socket the running call acts on: the tab it is bound to, or else
/// the tab an agent picked, then any drivable page.
fn choose_local_page(profile_id: &str, targets: &[Value]) -> Result<Option<String>, ResolveError> {
  use crate::mcp_tab_scope::{note_used, wanted, Wanted};
  let socket_of = |target: &Value| {
    target
      .get("webSocketDebuggerUrl")
      .and_then(Value::as_str)
      .map(str::to_string)
  };
  let id_of = |target: &Value| target.get("id").and_then(Value::as_str).map(str::to_string);
  match wanted(profile_id) {
    Wanted::Tab(tab) => {
      let found = targets.iter().find(|target| {
        target.get("type").and_then(Value::as_str) == Some("page")
          && id_of(target).as_deref() == Some(tab.as_str())
      });
      match found.and_then(socket_of) {
        Some(socket) => {
          note_used(profile_id, &tab);
          Ok(Some(socket))
        }
        None => Err(ResolveError::TabGone(tab)),
      }
    }
    Wanted::Any => {
      let picked = crate::browser_tabs::selected_target(profile_id, targets)
        .or_else(|| pick_local_page(targets));
      Ok(picked.and_then(|target| {
        if let Some(id) = id_of(target) {
          note_used(profile_id, &id);
        }
        socket_of(target)
      }))
    }
  }
}

/// Pick a drivable page from what `/json` lists on a local browser.
///
/// DRIVABLE, not merely first. This used to take the first `type == "page"` and
/// then reach for its socket, so a first entry without a
/// `webSocketDebuggerUrl`, a page another client is already attached to, which
/// Chromium omits the field for, made the whole call answer None and every
/// browser tool fail, while a perfectly drivable second tab sat right behind it.
/// The user sees "no page target found in browser" on a browser plainly showing
/// pages.
///
/// `devtools://` is excluded for the same reason [`pick_remote_page_target`]
/// excludes it: attaching there drives the inspector rather than the site, which
/// reports success and moves nothing. The two functions answer the same question
/// off different payload shapes, so they must not disagree about what counts.
#[cfg(test)]
fn pick_local_page_socket(targets: &[Value]) -> Option<String> {
  pick_local_page(targets)
    .and_then(|t| t.get("webSocketDebuggerUrl").and_then(Value::as_str))
    .map(str::to_string)
}

fn pick_local_page(targets: &[Value]) -> Option<&Value> {
  targets
    .iter()
    .filter(|t| t.get("type").and_then(Value::as_str) == Some("page"))
    .filter(|t| {
      !t.get("url")
        .and_then(Value::as_str)
        .unwrap_or_default()
        .starts_with("devtools://")
    })
    .find(|t| {
      t.get("webSocketDebuggerUrl")
        .and_then(Value::as_str)
        .is_some()
    })
}

/// Pick a drivable page from a `Target.getTargets` reply.
///
/// DevTools' own frontend is a page target too, and attaching to it drives the
/// inspector instead of the site — a failure that reports success and moves
/// nothing.
pub fn pick_remote_page_target(result: &Value) -> Option<String> {
  result
    .get("targetInfos")
    .and_then(Value::as_array)?
    .iter()
    .find(|info| {
      let is_page = info.get("type").and_then(Value::as_str) == Some("page");
      let url = info.get("url").and_then(Value::as_str).unwrap_or_default();
      is_page && !url.starts_with("devtools://")
    })
    .and_then(|info| info.get("targetId"))
    .and_then(Value::as_str)
    .map(str::to_string)
}

/// One outgoing CDP message, addressed to a page when a session id is in play.
///
/// Flattened sessions keep `method` at the top level on the way back, so event
/// matching is identical on both arms and no caller has to know which it is on.
pub fn cdp_frame(session: Option<&str>, id: u64, method: &str, params: Value) -> Value {
  let mut message = serde_json::json!({ "id": id, "method": method, "params": params });
  if let Some(session) = session {
    message["sessionId"] = Value::String(session.to_string());
  }
  message
}

/// A CDP message. A browser can send a string that holds half of a surrogate
/// pair (a script cut an emoji in two), which JSON parsers refuse; each such
/// half becomes U+FFFD instead of failing the whole message.
pub fn parse_frame(text: &str) -> Result<Value, serde_json::Error> {
  match serde_json::from_str(text) {
    Ok(value) => Ok(value),
    Err(error) => match repair_lone_surrogates(text) {
      Some(repaired) => serde_json::from_str(&repaired),
      None => Err(error),
    },
  }
}

/// `text` with every `\uD800`-`\uDFFF` escape that is not half of a valid
/// pair replaced by `\uFFFD`; `None` when there is none.
fn repair_lone_surrogates(text: &str) -> Option<String> {
  fn unit(bytes: &[u8]) -> Option<u16> {
    std::str::from_utf8(bytes)
      .ok()
      .and_then(|hex| u16::from_str_radix(hex, 16).ok())
  }
  let bytes = text.as_bytes();
  let mut out = String::new();
  let mut copied = 0;
  let mut i = 0;
  let mut changed = false;
  while i < bytes.len() {
    if bytes[i] != b'\\' || i + 1 >= bytes.len() {
      i += 1;
      continue;
    }
    if bytes[i + 1] != b'u' || i + 6 > bytes.len() {
      i += 2;
      continue;
    }
    let Some(code) = unit(&bytes[i + 2..i + 6]) else {
      i += 2;
      continue;
    };
    let lone = match code {
      0xD800..=0xDBFF => {
        let pairs = i + 12 <= bytes.len()
          && bytes[i + 6] == b'\\'
          && bytes[i + 7] == b'u'
          && unit(&bytes[i + 8..i + 12]).is_some_and(|low| (0xDC00..=0xDFFF).contains(&low));
        if pairs {
          i += 12;
          continue;
        }
        true
      }
      0xDC00..=0xDFFF => true,
      _ => false,
    };
    if lone {
      out.push_str(&text[copied..i]);
      out.push_str("\\ufffd");
      changed = true;
      copied = i + 6;
    }
    i += 6;
  }
  if !changed {
    return None;
  }
  out.push_str(&text[copied..]);
  Some(out)
}

/// Why the peer hung up.
#[derive(Debug, Clone)]
struct CloseInfo {
  code: u16,
  reason: String,
}

/// An open CDP conversation with one browser, local or relayed.
pub struct CdpConnection {
  stream: WebSocketStream<MaybeTlsStream<TcpStream>>,
  /// Set only for a relayed connection: stamped onto every outgoing message so
  /// page-level commands reach the page rather than the browser.
  cdp_session: Option<String>,
  closed: Option<CloseInfo>,
  /// The page a relayed connection attached to.
  page: Option<String>,
  /// The page's dialog state, when [`crate::page_dialog`] watches the page.
  dialog: Option<tokio::sync::watch::Receiver<crate::page_dialog::PageState>>,
  /// Whether every command sent left nothing on the session that a later
  /// command on this socket could trip on ([`leaves_no_state`]).
  stateless: bool,
  /// When this socket last sent a command that makes Wayfern hold the page
  /// as the one an agent drives ([`drives_page`]).
  drove_at: Option<tokio::time::Instant>,
}

/// How long a reply may still take once a dialog is open on the page. The
/// browser answers what it handles itself (a pointer release, a target query)
/// at once; what needs the page never comes until the dialog is answered.
const DIALOG_GRACE: Duration = Duration::from_millis(1500);

/// What one read off the socket produced.
enum Read {
  Text(String),
  Failed(CdpError),
  Gone,
  /// The dialog state changed; the caller reads again.
  DialogChanged,
  /// A dialog is open and the grace has passed.
  Blocked(crate::page_dialog::OpenDialog),
}

impl CdpConnection {
  fn new(stream: WebSocketStream<MaybeTlsStream<TcpStream>>) -> Self {
    Self {
      stream,
      cdp_session: None,
      closed: None,
      page: None,
      dialog: None,
      stateless: true,
      drove_at: None,
    }
  }

  /// Note what sending `method` does to this socket's session.
  fn note(&mut self, method: &str) {
    if !leaves_no_state(method) {
      self.stateless = false;
    }
    if drives_page(method) {
      self.drove_at = Some(tokio::time::Instant::now());
    }
  }

  /// Whether the next command to the page may use this socket.
  fn fit_for_pool(&self) -> bool {
    self.stateless && self.closed.is_none()
  }

  /// Drop what arrived while the socket sat in the pool: late replies to
  /// commands an earlier caller gave up on, and events. False when the peer
  /// hung up meanwhile.
  fn drain(&mut self) -> bool {
    use futures_util::stream::StreamExt;
    use futures_util::FutureExt;
    loop {
      match self.stream.next().now_or_never() {
        None => return true,
        Some(Some(Ok(Message::Close(_)) | Err(_)) | None) => return false,
        Some(Some(Ok(_))) => {}
      }
    }
  }

  /// Whether nothing was left on the session so far, to hand to
  /// [`Self::left_as_it_was`].
  pub(crate) fn is_stateless(&self) -> bool {
    self.stateless
  }

  /// The caller took back what it set on the session and ended the sessions of
  /// other targets, so the socket is as fit for the pool as it was.
  pub(crate) fn left_as_it_was(&mut self, stateless: bool) {
    self.stateless = stateless;
  }

  /// The socket and the page session it addresses, for a caller that reads
  /// and writes it concurrently.
  pub(crate) fn into_parts(self) -> (WebSocketStream<MaybeTlsStream<TcpStream>>, Option<String>) {
    (self.stream, self.cdp_session)
  }

  /// The error a reply's CDP `error` object stands for. A browser that refuses
  /// a page command because a dialog is open says so in its message.
  pub fn reply_error(&self, error: &Value) -> CdpError {
    let message = error.to_string();
    if message.contains("JavaScript dialog is open") {
      return CdpError::DialogOpen(
        self
          .open_dialog()
          .unwrap_or_else(crate::page_dialog::OpenDialog::unknown),
      );
    }
    CdpError::Protocol(message)
  }

  /// The dialog open on the page now, when the page is watched.
  pub fn open_dialog(&self) -> Option<crate::page_dialog::OpenDialog> {
    self
      .dialog
      .as_ref()
      .and_then(|state| state.borrow().dialog().cloned())
  }

  /// A command the browser would only run once the open dialog is answered is
  /// refused before it is sent: sent, it would wait in the page and run later,
  /// after the agent was told it failed.
  fn refuse_during_dialog(&self, method: &str) -> Result<(), CdpError> {
    match self.open_dialog() {
      Some(dialog) if !crate::page_dialog::answered_during_dialog(method) => {
        Err(CdpError::DialogOpen(dialog))
      }
      _ => Ok(()),
    }
  }

  /// Send `method` as command `id`.
  pub async fn send_command(
    &mut self,
    id: u64,
    method: &str,
    params: Value,
  ) -> Result<(), CdpError> {
    self.refuse_during_dialog(method)?;
    self.note(method);
    let frame = cdp_frame(self.cdp_session.as_deref(), id, method, params);
    self.send_frame(frame).await
  }

  /// Send `method` as command `id` to the flattened session `session`, or to
  /// the socket's own target when it is `None`.
  pub async fn send_to(
    &mut self,
    session: Option<&str>,
    id: u64,
    method: &str,
    params: Value,
  ) -> Result<(), CdpError> {
    if session.is_none() {
      self.refuse_during_dialog(method)?;
      self.note(method);
    } else {
      // Another target's session lives on this socket now.
      self.stateless = false;
    }
    self
      .send_frame(cdp_frame(session, id, method, params))
      .await
  }

  async fn send_frame(&mut self, frame: Value) -> Result<(), CdpError> {
    use futures_util::sink::SinkExt;
    self
      .stream
      .send(Message::Text(frame.to_string().into()))
      .await
      .map_err(|e| CdpError::Transport(format!("failed to send CDP command: {e}")))
  }

  /// The next text message, or `None` once the peer has gone.
  ///
  /// Binary frames, pings and pongs are consumed silently; a close is recorded
  /// so its reason survives into whatever error the caller builds. On a
  /// watched page, a dialog that is open for [`DIALOG_GRACE`] while nothing
  /// arrives ends the wait with [`CdpError::DialogOpen`].
  pub async fn next_text(&mut self) -> Option<Result<String, CdpError>> {
    let mut grace = None;
    self.next_text_within(&mut grace).await
  }

  /// [`Self::next_text`], with the dialog grace kept in `grace` so a caller
  /// that reads several messages for one reply grants it once.
  async fn next_text_within(
    &mut self,
    grace: &mut Option<tokio::time::Instant>,
  ) -> Option<Result<String, CdpError>> {
    loop {
      match self.open_dialog() {
        Some(_) if grace.is_none() => *grace = Some(tokio::time::Instant::now() + DIALOG_GRACE),
        None => *grace = None,
        Some(_) => {}
      }
      match self.read(*grace).await {
        Read::Text(text) => return Some(Ok(text)),
        Read::Failed(error) => return Some(Err(error)),
        Read::Gone => return None,
        Read::DialogChanged => continue,
        Read::Blocked(dialog) => return Some(Err(CdpError::DialogOpen(dialog))),
      }
    }
  }

  async fn read(&mut self, grace: Option<tokio::time::Instant>) -> Read {
    use futures_util::stream::StreamExt;
    loop {
      let frame = match self.dialog.as_mut() {
        None => self.stream.next().await,
        Some(state) => {
          let until = grace.unwrap_or_else(|| tokio::time::Instant::now() + COMMAND_TIMEOUT);
          tokio::select! {
            frame = self.stream.next() => frame,
            changed = state.changed() => {
              if changed.is_err() {
                // The watch is gone with its socket; nothing tracks the page now.
                self.dialog = None;
              }
              return Read::DialogChanged;
            }
            () = tokio::time::sleep_until(until), if grace.is_some() => {
              return match self.open_dialog() {
                Some(dialog) => Read::Blocked(dialog),
                None => Read::DialogChanged,
              };
            }
          }
        }
      };
      match frame {
        None => return Read::Gone,
        Some(Ok(Message::Text(text))) => return Read::Text(text.to_string()),
        Some(Ok(Message::Close(frame))) => {
          self.closed = frame.map(|f| CloseInfo {
            code: u16::from(f.code),
            reason: f.reason.to_string(),
          });
          return Read::Gone;
        }
        Some(Ok(_)) => continue,
        Some(Err(e)) => {
          return Read::Failed(CdpError::Transport(format!("CDP WebSocket error: {e}")))
        }
      }
    }
  }

  /// Turn a hang-up into the error it means.
  ///
  /// The close codes carry the only actionable thing the server says: 1008
  /// means the credential was refused, 1013 means the session is not up yet.
  /// Reporting either as a generic transport failure throws that away.
  pub fn closed_error(&self, context: &str) -> CdpError {
    match &self.closed {
      Some(info) if info.reason.is_empty() => {
        classify_close(info.code, format!("{context} (close {})", info.code))
      }
      Some(info) => classify_close(
        info.code,
        format!("{context} ({}: {})", info.code, info.reason),
      ),
      None => CdpError::Transport(format!("{context} (connection closed)")),
    }
  }

  /// Send a command and read its reply, bounded by [`COMMAND_TIMEOUT`].
  pub async fn call(&mut self, id: u64, method: &str, params: Value) -> Result<Value, CdpError> {
    self.send_command(id, method, params).await?;
    self.await_reply(id, COMMAND_TIMEOUT).await
  }

  /// Read until the reply to `id` arrives, discarding events on the way.
  pub async fn await_reply(&mut self, id: u64, timeout: Duration) -> Result<Value, CdpError> {
    self.await_reply_noting(id, timeout, |_| {}).await
  }

  /// [`Self::await_reply`], with every other message that comes before the
  /// reply shown to `note`.
  pub async fn await_reply_noting(
    &mut self,
    id: u64,
    timeout: Duration,
    mut note: impl FnMut(&Value),
  ) -> Result<Value, CdpError> {
    let deadline = tokio::time::Instant::now() + timeout;
    let mut grace = None;
    loop {
      let remaining = deadline.saturating_duration_since(tokio::time::Instant::now());
      if remaining.is_zero() {
        return Err(CdpError::Transport(
          "timed out waiting for a CDP response".to_string(),
        ));
      }
      let text = match tokio::time::timeout(remaining, self.next_text_within(&mut grace)).await {
        Err(_) => {
          return Err(CdpError::Transport(
            "timed out waiting for a CDP response".to_string(),
          ))
        }
        Ok(None) => return Err(self.closed_error("no response received from CDP")),
        Ok(Some(result)) => result?,
      };

      let response: Value = parse_frame(&text)
        .map_err(|e| CdpError::Protocol(format!("failed to parse CDP response: {e}")))?;
      if response.get("id") != Some(&Value::from(id)) {
        note(&response);
        continue;
      }
      if let Some(error) = response.get("error") {
        return Err(self.reply_error(error));
      }
      return Ok(
        response
          .get("result")
          .cloned()
          .unwrap_or_else(|| serde_json::json!({})),
      );
    }
  }

  /// Hang up politely so the peer releases its side immediately.
  ///
  /// A remote socket that is not closed keeps consuming the session's
  /// attachment budget, so dropping the TCP connection and letting it time out
  /// is not good enough.
  pub async fn close(mut self) {
    let _ = self.stream.close(None).await;
  }

  /// Move a browser-level socket onto a page: `pinned`, the page the session's
  /// tools drive, when it is known and still open, else the first page the
  /// browser lists.
  ///
  /// The remote endpoint exposes `/devtools/browser/<id>`. Every tool here
  /// speaks `Page.*`, `Runtime.*` and `Input.*`, which a browser socket answers
  /// with `'Page.navigate' wasn't found`. Attaching flat, and stamping the
  /// resulting session id onto everything after it, is what makes the tools
  /// this app already has work remotely without a single per-tool change.
  async fn attach_to_page(&mut self, pinned: Option<String>) -> Result<(), CdpError> {
    if let Some(page) = pinned {
      match self.attach(&page).await {
        // The page closed since it was pinned.
        Err(CdpError::Protocol(_)) => {}
        attached => return attached,
      }
    }
    let targets = self
      .call(
        HANDSHAKE_GET_TARGETS_ID,
        "Target.getTargets",
        serde_json::json!({}),
      )
      .await?;
    let target_id = pick_remote_page_target(&targets)
      .ok_or_else(|| CdpError::NotDrivable("the remote browser has no page open".to_string()))?;
    self.attach(&target_id).await
  }

  async fn attach(&mut self, target_id: &str) -> Result<(), CdpError> {
    let attached = self
      .call(
        HANDSHAKE_ATTACH_ID,
        "Target.attachToTarget",
        serde_json::json!({ "targetId": target_id, "flatten": true }),
      )
      .await?;

    let session = attached
      .get("sessionId")
      .and_then(Value::as_str)
      .ok_or_else(|| {
        CdpError::Protocol("Target.attachToTarget returned no sessionId".to_string())
      })?;
    self.cdp_session = Some(session.to_string());
    self.page = Some(target_id.to_string());
    Ok(())
  }
}

/// How long [`run_command_awaiting_load`] waits for the replies it only uses
/// to watch the load.
const SETUP_REPLY_WAIT: Duration = Duration::from_secs(5);

/// A page socket kept open between commands, for the next one to the same
/// page.
///
/// Wayfern keeps a page an agent acts on a foreground page, visible and
/// focused, while the CDP session that acted on it last is open. When that
/// session closes, the page gets a real tab switch's events: blur, then hidden.
/// A socket per command released the page after every click, and a menu that
/// closes on blur closed as soon as the click that opened it returned. A cloud
/// tab behind another tab lost its focus and turned hidden after every tool
/// call. So the commands to a page go through one socket, kept until
/// [`POOL_IDLE`] passes with no command.
pub(crate) struct PooledConnection {
  pub(crate) connection: CdpConnection,
  /// Ids only grow on a socket, so a late reply to an earlier command never
  /// matches a later one.
  next_id: u64,
  /// The pool slot this socket goes back to.
  key: String,
  last_used: tokio::time::Instant,
}

impl PooledConnection {
  pub(crate) fn allocate_id(&mut self) -> u64 {
    let id = self.next_id;
    self.next_id += 1;
    id
  }
}

/// How long a page stays the agent's after its last command.
const POOL_IDLE: Duration = Duration::from_secs(60);
/// The first command id on a socket, far below the attach handshake's.
const POOL_FIRST_ID: u64 = 1_000;

/// Tests run each case on a runtime of its own, and a socket kept from one is
/// dead in the next, so the pool only serves the app's one runtime.
const POOLING: bool = !cfg!(test);

static POOL: std::sync::LazyLock<
  tokio::sync::Mutex<std::collections::HashMap<String, PooledConnection>>,
> = std::sync::LazyLock::new(Default::default);

impl CdpTarget {
  /// The page socket this target names, or the cloud session: the key of its
  /// pooled connection.
  pub(crate) fn pool_key(&self) -> String {
    match self {
      Self::Local { ws_url } => ws_url.clone(),
      Self::Remote {
        ws_url, session_id, ..
      } => format!("{ws_url}#{session_id}"),
    }
  }

  /// The key of the dialog watch of a page: the page socket here, or `page`
  /// of a cloud session.
  pub(crate) fn page_key(&self, page: Option<&str>) -> String {
    match (self, page) {
      (Self::Remote { .. }, Some(page)) => format!("{}#{page}", self.pool_key()),
      _ => self.pool_key(),
    }
  }
}

/// Whether a failure on a pooled socket means the command never reached the
/// browser, so a fresh socket may send it again. A relayed socket whose page
/// closed answers that its page session is gone.
fn not_delivered(error: &CdpError) -> bool {
  match error {
    CdpError::Transport(message) => {
      message.starts_with("failed to send CDP command") || message.contains("connection closed")
    }
    CdpError::Protocol(message) => message.contains(SESSION_GONE),
    _ => false,
  }
}

/// Whether `method` leaves nothing on its CDP session that a later command on
/// the same socket could trip on. Events it turns on are dropped when the
/// socket is next taken from the pool. A socket that sent anything else
/// (request interception, emulation, input capture, auto-attach) is closed
/// after use, which ends its session and everything set on it.
fn leaves_no_state(method: &str) -> bool {
  method.starts_with("Vellum.")
    || matches!(
      method,
      "Runtime.evaluate"
        | "Runtime.callFunctionOn"
        | "Runtime.getProperties"
        | "Runtime.releaseObject"
        | "Runtime.releaseObjectGroup"
        | "Input.dispatchMouseEvent"
        | "Input.dispatchKeyEvent"
        | "Input.insertText"
        | "Page.enable"
        | "Page.disable"
        | "Page.navigate"
        | "Page.reload"
        | "Page.getFrameTree"
        | "Page.createIsolatedWorld"
        | "Page.getLayoutMetrics"
        | "Page.captureScreenshot"
        | "Page.getNavigationHistory"
        | "Page.navigateToHistoryEntry"
        | "Page.handleJavaScriptDialog"
        | "Page.bringToFront"
        | "DOM.getDocument"
        | "DOM.disable"
        | "DOM.querySelector"
        | "DOM.resolveNode"
        | "DOM.describeNode"
        | "DOM.getContentQuads"
        | "DOM.scrollIntoViewIfNeeded"
        | "DOM.getNodeForLocation"
        | "DOM.setFileInputFiles"
        | "Accessibility.getPartialAXTree"
        | "Wayfern.resolveLocator"
        | "Wayfern.capturePagePerception"
        | "Wayfern.extractStructured"
        | "Wayfern.getDownloads"
        | "Wayfern.confirmDownload"
        | "Storage.getCookies"
        | "Storage.setCookies"
        | "Target.getTargets"
        | "Target.attachToTarget"
        | "Browser.getVersion"
    )
}

/// Whether Wayfern counts `method` as acting on the page, which makes the
/// page the one an agent drives until the session that sent it closes.
fn drives_page(method: &str) -> bool {
  method.starts_with("Input.")
    || method.starts_with("Vellum.")
    || matches!(
      method,
      "Page.navigate"
        | "Page.navigateToHistoryEntry"
        | "Page.reload"
        | "Runtime.callFunctionOn"
        | "Runtime.evaluate"
        | "Wayfern.extractStructured"
    )
}

/// How a browser refuses a command to a page session that has ended.
const SESSION_GONE: &str = "Session with given id not found";

/// Whether the socket is still fit for the next command after `result`. A
/// late reply to a command cut short by a dialog is skipped by its id.
fn reusable(result: &Result<Value, CdpError>) -> bool {
  match result {
    Err(CdpError::Protocol(message)) => !message.contains(SESSION_GONE),
    other => matches!(other, Ok(_) | Err(CdpError::DialogOpen(_))),
  }
}

/// A new socket to `target` that goes back to its pool slot after use.
async fn dial_pooled(target: &CdpTarget) -> Result<PooledConnection, CdpError> {
  Ok(PooledConnection {
    connection: target.connect().await?,
    next_id: POOL_FIRST_ID,
    key: target.pool_key(),
    last_used: tokio::time::Instant::now(),
  })
}

/// The socket kept for `target`, when its peer is still there and, on a cloud
/// session, it is attached to the tab the session's tools drive now. Closing a
/// socket kept for another tab gives that tab back to its window.
async fn take_pooled(target: &CdpTarget) -> Option<PooledConnection> {
  if !POOLING {
    return None;
  }
  let mut kept = POOL.lock().await.remove(&target.pool_key())?;
  let driven = crate::page_dialog::remote_page(target);
  if attached_to_driven_page(target, kept.connection.page.as_deref(), driven.as_deref())
    && kept.last_used.elapsed() < POOL_IDLE
    && kept.connection.drain()
  {
    target.watch_dialogs(&mut kept.connection);
    return Some(kept);
  }
  kept.connection.close().await;
  None
}

/// Whether a socket attached to the tab `attached` addresses the page `target`
/// names. A page socket on this computer always does; a cloud session's socket
/// does while its tab is `driven`, the one the session's tools drive.
fn attached_to_driven_page(
  target: &CdpTarget,
  attached: Option<&str>,
  driven: Option<&str>,
) -> bool {
  !target.is_remote() || (driven.is_some() && attached == driven)
}

/// A socket to the page `target` names, for a caller that sends several
/// commands: the page's pooled socket, so the page stays the one the agent
/// drives, or a new one.
pub(crate) async fn lease(target: &CdpTarget) -> Result<PooledConnection, CdpError> {
  match take_pooled(target).await {
    Some(kept) => Ok(kept),
    None => dial_pooled(target).await,
  }
}

/// Keep `pooled` for the next command to its page, or close it when its peer
/// hung up or it changed its session in a way the next command could trip on.
pub(crate) async fn give_back(mut pooled: PooledConnection) {
  if !(POOLING && pooled.connection.fit_for_pool()) {
    pooled.connection.close().await;
    return;
  }
  let key = pooled.key.clone();
  pooled.last_used = tokio::time::Instant::now();
  let extra = {
    let mut pool = POOL.lock().await;
    let extra = match pool.remove(&key) {
      // Two sockets to one page: the one that acted on it last holds it, and
      // closing that one would release the page.
      Some(kept) if kept.connection.drove_at > pooled.connection.drove_at => {
        pool.insert(key, kept);
        Some(pooled)
      }
      kept => {
        pool.insert(key, pooled);
        kept
      }
    };
    if !SWEEPING.swap(true, std::sync::atomic::Ordering::Relaxed) {
      tokio::spawn(close_idle_sockets());
    }
    extra
  };
  if let Some(extra) = extra {
    extra.connection.close().await;
  }
}

/// Whether [`close_idle_sockets`] runs. Read and written under the pool's
/// lock.
static SWEEPING: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// Close each pooled socket once it sat unused for [`POOL_IDLE`], so the page
/// it held goes back to what its window shows. Runs while the pool holds a
/// socket.
async fn close_idle_sockets() {
  loop {
    let (idle, next) = {
      let mut pool = POOL.lock().await;
      let now = tokio::time::Instant::now();
      let keys: Vec<String> = pool
        .iter()
        .filter(|(_, kept)| now >= kept.last_used + POOL_IDLE)
        .map(|(key, _)| key.clone())
        .collect();
      let idle: Vec<PooledConnection> = keys.iter().filter_map(|key| pool.remove(key)).collect();
      let next = pool.values().map(|kept| kept.last_used + POOL_IDLE).min();
      if next.is_none() {
        SWEEPING.store(false, std::sync::atomic::Ordering::Relaxed);
      }
      (idle, next)
    };
    for socket in idle {
      socket.connection.close().await;
    }
    match next {
      Some(at) => tokio::time::sleep_until(at).await,
      None => return,
    }
  }
}

/// Run one command and hand back its result.
pub async fn run_command(
  target: &CdpTarget,
  method: &str,
  params: Value,
) -> Result<Value, CdpError> {
  if let Some(mut pooled) = take_pooled(target).await {
    let id = pooled.allocate_id();
    // A bound on the whole call, the send included: a socket that stopped
    // being driven must fail the command, never hang it.
    let result = tokio::time::timeout(
      COMMAND_TIMEOUT + Duration::from_secs(5),
      pooled.connection.call(id, method, params.clone()),
    )
    .await
    .unwrap_or_else(|_| {
      Err(CdpError::Transport(
        "timed out waiting for a CDP response".to_string(),
      ))
    });
    match &result {
      Err(error) if not_delivered(error) => {
        log::debug!("Pooled CDP socket was closed, dialing again method={method}");
      }
      _ => {
        settle(pooled, &result).await;
        return result;
      }
    }
  }
  let mut pooled = dial_pooled(target).await?;
  let id = pooled.allocate_id();
  let result = pooled.connection.call(id, method, params).await;
  settle(pooled, &result).await;
  result
}

/// Pool a one-shot command's socket, or close it when `result` says it is
/// unfit for the next command.
async fn settle(pooled: PooledConnection, result: &Result<Value, CdpError>) {
  if reusable(result) {
    give_back(pooled).await;
  } else {
    pooled.connection.close().await;
  }
}

/// Run one command, then wait for the page to finish loading.
///
/// Used for anything that might navigate: `Page.navigate` obviously
/// (`expect_navigation`), but also a click or a script that turns out to
/// follow a link. When nothing starts to navigate, the wait ends a moment after
/// the reply (`navigation_watch`) and the command's own result is returned:
/// that is the intended path, not a failure.
pub async fn run_command_awaiting_load(
  target: &CdpTarget,
  method: &str,
  params: Value,
  timeout_secs: u64,
  expect_navigation: bool,
) -> Result<Value, CdpError> {
  use crate::navigation_watch::{main_frame_of, NavigationWatch};
  let mut socket = lease(target).await?;
  let enable_id = socket.allocate_id();
  let frame_tree_id = socket.allocate_id();
  let command_id = socket.allocate_id();
  let disable_id = socket.allocate_id();
  let connection = &mut socket.connection;

  // Page events have to be on before the command runs, or `loadEventFired`
  // for a fast navigation is missed and the wait runs to its full timeout.
  // A page that answers nothing (a dialog no watch saw holds it) still takes a
  // navigation, which ends the dialog, so its answer is not required.
  connection
    .send_command(enable_id, "Page.enable", serde_json::json!({}))
    .await?;
  match connection.await_reply(enable_id, SETUP_REPLY_WAIT).await {
    Err(CdpError::Transport(message)) if message.starts_with("timed out") => {
      log::debug!("Page.enable unanswered, sending {method} anyway");
    }
    other => {
      other?;
    }
  }
  connection
    .send_command(frame_tree_id, "Page.getFrameTree", serde_json::json!({}))
    .await?;
  let main_frame = connection
    .await_reply(frame_tree_id, SETUP_REPLY_WAIT)
    .await
    .ok()
    .and_then(|tree| main_frame_of(&tree));
  connection.send_command(command_id, method, params).await?;

  let mut command_result = None;
  let mut failure = None;
  let mut watch = NavigationWatch::new(main_frame, expect_navigation);
  let deadline = tokio::time::Instant::now() + Duration::from_secs(timeout_secs);

  loop {
    let now = tokio::time::Instant::now();
    if watch.done(now) || now >= deadline {
      break;
    }
    let text = match tokio::time::timeout_at(watch.wake_at(deadline), connection.next_text()).await
    {
      Ok(Some(Ok(text))) => text,
      Ok(Some(Err(e))) => {
        // A dropped connection cannot unsay a command the browser already
        // answered: the navigation was accepted, and the command's result is
        // the best answer available even if the load event never arrived.
        // Only when nothing was answered yet is the lost socket a failure.
        if command_result.is_none() {
          failure = Some(e);
        }
        break;
      }
      // The peer hung up. Whatever the command already answered is the best
      // result available.
      Ok(None) => break,
      // Woken for the end of the grace or the deadline; the loop decides.
      Err(_) => continue,
    };

    let response: Value = parse_frame(&text).unwrap_or_default();

    if response.get("id") == Some(&Value::from(command_id)) {
      if let Some(error) = response.get("error") {
        if crate::navigation_watch::is_navigation_error(error) {
          command_result = Some(serde_json::json!({ "navigatedAway": true }));
          watch.on_navigated_away(tokio::time::Instant::now());
          continue;
        }
        failure = Some(connection.reply_error(error));
        break;
      }
      command_result = Some(
        response
          .get("result")
          .cloned()
          .unwrap_or_else(|| serde_json::json!({})),
      );
      watch.on_reply(tokio::time::Instant::now());
    }

    // Flattened remote sessions keep `method` at the top level, so this match
    // is identical on both arms.
    if let Some(event) = response.get("method").and_then(Value::as_str) {
      watch.on_event(event, response.get("params"));
    }
  }

  // Awaited, so the events sent before it are read here and not by the next
  // user of the socket.
  if connection
    .send_command(disable_id, "Page.disable", serde_json::json!({}))
    .await
    .is_ok()
  {
    let _ = connection.await_reply(disable_id, SETUP_REPLY_WAIT).await;
  }
  let closed = connection.closed_error("no response received from CDP");
  give_back(socket).await;

  if let Some(error) = failure {
    return Err(error);
  }
  command_result.ok_or(closed)
}

/// Point a browser at a URL and wait for it to settle.
///
/// This is what "open a URL in that profile" means once the browser is already
/// up, wherever it is. A remote session navigates its existing page rather than
/// opening a tab: a tab opened on a remote host that nobody can see or close is
/// not a feature, it is litter on time the user is paying for by the hour.
pub async fn navigate(target: &CdpTarget, url: &str, timeout_secs: u64) -> Result<(), CdpError> {
  run_command_awaiting_load(
    target,
    "Page.navigate",
    serde_json::json!({ "url": url }),
    timeout_secs,
    true,
  )
  .await
  .map(|_| ())
}

/// Map a WebSocket close code onto what the caller should do about it.
pub fn classify_close(code: u16, detail: String) -> CdpError {
  match code {
    1008 => CdpError::Unauthorized(detail),
    1013 => CdpError::NotDrivable(detail),
    1009 => CdpError::Transport(format!("{detail} — message too large")),
    1011 => CdpError::Unreachable(detail),
    _ => CdpError::Transport(detail),
  }
}

impl CdpTarget {
  /// Open a conversation with this browser.
  ///
  /// Retries a connection that failed for a reason a retry could fix, and never
  /// one that failed because the answer was no.
  pub async fn connect(&self) -> Result<CdpConnection, CdpError> {
    self.connect_with(true).await
  }

  /// A socket to the browser of a cloud session, on no page. On this computer,
  /// the page socket.
  pub(crate) async fn connect_browser(&self) -> Result<CdpConnection, CdpError> {
    self.connect_with(false).await
  }

  /// Follow the dialog state of the page `connection` talks to, as the page's
  /// watch reports it now: a watch can start, or start again, after the
  /// socket was opened.
  fn watch_dialogs(&self, connection: &mut CdpConnection) {
    connection.dialog = crate::page_dialog::state_of(&self.page_key(connection.page.as_deref()));
  }

  async fn connect_with(&self, attach: bool) -> Result<CdpConnection, CdpError> {
    let mut attempt = 0u32;
    loop {
      let error = match self.connect_once(attach).await {
        Ok(mut connection) => {
          self.watch_dialogs(&mut connection);
          return Ok(connection);
        }
        Err(e) => e,
      };
      attempt += 1;
      if attempt >= CONNECT_ATTEMPTS || !error.is_retryable() {
        return Err(error);
      }
      let delay = CONNECT_RETRY_BASE * 2u32.pow(attempt - 1);
      log::debug!(
        "CDP connect failed target=\"{}\" attempt={attempt} retry_in_ms={} err=\"{error}\"",
        self.describe(),
        delay.as_millis()
      );
      tokio::time::sleep(delay).await;
    }
  }

  async fn connect_once(&self, attach: bool) -> Result<CdpConnection, CdpError> {
    match self {
      Self::Local { ws_url } => {
        let request = ws_url
          .as_str()
          .into_client_request()
          .map_err(|e| CdpError::Unreachable(format!("invalid CDP endpoint: {e}")))?;
        Ok(CdpConnection::new(dial(request, None).await?))
      }
      Self::Remote {
        ws_url,
        bearer,
        session_id,
      } => {
        let mut connection = dial_relay(ws_url, bearer).await?;
        if !attach {
          return Ok(connection);
        }
        let pinned = crate::page_dialog::remote_page(self);
        if let Err(e) = connection.attach_to_page(pinned).await {
          log::warn!(
            "Remote session page attach failed session={} err=\"{e}\"",
            ShortId(session_id)
          );
          return Err(e);
        }
        Ok(connection)
      }
    }
  }
}

/// A relay socket with nothing done to it yet.
pub type RelaySocket = WebSocketStream<MaybeTlsStream<TcpStream>>;

/// Open a session's BROWSER-level relay socket and hand it back untouched.
///
/// Deliberately skips the page attach that [`CdpTarget::connect`] performs. The
/// tools in this app all speak `Page.*` and need a page session stamped onto
/// every message; an external automation client does not, and must not have
/// one. Playwright's `connectOverCDP` expects the browser endpoint: it drives
/// `Target.setAutoAttach` and `Target.getTargets` itself and builds its own
/// session map, so a socket already attached to one page would hide every other
/// target from it and stamp a session id onto messages it did not address.
///
/// This is what makes a remote session usable from outside the app at all. The
/// endpoint only accepts the user's cloud credential, which no API consumer
/// holds and none should — so the socket is opened here, with the credential
/// this process already has, and proxied to the caller.
pub async fn open_relay_socket(session_id: &str) -> Result<RelaySocket, CdpError> {
  let endpoint = crate::remote_session::cdp_endpoint(session_id)
    .await
    .map_err(endpoint_lookup_error)?;
  let bearer = crate::remote_session::access_token_for_cdp().map_err(CdpError::Unauthorized)?;

  let config = relay_socket_config();
  let refused = match dial(relay_request(&endpoint.ws_url, &bearer)?, Some(config)).await {
    Ok(stream) => return Ok(stream),
    Err(CdpError::Unauthorized(reason)) => reason,
    Err(e) => return Err(e),
  };

  log::debug!("CDP relay refused the access token, refreshing it once");
  crate::cloud_auth::CLOUD_AUTH
    .refresh_access_token()
    .await
    .map_err(|e| CdpError::Unauthorized(format!("{refused}; token refresh failed: {e}")))?;
  let token = crate::remote_session::access_token_for_cdp()
    .map_err(|e| CdpError::Unauthorized(format!("{refused}; {e}")))?;
  dial(relay_request(&endpoint.ws_url, &token)?, Some(config)).await
}

/// Why the backend would not say where to attach.
///
/// Collapsing this into "unreachable" is what made a session the user had
/// already stopped answer 502, so an automation client read a finished session
/// as a broken gateway and retried it. A session that is over, or that is not
/// the caller's, is a 404: there is no browser at this address.
fn endpoint_lookup_error(err: crate::remote_session::RemoteSessionError) -> CdpError {
  use crate::remote_session::RemoteSessionError;
  match err {
    RemoteSessionError::NotAuthorised(m) => CdpError::Unauthorized(m),
    RemoteSessionError::Conflict(m) => CdpError::NotDrivable(m),
    RemoteSessionError::NoCapacity(m) => CdpError::Unreachable(m),
    RemoteSessionError::Other(m) => {
      // `Other` carries the backend's own envelope. A 404 for a closed or
      // foreign session arrives here, and it is the common case rather than an
      // exotic one, so it is read back out rather than lumped in with a
      // genuine transport failure.
      if m.contains("REMOTE_SESSION_NOT_FOUND") || m.contains("404") {
        CdpError::NotDrivable(m)
      } else {
        CdpError::Unreachable(m)
      }
    }
  }
}

/// Frame limits for a relay socket. Matches the cap the remote endpoint sets.
pub fn relay_socket_config() -> WebSocketConfig {
  WebSocketConfig::default()
    .max_message_size(Some(REMOTE_MAX_MESSAGE_BYTES))
    .max_frame_size(Some(REMOTE_MAX_MESSAGE_BYTES))
}

/// The ceiling a proxied CDP message may reach, so both ends agree.
pub const MAX_RELAY_MESSAGE_BYTES: usize = REMOTE_MAX_MESSAGE_BYTES;

/// Open the relay socket, refreshing the access token once if it is refused.
///
/// The access token lives long enough that an app left open overnight still
/// holds a valid-looking one after it has been rotated. Failing a whole tool
/// call for that — when the very next HTTP request would have refreshed it
/// silently — is a bug the user reads as "remote driving is flaky".
async fn dial_relay(ws_url: &str, bearer: &str) -> Result<CdpConnection, CdpError> {
  let config = relay_socket_config();

  let refused = match dial(relay_request(ws_url, bearer)?, Some(config)).await {
    Ok(stream) => return Ok(CdpConnection::new(stream)),
    Err(CdpError::Unauthorized(reason)) => reason,
    Err(e) => return Err(e),
  };

  log::debug!("CDP relay refused the access token, refreshing it once");
  crate::cloud_auth::CLOUD_AUTH
    .refresh_access_token()
    .await
    .map_err(|e| CdpError::Unauthorized(format!("{refused}; token refresh failed: {e}")))?;
  let token = crate::remote_session::access_token_for_cdp()
    .map_err(|e| CdpError::Unauthorized(format!("{refused}; {e}")))?;
  let stream = dial(relay_request(ws_url, &token)?, Some(config)).await?;
  Ok(CdpConnection::new(stream))
}

/// Build the upgrade request for the relay.
///
/// The credential goes in a header, never the query string: a URL that grants
/// full control of a live browser must not reach a proxy access log.
fn relay_request(ws_url: &str, bearer: &str) -> Result<WsRequest, CdpError> {
  let mut request = ws_url
    .into_client_request()
    .map_err(|e| CdpError::Unreachable(format!("invalid relay endpoint: {e}")))?;
  let value = format!("Bearer {bearer}").parse().map_err(|_| {
    CdpError::Unauthorized("the stored access token is not a valid header value".to_string())
  })?;
  request.headers_mut().insert(
    tokio_tungstenite::tungstenite::http::header::AUTHORIZATION,
    value,
  );
  Ok(request)
}

/// Perform the handshake, bounded by [`CONNECT_TIMEOUT`].
async fn dial(
  request: WsRequest,
  config: Option<WebSocketConfig>,
) -> Result<WebSocketStream<MaybeTlsStream<TcpStream>>, CdpError> {
  let connect = tokio_tungstenite::connect_async_with_config(request, config, false);
  match tokio::time::timeout(CONNECT_TIMEOUT, connect).await {
    Err(_) => Err(CdpError::Unreachable(format!(
      "the CDP endpoint did not answer within {}s",
      CONNECT_TIMEOUT.as_secs()
    ))),
    Ok(Ok((stream, _response))) => Ok(stream),
    Ok(Err(tokio_tungstenite::tungstenite::Error::Http(response))) => {
      Err(classify_handshake_status(response.status().as_u16()))
    }
    Ok(Err(e)) => Err(CdpError::Unreachable(e.to_string())),
  }
}

/// Map a refused upgrade onto the error it means.
///
/// A 401 is a credential problem the caller can fix by signing in again; a 404
/// means the session is not theirs or no longer exists. Surfacing either as
/// "connection failed" is what makes an automation client retry forever.
pub fn classify_handshake_status(status: u16) -> CdpError {
  match status {
    401 | 403 => {
      CdpError::Unauthorized(format!("the relay refused the credential (HTTP {status})"))
    }
    404 => CdpError::NotDrivable(
      "no such remote session, or it does not belong to this account".to_string(),
    ),
    409 => CdpError::NotDrivable("the remote session is not drivable yet".to_string()),
    429 => CdpError::NotDrivable("too many attachments to this remote session".to_string()),
    other => CdpError::Unreachable(format!("the relay answered HTTP {other}")),
  }
}

#[cfg(test)]
mod tests {
  use super::*;

  #[test]
  fn a_reply_with_emoji_and_lone_surrogates_still_parses() {
    let pair = r#"{"id":1,"result":{"result":{"type":"string","value":"ok 😀 😀"}}}"#;
    assert_eq!(
      parse_frame(pair).unwrap()["result"]["result"]["value"],
      "ok 😀 😀"
    );

    let lone_high = r#"{"id":2,"result":{"result":{"value":"cut \ud83d here"}}}"#;
    assert!(serde_json::from_str::<Value>(lone_high).is_err());
    assert_eq!(
      parse_frame(lone_high).unwrap()["result"]["result"]["value"],
      "cut \u{fffd} here"
    );

    let lone_low = r#"{"id":3,"result":{"value":"\ude00x"}}"#;
    assert_eq!(
      parse_frame(lone_low).unwrap()["result"]["value"],
      "\u{fffd}x"
    );

    let high_then_letter = r#"{"id":4,"result":{"value":"\ud83dA"}}"#;
    assert_eq!(
      parse_frame(high_then_letter).unwrap()["result"]["value"],
      "\u{fffd}A"
    );

    let at_end = r#"{"id":5,"result":{"value":"end\ud83d"}}"#;
    assert_eq!(
      parse_frame(at_end).unwrap()["result"]["value"],
      "end\u{fffd}"
    );

    let escaped_backslash = r#"{"id":6,"result":{"value":"\\ud83d is text"}}"#;
    assert_eq!(
      parse_frame(escaped_backslash).unwrap()["result"]["value"],
      "\\ud83d is text"
    );
    assert_eq!(repair_lone_surrogates(escaped_backslash), None);

    assert!(parse_frame("{not json").is_err());
  }

  #[test]
  fn a_kept_socket_whose_page_closed_sends_again_on_a_new_one() {
    let gone = CdpError::Protocol(
      r#"{"code":-32001,"message":"Session with given id not found."}"#.to_string(),
    );
    assert!(not_delivered(&gone));
    assert!(!reusable(&Err(gone)));
    let refused =
      CdpError::Protocol(r#"{"code":-32000,"message":"Cannot find context"}"#.to_string());
    assert!(!not_delivered(&refused));
    assert!(reusable(&Err(refused)));
  }

  #[test]
  fn a_page_target_is_preferred_over_the_devtools_frontend() {
    // Attaching to devtools:// drives the inspector, not the site, and the
    // failure is silent: navigate returns success and nothing moves.
    let targets = serde_json::json!({
      "targetInfos": [
        { "targetId": "t-devtools", "type": "page", "url": "devtools://devtools/bundled/x.html" },
        { "targetId": "t-page", "type": "page", "url": "https://example.com/" },
      ]
    });
    assert_eq!(pick_remote_page_target(&targets).as_deref(), Some("t-page"));
  }

  #[test]
  fn service_workers_and_browser_targets_are_not_pages() {
    let targets = serde_json::json!({
      "targetInfos": [
        { "targetId": "t-sw", "type": "service_worker", "url": "https://example.com/sw.js" },
        { "targetId": "t-browser", "type": "browser", "url": "" },
      ]
    });
    assert!(pick_remote_page_target(&targets).is_none());
  }

  #[test]
  fn a_fresh_browser_showing_only_about_blank_is_still_drivable() {
    // The first thing a remote launch has open is about:blank. Refusing it
    // would leave every session unusable until the user navigated by hand —
    // which they cannot do, because navigating is what needs the attach.
    let targets = serde_json::json!({
      "targetInfos": [{ "targetId": "t-blank", "type": "page", "url": "about:blank" }]
    });
    assert_eq!(
      pick_remote_page_target(&targets).as_deref(),
      Some("t-blank")
    );
  }

  #[test]
  fn an_empty_reply_resolves_to_no_target_rather_than_panicking() {
    assert!(pick_remote_page_target(&serde_json::json!({})).is_none());
    assert!(pick_remote_page_target(&serde_json::json!({ "targetInfos": [] })).is_none());
  }

  #[test]
  fn the_local_page_socket_is_read_from_the_json_listing() {
    let targets = vec![
      serde_json::json!({ "type": "background_page", "webSocketDebuggerUrl": "ws://x/bg" }),
      serde_json::json!({ "type": "page", "webSocketDebuggerUrl": "ws://127.0.0.1:1/devtools/page/A" }),
    ];
    assert_eq!(
      pick_local_page_socket(&targets).as_deref(),
      Some("ws://127.0.0.1:1/devtools/page/A")
    );
    assert!(pick_local_page_socket(&[]).is_none());
  }

  #[test]
  fn a_page_that_cannot_be_driven_does_not_hide_the_one_that_can() {
    // Chromium omits `webSocketDebuggerUrl` for a page another client is
    // already attached to. Committing to the FIRST page and then reaching for
    // its socket answered None for the whole browser, so every browser tool
    // failed with "no page target found" while a drivable tab sat behind it.
    let attached_first = vec![
      serde_json::json!({ "type": "page", "url": "https://example.com/" }),
      serde_json::json!({
        "type": "page",
        "url": "https://example.com/two",
        "webSocketDebuggerUrl": "ws://127.0.0.1:1/devtools/page/B"
      }),
    ];
    assert_eq!(
      pick_local_page_socket(&attached_first).as_deref(),
      Some("ws://127.0.0.1:1/devtools/page/B")
    );

    // And the inspector is not a site. Attaching here drives DevTools itself -
    // the failure `pick_remote_page_target` already documents, which reports
    // success and moves nothing. The two pickers answer the same question off
    // different payloads and must not disagree.
    let devtools_first = vec![
      serde_json::json!({
        "type": "page",
        "url": "devtools://devtools/bundled/devtools_app.html",
        "webSocketDebuggerUrl": "ws://127.0.0.1:1/devtools/page/DEVTOOLS"
      }),
      serde_json::json!({
        "type": "page",
        "url": "https://example.com/",
        "webSocketDebuggerUrl": "ws://127.0.0.1:1/devtools/page/REAL"
      }),
    ];
    assert_eq!(
      pick_local_page_socket(&devtools_first).as_deref(),
      Some("ws://127.0.0.1:1/devtools/page/REAL")
    );

    // A listing with pages but nothing drivable still answers None rather than
    // handing back a non-page socket.
    let nothing_drivable = vec![
      serde_json::json!({ "type": "page", "url": "https://example.com/" }),
      serde_json::json!({ "type": "worker", "webSocketDebuggerUrl": "ws://x/w" }),
    ];
    assert!(pick_local_page_socket(&nothing_drivable).is_none());
  }

  #[test]
  fn a_remote_frame_addresses_the_page_and_a_local_one_does_not() {
    // A page-level command sent on a BROWSER-level socket comes back as
    // "'Page.navigate' wasn't found". One missing sessionId on one message is
    // enough to make a single tool fail while every other tool works — a
    // partial failure that reads as a flaky remote browser.
    let remote = cdp_frame(
      Some("SESSION-42"),
      7,
      "Page.navigate",
      serde_json::json!({ "url": "https://example.com" }),
    );
    assert_eq!(remote["sessionId"], "SESSION-42");
    assert_eq!(remote["id"], 7);
    assert_eq!(remote["method"], "Page.navigate");
    assert_eq!(remote["params"]["url"], "https://example.com");

    let local = cdp_frame(None, 7, "Page.navigate", serde_json::json!({}));
    assert!(local.get("sessionId").is_none());
    assert_eq!(local["id"], 7);
  }

  #[test]
  fn a_relay_close_says_what_the_caller_should_do_about_it() {
    // These codes carry the whole answer. Collapsing them into one transport
    // failure is how "your session is still provisioning" and "you are signed
    // out" both become "something went wrong".
    assert!(matches!(
      classify_close(1008, "x".into()),
      CdpError::Unauthorized(_)
    ));
    assert!(matches!(
      classify_close(1013, "x".into()),
      CdpError::NotDrivable(_)
    ));
    assert!(matches!(
      classify_close(1011, "x".into()),
      CdpError::Unreachable(_)
    ));
    assert!(matches!(
      classify_close(1009, "x".into()),
      CdpError::Transport(_)
    ));
    assert!(matches!(
      classify_close(1000, "x".into()),
      CdpError::Transport(_)
    ));
  }

  #[test]
  fn only_the_failures_a_retry_could_fix_are_retried() {
    assert!(CdpError::Unreachable("x".into()).is_retryable());
    assert!(CdpError::Transport("x".into()).is_retryable());
    assert!(!CdpError::Unauthorized("x".into()).is_retryable());
    assert!(!CdpError::NotDrivable("x".into()).is_retryable());
    assert!(!CdpError::Protocol("x".into()).is_retryable());
  }

  #[test]
  fn an_unknown_command_is_told_apart_by_its_code() {
    let unknown = r#"{"code":-32601,"message":"'Wayfern.getDownloads' wasn't found"}"#;
    assert!(CdpError::Protocol(unknown.into()).is_unknown_method());
    let refused = r#"{"code":-32000,"message":"The download awaits no decision"}"#;
    assert!(!CdpError::Protocol(refused.into()).is_unknown_method());
    assert!(!CdpError::Protocol("wasn't found".into()).is_unknown_method());
    assert!(!CdpError::Transport(unknown.into()).is_unknown_method());
  }

  #[test]
  fn a_refused_upgrade_is_not_reported_as_an_unreachable_browser() {
    assert!(matches!(
      classify_handshake_status(401),
      CdpError::Unauthorized(_)
    ));
    assert!(matches!(
      classify_handshake_status(404),
      CdpError::NotDrivable(_)
    ));
    assert!(matches!(
      classify_handshake_status(409),
      CdpError::NotDrivable(_)
    ));
    assert!(matches!(
      classify_handshake_status(429),
      CdpError::NotDrivable(_)
    ));
    assert!(matches!(
      classify_handshake_status(502),
      CdpError::Unreachable(_)
    ));
  }

  #[test]
  fn a_relay_endpoint_carries_the_credential_in_a_header() {
    // In the query string it would reach every proxy log between here and the
    // origin, and this credential grants full control of a live browser.
    let request = relay_request(
      "wss://api.donutbrowser.com/api/remote-sessions/cdp?session_id=s1",
      "secret-token",
    )
    .expect("a wss endpoint must build a request");
    assert_eq!(
      request
        .headers()
        .get("authorization")
        .and_then(|v| v.to_str().ok()),
      Some("Bearer secret-token")
    );
    assert!(!request.uri().to_string().contains("secret-token"));
  }

  #[test]
  fn a_session_that_is_over_is_not_reported_as_a_broken_gateway() {
    // A session the user has already stopped, or one that is not theirs, must
    // read as a 404: there is no browser at this address. Collapsing it into
    // "unreachable" makes an automation client retry a finished session.
    use crate::remote_session::RemoteSessionError;
    assert!(matches!(
      endpoint_lookup_error(RemoteSessionError::Other(
        r#"(404) {"code":"REMOTE_SESSION_NOT_FOUND"}"#.to_string()
      )),
      CdpError::NotDrivable(_)
    ));
    assert!(matches!(
      endpoint_lookup_error(RemoteSessionError::Conflict("already open".into())),
      CdpError::NotDrivable(_)
    ));
    assert!(matches!(
      endpoint_lookup_error(RemoteSessionError::NotAuthorised("signed out".into())),
      CdpError::Unauthorized(_)
    ));
    // A genuine transport failure must still read as one.
    assert!(matches!(
      endpoint_lookup_error(RemoteSessionError::Other(
        "reach backend: connection refused".to_string()
      )),
      CdpError::Unreachable(_)
    ));
  }

  #[test]
  fn a_malformed_endpoint_is_refused_rather_than_dialled() {
    assert!(relay_request("not a url", "t").is_err());
  }

  #[test]
  fn a_target_describes_itself_without_leaking_the_credential() {
    let remote = CdpTarget::Remote {
      ws_url: "wss://api.donutbrowser.com/api/remote-sessions/cdp?session_id=s1".to_string(),
      bearer: "secret-token".to_string(),
      session_id: "s1".to_string(),
    };
    assert!(remote.is_remote());
    let described = remote.describe();
    assert!(described.contains("s1"));
    assert!(!described.contains("secret-token"));

    let local = CdpTarget::Local {
      ws_url: "ws://127.0.0.1:1/devtools/page/A".to_string(),
    };
    assert!(!local.is_remote());
  }

  #[test]
  fn a_kept_cloud_socket_serves_only_the_tab_the_tools_drive() {
    let remote = CdpTarget::Remote {
      ws_url: "wss://api.donutbrowser.com/api/remote-sessions/cdp?session_id=s1".to_string(),
      bearer: "t".to_string(),
      session_id: "s1".to_string(),
    };
    assert!(attached_to_driven_page(&remote, Some("A"), Some("A")));
    assert!(
      !attached_to_driven_page(&remote, Some("A"), Some("B")),
      "the tools drive another tab now"
    );
    assert!(
      !attached_to_driven_page(&remote, Some("A"), None),
      "no tab is known to be driven"
    );
    let local = CdpTarget::Local {
      ws_url: "ws://127.0.0.1:1/devtools/page/A".to_string(),
    };
    assert!(attached_to_driven_page(&local, None, None));
  }

  #[test]
  fn a_hasty_probe_tries_once_and_a_patient_one_waits() {
    // The split is what stops a profile running remotely from being held
    // behind twenty-five seconds of local retries before anyone looks remote.
    assert_eq!(Patience::Immediate.attempts(10), 1);
    assert_eq!(Patience::WaitForLaunch.attempts(10), 10);
  }

  // --- Against a real socket -----------------------------------------------
  //
  // Everything above is pure. These drive the client against a WebSocket
  // server that answers the way the relay does, because the failure this whole
  // module exists to fix — page commands sent on a browser-level socket coming
  // back as "'Page.navigate' wasn't found" — cannot be caught by inspecting a
  // JSON value. It only shows up when something actually answers.

  /// What the fake relay observed.
  #[derive(Debug, Default)]
  struct RelayLog {
    /// The credential the client presented on the upgrade.
    authorization: Option<String>,
    /// Every message the client sent, in order.
    received: Vec<Value>,
  }

  /// How the fake relay should behave once a client connects.
  #[derive(Clone, Copy, PartialEq, Eq)]
  enum RelayBehaviour {
    /// Answer the attach handshake, then echo every command back.
    Cooperative,
    /// Hang up the way a session that is not yet up does.
    RefuseAsNotDrivable,
    /// Answer the navigation, then drop the socket before the load event,
    /// the way the remote endpoint does when its browser dies mid-navigation.
    DropAfterNavigateReply,
    /// Drop the socket without answering the navigation.
    DropBeforeNavigateReply,
    /// Answer the navigation with a CDP error object.
    AnswerNavigateWithError,
    /// Answer commands but never emit the load event, so the wait expires.
    NeverLoadEvent,
  }

  /// The CDP session id the fake relay hands out for a flat attach.
  const FAKE_CDP_SESSION: &str = "CDP-SESSION-1";

  /// A stand-in for the remote endpoint bridged onto a browser-level socket.
  ///
  /// Answers `Target.getTargets` and `Target.attachToTarget` exactly as a real
  /// browser endpoint does, then echoes each command back so the test can read
  /// what was actually on the wire.
  //
  // The large-Err allow is forced by tungstenite's server-callback signature:
  // its `ErrorResponse` is a full `http::Response`, and the callback is the
  // only place the upgrade request's headers are visible.
  #[allow(clippy::result_large_err)]
  async fn fake_relay(behaviour: RelayBehaviour) -> (String, tokio::task::JoinHandle<RelayLog>) {
    use futures_util::sink::SinkExt;
    use futures_util::stream::StreamExt;
    use tokio_tungstenite::tungstenite::protocol::frame::coding::CloseCode;
    use tokio_tungstenite::tungstenite::protocol::CloseFrame;

    let listener = tokio::net::TcpListener::bind("127.0.0.1:0")
      .await
      .expect("the fake relay must bind");
    let port = listener.local_addr().expect("a bound port").port();

    let handle = tokio::spawn(async move {
      let mut log = RelayLog::default();
      let Ok((socket, _)) = listener.accept().await else {
        return log;
      };

      let seen = std::sync::Arc::new(std::sync::Mutex::new(None::<String>));
      let captured = seen.clone();
      let Ok(mut stream) = tokio_tungstenite::accept_hdr_async(
        socket,
        |request: &WsRequest,
         response: tokio_tungstenite::tungstenite::handshake::server::Response| {
          *captured.lock().unwrap() = request
            .headers()
            .get("authorization")
            .and_then(|value| value.to_str().ok())
            .map(str::to_string);
          Ok(response)
        },
      )
      .await
      else {
        return log;
      };
      log.authorization = seen.lock().unwrap().clone();

      if behaviour == RelayBehaviour::RefuseAsNotDrivable {
        let _ = stream
          .close(Some(CloseFrame {
            code: CloseCode::Library(1013),
            reason: "session is provisioning, not drivable".into(),
          }))
          .await;
        return log;
      }

      while let Some(Ok(message)) = stream.next().await {
        let Message::Text(text) = message else {
          continue;
        };
        let Ok(request) = serde_json::from_str::<Value>(&text) else {
          continue;
        };
        log.received.push(request.clone());

        let method = request.get("method").and_then(Value::as_str).unwrap_or("");

        // A reply dropped mid-flight must not look like the command answered.
        if behaviour == RelayBehaviour::DropBeforeNavigateReply && method == "Page.navigate" {
          break;
        }

        let id = request.get("id").cloned().unwrap_or(Value::Null);
        let reply = match method {
          "Target.getTargets" => serde_json::json!({
            "id": id,
            "result": { "targetInfos": [
              { "targetId": "page-1", "type": "page", "url": "https://example.com/" }
            ]}
          }),
          "Target.attachToTarget" => serde_json::json!({
            "id": id,
            "result": { "sessionId": FAKE_CDP_SESSION }
          }),
          "Page.navigate" if behaviour == RelayBehaviour::AnswerNavigateWithError => {
            serde_json::json!({
              "id": id,
              "sessionId": request.get("sessionId").cloned().unwrap_or(Value::Null),
              "error": { "code": -32000, "message": "fake navigation error" }
            })
          }
          // Everything else is handed straight back, so the test can assert on
          // the exact frame the client put on the wire.
          _ => serde_json::json!({
            "id": id,
            "sessionId": request.get("sessionId").cloned().unwrap_or(Value::Null),
            "result": { "echo": request }
          }),
        };
        if stream
          .send(Message::Text(reply.to_string().into()))
          .await
          .is_err()
        {
          break;
        }

        // The browser died mid-navigation: drop the socket without a close
        // frame, the way the remote endpoint does when the browser behind it
        // goes away. The command's reply is already in the client's hands.
        if behaviour == RelayBehaviour::DropAfterNavigateReply && method == "Page.navigate" {
          break;
        }

        // A real browser follows a navigation with the load event, flattened
        // onto the same socket. Emitting it here is what proves the wait
        // actually terminates on the event rather than on its timeout.
        if behaviour != RelayBehaviour::NeverLoadEvent && method == "Page.navigate" {
          let loaded = serde_json::json!({
            "method": "Page.loadEventFired",
            "sessionId": request.get("sessionId").cloned().unwrap_or(Value::Null),
            "params": { "timestamp": 1.0 }
          });
          if stream
            .send(Message::Text(loaded.to_string().into()))
            .await
            .is_err()
          {
            break;
          }
        }
      }
      log
    });

    (format!("ws://127.0.0.1:{port}"), handle)
  }

  #[tokio::test]
  async fn a_relayed_page_command_is_attached_and_stamped_with_its_session() {
    // This is the whole feature. The remote endpoint exposes
    // /devtools/browser/<id>, so without the flat attach and the sessionId
    // stamp every existing tool answers "'Page.navigate' wasn't found" and a
    // paid remote session cannot be used for anything.
    let (ws_url, server) = fake_relay(RelayBehaviour::Cooperative).await;
    let target = CdpTarget::Remote {
      ws_url,
      bearer: "user-access-token".to_string(),
      session_id: "sess-1".to_string(),
    };

    let result = run_command(
      &target,
      "Page.navigate",
      serde_json::json!({ "url": "https://example.com" }),
    )
    .await
    .expect("a relayed navigate must succeed");

    assert_eq!(result["echo"]["method"], "Page.navigate");
    assert_eq!(result["echo"]["sessionId"], FAKE_CDP_SESSION);
    assert_eq!(result["echo"]["params"]["url"], "https://example.com");

    let log = server.await.expect("the fake relay must finish");
    assert_eq!(
      log.authorization.as_deref(),
      Some("Bearer user-access-token")
    );
    let methods: Vec<&str> = log
      .received
      .iter()
      .filter_map(|m| m.get("method").and_then(Value::as_str))
      .collect();
    assert_eq!(
      methods,
      vec![
        "Target.getTargets",
        "Target.attachToTarget",
        "Page.navigate"
      ]
    );
    // The handshake runs on the BROWSER session and must not be addressed to a
    // page, or the browser answers it with "no such session".
    assert!(log.received[0].get("sessionId").is_none());
    assert!(log.received[1].get("sessionId").is_none());
  }

  #[tokio::test]
  async fn a_relayed_navigation_waits_for_the_page_to_load() {
    // The load wait shares one implementation with the local arm, so a
    // flattened event that failed to match here would strand every navigate
    // for its full timeout.
    let (ws_url, server) = fake_relay(RelayBehaviour::Cooperative).await;
    let target = CdpTarget::Remote {
      ws_url,
      bearer: "t".to_string(),
      session_id: "sess-1".to_string(),
    };

    let started = std::time::Instant::now();
    navigate(&target, "https://example.com", 30)
      .await
      .expect("a relayed navigate must resolve");
    // It must return on the load event, not by outliving the timeout: a client
    // that always waits the full budget turns every navigation into a stall.
    assert!(
      started.elapsed() < Duration::from_secs(10),
      "navigate waited out its timeout instead of matching the load event"
    );

    let log = server.await.expect("the fake relay must finish");
    let methods: Vec<&str> = log
      .received
      .iter()
      .filter_map(|m| m.get("method").and_then(Value::as_str))
      .collect();
    assert!(methods.contains(&"Page.enable"));
    assert!(methods.contains(&"Page.navigate"));
    // Every page-domain message must carry the session, not just the command.
    for message in &log.received {
      let method = message.get("method").and_then(Value::as_str).unwrap_or("");
      if method.starts_with("Page.") {
        assert_eq!(
          message.get("sessionId").and_then(Value::as_str),
          Some(FAKE_CDP_SESSION),
          "{method} was not addressed to the attached page"
        );
      }
    }
  }

  #[tokio::test]
  async fn a_session_that_is_not_up_yet_is_reported_as_such_not_as_a_broken_one() {
    // 1013 means "come back when it is live". Surfacing it as a
    // transport failure would send an automation client into a retry loop
    // against a session that is doing exactly what it should.
    let (ws_url, _server) = fake_relay(RelayBehaviour::RefuseAsNotDrivable).await;
    let target = CdpTarget::Remote {
      ws_url,
      bearer: "t".to_string(),
      session_id: "sess-1".to_string(),
    };

    let error = run_command(&target, "Page.navigate", serde_json::json!({}))
      .await
      .expect_err("a refused session must not look like a success");
    assert!(
      matches!(error, CdpError::NotDrivable(_)),
      "expected NotDrivable, got {error:?}"
    );
  }

  #[tokio::test]
  async fn a_kept_socket_drops_late_replies_and_only_a_stateless_one_is_kept() {
    let (ws_url, _server) = fake_relay(RelayBehaviour::Cooperative).await;
    let mut connection = CdpTarget::Local { ws_url }.connect().await.unwrap();
    // A reply nobody waits for any more, as after a command that timed out.
    connection
      .send_command(1, "Runtime.evaluate", serde_json::json!({}))
      .await
      .unwrap();
    tokio::time::sleep(Duration::from_millis(100)).await;
    assert!(connection.drain());
    assert!(
      connection
        .await_reply(1, Duration::from_millis(200))
        .await
        .is_err(),
      "the late reply is dropped"
    );
    assert!(connection.fit_for_pool());
    assert!(connection.drove_at.is_some(), "a script acts on the page");
    connection
      .send_command(2, "Fetch.enable", serde_json::json!({}))
      .await
      .unwrap();
    assert!(
      !connection.fit_for_pool(),
      "request interception stays on the session"
    );
  }

  #[tokio::test]
  async fn a_kept_socket_whose_browser_hung_up_is_not_reused() {
    let (ws_url, server) = fake_relay(RelayBehaviour::DropBeforeNavigateReply).await;
    let mut connection = CdpTarget::Local { ws_url }.connect().await.unwrap();
    connection
      .send_command(
        1,
        "Page.navigate",
        serde_json::json!({ "url": "about:blank" }),
      )
      .await
      .unwrap();
    server.await.unwrap();
    tokio::time::sleep(Duration::from_millis(100)).await;
    assert!(!connection.drain());
  }

  #[tokio::test]
  async fn a_local_command_skips_the_attach_and_carries_no_session() {
    // The local arm talks to a PAGE socket. Sending it a sessionId, or making
    // it pay for an attach handshake it does not need, would be a regression
    // in the path that already worked.
    let (ws_url, server) = fake_relay(RelayBehaviour::Cooperative).await;
    let target = CdpTarget::Local { ws_url };

    let result = run_command(
      &target,
      "Runtime.evaluate",
      serde_json::json!({ "expression": "1" }),
    )
    .await
    .expect("a local command must succeed");
    assert_eq!(result["echo"]["method"], "Runtime.evaluate");

    let log = server.await.expect("the fake relay must finish");
    let methods: Vec<&str> = log
      .received
      .iter()
      .filter_map(|m| m.get("method").and_then(Value::as_str))
      .collect();
    assert_eq!(methods, vec!["Runtime.evaluate"]);
    assert!(log.received[0].get("sessionId").is_none());
  }

  #[tokio::test]
  async fn a_navigation_result_survives_a_connection_dropped_before_the_load_event() {
    // The race this fix targets: a fast navigation can kill the connection
    // between the command reply and the load event. The browser already
    // accepted the navigation, so the reply is the answer — losing the socket
    // afterwards must not turn the answered command into a failure.
    let (ws_url, server) = fake_relay(RelayBehaviour::DropAfterNavigateReply).await;
    let target = CdpTarget::Local { ws_url };

    navigate(&target, "https://example.com", 30)
      .await
      .expect("an answered navigation must survive a dropped connection");

    let _log = server.await.expect("the fake relay must finish");
  }

  #[tokio::test]
  async fn a_connection_dropped_before_the_reply_is_still_reported_as_a_failure() {
    // The flip side of the race: if the socket dies before the command
    // answered, there is nothing to prefer — the navigation may never have
    // happened, so the call must still fail.
    let (ws_url, server) = fake_relay(RelayBehaviour::DropBeforeNavigateReply).await;
    let target = CdpTarget::Local { ws_url };

    let error = navigate(&target, "https://example.com", 30)
      .await
      .expect_err("a navigation that never answered must not look like a success");
    assert!(
      matches!(error, CdpError::Transport(_)),
      "expected Transport, got {error:?}"
    );

    let _log = server.await.expect("the fake relay must finish");
  }

  #[tokio::test]
  async fn a_navigation_error_from_the_browser_is_still_reported() {
    // A CDP error object is the browser saying no — that answer must not be
    // swallowed by the load wait.
    let (ws_url, server) = fake_relay(RelayBehaviour::AnswerNavigateWithError).await;
    let target = CdpTarget::Local { ws_url };

    let error = navigate(&target, "https://example.com", 30)
      .await
      .expect_err("a CDP error reply must surface as a failure");
    assert!(
      matches!(error, CdpError::Protocol(_)),
      "expected Protocol, got {error:?}"
    );

    let _log = server.await.expect("the fake relay must finish");
  }

  #[tokio::test]
  async fn a_navigation_without_a_load_event_returns_the_command_result() {
    // When nothing navigates there is no load event; the wait expires and the
    // command's own result is the answer, not a failure.
    let (ws_url, server) = fake_relay(RelayBehaviour::NeverLoadEvent).await;
    let target = CdpTarget::Local { ws_url };

    let started = std::time::Instant::now();
    navigate(&target, "https://example.com", 1)
      .await
      .expect("an answered command with no load event must still resolve");
    assert!(
      started.elapsed() >= Duration::from_secs(1),
      "the wait must run to its deadline when no load event arrives"
    );

    let _log = server.await.expect("the fake relay must finish");
  }
}
