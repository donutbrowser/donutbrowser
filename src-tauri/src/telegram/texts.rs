//! What Donut writes on the phone, in the language of the app. The window
//! gives the words, so they have one home, with every other text of the app.

use super::api::{Button, Look, Outgoing};
use super::safe::mask;
use serde::Deserialize;
use std::collections::BTreeMap;

/// Telegram counts a message's length in UTF-16 units.
const MAX_MESSAGE: usize = 4_096;
/// Room for the question itself, with its headline, task and closing lines.
const MAX_QUESTION: usize = 3_000;
/// Room for the text that goes out, beside its question.
const MAX_CONTENT: usize = 2_400;
const MAX_RESULT: usize = 1_500;
const MAX_TITLE: usize = 200;
const MAX_ANSWER: usize = 300;
const MAX_BUTTON: usize = 60;
const MAX_NAME: usize = 80;
/// Names listed for a change before the rest is a number.
const MAX_NAMES: usize = 5;

/// The words of the phone messages: `telegram.phone` of the app's language,
/// with the ones the window uses too. `status.` and `changes.` hold a group.
#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize)]
pub struct Texts {
  pub language: String,
  pub words: BTreeMap<String, String>,
}

/// Every word the messages need. A set without one of them is refused.
pub const WORDS: &[&str] = &[
  "needsYou",
  "someAgent",
  "show",
  "approve",
  "decline",
  "stop",
  "dismiss",
  "handBack",
  "replyHint",
  "atComputer",
  "onlyInDonut",
  "cut",
  "approved",
  "declined",
  "answered",
  "stopped",
  "handedBack",
  "dismissed",
  "answeredInDonut",
  "over",
  "notOpen",
  "openAgain",
  "useButtons",
  "nothingWaits",
  "moreWait",
  "failed",
  "profiles",
  "schedule",
  "aRun",
  "endDone",
  "endFailed",
  "endStopped",
  "endNoCredits",
  "endBudget",
  "endMany",
  "endCounts",
  "seeWhy",
  "notComplete",
  "lookFirst",
  "working",
  "workingNone",
  "waiting",
  "progress",
  "stopOne",
  "stopping",
  "paired",
  "help",
  "removed",
  "test",
  "commandStatus",
  "commandStop",
  "commandHelp",
  "yesWords",
  "noWords",
  "status.queued",
  "status.launching",
  "status.running",
  "status.paused",
  "status.needs_approval",
  "effects.post",
  "effects.message",
  "effects.payment",
  "effects.delete",
  "effects.account",
  "effects.other",
  "changes.routines.save",
  "changes.routines.run",
  "changes.routines.delete",
  "changes.tasks.run",
];

impl Texts {
  pub fn complete(&self) -> bool {
    WORDS
      .iter()
      .all(|word| self.words.get(*word).is_some_and(|text| !text.is_empty()))
  }

  pub fn word(&self, key: &str) -> &str {
    self.words.get(key).map_or("", String::as_str)
  }

  pub fn fill(&self, key: &str, values: &[(&str, &str)]) -> String {
    let mut text = self.word(key).to_string();
    for (name, value) in values {
      text = text.replace(&format!("{{{{{name}}}}}"), value);
    }
    text
  }

  /// Whether `answer` is nothing but a word of the list `key`.
  fn says(&self, key: &str, answer: &str) -> bool {
    let plain = |text: &str| {
      text
        .trim()
        .trim_matches(|c: char| c.is_ascii_punctuation() || matches!(c, '。' | '！' | '、'))
        .to_lowercase()
    };
    let answer = plain(answer);
    !answer.is_empty()
      && self
        .word(key)
        .split([',', '、', '，'])
        .any(|word| plain(word) == answer)
  }

  pub fn is_yes(&self, answer: &str) -> bool {
    self.says("yesWords", answer)
  }

  pub fn is_no(&self, answer: &str) -> bool {
    self.says("noWords", answer)
  }
}

fn units(text: &str) -> usize {
  text.encode_utf16().count()
}

