//! Live view of running profiles: each window's page as it changes
//! (`Page.startScreencast`), and the person's pointer, wheel and keys sent
//! back to it. One page socket per profile. Frames reach the app as
//! `live-view-frame` events at the rate the view asked for: the browser sends
//! the next frame only after the last one is acknowledged, so a late
//! acknowledgement is the rate limit. Part of browser automation, as the
//! previews are.

use std::collections::HashMap;
use std::sync::{LazyLock, Mutex};
use std::time::Duration;

use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use tokio::sync::mpsc;
use tokio::time::Instant;

const FRAME_EVENT: &str = "live-view-frame";
const ENDED_EVENT: &str = "live-view-ended";
const MAX_SIDE: u32 = 2560;
const MAX_FPS: u32 = 30;
const QUALITY: u8 = 70;
/// Reply ids of the commands whose answers the stream reads.
const HISTORY_ID: u64 = 1;

static STREAMS: LazyLock<Mutex<HashMap<String, Stream>>> = LazyLock::new(Default::default);
static START_FAILURES: crate::log_streak::KeyedStreak =
  crate::log_streak::KeyedStreak::new(module_path!(), "Live view start");
static NEXT_GENERATION: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);

struct Stream {
  generation: u64,
  control: mpsc::UnboundedSender<Control>,
}

fn streams() -> std::sync::MutexGuard<'static, HashMap<String, Stream>> {
  STREAMS
    .lock()
    .unwrap_or_else(std::sync::PoisonError::into_inner)
}

/// How large and how often a view wants the pictures.
#[derive(Debug, Clone, Copy, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ViewSize {
  max_width: u32,
  max_height: u32,
  fps: u32,
}

impl ViewSize {
  fn bounded(self) -> Self {
    Self {
      max_width: self.max_width.clamp(160, MAX_SIDE),
      max_height: self.max_height.clamp(120, MAX_SIDE),
      fps: self.fps.clamp(1, MAX_FPS),
    }
  }

  fn interval(self) -> Duration {
    Duration::from_millis(1000 / u64::from(self.fps))
  }
}

#[derive(Debug, Clone, Copy, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub enum MouseAction {
  Move,
  Down,
  Up,
}

#[derive(Debug, Clone, Copy, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub enum KeyAction {
  Down,
  Up,
}

/// A person's input on the picture. Pointer positions are fractions of the
/// picture, so the view never needs the page's size.
#[derive(Debug, Clone, Deserialize)]
#[serde(
  tag = "kind",
  rename_all = "camelCase",
  rename_all_fields = "camelCase"
)]
pub enum LiveInput {
  Mouse {
    action: MouseAction,
    x: f64,
    y: f64,
    /// `none`, `left`, `middle`, `right`, `back` or `forward`.
    button: String,
    buttons: u32,
    click_count: u32,
    modifiers: u32,
  },
  Wheel {
    x: f64,
    y: f64,
    delta_x: f64,
    delta_y: f64,
    modifiers: u32,
  },
  Key {
    action: KeyAction,
    key: String,
    code: String,
    text: Option<String>,
    key_code: u32,
    modifiers: u32,
    /// Editing commands a macOS shortcut runs (`selectAll`, `copy`, ...):
    /// a key event alone does not run them there.
    #[serde(default)]
    commands: Vec<String>,
  },
  /// Text to insert as typed, as a paste.
  Text { text: String },
}

const MODIFIER_CTRL: u32 = 2;
const MODIFIER_META: u32 = 4;

