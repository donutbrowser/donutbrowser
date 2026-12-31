//! The one field for codes. A browser of the account page, another computer
//! and a new credential each show six digits, and the person types them here.
//!
//! There are two kinds. A browser and a computer draw theirs at random, and the
//! digits prove both sides to each other (`pairing`). The code of a credential
//! follows from its id, so everybody with a session can compute it. It tells
//! which credential the person means, and may never stand in for a random one,
//! or a false browser that knows it would get in. So it starts with a 0, and a
//! random one never does.

use super::callers::{self, Live};
use super::pairing::host::{self, Gave};
use super::pairing::{self, Keys, Mailbox, Open, Party};
use super::{plans, store};
use crate::agent_tasks::chat_sync::{self, ChatKey, DeviceKind};
use crate::agent_tasks::{now_ms, web};
use crate::cloud_errors::{BackendFailure, FailureCodes};
use serde::Serialize;
use std::collections::{HashMap, VecDeque};
use std::sync::{Arc, LazyLock, Mutex, MutexGuard};
use std::time::{Duration, Instant};
use tokio::task::JoinSet;
use utoipa::ToSchema;
use zeroize::Zeroizing;

pub const DIGITS: usize = 6;
/// In front of the code of a credential.
pub const OF_CREDENTIAL: char = '0';
/// The digits are tried with so many that show a code at once. Each could be a
/// false one with a guess. When there are more, nobody gets one.
const MOST_OPEN: usize = 3;
/// This computer waits for a code to be typed itself, so it has no keys to give.
const SHOWS_ONE_ITSELF: &str = "ACCESS_CODE_ELSEWHERE";
pub(super) const ERRORS: FailureCodes = FailureCodes {
  bad_request: "ACCESS_LIST_UNAVAILABLE",
  forbidden: "ACCESS_LIST_UNAVAILABLE",
  not_found: "ACCESS_LIST_UNAVAILABLE",
  conflict: "ACCESS_LIST_UNAVAILABLE",
};
/// Somebody waits for a code. The window offers the field.
const WANTED: &str = "access-code-wanted";
/// Wrong codes taken in `TRIES_IN_MS`.
const TRIES: usize = 6;
const TRIES_IN_MS: u64 = 10 * 60 * 1_000;
/// The window hears of a kind at most this often, so nobody can cover the
/// person's work with questions.
const WANTED_EVERY: Duration = Duration::from_secs(10 * 60);

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub enum Who {
  /// A browser with the account page.
  Browser,
  /// Another computer of the account that wants the synced tasks.
  Computer,
  /// An MCP credential or a connected app.
  Agent,
}

#[derive(Debug, Clone, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Wanted {
  who: Who,
  name: Option<String>,
}

static TOLD: LazyLock<Mutex<HashMap<Who, Instant>>> = LazyLock::new(Default::default);
static WRONG: Mutex<VecDeque<u64>> = Mutex::new(VecDeque::new());

/// A name for a place where the person types digits. Whoever chose it could
/// have put a code into it, and it would look like the one to type.
pub fn without_digits(name: &str) -> String {
  name
    .chars()
    .map(|c| if c.is_numeric() { '#' } else { c })
    .collect()
}

/// Somebody waits for a code: the window says so.
pub fn wanted(who: Who, name: Option<String>) {
  {
    let mut told = TOLD.lock().unwrap_or_else(|p| p.into_inner());
    if told.get(&who).is_some_and(|at| at.elapsed() < WANTED_EVERY) {
      return;
    }
    told.insert(who, Instant::now());
  }
  let _ = crate::events::emit(WANTED, Wanted { who, name });
}

/// The next account hears of those that wait for it.
pub fn forget_told() {
  TOLD.lock().unwrap_or_else(|p| p.into_inner()).clear();
}

fn wrong_codes(now: u64) -> MutexGuard<'static, VecDeque<u64>> {
  let mut wrong = WRONG.lock().unwrap_or_else(|p| p.into_inner());
  while wrong
    .front()
    .is_some_and(|at| now.saturating_sub(*at) > TRIES_IN_MS)
  {
    wrong.pop_front();
  }
  wrong
}