/// `text` in at most `max` UTF-16 units. Returns whether it was cut.
pub fn cut(text: &str, max: usize) -> (String, bool) {
  let text = text.trim();
  if units(text) <= max {
    return (text.to_string(), false);
  }
  let mut out = String::new();
  let mut room = max.saturating_sub(1);
  for c in text.chars() {
    let size = c.len_utf16();
    if size > room {
      break;
    }
    room -= size;
    out.push(c);
  }
  (format!("{}…", out.trim_end()), true)
}

fn one_line(text: &str, max: usize) -> String {
  let flat = text.split_whitespace().collect::<Vec<_>>().join(" ");
  cut(&mask(&flat), max).0
}

/// What an answer to a question can be.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Form {
  /// Yes or no to a step, or an answer in words.
  Approval,
  /// Yes or no to a change in the app.
  Change {
    profiles: Vec<String>,
    schedule: Option<String>,
  },
  /// A connected agent asks: one of its choices, or words.
  Question { choices: Vec<String> },
  /// A connected agent needs a person at the profile's window.
  Help,
}

/// What a yes lets the agent do.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Action {
  /// A key under `effects.`; one the app does not know reads as `other`.
  pub effect: String,
  pub host: Option<String>,
  pub control: Option<String>,
  /// The whole text that goes out.
  pub content: Option<String>,
}

impl Action {
  /// Whether the phone can show every word that goes out. A person never
  /// approves here what they cannot read here.
  fn shows_all(&self) -> bool {
    self
      .content
      .as_deref()
      .is_none_or(|content| mask(content) == content && units(content.trim()) <= MAX_CONTENT)
  }
}

/// A question as the phone shows it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Question {
  /// The profile, else the agent that asks.
  pub name: Option<String>,
  /// The task, or the agent that asks about a profile.
  pub title: Option<String>,
  pub text: String,
  /// For an action outside the browser: what it does and what goes out.
  pub action: Option<Action>,
  /// For a change: which one, a key under `changes.`, and what it is about.
  pub change: Option<(String, String)>,
  pub form: Form,
}

/// How a question ended, for its message on the phone.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Closing {
  Approved,
  Declined,
  Answered(String),
  Stopped,
  HandedBack,
  Dismissed,
  /// Somebody answered in the window.
  InDonut,
  /// The task went, and the question with it.
  Over,
  /// The person removed this phone.
  Removed,
}

/// What a button does. The letter is what its data starts with.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Act {
  Show,
  Approve,
  Decline,
  Choice(usize),
  HandBack,
  Dismiss,
  Stop,
}

impl Act {
  pub fn data(self, value: &str) -> String {
    let letter = match self {
      Self::Show => "q".to_string(),
      Self::Approve => "y".to_string(),
      Self::Decline => "n".to_string(),
      Self::Choice(index) => format!("c{index}"),
      Self::HandBack => "h".to_string(),
      Self::Dismiss => "x".to_string(),
      Self::Stop => "s".to_string(),
    };
    format!("{letter}:{value}")
  }

  pub fn parse(data: &str) -> Option<(Self, &str)> {
    let (letter, value) = data.split_once(':')?;
    let act = match letter {
      "q" => Self::Show,
      "y" => Self::Approve,
      "n" => Self::Decline,
      "h" => Self::HandBack,
      "x" => Self::Dismiss,
      "s" => Self::Stop,
      _ => Self::Choice(letter.strip_prefix('c')?.parse().ok()?),
    };
    Some((act, value))
  }
}

/// Whether a question is about a captcha or a sign-in, which only a person
/// at the profile's window can do. The engine sends its question in words
/// only, so this looks for the words.
fn needs_window(text: &str) -> bool {
  const WORDS: &[&str] = &[
    "captcha",
    "капч",
    "キャプチャ",
    "캡차",
    "sign in",
    "sign-in",
    "log in",
    "login",
    "anmeld",
    "iniciar sesión",
    "connecter",
    "fazer login",
    "войти",
    "войдите",
    "oturum aç",
    "giriş yap",
    "đăng nhập",
    "ログイン",
    "로그인",
    "登录",
    "登入",
  ];
  let text = text.to_lowercase();
  WORDS.iter().any(|word| text.contains(word))
}

