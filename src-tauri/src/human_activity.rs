//! When the person last used each tab of a browser that an MCP session drives,
//! so an agent sharing a profile knows when someone is at it.
//!
//! The browser reports real input (keys, clicks, wheel, mouse moves) on a
//! DevTools session of each tab, which no page can see. Input that arrives
//! while an agent's own call is acting on the profile is the agent's, not the
//! person's, and is not counted.

use std::collections::HashMap;
use std::sync::Mutex;
use std::time::{Duration, Instant};

use serde_json::{json, Value};

/// Input this soon after an agent call ended is still the call's own.
const AGENT_INPUT_GRACE: Duration = Duration::from_millis(750);

#[derive(Default)]
struct State {
  /// Profiles with a running watch.
  watched: HashMap<String, tokio::task::AbortHandle>,
  /// Last input by `(profile, tab)`.
  last_input: HashMap<(String, String), Instant>,
  /// Agent calls acting on each profile now, and when the last one ended.
  agent_busy: HashMap<String, (usize, Option<Instant>)>,
}

static STATE: Mutex<Option<State>> = Mutex::new(None);

fn with_state<T>(f: impl FnOnce(&mut State) -> T) -> T {
  let mut guard = STATE
    .lock()
    .unwrap_or_else(std::sync::PoisonError::into_inner);
  f(guard.get_or_insert_with(State::default))
}

/// An agent call starts acting on `profile_id`.
pub fn agent_started(profile_id: &str) {
  with_state(|state| {
    state
      .agent_busy
      .entry(profile_id.to_string())
      .or_insert((0, None))
      .0 += 1;
  });
}

/// An agent call on `profile_id` ended.
pub fn agent_finished(profile_id: &str) {
  with_state(|state| {
    if let Some((running, ended)) = state.agent_busy.get_mut(profile_id) {
      *running = running.saturating_sub(1);
      *ended = Some(Instant::now());
    }
  });
}

/// Whether a call of a connected agent acts on `profile_id` right now.
pub fn agent_acting_in(profile_id: &str) -> bool {
  with_state(|state| {
    state
      .agent_busy
      .get(profile_id)
      .is_some_and(|(running, _)| *running > 0)
  })
}

fn agent_acting(state: &State, profile_id: &str, now: Instant) -> bool {
  state
    .agent_busy
    .get(profile_id)
    .is_some_and(|(running, ended)| {
      *running > 0 || ended.is_some_and(|ended| now.duration_since(ended) < AGENT_INPUT_GRACE)
    })
}

/// The person used `tab_id` of `profile_id` now.
pub fn note_input(profile_id: &str, tab_id: &str) {
  let now = Instant::now();
  with_state(|state| {
    if agent_acting(state, profile_id, now) {
      return;
    }
    state
      .last_input
      .insert((profile_id.to_string(), tab_id.to_string()), now);
  });
}

/// The person used `profile_id` through Donut's own view of its browser, which
/// does not say which tab.
pub fn note_view_input(profile_id: &str) {
  note_input(profile_id, "");
}

/// Starts watching the browser of `profile` on this computer, once.
pub async fn watch(profile: &crate::profile::BrowserProfile) {
  let profile_id = profile.id.to_string();
  if with_state(|state| state.watched.contains_key(&profile_id)) {
    return;
  }
  let Some(connection) = crate::cdp_target::connect_local_browser(profile).await else {
    return;
  };
  let pump_profile = profile_id.clone();
  let task = tokio::spawn(async move {
    pump(&pump_profile, connection).await;
    with_state(|state| {
      state.watched.remove(&pump_profile);
      state
        .last_input
        .retain(|(profile, _), _| profile != &pump_profile);
    });
  });
  let raced = with_state(|state| {
    if state.watched.contains_key(&profile_id) {
      true
    } else {
      state
        .watched
        .insert(profile_id.clone(), task.abort_handle());
      false
    }
  });
  if raced {
    task.abort();
  }
}

