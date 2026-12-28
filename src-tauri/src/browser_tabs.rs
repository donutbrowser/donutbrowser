//! The tabs of a running browser, for an agent or an API client that takes it
//! over: list them, open one, bring one to the front, close one. Every Wayfern
//! launch listens for DevTools on 127.0.0.1, so a profile the person opened can
//! be driven without a restart. A profile running in a cloud session has its
//! tabs reached through the session's relay socket instead.
//!
//! The tab a caller picked is the one the MCP browser tools act on from then
//! on, until it closes or another is picked.

use std::collections::HashMap;
use std::sync::Mutex;
use std::time::Duration;

use serde::Serialize;
use serde_json::Value;

use crate::cdp_target::{CdpError, CdpTarget};
use crate::profile::BrowserProfile;

const HTTP_TIMEOUT: Duration = Duration::from_secs(5);
/// How long `close` waits for the closed tab to leave the browser's list.
const CLOSE_SETTLE: Duration = Duration::from_secs(2);
const CLOSE_POLL: Duration = Duration::from_millis(50);

/// The tab each profile's tools act on, by profile id.
static SELECTED: Mutex<Option<HashMap<String, String>>> = Mutex::new(None);

#[derive(Debug, Clone, Serialize, PartialEq, utoipa::ToSchema)]
pub struct BrowserTab {
  pub id: String,
  pub title: String,
  pub url: String,
  /// The tab the agent tools act on.
  pub selected: bool,
}

fn code(code: &str) -> String {
  crate::backend_error(code)
}

/// The DevTools port of the browser running for `profile` here, if any.
pub async fn local_port(profile: &BrowserProfile) -> Option<u16> {
  if !crate::browser_runner::browser_is_running_for(&profile.id.to_string()) {
    return None;
  }
  crate::wayfern_manager::WayfernManager::instance()
    .cdp_port_for_profile(profile)
    .await
}

fn http() -> reqwest::Client {
  reqwest::Client::builder()
    .timeout(HTTP_TIMEOUT)
    .no_proxy()
    .build()
    .unwrap_or_default()
}

fn unreachable(e: impl std::fmt::Display) -> String {
  crate::backend_error_with_detail("BROWSER_TABS_UNAVAILABLE", e)
}

/// Pages a person would call tabs: not DevTools, not extension backgrounds.
/// `id_key` names a target's id: `id` in `/json/list`, `targetId` in a
/// `Target.getTargets` reply.
fn tabs_of(targets: &[Value], id_key: &str, selected: Option<&str>) -> Vec<BrowserTab> {
  targets
    .iter()
    .filter(|t| t.get("type").and_then(Value::as_str) == Some("page"))
    .filter_map(|t| {
      let url = t.get("url").and_then(Value::as_str).unwrap_or_default();
      if url.starts_with("devtools://") {
        return None;
      }
      let id = t.get(id_key).and_then(Value::as_str)?.to_string();
      Some(BrowserTab {
        selected: selected == Some(id.as_str()),
        title: t
          .get("title")
          .and_then(Value::as_str)
          .unwrap_or_default()
          .to_string(),
        url: url.to_string(),
        id,
      })
    })
    .collect()
}

async fn targets(port: u16) -> Result<Vec<Value>, String> {
  http()
    .get(format!("http://127.0.0.1:{port}/json/list"))
    .send()
    .await
    .map_err(unreachable)?
    .json::<Vec<Value>>()
    .await
    .map_err(unreachable)
}

fn selected_for(profile_id: &str) -> Option<String> {
  SELECTED.lock().ok()?.as_ref()?.get(profile_id).cloned()
}

fn select(profile_id: &str, tab_id: Option<&str>) {
  if let Ok(mut guard) = SELECTED.lock() {
    let map = guard.get_or_insert_with(HashMap::new);
    match tab_id {
      Some(id) => map.insert(profile_id.to_string(), id.to_string()),
      None => map.remove(profile_id),
    };
  }
}