impl LiveInput {
  /// The CDP command for this input, on a viewport of `width` x `height`
  /// CSS pixels.
  fn command(&self, width: f64, height: f64) -> (&'static str, Value) {
    let at = |x: f64, y: f64| (x.clamp(0.0, 1.0) * width, y.clamp(0.0, 1.0) * height);
    match self {
      Self::Mouse {
        action,
        x,
        y,
        button,
        buttons,
        click_count,
        modifiers,
      } => {
        let (x, y) = at(*x, *y);
        let kind = match action {
          MouseAction::Move => "mouseMoved",
          MouseAction::Down => "mousePressed",
          MouseAction::Up => "mouseReleased",
        };
        let button = match button.as_str() {
          "left" | "middle" | "right" | "back" | "forward" => button.as_str(),
          _ => "none",
        };
        (
          "Input.dispatchMouseEvent",
          json!({
            "type": kind, "x": x, "y": y, "button": button, "buttons": buttons,
            "clickCount": click_count, "modifiers": modifiers,
          }),
        )
      }
      Self::Wheel {
        x,
        y,
        delta_x,
        delta_y,
        modifiers,
      } => {
        let (x, y) = at(*x, *y);
        (
          "Input.dispatchMouseEvent",
          json!({
            "type": "mouseWheel", "x": x, "y": y, "deltaX": delta_x, "deltaY": delta_y,
            "modifiers": modifiers,
          }),
        )
      }
      Self::Key {
        action,
        key,
        code,
        text,
        key_code,
        modifiers,
        commands,
      } => {
        // A key with Ctrl or Cmd is a shortcut, not text.
        let text = text
          .as_deref()
          .filter(|text| !text.is_empty() && modifiers & (MODIFIER_CTRL | MODIFIER_META) == 0);
        let kind = match (action, text) {
          (KeyAction::Up, _) => "keyUp",
          (KeyAction::Down, Some(_)) => "keyDown",
          (KeyAction::Down, None) => "rawKeyDown",
        };
        let mut params = json!({
          "type": kind, "key": key, "code": code, "windowsVirtualKeyCode": key_code,
          "modifiers": modifiers,
        });
        if let Some(text) = text {
          params["text"] = json!(text);
          params["unmodifiedText"] = json!(text);
        }
        if *action == KeyAction::Down && !commands.is_empty() {
          params["commands"] = json!(commands);
        }
        ("Input.dispatchKeyEvent", params)
      }
      Self::Text { text } => ("Input.insertText", json!({ "text": text })),
    }
  }
}

enum Control {
  Size(ViewSize),
  Input(LiveInput),
  Stop,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
struct Frame<'a> {
  profile_id: &'a str,
  /// JPEG data URL.
  image: String,
  /// The page's viewport in CSS pixels.
  width: f64,
  height: f64,
  /// Host of the page in view, empty for a blank or internal page.
  host: &'a str,
}

/// Starts the live view of a running profile, or changes the size and rate
/// of the one running. False when the profile does not run on this device.
#[tauri::command]
pub async fn start_live_view(profile_id: String, size: ViewSize) -> Result<bool, String> {
  let size = size.bounded();
  if let Some(stream) = streams().get(&profile_id) {
    if stream.control.send(Control::Size(size)).is_ok() {
      return Ok(true);
    }
  }
  let Some(profile) = crate::profile_previews::viewable_profile(&profile_id).await? else {
    return Ok(false);
  };
  // A page mid-navigation or a browser still starting: the view tries again.
  let connected = match crate::cdp_target::resolve(&profile).await {
    Ok(target) if target.is_remote() => return Ok(false),
    Ok(target) => target.connect().await.map_err(|e| e.to_string()),
    Err(e) => Err(e.to_string()),
  };
  let connection = match connected {
    Ok(connection) => {
      START_FAILURES.succeeded(&format!("profile={profile_id}"));
      connection
    }
    Err(e) => {
      START_FAILURES.failed(&format!("profile={profile_id}"), e);
      return Ok(false);
    }
  };

  let (control, receiver) = mpsc::unbounded_channel();
  let generation = NEXT_GENERATION.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
  if let Some(previous) = streams().insert(
    profile_id.clone(),
    Stream {
      generation,
      control,
    },
  ) {
    let _ = previous.control.send(Control::Stop);
  }
  log::info!("Live view started profile={profile_id}");
  tauri::async_runtime::spawn(async move {
    let started = Instant::now();
    let ended = run(&profile_id, connection, size, receiver).await;
    let mine = {
      let mut all = streams();
      let mine = all
        .get(&profile_id)
        .is_some_and(|stream| stream.generation == generation);
      if mine {
        all.remove(&profile_id);
      }
      mine
    };
    match ended {
      Ok(how) => log::info!(
        "Live view stopped profile={profile_id} how={how} elapsed_ms={}",
        started.elapsed().as_millis()
      ),
      Err(e) => log::warn!(
        "Live view ended profile={profile_id} elapsed_ms={} err=\"{e}\"",
        started.elapsed().as_millis()
      ),
    }
    if mine {
      let _ = crate::events::emit(ENDED_EVENT, json!({ "profileId": profile_id }));
    }
  });
  Ok(true)
}

