use crate::browser::{create_browser, BrowserType};
use crate::cloud_auth::CLOUD_AUTH;
use crate::downloaded_browsers_registry::DownloadedBrowsersRegistry;
use crate::events;
use crate::file_stamp::FileStamp;
use crate::profile::types::{get_host_os, is_host_os, BrowserProfile, SyncMode};
use crate::proxy_manager::PROXY_MANAGER;
use crate::wayfern_manager::WayfernConfig;
use std::fs::{self, create_dir_all};
use std::path::{Path, PathBuf};
use sysinfo::{Pid, ProcessRefreshKind, RefreshKind, UpdateKind};
use url::Url;

static METADATA_WRITES: std::sync::Mutex<()> = std::sync::Mutex::new(());

fn atomic_write(path: &Path, data: &[u8]) -> std::io::Result<()> {
  let _serialized = METADATA_WRITES.lock().unwrap_or_else(|e| e.into_inner());
  atomic_write_locked(path, data)
}

fn atomic_write_locked(path: &Path, data: &[u8]) -> std::io::Result<()> {
  let tmp = path.with_extension(match path.extension().and_then(|e| e.to_str()) {
    Some(ext) => format!("{ext}.tmp"),
    None => "tmp".to_string(),
  });
  {
    let mut f = fs::File::create(&tmp)?;
    use std::io::Write;
    f.write_all(data)?;
    f.sync_all()?;
  }
  let renamed = fs::rename(&tmp, path);
  // File times can be too coarse to show two quick writes apart.
  forget_metadata(path);
  renamed
}

/// Whether a metadata.json still holds `expected`, compared as this version
/// reads it. A file an older version wrote lacks every field added since, so
/// its raw JSON never equals the profile it parses to, and a raw compare
/// reports a change on every call.
fn holds_profile(content: &str, expected: &BrowserProfile) -> Result<bool, serde_json::Error> {
  let stored: BrowserProfile = serde_json::from_str(content)?;
  Ok(serde_json::to_value(&stored)? == serde_json::to_value(expected)?)
}

/// Where `content` stops being a profile, such as `wayfern_config.location`.
fn invalid_field(content: &str) -> String {
  let mut deserializer = serde_json::Deserializer::from_str(content);
  match serde_path_to_error::deserialize::<_, BrowserProfile>(&mut deserializer) {
    Ok(_) => ".".to_string(),
    Err(e) => e.path().to_string(),
  }
}

/// `list_profiles` runs every few seconds, so a broken profile warns once per run.
/// The field names the part of the file that failed, when it parsed as JSON.
fn warn_skipped_profile(dir: &Path, why: &str, field: Option<&str>, err: &dyn std::fmt::Display) {
  static WARNED: std::sync::Mutex<Option<std::collections::HashSet<PathBuf>>> =
    std::sync::Mutex::new(None);
  let first = WARNED
    .lock()
    .map(|mut warned| {
      warned
        .get_or_insert_with(Default::default)
        .insert(dir.to_path_buf())
    })
    .unwrap_or(true);
  let profile = dir.file_name().unwrap_or_default().to_string_lossy();
  let level = if first {
    log::Level::Warn
  } else {
    log::Level::Debug
  };
  let field = field.map(|f| format!(" field={f}")).unwrap_or_default();
  log::log!(
    level,
    "Profile skipped: {why} metadata profile={profile}{field} err=\"{err}\""
  );
}

struct CachedMetadata {
  stamp: FileStamp,
  /// `None` when the file did not parse.
  profile: Option<BrowserProfile>,
}

/// Parsed metadata.json files, keyed by path. A stat per call decides whether
/// the parsed copy is still current, so writes by any code are picked up.
static METADATA_CACHE: std::sync::LazyLock<
  std::sync::Mutex<std::collections::HashMap<PathBuf, CachedMetadata>>,
> = std::sync::LazyLock::new(Default::default);

fn cached_metadata(path: &Path, stamp: &FileStamp) -> Option<Option<BrowserProfile>> {
  let cache = METADATA_CACHE.lock().unwrap_or_else(|e| e.into_inner());
  cache
    .get(path)
    .filter(|entry| entry.stamp == *stamp)
    .map(|entry| entry.profile.clone())
}

fn cache_metadata(path: &Path, stamp: FileStamp, profile: Option<BrowserProfile>) {
  METADATA_CACHE
    .lock()
    .unwrap_or_else(|e| e.into_inner())
    .insert(path.to_path_buf(), CachedMetadata { stamp, profile });
}

fn forget_metadata(path: &Path) {
  METADATA_CACHE
    .lock()
    .unwrap_or_else(|e| e.into_inner())
    .remove(path);
}

/// Read one profile's metadata.json, parsing it only when it changed since
/// the last read. `None` when it is missing, unreadable or invalid.
fn load_metadata(metadata_file: &Path) -> Option<BrowserProfile> {
  // Stat before reading: a write between the two leaves an older stamp on the
  // cached copy, which the next call sees as changed.
  let Some(stamp) = FileStamp::read(metadata_file) else {
    forget_metadata(metadata_file);
    return None;
  };
  if let Some(profile) = cached_metadata(metadata_file, &stamp) {
    return profile;
  }

  let dir = metadata_file.parent().unwrap_or(metadata_file);
  let content = match fs::read_to_string(metadata_file) {
    Ok(c) => c,
    Err(e) => {
      warn_skipped_profile(dir, "unreadable", None, &e);
      return None;
    }
  };
  let mut profile: BrowserProfile = match serde_json::from_str(&content) {
    Ok(p) => p,
    Err(e) => {
      let field = invalid_field(&content);
      warn_skipped_profile(dir, "invalid", Some(&field), &e);
      cache_metadata(metadata_file, stamp, None);
      return None;
    }
  };

  let mut stamp = stamp;
  if backfill_host_os(&mut profile) {
    if let Ok(json) = serde_json::to_string_pretty(&profile) {
      if atomic_write(metadata_file, json.as_bytes()).is_ok() {
        match FileStamp::read(metadata_file) {
          Some(written) => stamp = written,
          None => return Some(profile),
        }
      }
    }
  }
  cache_metadata(metadata_file, stamp, Some(profile.clone()));
  Some(profile)
}

/// Backfill host_os from browser config for profiles created before the field
/// existed (or synced without it), and repair any profile already stamped
/// with a fingerprint-only OS. Returns whether the profile changed.
///
/// Only a real host OS may be stored here. The fallback in `resolved_os` reads
/// `wayfern_config.os`, which is a fingerprint OS and may be "android"/"ios".
/// Persisting that records a creating machine that cannot exist, with no way
/// to undo it from the UI. Leaving `host_os` as None means "unknown", which is
/// what it was before the field.
fn backfill_host_os(profile: &mut BrowserProfile) -> bool {
  let needs_repair = profile.host_os.as_deref().is_some_and(|os| !is_host_os(os));
  if profile.host_os.is_some() && !needs_repair {
    return false;
  }
  let inferred_os = profile
    .resolved_os()
    .filter(|os| is_host_os(os))
    .map(str::to_string);
  if inferred_os == profile.host_os {
    return false;
  }
  profile.host_os = inferred_os;
  true
}

/// Collapse an empty proxy/VPN id to `None`.
///
/// REST and MCP clients send `""` to detach a proxy or VPN, since omitting the
/// field means "leave unchanged". Stored as `Some("")` it resolves to no
/// upstream while every `proxy_id.is_some()` check still reads the profile as
/// routed, so the launch gate probes a direct exit and can refuse the launch of
/// a profile that has no proxy at all.
fn normalize_network_id(id: Option<String>) -> Option<String> {
  id.filter(|id| !id.is_empty())
}

pub struct ProfileManager {
  wayfern_manager: &'static crate::wayfern_manager::WayfernManager,
}

/// A clone is created on this machine, but its fingerprint keeps the OS its
/// source claimed. An unset `os` means the source's native OS, which the
/// clone's own native OS, this machine, would otherwise replace.
fn keep_source_claim(config: &mut WayfernConfig, source_native_os: String) {
  if config.os.is_none() && source_native_os != get_host_os() {
    config.os = Some(source_native_os);
  }
}

fn merge_submitted_wayfern_config(
  stored: Option<&WayfernConfig>,
  mut config: WayfernConfig,
) -> WayfernConfig {
  let mut keeps_identity_view = false;
  if let Some(stored) = stored {
    if config.identity_id.is_none()
      && (config.fingerprint.is_some() || config.identity_overrides.is_some())
    {
      config.identity_id = stored.identity_id.clone();
    }
    keeps_identity_view = config.identity_id.is_some()
      && stored.identity_id == config.identity_id
      && stored.fingerprint.is_some()
      && config.fingerprint.is_some();
    if keeps_identity_view {
      if config.identity_baseline.is_none() {
        config.identity_baseline = stored.identity_baseline.clone();
      }
      if config.identity_overrides.is_none() {
        config.identity_overrides = stored.identity_overrides.clone();
      }
      if config.location.is_none() {
        config.location = stored.location.clone();
      }
    } else if config.identity_id.is_some() {
      if config.location.is_none() {
        config.location = stored.location.clone();
      }
      if config.identity_overrides.is_none() {
        config.identity_overrides = stored.identity_overrides.clone();
      }
      if let Some(fingerprint) = config.fingerprint.take() {
        if let Some(object) =
          crate::wayfern_manager::WayfernManager::fingerprint_object(&fingerprint)
        {
          let overrides =
            crate::wayfern_manager::WayfernManager::overrides_from_explicit_fingerprint(&object);
          config.identity_overrides = if overrides.is_empty() {
            None
          } else {
            serde_json::to_string(&overrides).ok()
          };
          // A location the caller names wins, field by field, over the one
          // the profile has: callers send the stored config with their edits.
          if let Some(named) = crate::wayfern_manager::WayfernManager::location_of(&object) {
            config.location = crate::wayfern_manager::WayfernManager::merged_location(
              config.location.as_deref(),
              &named,
            );
            config.geo_proxy_signature =
              Some(crate::wayfern_manager::NAMED_LOCATION_SIGNATURE.to_string());
          }
        }
      }
    }
  }
  if !keeps_identity_view {
    config.identity_baseline = None;
  }
  config
}

/// Note a person's change to a team profile in the team activity log.
/// Profiles that do not sync stay out of it: they are not the team's.
fn report_team_edit(profile: &BrowserProfile, action: &str, fields: &[&str]) {
  if profile.is_sync_enabled() {
    crate::team_activity::record(
      action,
      &profile.id.to_string(),
      Some(&profile.name),
      crate::team_activity::fields(fields),
    );
  }
}

impl ProfileManager {
  fn new() -> Self {
    Self {
      wayfern_manager: crate::wayfern_manager::WayfernManager::instance(),
    }
  }