fn button(text: &str, act: Act, value: &str, look: Look) -> Button {
  Button {
    text: cut(text, MAX_BUTTON).0,
    data: act.data(value),
    look,
  }
}

fn names(list: &[String]) -> String {
  let shown: Vec<String> = list
    .iter()
    .take(MAX_NAMES)
    .map(|name| one_line(name, MAX_NAME))
    .collect();
  let more = list.len().saturating_sub(MAX_NAMES);
  if more == 0 {
    shown.join(", ")
  } else {
    format!("{} +{more}", shown.join(", "))
  }
}

impl Texts {
  fn headline(&self, question: &Question) -> String {
    let name = question
      .name
      .as_deref()
      .map(|name| one_line(name, MAX_NAME))
      .filter(|name| !name.is_empty())
      .unwrap_or_else(|| self.word("someAgent").to_string());
    self.fill("needsYou", &[("name", &name)])
  }

  /// The words of a question, without its headline.
  fn body(&self, question: &Question) -> String {
    let mut lines = Vec::new();
    if let Some(title) = &question.title {
      let title = one_line(title, MAX_TITLE);
      if !title.is_empty() {
        lines.push(title);
      }
    }
    if let Some((change, subject)) = &question.change {
      lines.push(self.fill(
        &format!("changes.{change}"),
        &[("name", &one_line(subject, MAX_TITLE))],
      ));
    }
    let mut room = MAX_QUESTION;
    let mut was_cut = false;
    if let Some(action) = &question.action {
      let effect = self.word(&format!("effects.{}", action.effect));
      let effect = if effect.is_empty() {
        self.word("effects.other")
      } else {
        effect
      };
      let parts = [
        Some(effect),
        action.host.as_deref(),
        action.control.as_deref(),
      ];
      lines.push(String::new());
      lines.push(
        parts
          .into_iter()
          .flatten()
          .map(|part| one_line(part, MAX_NAME))
          .collect::<Vec<_>>()
          .join(" · "),
      );
      if let Some(content) = &action.content {
        let (content, content_cut) = cut(&mask(content), MAX_CONTENT);
        lines.push(String::new());
        lines.push(content);
        was_cut = content_cut;
        // The question repeats the text, and what goes out comes first.
        room = MAX_QUESTION - MAX_CONTENT;
      }
    }
    let (text, text_cut) = cut(&mask(&question.text), room);
    was_cut |= text_cut && question.action.is_none();
    if !text.is_empty() {
      lines.push(String::new());
      lines.push(text);
    }
    if was_cut {
      lines.push(self.word("cut").to_string());
    }
    if let Form::Change { profiles, schedule } = &question.form {
      if !profiles.is_empty() {
        lines.push(self.fill("profiles", &[("names", &names(profiles))]));
      }
      if let Some(schedule) = schedule {
        lines.push(self.fill("schedule", &[("schedule", schedule)]));
      }
    }
    lines.join("\n")
  }

  fn answers(&self, question: &Question, value: &str, can_stop: bool) -> Vec<Vec<Button>> {
    let mut rows = match &question.form {
      Form::Approval | Form::Change { .. } => {
        let decline = button(self.word("decline"), Act::Decline, value, Look::Plain);
        let hidden = question
          .action
          .as_ref()
          .is_some_and(|action| !action.shows_all());
        if hidden {
          vec![vec![decline]]
        } else {
          let approve = button(self.word("approve"), Act::Approve, value, Look::Go);
          vec![vec![approve, decline]]
        }
      }
      Form::Question { choices } => {
        let mut rows: Vec<Vec<Button>> = choices
          .iter()
          .enumerate()
          .map(|(index, choice)| {
            vec![button(
              &one_line(choice, MAX_BUTTON),
              Act::Choice(index),
              value,
              Look::Plain,
            )]
          })
          .collect();
        rows.push(vec![button(
          self.word("dismiss"),
          Act::Dismiss,
          value,
          Look::Plain,
        )]);
        rows
      }
      Form::Help => vec![vec![
        button(self.word("handBack"), Act::HandBack, value, Look::Go),
        button(self.word("dismiss"), Act::Dismiss, value, Look::Plain),
      ]],
    };
    if can_stop {
      rows.push(vec![button(
        self.word("stop"),
        Act::Stop,
        value,
        Look::Danger,
      )]);
    }
    rows
  }

