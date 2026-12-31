//! The connection to one running browser that brings its live picture
//! (`Page.startScreencast`). A recording makes the browser copy each frame it
//! draws, so a tile starts one, takes its first picture and stops it again. A
//! page that stands still gets its turn less often, and its picture is not sent
//! again. Only the large window of a person who works in it is recorded without
//! a stop, and there a late acknowledgement is the rate limit.
//!
//! A website must not be able to notice it. A browser keeps a page awake that
//! is being recorded, so only the tab in front of a window the person sees is
//! ever recorded ([`Plan::capture`]). Whether it still is gets checked again
//! right before each picture ([`Live::is_in_sight`]). Tabs are followed with events of the browser. No
//! script runs in a page, and `Page.enable` is not sent: a session that has it
//! answers the page's open dialog when it leaves.

use std::sync::LazyLock;
use std::time::Duration;

use base64::Engine;
use serde_json::{json, Value};
use tokio::sync::{mpsc, watch};
use tokio::time::Instant;

use super::input::LiveInput;
use super::pictures::{self, Picture};
use super::sight::Window;
use crate::cdp_target::{CdpConnection, CdpTarget};
use crate::profile::BrowserProfile;

const QUALITY: u8 = 65;
/// Pictures closer together than this come from one recording, when the page
/// is awake anyway.
const SINGLE_FROM: Duration = Duration::from_millis(100);
/// The longest wait for the next look at a page that stands still.
const STILL_LONGEST: Duration = Duration::from_secs(3);
/// How old the list of windows may be when a picture is taken.
const SIGHT_AGE: Duration = Duration::from_millis(100);
/// How long to wait before a page that was out of sight is tried again.
const ENTER_AGAIN: Duration = Duration::from_millis(500);
/// A tab list right after a tab opened can still name the old one first.
const TAB_SETTLE: Duration = Duration::from_millis(250);
/// Without a new picture for this long after one was allowed, a page recorded
/// without a stop stands still, and its last state may not have been sent.
const MOTION_ENDED: Duration = Duration::from_millis(800);
/// How often the tab in front is asked for where no window title tells that it
/// changed.
const TAB_CHECK: Duration = Duration::from_secs(1);
const COMMAND_WAIT: Duration = Duration::from_secs(10);
/// The host of a cloud session's page is asked for at most this often.
const HOST_EVERY: Duration = Duration::from_secs(3);

static TAB_LISTS: LazyLock<reqwest::Client> = LazyLock::new(|| {
  reqwest::Client::builder()
    .no_proxy()
    .timeout(Duration::from_secs(3))
    .build()
    .unwrap_or_default()
});

/// What the scheduler wants from a watcher now.
#[derive(Debug, Clone, PartialEq)]
pub struct Plan {
  /// Whether a picture may be taken at all.
  pub capture: bool,
  pub width: u32,
  pub height: u32,
  pub interval: Duration,
  /// The process whose window must be in sight at each picture. `None` for a
  /// page that is awake whether or not anybody sees it.
  pub guard: Option<u32>,
  /// Follow the tab an agent works in, not the one in front.
  pub agent: bool,
  /// The titles of the browser's windows, where the system tells them.
  pub titles: Vec<String>,
}

impl Plan {
  /// Whether each picture gets a recording of its own.
  fn single(&self) -> bool {
    self.guard.is_some() || self.interval >= SINGLE_FROM
  }

  /// The wait after `still` looks in a row that showed nothing new.
  fn wait(&self, still: u32) -> Duration {
    self
      .interval
      .saturating_mul(1 << still.min(5))
      .min(self.interval.max(STILL_LONGEST))
  }
}

struct Tab {
  id: String,
  title: String,
  host: String,
}

/// The state of one connection.
struct Live {
  profile_id: String,
  /// The DevTools port of a browser on this device.
  port: Option<u16>,
  connection: CdpConnection,
  /// A relayed connection is already on its page.
  relayed: bool,
  next_id: u64,
  tab: Option<Tab>,
  /// Another tab may be in front since this was last cleared.
  tabs_changed: bool,
  session: Option<String>,
  casting: Option<(u32, u32)>,
  /// Set between two pictures of a moving page: when to record the next.
  resume_at: Option<Instant>,
  /// The page's size in CSS pixels, for the input.
  page: (f64, f64),
  /// Pictures not yet acknowledged.
  owed: Vec<Value>,
  last_ack: Instant,
  /// Set while the page moves: when it counts as standing still.
  moving_until: Option<Instant>,
  last_jpeg: Vec<u8>,
  last_kept: Option<Instant>,
  /// Looks in a row that showed nothing new.
  still: u32,
  /// Not on a page: when to try again.
  enter_at: Instant,
  /// No picture of the running recording has come yet.
  first: bool,
  history_id: Option<u64>,
  host_asked: Option<Instant>,
}