  pub fn instance() -> &'static ProfileManager {
    &PROFILE_MANAGER
  }

  pub fn get_profiles_dir(&self) -> PathBuf {
    crate::app_dirs::profiles_dir()
  }

  pub fn get_binaries_dir(&self) -> PathBuf {
    crate::app_dirs::binaries_dir()
  }

  fn normalize_launch_hook(
    launch_hook: Option<String>,
  ) -> Result<Option<String>, Box<dyn std::error::Error>> {
    let Some(raw) = launch_hook else {
      return Ok(None);
    };

    let trimmed = raw.trim();
    if trimmed.is_empty() {
      return Ok(None);
    }

    let parsed = Url::parse(trimmed).map_err(|e| format!("Invalid launch hook URL: {e}"))?;
    match parsed.scheme() {
      "http" | "https" => Ok(Some(parsed.to_string())),
      _ => Err("Launch hook URL must use http or https".into()),
    }
  }

  #[allow(clippy::too_many_arguments)]
  pub async fn create_profile_with_group(
    &self,
    app_handle: &tauri::AppHandle,
    name: &str,
    browser: &str,
    version: &str,
    release_type: &str,
    proxy_id: Option<String>,
    vpn_id: Option<String>,
    mut wayfern_config: Option<WayfernConfig>,
    group_id: Option<String>,
    ephemeral: bool,
    dns_blocklist: Option<String>,
    dns_server: Option<String>,
    launch_hook: Option<String>,
  ) -> Result<BrowserProfile, Box<dyn std::error::Error>> {
    if name.trim().is_empty() {
      return Err(
        serde_json::json!({ "code": "NAME_CANNOT_BE_EMPTY" })
          .to_string()
          .into(),
      );
    }
    let dns_server = crate::profile_dns::normalize_dns_server(dns_server)?;

    // Normalize before the mutual-exclusion check, not per caller: REST, MCP,
    // the importer and the Tauri commands all funnel through here, and a client
    // saying "neither" with two empty strings must not read as "both".
    let proxy_id = normalize_network_id(proxy_id);
    let vpn_id = normalize_network_id(vpn_id);

    if proxy_id.is_some() && vpn_id.is_some() {
      return Err("Cannot set both proxy_id and vpn_id".into());
    }

    let launch_hook = Self::normalize_launch_hook(launch_hook)?;

    if let Some(config) = wayfern_config.as_mut() {
      config.launch_args = crate::wayfern_manager::checked_launch_args(&config.launch_args).await?;
    }

    // Sync cloud proxy credentials if the profile uses a cloud or cloud-derived proxy
    if let Some(ref pid) = proxy_id {
      if PROXY_MANAGER.is_cloud_or_derived(pid) || pid == crate::proxy_manager::CLOUD_PROXY_ID {
        log::debug!("Syncing cloud proxy credentials before profile creation proxy={pid}");
        CLOUD_AUTH.sync_cloud_proxy().await;
      }
    }

    if browser == "camoufox" {
      return Err(
        serde_json::json!({ "code": "CAMOUFOX_REMOVED" })
          .to_string()
          .into(),
      );
    }

    // Check if a profile with this name already exists (case insensitive)
    let existing_profiles = self.list_profiles()?;
    if existing_profiles
      .iter()
      .any(|p| p.name.to_lowercase() == name.to_lowercase())
    {
      return Err(
        serde_json::json!({ "code": "PROFILE_NAME_EXISTS", "params": { "name": name } })
          .to_string()
          .into(),
      );
    }

    // Generate a new UUID for this profile
    let profile_id = uuid::Uuid::new_v4();
    let started = std::time::Instant::now();
    let mut fingerprint_source = if browser == "wayfern" {
      "provided"
    } else {
      "none"
    };
    // The build a launch would move the profile to, downloaded first when
    // none is installed.
    let chosen = if browser == "wayfern" {
      crate::wayfern_manager::supported_version(app_handle, version)
        .await
        .map_err(|e| {
          log::error!(
            "Profile creation failed step=browser profile={profile_id} from={} elapsed_ms={} err=\"{e}\"",
            crate::log_redaction::Plain(version),
            started.elapsed().as_millis()
          );
          crate::wayfern_manager::update_failure(&e)
        })?
    } else {
      version.to_string()
    };
    let version = chosen.as_str();
    let profiles_dir = self.get_profiles_dir();
    let stored_dir = profiles_dir.join(profile_id.to_string());
    let profile_data_dir = stored_dir.join("profile");
    let profile_file = stored_dir.join("metadata.json");

    // Create profile directory with UUID and profile subdirectory
    create_dir_all(&stored_dir)?;
    if !ephemeral {
      create_dir_all(&profile_data_dir)?;
    }

    // For Wayfern profiles, generate fingerprint during creation
    let final_wayfern_config = if browser == "wayfern" {
      let mut config = wayfern_config.unwrap_or_default();

      // Always ensure executable_path is set to the user's binary location
      // Pass upstream proxy information to config for fingerprint generation
      if let Some(proxy_id_ref) = &proxy_id {
        if let Some(proxy_settings) = PROXY_MANAGER.get_proxy_settings_by_id(proxy_id_ref) {
          config.proxy = Some(crate::proxy_manager::ProxyManager::build_proxy_url(
            &proxy_settings,
          ));
        }
      }

      // Whether the fingerprint's location fields are known to match the
      // profile's routing. Provided fingerprints keep the old stamping
      // behavior; for generated ones this comes from the geolocation lookup.
      let mut geolocation_applied = true;

      // A caller-supplied device is a set of explicit field choices, not a
      let supplied_device = config
        .fingerprint
        .take()
        .and_then(|json| crate::wayfern_manager::WayfernManager::fingerprint_object(&json));

      // Generate a fingerprint if the profile has none.
      if config.fingerprint.is_none() && config.identity_id.is_none() {
        // A stand-in for fingerprint generation. It carries the new profile's
        // id so the generation's log lines name the profile being created.
        let temp_profile = BrowserProfile {
          id: profile_id,
          name: name.to_string(),
          browser: browser.to_string(),
          version: version.to_string(),
          proxy_id: proxy_id.clone(),
          // Carried, not None. Fingerprint generation reads this to decide
          // whether the profile routes its traffic at all; hardcoding None made
          // a VPN profile look direct, so its geolocation probe went out from
          // the user's real address and that location was baked into the
          // fingerprint, which the launch-time gate then rejects as a mismatch
          // the profile should never have had.
          vpn_id: vpn_id.clone(),
          launch_hook: launch_hook.clone(),
          process_id: None,
          last_launch: None,
          release_type: release_type.to_string(),
          wayfern_config: None,
          group_id: group_id.clone(),
          tags: Vec::new(),
          note: None,
          note_icon: None,
          note_color: None,
          external_id: None,
          window_color: None,
          sync_mode: SyncMode::Disabled,
          encryption_salt: None,
          last_sync: None,
          host_os: None,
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
        };

        match self
          .wayfern_manager
          .generate_fingerprint_config(app_handle, &temp_profile, &config)
          .await
        {
          Ok(generated) => {
            // The profile stores the identity id and the location, never the
            // device.
            config.identity_id = Some(generated.identity_id);
            config.location = generated.location;
            config.identity_baseline = None;
            config.fingerprint = None;
            geolocation_applied = generated.geolocation_applied;
            fingerprint_source = "generated";
          }
          Err(e) => {
            // Coded, not wrapped: re-`format!`ing the error here left a string
            // no layer above could classify, so a refusal answered 400 with no
            // trace of which rule refused.
            let coded = crate::wayfern_manager::wayfern_failure(
              &e.to_string(),
              "WAYFERN_FINGERPRINT_GENERATION_FAILED",
              config.os.as_deref(),
            );
            let _ = std::fs::remove_dir_all(&stored_dir);
            log::error!(
              "Profile creation failed step=fingerprint profile={profile_id} elapsed_ms={} err=\"{coded}\"",
              started.elapsed().as_millis()
            );
            return Err(coded.into());
          }
        }
      }

      if let Some(object) = supplied_device {
        let overrides =
          crate::wayfern_manager::WayfernManager::overrides_from_explicit_fingerprint(&object);
        if !overrides.is_empty() {
          config.identity_overrides = serde_json::to_string(&overrides).ok();
        }
        // A location the caller named wins over the one resolved for the exit;
        // whatever it leaves out keeps the resolved value.
        if let Some(location) = crate::wayfern_manager::WayfernManager::location_of(&object) {
          config.location = Some(location);
        }
      }

      // Record which proxy/geoip the fingerprint's location data was computed
      // for. On launch this is compared against the profile's current routing
      // so a proxy that was changed after creation triggers a location refresh
      // instead of showing a stale timezone. Only stamped when geolocation
      // actually succeeded: on failure the fingerprint carries the HOST
      // timezone/locale, and a stamped signature would match at launch and
      // suppress the refresh that repairs it — latching the leak permanently.
      config.geo_proxy_signature = if geolocation_applied {
        Some(crate::wayfern_manager::WayfernManager::geo_signature(
          proxy_id
            .as_ref()
            .and_then(|id| PROXY_MANAGER.get_proxy_settings_by_id(id))
            .as_ref(),
          vpn_id.as_deref(),
          config.geoip.as_ref(),
        ))
      } else {
        if !matches!(config.geoip.as_ref(), Some(serde_json::Value::Bool(false))) {
          log::warn!(
            "Geolocation not applied to new fingerprint; next launch refreshes it profile={profile_id}"
          );
        }
        None
      };

      // Clear the proxy from config after fingerprint generation
      config.proxy = None;

      Some(config)
    } else {
      wayfern_config.clone()
    };

    let profile = BrowserProfile {
      id: profile_id,
      name: name.to_string(),
      browser: browser.to_string(),
      version: version.to_string(),
      proxy_id: proxy_id.clone(),
      vpn_id: vpn_id.clone(),
      launch_hook,
      process_id: None,
      last_launch: None,
      release_type: release_type.to_string(),
      wayfern_config: final_wayfern_config,
      group_id: group_id.clone(),
      tags: Vec::new(),
      note: None,
      note_icon: None,
      note_color: None,
      external_id: None,
      // A random-looking pastel derived from the (random) profile id, so every
      // new profile gets a distinct, stable window color it can later override.
      window_color: Some(crate::wayfern_manager::derive_profile_color(&profile_id)),
      sync_mode: SyncMode::Disabled,
      encryption_salt: None,
      last_sync: None,
      host_os: Some(get_host_os()),
      ephemeral,
      temporary: false,
      extension_group_id: None,
      proxy_bypass_rules: Vec::new(),
      created_by_id: None,
      created_by_email: None,
      dns_blocklist,
      save_downloads: None,
      dns_server,
      status_id: None,
      start_urls: Vec::new(),
      password_protected: false,
      clear_on_close: false,
      created_at: Some(
        std::time::SystemTime::now()
          .duration_since(std::time::UNIX_EPOCH)
          .map(|d| d.as_secs())
          .unwrap_or(0),
      ),
      updated_at: Some(crate::proxy_manager::now_secs()),
    };

    // Save profile info
    self.save_profile(&profile)?;
    crate::profile::origin::record(&profile.id, crate::profile::origin::Origin::Created);

    // Verify the profile was saved correctly
    if !profile_file.exists() {
      return Err(format!("Failed to create profile file for '{name}'").into());
    }

    log::info!(
      "Profile created profile={profile_id} browser={} version={} proxy={} vpn={} group={} ephemeral={ephemeral} fingerprint={fingerprint_source} elapsed_ms={}",
      crate::log_redaction::Plain(browser),
      crate::log_redaction::Plain(version),
      proxy_id.as_deref().unwrap_or("-"),
      vpn_id.as_deref().unwrap_or("-"),
      group_id.as_deref().unwrap_or("-"),
      started.elapsed().as_millis()
    );

    // Emit profile creation event
    if let Err(e) = events::emit_empty("profiles-changed") {
      log::warn!("Event emit failed event=profiles-changed err=\"{e}\"");
    }

    Ok(profile)
  }

  pub fn save_profile_unchanged(
    &self,
    expected: &BrowserProfile,
    profile: &BrowserProfile,
  ) -> Result<bool, Box<dyn std::error::Error>> {
    let profile_file = self
      .get_profiles_dir()
      .join(profile.id.to_string())
      .join("metadata.json");
    let json = serde_json::to_string_pretty(profile)?;
    let _serialized = METADATA_WRITES.lock().unwrap_or_else(|e| e.into_inner());
    let current = fs::read_to_string(&profile_file)?;
    if !holds_profile(&current, expected)? {
      return Ok(false);
    }
    atomic_write_locked(&profile_file, json.as_bytes())?;
    drop(_serialized);
    if expected.tags != profile.tags {
      self.rebuild_tags();
    }
    Ok(true)
  }

  /// Change the stored copy of a profile under the write lock, and save it
  /// when `change` returns true. For a writer whose own copy can be older than
  /// the stored one: what was saved after that writer read the profile stays.
  /// Returns the stored copy as it is afterwards.
  pub fn update_stored(
    &self,
    profile_id: &uuid::Uuid,
    change: impl FnOnce(&mut BrowserProfile) -> bool,
  ) -> Result<BrowserProfile, Box<dyn std::error::Error>> {
    let profile_file = self
      .get_profiles_dir()
      .join(profile_id.to_string())
      .join("metadata.json");
    let serialized = METADATA_WRITES.lock().unwrap_or_else(|e| e.into_inner());
    let mut stored: BrowserProfile = serde_json::from_str(&fs::read_to_string(&profile_file)?)?;
    let tags = stored.tags.clone();
    if !change(&mut stored) {
      return Ok(stored);
    }
    atomic_write_locked(
      &profile_file,
      serde_json::to_string_pretty(&stored)?.as_bytes(),
    )?;
    drop(serialized);
    if stored.tags != tags {
      self.rebuild_tags();
    }
    Ok(stored)
  }

  /// Write a profile and update tag suggestions when its tags changed.
  pub fn save_profile(&self, profile: &BrowserProfile) -> Result<(), Box<dyn std::error::Error>> {
    if self.write_profile(profile)? {
      self.rebuild_tags();
    }
    Ok(())
  }

  /// Write a profile's metadata.json. Returns whether its tags differ from
  /// the stored ones, so a batch can rebuild tag suggestions once at the end.
  fn write_profile(&self, profile: &BrowserProfile) -> Result<bool, Box<dyn std::error::Error>> {
    let profiles_dir = self.get_profiles_dir();
    let stored_dir = profiles_dir.join(profile.id.to_string());
    let profile_file = stored_dir.join("metadata.json");

    // Ensure the UUID directory exists
    create_dir_all(&stored_dir)?;

    let previous_tags = load_metadata(&profile_file).map(|p| p.tags);
    let json = serde_json::to_string_pretty(profile)?;
    atomic_write(&profile_file, json.as_bytes())?;

    Ok(previous_tags.unwrap_or_default() != profile.tags)
  }

  /// Store a new profile of a batch. `metadata.json` comes last, so what the
  /// batch put in its folder before appears together with it. The batch calls
  /// `batch_added` once at its end.
  pub(crate) fn add_in_batch(
    &self,
    profile: &BrowserProfile,
  ) -> Result<(), Box<dyn std::error::Error>> {
    create_dir_all(profile.get_profile_data_path(&self.get_profiles_dir()))?;
    crate::profile::origin::record(&profile.id, crate::profile::origin::Origin::Created);
    self.write_profile(profile)?;
    Ok(())
  }

  /// Tell the app about the profiles a batch added.
  pub(crate) fn batch_added(&self) {
    self.rebuild_tags();
    if let Err(e) = events::emit_empty("profiles-changed") {
      log::warn!("Event emit failed event=profiles-changed err=\"{e}\"");
    }
  }

  /// Rebuild tag suggestions from every profile.
  fn rebuild_tags(&self) {
    let profiles = self.list_profiles().unwrap_or_default();
    let _ = crate::tag_manager::TAG_MANAGER.lock().map(|tm| {
      let _ = tm.rebuild_from_profiles(&profiles);
    });
  }

  pub fn list_profiles(&self) -> Result<Vec<BrowserProfile>, Box<dyn std::error::Error>> {
    let profiles_dir = self.get_profiles_dir();
    if !profiles_dir.exists() {
      return Ok(vec![]);
    }

    let mut profiles = Vec::new();
    let mut seen = std::collections::HashSet::new();
    // One entry the disk refuses must not hide every other profile.
    for entry in fs::read_dir(&profiles_dir)?.flatten() {
      // UUID directories containing metadata.json. A stat of the file inside
      // also settles whether the entry is a directory.
      let metadata_file = entry.path().join("metadata.json");
      if let Some(profile) = load_metadata(&metadata_file) {
        profiles.push(profile);
      }
      seen.insert(metadata_file);
    }

    METADATA_CACHE
      .lock()
      .unwrap_or_else(|e| e.into_inner())
      .retain(|path, _| {
        path.parent().and_then(Path::parent) != Some(profiles_dir.as_path()) || seen.contains(path)
      });

    Ok(profiles)
  }

  /// The profiles `list_profiles` leaves out although they are on disk.
  pub fn unreadable_profiles(&self) -> Vec<crate::profile::unreadable::UnreadableProfile> {
    let Ok(entries) = fs::read_dir(self.get_profiles_dir()) else {
      return Vec::new();
    };
    entries
      .flatten()
      .map(|entry| entry.path())
      .filter(|dir| load_metadata(&dir.join("metadata.json")).is_none())
      .filter_map(|dir| crate::profile::unreadable::diagnose(&dir))
      .collect()
  }

  /// One profile by id, read from its own metadata.json.
  pub fn find_profile(
    &self,
    profile_id: &str,
  ) -> Result<BrowserProfile, Box<dyn std::error::Error>> {
    let profile_uuid =
      uuid::Uuid::parse_str(profile_id).map_err(|_| format!("Invalid profile ID: {profile_id}"))?;
    self
      .lookup_profile(&profile_uuid)?
      .ok_or_else(|| format!("Profile with ID '{profile_id}' not found").into())
  }

  /// One profile by id, read from its own metadata.json. Only a miss lists
  /// every profile, for a folder whose name is not the id it holds.
  pub fn lookup_profile(
    &self,
    profile_uuid: &uuid::Uuid,
  ) -> Result<Option<BrowserProfile>, Box<dyn std::error::Error>> {
    let metadata_file = self
      .get_profiles_dir()
      .join(profile_uuid.to_string())
      .join("metadata.json");
    if let Some(profile) = load_metadata(&metadata_file).filter(|p| p.id == *profile_uuid) {
      return Ok(Some(profile));
    }
    Ok(
      self
        .list_profiles()?
        .into_iter()
        .find(|p| p.id == *profile_uuid),
    )
  }

  pub fn rename_profile(
    &self,
    _app_handle: &tauri::AppHandle,
    profile_id: &str,
    new_name: &str,
  ) -> Result<BrowserProfile, Box<dyn std::error::Error>> {
    let new_name = new_name.trim();
    if new_name.is_empty() {
      return Err(
        serde_json::json!({ "code": "NAME_CANNOT_BE_EMPTY" })
          .to_string()
          .into(),
      );
    }

    let existing_profiles = self.list_profiles()?;
    let profile_uuid =
      uuid::Uuid::parse_str(profile_id).map_err(|_| format!("Invalid profile ID: {profile_id}"))?;
    // Case-insensitive, but a profile never collides with itself.
    if existing_profiles
      .iter()
      .any(|p| p.id != profile_uuid && p.name.to_lowercase() == new_name.to_lowercase())
    {
      return Err(
        serde_json::json!({ "code": "PROFILE_NAME_EXISTS", "params": { "name": new_name } })
          .to_string()
          .into(),
      );
    }

    let mut profile = existing_profiles
      .into_iter()
      .find(|p| p.id == profile_uuid)
      .ok_or_else(|| format!("Profile with ID '{profile_id}' not found"))?;
    if profile.name == new_name {
      return Ok(profile);
    }

    // Update profile name (no need to move directories since we use UUID)
    profile.name = new_name.to_string();
    profile.updated_at = Some(crate::proxy_manager::edited_after(
      profile.updated_at.unwrap_or(0),
    ));

    // Save profile with new name
    self.save_profile(&profile)?;

    crate::sync::queue_profile_sync_if_eligible(&profile);
    report_team_edit(&profile, "profile.rename", &["name"]);

    // Emit profile rename event
    if let Err(e) = events::emit_empty("profiles-changed") {
      log::warn!("Event emit failed event=profiles-changed err=\"{e}\"");
    }

    Ok(profile)
  }

  /// Delete a profile the recoverable way: it is moved to the trash and can
  /// be restored until it expires. Ephemeral profiles have nothing to keep
  /// and are destroyed outright.
  pub fn delete_profile(
    &self,
    app_handle: &tauri::AppHandle,
    profile_id: &str,
  ) -> Result<(), Box<dyn std::error::Error>> {
    self.remove_profile(app_handle, profile_id, false, true)
  }

  /// Destroy a profile and its data for good, bypassing the trash.
  /// Mark a freshly created profile as belonging to one automation run.
  ///
  /// Set after creation rather than threaded through every creation signature:
  /// only the REST and MCP paths can ask for it, and both already hold the
  /// profile they just made. Implies `ephemeral`, because a disposable profile
  /// must not leave a data directory on real disk either.
  pub fn mark_profile_temporary(
    &self,
    profile_id: &str,
  ) -> Result<BrowserProfile, Box<dyn std::error::Error>> {
    let mut profile = self.find_profile(profile_id)?;
    profile.temporary = true;
    profile.ephemeral = true;
    self.save_profile(&profile)?;
    Ok(profile)
  }

  /// Which temporary profiles a startup sweep should destroy.
  ///
  /// A temporary profile is destroyed when its browser stops, so one still
  /// here at startup either outlived a crash or is being used by a browser
  /// this app did not start. `is_running` decides between the two, and is a
  /// parameter so the rule can be tested without a process table.
  pub fn temporary_profiles_to_sweep(
    profiles: &[BrowserProfile],
    is_running: impl Fn(u32) -> bool,
  ) -> Vec<String> {
    profiles
      .iter()
      .filter(|profile| profile.temporary)
      .filter(|profile| !profile.process_id.is_some_and(&is_running))
      .map(|profile| profile.id.to_string())
      .collect()
  }

  /// Destroy every temporary profile that no live browser is using.
  ///
  /// Runs at startup: a crash, a kill -9 or a power cut leaves a temporary
  /// profile behind, and nothing else would ever remove it. Returns how many
  /// were destroyed.
  pub fn sweep_temporary_profiles(&self, app_handle: &tauri::AppHandle) -> usize {
    let Ok(profiles) = self.list_profiles() else {
      return 0;
    };
    let stale =
      Self::temporary_profiles_to_sweep(&profiles, crate::proxy_storage::is_process_running);
    let mut swept = 0;
    for profile_id in stale {
      match self.delete_profile_permanently(app_handle, &profile_id) {
        Ok(()) => {
          swept += 1;
          log::info!("Swept temporary profile left by an earlier run profile={profile_id}");
        }
        Err(e) => log::warn!("Temporary profile sweep failed profile={profile_id} err=\"{e}\""),
      }
    }
    swept
  }

  pub fn delete_profile_permanently(
    &self,
    app_handle: &tauri::AppHandle,
    profile_id: &str,
  ) -> Result<(), Box<dyn std::error::Error>> {
    self.remove_profile(app_handle, profile_id, true, true)
  }

  /// The one removal path. `permanent` destroys the directory; otherwise it
  /// moves to the trash. Either way the cloud sees a delete (tombstone) and
  /// any team lock is released, so a trashed profile is indistinguishable
  /// from a deleted one for every other device.
  fn remove_profile(
    &self,
    app_handle: &tauri::AppHandle,
    profile_id: &str,
    permanent: bool,
    emit_events: bool,
  ) -> Result<(), Box<dyn std::error::Error>> {
    let started = std::time::Instant::now();
    let removed = self.find_profile(profile_id).ok();
    let outcome = self.remove_profile_unlogged(app_handle, profile_id, permanent, emit_events)?;
    if permanent {
      crate::cookie_health::forget(profile_id);
    }
    if let Some(profile) = &removed {
      report_team_edit(profile, "profile.delete", &[]);
    }
    log::info!(
      "Profile deleted profile={profile_id} {outcome} elapsed_ms={}",
      started.elapsed().as_millis()
    );
    Ok(())
  }

  /// Returns `key=value` facts about what the removal did, for the log line.
  /// Failures log here: some returned errors carry the profile name.
  fn remove_profile_unlogged(
    &self,
    app_handle: &tauri::AppHandle,
    profile_id: &str,
    permanent: bool,
    emit_events: bool,
  ) -> Result<String, Box<dyn std::error::Error>> {
    let profile = self.find_profile(profile_id)?;

    if crate::profile::trash::is_running_locally(&profile) {
      return Err(crate::backend_error("PROFILE_RUNNING").into());
    }

    // Before its files go. The cloud delete below waits until it has ended.
    crate::sync::request_sync_cancel(profile_id);

    // An ephemeral profile keeps its data in RAM; there is nothing to trash.
    // "Delete at once" (a retention of 0 days) turns the trash off: the
    // profile is erased where it lies and never passes through the trash.
    let retention_days = crate::profile::trash::retention_days();
    let permanent = permanent || profile.ephemeral || retention_days == 0;
    let now = crate::proxy_manager::now_secs();

    // A decrypted or in-memory copy must not outlive the profile it belonged
    // to. The running-browser guard above only rejects a live process, and
    // the keep-decrypted path deliberately clears process_id while leaving
    // the plaintext tree populated. No-ops when there is no ephemeral dir.
    crate::profile::password::discard_copy(&profile.id);

    let was_sync_enabled = profile.is_sync_enabled();
    let profiles_dir = self.get_profiles_dir();
    let stored_dir = profiles_dir.join(profile.id.to_string());

    if permanent {
      self.forget_profile_side_state(profile_id);
      if stored_dir.exists() {
        crate::fs_secure::secure_remove_dir_all(&stored_dir, true).inspect_err(|e| {
          log::error!("Profile erase failed profile={profile_id} err=\"{e}\"");
        })?;
      }
      if stored_dir.exists() {
        log::error!("Profile erase incomplete: directory still exists profile={profile_id}");
        return Err(format!("Failed to completely delete profile '{}'", profile.name).into());
      }
    } else {
      let _guard = crate::profile::trash::mutation_lock();
      crate::profile::trash::trash_profile(
        &profiles_dir,
        &crate::profile::trash::trash_dir(),
        &profile,
        now,
        retention_days,
      )
      .inspect_err(|e| log::error!("Profile trash failed profile={profile_id} err=\"{e}\""))?;
    }

    let outcome = format!(
      "mode={} ephemeral={} sync_delete={}",
      if permanent { "erased" } else { "trashed" },
      profile.ephemeral,
      if was_sync_enabled { "queued" } else { "none" }
    );

    // The browser is not running, so the team lock is normally released
    // already; this only drops a lock a crash left behind.
    let lock_profile = profile.clone();
    tauri::async_runtime::spawn(async move {
      crate::team_lock::release_team_lock_if_needed(&lock_profile).await;
    });

    // From the cloud's point of view a trashed profile is deleted. The delete
    // stays owed until it lands, so one that cannot reach the server is
    // retried when sync next starts instead of the profile downloading back.
    if was_sync_enabled {
      crate::sync::pending_deletes::record(profile_id, now);
      let profile_id_owned = profile_id.to_string();
      let app_handle_clone = app_handle.clone();
      let task = tauri::async_runtime::spawn(async move {
        match crate::sync::SyncEngine::create_from_settings(&app_handle_clone).await {
          Ok(engine) => {
            if let Err(e) = engine.delete_profile(&profile_id_owned).await {
              log::warn!(
                "Remote profile delete failed; retried when sync next starts profile={profile_id_owned} err=\"{e}\""
              );
            } else {
              crate::sync::pending_deletes::forget(&profile_id_owned);
              log::info!("Remote profile deleted profile={profile_id_owned}");
            }
          }
          Err(e) => {
            log::debug!(
              "Remote profile delete skipped: sync not configured profile={profile_id_owned} err=\"{e}\""
            );
          }
        }
      });
      crate::sync::pending_deletes::track(profile_id, task);
    }

    if emit_events {
      self.after_profiles_removed(!permanent);
    }

    Ok(outcome)
  }

  /// State that lives outside the profile directory and only makes sense
  /// while the profile can still come back. Dropped when it cannot.
  fn forget_profile_side_state(&self, profile_id: &str) {
    // Launch-gate acknowledgements are keyed by profile id and are not synced,
    // so nothing else would ever clean them up.
    crate::launch_gate_prefs::forget_profile(profile_id);
    // The last exit address, kept for the shared exit warning.
    crate::shared_exit::forget(profile_id);
    // Per-domain traffic history is zero-overwritten on removal.
    crate::traffic_stats::delete_traffic_stats(profile_id);
    // Device-only 2FA keys for the profile's accounts.
    crate::profile_totp::forget_profile(profile_id);
    // What the agent learnt about the profile, sealed on this device.
    crate::agent_tasks::memory::forget_profile(profile_id);
    crate::profile::activity::forget(profile_id);
    crate::download_behavior::delete_default_folder(profile_id);
  }

  /// Bookkeeping after one or more profiles left the live list.
  fn after_profiles_removed(&self, trashed: bool) {
    self.rebuild_tags();

    if let Err(e) = DownloadedBrowsersRegistry::instance().cleanup_unused_binaries() {
      log::warn!("Unused binary cleanup after profile delete failed err=\"{e}\"");
    }

    if let Err(e) = events::emit_empty("profiles-changed") {
      log::warn!("Event emit failed event=profiles-changed err=\"{e}\"");
    }
    if trashed {
      if let Err(e) = events::emit_empty("trash-changed") {
        log::warn!("Event emit failed event=trash-changed err=\"{e}\"");
      }
    }
  }

  /// Move a trashed profile back into the live list under its original id.
  ///
  /// The profile comes back with sync off, next to the sync mode it had. The
  /// caller (the Tauri command) turns sync back on once the tombstone the
  /// delete wrote is gone from the cloud.
  pub fn restore_trashed_profile(
    &self,
    profile_id: &str,
  ) -> Result<(BrowserProfile, SyncMode), Box<dyn std::error::Error>> {
    let _guard = crate::profile::trash::mutation_lock();
    let live = self.list_profiles()?;
    let groups: std::collections::HashSet<String> = crate::group_manager::GROUP_MANAGER
      .lock()
      .map(|gm| {
        gm.get_all_groups()
          .unwrap_or_default()
          .into_iter()
          .map(|g| g.id)
          .collect()
      })
      .unwrap_or_default();

    let (profile, sync_mode) = crate::profile::trash::restore_profile(
      &self.get_profiles_dir(),
      &crate::profile::trash::trash_dir(),
      profile_id,
      &live,
      &|group_id| groups.contains(group_id),
      crate::proxy_manager::now_secs(),
    )?;
    // The normal save path, so tag suggestions pick the profile up again.
    self.save_profile(&profile)?;
    if sync_mode != SyncMode::Disabled {
      crate::team_activity::record("profile.restore", profile_id, Some(&profile.name), None);
    }

    log::info!("Profile restored from trash profile={profile_id}");
    if let Err(e) = events::emit_empty("profiles-changed") {
      log::warn!("Event emit failed event=profiles-changed err=\"{e}\"");
    }
    if let Err(e) = events::emit_empty("trash-changed") {
      log::warn!("Event emit failed event=trash-changed err=\"{e}\"");
    }
    Ok((profile, sync_mode))
  }

  pub fn purge_trashed_profile(&self, profile_id: &str) -> Result<(), Box<dyn std::error::Error>> {
    let _guard = crate::profile::trash::mutation_lock();
    crate::profile::trash::purge_entry(&crate::profile::trash::trash_dir(), profile_id)?;
    self.after_trash_purged(std::slice::from_ref(&profile_id.to_string()));
    Ok(())
  }

  /// Destroy every trashed profile. Returns how many were removed.
  pub fn empty_trash(&self) -> Result<usize, Box<dyn std::error::Error>> {
    let _guard = crate::profile::trash::mutation_lock();
    let purged = crate::profile::trash::purge_all(&crate::profile::trash::trash_dir())?;
    self.after_trash_purged(&purged);
    Ok(purged.len())
  }

  /// Destroy every trashed profile whose retention has run out. Returns how
  /// many were removed.
  pub fn purge_expired_trash(&self) -> usize {
    let _guard = crate::profile::trash::mutation_lock();
    let purged = crate::profile::trash::purge_expired(
      &crate::profile::trash::trash_dir(),
      crate::proxy_manager::now_secs(),
      crate::profile::trash::retention_days(),
    );
    self.after_trash_purged(&purged);
    purged.len()
  }

  fn after_trash_purged(&self, purged_ids: &[String]) {
    if purged_ids.is_empty() {
      return;
    }
    for id in purged_ids {
      self.forget_profile_side_state(id);
    }
    if let Err(e) = DownloadedBrowsersRegistry::instance().cleanup_unused_binaries() {
      log::warn!("Unused binary cleanup after trash purge failed err=\"{e}\"");
    }
    if let Err(e) = events::emit_empty("trash-changed") {
      log::warn!("Event emit failed event=trash-changed err=\"{e}\"");
    }
  }

  /// Delete a profile from the local filesystem only, without triggering remote sync deletion.
  /// Used when a profile was deleted on another device and the local copy should be cleaned up.
  /// The copy is erased the same way a local permanent delete erases it.
  pub fn delete_profile_local_only(
    &self,
    profile_id: &str,
  ) -> Result<(), Box<dyn std::error::Error>> {
    match uuid::Uuid::parse_str(profile_id) {
      Ok(id) => crate::profile::password::discard_copy(&id),
      Err(_) => {
        crate::ephemeral_dirs::remove_ephemeral_dir(profile_id);
      }
    }
    self.forget_profile_side_state(profile_id);
    let profiles_dir = self.get_profiles_dir();
    let profile_dir = profiles_dir.join(profile_id);
    if profile_dir.exists() {
      crate::fs_secure::secure_remove_dir_all(&profile_dir, true)?;
      log::info!("Profile erased: deleted on another device profile={profile_id}");
    }

    if let Err(e) = crate::downloaded_browsers_registry::DownloadedBrowsersRegistry::instance()
      .cleanup_unused_binaries()
    {
      log::warn!("Unused binary cleanup after remote delete failed err=\"{e}\"");
    }

    let _ = crate::events::emit_empty("profiles-changed");
    Ok(())
  }

  pub fn update_profile_version(
    &self,
    _app_handle: &tauri::AppHandle,
    profile_id: &str,
    version: &str,
  ) -> Result<BrowserProfile, Box<dyn std::error::Error>> {
    let mut profile = self.find_profile(profile_id)?;

    // Check if the browser is currently running
    if profile.process_id.is_some() {
      return Err(
        "Cannot update version while browser is running. Please stop the browser first.".into(),
      );
    }

    // Verify the new version is downloaded
    let browser_type = BrowserType::from_str(&profile.browser)
      .map_err(|_| format!("Invalid browser type: {}", profile.browser))?;
    let browser = create_browser(browser_type.clone());
    let binaries_dir = self.get_binaries_dir();

    if !browser.is_version_downloaded(version, &binaries_dir) {
      return Err(format!("Browser version {version} is not downloaded").into());
    }

    // Update version
    profile.version = version.to_string();

    profile.release_type = "stable".to_string();

    // Save the updated profile
    self.save_profile(&profile)?;

    // Emit profile update event
    if let Err(e) = events::emit_empty("profiles-changed") {
      log::warn!("Event emit failed event=profiles-changed err=\"{e}\"");
    }

    Ok(profile)
  }

  pub fn assign_profiles_to_group(
    &self,
    _app_handle: &tauri::AppHandle,
    profile_ids: Vec<String>,
    group_id: Option<String>,
  ) -> Result<(), Box<dyn std::error::Error>> {
    let profiles = self.list_profiles()?;

    for profile_id in profile_ids {
      let profile_uuid = uuid::Uuid::parse_str(&profile_id)
        .map_err(|_| format!("Invalid profile ID: {profile_id}"))?;
      let mut profile = profiles
        .iter()
        .find(|p| p.id == profile_uuid)
        .ok_or_else(|| format!("Profile with ID '{profile_id}' not found"))?
        .clone();

      // Check if browser is running
      if profile.process_id.is_some() {
        return Err(format!(
          "Cannot modify group for profile '{}' while browser is running. Please stop the browser first.", profile.name
        ).into());
      }

      profile.group_id = group_id.clone();
      profile.updated_at = Some(crate::proxy_manager::edited_after(
        profile.updated_at.unwrap_or(0),
      ));
      self.save_profile(&profile)?;

      crate::sync::queue_profile_sync_if_eligible(&profile);
      report_team_edit(&profile, "profile.update", &["group"]);

      // Auto-enable sync for new group if profile has sync enabled
      if profile.is_sync_enabled() {
        if let Some(ref new_group_id) = group_id {
          let group_id_clone = new_group_id.clone();
          tauri::async_runtime::spawn(async move {
            let _ = crate::sync::enable_group_sync_if_needed(&group_id_clone).await;
            crate::sync::queue_sync(crate::sync::EntityKind::Group, &group_id_clone);
          });
        }
      }
    }

    // Emit profile group assignment event
    if let Err(e) = events::emit_empty("profiles-changed") {
      log::warn!("Event emit failed event=profiles-changed err=\"{e}\"");
    }

    Ok(())
  }

  pub fn update_profile_tags(
    &self,
    _app_handle: &tauri::AppHandle,
    profile_id: &str,
    tags: Vec<String>,
  ) -> Result<BrowserProfile, Box<dyn std::error::Error>> {
    let mut profile = self.find_profile(profile_id)?;

    let mut seen = std::collections::HashSet::new();
    let mut deduped: Vec<String> = Vec::new();
    for t in tags.into_iter() {
      if seen.insert(t.clone()) {
        deduped.push(t);
      }
    }
    profile.tags = deduped;
    profile.updated_at = Some(crate::proxy_manager::edited_after(
      profile.updated_at.unwrap_or(0),
    ));

    // Save profile
    self.save_profile(&profile)?;

    crate::sync::queue_profile_sync_if_eligible(&profile);
    report_team_edit(&profile, "profile.update", &["tags"]);

    // Emit profile tags update event
    if let Err(e) = events::emit_empty("profiles-changed") {
      log::warn!("Event emit failed event=profiles-changed err=\"{e}\"");
    }

    Ok(profile)
  }

  /// Sets the note's text, icon and color together. Saving the same note
  /// again is no edit.
  pub fn update_profile_note(
    &self,
    profile_id: &str,
    note: super::note::ProfileNote,
  ) -> Result<BrowserProfile, Box<dyn std::error::Error>> {
    let mut profile = self.find_profile(profile_id)?;
    if !note.apply_to(&mut profile) {
      return Ok(profile);
    }
    profile.updated_at = Some(crate::proxy_manager::edited_after(
      profile.updated_at.unwrap_or(0),
    ));

    // Save profile
    self.save_profile(&profile)?;

    crate::sync::queue_profile_sync_if_eligible(&profile);
    report_team_edit(&profile, "profile.update", &["note"]);

    // Emit profile note update event
    if let Err(e) = events::emit_empty("profiles-changed") {
      log::warn!("Event emit failed event=profiles-changed err=\"{e}\"");
    }

    Ok(profile)
  }

  /// Downloads save without asking, keeping a folder chosen earlier, or ask
  /// again. A browser running here takes the change at once.
  pub fn update_profile_save_downloads(
    &self,
    profile_id: &str,
    save: bool,
    folder: Option<Option<String>>,
  ) -> Result<BrowserProfile, Box<dyn std::error::Error>> {
    let mut profile = self.find_profile(profile_id)?;
    profile.save_downloads = match (save, profile.save_downloads.take()) {
      (false, _) => None,
      (true, kept) => {
        let mut choice = kept.unwrap_or_default();
        if let Some(folder) = folder {
          choice.folder = folder
            .map(|folder| folder.trim().to_string())
            .filter(|folder| !folder.is_empty());
        }
        Some(choice)
      }
    };
    profile.updated_at = Some(crate::proxy_manager::edited_after(
      profile.updated_at.unwrap_or(0),
    ));
    self.save_profile(&profile)?;
    crate::sync::queue_profile_sync_if_eligible(&profile);
    report_team_edit(&profile, "profile.update", &["save_downloads"]);
    if let Err(e) = events::emit_empty("profiles-changed") {
      log::warn!("Event emit failed event=profiles-changed err=\"{e}\"");
    }
    if profile.process_id.is_some() {
      let running = profile.clone();
      tokio::spawn(async move {
        match crate::download_behavior::folder_of(&running) {
          Some(folder) => {
            crate::download_behavior::enable(&running, folder).await;
          }
          None => crate::download_behavior::disable(&running.id.to_string()),
        }
      });
    }
    Ok(profile)
  }

  pub fn update_profile_clear_on_close(
    &self,
    _app_handle: &tauri::AppHandle,
    profile_id: &str,
    clear_on_close: bool,
  ) -> Result<BrowserProfile, Box<dyn std::error::Error>> {
    let mut profile = self.find_profile(profile_id)?;

    // Ephemeral profiles are already wiped on close; password-protected ones
    // re-encrypt and never persist plaintext — the flag is meaningless there.
    if clear_on_close && (profile.ephemeral || profile.password_protected) {
      return Err(
        serde_json::json!({ "code": "CLEAR_ON_CLOSE_UNAVAILABLE" })
          .to_string()
          .into(),
      );
    }

    profile.clear_on_close = clear_on_close;
    profile.updated_at = Some(crate::proxy_manager::edited_after(
      profile.updated_at.unwrap_or(0),
    ));

    self.save_profile(&profile)?;

    crate::sync::queue_profile_sync_if_eligible(&profile);
    report_team_edit(&profile, "profile.update", &["clear_on_close"]);

    if let Err(e) = events::emit_empty("profiles-changed") {
      log::warn!("Event emit failed event=profiles-changed err=\"{e}\"");
    }

    Ok(profile)
  }

  pub fn update_profile_window_color(
    &self,
    _app_handle: &tauri::AppHandle,
    profile_id: &str,
    window_color: Option<String>,
  ) -> Result<BrowserProfile, Box<dyn std::error::Error>> {
    let mut profile = self.find_profile(profile_id)?;

    // Normalize to lowercase #RRGGBB, or clear (None) for an invalid/empty value
    // so it reverts to the auto id-derived color at next launch.
    profile.window_color = window_color.and_then(|c| {
      let hex = c.trim().trim_start_matches('#');
      (hex.len() == 6 && hex.chars().all(|ch| ch.is_ascii_hexdigit()))
        .then(|| format!("#{}", hex.to_lowercase()))
    });
    profile.updated_at = Some(crate::proxy_manager::edited_after(
      profile.updated_at.unwrap_or(0),
    ));

    self.save_profile(&profile)?;
    crate::sync::queue_profile_sync_if_eligible(&profile);
    report_team_edit(&profile, "profile.update", &["window_color"]);
    if let Err(e) = events::emit_empty("profiles-changed") {
      log::warn!("Event emit failed event=profiles-changed err=\"{e}\"");
    }

    Ok(profile)
  }

  pub fn update_profile_launch_hook(
    &self,
    _app_handle: &tauri::AppHandle,
    profile_id: &str,
    launch_hook: Option<String>,
  ) -> Result<BrowserProfile, Box<dyn std::error::Error>> {
    let mut profile = self.find_profile(profile_id)?;

    profile.launch_hook = Self::normalize_launch_hook(launch_hook)?;
    profile.updated_at = Some(crate::proxy_manager::edited_after(
      profile.updated_at.unwrap_or(0),
    ));

    self.save_profile(&profile)?;

    crate::sync::queue_profile_sync_if_eligible(&profile);
    report_team_edit(&profile, "profile.update", &["launch_hook"]);

    if let Err(e) = events::emit("profile-updated", &profile) {
      log::warn!("Event emit failed event=profile-updated err=\"{e}\"");
    }

    if let Err(e) = events::emit_empty("profiles-changed") {
      log::warn!("Event emit failed event=profiles-changed err=\"{e}\"");
    }

    Ok(profile)
  }

  pub fn update_profile_proxy_bypass_rules(
    &self,
    _app_handle: &tauri::AppHandle,
    profile_id: &str,
    rules: Vec<String>,
  ) -> Result<BrowserProfile, Box<dyn std::error::Error>> {
    let rules = crate::bypass_rules::checked(rules)?;
    let mut profile = self.find_profile(profile_id)?;
    if profile.proxy_bypass_rules == rules {
      return Ok(profile);
    }

    profile.proxy_bypass_rules = rules;
    profile.updated_at = Some(crate::proxy_manager::edited_after(
      profile.updated_at.unwrap_or(0),
    ));

    self.save_profile(&profile)?;

    crate::sync::queue_profile_sync_if_eligible(&profile);
    report_team_edit(&profile, "profile.update", &["proxy_bypass_rules"]);

    if let Err(e) = events::emit_empty("profiles-changed") {
      log::warn!("Event emit failed event=profiles-changed err=\"{e}\"");
    }

    Ok(profile)
  }

  pub fn update_profile_dns_blocklist(
    &self,
    profile_id: &str,
    dns_blocklist: Option<String>,
  ) -> Result<BrowserProfile, Box<dyn std::error::Error>> {
    let mut profile = self.find_profile(profile_id)?;

    profile.dns_blocklist = dns_blocklist;
    profile.updated_at = Some(crate::proxy_manager::edited_after(
      profile.updated_at.unwrap_or(0),
    ));

    self.save_profile(&profile)?;

    crate::sync::queue_profile_sync_if_eligible(&profile);
    report_team_edit(&profile, "profile.update", &["dns_blocklist"]);

    if let Err(e) = events::emit_empty("profiles-changed") {
      log::warn!("Event emit failed event=profiles-changed err=\"{e}\"");
    }

    Ok(profile)
  }

  /// Takes effect at the next launch: a running browser keeps the worker it
  /// started with.
  pub fn update_profile_dns_server(
    &self,
    profile_id: &str,
    dns_server: Option<String>,
  ) -> Result<BrowserProfile, Box<dyn std::error::Error>> {
    let dns_server = crate::profile_dns::normalize_dns_server(dns_server)?;
    let mut profile = self.find_profile(profile_id)?;
    if profile.dns_server == dns_server {
      return Ok(profile);
    }

    profile.dns_server = dns_server;
    profile.updated_at = Some(crate::proxy_manager::edited_after(
      profile.updated_at.unwrap_or(0),
    ));

    self.save_profile(&profile)?;

    crate::sync::queue_profile_sync_if_eligible(&profile);
    report_team_edit(&profile, "profile.update", &["dns_server"]);

    if let Err(e) = events::emit_empty("profiles-changed") {
      log::warn!("Event emit failed event=profiles-changed err=\"{e}\"");
    }

    Ok(profile)
  }

  /// Replaces the Wayfern launch arguments. Takes effect at the next launch.
  pub async fn update_profile_launch_args(
    &self,
    profile_id: &str,
    launch_args: Vec<String>,
  ) -> Result<BrowserProfile, Box<dyn std::error::Error>> {
    let launch_args = crate::wayfern_manager::checked_launch_args(&launch_args).await?;
    let mut profile = self.find_profile(profile_id)?;
    let config = profile.wayfern_config.get_or_insert_with(Default::default);
    if config.launch_args == launch_args {
      return Ok(profile);
    }
    config.launch_args = launch_args;
    profile.updated_at = Some(crate::proxy_manager::edited_after(
      profile.updated_at.unwrap_or(0),
    ));
    self.save_profile(&profile)?;
    crate::sync::queue_profile_sync_if_eligible(&profile);
    // The field the settings form reports for the same edit.
    report_team_edit(&profile, "profile.update", &["fingerprint"]);
    if let Err(e) = events::emit_empty("profiles-changed") {
      log::warn!("Event emit failed event=profiles-changed err=\"{e}\"");
    }
    Ok(profile)
  }

  /// Takes effect at the next launch, like every launch setting.
  pub fn update_profile_start_urls(
    &self,
    profile_id: &str,
    start_urls: Vec<String>,
  ) -> Result<BrowserProfile, Box<dyn std::error::Error>> {
    let start_urls = checked_start_urls(start_urls)?;
    let mut profile = self.find_profile(profile_id)?;
    if profile.start_urls == start_urls {
      return Ok(profile);
    }
    profile.start_urls = start_urls;
    profile.updated_at = Some(crate::proxy_manager::edited_after(
      profile.updated_at.unwrap_or(0),
    ));
    self.save_profile(&profile)?;
    crate::sync::queue_profile_sync_if_eligible(&profile);
    report_team_edit(&profile, "profile.update", &["start_urls"]);
    if let Err(e) = events::emit_empty("profiles-changed") {
      log::warn!("Event emit failed event=profiles-changed err=\"{e}\"");
    }
    Ok(profile)
  }

  /// Change many profiles at once. Every value is checked and every profile
  /// found before any of them changes, and a running profile refuses the
  /// whole batch: its browser would keep the old settings and the next save
  /// from the running session could undo the edit. Returns how many changed.
  pub fn apply_patch(
    &self,
    profile_ids: &[String],
    patch: super::patch::ProfilePatch,
  ) -> Result<usize, Box<dyn std::error::Error>> {
    let patch = patch.validated()?;
    let mut profiles = Vec::with_capacity(profile_ids.len());
    for profile_id in profile_ids {
      let profile = self.find_profile(profile_id)?;
      if crate::profile::trash::is_running_locally(&profile) {
        return Err(crate::backend_error("PROFILE_RUNNING").into());
      }
      profiles.push(profile);
    }

    let mut changed = 0;
    let mut any_synced = false;
    let mut tags_changed = false;
    for mut profile in profiles {
      if !patch.apply_to(&mut profile) {
        continue;
      }
      profile.updated_at = Some(crate::proxy_manager::edited_after(
        profile.updated_at.unwrap_or(0),
      ));
      match self.write_profile(&profile) {
        Ok(tags) => tags_changed |= tags,
        Err(e) => {
          if tags_changed {
            self.rebuild_tags();
          }
          return Err(e);
        }
      }
      crate::sync::queue_profile_sync_if_eligible(&profile);
      report_team_edit(&profile, "profile.bulk_update", &[]);
      any_synced |= profile.is_sync_enabled();
      changed += 1;
    }

    if tags_changed {
      self.rebuild_tags();
    }
    if any_synced {
      Self::sync_patched_groups(&patch);
    }
    if let Err(e) = events::emit_empty("profiles-changed") {
      log::warn!("Event emit failed event=profiles-changed err=\"{e}\"");
    }
    log::info!(
      "Profiles edited in bulk selected={} changed={changed}",
      profile_ids.len()
    );
    Ok(changed)
  }

  /// A synced profile needs the groups a patch points it at in the cloud too.
  fn sync_patched_groups(patch: &super::patch::ProfilePatch) {
    let (group_id, extension_group_id) = patch.group_ids();
    if let Some(group_id) = group_id.map(str::to_string) {
      tauri::async_runtime::spawn(async move {
        let _ = crate::sync::enable_group_sync_if_needed(&group_id).await;
        crate::sync::queue_sync(crate::sync::EntityKind::Group, &group_id);
      });
    }
    if let Some(group_id) = extension_group_id.map(str::to_string) {
      tauri::async_runtime::spawn(async move {
        let _ = crate::sync::enable_extension_group_sync_if_needed(&group_id).await;
        crate::sync::queue_sync(crate::sync::EntityKind::ExtensionGroup, &group_id);
      });
    }
  }

  /// Set what profile creation takes no value for on a profile just made
  /// from a template.
  pub fn finish_new_profile(
    &self,
    mut profile: BrowserProfile,
    patch: &super::patch::ProfilePatch,
  ) -> Result<BrowserProfile, Box<dyn std::error::Error>> {
    if !patch.apply_to(&mut profile) {
      return Ok(profile);
    }
    profile.updated_at = Some(crate::proxy_manager::edited_after(
      profile.updated_at.unwrap_or(0),
    ));
    self.save_profile(&profile)?;
    crate::sync::queue_profile_sync_if_eligible(&profile);
    report_team_edit(&profile, "profile.create", &[]);
    if profile.is_sync_enabled() {
      Self::sync_patched_groups(patch);
    }
    if let Err(e) = events::emit_empty("profiles-changed") {
      log::warn!("Event emit failed event=profiles-changed err=\"{e}\"");
    }
    Ok(profile)
  }

  /// Give the listed profiles one status, or none. A running profile can
  /// take a status: it is a label, not a launch setting.
  pub fn set_profiles_status(
    &self,
    profile_ids: &[String],
    status_id: Option<String>,
  ) -> Result<(), Box<dyn std::error::Error>> {
    let mut changed = Vec::new();
    for profile_id in profile_ids {
      let profile = self.find_profile(profile_id)?;
      if profile.status_id != status_id {
        changed.push(profile);
      }
    }
    for mut profile in changed {
      profile.status_id = status_id.clone();
      profile.updated_at = Some(crate::proxy_manager::edited_after(
        profile.updated_at.unwrap_or(0),
      ));
      self.save_profile(&profile)?;
      crate::sync::queue_profile_sync_if_eligible(&profile);
      report_team_edit(&profile, "profile.update", &["status"]);
    }
    if let Err(e) = events::emit_empty("profiles-changed") {
      log::warn!("Event emit failed event=profiles-changed err=\"{e}\"");
    }
    Ok(())
  }

  /// Take a deleted status off every profile that pointed at it.
  pub fn clear_status_references(&self, status_id: &str) -> Result<(), Box<dyn std::error::Error>> {
    let ids: Vec<String> = self
      .list_profiles()?
      .into_iter()
      .filter(|p| p.status_id.as_deref() == Some(status_id))
      .map(|p| p.id.to_string())
      .collect();
    if ids.is_empty() {
      return Ok(());
    }
    self.set_profiles_status(&ids, None)
  }

  /// Trash several profiles at once. Every profile is checked before any of
  /// them moves, so one running browser blocks the whole batch instead of
  /// leaving it half done.
  pub fn delete_multiple_profiles(
    &self,
    app_handle: &tauri::AppHandle,
    profile_ids: Vec<String>,
  ) -> Result<(), Box<dyn std::error::Error>> {
    for profile_id in &profile_ids {
      let profile = self.find_profile(profile_id)?;
      if crate::profile::trash::is_running_locally(&profile) {
        return Err(crate::backend_error("PROFILE_RUNNING").into());
      }
    }

    for profile_id in &profile_ids {
      self.remove_profile(app_handle, profile_id, false, false)?;
    }

    self.after_profiles_removed(true);
    Ok(())
  }

  fn generate_clone_name(&self, original_name: &str) -> Result<String, Box<dyn std::error::Error>> {
    let profiles = self.list_profiles()?;
    let existing_names: std::collections::HashSet<String> =
      profiles.iter().map(|p| p.name.clone()).collect();

    let candidate = format!("{original_name} (Copy)");
    if !existing_names.contains(&candidate) {
      return Ok(candidate);
    }

    for i in 2.. {
      let candidate = format!("{original_name} (Copy {i})");
      if !existing_names.contains(&candidate) {
        return Ok(candidate);
      }
    }

    unreachable!()
  }

  /// A copy of a profile: its settings and files, and a new device. The
  /// device is generated here, as a new profile's is, so the copy counts as
  /// a new profile when it is made, and a refusal comes before anything is
  /// copied. A source that draws a new device at each launch gets none here.
  pub async fn clone_profile(
    &self,
    app_handle: &tauri::AppHandle,
    profile_id: &str,
    custom_name: Option<String>,
  ) -> Result<BrowserProfile, String> {
    let profile_uuid =
      uuid::Uuid::parse_str(profile_id).map_err(|_| crate::backend_error("INVALID_PROFILE_ID"))?;
    let source = self
      .lookup_profile(&profile_uuid)
      .map_err(|e| crate::backend_error_with_detail("INTERNAL_ERROR", e))?
      .ok_or_else(|| crate::backend_error("PROFILE_NOT_FOUND"))?;
    if source.process_id.is_some() {
      return Err(crate::backend_error("PROFILE_RUNNING"));
    }

    let new_id = uuid::Uuid::new_v4();
    // A clone must not be linkable to its source, so the device goes. The
    // copied folder still holds the source's cookies, site data and TLS
    // state, which the user must clear for full isolation.
    let mut wayfern_config = source.wayfern_config.clone();
    if let Some(config) = wayfern_config.as_mut() {
      config.fingerprint = None;
      config.identity_id = None;
      config.identity_baseline = None;
      keep_source_claim(config, source.native_os());
    }
    let draws_at_launch = wayfern_config
      .as_ref()
      .is_some_and(|config| config.randomize_fingerprint_on_launch == Some(true));
    if source.browser == "wayfern" && !draws_at_launch {
      let config = wayfern_config.get_or_insert_with(WayfernConfig::default);
      let copy = BrowserProfile {
        id: new_id,
        host_os: Some(get_host_os()),
        wayfern_config: None,
        ..source.clone()
      };
      self.generate_device(app_handle, &copy, config).await?;
    }

    edit_off_main_thread(move || {
      ProfileManager::instance()
        .save_clone(source, new_id, custom_name, wayfern_config)
        .map_err(|e| crate::backend_error_with_detail("INTERNAL_ERROR", e))
    })
    .await
  }

  /// A new device for `profile`, generated through its own route, written to
  /// `config` as an identity id and a location. A location the user named
  /// stays.
  async fn generate_device(
    &self,
    app_handle: &tauri::AppHandle,
    profile: &BrowserProfile,
    config: &mut WayfernConfig,
  ) -> Result<(), String> {
    let proxy = profile
      .proxy_id
      .as_deref()
      .and_then(|id| PROXY_MANAGER.get_proxy_settings_by_id(id));
    if let Some(id) = profile.proxy_id.as_deref() {
      if PROXY_MANAGER.is_cloud_or_derived(id) || id == crate::proxy_manager::CLOUD_PROXY_ID {
        CLOUD_AUTH.sync_cloud_proxy().await;
      }
    }
    config.proxy = proxy
      .as_ref()
      .map(crate::proxy_manager::ProxyManager::build_proxy_url);
    let generated = self
      .wayfern_manager
      .generate_fingerprint_config(app_handle, profile, config)
      .await;
    config.proxy = None;
    let generated = generated.map_err(|e| {
      crate::wayfern_manager::wayfern_failure(
        &e.to_string(),
        "WAYFERN_FINGERPRINT_GENERATION_FAILED",
        config.os.as_deref(),
      )
    })?;
    config.identity_id = Some(generated.identity_id);
    config.identity_baseline = None;
    config.fingerprint = None;
    let named = config.geo_proxy_signature.as_deref()
      == Some(crate::wayfern_manager::NAMED_LOCATION_SIGNATURE);
    match (named, config.location.take()) {
      (true, Some(location)) => {
        config.location = crate::wayfern_manager::WayfernManager::merged_location(
          generated.location.as_deref(),
          &location,
        );
      }
      _ => {
        config.location = generated.location;
        config.geo_proxy_signature = generated.geolocation_applied.then(|| {
          crate::wayfern_manager::WayfernManager::geo_signature(
            proxy.as_ref(),
            profile.vpn_id.as_deref(),
            config.geoip.as_ref(),
          )
        });
      }
    }
    Ok(())
  }

  /// Copy `source`'s folder to `new_id` and store the copy.
  fn save_clone(
    &self,
    source: BrowserProfile,
    new_id: uuid::Uuid,
    custom_name: Option<String>,
    wayfern_config: Option<WayfernConfig>,
  ) -> Result<BrowserProfile, Box<dyn std::error::Error>> {
    let clone_name = match custom_name {
      Some(name) if !name.trim().is_empty() => name.trim().to_string(),
      _ => self.generate_clone_name(&source.name)?,
    };

    let profiles_dir = self.get_profiles_dir();
    let source_dir = profiles_dir.join(source.id.to_string());
    let dest_dir = profiles_dir.join(new_id.to_string());

    if source_dir.exists() {
      if let Err(error) =
        crate::profile_importer::ProfileImporter::copy_directory_recursive(&source_dir, &dest_dir)
      {
        // A half-copied folder would otherwise stay behind with no profile.
        let _ = fs::remove_dir_all(&dest_dir);
        return Err(error);
      }
    } else {
      fs::create_dir_all(&dest_dir)?;
    }

    let new_profile = BrowserProfile {
      id: new_id,
      name: clone_name,
      browser: source.browser,
      version: source.version,
      proxy_id: source.proxy_id,
      vpn_id: source.vpn_id,
      launch_hook: source.launch_hook,
      process_id: None,
      last_launch: None,
      release_type: source.release_type,
      wayfern_config,
      group_id: source.group_id,
      tags: source.tags,
      note: source.note,
      note_icon: source.note_icon,
      note_color: source.note_color,
      // The copy is another account.
      external_id: None,
      window_color: source.window_color,
      sync_mode: SyncMode::Disabled,
      encryption_salt: None,
      last_sync: None,
      host_os: Some(get_host_os()),
      ephemeral: false,
      temporary: false,
      extension_group_id: source.extension_group_id,
      proxy_bypass_rules: source.proxy_bypass_rules,
      created_by_id: None,
      created_by_email: None,
      dns_blocklist: source.dns_blocklist,
      save_downloads: source.save_downloads.clone(),
      dns_server: source.dns_server,
      status_id: source.status_id,
      start_urls: source.start_urls,
      password_protected: false,
      clear_on_close: false,
      created_at: Some(
        std::time::SystemTime::now()
          .duration_since(std::time::UNIX_EPOCH)
          .map(|d| d.as_secs())
          .unwrap_or(0),
      ),
      updated_at: Some(crate::proxy_manager::now_secs()),
    };

    self.save_profile(&new_profile)?;
    crate::profile::origin::record(&new_profile.id, crate::profile::origin::Origin::Cloned);

    if let Err(e) = events::emit_empty("profiles-changed") {
      log::warn!("Event emit failed event=profiles-changed err=\"{e}\"");
    }

    Ok(new_profile)
  }

  pub async fn update_wayfern_config(
    &self,
    app_handle: tauri::AppHandle,
    profile_id: &str,
    mut config: WayfernConfig,
  ) -> Result<(), Box<dyn std::error::Error + Send + Sync>> {
    // Find the profile by ID
    let profile_uuid = uuid::Uuid::parse_str(profile_id).map_err(
      |_| -> Box<dyn std::error::Error + Send + Sync> {
        crate::backend_error("INVALID_PROFILE_ID").into()
      },
    )?;
    let mut profile = self
      .lookup_profile(&profile_uuid)
      .map_err(|e| -> Box<dyn std::error::Error + Send + Sync> {
        crate::backend_error_with_detail("INTERNAL_ERROR", e).into()
      })?
      .ok_or_else(|| -> Box<dyn std::error::Error + Send + Sync> {
        crate::backend_error("PROFILE_NOT_FOUND").into()
      })?;

    // Check if the browser is currently running using the comprehensive status check
    let is_running = self
      .check_browser_status(app_handle.clone(), &profile)
      .await?;

    if is_running {
      return Err(crate::backend_error("PROFILE_RUNNING").into());
    }

    // Only new arguments are checked. Arguments an older version stored, which
    // the launch now leaves out, must not refuse a fingerprint edit.
    let stored_args = profile
      .wayfern_config
      .as_ref()
      .map(|c| c.launch_args.as_slice())
      .unwrap_or_default();
    if config.launch_args != stored_args {
      config.launch_args = crate::wayfern_manager::checked_launch_args(&config.launch_args).await?;
    }

    let config = merge_submitted_wayfern_config(profile.wayfern_config.as_ref(), config);

    let stored = profile.wayfern_config.as_ref();
    let fingerprint_changed = config.fingerprint.is_some()
      && config.fingerprint.as_ref() != stored.and_then(|c| c.fingerprint.as_ref());
    let overrides_changed = config.identity_overrides.is_some()
      && config.identity_overrides.as_ref() != stored.and_then(|c| c.identity_overrides.as_ref());
    if (fingerprint_changed || overrides_changed)
      && !CLOUD_AUTH.can_use_cross_os_fingerprints().await
    {
      return Err(crate::backend_error("FINGERPRINT_REQUIRES_PRO").into());
    }
    // Only a new claim is checked: a profile created on another OS keeps the
    // claim it arrived with, and editing anything else must not refuse it.
    let os_changed = config.os != stored.and_then(|c| c.os.clone());
    if os_changed
      && !CLOUD_AUTH
        .is_fingerprint_os_allowed(config.os.as_deref())
        .await
    {
      return Err(crate::backend_error("FINGERPRINT_REQUIRES_PRO").into());
    }

    // Update the Wayfern configuration
    if profile
      .wayfern_config
      .as_ref()
      .map(serde_json::to_value)
      .transpose()?
      != Some(serde_json::to_value(&config)?)
    {
      profile.updated_at = Some(crate::proxy_manager::edited_after(
        profile.updated_at.unwrap_or(0),
      ));
    }
    profile.wayfern_config = Some(config);

    // Save the updated profile
    self
      .save_profile(&profile)
      .map_err(|e| -> Box<dyn std::error::Error + Send + Sync> {
        crate::backend_error_with_detail("INTERNAL_ERROR", e).into()
      })?;

    crate::sync::queue_profile_sync_if_eligible(&profile);
    report_team_edit(&profile, "profile.update", &["fingerprint"]);

    log::info!("Wayfern config updated profile={profile_id}");

    // Emit profile config update event
    if let Err(e) = events::emit_empty("profiles-changed") {
      log::warn!("Event emit failed event=profiles-changed err=\"{e}\"");
    }

    Ok(())
  }

  pub async fn update_profile_proxy(
    &self,
    _app_handle: tauri::AppHandle,
    profile_id: &str,
    proxy_id: Option<String>,
  ) -> Result<BrowserProfile, Box<dyn std::error::Error + Send + Sync>> {
    let proxy_id = normalize_network_id(proxy_id);
    // Find the profile by ID
    let profile_uuid = uuid::Uuid::parse_str(profile_id).map_err(
      |_| -> Box<dyn std::error::Error + Send + Sync> {
        format!("Invalid profile ID: {profile_id}").into()
      },
    )?;
    let mut profile = self
      .lookup_profile(&profile_uuid)
      .map_err(|e| -> Box<dyn std::error::Error + Send + Sync> {
        format!("Failed to list profiles: {e}").into()
      })?
      .ok_or_else(|| -> Box<dyn std::error::Error + Send + Sync> {
        format!("Profile with ID '{profile_id}' not found").into()
      })?;

    // Remember old proxy_id for cleanup (not used yet, but may be needed for cleanup)
    let _old_proxy_id = profile.proxy_id.clone();

    // Update proxy settings and clear VPN (mutual exclusion)
    profile.proxy_id = proxy_id.clone();
    profile.vpn_id = None;
    profile.updated_at = Some(crate::proxy_manager::edited_after(
      profile.updated_at.unwrap_or(0),
    ));

    // Save the updated profile
    self
      .save_profile(&profile)
      .map_err(|e| -> Box<dyn std::error::Error + Send + Sync> {
        format!("Failed to save profile: {e}").into()
      })?;

    crate::sync::queue_profile_sync_if_eligible(&profile);
    report_team_edit(&profile, "profile.update", &["proxy"]);

    // The cookie bot refuses a run on a profile with no exit node, using the
    // copy of that fact the desktop last declared. Detaching a proxy has to
    // move that copy, or tonight's run egresses from the remote host's own
    // address instead of the user's exit.
    crate::cookie_bot::report_profile_state(&profile);

    // Auto-enable sync for new proxy if profile has sync enabled
    if profile.is_sync_enabled() {
      if let Some(ref new_proxy_id) = proxy_id {
        let _ = crate::sync::enable_proxy_sync_if_needed(new_proxy_id).await;
        crate::sync::queue_sync(crate::sync::EntityKind::Proxy, new_proxy_id);
      }
    }

    // Emit profile update event so frontend UIs can refresh immediately (e.g. proxy manager)
    if let Err(e) = events::emit("profile-updated", &profile) {
      log::warn!("Event emit failed event=profile-updated err=\"{e}\"");
    }

    // Emit general profiles changed event for profile list updates
    if let Err(e) = events::emit_empty("profiles-changed") {
      log::warn!("Event emit failed event=profiles-changed err=\"{e}\"");
    }

    Ok(profile)
  }

  pub async fn update_profile_vpn(
    &self,
    _app_handle: tauri::AppHandle,
    profile_id: &str,
    vpn_id: Option<String>,
  ) -> Result<BrowserProfile, Box<dyn std::error::Error + Send + Sync>> {
    let vpn_id = normalize_network_id(vpn_id);
    let profile_uuid = uuid::Uuid::parse_str(profile_id).map_err(
      |_| -> Box<dyn std::error::Error + Send + Sync> {
        format!("Invalid profile ID: {profile_id}").into()
      },
    )?;
    let mut profile = self
      .lookup_profile(&profile_uuid)
      .map_err(|e| -> Box<dyn std::error::Error + Send + Sync> {
        format!("Failed to list profiles: {e}").into()
      })?
      .ok_or_else(|| -> Box<dyn std::error::Error + Send + Sync> {
        format!("Profile with ID '{profile_id}' not found").into()
      })?;

    // Update VPN and clear proxy (mutual exclusion)
    profile.vpn_id = vpn_id.clone();
    profile.proxy_id = None;
    profile.updated_at = Some(crate::proxy_manager::edited_after(
      profile.updated_at.unwrap_or(0),
    ));

    self
      .save_profile(&profile)
      .map_err(|e| -> Box<dyn std::error::Error + Send + Sync> {
        format!("Failed to save profile: {e}").into()
      })?;

    crate::sync::queue_profile_sync_if_eligible(&profile);
    report_team_edit(&profile, "profile.update", &["vpn"]);

    // Same reason as the proxy path: a VPN is the profile's exit node too, and
    // the server only knows what this machine last told it.
    crate::cookie_bot::report_profile_state(&profile);

    // Auto-enable sync for the new VPN if profile has sync enabled.
    if profile.is_sync_enabled() {
      if let Some(ref new_vpn_id) = vpn_id {
        let _ = crate::sync::enable_vpn_sync_if_needed(new_vpn_id).await;
        crate::sync::queue_sync(crate::sync::EntityKind::Vpn, new_vpn_id);
      }
    }

    if let Err(e) = events::emit("profile-updated", &profile) {
      log::warn!("Event emit failed event=profile-updated err=\"{e}\"");
    }

    if let Err(e) = events::emit_empty("profiles-changed") {
      log::warn!("Event emit failed event=profiles-changed err=\"{e}\"");
    }

    Ok(profile)
  }

  pub fn update_profile_extension_group(
    &self,
    profile_id: &str,
    extension_group_id: Option<String>,
  ) -> Result<BrowserProfile, Box<dyn std::error::Error>> {
    let mut profile = self.find_profile(profile_id)?;

    profile.extension_group_id = extension_group_id.clone();
    profile.updated_at = Some(crate::proxy_manager::edited_after(
      profile.updated_at.unwrap_or(0),
    ));
    self.save_profile(&profile)?;

    crate::sync::queue_profile_sync_if_eligible(&profile);
    report_team_edit(&profile, "profile.update", &["extension_group"]);

    // Auto-enable sync for the new extension group if profile has sync
    // enabled. The helper is sync internally; we fire-and-forget through
    // the async runtime so any I/O doesn't block this caller.
    if profile.is_sync_enabled() {
      if let Some(new_group_id) = extension_group_id {
        tauri::async_runtime::spawn(async move {
          let _ = crate::sync::enable_extension_group_sync_if_needed(&new_group_id).await;
          crate::sync::queue_sync(crate::sync::EntityKind::ExtensionGroup, &new_group_id);
        });
      }
    }

    if let Err(e) = events::emit("profile-updated", &profile) {
      log::warn!("Event emit failed event=profile-updated err=\"{e}\"");
    }
    if let Err(e) = events::emit_empty("profiles-changed") {
      log::warn!("Event emit failed event=profiles-changed err=\"{e}\"");
    }

    Ok(profile)
  }

  pub async fn check_browser_status(
    &self,
    app_handle: tauri::AppHandle,
    profile: &BrowserProfile,
  ) -> Result<bool, Box<dyn std::error::Error + Send + Sync>> {
    // Handle Wayfern profiles using WayfernManager-based status checking
    if profile.browser == "wayfern" {
      return self.check_wayfern_status(&app_handle, profile).await;
    }

    // For non-wayfern browsers, use the existing PID-based logic
    let inner_profile = profile.clone();
    // Only command lines are read below.
    let system = crate::proxy_storage::process_table(
      RefreshKind::nothing().with_processes(
        ProcessRefreshKind::nothing()
          .with_cmd(UpdateKind::OnlyIfNotSet)
          .without_tasks(),
      ),
    );
    let mut is_running = false;
    let mut found_pid: Option<u32> = None;

    // First check if the stored PID is still valid
    if let Some(pid) = profile.process_id {
      if let Some(process) = system.process(Pid::from(pid as usize)) {
        let cmd = process.cmd();
        // Verify this process is actually our browser with the correct profile
        let profiles_dir = self.get_profiles_dir();
        let profile_data_path = profile.get_profile_data_path(&profiles_dir);
        let profile_data_path_str = profile_data_path.to_string_lossy();
        let profile_path_match = cmd.iter().any(|s| {
          let arg = s.to_str().unwrap_or("");
          // Match the Chromium --user-data-dir flag or an exact profile path argument
          arg.contains(&format!("--user-data-dir={profile_data_path_str}"))
            || arg == profile_data_path_str
        });

        if profile_path_match {
          is_running = true;
          found_pid = Some(pid);
        }
      }
    }

    // If we didn't find the browser with the stored PID, search all processes
    if !is_running {
      for (pid, process) in system.processes() {
        let cmd = process.cmd();
        if cmd.len() >= 2 {
          // Check if this is the right browser executable first
          let exe_name = process.name().to_string_lossy().to_lowercase();
          let is_correct_browser = match profile.browser.as_str() {
            "wayfern" => {
              exe_name.contains("wayfern")
                || exe_name.contains("chromium")
                || exe_name.contains("chrome")
            }
            _ => false,
          };

          if !is_correct_browser {
            continue;
          }

          // Check for profile path match
          let profiles_dir = self.get_profiles_dir();
          let profile_data_path = profile.get_profile_data_path(&profiles_dir);
          let profile_data_path_str = profile_data_path.to_string_lossy();
          let profile_path_match = cmd.iter().any(|s| {
            let arg = s.to_str().unwrap_or("");
            // Match the Chromium --user-data-dir flag or an exact profile path argument
            arg.contains(&format!("--user-data-dir={profile_data_path_str}"))
              || arg == profile_data_path_str
          });

          if profile_path_match {
            // Found a matching process
            found_pid = Some(pid.as_u32());
            is_running = true;
            break;
          }
        }
      }
    }

    // Only persist status changes if the profile metadata still exists on disk
    let profiles_dir = self.get_profiles_dir();
    let stored_dir = profiles_dir.join(profile.id.to_string());
    let metadata_file = stored_dir.join("metadata.json");
    let metadata_exists = metadata_file.exists();

    if metadata_exists {
      // Load the latest profile from disk to avoid overwriting fields like proxy_id
      let latest_profile: BrowserProfile = match load_metadata(&metadata_file) {
        Some(p) => p,
        None => inner_profile.clone(),
      };

      let mut merged = latest_profile.clone();
      let mut detected_stop = false;

      if let Some(pid) = found_pid {
        if merged.process_id != Some(pid) {
          let old_pid = merged.process_id;
          merged.process_id = Some(pid);
          log::info!(
            "Browser pid recorded profile={} pid={pid} old_pid={}",
            merged.id,
            old_pid.map_or_else(|| "-".to_string(), |p| p.to_string())
          );
          if let Err(e) = self.save_profile(&merged) {
            log::warn!("Profile pid save failed profile={} err=\"{e}\"", merged.id);
          }
          // Re-point the worker at the browser's NEW identity. update_proxy_pid
          // persists it, so a browser that re-execs mid-session doesn't leave
          // the detached worker watching a process that no longer exists.
          if let Some(prev) = old_pid {
            let _ = crate::proxy_manager::PROXY_MANAGER.update_proxy_pid(prev, pid);
          } else {
            // First sighting this session (e.g. the GUI restarted while the
            // browser kept running): nothing to re-key, but the worker still
            // needs a live owner recorded or nothing will ever reap it.
            crate::proxy_manager::PROXY_MANAGER
              .set_browser_pid_for_profile(&merged.id.to_string(), pid);
            crate::profile::activity::resumed(&merged.id.to_string());
          }
        }
      } else if let Some(old_pid) = merged.process_id {
        // Clear the PID if no process found
        merged.process_id = None;
        log::info!("Browser exit detected profile={} pid={old_pid}", merged.id);
        crate::profile::activity::stopped(&merged.id.to_string());
        if let Err(e) = self.save_profile(&merged) {
          log::warn!("Profile pid clear failed profile={} err=\"{e}\"", merged.id);
        }
        detected_stop = true;
      }

      if detected_stop {
        if let Some(updated) = crate::auto_updater::AutoUpdater::instance()
          .update_profile_to_latest_installed(&app_handle, &merged)
        {
          merged = updated;
        }
      }

      // Emit profile update event to frontend
      if let Err(e) = events::emit("profile-updated", &merged) {
        log::warn!("Event emit failed event=profile-updated err=\"{e}\"");
      }
    }

    Ok(is_running)
  }

  // Check Wayfern status using WayfernManager
  async fn check_wayfern_status(
    &self,
    app_handle: &tauri::AppHandle,
    profile: &BrowserProfile,
  ) -> Result<bool, Box<dyn std::error::Error + Send + Sync>> {
    let manager = self.wayfern_manager;
    let profiles_dir = self.get_profiles_dir();
    let profile_data_path =
      crate::ephemeral_dirs::get_effective_profile_path(profile, &profiles_dir);
    let profile_path_str = profile_data_path.to_string_lossy();

    // Check if there's a running Wayfern instance for this profile
    match manager.find_wayfern_by_profile(&profile_path_str).await {
      Some(wayfern_process) => {
        // Found a running instance, update profile with process info if changed
        let profiles_dir = self.get_profiles_dir();
        let stored_dir = profiles_dir.join(profile.id.to_string());
        let metadata_file = stored_dir.join("metadata.json");
        let metadata_exists = metadata_file.exists();

        if metadata_exists {
          // Load latest to avoid overwriting other fields
          let mut latest: BrowserProfile = match load_metadata(&metadata_file) {
            Some(p) => p,
            None => profile.clone(),
          };

          if latest.process_id != wayfern_process.processId {
            let old_pid = latest.process_id;
            latest.process_id = wayfern_process.processId;
            if let Err(e) = self.save_profile(&latest) {
              log::warn!("Profile pid save failed profile={} err=\"{e}\"", latest.id);
            }
            // Same contract as the Camoufox path: the worker reaps itself off
            // the identity on disk, so a PID change must reach disk too.
            match (old_pid, wayfern_process.processId) {
              (Some(prev), Some(new)) => {
                let _ = crate::proxy_manager::PROXY_MANAGER.update_proxy_pid(prev, new);
              }
              (None, Some(new)) => {
                crate::proxy_manager::PROXY_MANAGER
                  .set_browser_pid_for_profile(&latest.id.to_string(), new);
              }
              _ => {}
            }

            // Emit profile update event to frontend
            if let Err(e) = events::emit("profile-updated", &latest) {
              log::warn!("Event emit failed event=profile-updated err=\"{e}\"");
            }

            log::info!(
              "Browser pid recorded profile={} pid={} old_pid={}",
              latest.id,
              wayfern_process
                .processId
                .map_or_else(|| "-".to_string(), |p| p.to_string()),
              old_pid.map_or_else(|| "-".to_string(), |p| p.to_string())
            );
          }
        }
        Ok(true)
      }
      None => {
        // No running instance found, clear process ID if set
        if profile.ephemeral {
          let id = profile.id.to_string();
          crate::ephemeral_dirs::remove_ephemeral_dir(&id);
          // Destination history is kept outside the profile dir, so erasing
          // the profile alone still left the session's domains on disk.
          crate::traffic_stats::delete_traffic_stats(&id);
        }

        let profiles_dir = self.get_profiles_dir();
        let stored_dir = profiles_dir.join(profile.id.to_string());
        let metadata_file = stored_dir.join("metadata.json");
        let metadata_exists = metadata_file.exists();

        if metadata_exists {
          let mut latest: BrowserProfile = match load_metadata(&metadata_file) {
            Some(p) => p,
            None => profile.clone(),
          };

          if let Some(old_pid) = latest.process_id {
            latest.process_id = None;
            log::info!("Browser exit detected profile={} pid={old_pid}", latest.id);
            if let Err(e) = self.save_profile(&latest) {
              log::warn!("Profile pid clear failed profile={} err=\"{e}\"", latest.id);
            }

            if let Some(updated) = crate::auto_updater::AutoUpdater::instance()
              .update_profile_to_latest_installed(app_handle, &latest)
            {
              latest = updated;
            }

            if let Err(e) = events::emit("profile-updated", &latest) {
              log::warn!("Event emit failed event=profile-updated err=\"{e}\"");
            }
          }
        }
        Ok(false)
      }
    }
  }
}

