//! Notifications of the operating system, for what the person would miss while
//! Donut is not in front. The frontend decides what to say and when
//! (`src/lib/system-notify.ts`); this module shows it.
//!
//! - macOS: the User Notifications framework. The interface before it, which
//!   `tauri-plugin-notification` uses, takes a notification on current systems
//!   and shows nothing, and it never asks for the permission. The badge on the
//!   Dock icon needs the same permission.
//! - Windows and Linux: `tauri-plugin-notification`.
//!
//! A click brings the window to the front and tells the frontend what the
//! notification was about, as `system-notification-opened`.

// A test build keeps every notification back.
#![cfg_attr(feature = "e2e", allow(dead_code))]

use serde::{Deserialize, Serialize};
use std::sync::OnceLock;
use tauri::AppHandle;

static APP: OnceLock<AppHandle> = OnceLock::new();

/// Whether the system lets Donut show notifications.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
pub enum NotificationPermission {
  Granted,
  Denied,
  /// The person was not asked yet.
  NotAsked,
  /// This build cannot show any: it does not run from an app bundle.
  Unavailable,
}

#[derive(Debug, Clone, Deserialize)]
pub struct SystemNotification {
  pub title: String,
  pub body: Option<String>,
  /// Names the notification, to take it away again. One with the same name
  /// takes its place.
  pub id: Option<String>,
  /// What a click opens, as the frontend names it.
  pub opens: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
struct Opened {
  opens: Option<String>,
}

/// The person clicked a notification.
fn opened(opens: Option<String>) {
  let Some(app) = APP.get() else {
    return;
  };
  let app = app.clone();
  let _ = app.clone().run_on_main_thread(move || {
    crate::tray::show_main_window(&app);
    let _ = crate::events::emit("system-notification-opened", &Opened { opens });
  });
}

/// Call once, on the main thread, before the first notification.
pub fn setup(app: &AppHandle) {
  if APP.set(app.clone()).is_err() {
    return;
  }
  platform::setup(app);
}

#[tauri::command]
pub async fn get_notification_permission() -> NotificationPermission {
  platform::permission().await
}

/// Ask the person for the permission, when they were not asked yet.
#[tauri::command]
pub async fn request_notification_permission(app: AppHandle) -> NotificationPermission {
  let before = platform::permission().await;
  if before != NotificationPermission::NotAsked {
    return before;
  }
  let after = platform::request().await;
  log::info!("Notification permission asked answer={after:?}");
  if after == NotificationPermission::Granted {
    // A badge that was set before the permission shows only when set again.
    crate::app_icon::redraw(&app);
  }
  after
}

#[tauri::command]
pub async fn show_system_notification(notification: SystemNotification) -> Result<(), String> {
  let id = notification.id.clone().unwrap_or_default();
  match platform::show(notification).await {
    Ok(()) => {
      log::info!("System notification sent id={id}");
      Ok(())
    }
    Err(err) => {
      log::warn!("System notification not sent id={id} err=\"{err}\"");
      Err(crate::backend_error("SYSTEM_NOTIFICATION_FAILED"))
    }
  }
}

/// Take a notification away that has nothing to say any more.
#[tauri::command]
pub async fn clear_system_notification(id: String) {
  platform::clear(&id);
}

/// Open the page of the system's settings where Donut's notifications are.
#[tauri::command]
pub async fn open_notification_settings(app: AppHandle) -> Result<(), String> {
  use tauri_plugin_opener::OpenerExt;
  let Some(address) = platform::settings_address(&app.config().identifier) else {
    return Err(crate::backend_error("SYSTEM_NOTIFICATION_FAILED"));
  };
  app
    .opener()
    .open_url(address, None::<&str>)
    .map_err(|e| crate::backend_error_with_detail("SYSTEM_NOTIFICATION_FAILED", e))
}

/// A test session shows nothing on the machine that runs it.
#[cfg(feature = "e2e")]
mod platform {
  use super::{NotificationPermission, SystemNotification};
  use tauri::AppHandle;