async fn pump(profile_id: &str, mut connection: crate::cdp_target::CdpConnection) {
  const ATTACH_ID: u64 = 1;
  if connection
    .send_to(
      None,
      ATTACH_ID,
      "Target.setAutoAttach",
      json!({
        "autoAttach": true,
        "waitForDebuggerOnStart": false,
        "flatten": true,
        "filter": [{ "type": "page" }],
      }),
    )
    .await
    .is_err()
  {
    return;
  }
  let mut tabs: HashMap<String, String> = HashMap::new();
  let mut next_id = ATTACH_ID + 1;
  while let Some(Ok(text)) = connection.next_text().await {
    let Ok(message) = crate::cdp_target::parse_frame(&text) else {
      continue;
    };
    match message.get("method").and_then(Value::as_str) {
      Some("Target.attachedToTarget") => {
        let params = &message["params"];
        let (Some(session), Some(tab)) = (
          params["sessionId"].as_str(),
          params["targetInfo"]["targetId"].as_str(),
        ) else {
          continue;
        };
        tabs.insert(session.to_string(), tab.to_string());
        let _ = connection
          .send_to(
            Some(session),
            next_id,
            "Wayfern.enableInputCapture",
            json!({ "trackMouseMove": true }),
          )
          .await;
        next_id += 1;
      }
      Some("Target.detachedFromTarget") => {
        if let Some(session) = message["params"]["sessionId"].as_str() {
          tabs.remove(session);
        }
      }
      Some("Wayfern.inputCaptured") => {
        if let Some(tab) = message
          .get("sessionId")
          .and_then(Value::as_str)
          .and_then(|session| tabs.get(session))
        {
          note_input(profile_id, tab);
        }
      }
      _ => {}
    }
  }
}

/// What a person did lately in each of `profile_ids`: per tab, how many
/// seconds ago they last gave input. `active` is set when the relay's policy
/// says how recent counts as now.
pub fn activity(profile_ids: &[String]) -> Vec<Value> {
  let active_within = crate::mcp_policy::current()
    .human_active_seconds
    .map(Duration::from_secs);
  let now = Instant::now();
  with_state(|state| {
    profile_ids
      .iter()
      .map(|profile_id| {
        let mut tabs: Vec<(String, u64)> = state
          .last_input
          .iter()
          .filter(|((profile, _), _)| profile == profile_id)
          .map(|((_, tab), at)| (tab.clone(), now.duration_since(*at).as_secs()))
          .collect();
        tabs.sort_by_key(|(_, ago)| *ago);
        let latest = tabs.first().map(|(_, ago)| *ago);
        let mut entry = json!({
          "profile_id": profile_id,
          "watched": state.watched.contains_key(profile_id),
          "last_input_seconds_ago": latest,
          "tabs": tabs
            .iter()
            .filter(|(tab, _)| !tab.is_empty())
            .map(|(tab, ago)| json!({ "tab_id": tab, "last_input_seconds_ago": ago }))
            .collect::<Vec<_>>(),
        });
        if let Some(within) = active_within {
          entry["active"] = json!(latest.is_some_and(|ago| ago < within.as_secs()));
        }
        entry
      })
      .collect()
  })
}

#[cfg(test)]
mod tests {
  use super::*;

  #[test]
  fn input_during_an_agent_call_is_the_agents() {
    let profile = uuid::Uuid::new_v4().to_string();
    agent_started(&profile);
    note_input(&profile, "T1");
    assert_eq!(
      activity(std::slice::from_ref(&profile))[0]["last_input_seconds_ago"],
      Value::Null
    );
    agent_finished(&profile);
    note_input(&profile, "T1");
    assert_eq!(
      activity(std::slice::from_ref(&profile))[0]["last_input_seconds_ago"],
      Value::Null
    );

    with_state(|state| {
      state.agent_busy.insert(
        profile.clone(),
        (0, Some(Instant::now() - AGENT_INPUT_GRACE * 2)),
      );
    });
    note_input(&profile, "T2");
    let seen = activity(std::slice::from_ref(&profile));
    assert_eq!(seen[0]["last_input_seconds_ago"], 0);
    assert_eq!(seen[0]["tabs"][0]["tab_id"], "T2");
    assert_eq!(seen[0]["watched"], false);
  }
}
