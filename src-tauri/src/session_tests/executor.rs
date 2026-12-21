//! Running a scenario's steps in one profile's browser.

use super::allowlist::Allowlist;
use super::browser::{browser_failed, Browser, Loaded, Recorder};
use super::model::{ObservedCookie, StepResult, StepStatus, Violation};
use super::scenario::{Placeholders, Step, TEST_COOKIE_PREFIX};
use serde_json::Value;
use std::sync::Arc;
use std::time::{Duration, Instant};
use tokio_util::sync::CancellationToken;

const DEFAULT_WAIT: Duration = Duration::from_secs(10);
const PRESENT_WAIT: Duration = Duration::from_secs(5);
const POLL: Duration = Duration::from_millis(200);

/// Starts and stops the browsers a run uses.
#[async_trait::async_trait]
pub trait BrowserHost: Send + Sync {
  /// Start the profile's browser; returns its DevTools port.
  async fn start(&self, profile_id: &str) -> Result<u16, String>;
  async fn stop(&self, profile_id: &str);
  /// Start a temporary empty profile for an isolation check, on the same
  /// engine as `like_profile_id`. Returns a handle and the DevTools port.
  async fn start_scratch(&self, like_profile_id: &str) -> Result<(String, u16), String>;
  async fn stop_scratch(&self, handle: &str);
}

/// Pause, resume and stop for one job.
#[derive(Clone)]
pub struct JobControl {
  cancel: CancellationToken,
  paused: Arc<tokio::sync::watch::Sender<bool>>,
}

impl Default for JobControl {
  fn default() -> Self {
    Self::new()
  }
}

impl JobControl {
  pub fn new() -> Self {
    Self {
      cancel: CancellationToken::new(),
      paused: Arc::new(tokio::sync::watch::channel(false).0),
    }
  }

  /// A control whose stop also follows this one's, with its own token (for
  /// one attempt's time limit).
  pub fn child(&self) -> Self {
    Self {
      cancel: self.cancel.child_token(),
      paused: self.paused.clone(),
    }
  }

  pub fn stop(&self) {
    self.cancel.cancel();
  }

  pub fn is_stopped(&self) -> bool {
    self.cancel.is_cancelled()
  }

  pub async fn stopped(&self) {
    self.cancel.cancelled().await
  }

  pub fn pause(&self) {
    self.paused.send_replace(true);
  }

  pub fn resume(&self) {
    self.paused.send_replace(false);
  }

  pub fn is_paused(&self) -> bool {
    *self.paused.borrow()
  }

  /// Wait out a pause. Returns false when the job was stopped.
  pub async fn checkpoint(&self) -> bool {
    let mut paused = self.paused.subscribe();
    loop {
      if self.cancel.is_cancelled() {
        return false;
      }
      if !*paused.borrow_and_update() {
        return true;
      }
      tokio::select! {
        _ = paused.changed() => {}
        _ = self.cancel.cancelled() => return false,
      }
    }
  }
}

pub struct RunContext {
  pub allowlist: Arc<Allowlist>,
  pub placeholders: Placeholders,
  pub control: JobControl,
}

#[derive(Debug, Default)]
pub struct ProfileOutcome {
  pub steps: Vec<StepResult>,
  pub violations: Vec<Violation>,
  /// A technical failure (backend error JSON): worth a retry.
  pub error: Option<String>,
  pub stopped: bool,
}

impl ProfileOutcome {
  pub fn failed_checks(&self) -> bool {
    self
      .steps
      .iter()
      .any(|s| matches!(s.status, StepStatus::Failed))
  }
}

enum Outcome {
  Passed(Vec<ObservedCookie>),
  Failed(String, Vec<ObservedCookie>),
  Error(String),
}

fn failed(reason: &str) -> Outcome {
  Outcome::Failed(reason.to_string(), Vec::new())
}

fn js(value: &str) -> String {
  serde_json::to_string(value).unwrap_or_else(|_| "\"\"".into())
}

fn click_script(selector: &str) -> String {
  format!(
    "(() => {{ let el; try {{ el = document.querySelector({0}); }} catch (e) {{ return 'invalid'; }}\
     if (!el) return 'missing'; el.scrollIntoView({{ block: 'center' }}); el.click(); return 'ok'; }})()",
    js(selector)
  )
}

