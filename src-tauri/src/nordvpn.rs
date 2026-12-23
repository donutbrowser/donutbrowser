//! NordVPN provider integration: detects a local account, lists compatible
//! HTTPS proxy servers, probes the credentials and imports chosen servers into
//! Donut's proxy pool.

use std::collections::{BTreeMap, HashMap, HashSet};
use std::sync::{LazyLock, Mutex};
use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::browser::ProxySettings;
use crate::proxy_manager::{StoredProxy, PROXY_MANAGER};

pub const NORDVPN_PROXY_TYPE: &str = "httpstls";
pub const NORDVPN_PROXY_PORT: u16 = 89;

const CATALOG_URL: &str = "https://api.nordvpn.com/v2/servers?limit=10000";
const CATALOG_CACHE_SECONDS: u64 = 600;
const PROXY_SSL_TECHNOLOGY_ID: u64 = 21;
const PROXY_HOST_SUFFIX: &str = ".proxy.nordvpn.com";
const ENV_USERNAME_KEYS: [&str; 2] = ["NORDVPN_SERVICE_USERNAME", "NORDVPN_USERNAME"];
const ENV_PASSWORD_KEYS: [&str; 2] = ["NORDVPN_SERVICE_PASSWORD", "NORDVPN_PASSWORD"];

fn catalog_unavailable() -> String {
  crate::backend_error("NORDVPN_CATALOG_UNAVAILABLE")
}

fn credentials_required() -> String {
  crate::backend_error("NORDVPN_CREDENTIALS_REQUIRED")
}

static CATALOG_CACHE: LazyLock<Mutex<Option<CachedCatalog>>> = LazyLock::new(|| Mutex::new(None));