#[cfg(test)]
mod tests {
  use super::*;

  use tempfile::TempDir;

  const VIEW: &str = r#"{"platform":"Win32","hardwareConcurrency":8,"timezone":"Europe/Berlin"}"#;
  const EDITED_VIEW: &str =
    r#"{"platform":"Win32","hardwareConcurrency":16,"timezone":"Europe/Berlin"}"#;

  fn stored_view() -> WayfernConfig {
    WayfernConfig {
      identity_id: Some("id-1".to_string()),
      fingerprint: Some(VIEW.to_string()),
      identity_baseline: Some(VIEW.to_string()),
      ..Default::default()
    }
  }

  #[test]
  fn a_submitted_config_keeps_a_stored_identity_view() {
    let stored = stored_view();
    let submitted = WayfernConfig {
      fingerprint: Some(VIEW.to_string()),
      identity_overrides: Some(r#"{"doNotTrack":"1"}"#.to_string()),
      ..Default::default()
    };
    let merged = merge_submitted_wayfern_config(Some(&stored), submitted);
    assert_eq!(merged.identity_id.as_deref(), Some("id-1"));
    assert_eq!(merged.fingerprint.as_deref(), Some(VIEW));
    assert_eq!(merged.identity_baseline.as_deref(), Some(VIEW));
    assert_eq!(
      merged.identity_overrides.as_deref(),
      Some(r#"{"doNotTrack":"1"}"#)
    );

    let edited = WayfernConfig {
      fingerprint: Some(EDITED_VIEW.to_string()),
      ..Default::default()
    };
    let merged = merge_submitted_wayfern_config(Some(&stored), edited);
    assert_eq!(merged.fingerprint.as_deref(), Some(EDITED_VIEW));
    assert_eq!(merged.identity_baseline.as_deref(), Some(VIEW));
    assert!(merged.identity_overrides.is_none());
  }

  #[test]
  fn a_submitted_fingerprint_for_a_plain_identity_becomes_overrides() {
    let stored = WayfernConfig {
      identity_id: Some("id-1".to_string()),
      location: Some(r#"{"timezone":"Europe/Berlin"}"#.to_string()),
      ..Default::default()
    };
    let submitted = WayfernConfig {
      fingerprint: Some(EDITED_VIEW.to_string()),
      ..Default::default()
    };
    let merged = merge_submitted_wayfern_config(Some(&stored), submitted);
    assert_eq!(merged.identity_id.as_deref(), Some("id-1"));
    assert!(merged.fingerprint.is_none());
    assert!(merged.identity_baseline.is_none());
    let overrides =
      crate::wayfern_manager::WayfernManager::stored_object(merged.identity_overrides.as_deref());
    assert_eq!(
      overrides.get("hardwareConcurrency"),
      Some(&serde_json::json!(16))
    );
    assert!(overrides.get("timezone").is_none());
    assert_eq!(
      crate::wayfern_manager::WayfernManager::stored_object(merged.location.as_deref())["timezone"],
      "Europe/Berlin"
    );
  }

  /// What `update_profile_fingerprint` sends: the stored config, with a
  /// fingerprint that names a new language and timezone.
  #[test]
  fn a_location_named_in_an_update_replaces_the_stored_one() {
    let stored = WayfernConfig {
      identity_id: Some("id-1".to_string()),
      location: Some(
        r#"{"timezone":"Europe/Tirane","language":"sq-AL","languages":["sq-AL","sq"]}"#.to_string(),
      ),
      ..Default::default()
    };
    let submitted = WayfernConfig {
      fingerprint: Some(
        r#"{"language":"en-US","languages":["en-US","en"],"timezone":"America/Chicago"}"#
          .to_string(),
      ),
      ..stored.clone()
    };
    let merged = merge_submitted_wayfern_config(Some(&stored), submitted);
    let location =
      crate::wayfern_manager::WayfernManager::stored_object(merged.location.as_deref());
    assert_eq!(location["language"], "en-US");
    assert_eq!(location["timezone"], "America/Chicago");
    assert_eq!(location["languages"], serde_json::json!(["en-US", "en"]));
    assert_eq!(
      merged.geo_proxy_signature.as_deref(),
      Some(crate::wayfern_manager::NAMED_LOCATION_SIGNATURE),
      "a launch never replaces a location someone named"
    );
    assert!(merged.identity_overrides.is_none());
  }

  #[test]
  fn a_submitted_payload_without_a_stored_identity_stays_a_payload() {
    let stored = WayfernConfig {
      fingerprint: Some(VIEW.to_string()),
      ..Default::default()
    };
    let submitted = WayfernConfig {
      fingerprint: Some(EDITED_VIEW.to_string()),
      identity_baseline: Some(VIEW.to_string()),
      ..Default::default()
    };
    let merged = merge_submitted_wayfern_config(Some(&stored), submitted);
    assert!(merged.identity_id.is_none());
    assert_eq!(merged.fingerprint.as_deref(), Some(EDITED_VIEW));
    assert!(merged.identity_baseline.is_none());
  }

  #[test]
  fn a_file_an_older_version_wrote_holds_the_profile_it_reads_as() {
    // No `temporary` and none of the newer Wayfern fields, as v0.30 wrote it.
    let legacy = r#"{
      "id": "7b0f7c9e-3f55-4c1b-9d7e-0f2f1f0c5a11",
      "name": "Old",
      "browser": "wayfern",
      "version": "152.0.7977.64",
      "wayfern_config": { "fingerprint": "{}", "os": "macos", "identity_id": null }
    }"#;
    let expected: BrowserProfile = serde_json::from_str(legacy).unwrap();
    assert!(holds_profile(legacy, &expected).unwrap());

    let mut changed = expected.clone();
    changed.wayfern_config.as_mut().unwrap().identity_id = Some("id-1".to_string());
    assert!(!holds_profile(legacy, &changed).unwrap());
  }

  #[test]
  fn a_hand_edited_file_still_loads_or_names_its_bad_field() {
    let edited = r#"{
      "id": "7b0f7c9e-3f55-4c1b-9d7e-0f2f1f0c5a11",
      "name": "Edited",
      "browser": "wayfern",
      "version": "158.0.8127.37",
      "wayfern_config": {
        "identity_id": "id-1",
        "identity_overrides": { "brand": "Google Chrome" }
      }
    }"#;
    let profile: BrowserProfile = serde_json::from_str(edited).unwrap();
    assert_eq!(
      profile
        .wayfern_config
        .unwrap()
        .identity_overrides
        .as_deref(),
      Some(r#"{"brand":"Google Chrome"}"#)
    );

    let broken = edited.replace(r#""identity_id": "id-1""#, r#""identity_id": 7"#);
    assert!(serde_json::from_str::<BrowserProfile>(&broken).is_err());
    assert_eq!(invalid_field(&broken), "wayfern_config.identity_id");
  }

  fn create_test_profile_manager() -> (&'static ProfileManager, TempDir) {
    let temp_dir = TempDir::new().unwrap();

    // Mock the base directories by setting environment variables
    unsafe {
      std::env::set_var("HOME", temp_dir.path());
    }

    let profile_manager = ProfileManager::instance();
    (profile_manager, temp_dir)
  }

  #[test]
  fn a_clone_keeps_the_os_its_source_claimed() {
    let host = get_host_os();
    let other = if host == "windows" {
      "macos"
    } else {
      "windows"
    };

    let mut from_elsewhere = WayfernConfig::default();
    keep_source_claim(&mut from_elsewhere, other.to_string());
    assert_eq!(from_elsewhere.os.as_deref(), Some(other));

    let mut from_here = WayfernConfig::default();
    keep_source_claim(&mut from_here, host.clone());
    assert_eq!(
      from_here.os, None,
      "a clone made where its source was made is unchanged"
    );

    let mut explicit = WayfernConfig {
      os: Some("android".to_string()),
      ..WayfernConfig::default()
    };
    keep_source_claim(&mut explicit, other.to_string());
    assert_eq!(explicit.os.as_deref(), Some("android"));
  }

  fn temporary_profile(name: &str, process_id: Option<u32>) -> BrowserProfile {
    BrowserProfile {
      id: uuid::Uuid::new_v4(),
      name: name.to_string(),
      browser: "wayfern".to_string(),
      temporary: true,
      ephemeral: true,
      process_id,
      ..BrowserProfile::default()
    }
  }

  #[test]
  fn a_startup_sweep_takes_the_temporary_profiles_nothing_is_running() {
    let ordinary = BrowserProfile {
      id: uuid::Uuid::new_v4(),
      name: "Kept".to_string(),
      ..BrowserProfile::default()
    };
    let crashed = temporary_profile("Crashed", Some(4242));
    let never_started = temporary_profile("Never started", None);
    let live = temporary_profile("Live", Some(4243));
    let profiles = vec![
      ordinary.clone(),
      crashed.clone(),
      never_started.clone(),
      live.clone(),
    ];

    let swept = ProfileManager::temporary_profiles_to_sweep(&profiles, |pid| pid == 4243);
    assert_eq!(
      swept,
      vec![crashed.id.to_string(), never_started.id.to_string()],
      "a live browser keeps its profile; an ordinary profile is never swept"
    );

    // Nothing running at all: every temporary profile goes, and only those.
    let swept = ProfileManager::temporary_profiles_to_sweep(&profiles, |_| false);
    assert_eq!(swept.len(), 3);
    assert!(!swept.contains(&ordinary.id.to_string()));
  }

  fn listed_names(manager: &ProfileManager) -> Vec<String> {
    let mut names: Vec<String> = manager
      .list_profiles()
      .unwrap()
      .into_iter()
      .map(|p| p.name)
      .collect();
    names.sort();
    names
  }

  #[test]
  fn the_profile_list_follows_the_files_on_disk() {
    let dir = TempDir::new().unwrap();
    let _guard = crate::app_dirs::set_test_data_dir(dir.path().to_path_buf());
    let manager = ProfileManager::instance();
    assert!(manager.list_profiles().unwrap().is_empty());

    let first = BrowserProfile {
      id: uuid::Uuid::new_v4(),
      name: "First".to_string(),
      host_os: Some(get_host_os()),
      ..BrowserProfile::default()
    };
    manager.save_profile(&first).unwrap();
    assert_eq!(listed_names(manager), ["First"]);

    // Other code edits the file in place, keeping its length.
    let metadata = manager
      .get_profiles_dir()
      .join(first.id.to_string())
      .join("metadata.json");
    std::thread::sleep(std::time::Duration::from_millis(50));
    let edited = fs::read_to_string(&metadata)
      .unwrap()
      .replace("\"First\"", "\"Fir5t\"");
    fs::write(&metadata, edited).unwrap();
    assert_eq!(listed_names(manager), ["Fir5t"]);
    assert_eq!(
      manager.find_profile(&first.id.to_string()).unwrap().name,
      "Fir5t"
    );

    // A profile another writer adds is listed.
    let second = BrowserProfile {
      id: uuid::Uuid::new_v4(),
      name: "Second".to_string(),
      host_os: Some(get_host_os()),
      ..BrowserProfile::default()
    };
    let second_dir = manager.get_profiles_dir().join(second.id.to_string());
    fs::create_dir_all(&second_dir).unwrap();
    fs::write(
      second_dir.join("metadata.json"),
      serde_json::to_string_pretty(&second).unwrap(),
    )
    .unwrap();
    assert_eq!(listed_names(manager), ["Fir5t", "Second"]);

    // A deleted one is gone, from the list and from the cache.
    fs::remove_dir_all(metadata.parent().unwrap()).unwrap();
    assert_eq!(listed_names(manager), ["Second"]);
    assert!(manager.find_profile(&first.id.to_string()).is_err());
    assert!(!METADATA_CACHE.lock().unwrap().contains_key(&metadata));
  }

  #[test]
  fn tag_suggestions_follow_saves_that_change_tags() {
    let dir = TempDir::new().unwrap();
    let _guard = crate::app_dirs::set_test_data_dir(dir.path().to_path_buf());
    let manager = ProfileManager::instance();
    let tags = || {
      crate::tag_manager::TAG_MANAGER
        .lock()
        .unwrap()
        .get_all_tags()
        .unwrap()
    };

    let mut profile = BrowserProfile {
      id: uuid::Uuid::new_v4(),
      name: "Tagged".to_string(),
      host_os: Some(get_host_os()),
      tags: vec!["work".to_string()],
      ..BrowserProfile::default()
    };
    manager.save_profile(&profile).unwrap();
    assert_eq!(tags(), ["work"]);

    profile.tags = vec!["home".to_string()];
    manager.save_profile(&profile).unwrap();
    assert_eq!(tags(), ["home"]);

    profile.note = Some("no tag change".to_string());
    manager.save_profile(&profile).unwrap();
    assert_eq!(tags(), ["home"]);
  }

  #[test]
  fn test_profile_manager_creation() {
    let (_manager, _temp_dir) = create_test_profile_manager();
    // If we get here without panicking, the test passes
  }

  #[test]
  fn test_get_profiles_dir() {
    let (manager, _temp_dir) = create_test_profile_manager();
    let profiles_dir = manager.get_profiles_dir();

    assert!(
      profiles_dir.to_string_lossy().contains("DonutBrowser"),
      "Profiles dir should contain DonutBrowser"
    );
    assert!(
      profiles_dir.to_string_lossy().contains("profiles"),
      "Profiles dir should contain profiles"
    );
  }

  #[test]
  fn test_get_binaries_dir() {
    let (manager, _temp_dir) = create_test_profile_manager();

    let binaries_dir = manager.get_binaries_dir();
    let path_str = binaries_dir.to_string_lossy();

    assert!(
      path_str.contains("DonutBrowser"),
      "Binaries dir should contain DonutBrowser"
    );
    assert!(
      path_str.contains("binaries"),
      "Binaries dir should contain binaries"
    );
  }

  #[test]
  fn empty_network_ids_normalize_to_none() {
    assert_eq!(normalize_network_id(Some(String::new())), None);
    assert_eq!(normalize_network_id(None), None);
    assert_eq!(
      normalize_network_id(Some("proxy-1".to_string())),
      Some("proxy-1".to_string())
    );

    // A client saying "neither" with two empty strings must not trip the
    // mutual-exclusion check in create_profile_with_group.
    assert_eq!(
      (
        normalize_network_id(Some(String::new())),
        normalize_network_id(Some(String::new()))
      ),
      (None, None)
    );
  }

  #[test]
  fn test_normalize_launch_hook_accepts_http_and_https() {
    let http =
      ProfileManager::normalize_launch_hook(Some(" http://localhost:3000/hook ".to_string()))
        .unwrap();
    let https = ProfileManager::normalize_launch_hook(Some(
      "https://example.com/hooks/profile-launch".to_string(),
    ))
    .unwrap();

    assert_eq!(http.as_deref(), Some("http://localhost:3000/hook"));
    assert_eq!(
      https.as_deref(),
      Some("https://example.com/hooks/profile-launch")
    );
  }

  #[test]
  fn test_normalize_launch_hook_clears_empty_values() {
    let result = ProfileManager::normalize_launch_hook(Some("   ".to_string())).unwrap();
    assert!(result.is_none());
  }

  #[test]
  fn test_normalize_launch_hook_rejects_invalid_scheme() {
    let err = ProfileManager::normalize_launch_hook(Some("ftp://example.com/hook".to_string()))
      .unwrap_err();
    assert!(err.to_string().contains("http or https"));
  }

  #[test]
  fn test_validate_launch_hook_accepts_https_url() {
    let result = super::validate_launch_hook(Some("https://example.com/track")).unwrap();
    assert_eq!(result.as_deref(), Some("https://example.com/track"));
  }

  #[test]
  fn test_validate_launch_hook_rejects_garbage_with_code() {
    let err = super::validate_launch_hook(Some("not a url")).unwrap_err();
    let parsed: serde_json::Value = serde_json::from_str(&err).expect("error must be JSON");
    assert_eq!(parsed["code"], "INVALID_LAUNCH_HOOK_URL");
  }

  #[test]
  fn test_validate_launch_hook_rejects_non_http_scheme_with_code() {
    let err = super::validate_launch_hook(Some("ftp://example.com/hook")).unwrap_err();
    let parsed: serde_json::Value = serde_json::from_str(&err).expect("error must be JSON");
    assert_eq!(parsed["code"], "INVALID_LAUNCH_HOOK_URL");
  }

  #[test]
  fn test_validate_launch_hook_empty_clears_hook() {
    let result = super::validate_launch_hook(Some("")).unwrap();
    assert!(result.is_none());

    let result_ws = super::validate_launch_hook(Some("   ")).unwrap();
    assert!(result_ws.is_none());

    let result_none = super::validate_launch_hook(None).unwrap();
    assert!(result_none.is_none());
  }

  #[test]
  fn start_pages_are_tidied_and_limited_to_web_pages() {
    assert_eq!(
      super::checked_start_urls(vec![
        " https://mail.example/inbox ".to_string(),
        "".to_string(),
        "shop.example".to_string(),
      ])
      .unwrap(),
      ["https://mail.example/inbox", "https://shop.example/"]
    );
    for bad in [
      "file:///etc/passwd",
      "javascript:alert(1)",
      "chrome://settings",
      "https://",
      "a b.example",
    ] {
      let err = super::checked_start_urls(vec![bad.to_string()]).unwrap_err();
      assert!(err.contains("START_URL_INVALID"), "{bad}: {err}");
    }
    let many = (0..21).map(|i| format!("https://{i}.example/")).collect();
    assert!(super::checked_start_urls(many)
      .unwrap_err()
      .contains("START_URLS_TOO_MANY"));
  }
}

const MAX_START_URLS: usize = 20;
const MAX_START_URL_CHARS: usize = 2000;

/// The start pages to store: trimmed, blanks dropped, a bare host given
/// `https://`, and only http(s) pages, which is all a launch may open.
pub fn checked_start_urls(urls: Vec<String>) -> Result<Vec<String>, String> {
  let urls: Vec<String> = urls
    .into_iter()
    .map(|url| url.trim().to_string())
    .filter(|url| !url.is_empty())
    .collect();
  if urls.len() > MAX_START_URLS {
    return Err(crate::backend_error("START_URLS_TOO_MANY"));
  }
  urls
    .into_iter()
    .map(|raw| {
      let candidate = if raw.contains("://") {
        raw.clone()
      } else {
        format!("https://{raw}")
      };
      match url::Url::parse(&candidate) {
        Ok(url)
          if matches!(url.scheme(), "http" | "https")
            && url.host_str().is_some()
            && candidate.chars().count() <= MAX_START_URL_CHARS
            && !candidate.chars().any(char::is_whitespace) =>
        {
          Ok(url.to_string())
        }
        _ => Err(
          serde_json::json!({ "code": "START_URL_INVALID", "params": { "url": raw } }).to_string(),
        ),
      }
    })
    .collect()
}

#[allow(clippy::too_many_arguments)]
#[tauri::command]
pub async fn create_browser_profile_with_group(
  app_handle: tauri::AppHandle,
  name: String,
  browser: String,
  version: String,
  release_type: String,
  proxy_id: Option<String>,
  vpn_id: Option<String>,
  wayfern_config: Option<WayfernConfig>,
  group_id: Option<String>,
  ephemeral: bool,
  dns_blocklist: Option<String>,
  dns_server: Option<String>,
  launch_hook: Option<String>,
) -> Result<BrowserProfile, String> {
  let profile_manager = ProfileManager::instance();
  profile_manager
    .create_profile_with_group(
      &app_handle,
      &name,
      &browser,
      &version,
      &release_type,
      proxy_id,
      vpn_id,
      wayfern_config,
      group_id,
      ephemeral,
      dns_blocklist,
      dns_server,
      launch_hook,
    )
    .await
    .map_err(|e| crate::wrap_backend_error(e, "Failed to create profile"))
}

/// Run blocking work on the blocking pool. A test's data folder is set per
/// thread, so it goes along to the pool thread.
pub(crate) async fn run_blocking<T: Send + 'static>(
  work: impl FnOnce() -> T + Send + 'static,
) -> Result<T, tokio::task::JoinError> {
  #[cfg(test)]
  let work = {
    let data = crate::app_dirs::data_dir();
    let cache = crate::app_dirs::cache_dir();
    move || {
      let _data = crate::app_dirs::set_test_data_dir(data);
      let _cache = crate::app_dirs::set_test_cache_dir(cache);
      work()
    }
  };
  tokio::task::spawn_blocking(work).await
}

/// Run a command's disk work on the blocking pool: a sync command runs on the
/// main thread and freezes the window while it reads or fsyncs.
async fn off_main_thread<T: Send + 'static>(
  work: impl FnOnce() -> Result<T, String> + Send + 'static,
) -> Result<T, String> {
  run_blocking(work)
    .await
    .map_err(|e| crate::backend_error_with_detail("INTERNAL_ERROR", e))?
}

/// Edits from the window ran one at a time on the main thread. Off it, they
/// still do, so two quick edits of one profile never overwrite each other.
static COMMAND_EDITS: std::sync::Mutex<()> = std::sync::Mutex::new(());

async fn edit_off_main_thread<T: Send + 'static>(
  work: impl FnOnce() -> Result<T, String> + Send + 'static,
) -> Result<T, String> {
  off_main_thread(move || {
    let _serial = COMMAND_EDITS.lock().unwrap_or_else(|e| e.into_inner());
    work()
  })
  .await
}