/// The listed target of the tab picked for `profile_id`, when it is still
/// open and drivable.
pub fn selected_target<'a>(profile_id: &str, targets: &'a [Value]) -> Option<&'a Value> {
  let selected = selected_for(profile_id)?;
  targets
    .iter()
    .find(|t| t.get("id").and_then(Value::as_str) == Some(selected.as_str()))
    .filter(|t| {
      t.get("webSocketDebuggerUrl")
        .and_then(Value::as_str)
        .is_some()
    })
}

async fn port_of(profile: &BrowserProfile) -> Result<u16, String> {
  local_port(profile)
    .await
    .ok_or_else(|| code("BROWSER_NOT_RUNNING"))
}

/// How many tabs the browser running for `profile` here shows; `None` when
/// none runs here.
pub async fn local_tab_count(profile: &BrowserProfile) -> Result<Option<usize>, String> {
  let Some(port) = local_port(profile).await else {
    return Ok(None);
  };
  Ok(Some(tabs_of(&targets(port).await?, "id", None).len()))
}

pub async fn list(profile: &BrowserProfile) -> Result<Vec<BrowserTab>, String> {
  let port = port_of(profile).await?;
  let profile_id = profile.id.to_string();
  let tabs = tabs_of(
    &targets(port).await?,
    "id",
    selected_for(&profile_id).as_deref(),
  );
  if !tabs.iter().any(|tab| tab.selected) {
    select(&profile_id, None);
  }
  Ok(tabs)
}

/// Open `url` in a new tab, pick it, and bring it to the front.
pub async fn open(profile: &BrowserProfile, url: &str) -> Result<BrowserTab, String> {
  let port = port_of(profile).await?;
  let created: Value = http()
    .put(format!(
      "http://127.0.0.1:{port}/json/new?{}",
      urlencoding::encode(url)
    ))
    .send()
    .await
    .map_err(unreachable)?
    .json()
    .await
    .map_err(unreachable)?;
  let id = created
    .get("id")
    .and_then(Value::as_str)
    .ok_or_else(|| code("BROWSER_TABS_UNAVAILABLE"))?
    .to_string();
  select(&profile.id.to_string(), Some(&id));
  log::info!("Tab opened profile={}", profile.id);
  Ok(BrowserTab {
    id,
    title: String::new(),
    url: url.to_string(),
    selected: true,
  })
}

/// Open `url` in a new window of `profile`'s browser and pick its tab.
async fn open_in_window(profile: &BrowserProfile, url: &str) -> Result<BrowserTab, String> {
  let mut browser = crate::cdp_target::connect_local_browser(profile)
    .await
    .ok_or_else(|| code("BROWSER_NOT_RUNNING"))?;
  let created = browser
    .call(
      1,
      "Target.createTarget",
      serde_json::json!({ "url": url, "newWindow": true }),
    )
    .await;
  browser.close().await;
  let created = created.map_err(unreachable)?;
  let id = created
    .get("targetId")
    .and_then(Value::as_str)
    .ok_or_else(|| code("BROWSER_TABS_UNAVAILABLE"))?
    .to_string();
  select(&profile.id.to_string(), Some(&id));
  log::info!("Tab opened profile={} window=new", profile.id);
  Ok(BrowserTab {
    id,
    title: String::new(),
    url: url.to_string(),
    selected: true,
  })
}

/// Pick the tab `tab_id` and bring it to the front.
pub async fn switch(profile: &BrowserProfile, tab_id: &str) -> Result<BrowserTab, String> {
  let port = port_of(profile).await?;
  let tab = tabs_of(&targets(port).await?, "id", None)
    .into_iter()
    .find(|tab| tab.id == tab_id)
    .ok_or_else(|| code("BROWSER_TAB_NOT_FOUND"))?;
  let response = http()
    .get(format!(
      "http://127.0.0.1:{port}/json/activate/{}",
      urlencoding::encode(tab_id)
    ))
    .send()
    .await
    .map_err(unreachable)?;
  if !response.status().is_success() {
    return Err(code("BROWSER_TAB_NOT_FOUND"));
  }
  select(&profile.id.to_string(), Some(tab_id));
  Ok(BrowserTab {
    selected: true,
    ..tab
  })
}