fn is_front_title(titles: &[impl AsRef<str>], tab: &Tab) -> bool {
  let title = tab.title.trim();
  titles.is_empty()
    || title.is_empty()
    || titles.iter().any(|window| window.as_ref().contains(title))
}

async fn recent_windows() -> Vec<Window> {
  tokio::task::spawn_blocking(|| super::sight::recent(SIGHT_AGE))
    .await
    .unwrap_or_default()
}

fn sees(pid: u32, windows: &[Window]) -> bool {
  super::may_record(super::sight::of_process(pid, windows), false, false)
}

impl Live {
  async fn send(&mut self, session: bool, method: &str, params: Value) -> Result<u64, String> {
    self.next_id += 1;
    let id = self.next_id;
    let sent = if self.relayed {
      self.connection.send_command(id, method, params).await
    } else {
      let session = session.then_some(self.session.as_deref()).flatten();
      self.connection.send_to(session, id, method, params).await
    };
    sent.map(|()| id).map_err(|e| e.to_string())
  }

  /// Sends a command and waits for its answer. Events that come meanwhile are
  /// handled.
  async fn call(&mut self, method: &str, params: Value) -> Result<Value, String> {
    let id = self.send(false, method, params).await?;
    let deadline = Instant::now() + COMMAND_WAIT;
    loop {
      let text = tokio::time::timeout_at(deadline, self.connection.next_text())
        .await
        .map_err(|_| format!("{method} was not answered"))?
        .ok_or("the browser closed")?
        .map_err(|e| e.to_string())?;
      let Ok(message) = serde_json::from_str::<Value>(&text) else {
        continue;
      };
      if message["id"].as_u64() == Some(id) {
        if let Some(error) = message.get("error") {
          return Err(format!("{method}: {error}"));
        }
        return Ok(message["result"].clone());
      }
      self.tab_event(&message);
    }
  }

  /// Notes what an event says about the tabs.
  fn tab_event(&mut self, message: &Value) {
    let info = &message["params"]["targetInfo"];
    match message["method"].as_str() {
      Some("Target.targetCreated") => self.tabs_changed |= info["type"] == "page",
      Some("Target.targetDestroyed") => {
        self.tabs_changed = true;
        let gone = message["params"]["targetId"].as_str();
        if self.tab.as_ref().map(|tab| tab.id.as_str()) == gone {
          self.forget_page();
        }
      }
      Some("Target.targetInfoChanged") => {
        let Some(tab) = self
          .tab
          .as_mut()
          .filter(|tab| info["targetId"].as_str() == Some(tab.id.as_str()))
        else {
          return;
        };
        tab.title = info["title"].as_str().unwrap_or_default().to_string();
        tab.host = info["url"]
          .as_str()
          .map(crate::profile_previews::host_of_url)
          .unwrap_or_default();
        pictures::note_host(&self.profile_id, &tab.host);
        // Another address or title: the page has something new to show.
        self.still = 0;
        self.resume_at = self.resume_at.map(|at| at.min(Instant::now() + TAB_SETTLE));
      }
      _ => {}
    }
  }

  fn forget_page(&mut self) {
    self.tab = None;
    self.session = None;
    self.casting = None;
    self.owed.clear();
    self.moving_until = None;
    self.resume_at = None;
  }

  /// Leaves the page: nothing of the app is on it any more.
  async fn leave_page(&mut self) -> Result<(), String> {
    self.stop_cast().await?;
    self.resume_at = None;
    if let Some(session) = self.session.clone() {
      self
        .send(
          false,
          "Target.detachFromTarget",
          json!({ "sessionId": session }),
        )
        .await?;
    }
    if !self.relayed {
      self.forget_page();
    }
    self.owed.clear();
    self.moving_until = None;
    Ok(())
  }

  /// The tab to show: the one in front, or the one the agent works in.
  async fn find_tab(&self, agent: bool) -> Option<Tab> {
    let port = self.port?;
    let tabs: Vec<Value> = TAB_LISTS
      .get(format!("http://127.0.0.1:{port}/json/list"))
      .send()
      .await
      .ok()?
      .json()
      .await
      .ok()?;
    pick_tab(&self.profile_id, &tabs, agent)
  }

