//! Server-wide views for the admin panel: component status, a JSON metrics
//! snapshot and the effective (non-secret) configuration. Super Administrators
//! only (`server.manage`): they describe the whole server.

use std::time::{Duration, Instant};

use axum::Json;
use axum::extract::State;
use chrono::{DateTime, Utc};
use serde::Serialize;
use utoipa::ToSchema;

use crate::AppState;
use crate::auth::Principal;
use crate::config::SyncNamespaceMode;
use crate::error::AppResult;
use crate::metrics::MetricsSnapshot;
use crate::rbac::Permission;

fn require_server_manage(principal: &Principal) -> AppResult<()> {
  principal.require_super_admin()?;
  principal.require(Permission::ServerManage)
}

#[derive(Serialize, ToSchema, Debug)]
pub struct ComponentStatus {
  /// api, database, migrations, sync_tokens, sync_backend, donut_sync, oidc, backups.
  pub name: &'static str,
  /// ok, degraded, down or disabled (not configured).
  pub status: &'static str,
  pub latency_ms: Option<u64>,
  pub detail: Option<String>,
}

impl ComponentStatus {
  fn new(name: &'static str, status: &'static str, detail: Option<String>) -> Self {
    Self {
      name,
      status,
      latency_ms: None,
      detail,
    }
  }
}

#[derive(Serialize, ToSchema)]
pub struct SystemStatus {
  pub version: &'static str,
  pub commit: Option<&'static str>,
  pub started_at: DateTime<Utc>,
  pub uptime_secs: i64,
  /// ok when every configured component is ok, otherwise degraded.
  pub overall: &'static str,
  pub components: Vec<ComponentStatus>,
}

async fn database_status(state: &AppState) -> (ComponentStatus, ComponentStatus) {
  let started = Instant::now();
  let migrations: Result<(i64,), _> =
    sqlx::query_as("SELECT count(*) FROM _sqlx_migrations WHERE success")
      .fetch_one(&state.db)
      .await;
  let latency = started.elapsed().as_millis() as u64;
  let expected = crate::db::MIGRATOR.iter().count() as i64;
  match migrations {
    Ok((applied,)) => (
      ComponentStatus {
        latency_ms: Some(latency),
        ..ComponentStatus::new("database", "ok", None)
      },
      ComponentStatus::new(
        "migrations",
        if applied >= expected {
          "ok"
        } else {
          "degraded"
        },
        Some(format!("{applied}/{expected}")),
      ),
    ),
    Err(error) => {
      tracing::warn!(error = %error, "Status: database unreachable");
      (
        ComponentStatus {
          latency_ms: Some(latency),
          ..ComponentStatus::new("database", "down", Some("unreachable".to_string()))
        },
        ComponentStatus::new("migrations", "down", None),
      )
    }
  }
}

/// Asks donut-sync's readiness endpoint at its public address.
async fn donut_sync_status(state: &AppState) -> ComponentStatus {
  let Some(base) = state.config.sync_public_url.as_deref() else {
    return ComponentStatus::new("donut_sync", "disabled", None);
  };
  let url = format!("{}/readyz", base.trim_end_matches('/'));
  let started = Instant::now();
  let result = state
    .http
    .get(&url)
    .timeout(Duration::from_secs(3))
    .send()
    .await;
  let latency_ms = Some(started.elapsed().as_millis() as u64);
  let (status, detail) = match result {
    Ok(response) if response.status().is_success() => ("ok", None),
    Ok(response) => ("down", Some(format!("HTTP {}", response.status().as_u16()))),
    Err(error) if error.is_timeout() => ("down", Some("timed out".to_string())),
    Err(error) if error.is_connect() => ("down", Some("connection failed".to_string())),
    Err(_) => ("down", Some("request failed".to_string())),
  };
  ComponentStatus {
    latency_ms,
    ..ComponentStatus::new("donut_sync", status, detail)
  }
}

async fn backups_status(state: &AppState) -> ComponentStatus {
  let dir = &state.config.backup_dir;
  let dir_ok = match tokio::fs::metadata(dir).await {
    Ok(meta) => meta.is_dir() && !meta.permissions().readonly(),
    // Created on the first backup.
    Err(error) => error.kind() == std::io::ErrorKind::NotFound,
  };
  let pg_dump = tokio::process::Command::new(&state.config.pg_dump_path)
    .arg("--version")
    .output()
    .await;
  match (dir_ok, pg_dump) {
    (true, Ok(out)) if out.status.success() => ComponentStatus::new(
      "backups",
      "ok",
      Some(String::from_utf8_lossy(&out.stdout).trim().to_string()),
    ),
    (false, _) => ComponentStatus::new(
      "backups",
      "degraded",
      Some("the backup directory is not writable".to_string()),
    ),
    _ => ComponentStatus::new(
      "backups",
      "degraded",
      Some("pg_dump is not available".to_string()),
    ),
  }
}

#[utoipa::path(get, path = "/api/v1/system/status", tag = "system", security(("bearer" = [])),
  responses((status = 200, body = SystemStatus), (status = 403, body = crate::error::ErrorBody)))]
