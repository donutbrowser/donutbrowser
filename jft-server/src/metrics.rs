//! Prometheus metrics. Request metrics are recorded as requests finish; the
//! gauges that describe the database are read when Prometheus scrapes.

use std::collections::HashMap;
use std::sync::Mutex;
use std::time::Duration;

use chrono::{DateTime, Utc};
use prometheus::{
  Encoder, HistogramOpts, HistogramVec, IntCounter, IntCounterVec, IntGauge, IntGaugeVec, Opts,
  Registry, TextEncoder,
};
use serde::Serialize;
use sqlx::PgPool;
use utoipa::ToSchema;

/// Latency buckets (seconds), shared by the Prometheus histogram and the JSON snapshot.
const LATENCY_BUCKETS: [f64; 13] = [
  0.001, 0.0025, 0.005, 0.01, 0.025, 0.05, 0.1, 0.25, 0.5, 1.0, 2.5, 5.0, 10.0,
];

#[derive(Default, Clone)]
struct RouteTotals {
  requests: u64,
  client_errors: u64,
  server_errors: u64,
  seconds: f64,
}

/// What `/api/v1/system/metrics` reports, kept beside the Prometheus series.
#[derive(Default)]
struct Totals {
  routes: HashMap<(String, String), RouteTotals>,
  /// Per bucket of `LATENCY_BUCKETS`, plus one for slower requests.
  latency: [u64; LATENCY_BUCKETS.len() + 1],
  logins: HashMap<String, u64>,
}

#[derive(Serialize, ToSchema)]
pub struct RouteStats {
  pub method: String,
  /// The route template, e.g. `/api/v1/orgs/{org_id}/users`.
  pub route: String,
  pub requests: u64,
  pub client_errors: u64,
  pub server_errors: u64,
  pub mean_ms: f64,
}

#[derive(Serialize, ToSchema)]
pub struct LatencySummary {
  pub count: u64,
  pub mean_ms: Option<f64>,
  /// Upper bound of the histogram bucket holding the percentile; `null` when
  /// no requests yet or slower than the last bucket (10 s).
  pub p50_upper_ms: Option<f64>,
  pub p95_upper_ms: Option<f64>,
  pub p99_upper_ms: Option<f64>,
}

#[derive(Serialize, ToSchema)]
pub struct LoginCounts {
  pub success: u64,
  pub failure: u64,
  pub locked: u64,
}

#[derive(Serialize, ToSchema)]
pub struct PoolStats {
  pub size: u32,
  pub idle: u32,
  pub max: u32,
}

/// Counters since the process started (they reset on restart), and gauges read now.
#[derive(Serialize, ToSchema)]
pub struct MetricsSnapshot {
  pub started_at: DateTime<Utc>,
  pub uptime_secs: i64,
  pub requests_total: u64,
  pub client_errors_total: u64,
  pub server_errors_total: u64,
  pub rate_limited_total: u64,
  pub audit_write_failures_total: u64,
  pub logins: LoginCounts,
  pub active_sessions: i64,
  pub running_profiles: i64,
  pub running_tasks: i64,
  pub db_pool: PoolStats,
  pub latency: LatencySummary,
  /// The 30 busiest routes.
  pub routes: Vec<RouteStats>,
}

fn upper_bound_ms(latency: &[u64], count: u64, quantile: f64) -> Option<f64> {
  if count == 0 {
    return None;
  }
  let target = (quantile * count as f64).ceil().max(1.0) as u64;
  let mut seen = 0;
  for (index, bucket) in latency.iter().enumerate() {
    seen += bucket;
    if seen >= target {
      return LATENCY_BUCKETS.get(index).map(|s| s * 1000.0);
    }
  }
  None
}

