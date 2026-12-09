//! A launch never flashes: the page and the window start on the saved theme's
//! colors, and on macOS and Windows the window stays hidden until the page has
//! drawn itself, so the restored size and the first content land unseen.

use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;
use tauri::window::Color;
use tauri::{AppHandle, Manager, Theme};

/// GTK sizes a window only when it shows, so a page loaded in a hidden window
/// lays out at 0x0. On Linux the window shows at once, on its theme's colors.
pub const HIDDEN_UNTIL_READY: bool = cfg!(not(target_os = "linux"));

static SHOWN: AtomicBool = AtomicBool::new(false);
static BUILT: std::sync::OnceLock<std::time::Instant> = std::sync::OnceLock::new();

/// The longest the window stays hidden when the page never says it is ready.
const READY_DEADLINE: Duration = Duration::from_secs(4);

const LIGHT_BACKGROUND: Color = Color(255, 255, 255, 255);
const DARK_BACKGROUND: Color = Color(7, 7, 7, 255);

/// The saved theme, as the first paint needs it.
pub struct LaunchTheme {
  theme: String,
  custom_background: Option<String>,
}

impl LaunchTheme {
  pub fn load() -> Self {
    let settings = crate::settings_manager::SettingsManager::instance()
      .load_settings()
      .ok();
    Self {
      theme: settings
        .as_ref()
        .map_or_else(|| "system".to_string(), |settings| settings.theme.clone()),
      custom_background: settings
        .and_then(|settings| settings.custom_theme)
        .and_then(|colors: HashMap<String, String>| colors.get("--background").cloned()),
    }
  }

  /// The background the page will draw. `None` for the system theme before
  /// the window can tell which one the system uses.
  pub fn background(&self, system: Option<Theme>) -> Option<Color> {
    match self.theme.as_str() {
      "light" => Some(LIGHT_BACKGROUND),
      "dark" => Some(DARK_BACKGROUND),
      "custom" => Some(
        self
          .custom_background
          .as_deref()
          .and_then(hex_color)
          .unwrap_or(DARK_BACKGROUND),
      ),
      _ => system.map(|system| match system {
        Theme::Light => LIGHT_BACKGROUND,
        _ => DARK_BACKGROUND,
      }),
    }
  }

  /// Runs before the page's own scripts: the root element gets the theme's
  /// class, and a custom theme its background, so the first paint is themed.
  pub fn script(&self) -> String {
    let custom = (self.theme == "custom")
      .then(|| self.background(None))
      .flatten();
    let class = match (self.theme.as_str(), custom) {
      ("light", _) => "\"light\"".to_string(),
      ("dark", _) => "\"dark\"".to_string(),
      (_, Some(color)) if is_light(color) => "\"light\"".to_string(),
      (_, Some(_)) => "\"dark\"".to_string(),
      _ => {
        "matchMedia(\"(prefers-color-scheme: dark)\").matches ? \"dark\" : \"light\"".to_string()
      }
    };
    let background = custom
      .map(|Color(r, g, b, _)| {
        format!("root.style.setProperty(\"--background\", \"rgb({r} {g} {b})\", \"important\");")
      })
      .unwrap_or_default();
    format!(
      "(() => {{ const root = document.documentElement; root.classList.remove(\"light\", \"dark\"); root.classList.add({class}); {background} }})();"
    )
  }
}

fn is_light(Color(r, g, b, _): Color) -> bool {
  u32::from(r) * 299 + u32::from(g) * 587 + u32::from(b) * 114 > 128_000
}

/// `#rgb` or `#rrggbb`.
fn hex_color(value: &str) -> Option<Color> {
  let hex = value.trim().strip_prefix('#')?;
  let channel = |digits: &str| u8::from_str_radix(digits, 16).ok();
  match hex.len() {
    3 => {
      let mut channels = hex.chars().map(|digit| channel(&format!("{digit}{digit}")));
      Some(Color(
        channels.next()??,
        channels.next()??,
        channels.next()??,
        255,
      ))
    }
    6 => Some(Color(
      channel(hex.get(0..2)?)?,
      channel(hex.get(2..4)?)?,
      channel(hex.get(4..6)?)?,
      255,
    )),
    _ => None,
  }
}