fn fill_script(selector: &str, value: &str) -> String {
  format!(
    "(() => {{ let el; try {{ el = document.querySelector({0}); }} catch (e) {{ return 'invalid'; }}\
     if (!el) return 'missing'; el.focus();\
     const proto = el instanceof HTMLTextAreaElement ? HTMLTextAreaElement.prototype\
       : el instanceof HTMLSelectElement ? HTMLSelectElement.prototype : HTMLInputElement.prototype;\
     const setter = Object.getOwnPropertyDescriptor(proto, 'value')?.set;\
     if (setter) setter.call(el, {1}); else el.value = {1};\
     el.dispatchEvent(new Event('input', {{ bubbles: true }}));\
     el.dispatchEvent(new Event('change', {{ bubbles: true }})); return 'ok'; }})()",
    js(selector),
    js(value)
  )
}

fn present_script(selector: &str) -> String {
  format!(
    "(() => {{ try {{ return document.querySelector({0}) !== null ? 'yes' : 'no'; }} catch (e) {{ return 'invalid'; }} }})()",
    js(selector)
  )
}

fn script_verdict(value: &Value) -> Option<Outcome> {
  match value.as_str() {
    Some("ok") => None,
    Some("missing") => Some(failed("element_missing")),
    Some("invalid") => Some(failed("invalid_selector")),
    _ => Some(failed("script_error")),
  }
}

fn load_verdict(loaded: Loaded) -> Option<Outcome> {
  match loaded {
    Loaded::Done => None,
    Loaded::TimedOut => Some(failed("timeout")),
    Loaded::Failed(error) if error.contains("ERR_BLOCKED_BY_CLIENT") => {
      Some(failed("blocked_by_allowlist"))
    }
    Loaded::Failed(error) if error.contains("connection closed") => {
      Some(Outcome::Error(browser_failed(error)))
    }
    Loaded::Failed(_) => Some(failed("navigation_failed")),
  }
}

/// Wait until `selector` is present (or absent) within `limit`.
async fn wait_for_element(
  browser: &Browser,
  selector: &str,
  present: bool,
  limit: Duration,
) -> Result<Option<Outcome>, String> {
  let started = Instant::now();
  loop {
    let value = browser.evaluate(&present_script(selector)).await?;
    match value.as_str() {
      Some("invalid") => return Ok(Some(failed("invalid_selector"))),
      Some("yes") if present => return Ok(None),
      Some("no") if !present => return Ok(None),
      _ => {}
    }
    if started.elapsed() >= limit {
      return Ok(Some(failed(if present {
        "element_missing"
      } else {
        "element_present"
      })));
    }
    tokio::time::sleep(POLL).await;
  }
}

fn matches_domain(cookie: &ObservedCookie, domain: Option<&str>) -> bool {
  domain.is_none_or(|want| {
    cookie
      .bare_domain()
      .eq_ignore_ascii_case(want.trim_start_matches('.'))
  })
}

/// Whether a clear step may delete this cookie: one of an allowed host, or
/// the test server's own on loopback.
fn in_scope(cookie: &ObservedCookie, allowlist: &Allowlist) -> bool {
  let domain = cookie.bare_domain();
  let loopback = domain == "127.0.0.1" || domain == "localhost";
  (loopback && cookie.name.starts_with(TEST_COOKIE_PREFIX))
    || (!loopback && allowlist.allows_host(domain, None))
}

/// The first attribute that differs, as `attribute:<name>`.
fn attribute_mismatch(cookie: &ObservedCookie, want: &ExpectedCookie) -> Option<String> {
  let checks = [
    (want.path.as_ref().is_none_or(|p| &cookie.path == p), "path"),
    (want.secure.is_none_or(|v| cookie.secure == v), "secure"),
    (
      want.http_only.is_none_or(|v| cookie.http_only == v),
      "http_only",
    ),
    (
      want.same_site.is_none_or(|v| cookie.same_site == v),
      "same_site",
    ),
    (want.session.is_none_or(|v| cookie.session == v), "session"),
    (
      want.host_only.is_none_or(|v| cookie.host_only == v),
      "host_only",
    ),
    (
      want.expires_in.is_none_or(|w| {
        cookie
          .expires_in_secs
          .is_some_and(|secs| secs >= w.min_secs && secs <= w.max_secs)
      }),
      "expires",
    ),
    (
      want.js_visible.is_none_or(|v| cookie.js_visible == Some(v)),
      "js_visible",
    ),
  ];
  checks
    .iter()
    .find(|(ok, _)| !ok)
    .map(|(_, name)| format!("attribute:{name}"))
}

