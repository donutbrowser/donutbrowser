//! JFT Server: accounts, organizations, roles, quotas, the profile registry,
//! audit, backups, the update feed and sync tokens for donut-sync.
//!
//! Licensed under AGPL-3.0. `/api/v1/version` links to the source code.

pub mod audit;
pub mod auth;
pub mod backup;
pub mod config;
pub mod db;
pub mod error;
pub mod metrics;
pub mod middleware;
pub mod quota;
pub mod ratelimit;
pub mod rbac;
pub mod routes;
pub mod telemetry;
pub mod util;

use std::net::SocketAddr;
use std::ops::Deref;
use std::sync::Arc;
use std::time::Duration;

use axum::Router;
use sqlx::PgPool;
use tokio::net::TcpListener;

use crate::auth::oidc::OidcClient;
use crate::auth::tokens::{AccessKeys, SyncSigner};
use crate::config::Config;
use crate::metrics::Metrics;
use crate::ratelimit::RateLimiter;

pub struct StateInner {
  pub config: Config,
  pub db: PgPool,
  pub access: AccessKeys,
  pub sync_signer: Option<SyncSigner>,
  pub metrics: Metrics,
  pub limiter: RateLimiter,
  pub oidc: Option<OidcClient>,
  /// Outgoing HTTP (OIDC provider, donut-sync status probe).
  pub http: reqwest::Client,
}

#[derive(Clone)]
pub struct AppState(Arc<StateInner>);

impl Deref for AppState {
  type Target = StateInner;
  fn deref(&self) -> &StateInner {
    &self.0
  }
}

impl AppState {
  pub fn new(config: Config, db: PgPool) -> anyhow::Result<Self> {
    let http = reqwest::Client::builder()
      .timeout(Duration::from_secs(15))
      .user_agent(concat!("jft-server/", env!("CARGO_PKG_VERSION")))
      .build()?;
    let sync_signer = config
      .sync_private_key_pem
      .as_deref()
      .map(SyncSigner::from_pem)
      .transpose()?;
    let oidc = config
      .oidc
      .clone()
      .map(|c| OidcClient::new(c, http.clone()));
    Ok(Self(Arc::new(StateInner {
      access: AccessKeys::new(&config.token_secret)?,
      sync_signer,
      metrics: Metrics::new()?,
      limiter: RateLimiter::default(),
      oidc,
      http,
      config,
      db,
    })))
  }
}

pub fn app(state: AppState) -> Router {
  routes::router(state)
}

/// Serves until `shutdown` resolves.
pub async fn serve(
  listener: TcpListener,
  state: AppState,
  shutdown: impl std::future::Future<Output = ()> + Send + 'static,
) -> std::io::Result<()> {
  let app = app(state);
  axum::serve(
    listener,
    app.into_make_service_with_connect_info::<SocketAddr>(),
  )
  .with_graceful_shutdown(shutdown)
  .await
}

/// Serves on a Unix socket until `shutdown` resolves. The client address is
/// then unknown unless a trusted proxy sends `X-Forwarded-For`.
#[cfg(unix)]
pub async fn serve_unix(
  listener: tokio::net::UnixListener,
  state: AppState,
  shutdown: impl std::future::Future<Output = ()> + Send + 'static,
) -> std::io::Result<()> {
  axum::serve(listener, app(state).into_make_service())
    .with_graceful_shutdown(shutdown)
    .await
}

/// Resolves on Ctrl-C or SIGTERM.
pub async fn shutdown_signal() {
  let ctrl_c = async {
    let _ = tokio::signal::ctrl_c().await;
  };
  #[cfg(unix)]
  let terminate = async {
    match tokio::signal::unix::signal(tokio::signal::unix::SignalKind::terminate()) {
      Ok(mut signal) => {
        signal.recv().await;
      }
      Err(_) => std::future::pending::<()>().await,
    }
  };
  #[cfg(not(unix))]
  let terminate = std::future::pending::<()>();
  tokio::select! {
    () = ctrl_c => {}
    () = terminate => {}
  }
}

/// Removes expired leases, sessions and sign-in states once a minute.
pub fn spawn_housekeeping(db: PgPool) {
  tokio::spawn(async move {
    let mut tick = tokio::time::interval(Duration::from_secs(60));
    loop {
      tick.tick().await;
      let result = sqlx::query(
        "WITH a AS (UPDATE profile_launches SET stopped_at = now(), stop_reason = 'expired' \
           WHERE stopped_at IS NULL AND expires_at <= now() RETURNING 1), \
         b AS (UPDATE task_runs SET finished_at = now(), status = 'expired' \
           WHERE finished_at IS NULL AND expires_at <= now() RETURNING 1), \
         c AS (DELETE FROM oidc_states WHERE expires_at <= now() RETURNING 1), \
         d AS (DELETE FROM sessions WHERE expires_at <= now() - interval '30 days' RETURNING 1) \
         SELECT (SELECT count(*) FROM a), (SELECT count(*) FROM b), (SELECT count(*) FROM c), (SELECT count(*) FROM d)",
      )
      .fetch_one(&db)
      .await;
      if let Err(error) = result {
        tracing::warn!(error = %error, "Housekeeping failed");
      }
    }
  });
}