/// After the window is built: its background follows the system theme when
/// the saved theme does, and a hidden window shows by the deadline if the
/// page never reports ready.
pub fn prepare(app: &AppHandle, window: &tauri::WebviewWindow, theme: &LaunchTheme) {
  let _ = BUILT.set(std::time::Instant::now());
  if let Some(background) = theme.background(window.theme().ok()) {
    if let Err(e) = window.set_background_color(Some(background)) {
      log::debug!("Window background not set err=\"{e}\"");
    }
  }
  if !HIDDEN_UNTIL_READY {
    SHOWN.store(true, Ordering::SeqCst);
    return;
  }
  let app = app.clone();
  tauri::async_runtime::spawn(async move {
    tokio::time::sleep(READY_DEADLINE).await;
    if !SHOWN.load(Ordering::SeqCst) {
      log::warn!(
        "Main window shown before the page was ready waited_ms={}",
        READY_DEADLINE.as_millis()
      );
      show(&app, false);
    }
  });
}

fn show(app: &AppHandle, ready: bool) {
  if SHOWN.swap(true, Ordering::SeqCst) {
    return;
  }
  if let Some(window) = app.get_webview_window("main") {
    let _ = window.show();
    let _ = window.set_focus();
  }
  log::info!(
    "Main window shown ready={ready} elapsed_ms={}",
    BUILT.get().map_or(0, |built| built.elapsed().as_millis())
  );
}

/// The page has drawn itself: a hidden window shows. Under a headless
/// automation driver it stays where the driver keeps it.
#[tauri::command]
pub fn main_window_ready(app: AppHandle) {
  if crate::headless_automation() {
    return;
  }
  show(&app, true);
}

#[cfg(test)]
mod tests {
  use super::*;

  fn launch(theme: &str, custom_background: Option<&str>) -> LaunchTheme {
    LaunchTheme {
      theme: theme.to_string(),
      custom_background: custom_background.map(str::to_string),
    }
  }

  #[test]
  fn the_window_starts_on_the_background_its_theme_draws() {
    assert_eq!(
      launch("light", None).background(Some(Theme::Dark)),
      Some(LIGHT_BACKGROUND)
    );
    assert_eq!(launch("dark", None).background(None), Some(DARK_BACKGROUND));
    assert_eq!(
      launch("system", None).background(Some(Theme::Light)),
      Some(LIGHT_BACKGROUND)
    );
    assert_eq!(
      launch("system", None).background(Some(Theme::Dark)),
      Some(DARK_BACKGROUND)
    );
    assert_eq!(launch("system", None).background(None), None);
    assert_eq!(
      launch("custom", Some("#1a1b26")).background(None),
      Some(Color(0x1a, 0x1b, 0x26, 255))
    );
    assert_eq!(
      launch("custom", Some(" #fff ")).background(None),
      Some(LIGHT_BACKGROUND)
    );
    assert_eq!(
      launch("custom", Some("oklch(1 0 0)")).background(None),
      Some(DARK_BACKGROUND)
    );
  }

  #[test]
  fn the_first_paint_gets_the_theme_class_and_a_custom_background() {
    assert!(launch("dark", None)
      .script()
      .contains("root.classList.add(\"dark\")"));
    assert!(launch("light", None)
      .script()
      .contains("root.classList.add(\"light\")"));
    assert!(launch("system", None)
      .script()
      .contains("prefers-color-scheme: dark"));
    let light_custom = launch("custom", Some("#eff1f5")).script();
    assert!(light_custom.contains("root.classList.add(\"light\")"));
    assert!(light_custom.contains("\"--background\", \"rgb(239 241 245)\""));
    let dark_custom = launch("custom", Some("#1e1e2e")).script();
    assert!(dark_custom.contains("root.classList.add(\"dark\")"));
    assert!(!launch("dark", None).script().contains("--background"));
  }
}
