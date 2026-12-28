//! The app's own icon as a status surface: how many things wait for the
//! person, a mark for a problem they have not seen, a progress bar, and a
//! request for attention. The frontend decides what to show
//! (`src/lib/app-attention.ts`); this module draws it on each platform.
//!
//! - macOS: the Dock badge ("3", or "!" for a mark) and the Dock progress bar.
//! - Windows: a taskbar overlay icon ("3", "9+", "!") and the taskbar progress.
//! - Linux: the launcher entry of the Unity LauncherEntry D-Bus API (count,
//!   progress, urgent), which Ubuntu's dock and KDE Plasma read. It has no
//!   label, so a mark shows nowhere there.
//!
//! The `app_icon_badges` setting turns all of it off. Nothing here reaches the
//! browser windows.

use crate::log_streak::Streak;
use serde::Deserialize;
use std::sync::Mutex;
use tauri::window::{ProgressBarState, ProgressBarStatus};
use tauri::{AppHandle, Manager, UserAttentionType};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum IconProgress {
  Percent { value: u8 },
  Unknown,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct AppIconState {
  /// Things that wait for the person.
  pub count: u32,
  /// A problem the person has not seen.
  pub mark: bool,
  pub progress: Option<IconProgress>,
  /// A new wait arrived while the window was not in front.
  pub attention: bool,
}

const EMPTY: AppIconState = AppIconState {
  count: 0,
  mark: false,
  progress: None,
  attention: false,
};

struct Icon {
  /// Read from the settings on first use.
  enabled: Option<bool>,
  wanted: AppIconState,
  shown: AppIconState,
}

static ICON: Mutex<Icon> = Mutex::new(Icon {
  enabled: None,
  wanted: EMPTY,
  shown: EMPTY,
});

static APPLY: Streak = Streak::new(module_path!(), "App icon update");

/// What the badge says: the count, or "!" for a mark alone.
#[cfg_attr(all(target_os = "linux", not(test)), allow(dead_code))]
fn badge_text(state: &AppIconState) -> Option<String> {
  match (state.count, state.mark) {
    (0, false) => None,
    (0, true) => Some("!".to_string()),
    (count, _) => Some(count.to_string()),
  }
}

/// The overlay has room for two glyphs.
#[cfg_attr(not(any(windows, test)), allow(dead_code))]
fn overlay_text(state: &AppIconState) -> Option<String> {
  match state.count {
    10.. => Some("9+".to_string()),
    _ => badge_text(state),
  }
}

#[cfg_attr(all(target_os = "linux", not(test)), allow(dead_code))]
fn progress_bar(progress: Option<IconProgress>) -> ProgressBarState {
  match progress {
    None => ProgressBarState {
      status: Some(ProgressBarStatus::None),
      progress: None,
    },
    Some(IconProgress::Unknown) => ProgressBarState {
      status: Some(ProgressBarStatus::Indeterminate),
      progress: None,
    },
    Some(IconProgress::Percent { value }) => ProgressBarState {
      status: Some(ProgressBarStatus::Normal),
      progress: Some(u64::from(value.min(100))),
    },
  }
}

fn apply(app: &AppHandle, shown: &AppIconState, next: &AppIconState) -> Result<(), String> {
  if shown == next {
    return Ok(());
  }
  let Some(window) = app.get_webview_window("main") else {
    return Ok(());
  };
  #[cfg(target_os = "linux")]
  linux::update(&app.package_info().name, next).map_err(|e| e.to_string())?;
  #[cfg(not(target_os = "linux"))]
  {
    if badge_text(shown) != badge_text(next) {
      show_badge(&window, next)?;
    }
    if shown.progress != next.progress {
      window
        .set_progress_bar(progress_bar(next.progress))
        .map_err(|e| e.to_string())?;
    }
  }
  if next.attention && !shown.attention {
    window
      .request_user_attention(Some(UserAttentionType::Informational))
      .map_err(|e| e.to_string())?;
  } else if shown.attention && !next.attention && !cfg!(target_os = "macos") {
    window
      .request_user_attention(None)
      .map_err(|e| e.to_string())?;
  }
  Ok(())
}

#[cfg(target_os = "macos")]
fn show_badge(window: &tauri::WebviewWindow, state: &AppIconState) -> Result<(), String> {
  window
    .set_badge_label(badge_text(state))
    .map_err(|e| e.to_string())
}

#[cfg(windows)]
fn show_badge(window: &tauri::WebviewWindow, state: &AppIconState) -> Result<(), String> {
  let image = overlay_text(state).map(|text| {
    let (rgba, size) = overlay::draw(&text);
    tauri::image::Image::new_owned(rgba, size, size)
  });
  window.set_overlay_icon(image).map_err(|e| e.to_string())
}

#[cfg(not(any(target_os = "macos", windows, target_os = "linux")))]
fn show_badge(_window: &tauri::WebviewWindow, _state: &AppIconState) -> Result<(), String> {
  Ok(())
}

/// Draw `wanted`, or nothing while the setting is off.
fn refresh(app: &AppHandle, icon: &mut Icon) {
  let enabled = *icon.enabled.get_or_insert_with(|| {
    crate::settings_manager::SettingsManager::instance()
      .load_settings()
      .map(|settings| settings.app_icon_badges)
      .unwrap_or(true)
  });
  let next = if enabled { icon.wanted.clone() } else { EMPTY };
  match apply(app, &icon.shown, &next) {
    Ok(()) => {
      APPLY.succeeded();
      icon.shown = next;
    }
    Err(err) => APPLY.failed(err),
  }
}

fn icon() -> std::sync::MutexGuard<'static, Icon> {
  ICON.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
}

