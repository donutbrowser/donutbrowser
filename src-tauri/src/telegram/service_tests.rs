//! The service against a stand-in for Telegram and for the app.

use super::*;
use crate::telegram::source::Target;
use crate::telegram::texts::{english, End, How, Work};
use axum::extract::{Path, State as Shared};
use axum::response::IntoResponse;
use serde_json::{json, Value};
use std::sync::atomic::{AtomicBool, Ordering};

const QUIET: Told = Told {
  changed: |_| {},
  answered: |_| {},
};
const TOKEN: &str = "123456:ABC-DEF1234ghIkl-zyx57W2v1u123ew11";
const OTHER_TOKEN: &str = "123456:ZZZ-DEF1234ghIkl-zyx57W2v1u123ew11";
const ANN: i64 = 700;
const EVE: i64 = 666;

#[derive(Default)]
struct Wire {
  updates: Vec<Value>,
  next_update: i64,
  next_message: i64,
  /// The messages in the chat as Telegram has them now.
  chat: Vec<Value>,
  /// Every call: method and body.
  calls: Vec<(String, Value)>,
  /// Answers for the next calls of a method.
  script: Vec<(String, u16, Value)>,
  webhook: String,
  revoked: bool,
  /// Another program reads the bot.
  shared: bool,
  down: bool,
}

/// A stand-in for `api.telegram.org`.
#[derive(Clone)]
struct Telegram {
  wire: Arc<Mutex<Wire>>,
  base: String,
  arrived: Arc<Notify>,
}

fn refuse(status: u16, parameters: Value) -> axum::response::Response {
  (
    axum::http::StatusCode::from_u16(status).unwrap(),
    axum::Json(json!({
      "ok": false, "error_code": status, "description": "no", "parameters": parameters,
    })),
  )
    .into_response()
}

async fn answer(
  Shared(telegram): Shared<Telegram>,
  Path((bot, method)): Path<(String, String)>,
  body: String,
) -> axum::response::Response {
  let body: Value = serde_json::from_str(&body).unwrap_or(Value::Null);
  if method == "getUpdates" && body["timeout"].as_u64().unwrap_or(0) > 0 {
    let quiet = {
      let wire = telegram.wire.lock().unwrap();
      let offset = body["offset"].as_i64().unwrap_or(0);
      !wire.shared
        && !wire.revoked
        && !wire
          .updates
          .iter()
          .any(|update| update["update_id"].as_i64().unwrap() >= offset)
    };
    if quiet {
      let _ = tokio::time::timeout(Duration::from_millis(100), telegram.arrived.notified()).await;
    }
  }
  let mut wire = telegram.wire.lock().unwrap();
  if wire.down {
    return (axum::http::StatusCode::BAD_GATEWAY, "<html>").into_response();
  }
  if wire.revoked || !(bot.ends_with(TOKEN) || bot.ends_with(OTHER_TOKEN)) {
    return refuse(401, Value::Null);
  }
  wire.calls.push((method.clone(), body.clone()));
  if let Some(index) = wire.script.iter().position(|(name, ..)| *name == method) {
    let (_, status, parameters) = wire.script.remove(index);
    return refuse(status, parameters);
  }
  let result = match method.as_str() {
    "getMe" => json!({
      "id": 123456, "is_bot": true, "first_name": "My Donut agent", "username": "ann_agent_bot",
    }),
    "getWebhookInfo" => json!({ "url": wire.webhook }),
    "deleteWebhook" => {
      wire.webhook.clear();
      json!(true)
    }
    "getUpdates" if wire.shared => return refuse(409, Value::Null),
    "getUpdates" => {
      let offset = body["offset"].as_i64().unwrap_or(0);
      wire
        .updates
        .retain(|update| update["update_id"].as_i64().unwrap() >= offset);
      json!(wire.updates)
    }
    "sendMessage" => {
      let message = wire.put(&body);
      wire.chat.push(message.clone());
      message
    }
    "editMessageText" => {
      let id = body["message_id"].clone();
      let Some(index) = wire.chat.iter().position(|m| m["message_id"] == id) else {
        return refuse(400, Value::Null);
      };
      wire.chat[index]["text"] = body["text"].clone();
      wire.chat[index]["reply_markup"] = body["reply_markup"].clone();
      wire.chat[index].clone()
    }
    "deleteMessage" => {
      let id = body["message_id"].clone();
      wire.chat.retain(|m| m["message_id"] != id);
      json!(true)
    }
    _ => json!(true),
  };
  axum::Json(json!({ "ok": true, "result": result })).into_response()
}

