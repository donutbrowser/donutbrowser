//! Statistics and report exports (JSON, CSV, HTML). The run model has no
//! field for a cookie value, a filled-in value or a URL query, so nothing
//! here can export one; the tests below check that end to end.

use super::model::{ObservedCookie, RunStatus, SessionRun, StepStatus};
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct SessionStats {
  pub total_tasks: usize,
  pub active_tasks: usize,
  pub running_jobs: usize,
  pub queued_jobs: usize,
  pub completed_runs: usize,
  pub passed_runs: usize,
  pub failed_runs: usize,
  pub error_runs: usize,
  pub average_duration_ms: Option<u64>,
  pub passed_checks: usize,
  pub failed_checks: usize,
  pub violations: usize,
}

pub fn stats(total_tasks: usize, active_tasks: usize, runs: &[SessionRun]) -> SessionStats {
  let mut out = SessionStats {
    total_tasks,
    active_tasks,
    ..Default::default()
  };
  let mut durations = Vec::new();
  for run in runs {
    match run.status {
      RunStatus::Running | RunStatus::Paused => out.running_jobs += 1,
      RunStatus::Queued => out.queued_jobs += 1,
      status => {
        out.completed_runs += 1;
        match status {
          RunStatus::Passed => out.passed_runs += 1,
          RunStatus::Failed => out.failed_runs += 1,
          RunStatus::Error | RunStatus::TimedOut => out.error_runs += 1,
          _ => {}
        }
        if let Some(ms) = run.duration_ms() {
          durations.push(ms);
        }
      }
    }
    let (passed, failed) = run.check_counts();
    out.passed_checks += passed;
    out.failed_checks += failed;
    out.violations += run.violation_count();
  }
  if !durations.is_empty() {
    out.average_duration_ms = Some(durations.iter().sum::<u64>() / durations.len() as u64);
  }
  out
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ReportFormat {
  Json,
  Csv,
  Html,
}

fn iso(ms: Option<u64>) -> String {
  ms.and_then(|ms| chrono::DateTime::from_timestamp_millis(ms as i64))
    .map(|at| at.to_rfc3339_opts(chrono::SecondsFormat::Secs, true))
    .unwrap_or_default()
}

fn cookie_summary(cookie: &ObservedCookie) -> String {
  let mut parts = vec![
    cookie.name.clone(),
    format!("domain={}", cookie.domain),
    format!("path={}", cookie.path),
    format!("secure={}", cookie.secure),
    format!("httponly={}", cookie.http_only),
    format!("samesite={}", cookie.same_site.as_str()),
  ];
  match cookie.expires_in_secs {
    Some(secs) if !cookie.session => parts.push(format!("expires_in={secs}s")),
    _ => parts.push("session".into()),
  }
  if let Some(visible) = cookie.js_visible {
    parts.push(format!("js_visible={visible}"));
  }
  parts.join(" ")
}

/// A CSV field, quoted when needed, and with a leading formula character
/// neutralised so a spreadsheet does not run it.
fn csv_field(value: &str) -> String {
  let value = if value.starts_with(['=', '+', '-', '@', '\t', '\r']) {
    format!("'{value}")
  } else {
    value.to_string()
  };
  if value.contains([',', '"', '\n', '\r']) {
    format!("\"{}\"", value.replace('"', "\"\""))
  } else {
    value
  }
}

fn escape(text: &str) -> String {
  text
    .replace('&', "&amp;")
    .replace('<', "&lt;")
    .replace('>', "&gt;")
    .replace('"', "&quot;")
    .replace('\'', "&#39;")
}

fn step_status(status: StepStatus) -> &'static str {
  match status {
    StepStatus::Passed => "passed",
    StepStatus::Failed => "failed",
    StepStatus::Error => "error",
    StepStatus::Skipped => "skipped",
  }
}

const CSV_HEADER: &str = "run_id,task,scenario,run_status,started_at,profile_id,profile_status,attempts,step,kind,label,step_status,duration_ms,reason,cookies,violations";

fn to_csv(runs: &[SessionRun]) -> String {
  let mut out = String::from(CSV_HEADER);
  out.push('\n');
  for run in runs {
    for profile in &run.profiles {
      for step in &profile.steps {
        let violations = profile
          .violations
          .iter()
          .filter(|v| v.step == Some(step.index))
          .map(|v| match v.port {
            Some(port) => format!("{}://{}:{port}", v.scheme, v.host),
            None => format!("{}://{}", v.scheme, v.host),
          })
          .collect::<Vec<_>>()
          .join(" ");
        let cookies = step
          .observed
          .iter()
          .map(cookie_summary)
          .collect::<Vec<_>>()
          .join(" | ");
        let row = [
          run.id.clone(),
          run.task_name.clone(),
          run.scenario_name.clone(),
          run.status.as_str().to_string(),
          iso(run.started_at),
          profile.profile_id.clone(),
          profile.status.as_str().to_string(),
          profile.attempts.to_string(),
          step.index.to_string(),
          step.kind.clone(),
          step.label.clone(),
          step_status(step.status).to_string(),
          step.duration_ms.to_string(),
          step.reason.clone().unwrap_or_default(),
          cookies,
          violations,
        ];
        out.push_str(
          &row
            .iter()
            .map(|field| csv_field(field))
            .collect::<Vec<_>>()
            .join(","),
        );
        out.push('\n');
      }
    }
  }
  out
}