#[tauri::command]
pub async fn stop_live_view(profile_id: String) -> Result<(), String> {
  if let Some(stream) = streams().remove(&profile_id) {
    let _ = stream.control.send(Control::Stop);
  }
  Ok(())
}

/// Sends the person's input to the page of a live view. False when no view of
/// the profile runs.
#[tauri::command]
pub async fn live_view_input(profile_id: String, input: LiveInput) -> Result<bool, String> {
  crate::human_activity::note_view_input(&profile_id);
  Ok(
    streams()
      .get(&profile_id)
      .is_some_and(|stream| stream.control.send(Control::Input(input)).is_ok()),
  )
}

async fn start_screencast(
  connection: &mut crate::cdp_target::CdpConnection,
  id: &mut u64,
  size: ViewSize,
) -> Result<(), String> {
  *id += 1;
  connection
    .send_command(
      *id,
      "Page.startScreencast",
      json!({
        "format": "jpeg", "quality": QUALITY,
        "maxWidth": size.max_width, "maxHeight": size.max_height,
      }),
    )
    .await
    .map_err(|e| e.to_string())
}

/// Streams until the view stops (`Ok` with how) or the page goes (`Err`).
async fn run(
  profile_id: &str,
  mut connection: crate::cdp_target::CdpConnection,
  mut size: ViewSize,
  mut control: mpsc::UnboundedReceiver<Control>,
) -> Result<&'static str, String> {
  let mut id = HISTORY_ID;
  connection
    .send_command(id, "Page.getNavigationHistory", json!({}))
    .await
    .map_err(|e| e.to_string())?;
  id += 1;
  connection
    .send_command(id, "Page.enable", json!({}))
    .await
    .map_err(|e| e.to_string())?;
  start_screencast(&mut connection, &mut id, size).await?;

  let mut viewport = (0.0_f64, 0.0_f64);
  let mut host = String::new();
  // The frame waiting for its acknowledgement, and when it is due.
  let mut pending_ack: Option<(Value, Instant)> = None;
  let mut last_ack = Instant::now() - size.interval();
  let result = loop {
    let ack_due = pending_ack.as_ref().map(|(_, due)| *due);
    tokio::select! {
      message = connection.next_text() => {
        let text = match message {
          None => break Err("the page closed".to_string()),
          Some(Err(e)) => break Err(e.to_string()),
          Some(Ok(text)) => text,
        };
        let Ok(message) = serde_json::from_str::<Value>(&text) else {
          continue;
        };
        match message["method"].as_str() {
          Some("Page.screencastFrame") => {
            let params = &message["params"];
            let metadata = &params["metadata"];
            viewport = (
              metadata["deviceWidth"].as_f64().unwrap_or(viewport.0),
              metadata["deviceHeight"].as_f64().unwrap_or(viewport.1),
            );
            if let Some(data) = params["data"].as_str() {
              let _ = crate::events::emit(
                FRAME_EVENT,
                Frame {
                  profile_id,
                  image: format!("data:image/jpeg;base64,{data}"),
                  width: viewport.0,
                  height: viewport.1,
                  host: &host,
                },
              );
            }
            pending_ack = Some((
              params["sessionId"].clone(),
              (last_ack + size.interval()).max(Instant::now()),
            ));
          }
          Some("Page.frameNavigated") if message["params"]["frame"]["parentId"].is_null() => {
            host = message["params"]["frame"]["url"]
              .as_str()
              .map(crate::profile_previews::host_of_url)
              .unwrap_or_default();
          }
          None if message["id"].as_u64() == Some(HISTORY_ID) => {
            host = crate::profile_previews::current_host(&message["result"]);
          }
          _ => {}
        }
      }
      () = tokio::time::sleep_until(ack_due.unwrap_or_else(Instant::now)), if ack_due.is_some() => {
        if let Some((session, _)) = pending_ack.take() {
          id += 1;
          if let Err(e) = connection
            .send_command(id, "Page.screencastFrameAck", json!({ "sessionId": session }))
            .await
          {
            break Err(e.to_string());
          }
          last_ack = Instant::now();
        }
      }
      command = control.recv() => match command {
        None | Some(Control::Stop) => break Ok("stopped"),
        Some(Control::Size(next)) => {
          size = next;
          pending_ack = None;
          id += 1;
          let _ = connection.send_command(id, "Page.stopScreencast", json!({})).await;
          if let Err(e) = start_screencast(&mut connection, &mut id, size).await {
            break Err(e);
          }
        }
        Some(Control::Input(input)) => {
          if viewport.0 <= 0.0 {
            continue;
          }
          let (method, params) = input.command(viewport.0, viewport.1);
          id += 1;
          if let Err(e) = connection.send_command(id, method, params).await {
            log::debug!("Live view input not sent profile={profile_id} err=\"{e}\"");
          }
        }
      }
    }
  };
  id += 1;
  let _ = connection
    .send_command(id, "Page.stopScreencast", json!({}))
    .await;
  connection.close().await;
  result
}