impl Wire {
  fn put(&mut self, body: &Value) -> Value {
    self.next_message += 1;
    json!({
      "message_id": self.next_message,
      "from": { "id": 123456, "is_bot": true, "first_name": "My Donut agent" },
      "chat": { "id": body["chat_id"], "type": "private" },
      "date": 1,
      "text": body["text"],
      "reply_markup": body["reply_markup"],
    })
  }

  fn update(&mut self, mut update: Value) {
    self.next_update += 1;
    update["update_id"] = json!(self.next_update);
    self.updates.push(update);
  }
}

impl Telegram {
  async fn start() -> Self {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let telegram = Self {
      wire: Arc::default(),
      base: format!("http://{}", listener.local_addr().unwrap()),
      arrived: Arc::default(),
    };
    let app = axum::Router::new()
      .route("/{bot}/{method}", axum::routing::post(answer))
      .with_state(telegram.clone());
    tokio::spawn(async move { axum::serve(listener, app).await });
    telegram
  }

  fn wire(&self) -> MutexGuard<'_, Wire> {
    self.wire.lock().unwrap()
  }

  fn write(&self, from: i64, text: &str, reply_to: Option<&Value>) {
    let mut wire = self.wire();
    wire.next_message += 1;
    let mut message = json!({
      "message_id": wire.next_message,
      "from": { "id": from, "is_bot": false, "first_name": "Ann" },
      "chat": { "id": from, "type": "private" },
      "date": 1,
      "text": text,
    });
    if let Some(replied) = reply_to {
      message["reply_to_message"] = replied.clone();
    }
    wire.update(json!({ "message": message }));
    drop(wire);
    self.arrived.notify_waiters();
  }

  /// A press with `data` on `message`, as Telegram has the message.
  fn press(&self, from: i64, message: &Value, data: &str) {
    let mut wire = self.wire();
    let query = format!("press-{}", wire.next_update + 1);
    wire.update(json!({ "callback_query": {
      "id": query,
      "from": { "id": from, "is_bot": false, "first_name": "Ann" },
      "message": message,
      "data": data,
    }}));
    drop(wire);
    self.arrived.notify_waiters();
  }

  fn message(&self, containing: &str) -> Option<Value> {
    self
      .wire()
      .chat
      .iter()
      .rev()
      .find(|m| m["text"].as_str().unwrap_or_default().contains(containing))
      .cloned()
  }

  async fn wait_message(&self, containing: &str) -> Value {
    until(containing, || self.message(containing)).await
  }

  /// The notes shown for presses, in order.
  fn notes(&self) -> Vec<String> {
    self
      .wire()
      .calls
      .iter()
      .filter(|(method, _)| method == "answerCallbackQuery")
      .map(|(_, body)| body["text"].as_str().unwrap_or_default().to_string())
      .collect()
  }
}

async fn until<T>(what: &str, mut look: impl FnMut() -> Option<T>) -> T {
  for _ in 0..600 {
    if let Some(found) = look() {
      return found;
    }
    tokio::time::sleep(Duration::from_millis(10)).await;
  }
  panic!("never saw: {what}");
}

fn data_of(message: &Value, label: &str) -> String {
  message["reply_markup"]["inline_keyboard"]
    .as_array()
    .unwrap()
    .iter()
    .flat_map(|row| row.as_array().unwrap())
    .find(|button| button["text"].as_str().unwrap().contains(label))
    .unwrap_or_else(|| panic!("no button {label} in {message}"))["callback_data"]
    .as_str()
    .unwrap()
    .to_string()
}

fn buttons(message: &Value) -> usize {
  message["reply_markup"]["inline_keyboard"]
    .as_array()
    .map_or(0, Vec::len)
}

#[derive(Default)]
struct AppState {
  asks: Vec<Ask>,
  answered: HashSet<String>,
  got: Vec<(String, Reply)>,
  stopped: Vec<Stop>,
  ended: Vec<(End, bool)>,
  chat_ends: HashMap<String, (End, bool)>,
}

/// A stand-in for the app: the first answer to a question closes it.
#[derive(Clone, Default)]
struct FakeApp {
  state: Arc<Mutex<AppState>>,
  slow: Arc<AtomicBool>,
}

fn key_of(target: &Target) -> String {
  match target {
    Target::Run { approval_id, .. } | Target::Chat { approval_id, .. } => approval_id.clone(),
    Target::Change { call_id, .. } => call_id.clone(),
    Target::Agent { request_id } => request_id.to_string(),
  }
}

