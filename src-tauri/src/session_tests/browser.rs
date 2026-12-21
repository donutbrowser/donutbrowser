//! One browser a run drives: a browser-level DevTools socket, the allowlist
//! guard on it, and the page the steps act on.
//!
//! The guard auto-attaches to every page, frame and worker the browser
//! opens, pauses each new one until request interception (`Fetch.enable`)
//! is on, and then answers every paused request: allowed requests continue,
//! all others fail as blocked by the client and are recorded. Redirect hops
//! pause too, so a redirect is judged by where it goes.

use super::allowlist::{decide_request, Allowlist, Decision};
use super::model::{now_ms, ObservedCookie, Violation};
use futures_util::{SinkExt, StreamExt};
use serde_json::{json, Value};
use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, AtomicI64, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;
use tokio::sync::{broadcast, mpsc, oneshot, Notify};
use tokio_tungstenite::tungstenite::Message;

const CALL_TIMEOUT: Duration = Duration::from_secs(30);
const LOAD_TIMEOUT: Duration = Duration::from_secs(30);
/// How long a click has to start a navigation before it counts as one that
/// does not navigate.
const NAVIGATION_START_WINDOW: Duration = Duration::from_millis(1000);

pub fn browser_failed(detail: impl std::fmt::Display) -> String {
  crate::backend_error_with_detail("SESSION_TEST_BROWSER_FAILED", detail)
}

#[derive(Debug, Clone)]
pub struct CdpEvent {
  pub session_id: Option<String>,
  pub method: String,
  pub params: Value,
}

type Pending = Arc<Mutex<HashMap<u64, oneshot::Sender<Result<Value, String>>>>>;

/// A multiplexed DevTools connection: many sessions over one socket.
pub struct Cdp {
  out: mpsc::UnboundedSender<String>,
  pending: Pending,
  next_id: AtomicU64,
  events: broadcast::Sender<CdpEvent>,
  closed: Arc<AtomicBool>,
  tasks: Vec<tokio::task::JoinHandle<()>>,
}

impl Drop for Cdp {
  fn drop(&mut self) {
    for task in &self.tasks {
      task.abort();
    }
  }
}

impl Cdp {
  /// Connect, and return the connection with a channel that receives every
  /// event in order, without loss.
  pub async fn connect(
    ws_url: &str,
  ) -> Result<(Arc<Cdp>, mpsc::UnboundedReceiver<CdpEvent>), String> {
    let (socket, _) = tokio::time::timeout(
      Duration::from_secs(10),
      tokio_tungstenite::connect_async(ws_url),
    )
    .await
    .map_err(|_| browser_failed("DevTools connect timed out"))?
    .map_err(browser_failed)?;
    let (mut sink, mut stream) = socket.split();
    let (out, mut out_rx) = mpsc::unbounded_channel::<String>();
    let (all_tx, all_rx) = mpsc::unbounded_channel::<CdpEvent>();
    let (events, _) = broadcast::channel(1024);
    let pending: Pending = Arc::new(Mutex::new(HashMap::new()));
    let closed = Arc::new(AtomicBool::new(false));

    let writer = tokio::spawn(async move {
      while let Some(text) = out_rx.recv().await {
        if sink.send(Message::Text(text.into())).await.is_err() {
          break;
        }
      }
      let _ = sink.close().await;
    });
    let reader = {
      let pending = pending.clone();
      let events = events.clone();
      let closed = closed.clone();
      tokio::spawn(async move {
        while let Some(message) = stream.next().await {
          let text = match message {
            Ok(Message::Text(text)) => text.to_string(),
            Ok(Message::Close(_)) | Err(_) => break,
            Ok(_) => continue,
          };
          let Ok(frame) = serde_json::from_str::<Value>(&text) else {
            continue;
          };
          if let Some(id) = frame.get("id").and_then(Value::as_u64) {
            let waiter = pending
              .lock()
              .unwrap_or_else(|p| p.into_inner())
              .remove(&id);
            if let Some(waiter) = waiter {
              let result = match frame.get("error") {
                Some(error) => Err(
                  error
                    .get("message")
                    .and_then(Value::as_str)
                    .unwrap_or("CDP error")
                    .to_string(),
                ),
                None => Ok(frame.get("result").cloned().unwrap_or(Value::Null)),
              };
              let _ = waiter.send(result);
            }
          } else if let Some(method) = frame.get("method").and_then(Value::as_str) {
            let event = CdpEvent {
              session_id: frame
                .get("sessionId")
                .and_then(Value::as_str)
                .map(str::to_string),
              method: method.to_string(),
              params: frame.get("params").cloned().unwrap_or(Value::Null),
            };
            let _ = all_tx.send(event.clone());
            let _ = events.send(event);
          }
        }
        closed.store(true, Ordering::SeqCst);
        for (_, waiter) in pending.lock().unwrap_or_else(|p| p.into_inner()).drain() {
          let _ = waiter.send(Err("DevTools connection closed".into()));
        }
      })
    };
    Ok((
      Arc::new(Cdp {
        out,
        pending,
        next_id: AtomicU64::new(1),
        events,
        closed,
        tasks: vec![reader, writer],
      }),
      all_rx,
    ))
  }