#[tauri::command]
pub async fn list_browser_profiles() -> Result<Vec<BrowserProfile>, String> {
  off_main_thread(|| {
    ProfileManager::instance()
      .list_profiles()
      .map(crate::team_rules::visible)
      .map_err(|e| format!("Failed to list profiles: {e}"))
  })
  .await
}

#[tauri::command]
pub async fn update_profile_proxy(
  app_handle: tauri::AppHandle,
  profile_id: String,
  proxy_id: Option<String>,
) -> Result<BrowserProfile, String> {
  let profile_manager = ProfileManager::instance();
  profile_manager
    .update_profile_proxy(app_handle, &profile_id, proxy_id)
    .await
    .map_err(|e| format!("Failed to update profile: {e}"))
}

#[tauri::command]
pub async fn update_profile_vpn(
  app_handle: tauri::AppHandle,
  profile_id: String,
  vpn_id: Option<String>,
) -> Result<BrowserProfile, String> {
  let profile_manager = ProfileManager::instance();
  profile_manager
    .update_profile_vpn(app_handle, &profile_id, vpn_id)
    .await
    .map_err(|e| format!("Failed to update profile VPN: {e}"))
}

#[tauri::command]
pub async fn update_profile_tags(
  app_handle: tauri::AppHandle,
  profile_id: String,
  tags: Vec<String>,
) -> Result<BrowserProfile, String> {
  edit_off_main_thread(move || {
    ProfileManager::instance()
      .update_profile_tags(&app_handle, &profile_id, tags)
      .map_err(|e| format!("Failed to update profile tags: {e}"))
  })
  .await
}