#[cfg(test)]
mod tests {
  use super::*;

  #[test]
  fn a_pointer_lands_where_it_points_on_the_page() {
    let click = LiveInput::Mouse {
      action: MouseAction::Down,
      x: 0.5,
      y: 0.25,
      button: "left".to_string(),
      buttons: 1,
      click_count: 1,
      modifiers: 0,
    };
    let (method, params) = click.command(1280.0, 800.0);
    assert_eq!(method, "Input.dispatchMouseEvent");
    assert_eq!(params["type"], "mousePressed");
    assert_eq!(params["x"], 640.0);
    assert_eq!(params["y"], 200.0);
    assert_eq!(params["button"], "left");

    let outside = LiveInput::Wheel {
      x: 1.4,
      y: -0.2,
      delta_x: 0.0,
      delta_y: 120.0,
      modifiers: 0,
    };
    let (_, params) = outside.command(1280.0, 800.0);
    assert_eq!(
      (params["x"].clone(), params["y"].clone()),
      (json!(1280.0), json!(0.0))
    );
  }

  #[test]
  fn a_key_with_text_types_it_and_a_shortcut_does_not() {
    let key = |text: Option<&str>, modifiers: u32, commands: Vec<String>| LiveInput::Key {
      action: KeyAction::Down,
      key: "a".to_string(),
      code: "KeyA".to_string(),
      text: text.map(str::to_string),
      key_code: 65,
      modifiers,
      commands,
    };
    let (_, typed) = key(Some("a"), 0, vec![]).command(1.0, 1.0);
    assert_eq!(typed["type"], "keyDown");
    assert_eq!(typed["text"], "a");

    let (_, select_all) =
      key(Some("a"), MODIFIER_META, vec!["selectAll".to_string()]).command(1.0, 1.0);
    assert_eq!(select_all["type"], "rawKeyDown");
    assert!(select_all.get("text").is_none());
    assert_eq!(select_all["commands"], json!(["selectAll"]));
  }

  #[test]
  fn input_reads_the_shape_the_view_sends() {
    let input: LiveInput = serde_json::from_value(json!({
      "kind": "wheel", "x": 0.1, "y": 0.2, "deltaX": 0, "deltaY": 40, "modifiers": 0,
    }))
    .unwrap();
    assert!(matches!(input, LiveInput::Wheel { delta_y, .. } if delta_y == 40.0));
    let size: ViewSize =
      serde_json::from_value(json!({ "maxWidth": 99999, "maxHeight": 10, "fps": 0 })).unwrap();
    let size = size.bounded();
    assert_eq!(
      (size.max_width, size.max_height, size.fps),
      (MAX_SIDE, 120, 1)
    );
  }
}