  /// An open question. `shown` is whether its words are in the message, or
  /// only who needs the person, with a button that shows the rest.
  pub fn question(
    &self,
    question: &Question,
    value: &str,
    shown: bool,
    can_stop: bool,
  ) -> Outgoing {
    let headline = self.headline(question);
    if !shown {
      return Outgoing {
        text: headline,
        bold_first_line: true,
        buttons: vec![vec![button(
          self.word("show"),
          Act::Show,
          value,
          Look::Plain,
        )]],
      };
    }
    let mut text = format!("{headline}\n{}", self.body(question));
    let hints: &[&str] = match &question.form {
      Form::Approval | Form::Question { .. } if needs_window(&question.text) => {
        &["onlyInDonut", "replyHint"]
      }
      Form::Approval | Form::Question { .. } => &["replyHint"],
      Form::Help => &["atComputer"],
      Form::Change { .. } => &[],
    };
    if question
      .action
      .as_ref()
      .is_some_and(|action| !action.shows_all())
    {
      text.push_str("\n\n");
      text.push_str(self.word("lookFirst"));
    }
    for hint in hints {
      text.push_str("\n\n");
      text.push_str(self.word(hint));
    }
    Outgoing {
      text: cut(&text, MAX_MESSAGE).0,
      bold_first_line: true,
      buttons: self.answers(question, value, can_stop),
    }
  }

  /// A question that is closed. `question` is none when only its name is
  /// left, or when its words are not to stay on the phone.
  pub fn closed(&self, name: &str, question: Option<&Question>, how: &Closing) -> Outgoing {
    let outcome = match how {
      Closing::Approved => self.word("approved").to_string(),
      Closing::Declined => self.word("declined").to_string(),
      Closing::Answered(answer) => {
        self.fill("answered", &[("answer", &one_line(answer, MAX_ANSWER))])
      }
      Closing::Stopped => self.word("stopped").to_string(),
      Closing::HandedBack => self.word("handedBack").to_string(),
      Closing::Dismissed => self.word("dismissed").to_string(),
      Closing::InDonut => self.word("answeredInDonut").to_string(),
      Closing::Over => self.word("over").to_string(),
      Closing::Removed => self.word("removed").to_string(),
    };
    let text = match question {
      Some(question) => format!("{name}\n{}\n\n{outcome}", self.body(question)),
      None => format!("{name}\n{outcome}"),
    };
    Outgoing {
      text: cut(&text, MAX_MESSAGE).0,
      bold_first_line: true,
      buttons: Vec::new(),
    }
  }

  /// The name a closed message keeps: the profile, or the agent.
  pub fn name_of(&self, question: &Question) -> String {
    question
      .name
      .as_deref()
      .map(|name| one_line(name, MAX_NAME))
      .filter(|name| !name.is_empty())
      .unwrap_or_else(|| self.word("someAgent").to_string())
  }

  pub fn plain(&self, text: String) -> Outgoing {
    Outgoing {
      text: cut(&text, MAX_MESSAGE).0,
      bold_first_line: false,
      buttons: Vec::new(),
    }
  }

  pub fn say(&self, key: &str) -> Outgoing {
    self.plain(self.word(key).to_string())
  }