pub async fn status(
  State(state): State<AppState>,
  principal: Principal,
) -> AppResult<Json<SystemStatus>> {
  require_server_manage(&principal)?;
  let (database, migrations) = database_status(&state).await;
  let (donut_sync, backups) = tokio::join!(donut_sync_status(&state), backups_status(&state));
  let enabled = |name, on: bool, detail: Option<String>| {
    ComponentStatus::new(name, if on { "ok" } else { "disabled" }, detail)
  };
  let components = vec![
    ComponentStatus::new("api", "ok", None),
    database,
    migrations,
    enabled("sync_tokens", state.sync_signer.is_some(), None),
    enabled(
      "sync_backend",
      state.config.sync_backend_key.is_some(),
      None,
    ),
    donut_sync,
    enabled(
      "oidc",
      state.config.oidc.is_some(),
      state.config.oidc.as_ref().map(|o| o.issuer.clone()),
    ),
    backups,
  ];
  let overall = if components
    .iter()
    .all(|c| matches!(c.status, "ok" | "disabled"))
  {
    "ok"
  } else {
    "degraded"
  };
  let started_at = state.metrics.started_at();
  Ok(Json(SystemStatus {
    version: env!("CARGO_PKG_VERSION"),
    commit: option_env!("JFT_GIT_COMMIT"),
    started_at,
    uptime_secs: (Utc::now() - started_at).num_seconds(),
    overall,
    components,
  }))
}

#[utoipa::path(get, path = "/api/v1/system/metrics", tag = "system", security(("bearer" = [])),
  responses((status = 200, description = "Counters since the process started and current gauges", body = MetricsSnapshot),
            (status = 403, body = crate::error::ErrorBody)))]
pub async fn metrics(
  State(state): State<AppState>,
  principal: Principal,
) -> AppResult<Json<MetricsSnapshot>> {
  require_server_manage(&principal)?;
  Ok(Json(
    state
      .metrics
      .snapshot(&state.db, state.config.database_max_connections)
      .await,
  ))
}

#[derive(Serialize, ToSchema)]
pub struct SyncSettings {
  pub tokens_enabled: bool,
  pub public_url: Option<String>,
  pub backend_key_set: bool,
  /// team-scope or token.
  pub namespace_mode: &'static str,
  pub token_ttl_secs: u64,
  pub token_max_ttl_secs: u64,
}

#[derive(Serialize, ToSchema)]
pub struct OidcSettings {
  pub issuer: String,
  pub client_id: String,
  pub client_secret_set: bool,
  pub redirect_uri: String,
  pub scopes: String,
  pub link_by_email: bool,
}

#[derive(Serialize, ToSchema)]
pub struct BackupSettings {
  pub dir: String,
  pub pg_dump: String,
  pub pg_restore: String,
}

/// The effective configuration, without secrets. It comes from the
/// environment (`JFT_*`), so it is changed there and applied on restart.
#[derive(Serialize, ToSchema)]
pub struct ServerSettings {
  pub listen: String,
  pub public_url: Option<String>,
  pub source_url: String,
  pub auto_migrate: bool,
  pub database_max_connections: u32,
  pub access_token_ttl_secs: u64,
  pub session_ttl_secs: u64,
  pub trust_proxy_headers: bool,
  pub metrics_token_set: bool,
  pub rate_limit_per_hour: u64,
  pub public_rate_limit_per_minute: u64,
  pub login_rate_limit_per_15min: u64,
  pub lease_ttl_secs: u64,
  pub sync: SyncSettings,
  /// `null`: OIDC is off.
  pub oidc: Option<OidcSettings>,
  pub backups: BackupSettings,
}

#[utoipa::path(get, path = "/api/v1/system/settings", tag = "system", security(("bearer" = [])),
  responses((status = 200, body = ServerSettings), (status = 403, body = crate::error::ErrorBody)))]
pub async fn settings(
  State(state): State<AppState>,
  principal: Principal,
) -> AppResult<Json<ServerSettings>> {
  require_server_manage(&principal)?;
  let c = &state.config;
  Ok(Json(ServerSettings {
    listen: match &c.listen_unix {
      Some(path) => format!("unix:{}", path.display()),
      None => c.listen_addr.to_string(),
    },
    public_url: c.public_url.clone(),
    source_url: c.source_url.clone(),
    auto_migrate: c.auto_migrate,
    database_max_connections: c.database_max_connections,
    access_token_ttl_secs: c.access_token_ttl.as_secs(),
    session_ttl_secs: c.session_ttl.as_secs(),
    trust_proxy_headers: c.trust_proxy_headers,
    metrics_token_set: c.metrics_token.is_some(),
    rate_limit_per_hour: c.default_rate_limit_per_hour,
    public_rate_limit_per_minute: c.public_rate_limit_per_minute,
    login_rate_limit_per_15min: c.login_rate_limit_per_15min,
    lease_ttl_secs: c.lease_ttl.as_secs(),
    sync: SyncSettings {
      tokens_enabled: state.sync_signer.is_some(),
      public_url: c.sync_public_url.clone(),
      backend_key_set: c.sync_backend_key.is_some(),
      namespace_mode: match c.sync_namespace_mode {
        SyncNamespaceMode::TeamScope => "team-scope",
        SyncNamespaceMode::Token => "token",
      },
      token_ttl_secs: c.sync_token_ttl.as_secs(),
      token_max_ttl_secs: c.sync_token_max_ttl.as_secs(),
    },
    oidc: c.oidc.as_ref().map(|o| OidcSettings {
      issuer: o.issuer.clone(),
      client_id: o.client_id.clone(),
      client_secret_set: o.client_secret.is_some(),
      redirect_uri: o.redirect_uri.clone(),
      scopes: o.scopes.clone(),
      link_by_email: o.link_by_email,
    }),
    backups: BackupSettings {
      dir: c.backup_dir.display().to_string(),
      pg_dump: c.pg_dump_path.clone(),
      pg_restore: c.pg_restore_path.clone(),
    },
  }))
}
