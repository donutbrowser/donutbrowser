//! The bot at work. One task reads what the paired person sends, another
//! writes: it compares the open questions with the messages on the phone and
//! sends, changes or closes messages until both agree.
//!
//! An answer counts only from the paired account, and only for a message that
//! Donut sent: the message's id, the random value of its buttons and its text
//! must all be the ones Donut knows. Somebody with a stolen token can write to
//! the person as the same bot, so a message of its own proves nothing.

use super::api::{Api, ApiError, CallbackQuery, Message, Outgoing, Token, Update, POLL};
use super::pairing::{qr_code, random_token, Attempt, Pairing, QrCode};
use super::source::{Ask, Reply, Source};
use super::store::{Bot, Person, Posted, Saved, Store};
use super::texts::{Act, Closing, Form, Question, Stop, Texts};
use crate::log_streak::Streak;
use crate::remote_session::{jittered, reconnect_delay};
use serde::Serialize;
use std::collections::{HashMap, HashSet, VecDeque};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, Instant};
use tokio::sync::Notify;
use tokio::task::JoinHandle;

/// Characters of a button's value: 132 random bits.
const VALUE_CHARS: usize = 22;
/// Open questions shown again at once; the rest wait in Donut.
const MAX_SHOWN_AGAIN: usize = 5;
/// Tasks with a stop button in one status message.
const MAX_LISTED: usize = 10;
/// Status messages whose stop buttons still work.
const MAX_STOPS: usize = 30;
/// The backoff grows to half a minute: somebody may wait at the phone.
const MAX_BACKOFF_STEP: u32 = 5;
/// How long to leave the bot to another program that reads it.
const SHARED_PAUSE: Duration = Duration::from_secs(15);

static LINK: Streak = Streak::new(module_path!(), "Telegram poll");
static SEND: Streak = Streak::new(module_path!(), "Telegram send");
static SHARED: Streak = Streak::new(module_path!(), "Telegram exclusive poll");
static KEEP: Streak = Streak::new(module_path!(), "Telegram state save");

#[derive(Debug, Clone, Copy)]
pub struct Pace {
  /// Between two questions: Telegram allows one message a second in a chat.
  pub spacing: Duration,
  /// Changes that come together are looked at once.
  pub settle: Duration,
  pub shared_pause: Duration,
  /// Shortens the waits after a failure, in tests.
  pub retry: fn(u32) -> Duration,
}