#[tauri::command]
pub async fn set_app_icon_state(app: AppHandle, state: AppIconState) -> Result<(), String> {
  let mut icon = icon();
  icon.wanted = state;
  refresh(&app, &mut icon);
  Ok(())
}

/// Draw everything again, for a system that dropped what it was given.
pub fn redraw(app: &AppHandle) {
  let mut icon = icon();
  icon.shown = EMPTY;
  refresh(app, &mut icon);
}

/// The Settings switch: off clears the icon, on draws what waits.
pub fn set_enabled(app: &AppHandle, enabled: bool) {
  let mut icon = icon();
  if icon.enabled == Some(enabled) {
    return;
  }
  icon.enabled = Some(enabled);
  refresh(app, &mut icon);
}

#[cfg(target_os = "linux")]
mod linux {
  use super::{AppIconState, IconProgress};
  use gtk::gio;
  use gtk::glib::{self, prelude::ToVariant, Variant, VariantDict};

  const OBJECT_PATH: &str = "/com/donutbrowser/LauncherEntry";

  /// The .desktop file the launcher shows: the one that started the app,
  /// then the Flatpak and Snap names, then the package's.
  pub(super) fn desktop_id(
    launched: Option<&str>,
    flatpak_id: Option<&str>,
    snap_name: Option<&str>,
    package_name: &str,
  ) -> String {
    if let Some(name) = launched
      .and_then(|path| std::path::Path::new(path).file_name())
      .and_then(|name| name.to_str())
      .filter(|name| name.ends_with(".desktop"))
    {
      return name.to_string();
    }
    if let Some(id) = flatpak_id.filter(|id| !id.is_empty()) {
      return format!("{id}.desktop");
    }
    if let Some(snap) = snap_name.filter(|snap| !snap.is_empty()) {
      return format!("{snap}_{snap}.desktop");
    }
    format!("{package_name}.desktop")
  }

  /// A session bus to send to. Without one GLib would start its own
  /// dbus-daemon, which outlives the app.
  fn session_bus_known() -> bool {
    std::env::var_os("DBUS_SESSION_BUS_ADDRESS").is_some()
      || std::env::var_os("XDG_RUNTIME_DIR")
        .is_some_and(|dir| std::path::Path::new(&dir).join("bus").exists())
  }

  pub(super) fn update(package_name: &str, state: &AppIconState) -> Result<(), glib::Error> {
    if !session_bus_known() {
      return Ok(());
    }
    let env = |name: &str| std::env::var(name).ok();
    let app_uri = format!(
      "application://{}",
      desktop_id(
        env("GIO_LAUNCHED_DESKTOP_FILE").as_deref(),
        env("FLATPAK_ID").as_deref(),
        env("SNAP_NAME").as_deref(),
        package_name,
      )
    );
    let props = VariantDict::new(None);
    props.insert_value("count", &i64::from(state.count).to_variant());
    props.insert_value("count-visible", &(state.count > 0).to_variant());
    let (visible, value) = match state.progress {
      Some(IconProgress::Percent { value }) => (true, f64::from(value.min(100)) / 100.0),
      Some(IconProgress::Unknown) | None => (false, 0.0),
    };
    props.insert_value("progress", &value.to_variant());
    props.insert_value("progress-visible", &visible.to_variant());
    props.insert_value("urgent", &state.attention.to_variant());
    let params = Variant::tuple_from_iter([app_uri.to_variant(), props.end()]);
    gio::bus_get_sync(gio::BusType::Session, gio::Cancellable::NONE)?.emit_signal(
      None,
      OBJECT_PATH,
      "com.canonical.Unity.LauncherEntry",
      "Update",
      Some(&params),
    )
  }