  /// The profile a run works in. A run in many, or in a profile that is
  /// gone, has only its task to name it, and that may not be shown.
  fn run_name(&self, name: Option<&str>) -> String {
    name.map_or_else(
      || self.word("aRun").to_string(),
      |name| one_line(name, MAX_NAME),
    )
  }

  /// How a run ended.
  pub fn end(&self, end: &End, full: bool) -> Outgoing {
    let name = self.run_name(end.name.as_deref());
    let (key, failed) = match end.how {
      How::Done => ("endDone", false),
      How::Failed => ("endFailed", true),
      How::Stopped => ("endStopped", false),
      How::NoCredits => ("endNoCredits", false),
      How::Budget => ("endBudget", false),
      How::Many { .. } => ("endMany", false),
    };
    let mut lines = vec![self.fill(key, &[("name", &name)])];
    if full {
      let title = one_line(&end.title, MAX_TITLE);
      if !title.is_empty() {
        lines.push(title);
      }
    }
    if let How::Many {
      done,
      failed,
      stopped,
    } = end.how
    {
      lines.push(self.fill(
        "endCounts",
        &[
          ("done", &done.to_string()),
          ("failed", &failed.to_string()),
          ("stopped", &stopped.to_string()),
        ],
      ));
    }
    if end.partial {
      lines.push(self.word("notComplete").to_string());
    }
    if let Some(result) = end.result.as_deref().filter(|_| full) {
      let (result, was_cut) = cut(&mask(result), MAX_RESULT);
      if !result.is_empty() {
        lines.push(String::new());
        lines.push(result);
      }
      if was_cut {
        lines.push(self.word("cut").to_string());
      }
    }
    if failed {
      lines.push(self.word("seeWhy").to_string());
    }
    Outgoing {
      text: cut(&lines.join("\n"), MAX_MESSAGE).0,
      bold_first_line: true,
      buttons: Vec::new(),
    }
  }

  /// What works now, with a stop button for each. `values` go with `works`.
  pub fn working(&self, works: &[Work], values: &[String], waiting: usize, full: bool) -> Outgoing {
    let mut lines = vec![self
      .word(if works.is_empty() {
        "workingNone"
      } else {
        "working"
      })
      .to_string()];
    let mut buttons = Vec::new();
    for (work, value) in works.iter().zip(values) {
      let name = self.run_name(work.name.as_deref());
      let state = match work.progress {
        Some((done, total)) => self.fill(
          "progress",
          &[("done", &done.to_string()), ("total", &total.to_string())],
        ),
        None => self.word(&format!("status.{}", work.state)).to_string(),
      };
      let title = one_line(&work.title, 100);
      lines.push(if full && !title.is_empty() {
        format!("{name}: {state}. {title}")
      } else {
        format!("{name}: {state}")
      });
      buttons.push(vec![button(
        &self.fill("stopOne", &[("name", &name)]),
        Act::Stop,
        value,
        Look::Danger,
      )]);
    }
    if waiting > 0 {
      lines.push(String::new());
      lines.push(self.fill("waiting", &[("count", &waiting.to_string())]));
    }
    Outgoing {
      text: cut(&lines.join("\n"), MAX_MESSAGE).0,
      bold_first_line: !works.is_empty(),
      buttons,
    }
  }
}

/// How a run or a chat turn ended.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum How {
  Done,
  Failed,
  Stopped,
  NoCredits,
  Budget,
  Many {
    done: usize,
    failed: usize,
    stopped: usize,
  },
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct End {
  pub id: String,
  /// The profile it ran in; none for a run in many.
  pub name: Option<String>,
  pub title: String,
  pub how: How,
  pub result: Option<String>,
  /// The result is not complete.
  pub partial: bool,
}

/// A run or a chat turn that works now.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Work {
  /// The profile it works in; none for a run in many.
  pub name: Option<String>,
  pub title: String,
  /// A key under `status.`.
  pub state: &'static str,
  /// Finished and all profiles, for a task in many.
  pub progress: Option<(usize, usize)>,
  pub stop: Stop,
}

