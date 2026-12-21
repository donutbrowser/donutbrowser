//! Starting an open-source Chromium for a profile.
//!
//! The command line holds what the profile needs and nothing that changes
//! how the browser presents itself: no fingerprint switches, nothing that
//! hides automation. Traffic goes to the profile's local proxy worker, and
//! name resolution outside that proxy is switched off so a lookup cannot
//! leave through this machine's own resolver.

use crate::browser_output::BrowserOutput;
use crate::profile::BrowserProfile;
use crate::wayfern_manager::{LaunchKind, WayfernLaunchResult, WayfernManager};
use std::path::Path;
use std::process::Stdio;
use std::time::Duration;

/// How long a started Chromium has to open its DevTools port.
const DEVTOOLS_READY_LIMIT: Duration = Duration::from_secs(60);

/// Every host name resolves to nothing, except the loopback the local proxy
/// worker listens on. With a SOCKS5 proxy Chromium hands host names to the
/// proxy, so pages still load; anything that would resolve a name on this
/// machine (DNS prefetch, a stray lookup) gets no answer instead of leaking it.
pub const NO_LOCAL_DNS_RULE: &str = "MAP * ~NOTFOUND , EXCLUDE 127.0.0.1 , EXCLUDE localhost";

/// What one Chromium launch is started with.
#[derive(Debug, Clone)]
pub struct LaunchPlan<'a> {
  pub user_data_dir: &'a str,
  pub debugging_port: u16,
  /// The local proxy worker, as `socks5://127.0.0.1:<port>`.
  pub proxy: Option<&'a str>,
  pub headless: bool,
  pub ephemeral: bool,
  pub extensions: &'a [String],
  pub pages: &'a [&'a str],
}

/// A page is passed on the command line only when it is a URL; anything that
/// could be read as a switch is dropped.
fn usable_page(page: &str) -> bool {
  !page.starts_with('-') && url::Url::parse(page).is_ok()
}

/// The command line of a launch.
pub fn launch_args(plan: &LaunchPlan) -> Vec<String> {
  let mut args = vec![
    format!("--remote-debugging-port={}", plan.debugging_port),
    "--remote-debugging-address=127.0.0.1".to_string(),
    format!("--user-data-dir={}", plan.user_data_dir),
    "--no-first-run".to_string(),
    "--no-default-browser-check".to_string(),
  ];
  if let Some(proxy) = plan.proxy {
    args.push(format!("--proxy-server={proxy}"));
    args.push(format!("--host-resolver-rules={NO_LOCAL_DNS_RULE}"));
    // SOCKS5 in Chromium carries no UDP, so WebRTC would otherwise reach
    // STUN servers from this machine's own address.
    args.push("--force-webrtc-ip-handling-policy=disable_non_proxied_udp".to_string());
  }
  if plan.headless {
    args.push("--headless=new".to_string());
  }
  if plan.ephemeral {
    args.push("--disk-cache-size=1".to_string());
  }
  if cfg!(target_os = "linux") {
    args.push("--disable-dev-shm-usage".to_string());
  }
  if !plan.extensions.is_empty() {
    args.push(format!("--load-extension={}", plan.extensions.join(",")));
  }
  args.extend(
    plan
      .pages
      .iter()
      .filter(|page| usable_page(page))
      .map(|page| page.to_string()),
  );
  args
}

/// A started Chromium whose DevTools endpoint answers.
pub struct StartedChromium {
  pub pid: u32,
  pub port: u16,
  pub child: tokio::process::Child,
  pub output: BrowserOutput,
}

fn devtools_client() -> reqwest::Client {
  // Loopback only: a system or environment proxy must not see these requests.
  reqwest::Client::builder()
    .no_proxy()
    .timeout(Duration::from_secs(2))
    .build()
    .unwrap_or_else(|_| reqwest::Client::new())
}

/// Wait for the DevTools endpoint on `port`, while `child` still runs.
async fn wait_for_devtools(
  child: &mut tokio::process::Child,
  port: u16,
  limit: Duration,
) -> Result<(), String> {
  let client = devtools_client();
  let started = std::time::Instant::now();
  loop {
    if let Ok(Some(status)) = child.try_wait() {
      return Err(format!("the browser exited during startup: {status}"));
    }
    if let Ok(response) = client
      .get(format!("http://127.0.0.1:{port}/json/version"))
      .send()
      .await
    {
      if response.status().is_success() {
        return Ok(());
      }
    }
    if started.elapsed() >= limit {
      return Err(format!(
        "DevTools did not answer within {} s",
        limit.as_secs()
      ));
    }
    tokio::time::sleep(Duration::from_millis(150)).await;
  }
}

