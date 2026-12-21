//! JFT Browser deployment modes.
//!
//! - `Local`: no account, no server. Everything stays on this device. Default.
//! - `SelfHosted`: profiles sync and back up to the organisation's own sync
//!   server (`donut-sync` behind JFT Server) with a shared token.
//! - `Enterprise`: the device signs in to JFT Server, which owns users, roles,
//!   quotas, policies and the audit log.
//!
//! The vendor cloud of upstream Donut Browser is never required. Signing in to
//! it is refused unless `JFT_ALLOW_DONUT_CLOUD=1` is set for compatibility
//! testing.

use serde::{Deserialize, Serialize};

use crate::settings_manager::SettingsManager;

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DeploymentMode {
  #[default]
  Local,
  SelfHosted,
  Enterprise,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct DeploymentConfig {
  pub mode: DeploymentMode,
  pub enterprise_server_url: Option<String>,
  pub update_server_url: Option<String>,
  /// Whether this device has a sync server configured (Self-Hosted mode).
  pub sync_server_configured: bool,
}

pub fn donut_cloud_allowed() -> bool {
  std::env::var("JFT_ALLOW_DONUT_CLOUD").is_ok_and(|v| v == "1")
}

fn error(code: &str) -> String {
  serde_json::json!({ "code": code }).to_string()
}

/// Trims, drops a trailing slash, and accepts only http(s) URLs with a host.
/// `None`/empty input means "not set".
pub fn normalize_server_url(raw: Option<&str>) -> Result<Option<String>, String> {
  let Some(raw) = raw.map(str::trim).filter(|s| !s.is_empty()) else {
    return Ok(None);
  };
  let parsed = url::Url::parse(raw).map_err(|_| error("INVALID_SERVER_URL"))?;
  if !matches!(parsed.scheme(), "http" | "https") || parsed.host_str().is_none() {
    return Err(error("INVALID_SERVER_URL"));
  }
  Ok(Some(raw.trim_end_matches('/').to_string()))
}

/// The rules a mode change has to satisfy, without touching disk.
pub fn validate(
  mode: DeploymentMode,
  enterprise_server_url: Option<&str>,
  update_server_url: Option<&str>,
) -> Result<(Option<String>, Option<String>), String> {
  let enterprise = normalize_server_url(enterprise_server_url)?;
  let update = normalize_server_url(update_server_url)?;
  if mode == DeploymentMode::Enterprise && enterprise.is_none() {
    return Err(error("ENTERPRISE_SERVER_URL_REQUIRED"));
  }
  Ok((enterprise, update))
}

pub fn current() -> DeploymentConfig {
  let settings = SettingsManager::instance()
    .load_settings()
    .unwrap_or_default();
  DeploymentConfig {
    mode: settings.deployment_mode,
    enterprise_server_url: settings.enterprise_server_url,
    update_server_url: settings.update_server_url,
    sync_server_configured: settings
      .sync_server_url
      .as_deref()
      .is_some_and(|u| !u.trim().is_empty()),
  }
}

#[tauri::command]
pub async fn get_deployment_config() -> Result<DeploymentConfig, String> {
  Ok(current())
}

#[tauri::command]
pub async fn set_deployment_mode(
  mode: DeploymentMode,
  enterprise_server_url: Option<String>,
  update_server_url: Option<String>,
) -> Result<DeploymentConfig, String> {
  let (enterprise, update) = validate(
    mode,
    enterprise_server_url.as_deref(),
    update_server_url.as_deref(),
  )?;
  let manager = SettingsManager::instance();
  let mut settings = manager
    .load_settings()
    .map_err(|_| error("SETTINGS_SAVE_FAILED"))?;
  let previous = settings.deployment_mode;
  settings.deployment_mode = mode;
  settings.enterprise_server_url = enterprise;
  settings.update_server_url = update;
  manager
    .save_settings(&settings)
    .map_err(|_| error("SETTINGS_SAVE_FAILED"))?;
  log::info!("Deployment mode set from={previous:?} to={mode:?}");
  Ok(current())
}

#[cfg(test)]
mod tests {
  use super::*;

  #[test]
  fn local_is_the_default_mode() {
    assert_eq!(DeploymentMode::default(), DeploymentMode::Local);
    let parsed: DeploymentMode = serde_json::from_str("\"self_hosted\"").unwrap();
    assert_eq!(parsed, DeploymentMode::SelfHosted);
  }

  #[test]
  fn enterprise_needs_a_server_url() {
    let err = validate(DeploymentMode::Enterprise, None, None).unwrap_err();
    assert!(err.contains("ENTERPRISE_SERVER_URL_REQUIRED"));
    let (url, _) = validate(
      DeploymentMode::Enterprise,
      Some(" https://jft.example.com/ "),
      None,
    )
    .unwrap();
    assert_eq!(url.as_deref(), Some("https://jft.example.com"));
  }

  #[test]
  fn only_http_urls_with_a_host_are_accepted() {
    for bad in ["ftp://x", "javascript:alert(1)", "not a url", "file:///etc"] {
      assert!(
        normalize_server_url(Some(bad)).is_err(),
        "{bad} should be rejected"
      );
    }
    assert_eq!(normalize_server_url(Some("   ")).unwrap(), None);
    assert_eq!(
      normalize_server_url(Some("http://127.0.0.1:8080/")).unwrap(),
      Some("http://127.0.0.1:8080".to_string())
    );
  }

  #[test]
  fn donut_cloud_is_off_unless_explicitly_allowed() {
    if std::env::var("JFT_ALLOW_DONUT_CLOUD").is_err() {
      assert!(!donut_cloud_allowed());
    }
  }
}
