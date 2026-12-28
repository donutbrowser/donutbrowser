use crate::profile::types::get_host_os;
use crate::profile::{BrowserProfile, ProfileManager};
use crate::wayfern_manager::{WayfernConfig, WayfernManager};
use serde_json::{json, Map, Value};
use std::path::Path;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StoredShape {
  Payload,
  IdentityWithView,
  Identity,
  Empty,
}

fn stored_identity_id(config: &WayfernConfig) -> Option<&str> {
  config
    .identity_id
    .as_deref()
    .map(str::trim)
    .filter(|id| !id.is_empty())
}

fn stored_payload(config: &WayfernConfig) -> Option<Map<String, Value>> {
  let json = config.fingerprint.as_deref()?;
  WayfernManager::launch_fingerprint_payload(json)
    .ok()?
    .as_object()
    .cloned()
    .filter(|object| !object.is_empty())
}

pub fn stored_shape(config: &WayfernConfig) -> StoredShape {
  let payload = stored_payload(config).is_some();
  let baseline = !WayfernManager::stored_object(config.identity_baseline.as_deref()).is_empty();
  match (stored_identity_id(config).is_some(), payload, baseline) {
    (true, true, _) | (true, false, true) => StoredShape::IdentityWithView,
    (true, false, false) => StoredShape::Identity,
    (false, true, _) => StoredShape::Payload,
    (false, false, _) => StoredShape::Empty,
  }
}

/// Keeps the profile's persona when its identity changes.
fn keep_persona(profile_id: &uuid::Uuid, config: &mut WayfernConfig, identity_id: &str) {
  let seed = stored_identity_id(config)
    .map(str::to_string)
    .unwrap_or_else(|| profile_id.to_string());
  if seed != identity_id.trim() {
    config.persona = crate::wayfern_persona::pinned_edits(&seed, config.persona.as_deref());
  }
}

pub(crate) fn read_profile(id: &uuid::Uuid) -> Option<BrowserProfile> {
  let path = ProfileManager::instance()
    .get_profiles_dir()
    .join(id.to_string())
    .join("metadata.json");
  let content = std::fs::read_to_string(path).ok()?;
  serde_json::from_str(&content).ok()
}

pub(crate) async fn is_running(profile: &BrowserProfile) -> bool {
  if profile.process_id.is_some()
    || crate::remote_handoff::state_for(&profile.id.to_string()).is_some()
  {
    return true;
  }
  let profiles_dir = ProfileManager::instance().get_profiles_dir();
  let data_path = crate::ephemeral_dirs::get_effective_profile_path(profile, &profiles_dir);
  WayfernManager::instance()
    .find_wayfern_by_profile(&data_path.to_string_lossy())
    .await
    .is_some()
}

fn write_backup(profile: &BrowserProfile) -> Result<(), String> {
  let dir = crate::app_dirs::data_subdir().join("wayfern-config-backups");
  std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
  let body = serde_json::to_vec_pretty(&json!({
    "profileId": profile.id.to_string(),
    "version": profile.version,
    "wayfernConfig": profile.wayfern_config,
  }))
  .map_err(|e| e.to_string())?;
  for index in 0u32.. {
    let path = if index == 0 {
      dir.join(format!("{}.json", profile.id))
    } else {
      dir.join(format!("{}-{index}.json", profile.id))
    };
    match std::fs::read(&path) {
      Ok(existing) if existing == body => return Ok(()),
      Ok(_) => continue,
      Err(_) => return crate::app_dirs::write_owner_only(&path, &body).map_err(|e| e.to_string()),
    }
  }
  Err("no free backup name".to_string())
}

/// The config fields the launch document carries, exactly as stored.
fn stored_fields(config: &WayfernConfig) -> Map<String, Value> {
  [
    ("fingerprint", &config.fingerprint),
    ("identity_id", &config.identity_id),
    ("identity_baseline", &config.identity_baseline),
    ("identity_overrides", &config.identity_overrides),
    ("os", &config.os),
    ("location", &config.location),
  ]
  .into_iter()
  .filter_map(|(key, value)| Some((key.to_string(), json!(value.as_ref()?))))
  .collect()
}