  pub fn subscribe(&self) -> broadcast::Receiver<CdpEvent> {
    self.events.subscribe()
  }

  pub fn is_closed(&self) -> bool {
    self.closed.load(Ordering::SeqCst)
  }

  pub async fn call(
    &self,
    session: Option<&str>,
    method: &str,
    params: Value,
  ) -> Result<Value, String> {
    if self.is_closed() {
      return Err("DevTools connection closed".into());
    }
    let id = self.next_id.fetch_add(1, Ordering::SeqCst);
    let mut frame = json!({ "id": id, "method": method, "params": params });
    if let Some(session) = session {
      frame["sessionId"] = Value::from(session);
    }
    let (tx, rx) = oneshot::channel();
    self
      .pending
      .lock()
      .unwrap_or_else(|p| p.into_inner())
      .insert(id, tx);
    if self.out.send(frame.to_string()).is_err() {
      self
        .pending
        .lock()
        .unwrap_or_else(|p| p.into_inner())
        .remove(&id);
      return Err("DevTools connection closed".into());
    }
    match tokio::time::timeout(CALL_TIMEOUT, rx).await {
      Ok(Ok(result)) => result,
      Ok(Err(_)) => Err("DevTools connection closed".into()),
      Err(_) => {
        self
          .pending
          .lock()
          .unwrap_or_else(|p| p.into_inner())
          .remove(&id);
        Err(format!("{method} timed out"))
      }
    }
  }
}

/// Where violations go and which step is running, shared by every browser a
/// profile's run opens (the isolation check opens a second one).
#[derive(Clone, Default)]
pub struct Recorder {
  pub violations: Arc<Mutex<Vec<Violation>>>,
  step: Arc<AtomicI64>,
}

impl Recorder {
  pub fn new() -> Self {
    Self {
      violations: Arc::new(Mutex::new(Vec::new())),
      step: Arc::new(AtomicI64::new(-1)),
    }
  }

  pub fn set_step(&self, index: Option<usize>) {
    self
      .step
      .store(index.map_or(-1, |i| i as i64), Ordering::SeqCst);
  }

  pub fn count(&self) -> usize {
    self
      .violations
      .lock()
      .unwrap_or_else(|p| p.into_inner())
      .len()
  }

  pub fn take(&self) -> Vec<Violation> {
    self
      .violations
      .lock()
      .unwrap_or_else(|p| p.into_inner())
      .clone()
  }

  fn record(&self, violation: Violation) {
    self
      .violations
      .lock()
      .unwrap_or_else(|p| p.into_inner())
      .push(violation);
  }

  fn step(&self) -> Option<usize> {
    usize::try_from(self.step.load(Ordering::SeqCst)).ok()
  }
}

#[derive(Default)]
struct GuardState {
  /// Page sessions with interception on: (target id, session id).
  pages: Vec<(String, String)>,
  /// A page or frame whose requests could not be intercepted.
  broken: bool,
}

/// The allowlist on one browser.
struct Guard {
  state: Arc<Mutex<GuardState>>,
  ready: Arc<Notify>,
  task: tokio::task::JoinHandle<()>,
}

impl Drop for Guard {
  fn drop(&mut self) {
    self.task.abort();
  }
}

const GUARDED_TYPES: [&str; 5] = [
  "page",
  "iframe",
  "worker",
  "shared_worker",
  "service_worker",
];

