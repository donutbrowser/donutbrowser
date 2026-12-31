//! A person's input on a live picture, as commands to the page. Part of browser
//! automation, unlike the picture itself.

use serde::Deserialize;
use serde_json::{json, Value};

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
  pub fn command(&self, width: f64, height: f64) -> (&'static str, Value) {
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
  fn input_reads_the_shape_the_page_sends() {
    let input: LiveInput = serde_json::from_value(json!({
      "kind": "wheel", "x": 0.1, "y": 0.2, "deltaX": 0, "deltaY": 40, "modifiers": 0,
    }))
    .unwrap();
    assert!(matches!(input, LiveInput::Wheel { delta_y, .. } if delta_y == 40.0));
  }
}
