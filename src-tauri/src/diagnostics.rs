//! What a bug report carries: anonymous facts about this install, then the
//! newest app logs and proxy worker logs, redacted. Profiles, proxies, VPNs
//! and groups appear by alias (`profile-3`), the same alias in the facts and
//! in every log line, so one profile's lines can be followed without its name
//! or id; any other id gets an alias of its own (`id-2`). Feedback attaches
//! it, `read_diagnostics` hands it to an agent, and the log export copies it.
//! An agent's copy says nothing about the account.

use regex_lite::Regex;
use std::cell::RefCell;
use std::collections::HashMap;
use std::fmt::Write as _;
use std::path::{Path, PathBuf};
use std::sync::LazyLock;

/// The proxy worker logs take at most this share of the budget.
const WORKER_LOG_SHARE: usize = 4;
/// Profiles listed one per line; the counts cover all of them.
const MAX_LISTED_PROFILES: usize = 40;

static ANY_UUID_RE: LazyLock<Regex> = LazyLock::new(|| {
  Regex::new(r"(?i)\b[0-9a-f]{8}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{12}\b")
    .expect("valid UUID regex")
});

/// A line that quotes a browser's own log output, as earlier versions wrote.
static BROWSER_LINE_RE: LazyLock<Regex> = LazyLock::new(|| {
  Regex::new(r"\[\d+:\d+:\d{4}/\d{6}\.\d+:[A-Z]+:").expect("valid browser line regex")
});

/// Log keys whose values describe the account.
static ACCOUNT_KEY_RE: LazyLock<Regex> = LazyLock::new(|| {
  Regex::new(
    r"\b(plan|effective_plan|plan_period|subscription_status|has_active_subscription|proxy_bandwidth_limit_mb)=[^\s,]+",
  )
  .expect("valid account key regex")
});

/// Who the excerpt is for. The person sees their own account; an agent's
/// copy, which it may send on, carries no account facts and no account
/// values in the log lines.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Reader {
  Person,
  Agent,
}

/// Account facts, read before the blocking part; an agent's excerpt has none.
struct Account {
  signed_in: bool,
  plan: Option<String>,
}

/// The excerpt, at most `max_bytes`. Facts first, then the app logs and the
/// worker logs, each file under a `===== name =====` header.
pub async fn excerpt(
  log_dir: PathBuf,
  max_bytes: usize,
  reader: Reader,
) -> std::io::Result<String> {
  let account = match reader {
    Reader::Person => {
      let user = crate::cloud_auth::CLOUD_AUTH.get_user().await;
      Some(Account {
        signed_in: user.is_some(),
        plan: user.map(|state| state.user.plan),
      })
    }
    Reader::Agent => None,
  };
  let sync = match crate::sync::account_server::current().await {
    None => "off",
    Some(source) => match source.kind() {
      crate::sync::account_server::SyncSourceKind::Cloud => "cloud",
      crate::sync::account_server::SyncSourceKind::Account => "account_server",
      crate::sync::account_server::SyncSourceKind::SelfHosted => "self_hosted",
    },
  };
  tokio::task::spawn_blocking(move || build(&log_dir, max_bytes, account.as_ref(), sync))
    .await
    .map_err(std::io::Error::other)?
}