/// What a stop button stops.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Stop {
  Run {
    batch_id: String,
    profile_id: String,
  },
  Batch(String),
  Chat(String),
}

#[cfg(test)]
pub fn english() -> Texts {
  let bundle: serde_json::Value =
    serde_json::from_str(include_str!("../../../src/i18n/locales/en.json")).unwrap();
  from_bundle("en", &bundle)
}

/// The same set the window sends, read from a locale file.
#[cfg(test)]
pub fn from_bundle(language: &str, bundle: &serde_json::Value) -> Texts {
  fn flatten(value: &serde_json::Value, prefix: &str, out: &mut BTreeMap<String, String>) {
    match value {
      serde_json::Value::Object(map) => {
        for (key, value) in map {
          let key = if prefix.is_empty() {
            key.clone()
          } else {
            format!("{prefix}.{key}")
          };
          flatten(value, &key, out);
        }
      }
      serde_json::Value::String(text) => {
        out.insert(prefix.to_string(), text.clone());
      }
      _ => {}
    }
  }
  let mut words = BTreeMap::new();
  flatten(&bundle["telegram"]["phone"], "", &mut words);
  for (word, text) in [
    ("needsYou", &bundle["agent"]["inbox"]["notifyQuestion"]),
    ("approve", &bundle["agent"]["tasks"]["approve"]),
    ("decline", &bundle["agent"]["tasks"]["decline"]),
    ("dismiss", &bundle["agent"]["actions"]["dismiss"]),
    ("handBack", &bundle["agent"]["actions"]["handBack"]),
    ("progress", &bundle["agent"]["tasks"]["progress"]),
  ] {
    flatten(text, word, &mut words);
  }
  flatten(&bundle["agent"]["tasks"]["status"], "status", &mut words);
  flatten(&bundle["agent"]["inbox"]["changes"], "changes", &mut words);
  flatten(
    &bundle["agent"]["approval"]["effects"],
    "effects",
    &mut words,
  );
  Texts {
    language: language.to_string(),
    words,
  }
}

#[cfg(test)]
mod tests {
  use super::*;

  fn approval(text: &str) -> Question {
    Question {
      name: Some("Shop US".into()),
      title: Some("Order the refill".into()),
      text: text.into(),
      action: None,
      change: None,
      form: Form::Approval,
    }
  }

  #[test]
  fn every_language_has_every_word() {
    let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../src/i18n/locales");
    let mut seen = 0;
    for entry in std::fs::read_dir(dir).unwrap().flatten() {
      let name = entry.file_name().to_string_lossy().into_owned();
      let Some(language) = name.strip_suffix(".json") else {
        continue;
      };
      let bundle: serde_json::Value =
        serde_json::from_slice(&std::fs::read(entry.path()).unwrap()).unwrap();
      let texts = from_bundle(language, &bundle);
      let missing: Vec<&&str> = WORDS
        .iter()
        .filter(|word| texts.word(word).is_empty())
        .collect();
      assert!(missing.is_empty(), "{language}: {missing:?}");
      assert!(texts.word("needsYou").contains("{{name}}"), "{language}");
      seen += 1;
    }
    assert!(seen > 5);
  }

  #[test]
  fn a_yes_on_the_phone_needs_every_word_that_goes_out() {
    let texts = english();
    let mut question = approval("Click \"Share\"?");
    let mut ask = |content: &str| {
      question.action = Some(Action {
        effect: "post".into(),
        host: Some("social.example".into()),
        control: Some("Share".into()),
        content: Some(content.into()),
      });
      texts.question(&question, "v", true, false)
    };
    let approves = |message: &Outgoing| {
      message
        .buttons
        .iter()
        .flatten()
        .any(|button| button.data == "y:v")
    };
    let shown = ask("Open on Sunday\n\nfrom 10:00");
    assert!(shown
      .text
      .contains("Publish a post · social.example · Share"));
    assert!(shown.text.contains("Open on Sunday\n\nfrom 10:00"));
    assert!(approves(&shown));
    // Cut, or masked: the person reads and approves it in Donut.
    let long = ask(&"word ".repeat(900));
    assert!(!approves(&long));
    assert!(long.text.contains(texts.word("lookFirst")));
    assert!(units(&long.text) <= MAX_MESSAGE);
    let masked = ask("The password is hunter2");
    assert!(!masked.text.contains("hunter2"));
    assert!(!approves(&masked));
  }