/// The launch document keys that let the browser report the config to store.
pub fn launch_document_keys(
  profile: &BrowserProfile,
  config: &WayfernConfig,
  result_file: &Path,
  account_known: bool,
) -> Map<String, Value> {
  let mut keys = Map::new();
  keys.insert("profileSalt".to_string(), json!(profile.id.to_string()));
  keys.insert(
    "resultFile".to_string(),
    json!(result_file.to_string_lossy()),
  );
  keys.insert("nativeOs".to_string(), json!(profile.native_os()));
  keys.insert("accountKnown".to_string(), json!(account_known));
  keys.insert("stored".to_string(), Value::Object(stored_fields(config)));
  keys
}

/// What the browser reported about a launch.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct LaunchResult {
  /// What became of the stored config: `converted`, `unchanged`, `deferred`,
  /// `failed` or `refused`.
  pub status: Option<String>,
  /// The identity the browser launched on, when it launched on one.
  pub identity_id: Option<String>,
  pub operating_system: Option<String>,
  pub(crate) config: Option<Map<String, Value>>,
  /// `applied`, `refused`, `none`, or `exited` when the browser quit before
  /// it started.
  pub launch: Option<String>,
  /// Why the launch was refused or exited, as a code.
  pub reason: Option<String>,
  pub detail: Option<String>,
  /// `applied`, or `dropped` when the browser started without the edits.
  pub overrides: Option<String>,
  pub overrides_reason: Option<String>,
  /// Edits the browser could not apply.
  pub dropped_overrides: Vec<String>,
  /// `refused` when the launch token grants no plan.
  pub token: Option<String>,
}

/// This launch's result for `profile_id`, or `None` when there is no
/// readable result for that profile.
pub fn read_launch_result(path: &Path, profile_id: &uuid::Uuid) -> Option<LaunchResult> {
  let content = std::fs::read_to_string(path).ok()?;
  let result: Value = match serde_json::from_str(&content) {
    Ok(result) => result,
    Err(e) => {
      log::warn!("Launch result unreadable profile={profile_id} err=\"{e}\"");
      return None;
    }
  };
  if result.get("profileSalt").and_then(Value::as_str) != Some(profile_id.to_string().as_str()) {
    log::warn!("Launch result is for another profile profile={profile_id}");
    return None;
  }
  let text = |key: &str| {
    result
      .get(key)
      .and_then(Value::as_str)
      .map(str::trim)
      .filter(|value| !value.is_empty())
      .map(str::to_string)
  };
  let names = |key: &str| {
    result
      .get(key)
      .and_then(Value::as_array)
      .map(|names| {
        names
          .iter()
          .filter_map(Value::as_str)
          .map(str::to_string)
          .collect()
      })
      .unwrap_or_default()
  };
  let read = LaunchResult {
    status: text("status"),
    identity_id: text("identityId"),
    operating_system: text("operatingSystem"),
    config: result.get("config").and_then(Value::as_object).cloned(),
    launch: text("launch"),
    reason: text("reason"),
    detail: text("detail"),
    overrides: text("overrides"),
    overrides_reason: text("overridesReason"),
    dropped_overrides: names("droppedOverrides"),
    token: text("token"),
  };
  log::debug!(
    "Launch result profile={profile_id} status={:?} launch={:?} reason={:?} token={:?}",
    read.status,
    read.launch,
    read.reason,
    read.token
  );
  Some(read)
}