  /// Whether the page may still be recorded: its window is in sight, and its
  /// tab is in front.
  async fn is_in_sight(&self, plan: &Plan) -> bool {
    let (Some(pid), Some(tab)) = (plan.guard, &self.tab) else {
      return true;
    };
    let windows = recent_windows().await;
    if !sees(pid, &windows) {
      return false;
    }
    let titles = super::sight::titles(pid, &windows);
    if !titles.is_empty() && is_front_title(&titles, tab) {
      return true;
    }
    self
      .find_tab(plan.agent)
      .await
      .is_some_and(|front| front.id == tab.id)
  }

  /// The next picture of a page that is recorded one picture at a time.
  async fn look(&mut self, plan: &Plan) -> Result<(), String> {
    if self.is_in_sight(plan).await {
      return self.start_cast(plan).await;
    }
    self.leave_page().await?;
    pictures::note_live(&self.profile_id, false);
    Ok(())
  }

  async fn enter_page(&mut self, plan: &Plan) -> Result<(), String> {
    self.enter_at = Instant::now() + ENTER_AGAIN;
    if let Some(pid) = plan.guard {
      if !sees(pid, &recent_windows().await) {
        return Ok(());
      }
    }
    if !self.relayed && self.session.is_none() {
      let Some(tab) = self.find_tab(plan.agent).await else {
        return Ok(());
      };
      let attached = self
        .call(
          "Target.attachToTarget",
          json!({ "targetId": tab.id, "flatten": true }),
        )
        .await?;
      self.session = attached["sessionId"].as_str().map(str::to_string);
      pictures::note_host(&self.profile_id, &tab.host);
      self.tab = Some(tab);
      if self.session.is_none() {
        return Err("the page gave no session".to_string());
      }
    }
    self.start_cast(plan).await
  }

  async fn stop_cast(&mut self) -> Result<(), String> {
    if self.casting.take().is_some() {
      self.send(true, "Page.stopScreencast", json!({})).await?;
    }
    self.owed.clear();
    self.moving_until = None;
    Ok(())
  }

  async fn start_cast(&mut self, plan: &Plan) -> Result<(), String> {
    self.stop_cast().await?;
    self.resume_at = None;
    self
      .send(
        true,
        "Page.startScreencast",
        json!({
          "format": "jpeg", "quality": QUALITY,
          "maxWidth": plan.width, "maxHeight": plan.height,
        }),
      )
      .await?;
    self.casting = Some((plan.width, plan.height));
    self.first = true;
    if self.relayed && self.host_asked.is_none_or(|at| at.elapsed() >= HOST_EVERY) {
      self.host_asked = Some(Instant::now());
      self.history_id = Some(
        self
          .send(true, "Page.getNavigationHistory", json!({}))
          .await?,
      );
    }
    Ok(())
  }

  async fn picture(&mut self, params: &Value, plan: &Plan) -> Result<(), String> {
    let metadata = &params["metadata"];
    self.page = (
      metadata["deviceWidth"].as_f64().unwrap_or(self.page.0),
      metadata["deviceHeight"].as_f64().unwrap_or(self.page.1),
    );
    self.owed.push(params["sessionId"].clone());
    let jpeg = params["data"]
      .as_str()
      .and_then(|data| base64::engine::general_purpose::STANDARD.decode(data).ok())
      .unwrap_or_default();
    let first = std::mem::take(&mut self.first);
    let same = jpeg.is_empty() || jpeg == self.last_jpeg;
    // Two pictures may be on their way at once. The one that comes too early
    // is left out.
    let early = !plan.single()
      && self
        .last_kept
        .is_some_and(|at| at.elapsed() < plan.interval / 2);
    // The browser drops what changes before the acknowledgement. Only a
    // recording that starts with the known picture shows that nothing did.
    self.moving_until = (!same || !first).then(|| Instant::now() + plan.interval + MOTION_ENDED);
    self.still = if same { self.still + 1 } else { 0 };
    if plan.single() {
      self.stop_cast().await?;
      self.resume_at = Some(Instant::now() + plan.wait(self.still));
    }
    if same || early {
      return Ok(());
    }
    self.last_kept = Some(Instant::now());
    self.last_jpeg.clone_from(&jpeg);
    pictures::keep(
      &self.profile_id,
      Picture {
        jpeg,
        page: (self.page.0 as u16, self.page.1 as u16),
        taken: std::time::Instant::now(),
      },
    );
    Ok(())
  }