fn to_html(runs: &[SessionRun], title: &str) -> String {
  let mut body = String::new();
  for run in runs {
    let (passed, failed) = run.check_counts();
    body.push_str(&format!(
      "<section><h2>{} &middot; {}</h2><p class=\"meta\">{} &middot; {} &middot; {} ms &middot; {passed} passed, {failed} failed, {} blocked</p>",
      escape(&run.task_name),
      escape(&run.scenario_name),
      escape(run.status.as_str()),
      escape(&iso(run.started_at)),
      run.duration_ms().unwrap_or(0),
      run.violation_count()
    ));
    for profile in &run.profiles {
      body.push_str(&format!(
        "<h3>{} <span class=\"s-{1}\">{1}</span></h3><table><thead><tr><th>#</th><th>step</th><th>target</th><th>result</th><th>ms</th><th>reason</th><th>cookies</th></tr></thead><tbody>",
        escape(&profile.profile_id),
        escape(profile.status.as_str())
      ));
      for step in &profile.steps {
        let cookies = step
          .observed
          .iter()
          .map(|c| escape(&cookie_summary(c)))
          .collect::<Vec<_>>()
          .join("<br>");
        body.push_str(&format!(
          "<tr><td>{number}</td><td>{kind}</td><td><code>{label}</code></td><td class=\"s-{status}\">{status}</td><td>{ms}</td><td>{reason}</td><td>{cookies}</td></tr>",
          number = step.index + 1,
          kind = escape(&step.kind),
          label = escape(&step.label),
          status = step_status(step.status),
          ms = step.duration_ms,
          reason = escape(step.reason.as_deref().unwrap_or("")),
        ));
      }
      body.push_str("</tbody></table>");
      if !profile.violations.is_empty() {
        body.push_str("<h4>Blocked requests</h4><ul>");
        for violation in &profile.violations {
          body.push_str(&format!(
            "<li>{}://{}{} ({}{})</li>",
            escape(&violation.scheme),
            escape(&violation.host),
            violation.port.map(|p| format!(":{p}")).unwrap_or_default(),
            escape(&violation.resource_type),
            if violation.redirect { ", redirect" } else { "" }
          ));
        }
        body.push_str("</ul>");
      }
      if let Some(error) = &profile.error {
        body.push_str(&format!("<p class=\"s-error\">{}</p>", escape(error)));
      }
    }
    body.push_str("</section>");
  }
  format!(
    "<!doctype html><html><head><meta charset=\"utf-8\"><title>{0}</title><style>\
     body{{font:14px system-ui,sans-serif;margin:24px;color:#222}}table{{border-collapse:collapse;width:100%;margin:8px 0}}\
     th,td{{text-align:left;padding:4px 8px;border-bottom:1px solid #ddd;vertical-align:top}}code{{font-size:12px}}\
     .meta{{color:#666}}.s-passed{{color:#1a7f37}}.s-failed,.s-error,.s-timed_out{{color:#cf222e}}.s-skipped,.s-stopped{{color:#888}}\
     </style></head><body><h1>{0}</h1>{body}</body></html>",
    escape(title)
  )
}

pub fn export(runs: &[SessionRun], format: ReportFormat, title: &str) -> Result<String, String> {
  match format {
    ReportFormat::Json => serde_json::to_string_pretty(&serde_json::json!({
      "generated_at": iso(Some(super::model::now_ms())),
      "runs": runs,
    }))
    .map_err(|e| crate::backend_error_with_detail("SESSION_TEST_EXPORT_FAILED", e)),
    ReportFormat::Csv => Ok(to_csv(runs)),
    ReportFormat::Html => Ok(to_html(runs, title)),
  }
}

#[cfg(test)]
mod tests {
  use super::*;
  use crate::session_tests::allowlist::BlockReason;
  use crate::session_tests::model::{ProfileRun, StepResult, Trigger, Violation};
  use crate::session_tests::scenario::Step;

  const SECRETS: [&str; 5] = [
    "cookie-value-123",
    "hunter2-password",
    "oauth-code-SECRET",
    "user:pw",
    "session-token-xyz",
  ];