/// `profile` with the config the browser returned, or `None` when the result
/// carries no config to store.
fn profile_with_result(profile: &BrowserProfile, result: &LaunchResult) -> Option<BrowserProfile> {
  if result.status.as_deref() != Some("converted") {
    return None;
  }
  let returned = result.config.as_ref()?;
  let text = |key: &str| {
    returned
      .get(key)
      .and_then(Value::as_str)
      .map(str::to_string)
  };
  let identity_id = text("identity_id").filter(|id| !id.trim().is_empty())?;
  let os = text("os")?;
  let os = WayfernManager::normalize_os_name(&os)?;

  let mut updated = profile.clone();
  let config = updated
    .wayfern_config
    .get_or_insert_with(WayfernConfig::default);
  keep_persona(&profile.id, config, &identity_id);
  config.identity_id = Some(identity_id);
  config.os = Some(os.to_string());
  config.identity_overrides = text("identity_overrides");
  if let Some(location) = text("location") {
    config.location = Some(location);
  }
  config.fingerprint = None;
  config.identity_baseline = None;

  let host_os = get_host_os();
  if updated.host_os.is_none() && os != host_os {
    updated.host_os = Some(host_os);
  }
  Some(updated)
}

/// Store the config the browser returned, and return the stored profile.
/// Nothing is stored when the profile changed since the launch began.
pub fn store_launch_result(
  profile: &BrowserProfile,
  sent: &WayfernConfig,
  result: &LaunchResult,
) -> Option<BrowserProfile> {
  if result.status.as_deref() != Some("converted") {
    return None;
  }
  let current = read_profile(&profile.id)?;
  let held = current.wayfern_config.clone().unwrap_or_default();
  if stored_fields(&held) != stored_fields(sent) {
    log::debug!(
      "Launch result not stored, profile changed profile={}",
      profile.id
    );
    return None;
  }
  let stored = profile_with_result(&current, result)?;
  if let Err(e) = write_backup(&current) {
    log::warn!(
      "Launch result not stored, backup failed profile={} err=\"{e}\"",
      profile.id
    );
    return None;
  }
  match ProfileManager::instance().save_profile_unchanged(&current, &stored) {
    Ok(true) => {
      log::info!("Profile stored as an identity profile={}", stored.id);
      let _ = crate::events::emit_empty("profiles-changed");
      Some(stored)
    }
    Ok(false) => {
      log::debug!(
        "Launch result not stored, profile changed profile={}",
        profile.id
      );
      None
    }
    Err(e) => {
      log::warn!(
        "Launch result not stored profile={} err=\"{e}\"",
        profile.id
      );
      None
    }
  }
}

#[cfg(test)]
mod tests {
  use super::*;

  fn config_value(profile: &BrowserProfile) -> Value {
    serde_json::to_value(&profile.wayfern_config).unwrap_or(Value::Null)
  }

  fn profile_with(version: &str, config: WayfernConfig) -> BrowserProfile {
    BrowserProfile {
      id: uuid::Uuid::parse_str("7d1f0f4e-9e36-4a0b-8c55-3f0c2c9f5a11").unwrap(),
      name: "stored".to_string(),
      browser: "wayfern".to_string(),
      version: version.to_string(),
      process_id: None,
      proxy_id: None,
      vpn_id: None,
      launch_hook: None,
      last_launch: None,
      release_type: "stable".to_string(),
      wayfern_config: Some(config),
      group_id: None,
      tags: Vec::new(),
      note: None,
      note_icon: None,
      note_color: None,
      external_id: None,
      window_color: None,
      sync_mode: crate::profile::types::SyncMode::Disabled,
      encryption_salt: None,
      last_sync: None,
      host_os: Some(get_host_os()),
      ephemeral: false,
      temporary: false,
      extension_group_id: None,
      proxy_bypass_rules: Vec::new(),
      created_by_id: None,
      created_by_email: None,
      dns_blocklist: None,
      save_downloads: None,
      dns_server: None,
      status_id: None,
      start_urls: Vec::new(),
      password_protected: false,
      clear_on_close: false,
      created_at: None,
      updated_at: None,
    }
  }