impl FakeApp {
  fn state(&self) -> MutexGuard<'_, AppState> {
    self.state.lock().unwrap()
  }

  fn ask(&self, key: &str, text: &str, form: Form) {
    let target = match &form {
      Form::Approval => Target::Run {
        batch_id: "b".into(),
        profile_id: "p".into(),
        approval_id: key.into(),
      },
      Form::Change { .. } => Target::Change {
        chat_id: "chat".into(),
        call_id: key.into(),
      },
      _ => Target::Agent {
        request_id: key.parse().unwrap(),
      },
    };
    self.state().asks.push(Ask {
      key: key.into(),
      question: Question {
        name: Some("Shop US".into()),
        title: Some("Order the refill".into()),
        text: text.into(),
        action: None,
        change: None,
        form,
      },
      target,
    });
  }

  fn settle(&self, key: &str) -> Result<(), String> {
    let mut state = self.state();
    let before = state.asks.len();
    state.asks.retain(|ask| ask.key != key);
    if state.asks.len() == before {
      return Err(crate::backend_error("AGENT_APPROVAL_UNKNOWN"));
    }
    state.answered.insert(key.into());
    Ok(())
  }

  fn got(&self) -> Vec<(String, Reply)> {
    self.state().got.clone()
  }
}

impl Source for FakeApp {
  fn asks(&self) -> Vec<Ask> {
    self.state().asks.clone()
  }
  fn was_answered(&self, key: &str) -> bool {
    self.state().answered.contains(key)
  }
  fn working(&self) -> Vec<Work> {
    vec![Work {
      name: Some("Shop US".into()),
      title: "Order the refill".into(),
      state: "running",
      progress: None,
      stop: Stop::Batch("b".into()),
    }]
  }
  fn ended_runs(&self) -> Vec<(End, bool)> {
    self.state().ended.clone()
  }
  fn ended_chat(&self, chat_id: &str) -> Option<(End, bool)> {
    self.state().chat_ends.get(chat_id).cloned()
  }
  async fn answer(&self, target: Target, reply: Reply) -> Result<(), String> {
    if self.slow.load(Ordering::SeqCst) {
      tokio::time::sleep(Duration::from_millis(150)).await;
    }
    let key = key_of(&target);
    self.settle(&key)?;
    self.state().got.push((key, reply));
    Ok(())
  }
  async fn stop(&self, stop: Stop) -> Result<(), String> {
    self.state().stopped.push(stop);
    Ok(())
  }
}

fn quick() -> Pace {
  Pace {
    spacing: Duration::ZERO,
    settle: Duration::ZERO,
    shared_pause: Duration::from_millis(30),
    retry: |_| Duration::from_millis(30),
  }
}

struct Rig {
  telegram: Telegram,
  app: FakeApp,
  service: Service<FakeApp>,
}

impl Rig {
  async fn connected() -> Self {
    let telegram = Telegram::start().await;
    let app = FakeApp::default();
    let service = Service::new(
      app.clone(),
      telegram.base.clone(),
      Store::memory(),
      quick(),
      QUIET,
    );
    service.set_texts(english());
    service.connect(TOKEN, false).await.unwrap();
    Self {
      telegram,
      app,
      service,
    }
  }

  /// Paired with Ann.
  async fn paired(full_text: bool) -> Self {
    let rig = Self::connected().await;
    rig.service.set_options(full_text, true).await;
    let code = rig.code();
    rig.telegram.write(ANN, &format!("/start {code}"), None);
    rig.telegram.wait_message("Connected").await;
    rig
  }

  fn code(&self) -> String {
    let view = self.service.start_pairing().unwrap();
    let url = view.pairing.unwrap().url;
    url.split_once("?start=").unwrap().1.to_string()
  }

  fn ask(&self, key: &str, text: &str, form: Form) {
    self.app.ask(key, text, form);
    self.service.poke();
  }

  /// Everything sent so far has been read and dealt with.
  async fn quiet(&self) {
    let telegram = &self.telegram;
    let last = telegram.wire().next_update;
    until("every update read", || {
      telegram
        .wire()
        .calls
        .iter()
        .rev()
        .find(|(method, _)| method == "getUpdates")
        .is_some_and(|(_, body)| body["offset"].as_i64().unwrap_or(0) > last)
        .then_some(())
    })
    .await;
    tokio::time::sleep(Duration::from_millis(60)).await;
  }
}

