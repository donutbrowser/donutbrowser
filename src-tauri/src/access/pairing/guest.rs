//! The side that shows the digits: here a new computer, on the website a
//! browser. It draws them at random and keeps them in memory.

use super::super::cpace::{Confirm, Message, Role, Setup, Share};
use super::{
  bytes, channel, session, share_of, text, Answer, Cloud, Finish, Hello, Keys, Mailbox, Pace,
  Party, Room, Step, NONCE, PACE,
};
use crate::agent_tasks::chat_sync::{self, b64, DeviceKind};
use crate::agent_tasks::{now_ms, web};
use rand::RngExt;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Mutex, MutexGuard};
use std::time::Instant;
use zeroize::Zeroizing;

/// Codes used up before the person has to ask for another. Each is one guess
/// for whoever tries.
pub const MOST_WRONG: usize = 3;
/// How long a used up code counts. Whoever makes this computer show its code
/// again and again gets no more guesses by that.
const WRONG_FOR_MS: u64 = 10 * 60 * 1_000;
/// A code stays on the screen this long after somebody looked for it.
const WANTED_MS: u64 = 10 * 60 * 1_000;

/// The codes that were used up a short time ago.
#[derive(Debug, Default)]
pub struct Tries(Mutex<Vec<u64>>);

impl Tries {
  const fn new() -> Self {
    Self(Mutex::new(Vec::new()))
  }

  fn recent(&self) -> MutexGuard<'_, Vec<u64>> {
    let mut all = self.0.lock().unwrap_or_else(|p| p.into_inner());
    let now = now_ms();
    all.retain(|at| now.saturating_sub(*at) < WRONG_FOR_MS);
    all
  }

  fn is_over(&self) -> bool {
    self.recent().len() >= MOST_WRONG
  }

  fn one_more(&self) {
    self.recent().push(now_ms());
  }

  /// The person asks for another code.
  fn start_over(&self) {
    self.recent().clear();
  }
}

/// Who shows the code.
pub struct Guest<'a> {
  pub room: Room<'a>,
  pub me: &'a Party,
  pub tries: &'a Tries,
}

/// Six digits for one run.
pub struct Shown {
  pub(super) id: String,
  pub code: Zeroizing<String>,
}

/// It answered a hello and waits for the proof of the other side.
pub struct Answered {
  run: Confirm,
  kind: DeviceKind,
  there: Party,
}

impl Answered {
  /// The computer that knew the digits, and the keys that it gives. A computer
  /// needs the one that signs too.
  pub fn ends(&self, finish: &str) -> Option<(Party, Keys)> {
    let finish: Finish = serde_json::from_str(finish).ok()?;
    let tag = bytes::<64>(&finish.tag)?;
    if !self.run.proves(Role::Initiator, &tag) {
      return None;
    }
    let keys = Keys::open(&self.run, &finish.keys?)?;
    let whole = self.kind == DeviceKind::Web || keys.sign.is_some();
    whole.then(|| (self.there.clone(), keys))
  }
}

impl Shown {
  pub fn draw() -> Self {
    let mut rng = rand::rng();
    let id: [u8; NONCE] = rng.random();
    Self {
      id: b64(&id),
      // Never a 0 in front: such a code belongs to a credential, and everybody
      // with a session can compute those.
      code: Zeroizing::new(rng.random_range(100_000..=999_999u32).to_string()),
    }
  }

  pub fn answer(&self, room: Room, me: &Party, hello: &str) -> Option<(String, Answered)> {
    let hello: Hello = serde_json::from_str(hello).ok()?;
    let session = session(&self.id, &bytes::<NONCE>(&hello.nonce)?)?;
    let (our_key, their_key) = (bytes::<32>(&me.link_key)?, bytes::<32>(&hello.link_key)?);
    if hello.computer_id == me.id || our_key == their_key {
      return None;
    }
    let channel = channel(room, &hello.computer_id, &me.id);
    let share = Share::new(&Setup {
      password: self.code.as_bytes(),
      channel: &channel,
      session: &session,
    });
    let (public, theirs) = (share.public, share_of(&hello.share)?);
    let first = Message {
      share: &theirs,
      data: &their_key,
    };
    let second = Message {
      share: &public,
      data: &our_key,
    };
    let run = Confirm::new(&session, Role::Responder, share, first, second)?;
    let answer = text(&Answer {
      share: b64(&public),
      tag: b64(&run.tag(Role::Responder)),
    });
    let there = Party {
      id: hello.computer_id,
      link_key: hello.link_key,
    };
    let kind = room.kind;
    Some((answer, Answered { run, kind, there }))
  }