pub async fn close(profile: &BrowserProfile, tab_id: &str) -> Result<(), String> {
  let port = port_of(profile).await?;
  let response = http()
    .get(format!(
      "http://127.0.0.1:{port}/json/close/{}",
      urlencoding::encode(tab_id)
    ))
    .send()
    .await
    .map_err(unreachable)?;
  if !response.status().is_success() {
    return Err(code("BROWSER_TAB_NOT_FOUND"));
  }
  if selected_for(&profile.id.to_string()).as_deref() == Some(tab_id) {
    select(&profile.id.to_string(), None);
  }
  // The browser answers `/json/close` before the tab is gone, so a list
  // taken right after would still show it.
  let deadline = tokio::time::Instant::now() + CLOSE_SETTLE;
  while tokio::time::Instant::now() < deadline {
    match targets(port).await {
      Ok(listed) if lists(&listed, tab_id) => tokio::time::sleep(CLOSE_POLL).await,
      _ => break,
    }
  }
  Ok(())
}

/// Whether the browser's target list still holds `tab_id`.
fn lists(targets: &[Value], tab_id: &str) -> bool {
  targets
    .iter()
    .any(|target| target.get("id").and_then(Value::as_str) == Some(tab_id))
}

/// The browser a tab call goes to.
pub enum TabBrowser {
  /// A browser on this computer, reached on its DevTools port.
  Here(Box<BrowserProfile>),
  /// A cloud session's browser, reached through the session's relay socket.
  /// The tab its tools drive is the one the session pins.
  Cloud {
    profile_id: String,
    target: CdpTarget,
  },
}

impl TabBrowser {
  /// Where `profile`'s browser runs: on this computer first, as the browser
  /// tools look, then in a live cloud session.
  pub async fn of(profile: BrowserProfile) -> Result<Self, String> {
    if local_port(&profile).await.is_some() {
      return Ok(Self::Here(Box::new(profile)));
    }
    match crate::cdp_target::remote_target(&profile).await {
      Ok(Some(target)) => Ok(Self::Cloud {
        profile_id: profile.id.to_string(),
        target,
      }),
      Ok(None) => Err(code("BROWSER_NOT_RUNNING")),
      Err(e) => Err(unreachable(e)),
    }
  }

  pub async fn list(&self) -> Result<Vec<BrowserTab>, String> {
    match self {
      Self::Here(profile) => list(profile).await,
      Self::Cloud { target, .. } => cloud_list(target).await,
    }
  }

  /// `new_window` opens it in a window of its own, apart from the tabs a
  /// person may be using.
  pub async fn open(&self, url: &str, new_window: bool) -> Result<BrowserTab, String> {
    match self {
      Self::Here(profile) if new_window => open_in_window(profile, url).await,
      Self::Here(profile) => open(profile, url).await,
      Self::Cloud { profile_id, target } => cloud_open(profile_id, target, url, new_window).await,
    }
  }

  pub async fn switch(&self, tab_id: &str) -> Result<BrowserTab, String> {
    match self {
      Self::Here(profile) => switch(profile, tab_id).await,
      Self::Cloud { target, .. } => cloud_switch(target, tab_id).await,
    }
  }

  pub async fn close(&self, tab_id: &str) -> Result<(), String> {
    match self {
      Self::Here(profile) => close(profile, tab_id).await,
      Self::Cloud { target, .. } => cloud_close(target, tab_id).await,
    }
  }
}

fn cloud_error(error: CdpError) -> String {
  match error {
    CdpError::Protocol(message) if message.contains("No target with given id") => {
      code("BROWSER_TAB_NOT_FOUND")
    }
    error => unreachable(error),
  }
}

async fn cloud_list(target: &CdpTarget) -> Result<Vec<BrowserTab>, String> {
  let listed = crate::page_dialog::session_call(target, "Target.getTargets", serde_json::json!({}))
    .await
    .map_err(cloud_error)?;
  let infos = listed
    .get("targetInfos")
    .and_then(Value::as_array)
    .map(Vec::as_slice)
    .unwrap_or_default();
  Ok(tabs_of(
    infos,
    "targetId",
    crate::page_dialog::remote_page(target).as_deref(),
  ))
}