async fn on_attached(
  cdp: Arc<Cdp>,
  state: Arc<Mutex<GuardState>>,
  ready: Arc<Notify>,
  params: Value,
) {
  let Some(session) = params["sessionId"].as_str().map(str::to_string) else {
    return;
  };
  let kind = params["targetInfo"]["type"]
    .as_str()
    .unwrap_or_default()
    .to_string();
  let target_id = params["targetInfo"]["targetId"]
    .as_str()
    .unwrap_or_default()
    .to_string();
  let frame_like = kind == "page" || kind == "iframe";
  if GUARDED_TYPES.contains(&kind.as_str()) {
    let enabled = cdp
      .call(
        Some(&session),
        "Fetch.enable",
        json!({ "patterns": [{ "urlPattern": "*", "requestStage": "Request" }] }),
      )
      .await;
    if let Err(e) = enabled {
      if frame_like {
        log::warn!("Session test request interception failed type={kind} err=\"{e}\"");
        state.lock().unwrap_or_else(|p| p.into_inner()).broken = true;
        ready.notify_waiters();
      } else {
        log::debug!("Session test worker interception unavailable type={kind} err=\"{e}\"");
      }
    }
    if frame_like {
      let _ = cdp
        .call(
          Some(&session),
          "Target.setAutoAttach",
          json!({ "autoAttach": true, "waitForDebuggerOnStart": true, "flatten": true }),
        )
        .await;
    }
  }
  if params["waitingForDebugger"].as_bool() == Some(true) {
    let _ = cdp
      .call(Some(&session), "Runtime.runIfWaitingForDebugger", json!({}))
      .await;
  }
  if kind == "page" {
    state
      .lock()
      .unwrap_or_else(|p| p.into_inner())
      .pages
      .push((target_id, session));
    ready.notify_waiters();
  }
}

async fn on_paused(cdp: Arc<Cdp>, allowlist: Arc<Allowlist>, recorder: Recorder, event: CdpEvent) {
  let Some(session) = event.session_id else {
    return;
  };
  let params = event.params;
  let Some(request_id) = params["requestId"].as_str().map(str::to_string) else {
    return;
  };
  let url = params["request"]["url"].as_str().unwrap_or_default();
  let redirected_from = params["redirectedRequestId"].as_str();
  let (decision, redirect) = decide_request(&allowlist, url, redirected_from);
  match decision {
    Decision::Allow => {
      let _ = cdp
        .call(
          Some(&session),
          "Fetch.continueRequest",
          json!({ "requestId": request_id }),
        )
        .await;
    }
    Decision::Block {
      reason,
      host,
      scheme,
      port,
    } => {
      recorder.record(Violation {
        host,
        scheme,
        port,
        reason,
        redirect,
        resource_type: params["resourceType"]
          .as_str()
          .unwrap_or("Other")
          .to_string(),
        step: recorder.step(),
        at: now_ms(),
      });
      let _ = cdp
        .call(
          Some(&session),
          "Fetch.failRequest",
          json!({ "requestId": request_id, "errorReason": "BlockedByClient" }),
        )
        .await;
    }
  }
}

impl Guard {
  async fn install(
    cdp: Arc<Cdp>,
    mut events: mpsc::UnboundedReceiver<CdpEvent>,
    allowlist: Arc<Allowlist>,
    recorder: Recorder,
  ) -> Result<Guard, String> {
    let state = Arc::new(Mutex::new(GuardState::default()));
    let ready = Arc::new(Notify::new());
    let task = {
      let cdp = cdp.clone();
      let state = state.clone();
      let ready = ready.clone();
      tokio::spawn(async move {
        while let Some(event) = events.recv().await {
          match event.method.as_str() {
            "Target.attachedToTarget" => {
              tokio::spawn(on_attached(
                cdp.clone(),
                state.clone(),
                ready.clone(),
                event.params,
              ));
            }
            "Target.detachedFromTarget" => {
              if let Some(session) = event.params["sessionId"].as_str() {
                state
                  .lock()
                  .unwrap_or_else(|p| p.into_inner())
                  .pages
                  .retain(|(_, s)| s != session);
              }
            }
            "Fetch.requestPaused" => {
              tokio::spawn(on_paused(
                cdp.clone(),
                allowlist.clone(),
                recorder.clone(),
                event,
              ));
            }
            _ => {}
          }
        }
      })
    };
    cdp
      .call(
        None,
        "Target.setAutoAttach",
        json!({ "autoAttach": true, "waitForDebuggerOnStart": true, "flatten": true }),
      )
      .await
      .map_err(browser_failed)?;
    Ok(Guard { state, ready, task })
  }

