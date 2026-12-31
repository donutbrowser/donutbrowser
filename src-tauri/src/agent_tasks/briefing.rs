//! What a task gets as it starts, beyond its words: a prompt with what Donut
//! knows (playbooks, the profile's notes and recent sites, the input, how to
//! end the answer), the profile's logins for its site, and the settings the
//! cloud's gateway reads (effort, pace, caps), sent before the engine has it.

use super::history::Site;
use super::logins::{self, Login};
use super::options::RunOptions;
use super::output::Column;
use super::{memory, playbooks, prompt};
use crate::profile::BrowserProfile;
use serde::{Deserialize, Serialize};

/// Beyond the words, what every task of a run or a chat starts with.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Brief {
  pub options: RunOptions,
  /// The webhook's body or the event's words that fired a routine.
  pub input: Option<String>,
  /// The keys of the object each answer ends with.
  pub columns: Vec<Column>,
  /// Playbooks the routine picked.
  pub playbook_ids: Vec<String>,
  /// The words come from another agent, not from the person.
  pub from_agent: bool,
}

/// What `Wayfern.agentStart` carries besides the task id.
pub struct Start {
  pub prompt: String,
  pub logins: Vec<Login>,
}

/// The profile's notes, and its recent sites while it allows them.
fn known(profile: &BrowserProfile) -> (Vec<String>, Vec<Site>) {
  let memory = memory::read(&profile.id.to_string()).unwrap_or_default();
  let sites = if memory.use_history {
    super::history::recent_sites(profile)
  } else {
    Vec::new()
  };
  (
    memory
      .notes
      .into_iter()
      .map(|note| match day(note.at) {
        Some(day) => format!("{day}: {}", note.text),
        None => note.text,
      })
      .collect(),
    sites,
  )
}

fn day(at_ms: u64) -> Option<String> {
  let at = chrono::DateTime::from_timestamp_millis(i64::try_from(at_ms).ok()?)?;
  Some(at.format("%b %d %Y").to_string())
}

/// Where websites see the profile, as the last check of its proxy found it.
fn country_of(profile: &BrowserProfile) -> Option<String> {
  let check =
    crate::proxy_manager::PROXY_MANAGER.get_cached_proxy_check(profile.proxy_id.as_deref()?)?;
  check.country.filter(|_| check.is_valid)
}

/// The time on the profile's own clock, which is the one its pages see.
pub fn now_in(profile: &BrowserProfile) -> String {
  let timezone = crate::fingerprint_consistency::fingerprint_timezone(profile);
  prompt::moment(chrono::Utc::now(), timezone.as_deref())
}

/// Ready a task: tell the cloud how it runs, then build its prompt and find
/// its logins. `site_url` names the task's site: its start page, or the
/// first address in its words. `asks_first`: the agent asks before it posts.
pub async fn prepare(
  task_id: &str,
  profile: &BrowserProfile,
  words: &str,
  site_url: Option<&str>,
  brief: &Brief,
  asks_first: bool,
) -> Result<Start, String> {
  let profile_id = profile.id.to_string();
  super::options::send(task_id, &profile_id, &brief.options).await?;
  let site_url = site_url
    .map(str::to_string)
    .or_else(|| prompt::first_url(words));
  let site = site_url.as_deref().and_then(logins::host_of);
  let all = playbooks::known().await;
  let mut chosen: Vec<(String, String)> = Vec::new();
  for playbook in playbooks::for_task(&all, &brief.playbook_ids, site.as_deref()) {
    if crate::access::plans::may_use(playbook).await {
      chosen.push((playbook.name.clone(), playbook.instructions.clone()));
    } else if brief.playbook_ids.contains(&playbook.id) {
      // The routine counts on it: without it, it would be another task.
      return Err(crate::backend_error("AGENT_PLAN_ASKS"));
    }
  }
  let owned = profile.clone();
  let url = site_url.clone();
  let (notes, sites, logins) = tokio::task::spawn_blocking(move || {
    let (notes, sites) = known(&owned);
    let logins = logins::for_task(&owned, url.as_deref());
    (notes, sites, logins)
  })
  .await
  .unwrap_or_default();
  let context = prompt::Context {
    profile: profile.name.clone(),
    playbooks: chosen,
    notes,
    sites,
    columns: brief.columns.clone(),
    now: now_in(profile),
    country: country_of(profile),
    asks_first,
    from_agent: brief.from_agent,
  };
  log::debug!(
    "Agent task briefed profile={profile_id} task={task_id} playbooks={} notes={} sites={} logins={}",
    context.playbooks.len(),
    context.notes.len(),
    context.sites.len(),
    logins.len()
  );
  Ok(Start {
    prompt: prompt::build(&context, words, brief.input.as_deref()),
    logins,
  })
}