/// The whole note: what is left out or empty is cleared.
#[tauri::command]
pub async fn update_profile_note(
  profile_id: String,
  note: Option<String>,
  note_icon: Option<String>,
  note_color: Option<String>,
) -> Result<BrowserProfile, String> {
  let note = super::note::ProfileNote::checked(note, note_icon, note_color)?;
  edit_off_main_thread(move || {
    ProfileManager::instance()
      .update_profile_note(&profile_id, note)
      .map_err(|e| crate::wrap_backend_error(e, "Failed to update profile note"))
  })
  .await
}

#[tauri::command]
pub async fn update_profile_window_color(
  app_handle: tauri::AppHandle,
  profile_id: String,
  window_color: Option<String>,
) -> Result<BrowserProfile, String> {
  edit_off_main_thread(move || {
    ProfileManager::instance()
      .update_profile_window_color(&app_handle, &profile_id, window_color)
      .map_err(|e| format!("Failed to update profile window color: {e}"))
  })
  .await
}

#[tauri::command]
pub async fn update_profile_clear_on_close(
  app_handle: tauri::AppHandle,
  profile_id: String,
  clear_on_close: bool,
) -> Result<BrowserProfile, String> {
  edit_off_main_thread(move || {
    ProfileManager::instance()
      .update_profile_clear_on_close(&app_handle, &profile_id, clear_on_close)
      .map_err(crate::profile_importer::error_to_code_string)
  })
  .await
}