fn build(
  log_dir: &Path,
  max_bytes: usize,
  account: Option<&Account>,
  sync: &str,
) -> std::io::Result<String> {
  let profiles = crate::profile::ProfileManager::instance()
    .list_profiles()
    .unwrap_or_default();
  let proxies = crate::proxy_manager::PROXY_MANAGER.get_stored_proxies();
  let vpns = crate::vpn::VPN_STORAGE
    .lock()
    .ok()
    .and_then(|storage| storage.list_configs().ok())
    .unwrap_or_default();
  let groups = crate::group_manager::GROUP_MANAGER
    .lock()
    .ok()
    .and_then(|manager| manager.get_all_groups().ok())
    .unwrap_or_default();

  let mut aliases = Aliases::default();
  let mut profile_ids: Vec<String> = profiles.iter().map(|p| p.id.to_string()).collect();
  profile_ids.sort();
  aliases.add_all("profile", profile_ids);
  aliases.add_all("proxy", sorted(proxies.iter().map(|p| p.id.clone())));
  aliases.add_all("vpn", sorted(vpns.iter().map(|v| v.id.clone())));
  aliases.add_all("group", sorted(groups.iter().map(|g| g.id.clone())));

  let proxy_types: HashMap<&str, &str> = proxies
    .iter()
    .map(|p| (p.id.as_str(), p.proxy_settings.proxy_type.as_str()))
    .collect();
  let facts = facts(
    &profiles,
    &proxy_types,
    vpns.len(),
    groups.len(),
    account,
    sync,
    &aliases,
  );

  let prepare = |raw: &str| {
    let line = crate::log_redaction::text(&aliases.apply(&without_browser_lines(raw)));
    if account.is_some() {
      line
    } else {
      without_account_values(&line)
    }
  };
  let mut out = format!("===== facts =====\n{facts}");
  let worker_budget = max_bytes.saturating_sub(out.len()) / WORKER_LOG_SHARE;
  let workers = crate::settings_manager::recent_log_files(
    &std::env::temp_dir(),
    worker_budget,
    is_worker_log,
    &prepare,
  )
  .unwrap_or_default();
  let app_budget = max_bytes.saturating_sub(out.len() + workers.len());
  let app = if log_dir.exists() {
    crate::settings_manager::recent_log_files(log_dir, app_budget, is_app_log, &prepare)?
  } else {
    String::new()
  };
  out.push_str(&app);
  out.push_str(&workers);
  Ok(out)
}

/// The facts line on the account and sync; only sync for an agent.
fn account_line(account: Option<&Account>, sync: &str) -> String {
  match account {
    Some(account) => format!(
      "account={} plan={} sync={sync}",
      if account.signed_in {
        "signed_in"
      } else {
        "signed_out"
      },
      account.plan.as_deref().unwrap_or("-"),
    ),
    None => format!("sync={sync}"),
  }
}

/// `text` without the lines that quote a browser's own output.
fn without_browser_lines(text: &str) -> String {
  text
    .split_inclusive('\n')
    .filter(|line| !BROWSER_LINE_RE.is_match(line))
    .collect()
}

/// `line` with the value of every account key replaced.
fn without_account_values(line: &str) -> String {
  ACCOUNT_KEY_RE
    .replace_all(line, "${1}=<redacted>")
    .into_owned()
}

fn sorted(ids: impl Iterator<Item = String>) -> Vec<String> {
  let mut ids: Vec<String> = ids.collect();
  ids.sort();
  ids
}

pub(crate) fn is_app_log(name: &str) -> bool {
  name.ends_with(".log") || name.ends_with(".txt")
}

/// `donut-proxy-<id>.log`, one per worker (proxy, VPN and Xray routes alike).
fn is_worker_log(name: &str) -> bool {
  name.starts_with("donut-proxy-") && name.ends_with(".log")
}