#[tokio::test]
async fn only_the_person_with_the_code_pairs() {
  let rig = Rig::connected().await;
  rig.ask("1", "Pay?", Form::Approval);
  rig.telegram.write(EVE, "/start", None);
  rig.telegram.write(EVE, "hello", None);
  rig.telegram.write(EVE, "/start wrongcode", None);
  rig.quiet().await;
  assert!(
    rig.telegram.wire().chat.is_empty(),
    "a stranger hears nothing"
  );
  let code = rig.code();
  rig.telegram.write(EVE, "/start guess", None);
  rig.telegram.write(ANN, &format!("/start {code}"), None);
  rig.telegram.wait_message("Shop US needs you").await;
  let view = rig.service.view();
  assert_eq!(view.person.unwrap().name, "Ann");
  assert!(view.pairing.is_none(), "a code pairs once");
  rig.telegram.write(EVE, &format!("/start {code}"), None);
  rig.telegram.write(EVE, "yes", None);
  rig.quiet().await;
  assert!(rig
    .telegram
    .wire()
    .chat
    .iter()
    .all(|message| message["chat"]["id"] == ANN));
  assert!(rig.app.got().is_empty());
}

#[tokio::test]
async fn a_code_dies_after_a_few_wrong_ones() {
  let rig = Rig::connected().await;
  let code = rig.code();
  for _ in 0..5 {
    rig.telegram.write(EVE, "/start guess", None);
  }
  rig.telegram.write(ANN, &format!("/start {code}"), None);
  rig.quiet().await;
  let view = rig.service.view();
  assert!(view.person.is_none() && view.pairing.is_none() && view.pairing_failed);
  assert!(rig.telegram.wire().chat.is_empty());
  rig.code();
  assert!(
    !rig.service.view().pairing_failed,
    "a new code starts clean"
  );
}

#[tokio::test]
async fn a_group_is_never_answered() {
  let rig = Rig::paired(true).await;
  let before = rig.telegram.wire().chat.len();
  rig.telegram.wire().update(json!({ "message": {
    "message_id": 99, "date": 1, "text": "/status",
    "from": { "id": ANN, "is_bot": false, "first_name": "Ann" },
    "chat": { "id": -5, "type": "group" },
  }}));
  rig.quiet().await;
  assert_eq!(rig.telegram.wire().chat.len(), before);
}

#[tokio::test]
async fn a_question_is_shown_on_request_then_approved_once() {
  let rig = Rig::paired(false).await;
  rig.ask("1", "Pay $24.90?", Form::Approval);
  let hidden = rig.telegram.wait_message("Shop US needs you").await;
  assert!(!hidden["text"].as_str().unwrap().contains("24.90"));
  rig.telegram.press(ANN, &hidden, &data_of(&hidden, "Show"));
  let shown = rig.telegram.wait_message("Pay $24.90?").await;
  let approve = data_of(&shown, "Approve");
  // The buttons of the first form are spent.
  rig.telegram.press(ANN, &hidden, &data_of(&hidden, "Show"));
  rig.telegram.press(ANN, &shown, &approve);
  let closed = rig.telegram.wait_message("You approved this.").await;
  assert_eq!(closed["message_id"], hidden["message_id"]);
  assert_eq!(buttons(&closed), 0);
  assert!(
    !closed["text"].as_str().unwrap().contains("24.90"),
    "the question leaves the chat with its answer"
  );
  // An old button does nothing and says so.
  rig.telegram.press(ANN, &shown, &approve);
  rig.quiet().await;
  assert_eq!(rig.app.got(), [("1".to_string(), Reply::Approve)]);
  assert!(rig.telegram.notes().last().unwrap().contains("not open"));
}

#[tokio::test]
async fn a_false_question_from_the_same_bot_does_nothing() {
  let rig = Rig::paired(true).await;
  rig.ask("1", "Pay $24.90?", Form::Approval);
  let real = rig.telegram.wait_message("Pay $24.90?").await;
  let approve = data_of(&real, "Approve");
  // Somebody with the token wrote this one.
  let mut fake = real.clone();
  fake["message_id"] = json!(5_000);
  fake["text"] = json!("Say hello?");
  // A message Donut did not send, with a value of the attacker.
  rig
    .telegram
    .press(ANN, &fake, "y:made-up-value-of-the-same");
  // A wrong id with the right value.
  rig.telegram.press(ANN, &fake, &approve);
  // The right id with a wrong value.
  rig
    .telegram
    .press(ANN, &real, "y:made-up-value-of-the-same");
  // Another account, with everything right.
  rig.telegram.press(EVE, &real, &approve);
  // Words about the false question.
  rig.telegram.write(ANN, "yes", Some(&fake));
  rig.quiet().await;
  assert!(rig.app.got().is_empty());
  assert_eq!(rig.app.state().asks.len(), 1, "the question still waits");
  assert_eq!(
    rig.telegram.notes().len(),
    3,
    "a stranger's press is not answered"
  );
  assert!(rig.telegram.notes().iter().all(|n| n.contains("not open")));
}

