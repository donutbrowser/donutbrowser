//! Tasks from the account page. A browser that the person allowed on this
//! computer sends sealed orders, and Donut does them as if they were written
//! at its own window. Donut cloud passes them on and cannot read them.
//!
//! The permission is this computer's. It is off until the person types the code
//! that the browser shows, and it names that browser's keys, so a session that
//! somebody stole starts nothing. The results go back as sealed records
//! (`chat_sync`), and small pictures of the working windows go to the browser
//! that asked, while it asks (`watch`).

pub(super) mod card;
mod cloud;
mod orders;
mod seal;
mod state;
mod watch;

pub use orders::bridge_opened;
pub(super) use state::{card, card_deleted, card_stamp, close, open};
pub use state::{computer_id, computers, link};
pub(super) use watch::{keep_picture, watched};

use super::chat_sync;
use serde::Serialize;
use serde_json::Value;

const CHANGED: &str = "web-tasks-changed";

/// The person turned live pictures on or off: the account page says so.
pub fn pictures_changed() {
  watch::forget_hidden();
  state::card_changed();
  chat_sync::changed();
}

/// A frame of the bridge that is for this module.
pub fn on_frame(frame: &Value) {
  let text = |name: &str| frame.get(name).and_then(Value::as_str).map(str::to_string);
  match frame.get("t").and_then(Value::as_str) {
    Some("order") => {
      if let (Some(id), Some(from), Some(data)) = (text("id"), text("from"), text("data")) {
        tauri::async_runtime::spawn(orders::arrived(cloud::Waiting {
          id,
          browser_id: from,
          data,
        }));
      }
    }
    Some("live") => {
      if let (Some(from), Some(data)) = (text("from"), text("data")) {
        watch::heard(&from, &data);
      }
    }
    Some("chats") => {
      if let Some(rev) = frame.get("rev").and_then(Value::as_i64) {
        chat_sync::changed_there(rev);
      }
    }
    _ => {}
  }
}

/// A browser that may start tasks here, as the window shows it.
#[derive(Debug, Clone, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct BrowserView {
  pub id: String,
  /// `Chrome, Windows`, as the browser named itself.
  pub label: Option<String>,
  pub allowed_at: u64,
  pub used_at: u64,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct WebTasksView {
  /// What this computer keeps for the account page is open.
  ready: bool,
  pub browsers: Vec<BrowserView>,
  pub computers: Vec<Computer>,
}

pub fn view() -> WebTasksView {
  WebTasksView {
    ready: state::is_open(),
    browsers: state::browsers()
      .into_iter()
      .map(|browser| BrowserView {
        id: browser.id,
        label: browser.label,
        allowed_at: browser.allowed_at,
        used_at: browser.used_at,
      })
      .collect(),
    computers: state::computers(),
  }
}

fn tell_window() {
  let _ = crate::events::emit(CHANGED, view());
}

pub use cloud::Browser;
#[cfg(test)]
pub use seal::LinkKey;
pub use state::Computer;

/// Whether an allowed browser sealed this for the computer just now. It comes
/// with each call of the account page's own console.
pub fn proves(browser_id: &str, proof: &str) -> bool {
  watch::fresh(browser_id, "mcp", proof)
}

/// The browser has the synced tasks, and may start new ones on this computer.
pub fn allow(account: &str, browser: Browser) {
  log::info!("Account page allowed browser={}", browser.device_id);
  state::allow(account, browser, super::now_ms());
  tell_window();
  chat_sync::poll_soon();
}

/// Another computer has the keys of the account now, as this one has.
pub fn know(account: &str, computer_id: &str) {
  if state::know(account, computer_id) {
    tell_window();
  }
}

/// The record that another computer keeps about itself.
pub(super) fn heard_of(card: &card::Card) {
  if state::heard_of(card) {
    tell_window();
  }
}

/// This computer has new keys, and whoever was let in before has the old ones.
pub(super) async fn forget_everyone() {
  state::forget_everyone();
  after_forgetting().await;
}

#[tauri::command]
pub async fn get_web_tasks() -> Result<WebTasksView, String> {
  super::ensure_entitled().await?;
  Ok(view())
}

/// One browser may not start tasks here any more.
#[tauri::command]
pub async fn forget_web_browser(browser_id: String) -> Result<WebTasksView, String> {
  super::ensure_entitled().await?;
  state::forget(&browser_id);
  after_forgetting().await;
  Ok(view())
}

async fn after_forgetting() {
  watch::leave_forgotten();
  if state::browsers().is_empty() {
    orders::stop_all().await;
  }
  tell_window();
  chat_sync::changed();
}