/// The credential that shows these digits. Two that show the same are a trick
/// or an accident, and neither gets in.
fn credential_with(live: Vec<Live>, digits: &str) -> Option<Live> {
  let mut matching = live
    .into_iter()
    .filter(|one| callers::code(&one.id) == digits);
  let found = matching.next()?;
  if matching.next().is_some() {
    log::warn!("Access code refused: two show the same digits");
    return None;
  }
  Some(found)
}

enum Found {
  Met(Open, Box<host::Met>),
  Nobody,
  /// So many show a code that some of them must be guessing.
  TooMany,
}

/// Runs the digits with those that show a code now, until one of them proves
/// that it shows these. The runs with the others go on to their end: their codes
/// are used up, and each shows the next one when it hears that. A person who has
/// several devices to let in types the codes one after the other.
async fn met_with(
  cloud: &Arc<dyn Mailbox>,
  account: &str,
  me: &Party,
  digits: &str,
  pace: pairing::Pace,
) -> Result<Found, BackendFailure> {
  let mut open = cloud.list().await?;
  open.retain(|one| one.device_id != me.id);
  if open.len() > MOST_OPEN {
    log::warn!(
      "Code not tried: too many devices show one now count={}",
      open.len()
    );
    return Ok(Found::TooMany);
  }
  let mut runs = JoinSet::new();
  for one in open {
    let (cloud, account, me) = (cloud.clone(), account.to_string(), me.clone());
    let digits = Zeroizing::new(digits.to_string());
    runs.spawn(async move {
      let met = host::meet(&*cloud, &account, &me, &digits, &one, &pace).await;
      met.map(|met| met.map(|met| (one, met)))
    });
  }
  let mut failed = None;
  while let Some(run) = runs.join_next().await {
    match run {
      Ok(Ok(Some((open, met)))) => {
        runs.detach_all();
        return Ok(Found::Met(open, Box::new(met)));
      }
      Ok(Ok(None)) => {}
      Ok(Err(e)) => failed = Some(e),
      Err(e) => log::error!("A run with a code ended early err=\"{e}\""),
    }
  }
  match failed {
    Some(e) => Err(e),
    None => Ok(Found::Nobody),
  }
}

/// Gives the other side its keys, and lets it in when it got them. None:
/// somebody else wrote the last word, and nobody is let in.
async fn let_in(
  account: &str,
  chat: &ChatKey,
  open: Open,
  met: host::Met,
) -> Result<Option<Entered>, String> {
  let cloud = &pairing::Cloud;
  let sign = match open.kind {
    DeviceKind::Web => None,
    DeviceKind::App => {
      // The first one signs from its first look at the account on.
      plans::settle().await;
      plans::signing(account).map(|key| key.named())
    }
  };
  let is_whole = open.kind == DeviceKind::Web || sign.is_some();
  if !is_whole || chat_sync::key().as_ref() != Some(chat) {
    met.refuse(cloud).await;
    // It has no key to give, because it could not read the account.
    let code = if chat_sync::waits_for_code() {
      SHOWS_ONE_ITSELF
    } else {
      "ACCESS_LIST_UNAVAILABLE"
    };
    return Err(crate::backend_error(code));
  }
  let keys = Keys {
    chat: chat.named(),
    sign,
  };
  let gave = met.finish(cloud, &keys).await;
  if gave == Gave::No {
    log::warn!("Nobody let in: the pairing was ended by somebody else");
    return Ok(None);
  }
  let entered = match open.kind {
    DeviceKind::Web => {
      let name = open.label.as_deref().map(without_digits);
      let browser = web::Browser {
        device_id: open.device_id,
        link_key: open.link_key,
        label: name.clone(),
      };
      web::allow(account, browser);
      Entered {
        who: Who::Browser,
        name,
      }
    }
    DeviceKind::App => {
      log::info!("Another computer let in computer={}", open.device_id);
      web::know(account, &open.device_id);
      Entered {
        who: Who::Computer,
        name: None,
      }
    }
  };
  // It may have the keys, so it is in the list, where the person can take it
  // out. But nobody can say that it is in.
  if gave == Gave::Unknown {
    return Err(crate::backend_error("ACCESS_LIST_UNAVAILABLE"));
  }
  Ok(Some(entered))
}