  async fn acknowledge(&mut self) -> Result<(), String> {
    for session in std::mem::take(&mut self.owed) {
      self
        .send(
          true,
          "Page.screencastFrameAck",
          json!({ "sessionId": session }),
        )
        .await?;
    }
    self.last_ack = Instant::now();
    Ok(())
  }

  /// Whether the page is being recorded, or between two pictures.
  fn on_page(&self) -> bool {
    self.casting.is_some() || self.resume_at.is_some()
  }

  async fn input(&mut self, input: &LiveInput) {
    if self.page.0 <= 0.0 || !self.on_page() {
      return;
    }
    let (method, params) = input.command(self.page.0, self.page.1);
    if let Err(e) = self.send(true, method, params).await {
      log::debug!(
        "Live input not sent profile={} err=\"{e}\"",
        self.profile_id
      );
    }
  }
}

/// The page tab in front. The browser lists the tab used last first.
fn pick_tab(profile_id: &str, tabs: &[Value], agent: bool) -> Option<Tab> {
  let of_agent = agent
    .then(|| crate::browser_tabs::selected_target(profile_id, tabs))
    .flatten();
  let tab = of_agent.or_else(|| {
    tabs.iter().find(|tab| {
      tab["type"] == "page"
        && !tab["url"]
          .as_str()
          .unwrap_or_default()
          .starts_with("devtools://")
    })
  })?;
  Some(Tab {
    id: tab["id"].as_str()?.to_string(),
    title: tab["title"].as_str().unwrap_or_default().to_string(),
    host: tab["url"]
      .as_str()
      .map(crate::profile_previews::host_of_url)
      .unwrap_or_default(),
  })
}

/// Watches the browser of `profile` until the plan is dropped (`Ok`) or the
/// connection ends (`Err`).
pub async fn watch(
  profile: &BrowserProfile,
  target: Option<&CdpTarget>,
  plans: &mut watch::Receiver<Plan>,
  inputs: &mut mpsc::UnboundedReceiver<LiveInput>,
) -> Result<(), String> {
  let connection = match target {
    Some(target) => target.connect().await.map_err(|e| e.to_string())?,
    None => crate::cdp_target::connect_local_browser(profile)
      .await
      .ok_or("the browser does not answer")?,
  };
  let port = match target {
    Some(_) => None,
    None => {
      crate::wayfern_manager::WayfernManager::instance()
        .cdp_port_for_profile(profile)
        .await
    }
  };
  let mut live = Live {
    profile_id: profile.id.to_string(),
    port,
    connection,
    relayed: target.is_some(),
    next_id: 0,
    tab: None,
    tabs_changed: false,
    session: None,
    casting: None,
    page: (0.0, 0.0),
    owed: Vec::new(),
    last_ack: Instant::now(),
    moving_until: None,
    resume_at: None,
    last_jpeg: Vec::new(),
    last_kept: None,
    still: 0,
    enter_at: Instant::now(),
    first: false,
    history_id: None,
    host_asked: None,
  };
  let ended = follow(&mut live, target, plans, inputs).await;
  if ended.is_ok() {
    let _ = live.leave_page().await;
  }
  pictures::note_live(&live.profile_id, false);
  // A browser that is closing may not answer the goodbye.
  let _ = tokio::time::timeout(Duration::from_secs(1), live.connection.close()).await;
  ended
}