impl Default for Pace {
  fn default() -> Self {
    Self {
      spacing: Duration::from_millis(1_050),
      settle: Duration::from_millis(150),
      shared_pause: SHARED_PAUSE,
      retry: |attempt| jittered(reconnect_delay(attempt.min(MAX_BACKOFF_STEP))),
    }
  }
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum Link {
  Off,
  Connecting,
  On,
  Problem(String),
}

/// What the window shows.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct View {
  pub bot: Option<Bot>,
  pub person: Option<PersonView>,
  /// `off`, `connecting`, `on` or `problem`.
  pub link: &'static str,
  pub problem: Option<String>,
  pub pairing: Option<PairingView>,
  /// The last code was tried wrong too often.
  pub pairing_failed: bool,
  pub full_text: bool,
  pub ends: bool,
  /// When another program read this bot, until the person has seen it.
  pub shared_at: Option<u64>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct PersonView {
  pub name: String,
  pub username: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PairingView {
  pub url: String,
  pub qr: Option<QrCode>,
  pub expires_at: u64,
}

/// A message to write that is not a new question.
#[derive(Debug, Clone)]
enum Job {
  Say(i64, Outgoing),
  Edit(i64, i64, Outgoing),
  Delete(i64, i64),
  /// Put the words of a question in its message.
  Show(String),
  Status,
}

enum Step {
  Job(Job),
  Post(Box<Ask>),
  Commands,
  Wait(Duration),
  Rest,
}

struct Running {
  api: Api,
  reader: JoinHandle<()>,
  writer: JoinHandle<()>,
}

struct State {
  saved: Saved,
  texts: Option<Texts>,
  link: Link,
  pairing: Option<Pairing>,
  pairing_failed: bool,
  running: Option<Running>,
  jobs: VecDeque<Job>,
  /// The words of the questions on the phone, to keep them when they close.
  asked: HashMap<String, Question>,
  /// Questions the phone answered or stopped, while the app still lists them,
  /// and those Telegram refused to take.
  finished: HashSet<String>,
  /// Ended runs that are no news: told, or older than the pairing.
  told: HashSet<String>,
  /// Chats that asked something on the phone, so their end goes there too.
  chats: HashSet<String>,
  /// What the stop buttons of the status messages stop, by their value.
  stops: VecDeque<(String, i64, String, Stop)>,
  /// The language the bot's command list is in.
  commands: Option<String>,
  blocked: bool,
  last_post: Option<Instant>,
}

struct Inner<S> {
  source: S,
  base: String,
  store: Store,
  pace: Pace,
  state: Mutex<State>,
  /// The writer looks again.
  wake: Notify,
  /// Telegram answers again after a failure.
  online: Notify,
  /// One write of the file at a time; each writes the newest state.
  disk: Mutex<()>,
  told: Told,
}

/// How the window hears of the phone.
#[derive(Clone, Copy)]
pub struct Told {
  pub changed: fn(&View),
  /// The phone answered a question of this profile or agent.
  pub answered: fn(&str),
}

pub struct Service<S>(Arc<Inner<S>>);

impl<S> Clone for Service<S> {
  fn clone(&self) -> Self {
    Self(self.0.clone())
  }
}

fn now_ms() -> u64 {
  std::time::SystemTime::now()
    .duration_since(std::time::UNIX_EPOCH)
    .map_or(0, |time| time.as_millis() as u64)
}

fn code_of(error: &str) -> String {
  serde_json::from_str::<serde_json::Value>(error)
    .ok()
    .and_then(|value| value.get("code")?.as_str().map(str::to_string))
    .unwrap_or_else(|| "UNKNOWN".to_string())
}

/// The question went before the answer came.
fn is_closed(code: &str) -> bool {
  matches!(
    code,
    "AGENT_APPROVAL_UNKNOWN"
      | "AGENT_REQUEST_CLOSED"
      | "AGENT_REQUEST_NOT_FOUND"
      | "AGENT_TASK_NOT_FOUND"
      | "AGENT_CHAT_NOT_FOUND"
  )
}

impl State {
  fn view(&self) -> View {
    let (link, problem) = match &self.link {
      Link::Off => ("off", None),
      Link::Connecting => ("connecting", None),
      Link::On if self.blocked => ("problem", Some(crate::backend_error("TELEGRAM_BLOCKED"))),
      Link::On => ("on", None),
      Link::Problem(code) => ("problem", Some(code.clone())),
    };
    View {
      bot: self.saved.bot.clone(),
      person: self.saved.person.as_ref().map(|person| PersonView {
        name: person.name.clone(),
        username: person.username.clone(),
      }),
      link,
      problem,
      pairing: self
        .pairing
        .as_ref()
        .zip(self.saved.bot.as_ref())
        .map(|(pairing, bot)| {
          let url = pairing.link(&bot.username);
          PairingView {
            qr: qr_code(&url),
            url,
            expires_at: pairing.expires_at,
          }
        }),
      pairing_failed: self.pairing_failed,
      full_text: self.saved.full_text,
      ends: self.saved.ends,
      shared_at: self.saved.shared_at,
    }
  }

  /// The closing message of a question that is still on the phone. Its words
  /// stay only where the person chose to have them there.
  fn closing(&self, posted: &Posted, how: &Closing) -> Option<Outgoing> {
    let question = self
      .asked
      .get(&posted.key)
      .filter(|_| self.saved.full_text && posted.shown && *how != Closing::Removed);
    Some(self.texts.as_ref()?.closed(&posted.name, question, how))
  }

  /// Take a question off the phone's list and close its message.
  fn close(&mut self, key: &str, how: &Closing) {
    let Some(index) = self.saved.posted.iter().position(|p| p.key == key) else {
      return;
    };
    let posted = self.saved.posted.remove(index);
    if let (Some(person), Some(message)) = (&self.saved.person, self.closing(&posted, how)) {
      self
        .jobs
        .push_back(Job::Edit(person.id, posted.message_id, message));
    }
    self.asked.remove(key);
  }

  /// Every message on the phone says that it is over, and nothing else goes
  /// there. Returns the messages to change.
  fn leave_phone(&mut self) -> Vec<Job> {
    let mut jobs = Vec::new();
    if let Some(person) = self.saved.person.take() {
      for posted in std::mem::take(&mut self.saved.posted) {
        if let Some(message) = self.closing(&posted, &Closing::Removed) {
          jobs.push(Job::Edit(person.id, posted.message_id, message));
        }
      }
    }
    self.jobs.clear();
    self.asked.clear();
    self.finished.clear();
    self.chats.clear();
    self.stops.clear();
    self.blocked = false;
    jobs
  }
}

impl<S: Source> Service<S> {
  pub fn new(source: S, base: String, store: Store, pace: Pace, told: Told) -> Self {
    Self(Arc::new(Inner {
      source,
      base,
      store,
      pace,
      state: Mutex::new(State {
        saved: Saved::default(),
        texts: None,
        link: Link::Off,
        pairing: None,
        pairing_failed: false,
        running: None,
        jobs: VecDeque::new(),
        asked: HashMap::new(),
        finished: HashSet::new(),
        told: HashSet::new(),
        chats: HashSet::new(),
        stops: VecDeque::new(),
        commands: None,
        blocked: false,
        last_post: None,
      }),
      wake: Notify::new(),
      online: Notify::new(),
      disk: Mutex::new(()),
      told,
    }))
  }

  fn state(&self) -> MutexGuard<'_, State> {
    self
      .0
      .state
      .lock()
      .unwrap_or_else(|poisoned| poisoned.into_inner())
  }

  /// Something in the app changed: the writer looks again.
  pub fn poke(&self) {
    self.0.wake.notify_one();
  }

  pub fn view(&self) -> View {
    self.state().view()
  }

  /// Change the state, and tell the window when what it shows changed.
  fn change<R>(&self, edit: impl FnOnce(&mut State) -> R) -> R {
    let (out, view) = {
      let mut state = self.state();
      let before = state.view();
      let out = edit(&mut state);
      let after = state.view();
      (out, (before != after).then_some(after))
    };
    if let Some(view) = view {
      (self.0.told.changed)(&view);
    }
    out
  }

  /// Write the newest state. Sealing derives a key, so off the async workers.
  async fn keep(&self) {
    let this = self.clone();
    let written = tokio::task::spawn_blocking(move || {
      let _one = this.0.disk.lock().unwrap_or_else(|p| p.into_inner());
      let saved = this.state().saved.clone();
      this.0.store.save(&saved)
    })
    .await;
    match written {
      Ok(Ok(())) => KEEP.succeeded(),
      Ok(Err(e)) => KEEP.failed(e),
      Err(e) => KEEP.failed(e),
    }
  }

  // ---- What the window asks for ----

  /// Pick up where the last run of the app stopped.
  pub async fn resume(&self) {
    let store = self.0.store.clone();
    let loaded = tokio::task::spawn_blocking(move || store.load()).await;
    let saved = match loaded {
      Ok(Ok(Some(saved))) => saved,
      Ok(Ok(None)) => return,
      Ok(Err(e)) => {
        log::warn!("Telegram state unreadable err=\"{e}\"");
        return;
      }
      Err(e) => {
        log::warn!("Telegram state unreadable err=\"{e}\"");
        return;
      }
    };
    let token = saved.token.clone();
    self.change(|state| state.saved = saved);
    if let Some(token) = token {
      self.run(token);
    }
  }

  pub fn set_texts(&self, texts: Texts) {
    self.state().texts = Some(texts);
    self.poke();
  }

  /// Check a token and start reading its bot. A bot whose messages go to a
  /// webhook is taken over only with `replace_webhook`.
  pub async fn connect(&self, token: &str, replace_webhook: bool) -> Result<View, String> {
    let token =
      Token::parse(token).ok_or_else(|| crate::backend_error("TELEGRAM_TOKEN_INVALID"))?;
    let api = Api::new(&self.0.base, token.clone());
    let me = api.me().await.map_err(|e| e.code())?;
    let username = me
      .username
      .clone()
      .filter(|_| me.is_bot)
      .ok_or_else(|| crate::backend_error("TELEGRAM_TOKEN_INVALID"))?;
    if let Some(webhook) = api.webhook().await.map_err(|e| e.code())? {
      if !replace_webhook {
        let host = url::Url::parse(&webhook)
          .ok()
          .and_then(|url| url.host_str().map(str::to_string))
          .unwrap_or_default();
        return Err(
          serde_json::json!({ "code": "TELEGRAM_WEBHOOK_SET", "params": { "host": host } })
            .to_string(),
        );
      }
      api.delete_webhook().await.map_err(|e| e.code())?;
    }
    self.halt();
    self.change(|state| {
      if state.saved.bot.as_ref().is_none_or(|bot| bot.id != me.id) {
        // Another bot: its chat is a new one, so the person pairs again.
        state.leave_phone();
        state.pairing = None;
      }
      state.saved.token = Some(token.clone());
      state.saved.bot = Some(Bot {
        id: me.id,
        name: me.first_name.clone(),
        username,
      });
      state.saved.shared_at = None;
      state.commands = None;
      state.link = Link::Connecting;
    });
    self.keep().await;
    log::info!("Telegram bot connected bot={}", me.id);
    self.run(token);
    Ok(self.view())
  }

  pub fn start_pairing(&self) -> Result<View, String> {
    let ends = self.change(|state| {
      if state.saved.bot.is_none() {
        return Err(crate::backend_error("TELEGRAM_NOT_CONNECTED"));
      }
      if state.saved.person.is_some() {
        return Ok(None);
      }
      let pairing = Pairing::new(Instant::now(), now_ms());
      let ends = pairing.ends();
      state.pairing = Some(pairing);
      state.pairing_failed = false;
      Ok(Some(ends))
    })?;
    if let Some(ends) = ends {
      let this = self.clone();
      tokio::spawn(async move {
        tokio::time::sleep_until(ends.into()).await;
        this.change(|state| {
          if state
            .pairing
            .as_ref()
            .is_some_and(|pairing| pairing.ends() == ends)
          {
            state.pairing = None;
          }
        });
      });
    }
    Ok(self.view())
  }

  /// From here on nothing the phone sends counts.
  pub async fn unpair(&self) -> View {
    self.change(|state| {
      state.pairing = None;
      let jobs = state.leave_phone();
      state.jobs.extend(jobs);
    });
    self.keep().await;
    log::info!("Telegram pairing removed");
    self.poke();
    self.view()
  }

  /// Forget the bot, the person and the token.
  pub async fn disconnect(&self) -> View {
    let running = self.halt();
    let jobs = self.change(|state| {
      let jobs = state.leave_phone();
      state.saved = Saved::default();
      state.pairing = None;
      state.pairing_failed = false;
      state.link = Link::Off;
      state.commands = None;
      state.told.clear();
      jobs
    });
    self.keep().await;
    log::info!("Telegram bot disconnected");
    if let Some(api) = running.filter(|_| !jobs.is_empty()) {
      tokio::spawn(async move {
        for job in jobs {
          if let Job::Edit(chat_id, message_id, message) = job {
            let _ = api.edit(chat_id, message_id, &message).await;
          }
        }
      });
    }
    self.view()
  }

  pub async fn set_options(&self, full_text: bool, ends: bool) -> View {
    self.change(|state| {
      state.saved.full_text = full_text;
      state.saved.ends = ends;
    });
    self.keep().await;
    self.poke();
    self.view()
  }

  /// The person has seen that another program read the bot.
  pub async fn dismiss_shared(&self) -> View {
    self.change(|state| state.saved.shared_at = None);
    self.keep().await;
    self.view()
  }

  pub async fn send_test(&self) -> Result<(), String> {
    let (api, chat_id, message) = {
      let state = self.state();
      let not_connected = || crate::backend_error("TELEGRAM_NOT_CONNECTED");
      let api = state
        .running
        .as_ref()
        .map(|running| running.api.clone())
        .ok_or_else(not_connected)?;
      let person = state.saved.person.as_ref().ok_or_else(not_connected)?;
      let texts = state.texts.as_ref().ok_or_else(not_connected)?;
      (api, person.id, texts.say("test"))
    };
    let sent = api.send(chat_id, &message).await;
    self.change(|state| match &sent {
      Ok(_) => state.blocked = false,
      Err(ApiError::Blocked) => state.blocked = true,
      Err(_) => {}
    });
    sent.map(|_| ()).map_err(|e| e.code())
  }

  /// The app quits: the questions of tasks that ended with it close on the
  /// phone too.
  pub async fn shutdown(&self, patience: Duration) {
    let (api, jobs) = {
      let asks = self.0.source.asks();
      let mut state = self.state();
      let Some(api) = state.running.as_ref().map(|running| running.api.clone()) else {
        return;
      };
      self.close_gone(&mut state, &asks);
      (api, std::mem::take(&mut state.jobs))
    };
    self.halt();
    let edits = jobs.into_iter().filter_map(|job| match job {
      Job::Edit(chat_id, message_id, message) => Some((chat_id, message_id, message)),
      _ => None,
    });
    let work = futures_util::future::join_all(edits.map(|(chat_id, message_id, message)| {
      let api = api.clone();
      async move {
        let _ = api.edit(chat_id, message_id, &message).await;
      }
    }));
    let _ = tokio::time::timeout(patience, async {
      tokio::join!(work, self.keep());
    })
    .await;
  }

  // ---- The two tasks ----

  fn run(&self, token: Token) {
    self.halt();
    let api = Api::new(&self.0.base, token);
    self.change(|state| {
      state.link = Link::Connecting;
      state.running = Some(Running {
        api: api.clone(),
        reader: tokio::spawn(self.clone().read(api.clone())),
        writer: tokio::spawn(self.clone().write(api)),
      });
    });
  }

  /// Stop both tasks. An answer that is on its way to an agent still arrives.
  fn halt(&self) -> Option<Api> {
    let running = self.state().running.take()?;
    running.reader.abort();
    running.writer.abort();
    Some(running.api)
  }

  async fn read(self, api: Api) {
    let mut offset = None;
    let mut attempt = 0u32;
    let mut hold = Duration::ZERO;
    loop {
      let error = match api.updates(offset, hold).await {
        Ok(updates) => {
          attempt = 0;
          hold = POLL;
          LINK.succeeded();
          SHARED.succeeded();
          let was_on =
            self.change(|state| std::mem::replace(&mut state.link, Link::On) == Link::On);
          if !was_on {
            self.0.online.notify_waiters();
            self.poke();
          }
          for update in updates {
            offset = Some(update.update_id + 1);
            // On a task of its own: halting the reader must not cut an
            // answer in half.
            let _ = tokio::spawn(self.clone().hear(api.clone(), update)).await;
          }
          continue;
        }
        Err(error) => error,
      };
      hold = Duration::ZERO;
      match &error {
        ApiError::Shared => SHARED.failed(&error),
        _ => LINK.failed(&error),
      }
      self.change(|state| {
        state.link = Link::Problem(error.code());
        if error == ApiError::Shared {
          state.saved.shared_at.get_or_insert_with(now_ms);
        }
      });
      match error {
        // Only a new token helps.
        ApiError::Revoked => return,
        ApiError::Shared => {
          self.keep().await;
          tokio::time::sleep(self.0.pace.shared_pause).await;
        }
        ApiError::Flood(wait) => tokio::time::sleep(wait).await,
        _ => {
          tokio::time::sleep((self.0.pace.retry)(attempt)).await;
          attempt = attempt.saturating_add(1);
        }
      }
    }
  }

  async fn write(self, api: Api) {
    let mut attempt = 0u32;
    loop {
      let step = self.next_step();
      let retry = match &step {
        Step::Rest => {
          self.0.wake.notified().await;
          tokio::time::sleep(self.0.pace.settle).await;
          continue;
        }
        Step::Wait(wait) => {
          tokio::time::sleep(*wait).await;
          continue;
        }
        Step::Job(job) => Some(job.clone()),
        Step::Post(_) | Step::Commands => None,
      };
      match self.perform(&api, step).await {
        Ok(()) => {
          SEND.succeeded();
          attempt = 0;
        }
        Err(ApiError::Flood(wait)) => {
          self.again(retry);
          log::info!("Telegram asked to wait wait_s={}", wait.as_secs());
          tokio::time::sleep(wait).await;
        }
        Err(ApiError::Blocked) => {
          SEND.failed(ApiError::Blocked);
          self.change(|state| {
            state.blocked = true;
            state.jobs.clear();
          });
        }
        // Only a new token helps, and it starts both tasks again.
        Err(error @ ApiError::Revoked) => {
          self.change(|state| state.link = Link::Problem(error.code()));
          return;
        }
        // The message is gone, or already as it should be.
        Err(error @ ApiError::Refused(_)) => {
          log::debug!("Telegram message not taken err=\"{error}\"");
        }
        Err(error) => {
          SEND.failed(&error);
          self.again(retry);
          let wait = (self.0.pace.retry)(attempt);
          let _ = tokio::time::timeout(wait, self.0.online.notified()).await;
          attempt = attempt.saturating_add(1);
        }
      }
    }
  }

  fn again(&self, job: Option<Job>) {
    if let Some(job) = job {
      self.state().jobs.push_front(job);
    }
  }

  /// Close the messages of questions that no longer wait.
  fn close_gone(&self, state: &mut State, asks: &[Ask]) {
    let gone: Vec<String> = state
      .saved
      .posted
      .iter()
      .filter(|posted| !posted.answering && !asks.iter().any(|ask| ask.key == posted.key))
      .map(|posted| posted.key.clone())
      .collect();
    for key in gone {
      let how = if self.0.source.was_answered(&key) {
        Closing::InDonut
      } else {
        Closing::Over
      };
      state.close(&key, &how);
    }
  }

  /// What to write next. Everything but a question is taken from the state
  /// here; a question stays until Telegram has it.
  fn next_step(&self) -> Step {
    let asks = self.0.source.asks();
    let ended = self.0.source.ended_runs();
    let mut state = self.state();
    if state.texts.is_none() {
      return Step::Rest;
    }
    self.close_gone(&mut state, &asks);
    if let Some(job) = state.jobs.pop_front() {
      return Step::Job(job);
    }
    if state.saved.person.is_none() || state.blocked {
      return Step::Rest;
    }
    state
      .finished
      .retain(|key| asks.iter().any(|ask| ask.key == *key));
    let next = asks.into_iter().find(|ask| {
      !state.finished.contains(&ask.key)
        && !state
          .saved
          .posted
          .iter()
          .any(|posted| posted.key == ask.key)
    });
    if let Some(ask) = next {
      let early = state
        .last_post
        .and_then(|last| self.0.pace.spacing.checked_sub(last.elapsed()))
        .filter(|wait| !wait.is_zero());
      return early.map_or_else(|| Step::Post(Box::new(ask)), Step::Wait);
    }
    if let Some(job) = self.next_end(&mut state, ended) {
      return Step::Job(job);
    }
    let language = state.texts.as_ref().map(|texts| texts.language.clone());
    if state.link == Link::On && state.commands != language {
      state.commands = language;
      return Step::Commands;
    }
    Step::Rest
  }

  /// The end of a run, or of a chat that asked something on the phone.
  fn next_end(&self, state: &mut State, ended: Vec<(super::texts::End, bool)>) -> Option<Job> {
    // A run whose failed tasks start again ends again, and that is news.
    state
      .told
      .retain(|id| ended.iter().any(|(end, _)| end.id == *id));
    let chats: Vec<String> = state.chats.iter().cloned().collect();
    let mut news: Vec<_> = ended
      .into_iter()
      .filter(|(end, _)| state.told.insert(end.id.clone()))
      .collect();
    for chat_id in chats {
      if let Some(end) = self.0.source.ended_chat(&chat_id) {
        state.chats.remove(&chat_id);
        news.push(end);
      }
    }
    if !state.saved.ends {
      return None;
    }
    let chat_id = state.saved.person.as_ref()?.id;
    let full = state.saved.full_text;
    let texts = state.texts.as_ref()?;
    let jobs: Vec<Job> = news
      .iter()
      .filter(|(_, by_person)| !by_person)
      .map(|(end, _)| Job::Say(chat_id, texts.end(end, full)))
      .collect();
    state.jobs.extend(jobs);
    state.jobs.pop_front()
  }

  async fn perform(&self, api: &Api, step: Step) -> Result<(), ApiError> {
    match step {
      Step::Rest | Step::Wait(_) => Ok(()),
      Step::Commands => {
        let texts = self.state().texts.clone().unwrap_or_default();
        api
          .set_commands(&[
            ("status", texts.word("commandStatus")),
            ("stop", texts.word("commandStop")),
            ("help", texts.word("commandHelp")),
          ])
          .await
      }
      Step::Post(ask) => self.post(api, *ask).await,
      Step::Job(Job::Say(chat_id, message)) => api.send(chat_id, &message).await.map(|_| ()),
      Step::Job(Job::Edit(chat_id, message_id, message)) => {
        api.edit(chat_id, message_id, &message).await.map(|_| ())
      }
      Step::Job(Job::Delete(chat_id, message_id)) => api.delete(chat_id, message_id).await,
      Step::Job(Job::Show(key)) => self.show(api, &key).await,
      Step::Job(Job::Status) => self.status(api).await,
    }
  }

  /// Send a question. It is on the phone's list only once Telegram gave its
  /// message an id, because an answer must name that id.
  async fn post(&self, api: &Api, ask: Ask) -> Result<(), ApiError> {
    let value = random_token(VALUE_CHARS);
    let Some((chat_id, shown, message, name)) = ({
      let state = self.state();
      state
        .saved
        .person
        .as_ref()
        .zip(state.texts.as_ref())
        .map(|(person, texts)| {
          let shown = state.saved.full_text;
          (
            person.id,
            shown,
            texts.question(&ask.question, &value, shown, ask.stop().is_some()),
            texts.name_of(&ask.question),
          )
        })
    }) else {
      return Ok(());
    };
    let sent = match api.send(chat_id, &message).await {
      Ok(sent) => sent,
      Err(ApiError::Refused(status)) => {
        log::warn!(
          "Telegram refused a question wait={} status={status}",
          ask.key
        );
        self.state().finished.insert(ask.key);
        return Ok(());
      }
      Err(error) => return Err(error),
    };
    let kept = {
      let mut state = self.state();
      state.last_post = Some(Instant::now());
      let paired = state
        .saved
        .person
        .as_ref()
        .is_some_and(|person| person.id == chat_id);
      if paired {
        if let Some(Stop::Chat(chat)) = ask.stop() {
          state.chats.insert(chat);
        }
        state.saved.posted.push(Posted {
          key: ask.key.clone(),
          message_id: sent.message_id,
          value,
          text: sent.text.unwrap_or(message.text),
          name,
          shown,
          changing: None,
          answering: false,
        });
        state.asked.insert(ask.key, ask.question);
      } else {
        // The pairing went while the message was on its way.
        state.jobs.push_back(Job::Delete(chat_id, sent.message_id));
      }
      paired
    };
    if kept {
      self.keep().await;
    }
    Ok(())
  }

  /// Put the words of a question in its message, with new buttons.
  async fn show(&self, api: &Api, key: &str) -> Result<(), ApiError> {
    let asks = self.0.source.asks();
    let value = random_token(VALUE_CHARS);
    let Some((chat_id, message_id, message)) = ({
      let state = self.state();
      asks
        .iter()
        .find(|ask| ask.key == key)
        .zip(state.saved.posted.iter().find(|posted| posted.key == key))
        .zip(state.saved.person.as_ref().zip(state.texts.as_ref()))
        .map(|((ask, posted), (person, texts))| {
          (
            person.id,
            posted.message_id,
            texts.question(&ask.question, &value, true, ask.stop().is_some()),
          )
        })
    }) else {
      // It closed meanwhile; its message is closed on the next look.
      return Ok(());
    };
    let on_message = |change: &dyn Fn(&mut Posted)| {
      self
        .state()
        .saved
        .posted
        .iter_mut()
        .filter(|posted| posted.message_id == message_id)
        .for_each(change);
    };
    // A reply can come before Telegram's answer to this change.
    on_message(&|posted| posted.changing = Some(message.text.clone()));
    let sent = api.edit(chat_id, message_id, &message).await?;
    let text = sent.text.unwrap_or(message.text);
    on_message(&|posted| {
      posted.value = value.clone();
      posted.shown = true;
      posted.text = text.clone();
      posted.changing = None;
    });
    self.keep().await;
    Ok(())
  }

  /// What works now, with a button to stop each task.
  async fn status(&self, api: &Api) -> Result<(), ApiError> {
    let mut works = self.0.source.working();
    works.truncate(MAX_LISTED);
    let waiting = self.0.source.asks().len();
    let values: Vec<String> = works.iter().map(|_| random_token(VALUE_CHARS)).collect();
    let Some((chat_id, message)) = ({
      let state = self.state();
      state
        .saved
        .person
        .as_ref()
        .zip(state.texts.as_ref())
        .map(|(person, texts)| {
          (
            person.id,
            texts.working(&works, &values, waiting, state.saved.full_text),
          )
        })
    }) else {
      return Ok(());
    };
    let sent = api.send(chat_id, &message).await?;
    let text = sent.text.unwrap_or(message.text);
    let mut state = self.state();
    for (work, value) in works.into_iter().zip(values) {
      state
        .stops
        .push_back((value, sent.message_id, text.clone(), work.stop));
    }
    while state.stops.len() > MAX_STOPS {
      state.stops.pop_front();
    }
    Ok(())
  }

  // ---- What the person sends ----

  async fn hear(self, api: Api, update: Update) {
    if let Some(press) = update.callback_query {
      self.pressed(&api, press).await;
    } else if let Some(message) = update.message {
      self.wrote(message).await;
    }
    self.poke();
  }

  fn is_paired_with(&self, user_id: i64) -> bool {
    self
      .state()
      .saved
      .person
      .as_ref()
      .is_some_and(|person| person.id == user_id)
  }

  async fn wrote(&self, message: Message) {
    // A private chat has the id of the person in it.
    let Some(from) = message
      .from
      .as_ref()
      .filter(|from| !from.is_bot && message.chat.kind == "private" && message.chat.id == from.id)
    else {
      return;
    };
    let text = message.text.as_deref().unwrap_or_default().trim();
    if let Some(code) = text.strip_prefix("/start ") {
      if self.pair(code.trim(), Person::from(from)).await {
        return;
      }
    }
    // Nobody else gets an answer, not even that the bot is private.
    if !self.is_paired_with(from.id) {
      return;
    }
    self.change(|state| state.blocked = false);
    if let Some(command) = text.strip_prefix('/') {
      let command = command
        .split(|c: char| c == '@' || c.is_whitespace())
        .next()
        .unwrap_or_default()
        .to_lowercase();
      let mut state = self.state();
      match command.as_str() {
        "status" | "stop" => state.jobs.push_back(Job::Status),
        _ => {
          let help = state.texts.as_ref().map(|texts| texts.say("help"));
          state
            .jobs
            .extend(help.map(|message| Job::Say(from.id, message)));
        }
      }
      return;
    }
    let question = message
      .reply_to_message
      .as_deref()
      .and_then(|replied| self.question_of(replied, None));
    match question {
      Some(posted) => self.replied(&posted, text, from.id).await,
      // Words that name no question of Donut answer none: a false question
      // from the same bot could be what they are about.
      None => self.ask_again(from.id),
    }
  }

  /// The open question a message is, when Donut sent it: the same id, the
  /// same text and, for a button, the same value.
  fn question_of(&self, message: &Message, value: Option<&str>) -> Option<Posted> {
    let posted = self
      .state()
      .saved
      .posted
      .iter()
      .find(|posted| {
        posted.message_id == message.message_id && value.is_none_or(|value| value == posted.value)
      })
      .cloned()?;
    // Telegram leaves the text of an old message out.
    let known = message
      .text
      .as_ref()
      .map(|text| *text == posted.text || Some(text) == posted.changing.as_ref());
    if known == Some(true) {
      return Some(posted);
    }
    // The id is right and the words are not what Donut wrote there: somebody
    // with the token changed the message.
    let tampered = known == Some(false);
    if tampered {
      log::warn!(
        "Telegram message changed by another program wait={}",
        posted.key
      );
    }
    self.change(|state| {
      if tampered {
        state.saved.shared_at.get_or_insert_with(now_ms);
      }
      state
        .saved
        .posted
        .retain(|known| known.message_id != posted.message_id);
      if let Some(person) = &state.saved.person {
        // The question goes out again, in a message of its own.
        state
          .jobs
          .push_back(Job::Delete(person.id, posted.message_id));
      }
    });
    None
  }

  /// Send the open questions again, at the end of the chat.
  fn ask_again(&self, chat_id: i64) {
    let open = self.0.source.asks();
    let mut state = self.state();
    let Some(texts) = state.texts.clone() else {
      return;
    };
    if open.is_empty() {
      state
        .jobs
        .push_back(Job::Say(chat_id, texts.say("nothingWaits")));
      return;
    }
    let mut again = Vec::new();
    state.saved.posted.retain(|posted| {
      let repeat = !posted.answering && again.len() < MAX_SHOWN_AGAIN;
      if repeat {
        again.push(Job::Delete(chat_id, posted.message_id));
      }
      !repeat
    });
    state.jobs.extend(again);
    let mut words = texts.word("openAgain").to_string();
    let more = open.len().saturating_sub(MAX_SHOWN_AGAIN);
    if more > 0 {
      words.push('\n');
      words.push_str(&texts.fill("moreWait", &[("count", &more.to_string())]));
    }
    state.jobs.push_back(Job::Say(chat_id, texts.plain(words)));
  }

  async fn pair(&self, code: &str, person: Person) -> bool {
    let ended: HashSet<String> = self
      .0
      .source
      .ended_runs()
      .into_iter()
      .map(|(end, _)| end.id)
      .collect();
    let paired = self.change(|state| {
      let Some(pairing) = state.pairing.as_mut() else {
        return false;
      };
      match pairing.attempt(code, Instant::now()) {
        Attempt::Wrong => return false,
        Attempt::Void => {
          state.pairing = None;
          state.pairing_failed = true;
          return false;
        }
        Attempt::Paired => {}
      }
      state.pairing = None;
      state.pairing_failed = false;
      state.leave_phone();
      if let Some(texts) = &state.texts {
        state
          .jobs
          .push_back(Job::Say(person.id, texts.say("paired")));
      }
      state.saved.person = Some(person);
      state.told = ended;
      true
    });
    if paired {
      self.keep().await;
      log::info!("Telegram paired");
    }
    paired
  }

  async fn pressed(&self, api: &Api, press: CallbackQuery) {
    if !self.is_paired_with(press.from.id) {
      return;
    }
    self.change(|state| state.blocked = false);
    let note = self.act(&press).await;
    let words = note.and_then(|key| {
      let state = self.state();
      state
        .texts
        .as_ref()
        .map(|texts| texts.word(key).to_string())
    });
    // The button waits for this. An old press has no one waiting.
    if let Err(error) = api.answer_press(&press.id, words.as_deref()).await {
      log::debug!("Telegram press not answered err=\"{error}\"");
    }
  }

  /// Do what a button says. Returns the word to show the person.
  async fn act(&self, press: &CallbackQuery) -> Option<&'static str> {
    const NOT_OPEN: Option<&str> = Some("notOpen");
    let Some((message, (act, value))) = press
      .message
      .as_ref()
      .filter(|message| message.chat.id == press.from.id)
      .zip(press.data.as_deref().and_then(Act::parse))
    else {
      return NOT_OPEN;
    };
    if act == Act::Stop {
      let stop = self
        .state()
        .stops
        .iter()
        .find(|(known, id, text, _)| {
          known == value
            && *id == message.message_id
            && message.text.as_deref() == Some(text.as_str())
        })
        .map(|(_, _, _, stop)| stop.clone());
      if let Some(stop) = stop {
        return Some(self.stop(stop).await);
      }
    }
    let Some(posted) = self.question_of(message, Some(value)) else {
      return NOT_OPEN;
    };
    let Some(ask) = self.open_ask(&posted.key) else {
      return NOT_OPEN;
    };
    // The buttons that decide come with the words of the question.
    if act != Act::Show && !posted.shown {
      return NOT_OPEN;
    }
    let (reply, closing) = match (act, &ask.question.form) {
      (Act::Show, _) => {
        self.state().jobs.push_back(Job::Show(posted.key));
        return None;
      }
      (Act::Stop, _) => {
        let stop = ask.stop()?;
        let word = self.stop(stop).await;
        if word == "stopping" {
          let mut state = self.state();
          state.finished.insert(ask.key.clone());
          state.close(&ask.key, &Closing::Stopped);
        }
        return Some(word);
      }
      (Act::Approve, Form::Approval | Form::Change { .. }) => (Reply::Approve, Closing::Approved),
      (Act::Decline, Form::Approval | Form::Change { .. }) => (Reply::Decline, Closing::Declined),
      (Act::HandBack, Form::Help) => (Reply::HandBack, Closing::HandedBack),
      (Act::Dismiss, Form::Help | Form::Question { .. }) => (Reply::Dismiss, Closing::Dismissed),
      (Act::Choice(index), Form::Question { choices }) => {
        let choice = choices.get(index)?.clone();
        (Reply::Words(choice.clone()), Closing::Answered(choice))
      }
      _ => return NOT_OPEN,
    };
    self.settle(ask, reply, closing).await.err()
  }

