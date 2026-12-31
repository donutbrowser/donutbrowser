//! Which tab an MCP tool call acts on.
//!
//! A call may name its tab (`tab_id`). Without one, each MCP session keeps
//! acting on the tab it acted on last, per profile. When that tab is gone the
//! call fails with `TAB_GONE`: a person sharing the profile may have closed it,
//! and acting on whatever tab they look at now would be acting on theirs.

use std::collections::HashMap;
use std::future::Future;
use std::sync::Mutex;

/// What the running tool call asked for.
pub struct CallScope {
  pub session: Option<String>,
  /// Who holds the secrets this call may use.
  pub holder: Option<String>,
  /// The tab the call named.
  pub requested: Option<String>,
  /// Whether the tool acts on one page. Browser-wide tools (downloads, tab
  /// lists) take any page and never fail with `TAB_GONE`.
  pub page_tool: bool,
  used: Mutex<Option<String>>,
}

tokio::task_local! {
  static CALL: CallScope;
}

/// The tab each session acts on, by `(session, profile)`.
static SESSION_TABS: Mutex<Option<HashMap<(String, String), String>>> = Mutex::new(None);

fn with_tabs<T>(f: impl FnOnce(&mut HashMap<(String, String), String>) -> T) -> T {
  let mut guard = SESSION_TABS
    .lock()
    .unwrap_or_else(std::sync::PoisonError::into_inner);
  f(guard.get_or_insert_with(HashMap::new))
}

/// Runs `call` with its tab choice, and answers the tab it acted on.
pub async fn run<F: Future>(
  session: Option<&str>,
  holder: Option<&str>,
  requested: Option<&str>,
  page_tool: bool,
  call: F,
) -> (F::Output, Option<String>) {
  let scope = CallScope {
    session: session.map(str::to_string),
    holder: holder.map(str::to_string),
    requested: requested
      .map(str::trim)
      .filter(|id| !id.is_empty())
      .map(str::to_string),
    page_tool,
    used: Mutex::new(None),
  };
  CALL
    .scope(scope, async {
      let output = call.await;
      let used = CALL.with(|scope| {
        scope
          .used
          .lock()
          .unwrap_or_else(std::sync::PoisonError::into_inner)
          .clone()
      });
      (output, used)
    })
    .await
}

/// What the running call wants of `profile_id`'s tabs.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Wanted {
  /// This tab and no other.
  Tab(String),
  /// Any page; the one picked becomes the session's tab.
  Any,
}

pub fn wanted(profile_id: &str) -> Wanted {
  CALL
    .try_with(|scope| {
      if let Some(tab) = &scope.requested {
        return Wanted::Tab(tab.clone());
      }
      if !scope.page_tool {
        return Wanted::Any;
      }
      match &scope.session {
        Some(session) => with_tabs(|tabs| {
          tabs
            .get(&(session.clone(), profile_id.to_string()))
            .cloned()
        })
        .map_or(Wanted::Any, Wanted::Tab),
        None => Wanted::Any,
      }
    })
    .unwrap_or(Wanted::Any)
}

/// The running call acted on `tab_id` of `profile_id`. For a page tool it is
/// the session's tab from now on.
pub fn note_used(profile_id: &str, tab_id: &str) {
  let _ = CALL.try_with(|scope| {
    *scope
      .used
      .lock()
      .unwrap_or_else(std::sync::PoisonError::into_inner) = Some(tab_id.to_string());
    if let (Some(session), true) = (&scope.session, scope.page_tool || scope.requested.is_some()) {
      set_session_tab(session, profile_id, Some(tab_id));
    }
  });
}

/// The session's tab of `profile_id` is `tab_id` from now on, or none.
pub fn set_session_tab(session: &str, profile_id: &str, tab_id: Option<&str>) {
  with_tabs(|tabs| {
    let key = (session.to_string(), profile_id.to_string());
    match tab_id {
      Some(tab) => tabs.insert(key, tab.to_string()),
      None => tabs.remove(&key),
    };
  });
}

/// The tab the running call has acted on so far.
pub fn used_tab() -> Option<String> {
  CALL
    .try_with(|scope| {
      scope
        .used
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .clone()
    })
    .ok()
    .flatten()
}

/// The running call's session, if it has one.
pub fn session() -> Option<String> {
  CALL.try_with(|scope| scope.session.clone()).ok().flatten()
}

/// Who holds the secrets the running call may use.
pub fn holder() -> Option<String> {
  CALL.try_with(|scope| scope.holder.clone()).ok().flatten()
}

/// The profiles a session has acted on.
pub fn session_profiles(session: &str) -> Vec<String> {
  let mut profiles: Vec<String> = with_tabs(|tabs| {
    tabs
      .keys()
      .filter(|(owner, _)| owner == session)
      .map(|(_, profile)| profile.clone())
      .collect()
  });
  profiles.sort();
  profiles
}

pub fn session_ended(session: &str) {
  with_tabs(|tabs| tabs.retain(|(owner, _), _| owner != session));
}

/// The `{"code":"TAB_GONE"}` error for `tab_id`.
pub fn gone_error(tab_id: &str) -> String {
  serde_json::json!({ "code": "TAB_GONE", "params": { "tab_id": tab_id } }).to_string()
}

#[cfg(test)]
mod tests {
  use super::*;

  #[tokio::test]
  async fn a_session_keeps_its_tab_and_a_named_tab_wins() {
    let session = uuid::Uuid::new_v4().to_string();
    let profile = "p-scope";
    let (first, used) = run(Some(&session), None, None, true, async {
      let wanted = wanted(profile);
      note_used(profile, "T1");
      wanted
    })
    .await;
    assert_eq!(first, Wanted::Any);
    assert_eq!(used.as_deref(), Some("T1"));

    let (again, _) = run(Some(&session), None, None, true, async { wanted(profile) }).await;
    assert_eq!(again, Wanted::Tab("T1".to_string()));

    let (named, _) = run(Some(&session), None, Some("T2"), true, async {
      wanted(profile)
    })
    .await;
    assert_eq!(named, Wanted::Tab("T2".to_string()));

    let (browser_wide, _) = run(Some(&session), None, None, false, async { wanted(profile) }).await;
    assert_eq!(browser_wide, Wanted::Any);

    let (other_session, _) = run(Some("someone-else"), None, None, true, async {
      wanted(profile)
    })
    .await;
    assert_eq!(other_session, Wanted::Any);

    session_ended(&session);
    let (after_end, _) = run(Some(&session), None, None, true, async { wanted(profile) }).await;
    assert_eq!(after_end, Wanted::Any);
  }

  #[test]
  fn outside_a_call_any_tab_will_do() {
    assert_eq!(wanted("p"), Wanted::Any);
    note_used("p", "T");
    assert_eq!(session(), None);
  }
}