async fn follow(
  live: &mut Live,
  target: Option<&CdpTarget>,
  plans: &mut watch::Receiver<Plan>,
  inputs: &mut mpsc::UnboundedReceiver<LiveInput>,
) -> Result<(), String> {
  if !live.relayed {
    live
      .call("Target.setDiscoverTargets", json!({ "discover": true }))
      .await?;
  }
  let pinned = target.and_then(crate::page_dialog::remote_page);
  let mut check_tab: Option<Instant> = None;
  let mut plan = plans.borrow_and_update().clone();
  loop {
    if plan.capture {
      let wanted = (plan.width, plan.height);
      if !live.on_page() {
        if live.enter_at <= Instant::now() {
          live.enter_page(&plan).await?;
          pictures::note_live(&live.profile_id, live.on_page());
        }
      } else if live.casting.is_some_and(|size| size != wanted) {
        live.start_cast(&plan).await?;
      }
    } else if live.on_page() {
      live.leave_page().await?;
      pictures::note_live(&live.profile_id, false);
    }

    if check_tab.is_none() && !live.relayed && live.on_page() && plan.titles.is_empty() {
      check_tab = Some(Instant::now() + TAB_CHECK);
    }
    let ack_at =
      (!live.owed.is_empty()).then(|| (live.last_ack + plan.interval).max(Instant::now()));
    let still_at = live.moving_until.filter(|_| live.owed.is_empty());
    if std::mem::take(&mut live.tabs_changed) {
      check_tab = Some(Instant::now() + TAB_SETTLE);
    }
    let resume_at = live.resume_at;
    let enter_at = (plan.capture && !live.on_page()).then_some(live.enter_at);
    let later = Instant::now() + Duration::from_secs(3600);
    tokio::select! {
      message = live.connection.next_text() => {
        let text = message.ok_or("the browser closed")?.map_err(|e| e.to_string())?;
        let Ok(message) = serde_json::from_str::<Value>(&text) else {
          continue;
        };
        if message["method"] == "Page.screencastFrame" {
          if live.casting.is_some() {
            live.picture(&message["params"], &plan).await?;
          }
        } else if live.history_id.is_some() && message["id"].as_u64() == live.history_id {
          live.history_id = None;
          let host = crate::profile_previews::current_host(&message["result"]);
          pictures::note_host(&live.profile_id, &host);
        } else {
          live.tab_event(&message);
        }
      }
      changed = plans.changed() => {
        if changed.is_err() {
          return Ok(());
        }
        let next = plans.borrow_and_update().clone();
        // The window shows a page that is not the recorded one.
        if live.tab.as_ref().is_some_and(|tab| {
          next.titles != plan.titles && !next.agent && !is_front_title(&next.titles, tab)
        }) {
          live.leave_page().await?;
        }
        if next.agent != plan.agent && !live.relayed {
          check_tab = Some(Instant::now());
        }
        if next.interval < plan.interval {
          // A tile that the pointer came to does not wait for its old turn.
          live.still = 0;
          live.resume_at = live
            .resume_at
            .map(|at| at.min(Instant::now() + next.interval));
        }
        plan = next;
        if live.relayed && target.and_then(crate::page_dialog::remote_page) != pinned {
          return Err("the session's tools moved to another tab".to_string());
        }
      }
      input = inputs.recv() => match input {
        Some(input) => live.input(&input).await,
        None => return Ok(()),
      },
      () = tokio::time::sleep_until(ack_at.unwrap_or(later)), if ack_at.is_some() => {
        live.acknowledge().await?;
      }
      () = tokio::time::sleep_until(still_at.unwrap_or(later)), if still_at.is_some() => {
        live.moving_until = None;
        live.start_cast(&plan).await?;
      }
      () = tokio::time::sleep_until(resume_at.unwrap_or(later)), if resume_at.is_some() => {
        live.look(&plan).await?;
      }
      () = tokio::time::sleep_until(enter_at.unwrap_or(later)), if enter_at.is_some() => {}
      () = tokio::time::sleep_until(check_tab.unwrap_or(later)), if check_tab.is_some() => {
        check_tab = None;
        if live.on_page() {
          let front = live.find_tab(plan.agent).await;
          if front.map(|tab| tab.id) != live.tab.as_ref().map(|tab| tab.id.clone()) {
            live.leave_page().await?;
          }
        }
      }
    }
  }
}

#[cfg(test)]
mod tests {
  use super::*;

  fn tab(title: &str) -> Tab {
    Tab {
      id: "A".to_string(),
      title: title.to_string(),
      host: String::new(),
    }
  }

  #[test]
  fn the_tab_used_last_is_in_front() {
    let tabs = [
      json!({ "id": "D", "type": "page", "url": "devtools://devtools/x" }),
      json!({ "id": "W", "type": "service_worker", "url": "https://a.test/sw.js" }),
      json!({ "id": "B", "type": "page", "url": "https://www.b.test/x", "title": "B" }),
      json!({ "id": "A", "type": "page", "url": "https://a.test/" }),
    ];
    let front = pick_tab("no-such-profile", &tabs, false).unwrap();
    assert_eq!((front.id.as_str(), front.host.as_str()), ("B", "b.test"));
    assert!(pick_tab("no-such-profile", &[], false).is_none());
  }

  #[test]
  fn a_window_title_tells_that_another_tab_is_in_front() {
    let titles = vec!["Cart - Shop".to_string()];
    assert!(is_front_title(&titles, &tab("Cart")));
    assert!(!is_front_title(&titles, &tab("Inbox")));
    assert!(is_front_title(&titles, &tab("")), "a page without a title");
    assert!(
      is_front_title(&[""; 0], &tab("Inbox")),
      "no titles on this system"
    );
  }