#[derive(Debug, Clone, Serialize, PartialEq, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct Entered {
  pub who: Who,
  pub name: Option<String>,
}

/// The person typed a code. What shows it gets in, on this computer. One entry
/// at a time, so that the limit counts each.
pub async fn enter(code: &str) -> Result<Entered, String> {
  let _alone = super::KEYS.lock().await;
  let account = store::account()
    .await
    .ok_or_else(|| crate::backend_error("AGENT_NOT_ENTITLED"))?;
  let now = now_ms();
  if wrong_codes(now).len() >= TRIES {
    return Err(crate::backend_error("WEB_CODE_WAIT"));
  }
  let digits: Zeroizing<String> =
    Zeroizing::new(code.chars().filter(char::is_ascii_digit).collect());
  let entered = if digits.len() != DIGITS {
    None
  } else if digits.starts_with(OF_CREDENTIAL) {
    let live = callers::live().await.map_err(|e| e.to_error_json())?;
    match credential_with(live, &digits) {
      Some(agent) => Some(Entered {
        who: Who::Agent,
        name: Some(callers::allow(&account, agent).await),
      }),
      None => None,
    }
  } else {
    enter_shown(&account, &digits).await?
  };
  let Some(entered) = entered else {
    wrong_codes(now).push_back(now);
    return Err(crate::backend_error("WEB_CODE_WRONG"));
  };
  wrong_codes(now).clear();
  Ok(entered)
}

/// The code of a browser or of another computer.
async fn enter_shown(account: &str, digits: &str) -> Result<Option<Entered>, String> {
  // The first round after the start opens what is kept for the account page.
  if chat_sync::key().is_none() {
    if let Err(e) = chat_sync::round_now().await {
      log::debug!("No synced tasks to let anybody in to err={e:?}");
    }
  }
  let here = web::link().zip(web::computer_id());
  let (Some(chat), Some((link, id))) = (chat_sync::key(), here) else {
    let waits = chat_sync::waits_for_code();
    let code = if waits {
      SHOWS_ONE_ITSELF
    } else {
      "AGENT_NOT_ENTITLED"
    };
    return Err(crate::backend_error(code));
  };
  let me = Party {
    id,
    link_key: link.key,
  };
  let cloud: Arc<dyn Mailbox> = Arc::new(pairing::Cloud);
  let found = met_with(&cloud, account, &me, digits, pairing::PACE).await;
  match found.map_err(|e| e.to_error_json())? {
    Found::Met(open, met) => let_in(account, &chat, open, *met).await,
    Found::Nobody => Ok(None),
    Found::TooMany => Err(crate::backend_error("WEB_CODES_TOO_MANY")),
  }
}

#[tauri::command]
pub async fn enter_access_code(code: String) -> Result<Entered, String> {
  enter(&code).await
}

#[cfg(test)]
mod tests {
  use super::super::pairing::guest;
  use super::super::pairing::memory::{keys, party, Memory, FAST, ME};
  use super::*;
  use std::sync::Arc;

  fn live(id: &str) -> Live {
    Live {
      id: id.into(),
      name: None,
      prefix: None,
    }
  }

  #[test]
  fn a_code_lets_in_the_credential_that_shows_it_and_no_other() {
    let digits = callers::code("mine");
    assert!(digits.starts_with(OF_CREDENTIAL) && digits.len() == DIGITS);
    let found = credential_with(vec![live("stranger"), live("mine")], &digits);
    assert_eq!(found.unwrap().id, "mine");
    assert!(credential_with(vec![live("stranger")], &digits).is_none());
    assert!(credential_with(vec![live("mine"), live("mine")], &digits).is_none());
  }

