//! The connection pool and the embedded migrations.

use std::time::Duration;

use sqlx::PgPool;
use sqlx::postgres::PgPoolOptions;

pub static MIGRATOR: sqlx::migrate::Migrator = sqlx::migrate!("./migrations");

pub async fn connect(url: &str, max_connections: u32) -> anyhow::Result<PgPool> {
  let pool = PgPoolOptions::new()
    .max_connections(max_connections)
    .min_connections(1)
    .acquire_timeout(Duration::from_secs(5))
    .idle_timeout(Duration::from_secs(600))
    .connect(url)
    .await?;
  Ok(pool)
}

/// Connects, retrying while the database starts (containers start together).
pub async fn connect_with_retry(
  url: &str,
  max_connections: u32,
  attempts: u32,
) -> anyhow::Result<PgPool> {
  let mut last = None;
  for attempt in 1..=attempts.max(1) {
    match connect(url, max_connections).await {
      Ok(pool) => return Ok(pool),
      Err(error) => {
        tracing::warn!(attempt, error = %error, "Database not reachable yet");
        last = Some(error);
        tokio::time::sleep(Duration::from_secs(2)).await;
      }
    }
  }
  Err(last.unwrap_or_else(|| anyhow::anyhow!("database not reachable")))
}

pub async fn migrate(pool: &PgPool) -> anyhow::Result<()> {
  MIGRATOR.run(pool).await?;
  Ok(())
}