  #[test]
  fn a_still_page_waits_longer_each_time_up_to_a_limit() {
    let plan = |interval: u64| Plan {
      capture: true,
      width: 320,
      height: 640,
      interval: Duration::from_millis(interval),
      guard: Some(1),
      agent: false,
      titles: Vec::new(),
    };
    assert_eq!(plan(500).wait(0), Duration::from_millis(500));
    assert_eq!(plan(500).wait(1), Duration::from_secs(1));
    assert_eq!(plan(500).wait(40), STILL_LONGEST);
    assert_eq!(plan(5000).wait(3), Duration::from_secs(5));
    assert!(
      plan(10).single(),
      "a page that can go to sleep is never recorded without a stop"
    );
  }

  type Page = tokio_tungstenite::WebSocketStream<tokio::net::TcpStream>;

  /// The next command the watcher sends to `page`.
  async fn command(page: &mut Page) -> String {
    use futures_util::StreamExt;
    let message = tokio::time::timeout(Duration::from_secs(5), page.next())
      .await
      .expect("a command")
      .unwrap()
      .unwrap();
    let message: Value = serde_json::from_str(message.to_text().unwrap()).unwrap();
    message["method"].as_str().unwrap().to_string()
  }

  async fn frame(page: &mut Page, picture: &str) {
    use futures_util::SinkExt;
    let event = json!({
      "method": "Page.screencastFrame",
      "params": {
        "data": base64::engine::general_purpose::STANDARD.encode(picture),
        "sessionId": 1,
        "metadata": { "deviceWidth": 1280, "deviceHeight": 800 },
      },
    });
    page
      .send(tokio_tungstenite::tungstenite::Message::Text(
        event.to_string().into(),
      ))
      .await
      .unwrap();
  }

  #[tokio::test]
  #[serial_test::serial(live_pictures)]
  async fn a_page_is_recorded_one_picture_at_a_time_and_a_still_one_less_often() {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let target = CdpTarget::Local {
      ws_url: format!("ws://{}", listener.local_addr().unwrap()),
    };
    let profile = BrowserProfile {
      id: uuid::Uuid::new_v4(),
      ..BrowserProfile::default()
    };
    let id = profile.id.to_string();
    pictures::begin(&id, Some(1));
    let (plan, mut plans) = watch::channel(Plan {
      capture: true,
      width: 320,
      height: 640,
      interval: Duration::from_millis(200),
      guard: None,
      agent: false,
      titles: Vec::new(),
    });
    let (_inputs, mut received) = mpsc::unbounded_channel();
    let watching =
      tokio::spawn(async move { watch(&profile, Some(&target), &mut plans, &mut received).await });
    let (stream, _) = listener.accept().await.unwrap();
    let mut page = tokio_tungstenite::accept_async(stream).await.unwrap();

    assert_eq!(command(&mut page).await, "Page.startScreencast");
    assert_eq!(command(&mut page).await, "Page.getNavigationHistory");
    frame(&mut page, "one").await;
    assert_eq!(command(&mut page).await, "Page.stopScreencast");
    let stopped = Instant::now();
    assert_eq!(command(&mut page).await, "Page.startScreencast");
    assert!(stopped.elapsed() >= Duration::from_millis(150));
    assert_eq!(pictures::last(&id).unwrap().0, b"one");

    // The same picture: the page stands still, and its next turn comes later.
    frame(&mut page, "one").await;
    assert_eq!(command(&mut page).await, "Page.stopScreencast");
    let stopped = Instant::now();
    assert_eq!(command(&mut page).await, "Page.startScreencast");
    assert!(stopped.elapsed() >= Duration::from_millis(350));
    frame(&mut page, "two").await;
    assert_eq!(command(&mut page).await, "Page.stopScreencast");
    assert_eq!(command(&mut page).await, "Page.startScreencast");
    assert_eq!(pictures::last(&id).unwrap().0, b"two");

    // Out of sight, the page is left. The last picture stays.
    plan.send_modify(|plan| plan.capture = false);
    assert_eq!(command(&mut page).await, "Page.stopScreencast");
    assert_eq!(pictures::last(&id).unwrap().0, b"two");
    drop(plan);
    watching.await.unwrap().unwrap();
    pictures::forget(&id);
  }
}
