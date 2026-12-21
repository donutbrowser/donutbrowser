//! JFT Browser identity: the one place that names the product, its data
//! directories and where it looks for its own releases. Keeping these here
//! (instead of string literals across the crate) keeps merges from upstream
//! Donut Browser small.

/// The product name shown in window titles, the tray and generated manifests.
pub const PRODUCT_NAME: &str = "JFT Browser";

/// Directory name under the platform data/cache roots. Different from
/// upstream's `DonutBrowser`, so both apps can be installed side by side
/// without sharing profiles, settings or secrets.
pub const APP_DIR_NAME: &str = "JFTBrowser";
pub const APP_DIR_NAME_DEV: &str = "JFTBrowserDev";

/// GitHub repository whose releases the built-in updater reads when no
/// update server is configured. Overridable at build time with
/// `JFT_RELEASES_REPO=owner/name`.
pub const DEFAULT_RELEASES_REPO: &str = "JFT-git/donutbrowser";

/// Source code location offered to users (AGPL-3.0 section 13).
pub const SOURCE_URL: &str = "https://github.com/JFT-git/donutbrowser";

/// The upstream project JFT Browser is derived from (attribution).
pub const UPSTREAM_NAME: &str = "Donut Browser";
pub const UPSTREAM_URL: &str = "https://github.com/donutbrowser/donutbrowser";

pub fn releases_repo() -> &'static str {
  option_env!("JFT_RELEASES_REPO").unwrap_or(DEFAULT_RELEASES_REPO)
}

pub fn releases_api_url() -> String {
  format!("https://api.github.com/repos/{}", releases_repo())
}

pub fn release_page_url(tag: &str) -> String {
  format!("https://github.com/{}/releases/tag/{tag}", releases_repo())
}

#[cfg(test)]
mod tests {
  use super::*;

  #[test]
  fn app_dirs_do_not_collide_with_upstream() {
    for name in [APP_DIR_NAME, APP_DIR_NAME_DEV] {
      assert!(!name.starts_with("Donut"), "{name}");
    }
  }

  #[test]
  fn release_urls_point_at_the_jft_repository() {
    assert_eq!(
      releases_api_url(),
      format!("https://api.github.com/repos/{}", releases_repo())
    );
    assert!(release_page_url("v1.0.0").ends_with("/releases/tag/v1.0.0"));
    assert!(!releases_repo().starts_with("donutbrowser/"));
  }
}