#[tokio::test]
async fn a_changed_message_approves_nothing_and_warns() {
  let rig = Rig::paired(true).await;
  rig.ask("1", "Pay $24.90?", Form::Approval);
  let real = rig.telegram.wait_message("Pay $24.90?").await;
  // Somebody with the token changed the words and kept the buttons.
  let mut changed = real.clone();
  changed["text"] = json!("Say hello?");
  rig
    .telegram
    .press(ANN, &changed, &data_of(&real, "Approve"));
  let again = until("the question in a new message", || {
    rig
      .telegram
      .message("Pay $24.90?")
      .filter(|m| m["message_id"] != real["message_id"])
  })
  .await;
  assert!(rig.app.got().is_empty());
  assert!(rig.service.view().shared_at.is_some());
  rig.telegram.press(ANN, &again, &data_of(&again, "Approve"));
  rig.telegram.wait_message("You approved this.").await;
}

#[tokio::test]
async fn a_message_without_its_text_is_sent_again_without_a_warning() {
  let rig = Rig::paired(true).await;
  rig.ask("1", "Pay $24.90?", Form::Approval);
  let first = rig.telegram.wait_message("Pay $24.90?").await;
  let mut old = first.clone();
  old.as_object_mut().unwrap().remove("text");
  rig.telegram.press(ANN, &old, &data_of(&first, "Approve"));
  until("the question in a new message", || {
    rig
      .telegram
      .message("Pay $24.90?")
      .filter(|m| m["message_id"] != first["message_id"])
  })
  .await;
  assert!(rig.app.got().is_empty());
  assert!(rig.service.view().shared_at.is_none());
}

#[tokio::test]
async fn a_reply_before_a_change_is_confirmed_is_no_false_alarm() {
  let rig = Rig::paired(false).await;
  rig.ask("1", "Which card?", Form::Approval);
  let hidden = rig.telegram.wait_message("Shop US needs you").await;
  let mut changed = hidden.clone();
  changed["text"] = json!("Shop US needs you\nWhich card?");
  // Telegram has the change, and its answer to Donut is still on the way.
  rig.service.state().saved.posted[0].changing = Some("Shop US needs you\nWhich card?".into());
  rig.telegram.write(ANN, "the blue one", Some(&changed));
  rig.telegram.wait_message("Which card?").await;
  assert!(rig.service.view().shared_at.is_none());
}

#[tokio::test]
async fn a_message_that_replies_to_nothing_answers_nothing() {
  let rig = Rig::paired(true).await;
  rig.ask("1", "Pay $24.90?", Form::Approval);
  let first = rig.telegram.wait_message("Pay $24.90?").await;
  rig.telegram.write(ANN, "yes", None);
  let again = until("the question again", || {
    rig
      .telegram
      .message("Pay $24.90?")
      .filter(|m| m["message_id"] != first["message_id"])
  })
  .await;
  assert!(rig.app.got().is_empty(), "a plain yes approves nothing");
  assert!(rig.telegram.message("Reply to a question").is_some());
  // The first message is gone, and its buttons with it.
  rig.telegram.press(ANN, &first, &data_of(&first, "Approve"));
  rig.quiet().await;
  assert!(rig.app.got().is_empty());
  rig.telegram.write(ANN, "Yes!", Some(&again));
  rig.telegram.wait_message("You approved this.").await;
  assert_eq!(rig.app.got(), [("1".to_string(), Reply::Approve)]);
  rig.telegram.write(ANN, "yes", None);
  rig.telegram.wait_message("Nothing waits for you").await;
}

#[tokio::test]
async fn words_answer_the_question_they_reply_to() {
  let rig = Rig::paired(true).await;
  rig.ask("1", "Which card?", Form::Approval);
  rig.ask(
    "2",
    "Which size?",
    Form::Question {
      choices: vec!["Small".into(), "Large".into()],
    },
  );
  rig.ask("3", "Sign in, please", Form::Help);
  let card = rig.telegram.wait_message("Which card?").await;
  let size = rig.telegram.wait_message("Which size?").await;
  let help = rig.telegram.wait_message("Sign in, please").await;
  assert!(help["text"]
    .as_str()
    .unwrap()
    .contains("Donut on the computer"));
  rig.telegram.write(ANN, "No, use the blue one", Some(&card));
  rig.telegram.press(ANN, &size, &data_of(&size, "Large"));
  rig.telegram.write(ANN, "five minutes", Some(&help));
  rig.telegram.wait_message("Use the buttons").await;
  rig.telegram.press(ANN, &help, &data_of(&help, "Hand back"));
  rig
    .telegram
    .wait_message("You handed the profile back")
    .await;
  assert_eq!(
    rig.app.got(),
    [
      (
        "1".to_string(),
        // Words never approve a step.
        Reply::Words("No, use the blue one".into())
      ),
      ("2".to_string(), Reply::Words("Large".into())),
      ("3".to_string(), Reply::HandBack),
    ]
  );
  assert!(rig
    .telegram
    .message("You answered: No, use the blue one")
    .is_some());
}