/// Every tab of the browser that `target` is a page of.
pub async fn beside(target: &CdpTarget) -> Result<Vec<BrowserTab>, String> {
  let CdpTarget::Local { ws_url } = target else {
    return cloud_list(target).await;
  };
  let port = url::Url::parse(ws_url)
    .ok()
    .and_then(|url| url.port())
    .ok_or_else(|| code("BROWSER_NOT_RUNNING"))?;
  Ok(tabs_of(&targets(port).await?, "id", None))
}

/// Open `url` in a new tab of a cloud session, in front, and pin it.
async fn cloud_open(
  profile_id: &str,
  target: &CdpTarget,
  url: &str,
  new_window: bool,
) -> Result<BrowserTab, String> {
  let created = crate::page_dialog::session_call(
    target,
    "Target.createTarget",
    serde_json::json!({ "url": url, "newWindow": new_window }),
  )
  .await
  .map_err(cloud_error)?;
  let id = created
    .get("targetId")
    .and_then(Value::as_str)
    .ok_or_else(|| code("BROWSER_TABS_UNAVAILABLE"))?
    .to_string();
  crate::page_dialog::pin_remote_page(target, &id)
    .await
    .map_err(cloud_error)?;
  log::info!("Tab opened profile={profile_id} remote=true");
  Ok(BrowserTab {
    id,
    title: String::new(),
    url: url.to_string(),
    selected: true,
  })
}

/// Bring the tab `tab_id` of a cloud session to the front and pin it.
async fn cloud_switch(target: &CdpTarget, tab_id: &str) -> Result<BrowserTab, String> {
  let tab = cloud_list(target)
    .await?
    .into_iter()
    .find(|tab| tab.id == tab_id)
    .ok_or_else(|| code("BROWSER_TAB_NOT_FOUND"))?;
  crate::page_dialog::session_call(
    target,
    "Target.activateTarget",
    serde_json::json!({ "targetId": tab_id }),
  )
  .await
  .map_err(cloud_error)?;
  crate::page_dialog::pin_remote_page(target, tab_id)
    .await
    .map_err(cloud_error)?;
  Ok(BrowserTab {
    selected: true,
    ..tab
  })
}

/// Close the tab `tab_id` of a cloud session. When it was the pinned one, the
/// tools move to a tab that is left.
async fn cloud_close(target: &CdpTarget, tab_id: &str) -> Result<(), String> {
  crate::page_dialog::session_call(
    target,
    "Target.closeTarget",
    serde_json::json!({ "targetId": tab_id }),
  )
  .await
  .map_err(cloud_error)?;
  crate::page_dialog::remote_page_closed(target, tab_id).await;
  Ok(())
}

#[cfg(test)]
mod tests {
  use super::*;
  use serde_json::json;

  fn listing() -> Vec<Value> {
    vec![
      json!({ "id": "A", "type": "page", "title": "Shop", "url": "https://shop.example/", "webSocketDebuggerUrl": "ws://a" }),
      json!({ "id": "D", "type": "page", "title": "DevTools", "url": "devtools://devtools/x" }),
      json!({ "id": "S", "type": "service_worker", "url": "https://shop.example/sw.js" }),
      json!({ "id": "B", "type": "page", "title": "Mail", "url": "https://mail.example/", "webSocketDebuggerUrl": "ws://b" }),
    ]
  }

  #[test]
  fn tabs_are_pages_a_person_sees() {
    let tabs = tabs_of(&listing(), "id", Some("B"));
    assert_eq!(
      tabs.iter().map(|t| t.id.as_str()).collect::<Vec<_>>(),
      ["A", "B"]
    );
    assert!(tabs[1].selected && !tabs[0].selected);
  }

  #[test]
  fn a_tab_is_listed_by_its_target_id() {
    assert!(lists(&listing(), "B"));
    assert!(lists(&listing(), "S"));
    assert!(!lists(&listing(), "gone"));
  }

  #[test]
  fn the_picked_tab_is_the_one_the_tools_drive() {
    select("p-tabs-test", Some("B"));
    assert_eq!(
      selected_target("p-tabs-test", &listing()).and_then(|t| t["webSocketDebuggerUrl"].as_str()),
      Some("ws://b")
    );
    select("p-tabs-test", Some("gone"));
    assert_eq!(selected_target("p-tabs-test", &listing()), None);
    select("p-tabs-test", None);
  }
}
