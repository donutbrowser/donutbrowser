//! Prometheus metrics. Request metrics are recorded as requests finish; the
//! gauges that describe the database are read when Prometheus scrapes.

use std::time::Duration;

use prometheus::{
  Encoder, HistogramOpts, HistogramVec, IntCounter, IntCounterVec, IntGauge, IntGaugeVec, Opts,
  Registry, TextEncoder,
};
use sqlx::PgPool;

pub struct Metrics {
  registry: Registry,
  requests: IntCounterVec,
  latency: HistogramVec,
  errors: IntCounterVec,
  pub rate_limited: IntCounter,
  pub audit_write_failures: IntCounter,
  pub logins: IntCounterVec,
  active_sessions: IntGauge,
  running_profiles: IntGauge,
  running_tasks: IntGauge,
  db_pool: IntGaugeVec,
  up_since: IntGauge,
}

impl Metrics {
  pub fn new() -> anyhow::Result<Self> {
    let registry = Registry::new_custom(Some("jft".to_string()), None)?;
    let requests = IntCounterVec::new(
      Opts::new(
        "http_requests_total",
        "HTTP requests by method, route and status",
      ),
      &["method", "route", "status"],
    )?;
    let latency = HistogramVec::new(
      HistogramOpts::new("http_request_duration_seconds", "HTTP request latency").buckets(vec![
        0.001, 0.0025, 0.005, 0.01, 0.025, 0.05, 0.1, 0.25, 0.5, 1.0, 2.5, 5.0, 10.0,
      ]),
      &["method", "route"],
    )?;
    let errors = IntCounterVec::new(
      Opts::new("http_errors_total", "HTTP responses with status 4xx or 5xx"),
      &["route", "class"],
    )?;
    let rate_limited = IntCounter::new("rate_limited_total", "Requests refused with 429")?;
    let audit_write_failures = IntCounter::new(
      "audit_write_failures_total",
      "Audit entries that could not be written",
    )?;
    let logins = IntCounterVec::new(
      Opts::new("logins_total", "Sign-in attempts by result"),
      &["result"],
    )?;
    let active_sessions = IntGauge::new("active_sessions", "Sessions neither revoked nor expired")?;
    let running_profiles = IntGauge::new("running_profiles", "Profiles with a live launch lease")?;
    let running_tasks = IntGauge::new("running_tasks", "Task runs with a live lease")?;
    let db_pool = IntGaugeVec::new(
      Opts::new("db_pool_connections", "Database pool connections by state"),
      &["state"],
    )?;
    let up_since = IntGauge::new("process_start_time_seconds", "Server start, unix seconds")?;
    up_since.set(chrono::Utc::now().timestamp());
    let build = IntGaugeVec::new(Opts::new("build_info", "Build information"), &["version"])?;
    build.with_label_values(&[env!("CARGO_PKG_VERSION")]).set(1);
    for collector in [
      Box::new(requests.clone()) as Box<dyn prometheus::core::Collector>,
      Box::new(latency.clone()),
      Box::new(errors.clone()),
      Box::new(rate_limited.clone()),
      Box::new(audit_write_failures.clone()),
      Box::new(logins.clone()),
      Box::new(active_sessions.clone()),
      Box::new(running_profiles.clone()),
      Box::new(running_tasks.clone()),
      Box::new(db_pool.clone()),
      Box::new(up_since.clone()),
      Box::new(build),
    ] {
      registry.register(collector)?;
    }
    Ok(Self {
      registry,
      requests,
      latency,
      errors,
      rate_limited,
      audit_write_failures,
      logins,
      active_sessions,
      running_profiles,
      running_tasks,
      db_pool,
      up_since,
    })
  }

  pub fn observe_request(&self, method: &str, route: &str, status: u16, elapsed: Duration) {
    self
      .requests
      .with_label_values(&[method, route, &status.to_string()])
      .inc();
    self
      .latency
      .with_label_values(&[method, route])
      .observe(elapsed.as_secs_f64());
    if status >= 400 {
      let class = if status >= 500 { "5xx" } else { "4xx" };
      self.errors.with_label_values(&[route, class]).inc();
    }
    if status == 429 {
      self.rate_limited.inc();
    }
  }

  /// Refreshes the database gauges and renders the text exposition format.
  pub async fn render(&self, db: &PgPool) -> anyhow::Result<String> {
    self
      .db_pool
      .with_label_values(&["total"])
      .set(i64::from(db.size()));
    self
      .db_pool
      .with_label_values(&["idle"])
      .set(db.num_idle() as i64);
    let counts: Result<(i64, i64, i64), sqlx::Error> = sqlx::query_as(
      "SELECT \
         (SELECT count(*) FROM sessions WHERE revoked_at IS NULL AND expires_at > now()), \
         (SELECT count(*) FROM profile_launches WHERE stopped_at IS NULL AND expires_at > now()), \
         (SELECT count(*) FROM task_runs WHERE finished_at IS NULL AND expires_at > now())",
    )
    .fetch_one(db)
    .await;
    match counts {
      Ok((sessions, profiles, tasks)) => {
        self.active_sessions.set(sessions);
        self.running_profiles.set(profiles);
        self.running_tasks.set(tasks);
      }
      Err(error) => tracing::warn!(error = %error, "Metrics database gauges not refreshed"),
    }
    let _ = &self.up_since;
    let mut buffer = Vec::new();
    TextEncoder::new().encode(&self.registry.gather(), &mut buffer)?;
    Ok(String::from_utf8(buffer)?)
  }
}