  pub fn setup(_app: &AppHandle) {}

  pub async fn permission() -> NotificationPermission {
    NotificationPermission::Granted
  }

  pub async fn request() -> NotificationPermission {
    NotificationPermission::Granted
  }

  pub async fn show(notification: SystemNotification) -> Result<(), String> {
    let _ = notification;
    Ok(())
  }

  pub fn clear(_id: &str) {}

  pub fn settings_address(_identifier: &str) -> Option<String> {
    None
  }
}

#[cfg(all(target_os = "macos", not(feature = "e2e")))]
mod platform {
  use super::{NotificationPermission, SystemNotification};
  use block2::{DynBlock, RcBlock};
  use objc2::rc::Retained;
  use objc2::runtime::{Bool, NSObject, NSObjectProtocol, ProtocolObject};
  use objc2::{define_class, msg_send, AllocAnyThread};
  use objc2_foundation::{NSArray, NSBundle, NSError, NSString};
  use objc2_user_notifications::{
    UNAuthorizationOptions, UNAuthorizationStatus, UNMutableNotificationContent, UNNotification,
    UNNotificationPresentationOptions, UNNotificationRequest, UNNotificationResponse,
    UNNotificationSettings, UNUserNotificationCenter, UNUserNotificationCenterDelegate,
  };
  use std::ptr::NonNull;
  use std::sync::Mutex;
  use tauri::AppHandle;
  use tokio::sync::oneshot;

  define_class!(
    #[unsafe(super(NSObject))]
    #[name = "DonutNotificationDelegate"]
    struct Delegate;

    unsafe impl NSObjectProtocol for Delegate {}

    unsafe impl UNUserNotificationCenterDelegate for Delegate {
      // The frontend sends nothing while the window is in front, so what comes
      // here is for the person to see.
      #[unsafe(method(userNotificationCenter:willPresentNotification:withCompletionHandler:))]
      fn will_present(
        &self,
        _center: &UNUserNotificationCenter,
        _notification: &UNNotification,
        done: &DynBlock<dyn Fn(UNNotificationPresentationOptions)>,
      ) {
        done.call((
          UNNotificationPresentationOptions::Banner | UNNotificationPresentationOptions::List,
        ));
      }

      #[unsafe(method(userNotificationCenter:didReceiveNotificationResponse:withCompletionHandler:))]
      fn did_receive(
        &self,
        _center: &UNUserNotificationCenter,
        response: &UNNotificationResponse,
        done: &DynBlock<dyn Fn()>,
      ) {
        let opens = response
          .notification()
          .request()
          .content()
          .categoryIdentifier()
          .to_string();
        super::opened(Some(opens).filter(|opens| !opens.is_empty()));
        done.call(());
      }
    }
  );

  /// `None` outside of an app bundle, where asking for the center raises.
  fn center() -> Option<Retained<UNUserNotificationCenter>> {
    let bundle = NSBundle::mainBundle();
    bundle.bundleIdentifier()?;
    bundle
      .bundlePath()
      .to_string()
      .ends_with(".app")
      .then(UNUserNotificationCenter::currentNotificationCenter)
  }

  pub fn setup(_app: &AppHandle) {
    let Some(center) = center() else {
      return;
    };
    let delegate: Retained<Delegate> = unsafe { msg_send![Delegate::alloc(), init] };
    center.setDelegate(Some(ProtocolObject::from_ref(&*delegate)));
    // The center does not keep its delegate, and it is needed until the end.
    std::mem::forget(delegate);
  }

  fn state_of(status: UNAuthorizationStatus) -> NotificationPermission {
    match status {
      UNAuthorizationStatus::NotDetermined => NotificationPermission::NotAsked,
      UNAuthorizationStatus::Denied => NotificationPermission::Denied,
      _ => NotificationPermission::Granted,
    }
  }