  fn is_broken(&self) -> bool {
    self.state.lock().unwrap_or_else(|p| p.into_inner()).broken
  }

  fn first_page(&self) -> Option<(String, String)> {
    self
      .state
      .lock()
      .unwrap_or_else(|p| p.into_inner())
      .pages
      .first()
      .cloned()
  }

  /// A page session with interception on, waiting up to `limit`.
  async fn page(&self, limit: Duration) -> Option<(String, String)> {
    let deadline = tokio::time::Instant::now() + limit;
    loop {
      let notified = self.ready.notified();
      tokio::pin!(notified);
      notified.as_mut().enable();
      if let Some(page) = self.first_page() {
        return Some(page);
      }
      if tokio::time::timeout_at(deadline, notified).await.is_err() {
        return self.first_page();
      }
    }
  }
}

fn devtools_http() -> reqwest::Client {
  reqwest::Client::builder()
    .no_proxy()
    .timeout(Duration::from_secs(2))
    .build()
    .unwrap_or_default()
}

/// The browser-level socket of the DevTools endpoint on `port`.
pub async fn browser_socket(port: u16) -> Result<String, String> {
  let http = devtools_http();
  let mut last = String::new();
  for _ in 0..50 {
    match http
      .get(format!("http://127.0.0.1:{port}/json/version"))
      .send()
      .await
    {
      Ok(response) => match response.json::<Value>().await {
        Ok(version) => {
          if let Some(ws) = version["webSocketDebuggerUrl"].as_str() {
            return Ok(ws.to_string());
          }
        }
        Err(e) => last = e.to_string(),
      },
      Err(e) => last = e.to_string(),
    }
    tokio::time::sleep(Duration::from_millis(200)).await;
  }
  Err(browser_failed(format!(
    "DevTools endpoint unavailable: {last}"
  )))
}

/// How a navigation ended.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Loaded {
  Done,
  /// The browser refused it (`net::ERR_*`).
  Failed(String),
  TimedOut,
}

/// A connected, guarded browser and the page the steps act on.
pub struct Browser {
  pub cdp: Arc<Cdp>,
  guard: Guard,
  page: String,
  main_frame: String,
}

impl Browser {
  pub async fn connect(
    port: u16,
    allowlist: Arc<Allowlist>,
    recorder: Recorder,
  ) -> Result<Browser, String> {
    let ws = browser_socket(port).await?;
    let (cdp, events) = Cdp::connect(&ws).await?;
    let guard = Guard::install(cdp.clone(), events, allowlist, recorder).await?;
    let mut page = guard.page(Duration::from_secs(3)).await;
    if page.is_none() {
      cdp
        .call(None, "Target.createTarget", json!({ "url": "about:blank" }))
        .await
        .map_err(browser_failed)?;
      page = guard.page(Duration::from_secs(10)).await;
    }
    if guard.is_broken() {
      return Err(browser_failed("request interception could not be enabled"));
    }
    let (target_id, page) = page.ok_or_else(|| browser_failed("no page to drive"))?;
    cdp
      .call(Some(&page), "Page.enable", json!({}))
      .await
      .map_err(browser_failed)?;
    let main_frame = cdp
      .call(Some(&page), "Page.getFrameTree", json!({}))
      .await
      .ok()
      .and_then(|tree| {
        tree["frameTree"]["frame"]["id"]
          .as_str()
          .map(str::to_string)
      })
      .unwrap_or(target_id);
    Ok(Browser {
      cdp,
      guard,
      page,
      main_frame,
    })
  }

  pub fn interception_broken(&self) -> bool {
    self.guard.is_broken()
  }

  pub async fn page_call(&self, method: &str, params: Value) -> Result<Value, String> {
    self.cdp.call(Some(&self.page), method, params).await
  }

