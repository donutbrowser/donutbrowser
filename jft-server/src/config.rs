//! Settings come from the environment. Every secret can also be read from a
//! file named by `<NAME>_FILE` (Docker secrets), which wins over the plain
//! variable. Nothing secret has a default.

use std::net::SocketAddr;
use std::path::PathBuf;
use std::time::Duration;

use anyhow::{Context, bail};

pub const DEFAULT_SOURCE_URL: &str = "https://github.com/JFT-git/donutbrowser";

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SyncNamespaceMode {
  /// donut-sync asks this server for the team scope (BACKEND_INTERNAL_URL):
  /// roles, group limits and revocation apply within donut-sync's cache time.
  TeamScope,
  /// The token itself names the organization's namespace; no roles in donut-sync.
  Token,
}

#[derive(Clone, Debug)]
pub struct OidcConfig {
  pub issuer: String,
  pub client_id: String,
  pub client_secret: Option<String>,
  pub redirect_uri: String,
  pub scopes: String,
  pub link_by_email: bool,
}

#[derive(Clone)]
pub struct Config {
  pub listen_addr: SocketAddr,
  /// `JFT_LISTEN_ADDR=unix:/path`: a Unix socket instead of TCP.
  pub listen_unix: Option<PathBuf>,
  pub database_url: String,
  pub database_max_connections: u32,
  pub auto_migrate: bool,
  pub token_secret: Vec<u8>,
  pub access_token_ttl: Duration,
  pub session_ttl: Duration,
  pub public_url: Option<String>,
  pub source_url: String,
  pub trust_proxy_headers: bool,
  pub metrics_token: Option<String>,
  pub default_rate_limit_per_hour: u64,
  pub public_rate_limit_per_minute: u64,
  pub login_rate_limit_per_15min: u64,
  pub lease_ttl: Duration,
  pub sync_private_key_pem: Option<String>,
  pub sync_token_ttl: Duration,
  pub sync_token_max_ttl: Duration,
  pub sync_public_url: Option<String>,
  pub sync_backend_key: Option<String>,
  pub sync_namespace_mode: SyncNamespaceMode,
  pub oidc: Option<OidcConfig>,
  pub backup_dir: PathBuf,
  pub pg_dump_path: String,
  pub pg_restore_path: String,
}

impl std::fmt::Debug for Config {
  fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
    f.debug_struct("Config")
      .field("listen_addr", &self.listen_addr)
      .field("auto_migrate", &self.auto_migrate)
      .field("public_url", &self.public_url)
      .field("sync_namespace_mode", &self.sync_namespace_mode)
      .field("oidc", &self.oidc.as_ref().map(|o| &o.issuer))
      .finish_non_exhaustive()
  }
}

fn var(name: &str) -> Option<String> {
  std::env::var(name)
    .ok()
    .map(|v| v.trim().to_string())
    .filter(|v| !v.is_empty())
}

/// A secret from `<NAME>_FILE` or `<NAME>`. An empty file counts as unset, so
/// a deployment can mount the same (empty) file for an unused optional secret.
pub fn secret(name: &str) -> anyhow::Result<Option<String>> {
  if let Some(path) = var(&format!("{name}_FILE")) {
    let value = std::fs::read_to_string(&path).with_context(|| format!("reading {name}_FILE"))?;
    let value = value.trim().to_string();
    return Ok((!value.is_empty()).then_some(value));
  }
  Ok(var(name))
}

fn parse<T: std::str::FromStr>(name: &str, default: T) -> anyhow::Result<T> {
  match var(name) {
    None => Ok(default),
    Some(v) => v
      .parse()
      .map_err(|_| anyhow::anyhow!("{name} has an invalid value: {v}")),
  }
}

fn flag(name: &str, default: bool) -> anyhow::Result<bool> {
  match var(name).as_deref() {
    None => Ok(default),
    Some("1" | "true" | "yes" | "on") => Ok(true),
    Some("0" | "false" | "no" | "off") => Ok(false),
    Some(other) => bail!("{name} must be true or false, not {other}"),
  }
}

fn secs(name: &str, default: u64) -> anyhow::Result<Duration> {
  let value: u64 = parse(name, default)?;
  if value == 0 {
    bail!("{name} must be greater than zero");
  }
  Ok(Duration::from_secs(value))
}

const PLACEHOLDERS: [&str; 3] = ["change-me", "CHANGE_ME", "changeme"];

impl Config {
  /// Only what the database tools (migrate, create-admin, backup) need.
  pub fn database_url() -> anyhow::Result<String> {
    secret("DATABASE_URL")?.context("DATABASE_URL (or DATABASE_URL_FILE) is required")
  }