#[derive(Debug, Clone)]
struct CachedCatalog {
  fetched_at: Instant,
  catalog: NordVpnCatalog,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct NordVpnDetection {
  pub cli_installed: bool,
  pub logged_in: Option<bool>,
  pub account_email: Option<String>,
  pub subscription_active: Option<bool>,
  pub environment_credentials: bool,
  pub saved_credentials: bool,
  /// "environment", "saved" or "none".
  pub credentials_source: String,
  pub proxy_type: String,
  pub proxy_port: u16,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct NordVpnServer {
  pub id: String,
  pub name: String,
  pub server: String,
  pub hostname: String,
  pub proxy_host: String,
  pub country_code: String,
  pub country: String,
  pub city: Option<String>,
  pub load: u32,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct NordVpnCountry {
  pub code: String,
  pub name: String,
  pub server_count: usize,
  pub servers: Vec<NordVpnServer>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct NordVpnCatalog {
  pub countries: Vec<NordVpnCountry>,
  pub total_servers: usize,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct NordVpnImportServer {
  pub proxy_host: String,
  #[serde(default)]
  pub country_code: Option<String>,
  #[serde(default)]
  pub city: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct NordVpnTestResult {
  pub ip: String,
  pub server: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct NordVpnImportResult {
  pub imported_count: usize,
  pub skipped_count: usize,
  pub failed_count: usize,
  pub proxies: Vec<StoredProxy>,
}

#[derive(Debug, Default)]
struct CliDetection {
  installed: bool,
  logged_in: Option<bool>,
  account_email: Option<String>,
  subscription_active: Option<bool>,
}

fn value_u64(value: &Value) -> Option<u64> {
  value
    .as_u64()
    .or_else(|| value.as_str().and_then(|text| text.parse().ok()))
}

fn value_string(value: &Value) -> Option<String> {
  value
    .as_str()
    .map(str::trim)
    .filter(|text| !text.is_empty())
    .map(str::to_string)
}

fn value_load(value: Option<&Value>) -> u32 {
  value
    .and_then(|raw| raw.as_f64())
    .or_else(|| value.and_then(|raw| raw.as_str()?.parse().ok()))
    .unwrap_or(0.0)
    .clamp(0.0, 100.0)
    .round() as u32
}

/// Normalize a NordVPN HTTPS proxy hostname. Only NordVPN's own proxy host
/// names are accepted, so the provider command cannot be asked to dial an
/// arbitrary endpoint.
fn normalize_proxy_host(raw: &str) -> Option<String> {
  let host = raw.trim().to_ascii_lowercase();
  if host.len() > 253 || !host.ends_with(PROXY_HOST_SUFFIX) {
    return None;
  }
  if host.starts_with('.') || host.contains("..") {
    return None;
  }
  let labels_ok = host
    .split('.')
    .all(|label| !label.is_empty() && label.chars().all(|c| c.is_ascii_alphanumeric() || c == '-'));
  if !labels_ok {
    return None;
  }
  let prefix = host.strip_suffix(PROXY_HOST_SUFFIX)?;
  if prefix.is_empty() || prefix.len() > 64 {
    return None;
  }
  Some(host)
}

fn short_proxy_server(proxy_host: &str) -> String {
  proxy_host
    .strip_suffix(PROXY_HOST_SUFFIX)
    .unwrap_or(proxy_host)
    .to_string()
}

fn flag_emoji(country_code: &str) -> String {
  let bytes = country_code.as_bytes();
  if bytes.len() != 2 || !bytes.iter().all(u8::is_ascii_alphabetic) {
    return String::new();
  }
  bytes
    .iter()
    .filter_map(|byte| char::from_u32(0x1f1e6 + u32::from(byte.to_ascii_uppercase() - b'A')))
    .collect()
}

fn clean_label(value: Option<&str>, max_chars: usize) -> Option<String> {
  let cleaned: String = value?
    .trim()
    .chars()
    .filter(|c| !c.is_control())
    .take(max_chars)
    .collect();
  (!cleaned.is_empty()).then_some(cleaned)
}

fn proxy_display_name(selection: &NordVpnImportServer, proxy_host: &str) -> String {
  let short = short_proxy_server(proxy_host);
  let code = selection
    .country_code
    .as_deref()
    .map(str::trim)
    .filter(|code| code.len() == 2 && code.chars().all(|c| c.is_ascii_alphabetic()))
    .map(str::to_ascii_uppercase);
  let mut parts = Vec::new();
  if let Some(code) = code.as_deref() {
    let flag = flag_emoji(code);
    if !flag.is_empty() {
      parts.push(flag);
    }
    let mut location = code.to_string();
    if let Some(city) = clean_label(selection.city.as_deref(), 48) {
      location.push_str(" · ");
      location.push_str(&city);
    }
    parts.push(location);
  } else if let Some(city) = clean_label(selection.city.as_deref(), 48) {
    parts.push(city);
  }
  parts.push(format!("NordVPN {short}"));
  parts.join(" · ")
}

fn unique_proxy_name(base: String, taken: &mut HashSet<String>) -> String {
  let mut candidate = base.clone();
  let mut suffix = 2;
  while !taken.insert(candidate.to_ascii_lowercase()) {
    candidate = format!("{base} {suffix}");
    suffix += 1;
  }
  candidate
}

fn parse_catalog(raw: &str) -> Result<NordVpnCatalog, String> {
  let value: Value = serde_json::from_str(raw).map_err(|_| catalog_unavailable())?;
  let locations = value
    .get("locations")
    .and_then(Value::as_array)
    .ok_or_else(catalog_unavailable)?;
  let mut location_map: HashMap<u64, (String, String, Option<String>)> = HashMap::new();
  for location in locations {
    let Some(id) = location.get("id").and_then(value_u64) else {
      continue;
    };
    let country = location.get("country");
    let Some(country_name) = country.and_then(|c| c.get("name")).and_then(value_string) else {
      continue;
    };
    let Some(country_code) = country
      .and_then(|c| c.get("code"))
      .and_then(value_string)
      .map(|code| code.to_ascii_uppercase())
    else {
      continue;
    };
    let city = location
      .get("city")
      .and_then(|c| c.get("name"))
      .and_then(value_string);
    location_map.insert(id, (country_name, country_code, city));
  }

  let servers = value
    .get("servers")
    .and_then(Value::as_array)
    .ok_or_else(catalog_unavailable)?;
  let mut countries: BTreeMap<String, (String, Vec<NordVpnServer>)> = BTreeMap::new();
  let mut seen_hosts: HashSet<String> = HashSet::new();

  for server in servers {
    let status = server.get("status").and_then(Value::as_str);
    if status.is_some_and(|status| !status.eq_ignore_ascii_case("online")) {
      continue;
    }
    let location_id = server
      .get("location_ids")
      .and_then(Value::as_array)
      .and_then(|ids| ids.iter().find_map(value_u64));
    let Some((country_name, country_code, city)) = location_id.and_then(|id| location_map.get(&id))
    else {
      continue;
    };

    let proxy_hostname = server
      .get("technologies")
      .and_then(Value::as_array)
      .and_then(|technologies| {
        technologies.iter().find_map(|technology| {
          if technology.get("id").and_then(value_u64) != Some(PROXY_SSL_TECHNOLOGY_ID) {
            return None;
          }
          let status = technology.get("status").and_then(Value::as_str);
          if status.is_some_and(|status| !status.eq_ignore_ascii_case("online")) {
            return None;
          }
          technology
            .get("metadata")
            .and_then(Value::as_array)
            .and_then(|metadata| {
              metadata.iter().find_map(|entry| {
                (entry.get("name").and_then(Value::as_str) == Some("proxy_hostname"))
                  .then(|| entry.get("value").and_then(value_string))
                  .flatten()
              })
            })
        })
      });
    let Some(proxy_host) = proxy_hostname.as_deref().and_then(normalize_proxy_host) else {
      continue;
    };
    if !seen_hosts.insert(proxy_host.clone()) {
      continue;
    }
    let server_short = short_proxy_server(&proxy_host);
    let hostname = server
      .get("hostname")
      .and_then(value_string)
      .unwrap_or_else(|| server_short.clone());
    let name = server
      .get("name")
      .and_then(value_string)
      .unwrap_or_else(|| server_short.clone());
    let id = server
      .get("id")
      .and_then(|id| {
        id.as_u64()
          .map(|n| n.to_string())
          .or_else(|| id.as_str().map(str::to_string))
      })
      .unwrap_or_else(|| server_short.clone());
    let entry = NordVpnServer {
      id,
      name,
      server: server_short,
      hostname,
      proxy_host,
      country_code: country_code.clone(),
      country: country_name.clone(),
      city: city.clone(),
      load: value_load(server.get("load")),
    };
    let bucket = countries
      .entry(country_code.clone())
      .or_insert_with(|| (country_name.clone(), Vec::new()));
    bucket.1.push(entry);
  }

  let mut result: Vec<NordVpnCountry> = countries
    .into_values()
    .map(|(name, mut servers)| {
      servers.sort_by(|a, b| a.load.cmp(&b.load).then_with(|| a.server.cmp(&b.server)));
      let code = servers
        .first()
        .map(|server| server.country_code.clone())
        .unwrap_or_default();
      NordVpnCountry {
        code,
        name,
        server_count: servers.len(),
        servers,
      }
    })
    .collect();
  if result.is_empty() {
    return Err(catalog_unavailable());
  }
  result.sort_by(|a, b| {
    a.name
      .to_ascii_lowercase()
      .cmp(&b.name.to_ascii_lowercase())
      .then_with(|| a.code.cmp(&b.code))
  });
  let total_servers = result.iter().map(|country| country.server_count).sum();
  Ok(NordVpnCatalog {
    countries: result,
    total_servers,
  })
}

fn parse_account_output(text: &str) -> (Option<String>, Option<bool>) {
  let mut email = None;
  let mut subscription_active = None;
  for line in text.lines() {
    let line = line.trim();
    if let Some(value) = line.strip_prefix("Email address:") {
      let value = value.trim();
      if !value.is_empty() {
        email = Some(value.to_string());
      }
    } else if let Some(value) = line.strip_prefix("Subscription:") {
      let value = value.trim();
      if !value.is_empty() {
        subscription_active = Some(value.to_ascii_lowercase().starts_with("active"));
      }
    }
  }
  (email, subscription_active)
}

fn command_in_path(name: &str) -> bool {
  let Some(paths) = std::env::var_os("PATH") else {
    return false;
  };
  std::env::split_paths(&paths).any(|directory| {
    let direct = directory.join(name);
    if direct.is_file() {
      return true;
    }
    if cfg!(windows) {
      let extensions = std::env::var_os("PATHEXT")
        .map(|value| {
          value
            .to_string_lossy()
            .split(';')
            .filter(|ext| !ext.is_empty())
            .map(|ext| ext.to_ascii_lowercase())
            .collect::<Vec<_>>()
        })
        .unwrap_or_else(|| vec![".exe".to_string(), ".cmd".to_string(), ".bat".to_string()]);
      return extensions
        .iter()
        .any(|extension| binary_with_extension(&directory, name, extension));
    }
    false
  })
}

fn binary_with_extension(directory: &std::path::Path, name: &str, extension: &str) -> bool {
  let mut path = directory.to_path_buf();
  let file_name = if extension.starts_with('.') {
    format!("{name}{extension}")
  } else {
    format!("{name}.{extension}")
  };
  path.push(file_name);
  path.is_file()
}

async fn detect_cli() -> CliDetection {
  if !command_in_path("nordvpn") {
    return CliDetection::default();
  }
  let output = tokio::time::timeout(
    Duration::from_secs(3),
    tokio::process::Command::new("nordvpn")
      .arg("account")
      .output(),
  )
  .await;
  match output {
    Ok(Ok(output)) => {
      let combined = format!(
        "{}\n{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
      );
      let (email, subscription_active) = parse_account_output(&combined);
      let logged_in = output.status.success() && email.is_some();
      CliDetection {
        installed: true,
        logged_in: Some(logged_in),
        account_email: email,
        subscription_active,
      }
    }
    Ok(Err(_)) | Err(_) => CliDetection {
      installed: true,
      ..CliDetection::default()
    },
  }
}

fn environment_credentials() -> Option<(String, String)> {
  for (username_key, password_key) in ENV_USERNAME_KEYS.iter().zip(ENV_PASSWORD_KEYS.iter()) {
    let username = std::env::var(*username_key).ok();
    let password = std::env::var(*password_key).ok();
    if let (Some(username), Some(password)) = (username, password) {
      let username = username.trim().to_string();
      let password = password.trim().to_string();
      if !username.is_empty() && !password.is_empty() {
        return Some((username, password));
      }
    }
  }
  None
}

fn credential_pair_from_proxies<'a>(
  proxies: impl IntoIterator<Item = &'a StoredProxy>,
) -> Option<(String, String)> {
  for proxy in proxies {
    if !proxy
      .proxy_settings
      .host
      .to_ascii_lowercase()
      .ends_with(PROXY_HOST_SUFFIX)
    {
      continue;
    }
    if let (Some(username), Some(password)) = (
      proxy.proxy_settings.username.as_deref(),
      proxy.proxy_settings.password.as_deref(),
    ) {
      let username = username.trim();
      let password = password.trim();
      if !username.is_empty() && !password.is_empty() {
        return Some((username.to_string(), password.to_string()));
      }
    }
  }
  None
}

fn saved_credentials() -> Option<(String, String)> {
  let proxies = PROXY_MANAGER.get_stored_proxies();
  credential_pair_from_proxies(proxies.iter())
}

fn clean_credential_input(value: Option<String>) -> Option<String> {
  value
    .map(|value| value.trim().to_string())
    .filter(|value| !value.is_empty())
}

fn resolve_credentials_with(
  username: Option<String>,
  password: Option<String>,
  environment: Option<(String, String)>,
  saved: Option<(String, String)>,
) -> Result<(String, String), String> {
  match (
    clean_credential_input(username),
    clean_credential_input(password),
  ) {
    (Some(username), Some(password)) => Ok((username, password)),
    (None, None) => environment.or(saved).ok_or_else(credentials_required),
    _ => Err(credentials_required()),
  }
}

fn resolve_credentials(
  username: Option<String>,
  password: Option<String>,
) -> Result<(String, String), String> {
  resolve_credentials_with(
    username,
    password,
    environment_credentials(),
    saved_credentials(),
  )
}

fn read_cached_catalog() -> Option<NordVpnCatalog> {
  let mut cache = CATALOG_CACHE
    .lock()
    .unwrap_or_else(std::sync::PoisonError::into_inner);
  let cached = cache.as_ref()?;
  if cached.fetched_at.elapsed() < Duration::from_secs(CATALOG_CACHE_SECONDS) {
    return Some(cached.catalog.clone());
  }
  *cache = None;
  None
}

fn write_cached_catalog(catalog: &NordVpnCatalog) {
  let mut cache = CATALOG_CACHE
    .lock()
    .unwrap_or_else(std::sync::PoisonError::into_inner);
  *cache = Some(CachedCatalog {
    fetched_at: Instant::now(),
    catalog: catalog.clone(),
  });
}

async fn fetch_catalog(source_json: Option<String>) -> Result<NordVpnCatalog, String> {
  if let Some(source_json) = source_json {
    return parse_catalog(&source_json);
  }
  if let Some(cached) = read_cached_catalog() {
    return Ok(cached);
  }
  let client = reqwest::Client::builder()
    .timeout(Duration::from_secs(25))
    .user_agent(format!("DonutBrowser/{}", env!("CARGO_PKG_VERSION")))
    .build()
    .map_err(|_| catalog_unavailable())?;
  let response = client
    .get(CATALOG_URL)
    .send()
    .await
    .map_err(|_| catalog_unavailable())?;
  if !response.status().is_success() {
    return Err(catalog_unavailable());
  }
  let body = response.text().await.map_err(|_| catalog_unavailable())?;
  let catalog = parse_catalog(&body)?;
  write_cached_catalog(&catalog);
  Ok(catalog)
}

fn probe_error_code(error: &reqwest::Error) -> String {
  let text = format!("{error:?}").to_ascii_lowercase();
  let auth_refused = text.contains("407")
    || text.contains("proxy authentication")
    || text.contains("http status client error (407")
    || text.contains("status client error (401")
    || text.contains("status client error (403");
  if auth_refused {
    crate::backend_error("NORDVPN_PROXY_AUTH_FAILED")
  } else {
    crate::backend_error("NORDVPN_UNREACHABLE")
  }
}

async fn probe_nordvpn_proxy(
  username: &str,
  password: &str,
  proxy_host: &str,
) -> Result<NordVpnTestResult, String> {
  let proxy = reqwest::Proxy::all(format!("https://{proxy_host}:{NORDVPN_PROXY_PORT}"))
    .map_err(|_| crate::backend_error("NORDVPN_UNREACHABLE"))?
    .basic_auth(username.to_string(), Some(password.to_string()));
  let client = reqwest::Client::builder()
    .no_proxy()
    .proxy(proxy)
    .timeout(Duration::from_secs(15))
    .build()
    .map_err(|_| crate::backend_error("NORDVPN_UNREACHABLE"))?;
  let response = client
    .get("https://api.ipify.org?format=json")
    .send()
    .await
    .map_err(|error| probe_error_code(&error))?;
  let status = response.status();
  if !status.is_success() {
    return Err(if matches!(status.as_u16(), 401 | 403 | 407) {
      crate::backend_error("NORDVPN_PROXY_AUTH_FAILED")
    } else {
      crate::backend_error("NORDVPN_UNREACHABLE")
    });
  }
  let body = response
    .text()
    .await
    .map_err(|_| crate::backend_error("NORDVPN_UNREACHABLE"))?;
  let ip = serde_json::from_str::<Value>(body.trim())
    .ok()
    .and_then(|value| value.get("ip").and_then(value_string))
    .or_else(|| {
      let trimmed = body.trim();
      crate::ip_utils::validate_ip(trimmed).then(|| trimmed.to_string())
    })
    .ok_or_else(|| crate::backend_error("NORDVPN_UNREACHABLE"))?;
  Ok(NordVpnTestResult {
    ip,
    server: short_proxy_server(proxy_host),
  })
}

#[tauri::command]
pub async fn nordvpn_detect() -> Result<NordVpnDetection, String> {
  let cli = detect_cli().await;
  let environment_credentials = environment_credentials().is_some();
  let saved_credentials = saved_credentials().is_some();
  let credentials_source = if environment_credentials {
    "environment"
  } else if saved_credentials {
    "saved"
  } else {
    "none"
  };
  Ok(NordVpnDetection {
    cli_installed: cli.installed,
    logged_in: cli.logged_in,
    account_email: cli.account_email,
    subscription_active: cli.subscription_active,
    environment_credentials,
    saved_credentials,
    credentials_source: credentials_source.to_string(),
    proxy_type: NORDVPN_PROXY_TYPE.to_string(),
    proxy_port: NORDVPN_PROXY_PORT,
  })
}

#[tauri::command]
pub async fn nordvpn_catalog(source_json: Option<String>) -> Result<NordVpnCatalog, String> {
  fetch_catalog(source_json).await
}

#[tauri::command]
pub async fn nordvpn_test(
  username: Option<String>,
  password: Option<String>,
  proxy_host: Option<String>,
) -> Result<NordVpnTestResult, String> {
  let (username, password) = resolve_credentials(username, password)?;
  let host = match proxy_host.as_deref().and_then(normalize_proxy_host) {
    Some(host) => host,
    None => {
      let catalog = fetch_catalog(None).await?;
      catalog
        .countries
        .iter()
        .flat_map(|country| country.servers.iter())
        .min_by(|a, b| {
          a.load
            .cmp(&b.load)
            .then_with(|| a.proxy_host.cmp(&b.proxy_host))
        })
        .map(|server| server.proxy_host.clone())
        .ok_or_else(catalog_unavailable)?
    }
  };
  probe_nordvpn_proxy(&username, &password, &host).await
}

#[tauri::command]
pub async fn nordvpn_import(
  app_handle: tauri::AppHandle,
  username: Option<String>,
  password: Option<String>,
  servers: Vec<NordVpnImportServer>,
) -> Result<NordVpnImportResult, String> {
  let (username, password) = resolve_credentials(username, password)?;
  let existing = PROXY_MANAGER.get_stored_proxies();
  let mut existing_hosts: HashSet<String> = existing
    .iter()
    .filter(|proxy| {
      proxy
        .proxy_settings
        .proxy_type
        .eq_ignore_ascii_case(NORDVPN_PROXY_TYPE)
    })
    .map(|proxy| proxy.proxy_settings.host.to_ascii_lowercase())
    .collect();
  let mut taken_names: HashSet<String> = existing
    .iter()
    .map(|proxy| proxy.name.to_ascii_lowercase())
    .collect();
  let mut imported = Vec::new();
  let mut skipped = 0usize;
  let mut failed = 0usize;

  for selection in servers {
    let Some(host) = normalize_proxy_host(&selection.proxy_host) else {
      failed += 1;
      continue;
    };
    if !existing_hosts.insert(host.clone()) {
      skipped += 1;
      continue;
    }
    let name = unique_proxy_name(proxy_display_name(&selection, &host), &mut taken_names);
    let settings = ProxySettings {
      proxy_type: NORDVPN_PROXY_TYPE.to_string(),
      host: host.clone(),
      port: NORDVPN_PROXY_PORT,
      username: Some(username.clone()),
      password: Some(password.clone()),
      vless_uri: None,
    };
    match PROXY_MANAGER.create_stored_proxy(&app_handle, name, settings) {
      Ok(proxy) => imported.push(proxy),
      Err(_) => {
        existing_hosts.remove(&host);
        failed += 1;
      }
    }
  }
  if !imported.is_empty() {
    let _ = crate::events::emit_empty("stored-proxies-changed");
    log::info!(
      "NordVPN proxies imported count={} skipped={} failed={}",
      imported.len(),
      skipped,
      failed
    );
  }
  Ok(NordVpnImportResult {
    imported_count: imported.len(),
    skipped_count: skipped,
    failed_count: failed,
    proxies: imported,
  })
}

#[cfg(test)]
mod tests {
  use super::*;
  use serde_json::json;

  fn sample_catalog() -> String {
    json!({
      "locations": [
        {
          "id": 45,
          "country": {"id": 227, "name": "United Kingdom", "code": "GB"},
          "city": {"id": 1, "name": "London"}
        },
        {
          "id": 79,
          "country": {"id": 228, "name": "United States", "code": "US"},
          "city": {"id": 2, "name": "Dallas"}
        }
      ],
      "servers": [
        {
          "id": 101,
          "name": "United Kingdom #101",
          "hostname": "uk101.nordvpn.com",
          "location_ids": [45],
          "status": "online",
          "load": 31,
          "technologies": [
            {"id": 21, "status": "online", "metadata": [{"name": "proxy_hostname", "value": "uk101.proxy.nordvpn.com"}]}
          ]
        },
        {
          "id": 102,
          "name": "United Kingdom #102",
          "hostname": "uk102.nordvpn.com",
          "location_ids": [45],
          "status": "online",
          "load": 12,
          "technologies": [
            {"id": 21, "status": "online", "metadata": [{"name": "proxy_hostname", "value": "uk102.proxy.nordvpn.com"}]}
          ]
        },
        {
          "id": 103,
          "name": "United States #103",
          "hostname": "us103.nordvpn.com",
          "location_ids": [79],
          "status": "online",
          "load": 5,
          "technologies": [
            {"id": 3, "status": "online"}
          ]
        },
        {
          "id": 104,
          "name": "United Kingdom #104",
          "hostname": "uk104.nordvpn.com",
          "location_ids": [45],
          "status": "offline",
          "load": 1,
          "technologies": [
            {"id": 21, "status": "online", "metadata": [{"name": "proxy_hostname", "value": "uk104.proxy.nordvpn.com"}]}
          ]
        },
        {
          "id": 105,
          "name": "United Kingdom #105",
          "hostname": "uk105.nordvpn.com",
          "location_ids": [45],
          "status": "online",
          "load": 8,
          "technologies": [
            {"id": 21, "status": "offline", "metadata": [{"name": "proxy_hostname", "value": "uk105.proxy.nordvpn.com"}]}
          ]
        }
      ]
    })
    .to_string()
  }

  #[test]
  fn catalog_keeps_only_servers_with_online_https_proxy_support() {
    let catalog = parse_catalog(&sample_catalog()).expect("fixture parses");
    assert_eq!(catalog.total_servers, 2);
    assert_eq!(catalog.countries.len(), 1);
    let uk = &catalog.countries[0];
    assert_eq!(uk.code, "GB");
    assert_eq!(uk.name, "United Kingdom");
    assert_eq!(uk.server_count, 2);
    assert_eq!(uk.servers[0].proxy_host, "uk102.proxy.nordvpn.com");
    assert_eq!(uk.servers[0].load, 12);
    assert_eq!(uk.servers[0].city.as_deref(), Some("London"));
    assert_eq!(uk.servers[1].server, "uk101");
  }

  #[test]
  fn malformed_or_empty_catalogs_are_rejected() {
    assert!(parse_catalog("not-json").is_err());
    assert!(parse_catalog("{}").is_err());
    assert!(parse_catalog(r#"{"locations":[],"servers":[]}"#).is_err());
  }

  #[test]
  fn proxy_hosts_must_belong_to_nordvpn() {
    assert_eq!(
      normalize_proxy_host(" UK765.Proxy.NordVPN.com "),
      Some("uk765.proxy.nordvpn.com".to_string())
    );
    for rejected in [
      "",
      "proxy.nordvpn.com",
      ".proxy.nordvpn.com",
      "uk765.evil.com",
      "uk765.proxy.nordvpn.com.evil.com",
      "uk765/../proxy.nordvpn.com",
      "uk 765.proxy.nordvpn.com",
    ] {
      assert_eq!(normalize_proxy_host(rejected), None, "{rejected}");
    }
  }

  #[test]
  fn display_names_use_flag_location_and_server() {
    let selection = NordVpnImportServer {
      proxy_host: "uk765.proxy.nordvpn.com".to_string(),
      country_code: Some("gb".to_string()),
      city: Some("London".to_string()),
    };
    assert_eq!(
      proxy_display_name(&selection, "uk765.proxy.nordvpn.com"),
      "🇬🇧 · GB · London · NordVPN uk765"
    );
    let bare = NordVpnImportServer {
      proxy_host: "us1.proxy.nordvpn.com".to_string(),
      country_code: None,
      city: None,
    };
    assert_eq!(
      proxy_display_name(&bare, "us1.proxy.nordvpn.com"),
      "NordVPN us1"
    );
  }

  #[test]
  fn display_names_stay_unique() {
    let mut taken = HashSet::from(["nordvpn uk765".to_string()]);
    assert_eq!(
      unique_proxy_name("NordVPN uk765".to_string(), &mut taken),
      "NordVPN uk765 2"
    );
    assert_eq!(
      unique_proxy_name("NordVPN us1".to_string(), &mut taken),
      "NordVPN us1"
    );
  }

  #[test]
  fn account_output_parses_email_and_subscription() {
    let (email, active) = parse_account_output(
      "Account information\nEmail address: user@example.com\nSubscription: Active until Mar 18, 2027\n",
    );
    assert_eq!(email.as_deref(), Some("user@example.com"));
    assert_eq!(active, Some(true));
    let (_, active) = parse_account_output("Subscription: Inactive\n");
    assert_eq!(active, Some(false));
    assert_eq!(parse_account_output("no account"), (None, None));
  }

  #[test]
  fn credential_resolution_prefers_explicit_then_auto_detected() {
    let env = Some(("env-user".to_string(), "env-pass".to_string()));
    let saved = Some(("saved-user".to_string(), "saved-pass".to_string()));
    assert_eq!(
      resolve_credentials_with(
        Some(" user ".into()),
        Some(" pass ".into()),
        env.clone(),
        saved.clone()
      ),
      Ok(("user".to_string(), "pass".to_string()))
    );
    assert_eq!(
      resolve_credentials_with(None, None, env.clone(), saved.clone()),
      Ok(("env-user".to_string(), "env-pass".to_string()))
    );
    assert_eq!(
      resolve_credentials_with(None, None, None, saved),
      Ok(("saved-user".to_string(), "saved-pass".to_string()))
    );
    assert!(resolve_credentials_with(Some("only-user".into()), None, env, None).is_err());
    assert!(resolve_credentials_with(None, None, None, None).is_err());
  }

  #[test]
  fn credentials_are_read_from_existing_nordvpn_proxies() {
    let mut proxy = StoredProxy::new(
      "NordVPN test".to_string(),
      ProxySettings {
        proxy_type: NORDVPN_PROXY_TYPE.to_string(),
        host: "uk1.proxy.nordvpn.com".to_string(),
        port: NORDVPN_PROXY_PORT,
        username: Some("user".to_string()),
        password: Some("pass".to_string()),
        vless_uri: None,
      },
    );
    assert_eq!(
      credential_pair_from_proxies([&proxy].into_iter()),
      Some(("user".to_string(), "pass".to_string()))
    );
    proxy.proxy_settings.host = "example.com".to_string();
    assert_eq!(credential_pair_from_proxies([&proxy].into_iter()), None);
  }
}