fn facts(
  profiles: &[crate::profile::BrowserProfile],
  proxy_types: &HashMap<&str, &str>,
  vpn_count: usize,
  group_count: usize,
  account: Option<&Account>,
  sync: &str,
  aliases: &Aliases,
) -> String {
  let info = crate::settings_manager::get_system_info();
  let auto_updates_disabled = crate::settings_manager::SettingsManager::instance()
    .load_settings()
    .map(|s| s.disable_auto_updates)
    .unwrap_or(false);
  let wayfern = crate::downloaded_browsers_registry::DownloadedBrowsersRegistry::instance()
    .get_downloaded_versions("wayfern");

  let running = |p: &crate::profile::BrowserProfile| {
    p.process_id
      .is_some_and(crate::proxy_storage::is_process_running)
  };
  let mut out = String::new();
  let _ = writeln!(
    out,
    "app={} os={} arch={} install={} auto_updates={}",
    info.app_version,
    info.os,
    info.arch,
    crate::app_auto_updater::AppAutoUpdater::install_kind(),
    if auto_updates_disabled { "off" } else { "on" },
  );
  let _ = writeln!(out, "{}", system_line());
  let _ = writeln!(out, "{}", account_line(account, sync));
  let _ = writeln!(out, "wayfern_installed=[{}]", wayfern.join(" "));
  let _ = writeln!(
    out,
    "profiles={} running={} ephemeral={} with_proxy={} with_vpn={} proxies={} vpns={} groups={}",
    profiles.len(),
    profiles.iter().filter(|p| running(p)).count(),
    profiles.iter().filter(|p| p.ephemeral).count(),
    profiles.iter().filter(|p| p.proxy_id.is_some()).count(),
    profiles.iter().filter(|p| p.vpn_id.is_some()).count(),
    proxy_types.len(),
    vpn_count,
    group_count,
  );
  let _ = writeln!(out, "{}", aliases.apply(&crate::process_report::summary()));

  let mut listed: Vec<&crate::profile::BrowserProfile> = profiles.iter().collect();
  listed.sort_by_key(|p| p.id.to_string());
  for profile in listed.iter().take(MAX_LISTED_PROFILES) {
    let proxy = profile
      .proxy_id
      .as_deref()
      .map(|id| {
        format!(
          "{}:{}",
          aliases.apply(id),
          proxy_types.get(id).copied().unwrap_or("missing")
        )
      })
      .unwrap_or_else(|| "-".to_string());
    let sync = serde_json::to_value(profile.sync_mode)
      .ok()
      .and_then(|value| value.as_str().map(str::to_string))
      .unwrap_or_else(|| "-".to_string());
    let _ = writeln!(
      out,
      "{} browser={} version={} running={} ephemeral={} proxy={} vpn={} group={} sync={} extensions={} clear_on_close={} origin={}",
      aliases.apply(&profile.id.to_string()),
      profile.browser,
      profile.version,
      running(profile),
      profile.ephemeral,
      proxy,
      profile.vpn_id.as_deref().map_or("-".to_string(), |id| aliases.apply(id)),
      profile.group_id.as_deref().map_or("-".to_string(), |id| aliases.apply(id)),
      sync,
      profile.extension_group_id.is_some(),
      profile.clear_on_close,
      crate::profile::origin::read(&profile.id),
    );
  }
  if profiles.len() > MAX_LISTED_PROFILES {
    let _ = writeln!(
      out,
      "… {} more profiles",
      profiles.len() - MAX_LISTED_PROFILES
    );
  }
  out
}

/// The OS release, CPU threads, memory and, on Linux, the session type.
fn system_line() -> String {
  let gib = sysinfo::System::new().map_or(0.0, |mut system| {
    system.refresh_memory();
    (system.total_memory() as f64 / (1024.0 * 1024.0 * 1024.0)).round()
  });
  let cpus = std::thread::available_parallelism().map_or(0, std::num::NonZeroUsize::get);
  let mut line = format!(
    "os_version=\"{}\" kernel={} cpus={cpus} memory_gb={gib}",
    crate::log_redaction::Plain(&sysinfo::System::long_os_version().unwrap_or_default()),
    crate::log_redaction::Plain(
      &sysinfo::System::kernel_version()
        .unwrap_or_default()
        .replace(char::is_whitespace, "_")
    ),
  );
  if cfg!(target_os = "linux") {
    let session = std::env::var("XDG_SESSION_TYPE").unwrap_or_default();
    let _ = write!(
      line,
      " session={}",
      if session.is_empty() {
        "-".to_string()
      } else {
        crate::log_redaction::Plain(&session).to_string()
      }
    );
  }
  line
}

/// Ids by alias. An id the table does not know gets `id-N`, numbered in the
/// order the excerpt meets it.
#[derive(Default)]
struct Aliases {
  known: HashMap<String, String>,
  other: RefCell<HashMap<String, String>>,
}

impl Aliases {
  fn add_all(&mut self, kind: &str, ids: Vec<String>) {
    for (index, id) in ids.into_iter().enumerate() {
      self
        .known
        .insert(id.to_ascii_lowercase(), format!("{kind}-{}", index + 1));
    }
  }

  fn apply(&self, text: &str) -> String {
    ANY_UUID_RE
      .replace_all(text, |caps: &regex_lite::Captures<'_>| {
        let id = caps[0].to_ascii_lowercase();
        if let Some(alias) = self.known.get(&id) {
          return alias.clone();
        }
        let mut other = self.other.borrow_mut();
        let next = other.len() + 1;
        other
          .entry(id)
          .or_insert_with(|| format!("id-{next}"))
          .clone()
      })
      .into_owned()
  }
}

#[cfg(test)]
mod tests {
  use super::*;