  pub async fn permission() -> NotificationPermission {
    let (tx, rx) = oneshot::channel();
    {
      let Some(center) = center() else {
        return NotificationPermission::Unavailable;
      };
      let tx = Mutex::new(Some(tx));
      let answer = RcBlock::new(move |settings: NonNull<UNNotificationSettings>| {
        let state = state_of(unsafe { settings.as_ref() }.authorizationStatus());
        if let Some(tx) = tx.lock().ok().and_then(|mut tx| tx.take()) {
          let _ = tx.send(state);
        }
      });
      center.getNotificationSettingsWithCompletionHandler(&answer);
    }
    rx.await.unwrap_or(NotificationPermission::Unavailable)
  }

  pub async fn request() -> NotificationPermission {
    request_for(
      UNAuthorizationOptions::Alert | UNAuthorizationOptions::Badge | UNAuthorizationOptions::Sound,
    )
    .await
  }

  async fn request_for(options: UNAuthorizationOptions) -> NotificationPermission {
    let (tx, rx) = oneshot::channel();
    {
      let Some(center) = center() else {
        return NotificationPermission::Unavailable;
      };
      let tx = Mutex::new(Some(tx));
      let answer = RcBlock::new(move |granted: Bool, error: *mut NSError| {
        if let Some(error) = unsafe { error.as_ref() } {
          log::warn!(
            "Notification permission not asked err=\"{}\"",
            error.localizedDescription()
          );
        }
        let state = if granted.as_bool() {
          NotificationPermission::Granted
        } else {
          NotificationPermission::Denied
        };
        if let Some(tx) = tx.lock().ok().and_then(|mut tx| tx.take()) {
          let _ = tx.send(state);
        }
      });
      center.requestAuthorizationWithOptions_completionHandler(options, &answer);
    }
    rx.await.unwrap_or(NotificationPermission::Unavailable)
  }

  pub async fn show(notification: SystemNotification) -> Result<(), String> {
    let (tx, rx) = oneshot::channel();
    {
      let center = center().ok_or("Donut does not run from an app bundle")?;
      let content = UNMutableNotificationContent::new();
      content.setTitle(&NSString::from_str(&notification.title));
      if let Some(body) = &notification.body {
        content.setBody(&NSString::from_str(body));
      }
      if let Some(opens) = &notification.opens {
        content.setCategoryIdentifier(&NSString::from_str(opens));
      }
      let id = notification
        .id
        .unwrap_or_else(|| uuid::Uuid::new_v4().to_string());
      let request = UNNotificationRequest::requestWithIdentifier_content_trigger(
        &NSString::from_str(&id),
        &content,
        None,
      );
      let tx = Mutex::new(Some(tx));
      let answer = RcBlock::new(move |error: *mut NSError| {
        let outcome = match unsafe { error.as_ref() } {
          Some(error) => Err(error.localizedDescription().to_string()),
          None => Ok(()),
        };
        if let Some(tx) = tx.lock().ok().and_then(|mut tx| tx.take()) {
          let _ = tx.send(outcome);
        }
      });
      center.addNotificationRequest_withCompletionHandler(&request, Some(&answer));
    }
    rx.await
      .unwrap_or_else(|_| Err("the system did not answer".to_string()))
  }

  pub fn clear(id: &str) {
    if let Some(center) = center() {
      let ids = NSArray::from_retained_slice(&[NSString::from_str(id)]);
      center.removeDeliveredNotificationsWithIdentifiers(&ids);
    }
  }

  pub fn settings_address(identifier: &str) -> Option<String> {
    Some(format!(
      "x-apple.systempreferences:com.apple.Notifications-Settings.extension?id={identifier}"
    ))
  }

  #[cfg(test)]
  mod tests {
    use super::*;

