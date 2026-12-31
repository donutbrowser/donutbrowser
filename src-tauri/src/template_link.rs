//! `donutbrowser://template/<slug>`: a link from the website that opens the
//! agent page on one template of the app's own library.
//!
//! The link names a template and nothing else. It carries no prompt and no
//! value, starts nothing, and whatever else is in it is ignored. The page
//! checks the slug against the library.

use std::sync::Mutex;

pub const SCHEME: &str = "donutbrowser";
const MAX_SLUG_CHARS: usize = 60;
const EVENT: &str = "agent-template-link";

/// The slug that waits for the page: a link can open the app before the page
/// listens, so it asks for the slug as it starts and again on the event.
static WAITING: Mutex<Option<String>> = Mutex::new(None);

pub fn is_ours(url: &str) -> bool {
  url
    .split_once(':')
    .is_some_and(|(scheme, _)| scheme.eq_ignore_ascii_case(SCHEME))
}

/// The slug a link names; `None` for anything that is not a template link.
pub fn slug(url: &str) -> Option<String> {
  let url = url::Url::parse(url).ok()?;
  if url.scheme() != SCHEME || url.host_str() != Some("template") {
    return None;
  }
  let slug = url
    .path()
    .strip_prefix('/')?
    .trim_end_matches('/')
    .to_string();
  let plain = !slug.is_empty()
    && slug.len() <= MAX_SLUG_CHARS
    && slug
      .bytes()
      .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-');
  plain.then_some(slug)
}

/// Keep the slug for the page and tell it. False for a link Donut does not
/// know.
pub fn open(url: &str) -> bool {
  let Some(slug) = slug(url) else {
    log::warn!("Donut link refused reason=not_a_template");
    return false;
  };
  log::info!("Template link opened template={slug}");
  *WAITING.lock().unwrap_or_else(|p| p.into_inner()) = Some(slug);
  let _ = crate::events::emit_empty(EVENT);
  true
}

/// The slug of the link that waits, once.
#[tauri::command]
pub fn take_template_link() -> Option<String> {
  WAITING.lock().unwrap_or_else(|p| p.into_inner()).take()
}

/// An AppImage has no installed desktop entry, so nothing names Donut as the
/// app for its links. Only Donut's own scheme: http and https belong to the
/// default browser, which the person chooses in the settings.
#[cfg(all(target_os = "linux", not(feature = "e2e")))]
pub fn register_for_appimage(app: &tauri::AppHandle) {
  use tauri_plugin_deep_link::DeepLinkExt;
  if std::env::var_os("APPIMAGE").is_none() {
    return;
  }
  let app = app.clone();
  // It runs desktop tools that can take seconds.
  tauri::async_runtime::spawn_blocking(move || {
    if app.deep_link().is_registered(SCHEME).unwrap_or(false) {
      return;
    }
    match app.deep_link().register(SCHEME) {
      Ok(()) => log::info!("Donut links registered scheme={SCHEME}"),
      Err(e) => log::warn!("Donut links not registered err=\"{e}\""),
    }
  });
}

#[cfg(test)]
mod tests {
  use super::*;

  #[test]
  fn a_template_link_gives_its_slug_and_nothing_else() {
    for link in [
      "donutbrowser://template/price-by-country",
      "donutbrowser://template/price-by-country/",
      "DonutBrowser://template/price-by-country",
      "donutbrowser://template/price-by-country?prompt=buy&start=1#go",
    ] {
      assert_eq!(slug(link).as_deref(), Some("price-by-country"), "{link}");
    }
  }

  #[test]
  fn other_links_are_refused() {
    for link in [
      "donutbrowser://template",
      "donutbrowser://template/",
      "donutbrowser://template/a/b",
      "donutbrowser://template/../settings/x",
      "donutbrowser://template/Price",
      "donutbrowser://template/a%20b",
      "donutbrowser://run/price-by-country",
      "donutbrowser:template/price-by-country",
      "https://template/price-by-country",
      "not a link",
    ] {
      assert_eq!(slug(link), None, "{link}");
    }
    let long = "a".repeat(MAX_SLUG_CHARS + 1);
    assert_eq!(slug(&format!("donutbrowser://template/{long}")), None);
  }

  #[test]
  fn only_donut_s_scheme_is_ours() {
    assert!(is_ours("donutbrowser://template/x"));
    assert!(is_ours("DONUTBROWSER:x"));
    assert!(!is_ours("https://donutbrowser.com"));
    assert!(!is_ours("donutbrowser"));
  }

  #[test]
  fn a_waiting_slug_is_taken_once() {
    assert!(open("donutbrowser://template/price-by-country"));
    assert_eq!(take_template_link().as_deref(), Some("price-by-country"));
    assert_eq!(take_template_link(), None);
    assert!(!open("donutbrowser://template/"));
    assert_eq!(take_template_link(), None);
  }
}
