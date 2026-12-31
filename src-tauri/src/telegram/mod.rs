//! Answers from the phone. The person makes a Telegram bot of their own,
//! gives Donut its token and pairs their account with a one-time code. Donut
//! then writes to that one account when an agent waits for an answer, and
//! when a run ends.
//!
//! Everything runs here: no server of Donut is between this app and Telegram,
//! and it works only while Donut is open.

mod api;
mod pairing;
mod safe;
mod service;
mod source;
mod store;
mod texts;

use service::{Pace, Service, Told, View};
use source::App;
use std::collections::BTreeMap;
use std::sync::LazyLock;
use std::time::Duration;

/// The window shows the state again.
pub const EVENT_STATE: &str = "telegram-state";
/// The phone answered a question, so it left the window.
pub const EVENT_ANSWERED: &str = "telegram-answered";
/// How long the app waits at exit for the phone's messages to close.
const EXIT_PATIENCE: Duration = Duration::from_secs(3);

static SERVICE: LazyLock<Service<App>> = LazyLock::new(|| {
  Service::new(
    App,
    api::base_url(),
    store::Store::app(),
    Pace::default(),
    Told {
      changed: |view| {
        let _ = crate::events::emit(EVENT_STATE, view);
      },
      answered: |name| {
        let _ = crate::events::emit(EVENT_ANSWERED, serde_json::json!({ "name": name }));
      },
    },
  )
});

/// Called once at startup. Follows the events the window follows, so the
/// agent code knows nothing of the phone.
pub fn init(app: &tauri::AppHandle) {
  use tauri::Listener;
  for event in [
    "agent-batch",
    "agent-chat-turn",
    crate::agent_console::EVENT_THREAD,
    crate::agent_console::EVENT_CLEARED,
  ] {
    app.listen_any(event, |_| SERVICE.poke());
  }
  tauri::async_runtime::spawn(async {
    SERVICE.resume().await;
  });
}

/// The app quits.
pub async fn shutdown() {
  SERVICE.shutdown(EXIT_PATIENCE).await;
}

#[tauri::command]
pub async fn get_telegram() -> Result<View, String> {
  Ok(SERVICE.view())
}

/// The words for the phone, in the language of the app.
#[tauri::command]
pub async fn set_telegram_texts(
  language: String,
  words: BTreeMap<String, String>,
) -> Result<(), String> {
  let texts = texts::Texts { language, words };
  if !texts.complete() {
    return Err(crate::backend_error("INTERNAL_ERROR"));
  }
  SERVICE.set_texts(texts);
  Ok(())
}

#[tauri::command]
pub async fn connect_telegram(token: String, replace_webhook: bool) -> Result<View, String> {
  SERVICE.connect(&token, replace_webhook).await
}

#[tauri::command]
pub async fn disconnect_telegram() -> Result<View, String> {
  Ok(SERVICE.disconnect().await)
}

#[tauri::command]
pub async fn start_telegram_pairing() -> Result<View, String> {
  SERVICE.start_pairing()
}

#[tauri::command]
pub async fn unpair_telegram() -> Result<View, String> {
  Ok(SERVICE.unpair().await)
}

#[tauri::command]
pub async fn send_telegram_test() -> Result<(), String> {
  SERVICE.send_test().await
}

#[tauri::command]
pub async fn set_telegram_options(full_text: bool, ends: bool) -> Result<View, String> {
  Ok(SERVICE.set_options(full_text, ends).await)
}

#[tauri::command]
pub async fn dismiss_telegram_warning() -> Result<View, String> {
  Ok(SERVICE.dismiss_shared().await)
}