    #[test]
    fn a_status_the_person_did_not_refuse_lets_notifications_through() {
      for (status, state) in [
        (
          UNAuthorizationStatus::NotDetermined,
          NotificationPermission::NotAsked,
        ),
        (
          UNAuthorizationStatus::Denied,
          NotificationPermission::Denied,
        ),
        (
          UNAuthorizationStatus::Authorized,
          NotificationPermission::Granted,
        ),
        (
          UNAuthorizationStatus::Provisional,
          NotificationPermission::Granted,
        ),
      ] {
        assert_eq!(state_of(status), state);
      }
    }

    #[tokio::test]
    async fn a_program_outside_of_a_bundle_says_so_and_does_not_crash() {
      assert_eq!(permission().await, NotificationPermission::Unavailable);
      let sent = show(SystemNotification {
        title: "Title".into(),
        body: None,
        id: None,
        opens: None,
      });
      assert!(sent.await.is_err());
      clear("x");
    }

    fn delivered() -> Vec<String> {
      let (tx, rx) = std::sync::mpsc::channel();
      let answer = RcBlock::new(move |list: NonNull<NSArray<UNNotification>>| {
        let ids = unsafe { list.as_ref() }
          .iter()
          .map(|item| item.request().identifier().to_string())
          .collect();
        let _ = tx.send(ids);
      });
      center()
        .unwrap()
        .getDeliveredNotificationsWithCompletionHandler(&answer);
      rx.recv().unwrap()
    }

    /// Needs the test program inside of a signed app bundle, not in a temporary
    /// folder, where the system refuses every notification: copy it to
    /// `T.app/Contents/MacOS/t`, give the bundle an identifier of its own,
    /// and start it with `open`. A provisional permission shows
    /// no question.
    #[tokio::test]
    #[ignore = "runs from an app bundle"]
    async fn a_bundle_delivers_a_notification_and_takes_it_away() {
      let options = UNAuthorizationOptions::Alert | UNAuthorizationOptions::Provisional;
      assert_eq!(request_for(options).await, NotificationPermission::Granted);
      assert_eq!(permission().await, NotificationPermission::Granted);
      show(SystemNotification {
        title: "An agent asks".into(),
        body: Some("Which address should I use?".into()),
        id: Some("agent-request-1".into()),
        opens: Some("attention".into()),
      })
      .await
      .unwrap();
      tokio::time::sleep(std::time::Duration::from_secs(1)).await;
      assert_eq!(delivered(), ["agent-request-1"]);
      clear("agent-request-1");
      tokio::time::sleep(std::time::Duration::from_secs(1)).await;
      assert!(delivered().is_empty());
    }
  }
}

#[cfg(all(not(target_os = "macos"), not(feature = "e2e")))]
mod platform {
  use super::{NotificationPermission, SystemNotification, APP};
  use std::sync::Mutex;
  use tauri::AppHandle;
  use tauri_plugin_notification::NotificationExt;

  /// What the newest notification opens: the plugin does not say which one was
  /// clicked.
  static OPENS: Mutex<Option<String>> = Mutex::new(None);

  pub fn setup(app: &AppHandle) {
    let _ = app.notification().on_action(|action| {
      if action.action_id() == "tap" {
        super::opened(OPENS.lock().ok().and_then(|opens| opens.clone()));
      }
    });
  }

  pub async fn permission() -> NotificationPermission {
    NotificationPermission::Granted
  }

  pub async fn request() -> NotificationPermission {
    NotificationPermission::Granted
  }

  pub async fn show(notification: SystemNotification) -> Result<(), String> {
    let app = APP.get().ok_or("the app is not ready")?;
    if let Ok(mut opens) = OPENS.lock() {
      *opens = notification.opens;
    }
    let mut builder = app.notification().builder().title(notification.title);
    if let Some(body) = notification.body {
      builder = builder.body(body);
    }
    builder.show().map_err(|e| e.to_string())
  }

  pub fn clear(_id: &str) {}

  pub fn settings_address(_identifier: &str) -> Option<String> {
    cfg!(windows).then(|| "ms-settings:notifications".to_string())
  }
}