  pub fn from_env() -> anyhow::Result<Self> {
    let token_secret = secret("JFT_TOKEN_SECRET")?.context(
      "JFT_TOKEN_SECRET (or JFT_TOKEN_SECRET_FILE) is required: e.g. `openssl rand -hex 32`",
    )?;
    if token_secret.len() < 32 || PLACEHOLDERS.iter().any(|p| token_secret.contains(p)) {
      bail!("JFT_TOKEN_SECRET must be a random value of at least 32 characters");
    }
    let sync_backend_key = secret("JFT_SYNC_BACKEND_KEY")?;
    if let Some(key) = &sync_backend_key
      && key.len() < 24
    {
      bail!("JFT_SYNC_BACKEND_KEY must be at least 24 characters");
    }
    let sync_namespace_mode = match var("JFT_SYNC_NAMESPACE_MODE").as_deref() {
      None | Some("team-scope") => SyncNamespaceMode::TeamScope,
      Some("token") => SyncNamespaceMode::Token,
      Some(other) => bail!("JFT_SYNC_NAMESPACE_MODE must be team-scope or token, not {other}"),
    };
    let oidc = match var("JFT_OIDC_ISSUER") {
      None => None,
      Some(issuer) => Some(OidcConfig {
        issuer: issuer.trim_end_matches('/').to_string(),
        client_id: var("JFT_OIDC_CLIENT_ID")
          .context("JFT_OIDC_CLIENT_ID is required with JFT_OIDC_ISSUER")?,
        client_secret: secret("JFT_OIDC_CLIENT_SECRET")?,
        redirect_uri: var("JFT_OIDC_REDIRECT_URI")
          .context("JFT_OIDC_REDIRECT_URI is required with JFT_OIDC_ISSUER")?,
        scopes: var("JFT_OIDC_SCOPES").unwrap_or_else(|| "openid email profile".to_string()),
        link_by_email: flag("JFT_OIDC_LINK_BY_EMAIL", true)?,
      }),
    };
    let sync_token_ttl = secs("JFT_SYNC_TOKEN_TTL_SECS", 30 * 24 * 3600)?;
    let sync_token_max_ttl = secs("JFT_SYNC_TOKEN_MAX_TTL_SECS", 90 * 24 * 3600)?;
    if sync_token_ttl > sync_token_max_ttl {
      bail!("JFT_SYNC_TOKEN_TTL_SECS must not exceed JFT_SYNC_TOKEN_MAX_TTL_SECS");
    }
    let listen = var("JFT_LISTEN_ADDR").unwrap_or_else(|| "0.0.0.0:8080".to_string());
    let (listen_addr, listen_unix) = match listen.strip_prefix("unix:") {
      Some(path) if !path.is_empty() => ("127.0.0.1:0".parse()?, Some(PathBuf::from(path))),
      Some(_) => bail!("JFT_LISTEN_ADDR=unix: needs a socket path"),
      None => (
        listen
          .parse()
          .map_err(|_| anyhow::anyhow!("JFT_LISTEN_ADDR has an invalid value: {listen}"))?,
        None,
      ),
    };
    Ok(Self {
      listen_addr,
      listen_unix,
      database_url: Self::database_url()?,
      database_max_connections: parse("JFT_DATABASE_MAX_CONNECTIONS", 20)?,
      auto_migrate: flag("JFT_AUTO_MIGRATE", true)?,
      token_secret: token_secret.into_bytes(),
      access_token_ttl: secs("JFT_ACCESS_TOKEN_TTL_SECS", 900)?,
      session_ttl: secs("JFT_SESSION_TTL_SECS", 30 * 24 * 3600)?,
      public_url: var("JFT_PUBLIC_URL").map(|u| u.trim_end_matches('/').to_string()),
      source_url: var("JFT_SOURCE_URL").unwrap_or_else(|| DEFAULT_SOURCE_URL.to_string()),
      trust_proxy_headers: flag("JFT_TRUST_PROXY_HEADERS", false)?,
      metrics_token: secret("JFT_METRICS_TOKEN")?,
      default_rate_limit_per_hour: parse("JFT_RATE_LIMIT_PER_HOUR", 36_000)?,
      public_rate_limit_per_minute: parse("JFT_PUBLIC_RATE_LIMIT_PER_MINUTE", 120)?,
      login_rate_limit_per_15min: parse("JFT_LOGIN_RATE_LIMIT_PER_15MIN", 20)?,
      lease_ttl: secs("JFT_LEASE_TTL_SECS", 120)?,
      sync_private_key_pem: secret("JFT_SYNC_JWT_PRIVATE_KEY")?.map(|k| k.replace("\\n", "\n")),
      sync_token_ttl,
      sync_token_max_ttl,
      sync_public_url: var("JFT_SYNC_PUBLIC_URL"),
      sync_backend_key,
      sync_namespace_mode,
      oidc,
      backup_dir: PathBuf::from(var("JFT_BACKUP_DIR").unwrap_or_else(|| "./backups".to_string())),
      pg_dump_path: var("JFT_PG_DUMP").unwrap_or_else(|| "pg_dump".to_string()),
      pg_restore_path: var("JFT_PG_RESTORE").unwrap_or_else(|| "pg_restore".to_string()),
    })
  }
}