/// The outcome of one cookie check, from the jar and the page's script view.
pub fn judge_cookie(
  jar: &[ObservedCookie],
  name: &str,
  want: &ExpectedCookie,
  script_names: Option<&[String]>,
) -> (bool, Option<String>, Vec<ObservedCookie>) {
  let mut found: Vec<ObservedCookie> = jar
    .iter()
    .filter(|c| c.name == name && matches_domain(c, want.domain.as_deref()))
    .cloned()
    .collect();
  if let Some(names) = script_names {
    for cookie in &mut found {
      cookie.js_visible = Some(names.iter().any(|n| n == name));
    }
  }
  if found.is_empty() {
    return (false, Some("cookie_missing".into()), found);
  }
  // One matching cookie is enough: a name can exist on several paths.
  let mut first_wrong = None;
  for cookie in &found {
    match attribute_mismatch(cookie, want) {
      None => return (true, None, found),
      Some(reason) if first_wrong.is_none() => first_wrong = Some(reason),
      Some(_) => {}
    }
  }
  (false, first_wrong, found)
}

/// The expectations of an `expect_cookie` step.
#[derive(Debug, Clone, Default)]
pub struct ExpectedCookie {
  pub domain: Option<String>,
  pub path: Option<String>,
  pub secure: Option<bool>,
  pub http_only: Option<bool>,
  pub same_site: Option<super::model::SameSite>,
  pub session: Option<bool>,
  pub host_only: Option<bool>,
  pub expires_in: Option<super::scenario::ExpiryWindow>,
  pub js_visible: Option<bool>,
}

struct Run<'a> {
  host: &'a dyn BrowserHost,
  profile_id: &'a str,
  ctx: &'a RunContext,
  recorder: Recorder,
}