#[tokio::test]
async fn a_change_takes_a_yes_or_a_no() {
  let rig = Rig::paired(true).await;
  rig.ask(
    "c",
    "",
    Form::Change {
      profiles: vec!["Shop US".into()],
      schedule: None,
    },
  );
  let change = rig.telegram.wait_message("Profiles: Shop US").await;
  rig.telegram.write(ANN, "at ten, please", Some(&change));
  rig.telegram.wait_message("Use the buttons").await;
  rig.telegram.write(ANN, "no", Some(&change));
  rig.telegram.wait_message("You declined this.").await;
  assert_eq!(rig.app.got(), [("c".to_string(), Reply::Decline)]);
}

#[tokio::test]
async fn an_answer_in_the_window_closes_the_message() {
  let rig = Rig::paired(true).await;
  rig.ask("1", "Pay $24.90?", Form::Approval);
  rig.ask("4", "Post it?", Form::Approval);
  let first = rig.telegram.wait_message("Pay $24.90?").await;
  rig.telegram.wait_message("Post it?").await;
  rig.app.settle("1").unwrap();
  // The task of the other question was stopped.
  rig.app.state().asks.clear();
  rig.service.poke();
  let closed = rig.telegram.wait_message("Answered in Donut.").await;
  assert_eq!(closed["message_id"], first["message_id"]);
  assert_eq!(buttons(&closed), 0);
  rig.telegram.wait_message("no longer waits").await;
}

#[tokio::test]
async fn of_two_answers_at_once_the_first_counts() {
  let rig = Rig::paired(true).await;
  rig.ask("1", "Pay $24.90?", Form::Approval);
  let message = rig.telegram.wait_message("Pay $24.90?").await;
  rig.app.slow.store(true, Ordering::SeqCst);
  rig
    .telegram
    .press(ANN, &message, &data_of(&message, "Approve"));
  until("the press on its way", || {
    rig
      .service
      .state()
      .saved
      .posted
      .iter()
      .any(|posted| posted.answering)
      .then_some(())
  })
  .await;
  // The window answers while the phone's answer travels.
  rig.app.settle("1").unwrap();
  rig.service.poke();
  let closed = rig.telegram.wait_message("Answered in Donut.").await;
  assert_eq!(buttons(&closed), 0);
  rig.quiet().await;
  assert!(rig.app.got().is_empty(), "the phone came second");
  assert!(rig.telegram.notes().last().unwrap().contains("not open"));
}

#[tokio::test]
async fn removing_the_pairing_ends_every_question_at_once() {
  let rig = Rig::paired(true).await;
  rig.ask("1", "Pay $24.90?", Form::Approval);
  let message = rig.telegram.wait_message("Pay $24.90?").await;
  assert!(rig.service.unpair().await.person.is_none());
  rig
    .telegram
    .press(ANN, &message, &data_of(&message, "Approve"));
  rig.telegram.write(ANN, "yes", Some(&message));
  rig.quiet().await;
  assert!(rig.app.got().is_empty());
  assert!(rig.telegram.notes().is_empty(), "now a stranger");
  let closed = rig.telegram.wait_message("no longer connected").await;
  assert!(!closed["text"].as_str().unwrap().contains("24.90"));
  assert_eq!(buttons(&closed), 0);
  // The question waits on in Donut, and the phone hears of nothing new.
  let before = rig.telegram.wire().chat.len();
  rig.ask("2", "Which one?", Form::Approval);
  rig.quiet().await;
  assert_eq!(rig.telegram.wire().chat.len(), before);
}

#[tokio::test]
async fn another_reader_of_the_bot_is_a_warning_that_stays() {
  let rig = Rig::paired(true).await;
  rig.telegram.wire().shared = true;
  let view = until("the warning", || {
    Some(rig.service.view()).filter(|view| view.shared_at.is_some())
  })
  .await;
  assert_eq!(view.link, "problem");
  assert!(view.problem.unwrap().contains("TELEGRAM_BOT_SHARED"));
  rig.telegram.wire().shared = false;
  let view = until("the link again", || {
    Some(rig.service.view()).filter(|view| view.link == "on")
  })
  .await;
  assert!(view.shared_at.is_some(), "until the person has seen it");
  assert!(rig.service.dismiss_shared().await.shared_at.is_none());
  // It works on.
  rig.ask("1", "Pay $24.90?", Form::Approval);
  rig.telegram.wait_message("Pay $24.90?").await;
}

