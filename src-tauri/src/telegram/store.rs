//! What survives a restart: the bot's token, who is paired, the choices of
//! the person and the messages of open questions. One file, sealed under this
//! installation's vault key.

use super::api::{Token, User};
use serde::{Deserialize, Serialize};
use std::path::PathBuf;

const MAGIC: &[u8; 6] = b"DBTGM\x01";

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Bot {
  pub id: i64,
  pub name: String,
  pub username: String,
}

/// The one Telegram account that may answer.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Person {
  pub id: i64,
  pub name: String,
  pub username: Option<String>,
}

impl From<&User> for Person {
  fn from(user: &User) -> Self {
    let name = match &user.last_name {
      Some(last) => format!("{} {last}", user.first_name),
      None => user.first_name.clone(),
    };
    Self {
      id: user.id,
      name: name.trim().chars().take(128).collect(),
      username: user.username.clone(),
    }
  }
}

/// A question on the phone.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Posted {
  /// The wait it belongs to, and only that one.
  pub key: String,
  pub message_id: i64,
  /// The random value its buttons carry. New each time the message changes.
  pub value: String,
  /// The message's text, as Telegram has it. The holder of a stolen token
  /// can change the text of a message and keep its buttons.
  pub text: String,
  /// The name the message keeps when it closes.
  pub name: String,
  /// The words of the question are in the message.
  pub shown: bool,
  /// The text of a change that Telegram has not confirmed yet.
  #[serde(skip)]
  pub changing: Option<String>,
  /// An answer from the phone is on its way.
  #[serde(skip)]
  pub answering: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Saved {
  pub token: Option<Token>,
  pub bot: Option<Bot>,
  pub person: Option<Person>,
  /// Send the words of a question at once. Off: Telegram can read what a bot
  /// sends, so a message says who needs the person, and the words go when
  /// the person asks for them.
  pub full_text: bool,
  /// Also say when a run ends.
  pub ends: bool,
  pub posted: Vec<Posted>,
  /// When another program last read this bot, until the person has seen it.
  pub shared_at: Option<u64>,
}

impl Default for Saved {
  fn default() -> Self {
    Self {
      token: None,
      bot: None,
      person: None,
      full_text: false,
      ends: true,
      posted: Vec::new(),
      shared_at: None,
    }
  }
}

/// Where `Saved` lives. `None` keeps it in memory, for tests.
#[derive(Debug, Clone)]
pub struct Store(Option<PathBuf>);

impl Store {
  pub fn app() -> Self {
    Self(Some(crate::app_dirs::data_subdir().join("telegram.dat")))
  }

  #[cfg(test)]
  pub fn memory() -> Self {
    Self(None)
  }

  #[cfg(test)]
  pub fn at(path: PathBuf) -> Self {
    Self(Some(path))
  }

  /// `None` without a file. An unreadable one is an error, so it is never
  /// written over without the person.
  pub fn load(&self) -> Result<Option<Saved>, String> {
    let Some(file) = &self.0 else {
      return Ok(None);
    };
    match crate::vault::open(file, MAGIC)? {
      None => Ok(None),
      Some(json) => serde_json::from_str(&json)
        .map(Some)
        .map_err(|e| e.to_string()),
    }
  }

  /// Nothing to keep leaves no file.
  pub fn save(&self, saved: &Saved) -> Result<(), String> {
    let Some(file) = &self.0 else {
      return Ok(());
    };
    if saved == &Saved::default() {
      return match std::fs::remove_file(file) {
        Ok(()) => Ok(()),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(e) => Err(e.to_string()),
      };
    }
    let json = serde_json::to_string(saved).map_err(|e| e.to_string())?;
    crate::vault::seal(file, MAGIC, &json)
  }
}

#[cfg(test)]
mod tests {
  use super::*;

  #[test]
  fn the_token_is_sealed_and_an_empty_state_leaves_no_file() {
    let root = tempfile::tempdir().unwrap();
    let _dir = crate::app_dirs::set_test_data_dir(root.path().to_path_buf());
    let file = root.path().join("telegram.dat");
    let store = Store::at(file.clone());
    assert_eq!(store.load().unwrap(), None);
    let saved = Saved {
      token: Token::parse("123456:ABC-DEF1234ghIkl-zyx57W2v1u123ew11"),
      person: Some(Person {
        id: 7,
        name: "Ann".into(),
        username: None,
      }),
      ..Saved::default()
    };
    store.save(&saved).unwrap();
    let bytes = std::fs::read(&file).unwrap();
    assert!(!bytes.windows(7).any(|part| part == b"ABC-DEF"));
    assert_eq!(store.load().unwrap(), Some(saved));
    store.save(&Saved::default()).unwrap();
    assert!(!file.exists());
  }

  #[test]
  fn a_file_without_the_switches_has_the_defaults() {
    let saved: Saved = serde_json::from_str("{}").unwrap();
    assert!(saved.ends && !saved.full_text);
  }
}