  #[test]
  fn a_question_is_hidden_until_it_is_asked_for() {
    let texts = english();
    let question = approval("Pay $24.90?");
    let hidden = texts.question(&question, "v", false, true);
    assert_eq!(hidden.text, "Shop US needs you");
    assert_eq!(hidden.buttons.len(), 1);
    assert_eq!(hidden.buttons[0][0].data, "q:v");
    let shown = texts.question(&question, "v", true, true);
    assert!(shown
      .text
      .starts_with("Shop US needs you\nOrder the refill\n\nPay $24.90?"));
    let data: Vec<&str> = shown
      .buttons
      .iter()
      .flatten()
      .map(|button| button.data.as_str())
      .collect();
    assert_eq!(data, ["y:v", "n:v", "s:v"]);
  }

  #[test]
  fn a_long_question_is_cut_and_says_so() {
    let texts = english();
    let shown = texts.question(&approval(&"🍩 pay ".repeat(2_000)), "v", true, true);
    assert!(units(&shown.text) <= MAX_MESSAGE);
    assert!(shown.text.contains(texts.word("cut")));
    let (cut_text, was_cut) = cut("🍩🍩🍩", 5);
    assert!(was_cut);
    assert_eq!(cut_text, "🍩🍩…");
    assert_eq!(cut(" ab ", 2), ("ab".to_string(), false));
  }

  #[test]
  fn a_code_in_a_question_does_not_leave() {
    let texts = english();
    let shown = texts.question(&approval("Enter the code 482913?"), "v", true, false);
    assert!(!shown.text.contains("482913"));
  }

  #[test]
  fn a_captcha_says_that_it_needs_the_computer() {
    let texts = english();
    let hint = texts.word("onlyInDonut");
    for text in ["Solve the captcha, please", "Please log in to the shop"] {
      assert!(texts
        .question(&approval(text), "v", true, true)
        .text
        .contains(hint));
    }
    assert!(!texts
      .question(&approval("Pay $24.90?"), "v", true, true)
      .text
      .contains(hint));
  }

  #[test]
  fn a_run_in_many_profiles_keeps_its_task_to_itself() {
    let texts = english();
    let end = End {
      id: "b".into(),
      name: None,
      title: "Cancel my insurance".into(),
      how: How::Many {
        done: 3,
        failed: 1,
        stopped: 0,
      },
      result: None,
      partial: false,
    };
    let brief = texts.end(&end, false).text;
    assert_eq!(brief, "A run has ended\nDone: 3. Failed: 1. Stopped: 0.");
    assert!(texts.end(&end, true).text.contains("Cancel my insurance"));
  }

  #[test]
  fn button_data_fits_and_reads_back() {
    let value = super::super::pairing::random_token(22);
    for act in [
      Act::Show,
      Act::Approve,
      Act::Decline,
      Act::Choice(7),
      Act::HandBack,
      Act::Dismiss,
      Act::Stop,
    ] {
      let data = act.data(&value);
      assert!(data.len() <= 64);
      assert_eq!(Act::parse(&data), Some((act, value.as_str())));
    }
    assert_eq!(Act::parse("cx:v"), None);
    assert_eq!(Act::parse("yv"), None);
  }

  #[test]
  fn yes_and_no_are_whole_answers() {
    let texts = english();
    assert!(texts.is_yes(" Yes! ") && texts.is_yes("ok"));
    assert!(texts.is_no("No."));
    assert!(!texts.is_yes("yes, but use the other card"));
    assert!(!texts.is_yes("") && !texts.is_no("not now"));
  }
}