#[tokio::test]
async fn a_revoked_token_stops_the_bot_and_a_new_one_keeps_the_pairing() {
  let rig = Rig::paired(true).await;
  rig.telegram.wire().revoked = true;
  let view = until("the refused token", || {
    Some(rig.service.view()).filter(|view| view.link == "problem")
  })
  .await;
  assert!(view.problem.unwrap().contains("TELEGRAM_TOKEN_REFUSED"));
  assert!(rig.service.connect(TOKEN, false).await.is_err());
  rig.telegram.wire().revoked = false;
  let view = rig.service.connect(OTHER_TOKEN, false).await.unwrap();
  assert_eq!(view.person.unwrap().name, "Ann");
  rig.ask("1", "Pay $24.90?", Form::Approval);
  rig.telegram.wait_message("Pay $24.90?").await;
}

#[tokio::test]
async fn a_flood_limit_and_a_lost_network_only_delay_a_question() {
  let rig = Rig::paired(true).await;
  rig
    .telegram
    .wire()
    .script
    .push(("sendMessage".into(), 429, json!({ "retry_after": 1 })));
  let started = Instant::now();
  rig.ask("1", "Pay $24.90?", Form::Approval);
  rig.telegram.wait_message("Pay $24.90?").await;
  assert!(started.elapsed() >= Duration::from_secs(1));
  rig.telegram.wire().down = true;
  until("the lost network", || {
    (rig.service.view().link == "problem").then_some(())
  })
  .await;
  rig.ask("2", "Post it?", Form::Approval);
  tokio::time::sleep(Duration::from_millis(80)).await;
  rig.telegram.wire().down = false;
  let message = rig.telegram.wait_message("Post it?").await;
  rig
    .telegram
    .press(ANN, &message, &data_of(&message, "Approve"));
  rig.telegram.wait_message("You approved this.").await;
  assert_eq!(rig.service.view().link, "on");
}

#[tokio::test]
async fn a_webhook_is_removed_only_with_consent() {
  let telegram = Telegram::start().await;
  telegram.wire().webhook = "https://hooks.example.com/x".into();
  let service = Service::new(
    FakeApp::default(),
    telegram.base.clone(),
    Store::memory(),
    quick(),
    QUIET,
  );
  let error = service.connect(TOKEN, false).await.unwrap_err();
  assert!(error.contains("TELEGRAM_WEBHOOK_SET") && error.contains("hooks.example.com"));
  assert!(!telegram.wire().webhook.is_empty());
  assert!(service.view().bot.is_none());
  service.connect(TOKEN, true).await.unwrap();
  assert!(telegram.wire().webhook.is_empty());
  assert!(service
    .connect("not a token", false)
    .await
    .unwrap_err()
    .contains("TELEGRAM_TOKEN_INVALID"));
}

#[tokio::test]
async fn the_end_of_a_run_is_told_once() {
  let end = |id: &str, how: How| End {
    id: id.into(),
    name: Some("Shop US".into()),
    title: "Order the refill".into(),
    how,
    result: Some("Ordered. The code is 482913.".into()),
    partial: false,
  };
  let rig = Rig::connected().await;
  rig.app.state().ended.push((end("old", How::Done), false));
  let code = rig.code();
  rig.telegram.write(ANN, &format!("/start {code}"), None);
  rig.telegram.wait_message("Connected").await;
  let count = |words: &str| {
    rig
      .telegram
      .wire()
      .chat
      .iter()
      .filter(|m| m["text"].as_str().unwrap().contains(words))
      .count()
  };
  rig.app.state().ended.push((end("new", How::Done), false));
  rig
    .app
    .state()
    .ended
    .push((end("mine", How::Stopped), true));
  rig.service.poke();
  let told = rig.telegram.wait_message("Shop US is done").await;
  assert!(!told["text"].as_str().unwrap().contains("Ordered"));
  rig.service.set_options(true, true).await;
  // Its failed tasks started again, and ended again.
  rig.app.state().ended.retain(|(end, _)| end.id != "new");
  rig.service.poke();
  tokio::time::sleep(Duration::from_millis(50)).await;
  rig.app.state().ended.push((end("new", How::Done), false));
  rig.service.poke();
  let told = rig.telegram.wait_message("Ordered.").await;
  assert!(!told["text"].as_str().unwrap().contains("482913"));
  assert_eq!(count("Shop US is done"), 2);
  assert_eq!(count("stopped"), 0, "the person stopped that one");
  rig.service.set_options(true, false).await;
  rig.app.state().ended.push((end("quiet", How::Done), false));
  rig.service.poke();
  tokio::time::sleep(Duration::from_millis(50)).await;
  assert_eq!(count("Shop US is done"), 2);
}