  #[test]
  fn a_name_carries_no_code() {
    for (name, shown) in [
      ("Claude Code", "Claude Code"),
      ("Donut code 482913", "Donut code ######"),
      ("４８２９１３", "######"),
      ("٤٨٢٩١٣ ①", "###### #"),
    ] {
      assert_eq!(without_digits(name), shown);
    }
  }

  struct Page {
    code: Arc<Mutex<String>>,
    ends: tokio::task::JoinHandle<guest::Ended>,
  }

  impl Page {
    fn code(&self) -> String {
      self.code.lock().unwrap().clone()
    }
  }

  fn shared(cloud: &Memory) -> Arc<dyn Mailbox> {
    Arc::new(cloud.clone())
  }

  /// So many sides that show a code, and the cloud between them.
  async fn pages(names: &[&str]) -> (Memory, Vec<Page>) {
    let parties: Vec<Party> = names.iter().map(|name| party(name)).collect();
    let cloud = Memory::with(&parties.iter().collect::<Vec<_>>());
    let pages = parties
      .into_iter()
      .map(|me| {
        let code: Arc<Mutex<String>> = Arc::default();
        let (cloud, shown) = (cloud.clone(), code.clone());
        let ends = tokio::spawn(async move {
          let show = move |text: &str| *shown.lock().unwrap() = text.to_string();
          let guest = guest::Guest {
            room: pairing::Room {
              account: ME,
              kind: DeviceKind::Web,
            },
            me: &me,
            tries: &guest::Tries::default(),
          };
          guest::wait(&cloud, &guest, &FAST, &|| true, &show).await
        });
        Page { code, ends }
      })
      .collect();
    while cloud.list().await.unwrap().len() < names.len() {
      tokio::time::sleep(FAST.look).await;
    }
    (cloud, pages)
  }

  #[tokio::test]
  async fn the_digits_find_the_one_that_shows_them_among_several() {
    let me = party("computer");
    let (cloud, mut pages) = pages(&["one", "two", "three"]).await;
    let digits = pages[1].code();
    let Found::Met(open, met) = met_with(&shared(&cloud), ME, &me, &digits, FAST)
      .await
      .unwrap()
    else {
      panic!("one of them shows it");
    };
    assert_eq!(open.device_id, "two");
    assert_eq!(met.finish(&cloud, &keys()).await, Gave::Yes);
    let page = pages.remove(1);
    assert!(matches!(page.ends.await.unwrap(), guest::Ended::Met(there, _) if there == me));
    for page in pages {
      page.ends.abort();
    }
    let nobody = met_with(&shared(&Memory::default()), ME, &me, &digits, FAST).await;
    assert!(matches!(nobody.unwrap(), Found::Nobody));
  }