/// Validate a launch hook value. Returns `Ok(None)` for "clear the hook"
/// (`None`, empty, or whitespace-only), `Ok(Some(_))` for a valid http(s)
/// URL, or `Err` with the `INVALID_LAUNCH_HOOK_URL` code payload.
pub(crate) fn validate_launch_hook(launch_hook: Option<&str>) -> Result<Option<String>, String> {
  let Some(raw) = launch_hook else {
    return Ok(None);
  };
  let trimmed = raw.trim();
  if trimmed.is_empty() {
    return Ok(None);
  }
  let ok = url::Url::parse(trimmed)
    .ok()
    .map(|u| matches!(u.scheme(), "http" | "https"))
    .unwrap_or(false);
  if !ok {
    return Err(serde_json::json!({ "code": "INVALID_LAUNCH_HOOK_URL" }).to_string());
  }
  Ok(Some(trimmed.to_string()))
}

#[tauri::command]
pub async fn update_profile_launch_hook(
  app_handle: tauri::AppHandle,
  profile_id: String,
  launch_hook: Option<String>,
) -> Result<BrowserProfile, String> {
  validate_launch_hook(launch_hook.as_deref())?;
  edit_off_main_thread(move || {
    ProfileManager::instance()
      .update_profile_launch_hook(&app_handle, &profile_id, launch_hook)
      .map_err(|e| format!("Failed to update profile launch hook: {e}"))
  })
  .await
}