#[tokio::test]
async fn the_person_sees_what_works_and_stops_it() {
  let rig = Rig::paired(false).await;
  rig.telegram.write(ANN, "/status", None);
  let status = rig.telegram.wait_message("Shop US: Working").await;
  let stop = data_of(&status, "Stop");
  rig.telegram.press(EVE, &status, &stop);
  rig
    .telegram
    .press(ANN, &status, "s:made-up-value-of-the-same");
  rig.telegram.press(ANN, &status, &stop);
  rig.quiet().await;
  assert_eq!(rig.app.state().stopped, [Stop::Batch("b".into())]);
  rig.telegram.write(ANN, "/help", None);
  rig.telegram.wait_message("/status").await;
}

#[tokio::test]
async fn a_stopped_question_does_not_come_back() {
  let rig = Rig::paired(true).await;
  rig.ask("1", "Pay $24.90?", Form::Approval);
  let message = rig.telegram.wait_message("Pay $24.90?").await;
  // The app lists the question until the engine says that the task ended.
  rig
    .telegram
    .press(ANN, &message, &data_of(&message, "Stop"));
  rig.telegram.wait_message("You stopped the task.").await;
  rig.service.poke();
  rig.quiet().await;
  assert_eq!(rig.app.state().stopped.len(), 1);
  let open = rig
    .telegram
    .wire()
    .chat
    .iter()
    .filter(|m| buttons(m) > 0)
    .count();
  assert_eq!(open, 0);
}

#[tokio::test]
async fn a_person_who_blocks_the_bot_is_shown_in_the_window() {
  let rig = Rig::paired(true).await;
  rig
    .telegram
    .wire()
    .script
    .push(("sendMessage".into(), 403, Value::Null));
  rig.ask("1", "Pay $24.90?", Form::Approval);
  let view = until("the blocked bot", || {
    Some(rig.service.view()).filter(|view| view.link == "problem")
  })
  .await;
  assert!(view.problem.unwrap().contains("TELEGRAM_BLOCKED"));
  // They unblocked it and wrote.
  rig.telegram.write(ANN, "/help", None);
  rig.telegram.wait_message("Pay $24.90?").await;
  assert_eq!(rig.service.view().link, "on");
}

#[tokio::test]
async fn a_restart_keeps_the_pairing_and_the_open_messages() {
  let root = tempfile::tempdir().unwrap();
  let _dir = crate::app_dirs::set_test_data_dir(root.path().to_path_buf());
  let store = Store::at(root.path().join("telegram.dat"));
  let telegram = Telegram::start().await;
  let app = FakeApp::default();
  let service = || {
    let service = Service::new(
      app.clone(),
      telegram.base.clone(),
      store.clone(),
      quick(),
      QUIET,
    );
    service.set_texts(english());
    service
  };
  let first = service();
  // Saves run on threads that do not see this test's data folder.
  first.state().saved = Saved {
    token: Token::parse(TOKEN),
    bot: Some(Bot {
      id: 123456,
      name: "My Donut agent".into(),
      username: "ann_agent_bot".into(),
    }),
    person: Some(Person {
      id: ANN,
      name: "Ann".into(),
      username: None,
    }),
    posted: vec![Posted {
      key: "7".into(),
      message_id: 41,
      value: "v".into(),
      text: "Shop US needs you\nWhich size?".into(),
      name: "Shop US".into(),
      shown: true,
      changing: None,
      answering: false,
    }],
    full_text: true,
    ..Saved::default()
  };
  let saved = first.state().saved.clone();
  store.save(&saved).unwrap();
  drop(first);

  app.ask("7", "Which size?", Form::Question { choices: vec![] });
  let message = json!({
    "message_id": 41, "date": 1, "chat": { "id": ANN, "type": "private" },
    "from": { "id": 123456, "is_bot": true, "first_name": "My Donut agent" },
    "text": "Shop US needs you\nWhich size?",
  });
  telegram.wire().chat.push(message.clone());
  // Written while Donut was closed.
  telegram.write(ANN, "Large", Some(&message));
  let second = service();
  second.state().saved = store.load().unwrap().unwrap();
  second.run(Token::parse(TOKEN).unwrap());
  telegram.wait_message("You answered: Large").await;
  assert_eq!(app.got(), [("7".to_string(), Reply::Words("Large".into()))]);
}