  /// Evaluate an expression in the page and return its value.
  pub async fn evaluate(&self, expression: &str) -> Result<Value, String> {
    let reply = self
      .page_call(
        "Runtime.evaluate",
        json!({ "expression": expression, "returnByValue": true, "awaitPromise": true }),
      )
      .await?;
    if reply.get("exceptionDetails").is_some() {
      return Err("script error".into());
    }
    Ok(reply["result"]["value"].clone())
  }

  async fn wait_for_load(
    &self,
    events: &mut broadcast::Receiver<CdpEvent>,
    limit: Duration,
  ) -> Loaded {
    let deadline = tokio::time::Instant::now() + limit;
    loop {
      match tokio::time::timeout_at(deadline, events.recv()).await {
        Err(_) => return Loaded::TimedOut,
        Ok(Err(broadcast::error::RecvError::Lagged(_))) => continue,
        Ok(Err(_)) => return Loaded::Failed("DevTools connection closed".into()),
        Ok(Ok(event)) => {
          if event.session_id.as_deref() == Some(self.page.as_str())
            && event.method == "Page.loadEventFired"
          {
            return Loaded::Done;
          }
        }
      }
    }
  }

  pub async fn navigate(&self, url: &str) -> Result<Loaded, String> {
    let mut events = self.cdp.subscribe();
    let reply = self
      .page_call("Page.navigate", json!({ "url": url }))
      .await?;
    if let Some(error) = reply["errorText"].as_str().filter(|e| !e.is_empty()) {
      return Ok(Loaded::Failed(error.to_string()));
    }
    // A same-document navigation (a #fragment) fires no load event.
    if reply.get("loaderId").is_none() {
      return Ok(Loaded::Done);
    }
    Ok(self.wait_for_load(&mut events, LOAD_TIMEOUT).await)
  }

  /// Run `expression` (an action such as a click), then wait for the load
  /// of the navigation it started, if it started one.
  pub async fn act(&self, expression: &str) -> Result<(Value, Loaded), String> {
    let mut events = self.cdp.subscribe();
    let value = self.evaluate(expression).await?;
    let window_end = tokio::time::Instant::now() + NAVIGATION_START_WINDOW;
    loop {
      match tokio::time::timeout_at(window_end, events.recv()).await {
        Err(_) => return Ok((value, Loaded::Done)),
        Ok(Err(broadcast::error::RecvError::Lagged(_))) => continue,
        Ok(Err(_)) => return Ok((value, Loaded::Failed("DevTools connection closed".into()))),
        Ok(Ok(event)) => {
          if event.session_id.as_deref() != Some(self.page.as_str()) {
            continue;
          }
          match event.method.as_str() {
            "Page.loadEventFired" => return Ok((value, Loaded::Done)),
            "Page.frameStartedLoading" | "Page.frameRequestedNavigation"
              if event.params["frameId"].as_str() == Some(self.main_frame.as_str()) =>
            {
              return Ok((value, self.wait_for_load(&mut events, LOAD_TIMEOUT).await));
            }
            _ => {}
          }
        }
      }
    }
  }

  /// Every cookie in the browser, as names and attributes.
  pub async fn cookies(&self) -> Result<Vec<ObservedCookie>, String> {
    let reply = self.cdp.call(None, "Storage.getCookies", json!({})).await?;
    let now = now_ms() as f64 / 1000.0;
    Ok(
      reply["cookies"]
        .as_array()
        .map(|cookies| {
          cookies
            .iter()
            .filter_map(|cookie| ObservedCookie::from_cdp(cookie, now))
            .collect()
        })
        .unwrap_or_default(),
    )
  }

  /// The cookie names the page's script can read. Only names leave the page.
  pub async fn script_cookie_names(&self) -> Result<Vec<String>, String> {
    let value = self
      .evaluate("document.cookie.split(';').map((c) => c.trim().split('=')[0]).filter(Boolean)")
      .await?;
    Ok(
      value
        .as_array()
        .map(|names| {
          names
            .iter()
            .filter_map(|n| n.as_str().map(str::to_string))
            .collect()
        })
        .unwrap_or_default(),
    )
  }

  pub async fn delete_cookie(&self, cookie: &ObservedCookie) -> Result<(), String> {
    self
      .page_call(
        "Network.deleteCookies",
        json!({ "name": cookie.name, "domain": cookie.domain, "path": cookie.path }),
      )
      .await
      .map(|_| ())
  }

  pub async fn close(self) {
    drop(self.guard);
  }
}