  /// Somebody typed something. From here on the digits are used up, whatever
  /// comes of it.
  async fn meet(
    &self,
    cloud: &dyn Mailbox,
    guest: &Guest<'_>,
    hello: &str,
    pace: &Pace,
  ) -> Option<(Party, Keys)> {
    let (answer, answered) = self.answer(guest.room, guest.me, hello)?;
    cloud.write(&self.id, Step::Answer, answer).await.ok()?;
    let end = Instant::now() + pace.within;
    while Instant::now() < end {
      tokio::time::sleep(pace.look).await;
      let Ok(said) = cloud.read(&self.id).await else {
        continue;
      };
      if let Some(finish) = said.finish {
        return answered.ends(&finish);
      }
    }
    None
  }
}

#[derive(Debug)]
pub enum Ended {
  /// The person typed the digits on this computer, and it gave its keys.
  Met(Party, Box<Keys>),
  /// Too many wrong ones. The person asks for the next.
  UsedUp,
  /// Nobody looks at the code any more.
  NotWanted,
}

/// Shows one code after the other until one was typed on another computer.
pub async fn wait(
  cloud: &dyn Mailbox,
  guest: &Guest<'_>,
  pace: &Pace,
  wanted: &(dyn Fn() -> bool + Send + Sync),
  show: &(dyn Fn(&str) + Send + Sync),
) -> Ended {
  while !guest.tries.is_over() {
    let shown = Shown::draw();
    show(&shown.code);
    let mut said_at: Option<Instant> = None;
    let hello = loop {
      if !wanted() {
        return Ended::NotWanted;
      }
      if said_at.is_none_or(|at| at.elapsed() > pace.keep) {
        match cloud.open(&shown.id, &guest.me.id).await {
          Ok(()) => said_at = Some(Instant::now()),
          Err(e) => {
            log::debug!("Code not announced status={} code={}", e.status, e.code);
          }
        }
      }
      tokio::time::sleep(pace.look).await;
      if let Ok(Some(hello)) = cloud.read(&shown.id).await.map(|said| said.hello) {
        break hello;
      }
    };
    if let Some((there, keys)) = shown.meet(cloud, guest, &hello, pace).await {
      guest.tries.start_over();
      return Ended::Met(there, Box::new(keys));
    }
    guest.tries.one_more();
    log::warn!("A wrong code was typed for this computer, or somebody guessed. It gets another");
  }
  Ended::UsedUp
}

// ---- The code of this computer ----

#[derive(Debug, Clone, Default, PartialEq)]
pub struct State {
  pub code: Option<String>,
  pub used_up: bool,
}

static STATE: Mutex<State> = Mutex::new(State {
  code: None,
  used_up: false,
});
static TRIES: Tries = Tries::new();
static RUNS: AtomicBool = AtomicBool::new(false);
static WANTED_UNTIL: AtomicU64 = AtomicU64::new(0);

fn state() -> MutexGuard<'static, State> {
  STATE.lock().unwrap_or_else(|p| p.into_inner())
}

pub fn now_shown() -> State {
  state().clone()
}

fn set(next: State) {
  *state() = next;
  chat_sync::code_changed();
}

fn is_wanted() -> bool {
  chat_sync::waits_for_code() && now_ms() < WANTED_UNTIL.load(Ordering::SeqCst)
}

/// The person looks for the code of this computer. Over the local API a script
/// does, and it gives a guesser no more than the window does.
pub fn look() {
  WANTED_UNTIL.store(now_ms() + WANTED_MS, Ordering::SeqCst);
  run();
}

/// The person asks for another code after too many wrong ones.
pub fn again() {
  TRIES.start_over();
  look();
}

/// Shows a code while this computer waits for one and somebody looks.
pub fn run() {
  if !is_wanted() {
    return;
  }
  if TRIES.is_over() {
    if !state().used_up {
      set(State {
        code: None,
        used_up: true,
      });
    }
    return;
  }
  if RUNS.swap(true, Ordering::SeqCst) {
    return;
  }
  tauri::async_runtime::spawn(async {
    let here = web::link().zip(web::computer_id());
    let account = chat_sync::account().await;
    let ended = match (&account, here) {
      (Some(account), Some((link, id))) => {
        let me = Party {
          id,
          link_key: link.key,
        };
        let guest = Guest {
          room: Room {
            account,
            kind: DeviceKind::App,
          },
          me: &me,
          tries: &TRIES,
        };
        let show = |code: &str| {
          set(State {
            code: Some(code.to_string()),
            used_up: false,
          })
        };
        wait(&Cloud, &guest, &PACE, &is_wanted, &show).await
      }
      _ => Ended::NotWanted,
    };
    let used_up = matches!(ended, Ended::UsedUp);
    if let (Ended::Met(there, keys), Some(account)) = (ended, account) {
      log::info!("This computer was let in by computer={}", there.id);
      chat_sync::take(&account, &there, *keys).await;
    }
    set(State {
      code: None,
      used_up,
    });
    RUNS.store(false, Ordering::SeqCst);
    chat_sync::poll_soon();
  });
}
