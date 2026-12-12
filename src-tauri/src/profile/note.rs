//! A profile's note: text, an icon and a color, edited as one.
//!
//! The text is a small Markdown subset (bold, italic, links, line breaks and
//! bullet lists) that older apps show as plain text; `src/lib/note-format.ts`
//! draws it. The icon and the color are names from fixed sets the app draws,
//! kept in the same order in that file.

use super::types::BrowserProfile;

pub const NOTE_ICONS: &[&str] = &[
  "star", "flag", "alert", "check", "clock", "dollar", "lock", "user", "bug", "heart", "fire",
  "pin", "bookmark", "key", "mail", "phone", "cart", "ban", "zap", "info",
];

/// Theme colors, so a note reads well in every theme.
pub const NOTE_COLORS: &[&str] = &[
  "primary",
  "success",
  "warning",
  "destructive",
  "chart-1",
  "chart-2",
  "chart-3",
  "chart-4",
  "chart-5",
];

fn trimmed(value: Option<String>) -> Option<String> {
  value
    .map(|v| v.trim().to_string())
    .filter(|v| !v.is_empty())
}

fn one_of(value: Option<String>, names: &[&str], code: &str) -> Result<Option<String>, String> {
  match trimmed(value).map(|v| v.to_lowercase()) {
    Some(name) if !names.contains(&name.as_str()) => Err(crate::backend_error(code)),
    name => Ok(name),
  }
}

/// An icon name in its stored form; empty is none.
pub fn checked_icon(value: Option<String>) -> Result<Option<String>, String> {
  one_of(value, NOTE_ICONS, "NOTE_ICON_INVALID")
}

/// A color name in its stored form; empty is none.
pub fn checked_color(value: Option<String>) -> Result<Option<String>, String> {
  one_of(value, NOTE_COLORS, "NOTE_COLOR_INVALID")
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ProfileNote {
  pub text: Option<String>,
  pub icon: Option<String>,
  pub color: Option<String>,
}

impl ProfileNote {
  /// A whole note, each part checked; an empty part is none.
  pub fn checked(
    text: Option<String>,
    icon: Option<String>,
    color: Option<String>,
  ) -> Result<Self, String> {
    Ok(Self {
      text: trimmed(text),
      icon: checked_icon(icon)?,
      color: checked_color(color)?,
    })
  }

  pub fn of(profile: &BrowserProfile) -> Self {
    Self {
      text: profile.note.clone(),
      icon: profile.note_icon.clone(),
      color: profile.note_color.clone(),
    }
  }

  /// This note with the parts given replaced, as REST and MCP take a change:
  /// a part left out stays, an empty one clears.
  pub fn with(
    self,
    text: Option<String>,
    icon: Option<String>,
    color: Option<String>,
  ) -> Result<Self, String> {
    Self::checked(text.or(self.text), icon.or(self.icon), color.or(self.color))
  }

  /// Puts the note on the profile. Returns whether anything changed.
  pub fn apply_to(self, profile: &mut BrowserProfile) -> bool {
    if Self::of(profile) == self {
      return false;
    }
    profile.note = self.text;
    profile.note_icon = self.icon;
    profile.note_color = self.color;
    true
  }
}

#[cfg(test)]
mod tests {
  use super::*;

  #[test]
  fn names_are_checked_and_stored_lowercase() {
    assert_eq!(
      checked_icon(Some(" Star ".into())).unwrap().as_deref(),
      Some("star")
    );
    assert_eq!(checked_icon(Some("  ".into())).unwrap(), None);
    assert_eq!(checked_icon(None).unwrap(), None);
    assert!(checked_icon(Some("rocket".into()))
      .unwrap_err()
      .contains("NOTE_ICON_INVALID"));
    assert_eq!(
      checked_color(Some("chart-3".into())).unwrap().as_deref(),
      Some("chart-3")
    );
    assert!(checked_color(Some("#ff0000".into()))
      .unwrap_err()
      .contains("NOTE_COLOR_INVALID"));
  }

  #[test]
  fn a_change_keeps_what_it_leaves_out_and_clears_what_is_empty() {
    let note = ProfileNote::checked(
      Some("**Paid** till May".into()),
      Some("dollar".into()),
      None,
    )
    .unwrap();
    let changed = note
      .clone()
      .with(None, Some(String::new()), Some("success".into()))
      .unwrap();
    assert_eq!(changed.text.as_deref(), Some("**Paid** till May"));
    assert_eq!(changed.icon, None);
    assert_eq!(changed.color.as_deref(), Some("success"));
    assert!(note.with(None, Some("nope".into()), None).is_err());
  }

  #[test]
  fn the_same_note_again_is_not_a_change() {
    let mut profile = BrowserProfile::default();
    let note = ProfileNote::checked(Some(" a\n- b ".into()), Some("pin".into()), None).unwrap();
    assert!(note.clone().apply_to(&mut profile));
    assert_eq!(profile.note.as_deref(), Some("a\n- b"));
    assert_eq!(profile.note_icon.as_deref(), Some("pin"));
    assert!(!note.apply_to(&mut profile));
  }

  #[test]
  fn an_older_profile_file_reads_without_icon_or_color_and_writes_none() {
    let profile: BrowserProfile = serde_json::from_value(serde_json::json!({
      "id": uuid::Uuid::new_v4(),
      "name": "Old",
      "browser": "wayfern",
      "version": "1",
      "note": "plain"
    }))
    .unwrap();
    assert_eq!(profile.note_icon, None);
    let written = serde_json::to_value(&profile).unwrap();
    assert!(written.get("note_icon").is_none());
    assert!(written.get("note_color").is_none());
  }

  /// The app draws exactly these names; a name only one side knows would
  /// either be refused or drawn as nothing.
  #[test]
  fn the_frontend_draws_the_same_names() {
    let source = include_str!("../../../src/lib/note-format.ts");
    let names = |constant: &str| -> Vec<String> {
      let start = source
        .find(&format!("export const {constant} = ["))
        .unwrap_or_else(|| panic!("{constant} in note-format.ts"));
      let list = &source[start..];
      let list = &list[list.find('[').unwrap() + 1..list.find(']').unwrap()];
      list
        .split(',')
        .map(|item| item.trim().trim_matches('"').to_string())
        .filter(|item| !item.is_empty())
        .collect()
    };
    assert_eq!(names("NOTE_ICONS"), NOTE_ICONS);
    assert_eq!(names("NOTE_COLORS"), NOTE_COLORS);
  }
}