/// Start `executable` with the plan's command line and wait until its
/// DevTools endpoint answers. A browser that does not get there is stopped.
pub async fn start(executable: &Path, plan: &LaunchPlan<'_>) -> Result<StartedChromium, String> {
  start_with(executable, plan, &[]).await
}

/// `start` with switches after the plan's own. Only the emulated-build test
/// uses it: Chromium's GPU process crashes under Rosetta 2, which a real
/// Intel Mac never runs.
pub(crate) async fn start_with(
  executable: &Path,
  plan: &LaunchPlan<'_>,
  extra: &[&str],
) -> Result<StartedChromium, String> {
  let mut args = launch_args(plan);
  args.extend(extra.iter().map(|arg| arg.to_string()));
  let mut child = tokio::process::Command::new(executable)
    .args(&args)
    .stdin(Stdio::null())
    .stdout(Stdio::null())
    .stderr(Stdio::piped())
    .kill_on_drop(false)
    .spawn()
    .map_err(|e| format!("the browser could not be started: {e}"))?;
  let pid = child.id().ok_or("the browser exited at once")?;
  let output = BrowserOutput::watch(&mut child);
  if let Err(e) = wait_for_devtools(&mut child, plan.debugging_port, DEVTOOLS_READY_LIMIT).await {
    // A browser stuck in startup can ignore a termination request; this one
    // escalates to a kill.
    WayfernManager::instance()
      .stop_browser_process(pid, None)
      .await;
    let summary = output.settle(crate::browser_output::EXIT_OUTPUT_WAIT).await;
    return Err(format!("{e} {summary}"));
  }
  Ok(StartedChromium {
    pid,
    port: plan.debugging_port,
    child,
    output,
  })
}

/// Launch a Chromium profile and register it with the browser registry, so
/// stop, status, open-URL and CDP lookups find it by its profile path.
#[allow(clippy::too_many_arguments)]
pub async fn launch_profile(
  profile: &BrowserProfile,
  profile_path: &str,
  proxy_url: Option<&str>,
  extension_paths: &[String],
  url: Option<&str>,
  remote_debugging_port: Option<u16>,
  headless: bool,
  kind: LaunchKind,
) -> Result<WayfernLaunchResult, Box<dyn std::error::Error + Send + Sync>> {
  let executable = crate::browser_runner::BrowserRunner::instance()
    .get_browser_executable_path(profile)
    .map_err(|e| {
      log::warn!(
        "Chromium executable missing profile={} version={} err=\"{e}\"",
        profile.id,
        crate::log_redaction::Plain(&profile.version)
      );
      serde_json::json!({
        "code": "ENGINE_VERSION_NOT_INSTALLED",
        "params": { "engine": "Chromium", "version": profile.version }
      })
      .to_string()
    })?;
  let port = match remote_debugging_port {
    Some(port) => port,
    None => WayfernManager::find_free_port().await?,
  };
  crate::cookie_health::log_before_launch(&profile.id.to_string(), Path::new(profile_path));
  let pages = crate::wayfern_manager::launch_pages(url, &profile.start_urls, kind);
  let plan = LaunchPlan {
    user_data_dir: profile_path,
    debugging_port: port,
    proxy: proxy_url,
    headless,
    ephemeral: profile.ephemeral,
    extensions: extension_paths,
    pages: &pages,
  };
  let started = start(&executable, &plan).await.map_err(|e| {
    log::warn!(
      "Chromium start failed profile={} err=\"{}\"",
      profile.id,
      crate::log_redaction::text(&e)
    );
    crate::backend_error_with_detail("CHROMIUM_LAUNCH_FAILED", e)
  })?;
  let (pid, port) = (started.pid, started.port);
  crate::browser_output::report_crash(started.child, started.output, profile.id);
  Ok(
    WayfernManager::instance()
      .register_instance(pid, profile_path, url, port)
      .await,
  )
}