  #[cfg(test)]
  mod tests {
    use super::desktop_id;

    #[test]
    fn desktop_id_prefers_the_launching_file() {
      assert_eq!(
        desktop_id(
          Some("/usr/share/applications/Donut.desktop"),
          Some("com.donutbrowser.DonutBrowser"),
          None,
          "Donut"
        ),
        "Donut.desktop"
      );
      assert_eq!(
        desktop_id(None, Some("com.donutbrowser.DonutBrowser"), None, "Donut"),
        "com.donutbrowser.DonutBrowser.desktop"
      );
      assert_eq!(
        desktop_id(None, None, Some("donutbrowser"), "Donut"),
        "donutbrowser_donutbrowser.desktop"
      );
      assert_eq!(
        desktop_id(Some("/tmp/not-a-desktop-file"), None, None, "Donut"),
        "Donut.desktop"
      );
    }
  }
}

/// The Windows overlay: a red disc with white pixel glyphs, drawn at 32 px so
/// it stays sharp at 16 px (100 %) and 32 px (200 %).
#[cfg_attr(not(any(windows, test)), allow(dead_code))]
mod overlay {
  pub const SIZE: u32 = 32;
  const SCALE: u32 = 2;
  const GLYPH_W: u32 = 5;
  const GLYPH_H: u32 = 7;
  /// Windows' own red for alerts.
  const DISC: [u8; 3] = [0xC4, 0x2B, 0x1C];
  const INK: [u8; 3] = [0xFF, 0xFF, 0xFF];

  fn glyph(c: char) -> Option<[u8; 7]> {
    Some(match c {
      '1' => [0x04, 0x0C, 0x04, 0x04, 0x04, 0x04, 0x0E],
      '2' => [0x0E, 0x11, 0x01, 0x02, 0x04, 0x08, 0x1F],
      '3' => [0x1F, 0x02, 0x04, 0x02, 0x01, 0x11, 0x0E],
      '4' => [0x02, 0x06, 0x0A, 0x12, 0x1F, 0x02, 0x02],
      '5' => [0x1F, 0x10, 0x1E, 0x01, 0x01, 0x11, 0x0E],
      '6' => [0x06, 0x08, 0x10, 0x1E, 0x11, 0x11, 0x0E],
      '7' => [0x1F, 0x01, 0x02, 0x04, 0x08, 0x08, 0x08],
      '8' => [0x0E, 0x11, 0x11, 0x0E, 0x11, 0x11, 0x0E],
      '9' => [0x0E, 0x11, 0x11, 0x0F, 0x01, 0x02, 0x0C],
      '+' => [0x00, 0x04, 0x04, 0x1F, 0x04, 0x04, 0x00],
      '!' => [0x04, 0x04, 0x04, 0x04, 0x04, 0x00, 0x04],
      _ => return None,
    })
  }

  /// RGBA pixels, `SIZE` square.
  pub fn draw(text: &str) -> (Vec<u8>, u32) {
    let mut rgba = vec![0u8; (SIZE * SIZE * 4) as usize];
    let center = SIZE as f32 / 2.0;
    for y in 0..SIZE {
      for x in 0..SIZE {
        let dx = x as f32 + 0.5 - center;
        let dy = y as f32 + 0.5 - center;
        // Edge pixels are covered in part, for a smooth rim.
        let coverage = (center - (dx * dx + dy * dy).sqrt() + 0.5).clamp(0.0, 1.0);
        let at = ((y * SIZE + x) * 4) as usize;
        rgba[at..at + 3].copy_from_slice(&DISC);
        rgba[at + 3] = (coverage * 255.0).round() as u8;
      }
    }
    let glyphs: Vec<[u8; 7]> = text.chars().filter_map(glyph).collect();
    let count = glyphs.len() as u32;
    if count == 0 {
      return (rgba, SIZE);
    }
    let width = (count * GLYPH_W + (count - 1)) * SCALE;
    let left = (SIZE - width) / 2;
    let top = (SIZE - GLYPH_H * SCALE) / 2;
    for (index, rows) in glyphs.iter().enumerate() {
      let origin = left + index as u32 * (GLYPH_W + 1) * SCALE;
      for (row, bits) in rows.iter().enumerate() {
        for col in 0..GLYPH_W {
          if bits & (1 << (GLYPH_W - 1 - col)) == 0 {
            continue;
          }
          for sy in 0..SCALE {
            for sx in 0..SCALE {
              let x = origin + col * SCALE + sx;
              let y = top + row as u32 * SCALE + sy;
              let at = ((y * SIZE + x) * 4) as usize;
              rgba[at..at + 3].copy_from_slice(&INK);
              rgba[at + 3] = 255;
            }
          }
        }
      }
    }
    (rgba, SIZE)
  }
}