  fn sample_run() -> SessionRun {
    let cdp_cookie = serde_json::json!({
      "name": "sid",
      "value": "cookie-value-123",
      "domain": ".example.com",
      "path": "/",
      "expires": 2_000.0,
      "httpOnly": true,
      "secure": true,
      "session": false,
      "sameSite": "Strict",
    });
    let observed = ObservedCookie::from_cdp(&cdp_cookie, 1_000.0).unwrap();
    let fill = Step::Fill {
      selector: "#password".into(),
      value: "hunter2-password".into(),
    };
    let navigate = Step::Navigate {
      url: "https://user:pw@app.example.com/callback?code=oauth-code-SECRET#session-token-xyz"
        .into(),
    };
    let steps = [&navigate, &fill]
      .iter()
      .enumerate()
      .map(|(index, step)| StepResult {
        index,
        kind: step.kind().into(),
        label: step.label(),
        status: StepStatus::Passed,
        duration_ms: 12,
        reason: None,
        observed: vec![observed.clone()],
      })
      .collect();
    SessionRun {
      id: "run-1".into(),
      task_name: "=HYPERLINK(\"x\")".into(),
      task_id: "task-1".into(),
      scenario_id: "builtin:secure".into(),
      scenario_name: "Secure, \"quoted\"".into(),
      trigger: Trigger::Manual,
      status: RunStatus::Passed,
      queued_at: 1,
      started_at: Some(1_000),
      finished_at: Some(3_500),
      profiles: vec![ProfileRun {
        profile_id: "p-1".into(),
        status: RunStatus::Passed,
        attempts: 1,
        started_at: Some(1_000),
        finished_at: Some(3_500),
        steps,
        violations: vec![Violation {
          host: "tracker.example.net".into(),
          scheme: "https".into(),
          port: Some(443),
          reason: BlockReason::HostNotAllowed,
          redirect: true,
          resource_type: "Document".into(),
          step: Some(0),
          at: 2_000,
        }],
        error: None,
      }],
    }
  }

  #[test]
  fn no_export_carries_a_value_a_password_or_a_query() {
    let runs = vec![sample_run()];
    for format in [ReportFormat::Json, ReportFormat::Csv, ReportFormat::Html] {
      let text = export(&runs, format, "Report").unwrap();
      for secret in SECRETS {
        assert!(!text.contains(secret), "{format:?} leaks {secret}:\n{text}");
      }
      assert!(text.contains("sid"), "{format:?} lost the cookie name");
      assert!(text.contains("#password"), "{format:?} lost the selector");
      assert!(text.contains("app.example.com/callback"), "{format:?}");
    }
  }

  #[test]
  fn csv_is_quoted_and_neutralises_formulas() {
    let csv = export(&[sample_run()], ReportFormat::Csv, "Report").unwrap();
    let mut lines = csv.lines();
    assert_eq!(lines.next(), Some(CSV_HEADER));
    let first = lines.next().unwrap();
    assert!(
      first.starts_with("run-1,\"'=HYPERLINK(\"\"x\"\")\",\"Secure, \"\"quoted\"\"\",passed,"),
      "{first}"
    );
    assert!(first.contains("https://tracker.example.net:443"), "{first}");
    assert!(
      first.contains(
        "sid domain=.example.com path=/ secure=true httponly=true samesite=strict expires_in=1000s"
      ),
      "{first}"
    );
    assert_eq!(csv.lines().count(), 3);
  }

  #[test]
  fn html_escapes_everything_it_shows() {
    let mut run = sample_run();
    run.task_name = "<script>alert(1)</script>".into();
    let html = export(&[run], ReportFormat::Html, "Report").unwrap();
    assert!(!html.contains("<script>"));
    assert!(html.contains("&lt;script&gt;"));
    assert!(html.contains("Blocked requests"));
  }

  #[test]
  fn stats_count_runs_checks_and_durations() {
    let mut failed = sample_run();
    failed.status = RunStatus::Failed;
    failed.started_at = Some(0);
    failed.finished_at = Some(500);
    failed.profiles[0].steps[1].status = StepStatus::Failed;
    let mut running = sample_run();
    running.status = RunStatus::Running;
    running.finished_at = None;
    let mut queued = sample_run();
    queued.status = RunStatus::Queued;
    queued.profiles.clear();
    let mut errored = sample_run();
    errored.status = RunStatus::TimedOut;
    errored.profiles.clear();
    errored.finished_at = None;
    let stats = stats(3, 2, &[sample_run(), failed, running, queued, errored]);
    assert_eq!(stats.total_tasks, 3);
    assert_eq!(stats.active_tasks, 2);
    assert_eq!(stats.running_jobs, 1);
    assert_eq!(stats.queued_jobs, 1);
    assert_eq!(stats.completed_runs, 3);
    assert_eq!(stats.passed_runs, 1);
    assert_eq!(stats.failed_runs, 1);
    assert_eq!(stats.error_runs, 1);
    assert_eq!(stats.average_duration_ms, Some((2_500 + 500) / 2));
    assert_eq!(stats.passed_checks, 2 + 1 + 2);
    assert_eq!(stats.failed_checks, 1);
    assert_eq!(stats.violations, 3);
  }
}