impl Run<'_> {
  /// Start and connect. A launch is let finish even when the job is stopped
  /// meanwhile (dropping it halfway could leave a browser behind); the
  /// browser is then stopped again. `Ok(None)` means the job was stopped.
  async fn open(&self) -> Result<Option<Browser>, String> {
    let port = self.host.start(self.profile_id).await?;
    let connected = tokio::select! {
      connected = Browser::connect(port, self.ctx.allowlist.clone(), self.recorder.clone()) => Some(connected),
      _ = self.ctx.control.stopped() => None,
    };
    match connected {
      Some(Ok(browser)) => Ok(Some(browser)),
      Some(Err(e)) => {
        self.host.stop(self.profile_id).await;
        Err(e)
      }
      None => {
        self.host.stop(self.profile_id).await;
        Ok(None)
      }
    }
  }

  async fn step(&self, browser: &mut Browser, step: &Step) -> Outcome {
    match self.step_inner(browser, step).await {
      Ok(outcome) => outcome,
      Err(e) if e.starts_with('{') => Outcome::Error(e),
      Err(e) => Outcome::Error(browser_failed(e)),
    }
  }

  async fn step_inner(&self, browser: &mut Browser, step: &Step) -> Result<Outcome, String> {
    let p = &self.ctx.placeholders;
    Ok(match step {
      Step::Navigate { url } => match load_verdict(browser.navigate(&p.url(url)).await?) {
        Some(outcome) => outcome,
        None => Outcome::Passed(Vec::new()),
      },
      Step::ExpectBlocked { url } => {
        let before = self.recorder.count();
        let loaded = browser.navigate(&p.url(url)).await?;
        if self.recorder.count() > before {
          Outcome::Passed(Vec::new())
        } else if let Some(Outcome::Error(e)) = load_verdict(loaded) {
          Outcome::Error(e)
        } else {
          failed("not_blocked")
        }
      }
      Step::Click { selector } => {
        let (value, loaded) = browser.act(&click_script(selector)).await?;
        script_verdict(&value)
          .or_else(|| load_verdict(loaded))
          .unwrap_or(Outcome::Passed(Vec::new()))
      }
      Step::Fill { selector, value } => {
        let result = browser
          .evaluate(&fill_script(selector, &p.value(value)))
          .await?;
        script_verdict(&result).unwrap_or(Outcome::Passed(Vec::new()))
      }
      Step::Wait { ms, selector } => match selector {
        Some(selector) => {
          let limit = ms.map(Duration::from_millis).unwrap_or(DEFAULT_WAIT);
          wait_for_element(browser, selector, true, limit)
            .await?
            .unwrap_or(Outcome::Passed(Vec::new()))
        }
        None => {
          tokio::time::sleep(Duration::from_millis(ms.unwrap_or(0))).await;
          Outcome::Passed(Vec::new())
        }
      },
      Step::ExpectElement { selector, present } => {
        let limit = if *present {
          PRESENT_WAIT
        } else {
          Duration::ZERO
        };
        wait_for_element(browser, selector, *present, limit)
          .await?
          .unwrap_or(Outcome::Passed(Vec::new()))
      }
      Step::ExpectCookie {
        name,
        domain,
        path,
        secure,
        http_only,
        same_site,
        session,
        host_only,
        expires_in,
        js_visible,
      } => {
        let jar = browser.cookies().await?;
        let script = match js_visible {
          Some(_) => Some(browser.script_cookie_names().await?),
          None => None,
        };
        let want = ExpectedCookie {
          domain: domain.clone(),
          path: path.clone(),
          secure: *secure,
          http_only: *http_only,
          same_site: *same_site,
          session: *session,
          host_only: *host_only,
          expires_in: *expires_in,
          js_visible: *js_visible,
        };
        match judge_cookie(&jar, name, &want, script.as_deref()) {
          (true, _, observed) => Outcome::Passed(observed),
          (false, reason, observed) => {
            Outcome::Failed(reason.unwrap_or_else(|| "cookie_missing".into()), observed)
          }
        }
      }
      Step::ExpectNoCookie { name, domain } => {
        let found: Vec<ObservedCookie> = browser
          .cookies()
          .await?
          .into_iter()
          .filter(|c| &c.name == name && matches_domain(c, domain.as_deref()))
          .collect();
        if found.is_empty() {
          Outcome::Passed(Vec::new())
        } else {
          Outcome::Failed("cookie_present".into(), found)
        }
      }
      Step::ClearCookies { names } => {
        let doomed: Vec<ObservedCookie> = browser
          .cookies()
          .await?
          .into_iter()
          .filter(|c| in_scope(c, &self.ctx.allowlist))
          .filter(|c| names.is_empty() || names.contains(&c.name))
          .collect();
        for cookie in &doomed {
          browser.delete_cookie(cookie).await?;
        }
        Outcome::Passed(doomed)
      }
      Step::RestartBrowser => {
        let old = std::mem::replace(browser, self.reopen().await?);
        old.close().await;
        Outcome::Passed(Vec::new())
      }
      Step::Logout { url, selector } => match (selector, url) {
        (Some(selector), _) => {
          let (value, loaded) = browser.act(&click_script(selector)).await?;
          script_verdict(&value)
            .or_else(|| load_verdict(loaded))
            .unwrap_or(Outcome::Passed(Vec::new()))
        }
        (None, Some(url)) => {
          load_verdict(browser.navigate(&p.url(url)).await?).unwrap_or(Outcome::Passed(Vec::new()))
        }
        (None, None) => failed("element_missing"),
      },
      Step::AssertLoggedIn { url, selector } | Step::AssertLoggedOut { url, selector } => {
        let signed_in = matches!(step, Step::AssertLoggedIn { .. });
        if let Some(url) = url {
          if let Some(outcome) = load_verdict(browser.navigate(&p.url(url)).await?) {
            return Ok(outcome);
          }
        }
        let limit = if signed_in {
          PRESENT_WAIT
        } else {
          Duration::ZERO
        };
        match wait_for_element(browser, selector, signed_in, limit).await? {
          None => Outcome::Passed(Vec::new()),
          Some(Outcome::Failed(reason, _)) if reason != "invalid_selector" => {
            failed(if signed_in {
              "not_logged_in"
            } else {
              "still_logged_in"
            })
          }
          Some(other) => other,
        }
      }
      Step::CheckIsolation {
        url,
        cookie,
        other_profile_id,
      } => {
        self
          .check_isolation(&p.url(url), cookie, other_profile_id.as_deref())
          .await?
      }
    })
  }

  /// Stop the browser and start it again (the restart step); the caller
  /// swaps it in for the old connection.
  async fn reopen(&self) -> Result<Browser, String> {
    self.host.stop(self.profile_id).await;
    self
      .open()
      .await?
      .ok_or_else(|| browser_failed("stopped during a restart"))
  }

  async fn check_isolation(
    &self,
    url: &str,
    cookie: &str,
    other_profile_id: Option<&str>,
  ) -> Result<Outcome, String> {
    let (scratch, port) = match other_profile_id {
      Some(id) => (None, self.host.start(id).await?),
      None => {
        let (handle, port) = self.host.start_scratch(self.profile_id).await?;
        (Some(handle), port)
      }
    };
    let result = async {
      let other = Browser::connect(port, self.ctx.allowlist.clone(), self.recorder.clone()).await?;
      let outcome = match load_verdict(other.navigate(url).await?) {
        Some(outcome) => outcome,
        None => {
          let found: Vec<ObservedCookie> = other
            .cookies()
            .await?
            .into_iter()
            .filter(|c| c.name == cookie)
            .collect();
          if found.is_empty() {
            Outcome::Passed(Vec::new())
          } else {
            Outcome::Failed("visible_in_other_profile".into(), found)
          }
        }
      };
      other.close().await;
      Ok::<Outcome, String>(outcome)
    }
    .await;
    match (scratch, other_profile_id) {
      (Some(handle), _) => self.host.stop_scratch(&handle).await,
      (None, Some(id)) => self.host.stop(id).await,
      (None, None) => {}
    }
    result
  }

  /// Remove the test server's cookies from loopback so a real profile keeps
  /// nothing of the run.
  async fn clean_up(&self, browser: &Browser) {
    let Ok(jar) = browser.cookies().await else {
      return;
    };
    for cookie in jar {
      let domain = cookie.bare_domain();
      if cookie.name.starts_with(TEST_COOKIE_PREFIX)
        && (domain == "127.0.0.1" || domain == "localhost")
      {
        let _ = browser.delete_cookie(&cookie).await;
      }
    }
  }
}