  fn open_ask(&self, key: &str) -> Option<Ask> {
    self.0.source.asks().into_iter().find(|ask| ask.key == key)
  }

  async fn stop(&self, stop: Stop) -> &'static str {
    let what = match &stop {
      Stop::Run { batch_id, .. } | Stop::Batch(batch_id) => format!("batch={batch_id}"),
      Stop::Chat(chat_id) => format!("chat={chat_id}"),
    };
    match self.0.source.stop(stop).await {
      Ok(()) => {
        log::info!("Telegram stopped a task {what}");
        "stopping"
      }
      Err(error) if is_closed(&code_of(&error)) => "notOpen",
      Err(error) => {
        log::warn!("Telegram stop failed {what} err={}", code_of(&error));
        "failed"
      }
    }
  }

  /// Words that reply to a question.
  async fn replied(&self, posted: &Posted, text: &str, chat_id: i64) {
    let say = |key: &str| {
      let mut state = self.state();
      let message = state.texts.as_ref().map(|texts| texts.say(key));
      state
        .jobs
        .extend(message.map(|message| Job::Say(chat_id, message)));
    };
    let Some(ask) = self.open_ask(&posted.key) else {
      say("notOpen");
      return;
    };
    if !posted.shown {
      // They have not read what they would answer.
      self.state().jobs.push_back(Job::Show(posted.key.clone()));
      return;
    }
    if text.is_empty() {
      say("useButtons");
      return;
    }
    let texts = self.state().texts.clone().unwrap_or_default();
    let words = || {
      (
        Reply::Words(text.to_string()),
        Closing::Answered(text.to_string()),
      )
    };
    let (reply, closing) = match &ask.question.form {
      Form::Approval | Form::Change { .. } if texts.is_yes(text) => {
        (Reply::Approve, Closing::Approved)
      }
      Form::Approval | Form::Change { .. } if texts.is_no(text) => {
        (Reply::Decline, Closing::Declined)
      }
      Form::Approval | Form::Question { .. } => words(),
      Form::Change { .. } | Form::Help => {
        say("useButtons");
        return;
      }
    };
    if let Err(word) = self.settle(ask, reply, closing).await {
      say(word);
    }
  }

  /// Give the agent the answer. The first answer counts: one from the window
  /// a moment earlier closes the question, and this one says so.
  async fn settle(&self, ask: Ask, reply: Reply, closing: Closing) -> Result<(), &'static str> {
    let claimed = {
      let mut state = self.state();
      let paired = state.saved.person.is_some();
      state
        .saved
        .posted
        .iter_mut()
        .find(|posted| posted.key == ask.key && !posted.answering)
        .filter(|_| paired)
        .map(|posted| posted.answering = true)
        .is_some()
    };
    if !claimed {
      return Err("notOpen");
    }
    let outcome = self.0.source.answer(ask.target.clone(), reply).await;
    let result = {
      let mut state = self.state();
      if let Some(posted) = state
        .saved
        .posted
        .iter_mut()
        .find(|posted| posted.key == ask.key)
      {
        posted.answering = false;
      }
      match outcome {
        Ok(()) => {
          state.finished.insert(ask.key.clone());
          state.close(&ask.key, &closing);
          Ok(())
        }
        Err(error) => {
          let code = code_of(&error);
          if is_closed(&code) {
            Err("notOpen")
          } else {
            log::warn!("Telegram answer failed wait={} err={code}", ask.key);
            Err("failed")
          }
        }
      }
    };
    if result.is_ok() {
      log::info!("Telegram answer delivered wait={}", ask.key);
      (self.0.told.answered)(ask.question.name.as_deref().unwrap_or_default());
      self.keep().await;
    }
    result
  }
}

#[cfg(test)]
#[path = "service_tests.rs"]
mod tests;