#[tauri::command]
pub async fn update_profile_proxy_bypass_rules(
  app_handle: tauri::AppHandle,
  profile_id: String,
  rules: Vec<String>,
) -> Result<BrowserProfile, String> {
  edit_off_main_thread(move || {
    ProfileManager::instance()
      .update_profile_proxy_bypass_rules(&app_handle, &profile_id, rules)
      .map_err(|e| crate::wrap_backend_error(e, "Failed to update proxy bypass rules"))
  })
  .await
}

#[tauri::command]
pub async fn update_profile_dns_blocklist(
  profile_id: String,
  dns_blocklist: Option<String>,
) -> Result<BrowserProfile, String> {
  edit_off_main_thread(move || {
    ProfileManager::instance()
      .update_profile_dns_blocklist(&profile_id, dns_blocklist)
      .map_err(|e| format!("Failed to update DNS blocklist: {e}"))
  })
  .await
}

#[tauri::command]
pub async fn bulk_update_profiles(
  profile_ids: Vec<String>,
  patch: super::patch::ProfilePatch,
) -> Result<usize, String> {
  edit_off_main_thread(move || {
    ProfileManager::instance()
      .apply_patch(&profile_ids, patch)
      .map_err(|e| crate::wrap_backend_error(e, "Failed to edit profiles"))
  })
  .await
}