fn skipped(index: usize, step: &Step) -> StepResult {
  StepResult {
    index,
    kind: step.kind().to_string(),
    label: step.label(),
    status: StepStatus::Skipped,
    duration_ms: 0,
    reason: None,
    observed: Vec::new(),
  }
}

/// Run `steps` in `profile_id`'s browser. Checks that fail do not stop the
/// run; a technical error does, and the steps after it are skipped.
pub async fn run_profile(
  host: &dyn BrowserHost,
  profile_id: &str,
  steps: &[Step],
  ctx: &RunContext,
) -> ProfileOutcome {
  let run = Run {
    host,
    profile_id,
    ctx,
    recorder: Recorder::new(),
  };
  let mut outcome = ProfileOutcome::default();
  let mut browser = match run.open().await {
    Ok(Some(browser)) => browser,
    Ok(None) => {
      outcome.stopped = true;
      outcome.steps = steps
        .iter()
        .enumerate()
        .map(|(i, s)| skipped(i, s))
        .collect();
      return outcome;
    }
    Err(e) => {
      outcome.error = Some(e);
      outcome.steps = steps
        .iter()
        .enumerate()
        .map(|(i, s)| skipped(i, s))
        .collect();
      return outcome;
    }
  };
  for (index, step) in steps.iter().enumerate() {
    if outcome.error.is_some() || outcome.stopped || !ctx.control.checkpoint().await {
      outcome.stopped |= ctx.control.is_stopped();
      outcome.steps.push(skipped(index, step));
      continue;
    }
    run.recorder.set_step(Some(index));
    let started = Instant::now();
    let result = tokio::select! {
      result = run.step(&mut browser, step) => Some(result),
      _ = ctx.control.stopped() => None,
    };
    let duration_ms = started.elapsed().as_millis() as u64;
    let (status, reason, observed) = match result {
      None => {
        outcome.stopped = true;
        outcome.steps.push(skipped(index, step));
        continue;
      }
      Some(Outcome::Passed(observed)) => (StepStatus::Passed, None, observed),
      Some(Outcome::Failed(reason, observed)) => (StepStatus::Failed, Some(reason), observed),
      Some(Outcome::Error(error)) => {
        outcome.error = Some(error);
        (
          StepStatus::Error,
          Some("technical_error".to_string()),
          Vec::new(),
        )
      }
    };
    outcome.steps.push(StepResult {
      index,
      kind: step.kind().to_string(),
      label: step.label(),
      status,
      duration_ms,
      reason,
      observed,
    });
    if browser.interception_broken() && outcome.error.is_none() {
      outcome.error = Some(browser_failed("request interception was lost"));
    }
  }
  run.recorder.set_step(None);
  run.clean_up(&browser).await;
  browser.close().await;
  host.stop(profile_id).await;
  outcome.violations = run.recorder.take();
  outcome
}