#[cfg(test)]
mod tests {
  use super::*;

  fn state(count: u32, mark: bool) -> AppIconState {
    AppIconState {
      count,
      mark,
      ..EMPTY
    }
  }

  #[test]
  fn badge_says_the_count_or_a_mark() {
    assert_eq!(badge_text(&state(0, false)), None);
    assert_eq!(badge_text(&state(0, true)).as_deref(), Some("!"));
    assert_eq!(badge_text(&state(3, true)).as_deref(), Some("3"));
    assert_eq!(badge_text(&state(42, false)).as_deref(), Some("42"));
    assert_eq!(overlay_text(&state(9, false)).as_deref(), Some("9"));
    assert_eq!(overlay_text(&state(10, false)).as_deref(), Some("9+"));
    assert_eq!(overlay_text(&state(0, true)).as_deref(), Some("!"));
  }

  #[test]
  fn progress_maps_to_the_taskbar_states() {
    assert!(matches!(
      progress_bar(None).status,
      Some(ProgressBarStatus::None)
    ));
    let unknown = progress_bar(Some(IconProgress::Unknown));
    assert!(matches!(
      unknown.status,
      Some(ProgressBarStatus::Indeterminate)
    ));
    let half = progress_bar(Some(IconProgress::Percent { value: 50 }));
    assert!(matches!(half.status, Some(ProgressBarStatus::Normal)));
    assert_eq!(half.progress, Some(50));
    let over = progress_bar(Some(IconProgress::Percent { value: 250 }));
    assert_eq!(over.progress, Some(100));
  }

  #[test]
  fn state_reads_the_frontend_payload() {
    let state: AppIconState = serde_json::from_value(serde_json::json!({
      "count": 2,
      "mark": true,
      "progress": { "kind": "percent", "value": 40 },
      "attention": true,
    }))
    .unwrap();
    assert_eq!(state.progress, Some(IconProgress::Percent { value: 40 }));
    let state: AppIconState = serde_json::from_value(serde_json::json!({
      "count": 0,
      "mark": false,
      "progress": { "kind": "unknown" },
      "attention": false,
    }))
    .unwrap();
    assert_eq!(state.progress, Some(IconProgress::Unknown));
  }

  #[test]
  fn overlay_is_a_disc_with_centered_glyphs() {
    let size = overlay::SIZE as usize;
    let pixel = |rgba: &[u8], x: usize, y: usize| {
      let at = (y * size + x) * 4;
      [rgba[at], rgba[at + 1], rgba[at + 2], rgba[at + 3]]
    };
    let (blank, side) = overlay::draw("");
    assert_eq!(side, overlay::SIZE);
    assert_eq!(blank.len(), size * size * 4);
    // Corners are clear, the middle is the disc.
    assert_eq!(pixel(&blank, 0, 0)[3], 0);
    assert_eq!(pixel(&blank, 16, 16), [0xC4, 0x2B, 0x1C, 255]);
    // "!" is one column wide at its middle: the disc's center column is ink.
    let (bang, _) = overlay::draw("!");
    assert_eq!(pixel(&bang, 16, 10), [255, 255, 255, 255]);
    assert_eq!(pixel(&bang, 12, 10)[0], 0xC4);
    // "9+" has ink in both halves and none outside the disc.
    let (many, _) = overlay::draw("9+");
    let ink = |x0: usize, x1: usize| {
      (x0..x1).any(|x| (0..size).any(|y| pixel(&many, x, y) == [255, 255, 255, 255]))
    };
    assert!(ink(0, 16));
    assert!(ink(16, 32));
    assert!(!ink(0, 5));
  }
}