  fn payload() -> String {
    json!({
      "platform": "Win32",
      "hardwareConcurrency": 8,
      "timezone": "Europe/Berlin",
      "language": "de-DE",
      "languages": "de-DE,de",
      "latitude": 52.52,
      "longitude": 13.405
    })
    .to_string()
  }

  const STORED_ID: &str = "3fa85f64-5717-4562-b3fc-2c963f66a0e1";
  const CURRENT_ID: &str = "0b1c2d3e-4f50-4a61-8b72-93a4b5c6d7e8";

  #[test]
  fn shapes_follow_what_the_config_stores() {
    let empty = WayfernConfig::default();
    assert_eq!(stored_shape(&empty), StoredShape::Empty);

    let payload_only = WayfernConfig {
      fingerprint: Some(payload()),
      ..Default::default()
    };
    assert_eq!(stored_shape(&payload_only), StoredShape::Payload);

    let with_view = WayfernConfig {
      identity_id: Some(STORED_ID.to_string()),
      fingerprint: Some(payload()),
      identity_baseline: Some(payload()),
      ..Default::default()
    };
    assert_eq!(stored_shape(&with_view), StoredShape::IdentityWithView);

    let baseline_only = WayfernConfig {
      identity_id: Some(STORED_ID.to_string()),
      identity_baseline: Some(payload()),
      ..Default::default()
    };
    assert_eq!(stored_shape(&baseline_only), StoredShape::IdentityWithView);

    let identity = WayfernConfig {
      identity_id: Some(CURRENT_ID.to_string()),
      location: Some(r#"{"timezone":"Europe/Berlin"}"#.to_string()),
      ..Default::default()
    };
    assert_eq!(stored_shape(&identity), StoredShape::Identity);

    for unusable in ["{}", "null", "not json", "  "] {
      let config = WayfernConfig {
        fingerprint: Some(unusable.to_string()),
        ..Default::default()
      };
      assert_eq!(stored_shape(&config), StoredShape::Empty, "{unusable}");
    }

    let wrapped = WayfernConfig {
      fingerprint: Some(format!(r#"{{"fingerprint":{}}}"#, payload())),
      ..Default::default()
    };
    assert_eq!(stored_shape(&wrapped), StoredShape::Payload);
  }

  #[test]
  fn the_launch_document_carries_the_stored_config_verbatim() {
    let config = WayfernConfig {
      fingerprint: Some(format!(r#"{{"fingerprint":{}}}"#, payload())),
      identity_id: Some(format!(" {STORED_ID} ")),
      identity_overrides: Some("not json".to_string()),
      persona: Some("p".to_string()),
      proxy: Some("socks5://127.0.0.1:1".to_string()),
      ..Default::default()
    };
    let profile = profile_with("158.0.8127.37", config.clone());
    let result_file = std::path::PathBuf::from("/tmp/p/wayfern-identity-result.json");
    let keys = launch_document_keys(&profile, &config, &result_file, true);

    assert_eq!(keys["profileSalt"], json!(profile.id.to_string()));
    assert_eq!(
      keys["resultFile"],
      json!("/tmp/p/wayfern-identity-result.json")
    );
    assert_eq!(keys["nativeOs"], json!(profile.native_os()));
    assert_eq!(keys["accountKnown"], json!(true));
    let stored = keys["stored"].as_object().unwrap();
    assert_eq!(stored["fingerprint"], json!(config.fingerprint.unwrap()));
    assert_eq!(stored["identity_id"], json!(format!(" {STORED_ID} ")));
    assert_eq!(stored["identity_overrides"], json!("not json"));
    let mut names: Vec<&str> = stored.keys().map(String::as_str).collect();
    names.sort_unstable();
    assert_eq!(names, ["fingerprint", "identity_id", "identity_overrides"]);

    let empty = launch_document_keys(&profile, &WayfernConfig::default(), &result_file, false);
    assert_eq!(empty["stored"], json!({}));
    assert_eq!(empty["accountKnown"], json!(false));
  }

  fn result_body(profile: &BrowserProfile, status: &str, config: Value) -> Value {
    json!({
      "version": 1,
      "profileSalt": profile.id.to_string(),
      "status": status,
      "identityId": CURRENT_ID,
      "operatingSystem": "windows",
      "config": config,
    })
  }

  fn write_result(dir: &Path, body: &Value) -> std::path::PathBuf {
    let path = dir.join(crate::wayfern_manager::LAUNCH_RESULT_FILE);
    std::fs::write(&path, body.to_string()).unwrap();
    path
  }

  #[test]
  fn only_a_result_for_this_profile_is_read() {
    let dir = tempfile::tempdir().unwrap();
    let profile = profile_with("158.0.8127.37", WayfernConfig::default());
    let missing = dir.path().join("absent.json");
    assert!(read_launch_result(&missing, &profile.id).is_none());

    let path = write_result(dir.path(), &result_body(&profile, "unchanged", Value::Null));
    let result = read_launch_result(&path, &profile.id).unwrap();
    assert_eq!(result.status.as_deref(), Some("unchanged"));
    assert_eq!(result.identity_id.as_deref(), Some(CURRENT_ID));
    assert_eq!(result.operating_system.as_deref(), Some("windows"));

    let mut other = result_body(&profile, "converted", json!({}));
    other["profileSalt"] = json!(STORED_ID);
    let path = write_result(dir.path(), &other);
    assert!(read_launch_result(&path, &profile.id).is_none());

    std::fs::write(&path, "{").unwrap();
    assert!(read_launch_result(&path, &profile.id).is_none());

    let mut failed = result_body(&profile, "failed", Value::Null);
    let object = failed.as_object_mut().unwrap();
    object.remove("identityId");
    object.remove("operatingSystem");
    let path = write_result(dir.path(), &failed);
    let result = read_launch_result(&path, &profile.id).unwrap();
    assert_eq!(result.status.as_deref(), Some("failed"));
    assert!(result.identity_id.is_none());
  }

  #[test]
  fn a_converted_result_is_stored_as_returned() {
    let dir = tempfile::tempdir().unwrap();
    let _data = crate::app_dirs::set_test_data_dir(dir.path().to_path_buf());
    let sent = WayfernConfig {
      fingerprint: Some(payload()),
      identity_baseline: Some(payload()),
      identity_overrides: Some(r#"{"doNotTrack":"1"}"#.to_string()),
      location: Some(r#"{"timezone":"Europe/Berlin"}"#.to_string()),
      persona: Some("p".to_string()),
      ..Default::default()
    };
    let profile = profile_with("158.0.8127.37", sent.clone());
    ProfileManager::instance().save_profile(&profile).unwrap();

    let returned = json!({
      "identity_id": CURRENT_ID,
      "os": "windows",
      "identity_overrides": null,
    });
    let path = write_result(dir.path(), &result_body(&profile, "converted", returned));
    let result = read_launch_result(&path, &profile.id).unwrap();
    let mut launch_copy = sent.clone();
    launch_copy.proxy = Some("socks5://127.0.0.1:1".to_string());
    let stored = store_launch_result(&profile, &launch_copy, &result).expect("stored");

    let on_disk = read_profile(&profile.id).unwrap();
    assert_eq!(config_value(&on_disk), config_value(&stored));
    let config = on_disk.wayfern_config.unwrap();
    assert_eq!(config.identity_id.as_deref(), Some(CURRENT_ID));
    assert_eq!(config.os.as_deref(), Some("windows"));
    assert!(config.identity_overrides.is_none());
    assert!(config.fingerprint.is_none());
    assert!(config.identity_baseline.is_none());
    assert_eq!(
      config.location, sent.location,
      "an absent location keeps the stored one"
    );
    assert_eq!(
      crate::wayfern_persona::with_edits(
        CURRENT_ID,
        &serde_json::from_str::<Vec<crate::wayfern_persona::PersonaField>>(
          config.persona.as_deref().unwrap()
        )
        .unwrap()
      ),
      crate::wayfern_persona::with_edits(&profile.id.to_string(), &[]),
      "the converted profile presents the person it presented before"
    );
    assert!(config.proxy.is_none());

    let backup = crate::app_dirs::data_subdir()
      .join("wayfern-config-backups")
      .join(format!("{}.json", profile.id));
    let backup: Value = serde_json::from_slice(&std::fs::read(backup).unwrap()).unwrap();
    assert_eq!(backup["wayfernConfig"]["fingerprint"], json!(payload()));

    // The stored config is no longer the one that was sent: nothing is stored.
    assert!(store_launch_result(&profile, &launch_copy, &result).is_none());
    assert_eq!(
      config_value(&read_profile(&profile.id).unwrap()),
      config_value(&stored)
    );
  }

  #[test]
  fn only_a_converted_result_with_a_config_is_stored() {
    let dir = tempfile::tempdir().unwrap();
    let _data = crate::app_dirs::set_test_data_dir(dir.path().to_path_buf());
    let sent = WayfernConfig {
      fingerprint: Some(payload()),
      ..Default::default()
    };
    let profile = profile_with("158.0.8127.37", sent.clone());
    ProfileManager::instance().save_profile(&profile).unwrap();
    let returned = json!({ "identity_id": CURRENT_ID, "os": "windows" });

    for status in ["unchanged", "deferred", "failed"] {
      let path = write_result(dir.path(), &result_body(&profile, status, returned.clone()));
      let result = read_launch_result(&path, &profile.id).unwrap();
      assert!(
        store_launch_result(&profile, &sent, &result).is_none(),
        "{status}"
      );
    }
    for unusable in [
      Value::Null,
      json!({ "os": "windows" }),
      json!({ "identity_id": CURRENT_ID, "os": "beos" }),
    ] {
      let path = write_result(
        dir.path(),
        &result_body(&profile, "converted", unusable.clone()),
      );
      let result = read_launch_result(&path, &profile.id).unwrap();
      assert!(
        store_launch_result(&profile, &sent, &result).is_none(),
        "{unusable}"
      );
    }

    let mut edited = profile.clone();
    edited.wayfern_config.as_mut().unwrap().identity_overrides =
      Some(r#"{"doNotTrack":"1"}"#.to_string());
    ProfileManager::instance().save_profile(&edited).unwrap();
    let path = write_result(dir.path(), &result_body(&profile, "converted", returned));
    let result = read_launch_result(&path, &profile.id).unwrap();
    assert!(
      store_launch_result(&profile, &sent, &result).is_none(),
      "an edit made during the launch wins"
    );
    assert_eq!(
      config_value(&read_profile(&profile.id).unwrap()),
      config_value(&edited)
    );
  }

  #[test]
  fn a_result_for_another_os_keeps_the_profile_launchable_here() {
    let other = if get_host_os() == "macos" {
      "windows"
    } else {
      "macos"
    };
    let mut profile = profile_with("158.0.8127.37", WayfernConfig::default());
    profile.host_os = None;
    let result = LaunchResult {
      status: Some("converted".to_string()),
      identity_id: Some(CURRENT_ID.to_string()),
      operating_system: Some(other.to_string()),
      config: json!({ "identity_id": CURRENT_ID, "os": other, "location": "{}" })
        .as_object()
        .cloned(),
      ..Default::default()
    };
    let updated = profile_with_result(&profile, &result).unwrap();
    assert_eq!(updated.host_os.as_deref(), Some(get_host_os().as_str()));
    assert!(!updated.is_cross_os());
    assert_eq!(
      updated.wayfern_config.unwrap().location.as_deref(),
      Some("{}")
    );
  }
}