#[cfg(test)]
mod tests {
  use super::*;
  use crate::session_tests::model::SameSite;
  use crate::session_tests::scenario::ExpiryWindow;

  fn cookie(name: &str, domain: &str) -> ObservedCookie {
    ObservedCookie {
      name: name.into(),
      domain: domain.into(),
      path: "/".into(),
      secure: false,
      http_only: false,
      same_site: SameSite::Lax,
      session: false,
      host_only: !domain.starts_with('.'),
      expires_in_secs: Some(3600),
      js_visible: None,
    }
  }

  #[test]
  fn cookie_checks_compare_every_asked_attribute() {
    let mut secure = cookie("sid", ".example.com");
    secure.secure = true;
    secure.http_only = true;
    let jar = vec![secure, cookie("other", "127.0.0.1")];
    let want = ExpectedCookie {
      domain: Some("example.com".into()),
      secure: Some(true),
      http_only: Some(true),
      same_site: Some(SameSite::Lax),
      host_only: Some(false),
      expires_in: Some(ExpiryWindow {
        min_secs: 3500,
        max_secs: 3700,
      }),
      js_visible: Some(false),
      ..Default::default()
    };
    let (ok, reason, observed) = judge_cookie(&jar, "sid", &want, Some(&["other".into()]));
    assert!(ok, "{reason:?}");
    assert_eq!(observed[0].js_visible, Some(false));

    let (ok, reason, _) = judge_cookie(
      &jar,
      "sid",
      &ExpectedCookie {
        same_site: Some(SameSite::Strict),
        ..Default::default()
      },
      None,
    );
    assert!(!ok);
    assert_eq!(reason.as_deref(), Some("attribute:same_site"));

    let (ok, reason, _) = judge_cookie(
      &jar,
      "sid",
      &ExpectedCookie {
        expires_in: Some(ExpiryWindow {
          min_secs: 0,
          max_secs: 10,
        }),
        ..Default::default()
      },
      None,
    );
    assert!(!ok);
    assert_eq!(reason.as_deref(), Some("attribute:expires"));

    let (ok, reason, _) = judge_cookie(
      &jar,
      "sid",
      &ExpectedCookie {
        domain: Some("elsewhere.example".into()),
        ..Default::default()
      },
      None,
    );
    assert!(!ok);
    assert_eq!(reason.as_deref(), Some("cookie_missing"));
  }

  #[test]
  fn clearing_touches_allowed_hosts_and_the_test_servers_own_cookies_only() {
    let allowlist = Allowlist::new(vec![
      super::super::allowlist::Entry::parse("*.example.com").unwrap()
    ]);
    assert!(in_scope(&cookie("sid", ".app.example.com"), &allowlist));
    assert!(!in_scope(&cookie("sid", "example.org"), &allowlist));
    assert!(in_scope(&cookie("jft_ct_a", "127.0.0.1"), &allowlist));
    assert!(!in_scope(&cookie("devserver", "localhost"), &allowlist));
  }

  #[test]
  fn scripts_quote_selectors_and_values() {
    let script = fill_script("input[name=\"q\"]", "a'b\"c</script>");
    assert!(script.contains(r#""input[name=\"q\"]""#), "{script}");
    assert!(script.contains(r#""a'b\"c</script>""#), "{script}");
  }

  #[tokio::test]
  async fn a_paused_job_waits_and_a_stopped_one_ends() {
    let control = JobControl::new();
    control.pause();
    let waiting = {
      let control = control.clone();
      tokio::spawn(async move { control.checkpoint().await })
    };
    tokio::time::sleep(Duration::from_millis(50)).await;
    assert!(!waiting.is_finished());
    control.resume();
    assert!(waiting.await.unwrap());

    let child = control.child();
    control.pause();
    let stopped = {
      let child = child.clone();
      tokio::spawn(async move { child.checkpoint().await })
    };
    control.stop();
    assert!(!stopped.await.unwrap());
    assert!(child.is_stopped());
  }
}