#[tauri::command]
pub async fn update_profile_start_urls(
  profile_id: String,
  start_urls: Vec<String>,
) -> Result<BrowserProfile, String> {
  edit_off_main_thread(move || {
    ProfileManager::instance()
      .update_profile_start_urls(&profile_id, start_urls)
      .map_err(|e| crate::wrap_backend_error(e, "Failed to update start pages"))
  })
  .await
}

#[tauri::command]
pub async fn update_profile_dns_server(
  profile_id: String,
  dns_server: Option<String>,
) -> Result<BrowserProfile, String> {
  edit_off_main_thread(move || {
    ProfileManager::instance()
      .update_profile_dns_server(&profile_id, dns_server)
      .map_err(|e| crate::wrap_backend_error(e, "Failed to update DNS server"))
  })
  .await
}

#[tauri::command]
pub async fn check_browser_status(
  app_handle: tauri::AppHandle,
  profile: BrowserProfile,
) -> Result<bool, String> {
  let profile_manager = ProfileManager::instance();
  profile_manager
    .check_browser_status(app_handle, &profile)
    .await
    .map_err(|e| format!("Failed to check browser status: {e}"))
}

#[tauri::command]
pub async fn rename_profile(
  app_handle: tauri::AppHandle,
  profile_id: String,
  new_name: String,
) -> Result<BrowserProfile, String> {
  edit_off_main_thread(move || {
    ProfileManager::instance()
      .rename_profile(&app_handle, &profile_id, &new_name)
      .map_err(|e| crate::wrap_backend_error(e, "Failed to rename profile"))
  })
  .await
}

#[allow(clippy::too_many_arguments)]
#[tauri::command]
pub async fn create_browser_profile_new(
  app_handle: tauri::AppHandle,
  name: String,
  browser_str: String,
  version: String,
  release_type: String,
  proxy_id: Option<String>,
  vpn_id: Option<String>,
  wayfern_config: Option<WayfernConfig>,
  group_id: Option<String>,
  ephemeral: Option<bool>,
  dns_blocklist: Option<String>,
  dns_server: Option<String>,
  launch_hook: Option<String>,
  start_urls: Option<Vec<String>>,
) -> Result<BrowserProfile, String> {
  // Checked before anything is created, so a bad page leaves nothing behind.
  let start_urls = start_urls.map(checked_start_urls).transpose()?;
  let fingerprint_os = wayfern_config.as_ref().and_then(|c| c.os.as_deref());

  if !crate::cloud_auth::CLOUD_AUTH
    .is_fingerprint_os_allowed(fingerprint_os)
    .await
  {
    return Err(serde_json::json!({ "code": "FINGERPRINT_REQUIRES_PRO" }).to_string());
  }

  // A dead/unreachable proxy or VPN (or a 402 from an expired proxy
  // subscription) cancels creation with a translatable error.
  crate::validate_profile_network(proxy_id.as_deref(), vpn_id.as_deref()).await?;

  let browser_type =
    BrowserType::from_str(&browser_str).map_err(|e| format!("Invalid browser type: {e}"))?;
  let profile = create_browser_profile_with_group(
    app_handle,
    name,
    browser_type.as_str().to_string(),
    version,
    release_type,
    proxy_id,
    vpn_id,
    wayfern_config,
    group_id,
    ephemeral.unwrap_or(false),
    dns_blocklist,
    dns_server,
    launch_hook,
  )
  .await?;
  match start_urls.filter(|urls| !urls.is_empty()) {
    Some(urls) => ProfileManager::instance()
      .update_profile_start_urls(&profile.id.to_string(), urls)
      .map_err(|e| crate::wrap_backend_error(e, "Failed to save start pages")),
    None => Ok(profile),
  }
}

#[tauri::command]
pub async fn update_wayfern_config(
  app_handle: tauri::AppHandle,
  profile_id: String,
  config: WayfernConfig,
) -> Result<(), String> {
  let profile_manager = ProfileManager::instance();
  profile_manager
    .update_wayfern_config(app_handle, &profile_id, config)
    .await
    .map_err(|e| crate::wrap_backend_error(e, "Failed to update Wayfern config"))
}

/// Async: the clone generates a device and copies the whole profile folder.
#[tauri::command]
pub async fn clone_profile(
  app_handle: tauri::AppHandle,
  profile_id: String,
  name: Option<String>,
) -> Result<BrowserProfile, String> {
  ProfileManager::instance()
    .clone_profile(&app_handle, &profile_id, name)
    .await
}

/// Move a profile to the trash. `permanent: true` destroys it instead.
///
/// Async so the erase, which overwrites every file, runs off the main thread.
#[tauri::command]
pub async fn delete_profile(
  app_handle: tauri::AppHandle,
  profile_id: String,
  permanent: Option<bool>,
) -> Result<(), String> {
  tauri::async_runtime::spawn_blocking(move || {
    let manager = ProfileManager::instance();
    let result = if permanent.unwrap_or(false) {
      manager.delete_profile_permanently(&app_handle, &profile_id)
    } else {
      manager.delete_profile(&app_handle, &profile_id)
    };
    result.map_err(|e| {
      let msg = e.to_string();
      if msg.starts_with('{') {
        msg
      } else {
        format!("Failed to delete profile: {msg}")
      }
    })
  })
  .await
  .map_err(|e| format!("Failed to delete profile: {e}"))?
}

static PROFILE_MANAGER: std::sync::LazyLock<ProfileManager> =
  std::sync::LazyLock::new(ProfileManager::new);