pub struct Metrics {
  registry: Registry,
  requests: IntCounterVec,
  latency: HistogramVec,
  errors: IntCounterVec,
  pub rate_limited: IntCounter,
  pub audit_write_failures: IntCounter,
  logins: IntCounterVec,
  active_sessions: IntGauge,
  running_profiles: IntGauge,
  running_tasks: IntGauge,
  db_pool: IntGaugeVec,
  up_since: IntGauge,
  started_at: DateTime<Utc>,
  totals: Mutex<Totals>,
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
      HistogramOpts::new("http_request_duration_seconds", "HTTP request latency")
        .buckets(LATENCY_BUCKETS.to_vec()),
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
    let started_at = Utc::now();
    let up_since = IntGauge::new("process_start_time_seconds", "Server start, unix seconds")?;
    up_since.set(started_at.timestamp());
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
      started_at,
      totals: Mutex::new(Totals::default()),
    })
  }

  pub fn started_at(&self) -> DateTime<Utc> {
    self.started_at
  }

  pub fn login(&self, result: &str) {
    self.logins.with_label_values(&[result]).inc();
    if let Ok(mut totals) = self.totals.lock() {
      *totals.logins.entry(result.to_string()).or_default() += 1;
    }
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
    let seconds = elapsed.as_secs_f64();
    if let Ok(mut totals) = self.totals.lock() {
      let route_totals = totals
        .routes
        .entry((method.to_string(), route.to_string()))
        .or_default();
      route_totals.requests += 1;
      route_totals.seconds += seconds;
      match status {
        400..=499 => route_totals.client_errors += 1,
        500.. => route_totals.server_errors += 1,
        _ => {}
      }
      let bucket = LATENCY_BUCKETS
        .iter()
        .position(|upper| seconds <= *upper)
        .unwrap_or(LATENCY_BUCKETS.len());
      totals.latency[bucket] += 1;
    }
  }

  /// The JSON view for the admin panel.
  pub async fn snapshot(&self, db: &PgPool, max_connections: u32) -> MetricsSnapshot {
    self.refresh_gauges(db).await;
    let (mut routes, latency, logins) = match self.totals.lock() {
      Ok(totals) => (
        totals
          .routes
          .iter()
          .map(|((method, route), t)| RouteStats {
            method: method.clone(),
            route: route.clone(),
            requests: t.requests,
            client_errors: t.client_errors,
            server_errors: t.server_errors,
            mean_ms: if t.requests == 0 {
              0.0
            } else {
              t.seconds * 1000.0 / t.requests as f64
            },
          })
          .collect::<Vec<_>>(),
        totals.latency,
        totals.logins.clone(),
      ),
      Err(_) => (Vec::new(), [0; LATENCY_BUCKETS.len() + 1], HashMap::new()),
    };
    let requests_total = routes.iter().map(|r| r.requests).sum();
    let client_errors_total = routes.iter().map(|r| r.client_errors).sum();
    let server_errors_total = routes.iter().map(|r| r.server_errors).sum();
    let total_ms: f64 = routes.iter().map(|r| r.mean_ms * r.requests as f64).sum();
    routes.sort_by(|a, b| b.requests.cmp(&a.requests).then(a.route.cmp(&b.route)));
    routes.truncate(30);
    let count: u64 = latency.iter().sum();
    let now = Utc::now();
    MetricsSnapshot {
      started_at: self.started_at,
      uptime_secs: (now - self.started_at).num_seconds(),
      requests_total,
      client_errors_total,
      server_errors_total,
      rate_limited_total: self.rate_limited.get(),
      audit_write_failures_total: self.audit_write_failures.get(),
      logins: LoginCounts {
        success: logins.get("success").copied().unwrap_or(0),
        failure: logins.get("failure").copied().unwrap_or(0),
        locked: logins.get("locked").copied().unwrap_or(0),
      },
      active_sessions: self.active_sessions.get(),
      running_profiles: self.running_profiles.get(),
      running_tasks: self.running_tasks.get(),
      db_pool: PoolStats {
        size: db.size(),
        idle: db.num_idle() as u32,
        max: max_connections,
      },
      latency: LatencySummary {
        count,
        mean_ms: (count > 0).then(|| total_ms / count as f64),
        p50_upper_ms: upper_bound_ms(&latency, count, 0.50),
        p95_upper_ms: upper_bound_ms(&latency, count, 0.95),
        p99_upper_ms: upper_bound_ms(&latency, count, 0.99),
      },
      routes,
    }
  }

  /// Refreshes the database gauges and renders the text exposition format.
  pub async fn render(&self, db: &PgPool) -> anyhow::Result<String> {
    self.refresh_gauges(db).await;
    let _ = &self.up_since;
    let mut buffer = Vec::new();
    TextEncoder::new().encode(&self.registry.gather(), &mut buffer)?;
    Ok(String::from_utf8(buffer)?)
  }

  async fn refresh_gauges(&self, db: &PgPool) {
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
  }
}

#[cfg(test)]
mod tests {
  use super::*;

  #[test]
  fn percentiles_come_from_bucket_upper_bounds() {
    let mut latency = [0u64; LATENCY_BUCKETS.len() + 1];
    assert_eq!(upper_bound_ms(&latency, 0, 0.5), None);
    latency[0] = 90; // <= 1 ms
    latency[3] = 9; // <= 10 ms
    latency[LATENCY_BUCKETS.len()] = 1; // slower than 10 s
    assert_eq!(upper_bound_ms(&latency, 100, 0.50), Some(1.0));
    assert_eq!(upper_bound_ms(&latency, 100, 0.95), Some(10.0));
    assert_eq!(upper_bound_ms(&latency, 100, 0.99), Some(10.0));
    assert_eq!(upper_bound_ms(&latency, 100, 1.0), None);
  }

  #[test]
  fn requests_are_totalled_per_route() {
    let metrics = Metrics::new().unwrap();
    metrics.observe_request("GET", "/a", 200, Duration::from_millis(2));
    metrics.observe_request("GET", "/a", 404, Duration::from_millis(4));
    metrics.observe_request("POST", "/b", 500, Duration::from_millis(30));
    metrics.login("success");
    let totals = metrics.totals.lock().unwrap();
    let a = &totals.routes[&("GET".to_string(), "/a".to_string())];
    assert_eq!((a.requests, a.client_errors, a.server_errors), (2, 1, 0));
    let b = &totals.routes[&("POST".to_string(), "/b".to_string())];
    assert_eq!(b.server_errors, 1);
    assert_eq!(totals.latency.iter().sum::<u64>(), 3);
    assert_eq!(totals.logins["success"], 1);
  }
}