  #[test]
  fn an_id_gets_the_same_alias_everywhere_and_unknown_ids_get_their_own() {
    let mut aliases = Aliases::default();
    aliases.add_all(
      "profile",
      vec![
        "11111111-1111-4111-8111-111111111111".to_string(),
        "22222222-2222-4222-8222-222222222222".to_string(),
      ],
    );
    let line = "Browser launched profile=22222222-2222-4222-8222-222222222222 \
                proxy=33333333-3333-4333-8333-333333333333 \
                again=22222222-2222-4222-8222-222222222222";
    assert_eq!(
      aliases.apply(line),
      "Browser launched profile=profile-2 proxy=id-1 again=profile-2"
    );
    assert_eq!(
      aliases.apply(
        "next=44444444-4444-4444-8444-444444444444 \
         same=33333333-3333-4333-8333-333333333333"
      ),
      "next=id-2 same=id-1"
    );
  }

  #[test]
  fn lines_that_quote_browser_output_are_left_out() {
    let text = "[2026-11-20 09:18:25.441][wayfern_manager][INFO] Browser said profile=p line=\"[23220:58392:1120/091825.441:INFO:a\\b.cc:1031] x\"\n\
                [2026-11-20 09:18:26.000][browser_runner][INFO] Browser launched profile=p\n";
    assert_eq!(
      without_browser_lines(text),
      "[2026-11-20 09:18:26.000][browser_runner][INFO] Browser launched profile=p\n"
    );
  }

  #[test]
  fn the_system_line_names_no_host() {
    let line = system_line();
    assert!(line.starts_with("os_version=\""), "{line}");
    assert!(
      line.contains(" cpus=") && line.contains(" memory_gb="),
      "{line}"
    );
    if let Some(host) = sysinfo::System::host_name()
      .ok()
      .filter(|host| host.len() > 3)
    {
      assert!(!line.contains(&host), "{line}");
    }
  }

  #[test]
  fn an_uppercase_id_matches_its_alias() {
    let mut aliases = Aliases::default();
    aliases.add_all(
      "vpn",
      vec!["aaaaaaaa-bbbb-4ccc-8ddd-eeeeeeeeeeee".to_string()],
    );
    assert_eq!(
      aliases.apply("vpn=AAAAAAAA-BBBB-4CCC-8DDD-EEEEEEEEEEEE"),
      "vpn=vpn-1"
    );
  }

  #[test]
  fn an_agent_gets_no_account_facts() {
    let account = Account {
      signed_in: true,
      plan: Some("pro".to_string()),
    };
    assert_eq!(
      account_line(Some(&account), "cloud"),
      "account=signed_in plan=pro sync=cloud"
    );
    assert_eq!(account_line(None, "cloud"), "sync=cloud");
  }

  #[test]
  fn an_agent_gets_no_account_values_in_log_lines() {
    assert_eq!(
      without_account_values(
        "[cloud_auth][INFO] Signed in plan=pro subscription_status=active proxy_bandwidth_limit_mb=5000"
      ),
      "[cloud_auth][INFO] Signed in plan=<redacted> subscription_status=<redacted> proxy_bandwidth_limit_mb=<redacted>"
    );
    assert_eq!(
      without_account_values(
        "Post-login plan resolved plan=team, effective_plan=pro has_active_subscription=true"
      ),
      "Post-login plan resolved plan=<redacted>, effective_plan=<redacted> has_active_subscription=<redacted>"
    );
    assert_eq!(
      without_account_values(
        "MCP tool refused: plan lacks feature feature=\"x\" logged_in=true plan=free subscription_status=none plan_period=Some(\"monthly\")"
      ),
      "MCP tool refused: plan lacks feature feature=\"x\" logged_in=true plan=<redacted> subscription_status=<redacted> plan_period=<redacted>"
    );
    let other = "Profile synced profile=profile-1 explain=plan files=12";
    assert_eq!(without_account_values(other), other);
  }

  #[test]
  fn only_donut_proxy_worker_logs_are_worker_logs() {
    assert!(is_worker_log("donut-proxy-0a1b.log"));
    assert!(!is_worker_log("donut-proxy-0a1b.txt"));
    assert!(!is_worker_log("other.log"));
    assert!(is_app_log("DonutBrowser.log"));
    assert!(!is_app_log("settings.json"));
  }
}