  /// The person lets one in and goes on with the next. That one heard that its
  /// code is used up, and shows another.
  #[tokio::test]
  async fn two_codes_typed_one_after_the_other_let_both_in() {
    let me = party("computer");
    let (cloud, pages) = pages(&["one", "two"]).await;
    let enter = |digits: String| {
      let (cloud, me) = (cloud.clone(), me.clone());
      async move {
        let found = met_with(&shared(&cloud), ME, &me, &digits, FAST).await;
        let Found::Met(open, met) = found.unwrap() else {
          return None;
        };
        let gave = met.finish(&cloud, &keys()).await;
        (gave == Gave::Yes).then_some(open.device_id)
      }
    };
    let shows = cloud.list().await.unwrap();
    let two = shows.iter().find(|open| open.device_id == "two").unwrap();
    let used = pages[1].code();
    assert_eq!(enter(pages[0].code()).await.as_deref(), Some("one"));
    let end = Instant::now() + Duration::from_secs(5);
    let word = loop {
      if let Some(word) = cloud.last_word(&two.id) {
        break word;
      }
      assert!(Instant::now() < end, "nobody told it");
      tokio::time::sleep(FAST.look).await;
    };
    // The same as after a wrong code. Nothing in it says that another one got in.
    assert_eq!(word, r#"{"tag":""}"#);
    while pages[1].code() == used || cloud.list().await.unwrap().is_empty() {
      assert!(Instant::now() < end, "it still shows the used code");
      tokio::time::sleep(FAST.look).await;
    }
    assert_eq!(enter(pages[1].code()).await.as_deref(), Some("two"));
    for page in pages {
      assert!(matches!(page.ends.await.unwrap(), guest::Ended::Met(..)));
    }
  }

  /// A new code is no new start for whoever guesses. Codes that were used up as
  /// another device got in count like wrong ones, and after three the person has
  /// to ask for the next.
  #[tokio::test]
  async fn the_next_code_after_another_one_got_in_gives_no_more_guesses() {
    let me = party("computer");
    let (cloud, mut pages) = pages(&["one", "two"]).await;
    let fresh = async |cloud: &Memory, seen: &mut Vec<String>| {
      let end = Instant::now() + Duration::from_secs(5);
      loop {
        let open = cloud.list().await.unwrap();
        if open.len() == 2 && open.iter().all(|one| !seen.contains(&one.id)) {
          seen.extend(open.into_iter().map(|one| one.id));
          return;
        }
        assert!(Instant::now() < end, "both show another code");
        tokio::time::sleep(FAST.look).await;
      }
    };
    let mut seen = Vec::new();
    for _ in 1..guest::MOST_WRONG {
      fresh(&cloud, &mut seen).await;
      let shown = [pages[0].code(), pages[1].code()];
      let wrong = ["100000", "100001", "100002"]
        .into_iter()
        .find(|wrong| !shown.iter().any(|code| code == wrong))
        .unwrap();
      let found = met_with(&shared(&cloud), ME, &me, wrong, FAST).await;
      assert!(matches!(found.unwrap(), Found::Nobody));
    }
    fresh(&cloud, &mut seen).await;
    let digits = pages[0].code();
    let found = met_with(&shared(&cloud), ME, &me, &digits, FAST).await;
    let Found::Met(open, met) = found.unwrap() else {
      panic!("the first one shows it");
    };
    assert_eq!(open.device_id, "one");
    assert_eq!(met.finish(&cloud, &keys()).await, Gave::Yes);
    let two = pages.remove(1).ends.await.unwrap();
    assert!(matches!(two, guest::Ended::UsedUp), "{two:?}");
    assert!(cloud.list().await.unwrap().is_empty(), "and shows no more");
    let one = pages.remove(0).ends.await.unwrap();
    assert!(matches!(one, guest::Ended::Met(..)));
  }

  /// Each entry is one guess for each side that shows a code. A thief who shows
  /// many gets none, and the right code is not used up.
  #[tokio::test]
  async fn with_too_many_that_show_a_code_nobody_gets_a_guess() {
    let me = party("computer");
    let (cloud, pages) = pages(&["mine", "false-1", "false-2", "false-3"]).await;
    let before: Vec<String> = pages.iter().map(Page::code).collect();
    for _ in 0..3 {
      let found = met_with(&shared(&cloud), ME, &me, &before[0], FAST).await;
      assert!(matches!(found.unwrap(), Found::TooMany));
    }
    tokio::time::sleep(FAST.within).await;
    let after: Vec<String> = pages.iter().map(Page::code).collect();
    assert_eq!(after, before, "no code was tried");
    for page in pages {
      page.ends.abort();
    }
  }

  /// After a wrong code each side shows another one, so the same digits are
  /// never tried twice.
  #[tokio::test]
  async fn a_wrong_entry_uses_up_every_code_that_was_tried() {
    let me = party("computer");
    let (cloud, pages) = pages(&["mine", "false-1", "false-2"]).await;
    let before: Vec<String> = pages.iter().map(Page::code).collect();
    let wrong = (100_000..)
      .map(|n: u32| n.to_string())
      .find(|n| !before.contains(n))
      .unwrap();
    let found = met_with(&shared(&cloud), ME, &me, &wrong, FAST).await;
    assert!(matches!(found.unwrap(), Found::Nobody));
    tokio::time::sleep(FAST.within / 2).await;
    for (page, old) in pages.iter().zip(&before) {
      assert_ne!(&page.code(), old);
      page.ends.abort();
    }
  }
}