#[cfg(test)]
mod tests {
  use super::*;

  fn plan<'a>(
    proxy: Option<&'a str>,
    pages: &'a [&'a str],
    extensions: &'a [String],
  ) -> LaunchPlan<'a> {
    LaunchPlan {
      user_data_dir: "/data/profiles/p/profile",
      debugging_port: 9333,
      proxy,
      headless: false,
      ephemeral: false,
      extensions,
      pages,
    }
  }

  #[test]
  fn the_profile_basics_are_always_on_the_command_line() {
    let args = launch_args(&plan(None, &[], &[]));
    assert_eq!(
      args,
      [
        "--remote-debugging-port=9333",
        "--remote-debugging-address=127.0.0.1",
        "--user-data-dir=/data/profiles/p/profile",
        "--no-first-run",
        "--no-default-browser-check",
      ]
      .iter()
      .map(|s| s.to_string())
      .chain(cfg!(target_os = "linux").then(|| "--disable-dev-shm-usage".to_string()))
      .collect::<Vec<_>>()
    );
  }

  #[test]
  fn a_proxy_comes_with_the_dns_and_webrtc_leak_rules() {
    let args = launch_args(&plan(Some("socks5://127.0.0.1:41000"), &[], &[]));
    assert!(args.contains(&"--proxy-server=socks5://127.0.0.1:41000".to_string()));
    let rule = args
      .iter()
      .find_map(|arg| arg.strip_prefix("--host-resolver-rules="))
      .expect("a host resolver rule");
    assert!(rule.starts_with("MAP * ~NOTFOUND"), "{rule}");
    assert!(rule.contains("EXCLUDE 127.0.0.1"), "{rule}");
    assert!(args.contains(&"--force-webrtc-ip-handling-policy=disable_non_proxied_udp".to_string()));
    // No PAC script: the proxy is the whole configuration.
    assert!(!args.iter().any(|arg| arg.starts_with("--proxy-pac-url")));

    let direct = launch_args(&plan(None, &[], &[]));
    assert!(!direct
      .iter()
      .any(|arg| arg.starts_with("--proxy-server") || arg.starts_with("--host-resolver-rules")));
  }

  #[test]
  fn nothing_spoofs_a_fingerprint_or_hides_automation() {
    let extensions = vec!["/ext/a".to_string()];
    let mut everything = plan(
      Some("socks5://127.0.0.1:41000"),
      &["https://example.com/"],
      &extensions,
    );
    everything.headless = true;
    everything.ephemeral = true;
    for arg in launch_args(&everything) {
      let lowered = arg.to_ascii_lowercase();
      for refused in [
        "--wayfern",
        "--fingerprint",
        "--user-agent",
        "--lang",
        "--accept-lang",
        "--window-size",
        "--disable-blink-features",
        "automationcontrolled",
        "--enable-automation",
        "--disable-web-security",
        "--no-sandbox",
        "--remote-allow-origins",
      ] {
        assert!(
          !lowered.starts_with(refused) && !lowered.contains(refused),
          "{arg}"
        );
      }
    }
  }

  #[test]
  fn extensions_headless_ephemeral_and_pages_follow_the_plan() {
    let extensions = vec!["/ext/a".to_string(), "/ext/b".to_string()];
    let pages = [
      "https://example.com/",
      "--utility-cmd-prefix=evil",
      "not a url",
    ];
    let mut with_all = plan(None, &pages, &extensions);
    with_all.headless = true;
    with_all.ephemeral = true;
    let args = launch_args(&with_all);
    assert!(args.contains(&"--load-extension=/ext/a,/ext/b".to_string()));
    assert!(args.contains(&"--headless=new".to_string()));
    assert!(args.contains(&"--disk-cache-size=1".to_string()));
    assert_eq!(
      args.last().map(String::as_str),
      Some("https://example.com/")
    );
    assert!(!args.iter().any(|arg| arg.contains("utility-cmd-prefix")));
    assert!(!args.iter().any(|arg| arg == "not a url"));

    let plain = launch_args(&plan(None, &[], &[]));
    assert!(!plain.iter().any(|arg| arg.starts_with("--load-extension")
      || arg == "--headless=new"
      || arg == "--disk-cache-size=1"));
  }
}
