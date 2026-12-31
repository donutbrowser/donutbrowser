//! The part of the Telegram Bot API that Donut uses. Requests go through the
//! system proxy, like Donut's other requests. The token is a part of every
//! address, so no error from here carries an address.

use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::time::Duration;

/// How long Telegram holds an empty `getUpdates`. A connection that died in
/// the computer's sleep is found this long after it, and `POLL_GRACE` more.
pub const POLL: Duration = Duration::from_secs(25);
const POLL_GRACE: Duration = Duration::from_secs(10);
const CONNECT_TIMEOUT: Duration = Duration::from_secs(10);
const REQUEST_TIMEOUT: Duration = Duration::from_secs(15);
/// The longest `retry_after` Donut waits out before it asks again.
const MAX_FLOOD_WAIT: Duration = Duration::from_secs(300);

/// Where the Bot API answers.
pub fn base_url() -> String {
  // A test build never reaches Telegram: it talks to the suite's stand-in,
  // or to a port where nothing listens.
  #[cfg(feature = "e2e")]
  {
    std::env::var("DONUT_E2E_TELEGRAM_URL")
      .ok()
      .filter(|url| !url.is_empty())
      .unwrap_or_else(|| "http://127.0.0.1:9".to_string())
  }
  #[cfg(not(feature = "e2e"))]
  {
    "https://api.telegram.org".to_string()
  }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ApiError {
  /// No answer. Carries the coded error for the window.
  Unreachable(String),
  /// The token is not valid, or not valid any more.
  Revoked,
  /// Another program reads this bot, or a webhook does.
  Shared,
  /// Too many messages: Telegram takes the next one after this long.
  Flood(Duration),
  /// The person blocked the bot, or deleted the chat.
  Blocked,
  /// Telegram refused the request itself.
  Refused(u16),
}

impl ApiError {
  /// The coded error the window shows.
  pub fn code(&self) -> String {
    match self {
      Self::Unreachable(code) => code.clone(),
      Self::Revoked => crate::backend_error("TELEGRAM_TOKEN_REFUSED"),
      Self::Shared => crate::backend_error("TELEGRAM_BOT_SHARED"),
      Self::Blocked => crate::backend_error("TELEGRAM_BLOCKED"),
      Self::Flood(_) | Self::Refused(_) => crate::backend_error("TELEGRAM_REFUSED"),
    }
  }
}

impl std::fmt::Display for ApiError {
  fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
    match self {
      Self::Unreachable(_) => f.write_str("unreachable"),
      Self::Revoked => f.write_str("token refused"),
      Self::Shared => f.write_str("another program reads this bot"),
      Self::Flood(wait) => write!(f, "too many messages, wait_s={}", wait.as_secs()),
      Self::Blocked => f.write_str("blocked by the person"),
      Self::Refused(status) => write!(f, "refused with status {status}"),
    }
  }
}

/// A bot token. Its text is in the request address only.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(transparent)]
pub struct Token(String);

impl Token {
  /// `None` when `text` cannot be a token: digits, a colon and a key.
  pub fn parse(text: &str) -> Option<Self> {
    let text = text.trim();
    let (id, key) = text.split_once(':')?;
    let id_ok = (1..=20).contains(&id.len()) && id.bytes().all(|b| b.is_ascii_digit());
    let key_ok = (20..=100).contains(&key.len())
      && key
        .bytes()
        .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'-'));
    (id_ok && key_ok).then(|| Self(text.to_string()))
  }
}

impl std::fmt::Debug for Token {
  fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
    f.write_str("Token(..)")
  }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct User {
  pub id: i64,
  #[serde(default)]
  pub is_bot: bool,
  #[serde(default)]
  pub first_name: String,
  #[serde(default)]
  pub last_name: Option<String>,
  #[serde(default)]
  pub username: Option<String>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct Chat {
  pub id: i64,
  #[serde(rename = "type", default)]
  pub kind: String,
}

#[derive(Debug, Clone, Deserialize)]
pub struct Message {
  pub message_id: i64,
  #[serde(default)]
  pub from: Option<User>,
  pub chat: Chat,
  #[serde(default)]
  pub text: Option<String>,
  #[serde(default)]
  pub reply_to_message: Option<Box<Message>>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct CallbackQuery {
  pub id: String,
  pub from: User,
  #[serde(default)]
  pub message: Option<Message>,
  #[serde(default)]
  pub data: Option<String>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct Update {
  pub update_id: i64,
  #[serde(default)]
  pub message: Option<Message>,
  #[serde(default)]
  pub callback_query: Option<CallbackQuery>,
}

#[derive(Debug, Deserialize)]
struct WebhookInfo {
  #[serde(default)]
  url: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Button {
  pub text: String,
  pub data: String,
  pub look: Look,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Look {
  Plain,
  Go,
  Danger,
}

/// A message as Donut writes it: plain text, so nothing in it formats or
/// hides a link, with the first line in bold.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Outgoing {
  pub text: String,
  pub bold_first_line: bool,
  pub buttons: Vec<Vec<Button>>,
}

impl Outgoing {
  fn body(&self, chat_id: i64) -> Value {
    let keyboard: Vec<Vec<Value>> = self
      .buttons
      .iter()
      .map(|row| {
        row
          .iter()
          .map(|button| {
            let mut value = json!({ "text": button.text, "callback_data": button.data });
            match button.look {
              Look::Plain => {}
              Look::Go => value["style"] = json!("success"),
              Look::Danger => value["style"] = json!("danger"),
            }
            value
          })
          .collect()
      })
      .collect();
    let mut body = json!({
      "chat_id": chat_id,
      "text": self.text,
      // A preview makes Telegram's servers open the address.
      "link_preview_options": { "is_disabled": true },
      "reply_markup": { "inline_keyboard": keyboard },
    });
    if self.bold_first_line {
      let first = self.text.lines().next().unwrap_or_default();
      body["entities"] = json!([
        { "type": "bold", "offset": 0, "length": first.encode_utf16().count() }
      ]);
    }
    body
  }
}

#[derive(Deserialize)]
struct Envelope {
  #[serde(default)]
  ok: bool,
  #[serde(default)]
  result: Value,
  #[serde(default)]
  parameters: Option<Parameters>,
}

#[derive(Deserialize)]
struct Parameters {
  #[serde(default)]
  retry_after: Option<u64>,
}

/// One bot's API.
#[derive(Clone)]
pub struct Api {
  http: reqwest::Client,
  base: String,
  token: Token,
}

impl Api {
  pub fn new(base: &str, token: Token) -> Self {
    let http = reqwest::Client::builder()
      .connect_timeout(CONNECT_TIMEOUT)
      .build()
      .unwrap_or_else(|_| reqwest::Client::new());
    Self {
      http,
      base: base.to_string(),
      token,
    }
  }

  async fn call<T: DeserializeOwned>(
    &self,
    method: &str,
    body: Value,
    patience: Duration,
  ) -> Result<T, ApiError> {
    let answer = self
      .http
      .post(format!("{}/bot{}/{method}", self.base, self.token.0))
      .timeout(patience)
      .json(&body)
      .send()
      .await
      .map_err(unreachable)?;
    let status = answer.status().as_u16();
    let text = answer.text().await.map_err(unreachable)?;
    let envelope: Envelope = serde_json::from_str(&text).map_err(|_| {
      // A page from a proxy or a captive portal, not an answer from Telegram.
      ApiError::Unreachable(crate::backend_error("TELEGRAM_UNREACHABLE"))
    })?;
    if !envelope.ok {
      return Err(refusal(
        status,
        envelope.parameters.and_then(|p| p.retry_after),
      ));
    }
    serde_json::from_value(envelope.result).map_err(|_| ApiError::Refused(status))
  }

  pub async fn me(&self) -> Result<User, ApiError> {
    self.call("getMe", json!({}), REQUEST_TIMEOUT).await
  }

  /// The address that gets this bot's messages now, when it is not Donut.
  pub async fn webhook(&self) -> Result<Option<String>, ApiError> {
    let info: WebhookInfo = self
      .call("getWebhookInfo", json!({}), REQUEST_TIMEOUT)
      .await?;
    Ok((!info.url.is_empty()).then_some(info.url))
  }

  pub async fn delete_webhook(&self) -> Result<(), ApiError> {
    self
      .call::<Value>("deleteWebhook", json!({}), REQUEST_TIMEOUT)
      .await
      .map(|_| ())
  }

  pub async fn set_commands(&self, commands: &[(&str, &str)]) -> Result<(), ApiError> {
    let commands: Vec<Value> = commands
      .iter()
      .map(|(command, description)| json!({ "command": command, "description": description }))
      .collect();
    self
      .call::<Value>(
        "setMyCommands",
        json!({ "commands": commands, "scope": { "type": "all_private_chats" } }),
        REQUEST_TIMEOUT,
      )
      .await
      .map(|_| ())
  }

  /// The updates from `offset` on. Waits up to `hold` for one.
  pub async fn updates(
    &self,
    offset: Option<i64>,
    hold: Duration,
  ) -> Result<Vec<Update>, ApiError> {
    let mut body = json!({
      "timeout": hold.as_secs(),
      "allowed_updates": ["message", "callback_query"],
    });
    if let Some(offset) = offset {
      body["offset"] = json!(offset);
    }
    let raw: Vec<Value> = self.call("getUpdates", body, hold + POLL_GRACE).await?;
    // One update of a kind this version cannot read must not stop the rest,
    // and must not come again for ever.
    Ok(
      raw
        .into_iter()
        .filter_map(|value| {
          let update_id = value.get("update_id")?.as_i64()?;
          Some(serde_json::from_value(value).unwrap_or(Update {
            update_id,
            message: None,
            callback_query: None,
          }))
        })
        .collect(),
    )
  }

  pub async fn send(&self, chat_id: i64, message: &Outgoing) -> Result<Message, ApiError> {
    self
      .call("sendMessage", message.body(chat_id), REQUEST_TIMEOUT)
      .await
  }

  pub async fn edit(
    &self,
    chat_id: i64,
    message_id: i64,
    message: &Outgoing,
  ) -> Result<Message, ApiError> {
    let mut body = message.body(chat_id);
    body["message_id"] = json!(message_id);
    self.call("editMessageText", body, REQUEST_TIMEOUT).await
  }

  pub async fn delete(&self, chat_id: i64, message_id: i64) -> Result<(), ApiError> {
    self
      .call::<Value>(
        "deleteMessage",
        json!({ "chat_id": chat_id, "message_id": message_id }),
        REQUEST_TIMEOUT,
      )
      .await
      .map(|_| ())
  }

  /// End the wait a pressed button shows, with a short note.
  pub async fn answer_press(&self, query_id: &str, note: Option<&str>) -> Result<(), ApiError> {
    let mut body = json!({ "callback_query_id": query_id });
    if let Some(note) = note {
      body["text"] = json!(note.chars().take(200).collect::<String>());
    }
    self
      .call::<Value>("answerCallbackQuery", body, REQUEST_TIMEOUT)
      .await
      .map(|_| ())
  }
}

fn unreachable(error: reqwest::Error) -> ApiError {
  // The address holds the token.
  let error = error.without_url();
  log::debug!("Telegram request failed err=\"{error}\"");
  ApiError::Unreachable(
    crate::system_proxy::explain(&error)
      .unwrap_or_else(|| crate::backend_error("TELEGRAM_UNREACHABLE")),
  )
}

fn refusal(status: u16, retry_after: Option<u64>) -> ApiError {
  match status {
    // A 404 is an address without a token Telegram can read.
    401 | 404 => ApiError::Revoked,
    403 => ApiError::Blocked,
    409 => ApiError::Shared,
    429 => ApiError::Flood(Duration::from_secs(retry_after.unwrap_or(5)).min(MAX_FLOOD_WAIT)),
    500..=599 => ApiError::Unreachable(crate::backend_error("TELEGRAM_UNREACHABLE")),
    other => ApiError::Refused(other),
  }
}

#[cfg(test)]
mod tests {
  use super::*;

  #[test]
  fn a_token_has_an_id_and_a_key_and_nothing_that_changes_the_address() {
    let good = "123456:ABC-DEF1234ghIkl-zyx57W2v1u123ew11";
    assert!(Token::parse(&format!(" {good}\n")).is_some());
    for bad in [
      "",
      "123456",
      "abc:ABC-DEF1234ghIkl-zyx57W2v1u123ew11",
      "123456:short",
      "123456:ABC-DEF1234ghIkl/../getMe?x=57W2v1u",
    ] {
      assert!(Token::parse(bad).is_none(), "{bad}");
    }
    assert_eq!(format!("{:?}", Token::parse(good).unwrap()), "Token(..)");
  }

  #[tokio::test]
  async fn a_failed_request_never_shows_the_token() {
    let token = Token::parse("123456:ABC-DEF1234ghIkl-zyx57W2v1u123ew11").unwrap();
    let error = Api::new("http://127.0.0.1:9", token)
      .me()
      .await
      .unwrap_err();
    let shown = format!("{error} {error:?} {}", error.code());
    assert!(!shown.contains("ABC-DEF"), "{shown}");
    assert!(shown.contains("TELEGRAM_UNREACHABLE") || shown.contains("SYSTEM_PROXY"));
  }

  #[test]
  fn refusals_are_told_apart() {
    assert_eq!(refusal(401, None), ApiError::Revoked);
    assert_eq!(refusal(409, None), ApiError::Shared);
    assert_eq!(refusal(403, None), ApiError::Blocked);
    assert_eq!(
      refusal(429, Some(7)),
      ApiError::Flood(Duration::from_secs(7))
    );
    assert_eq!(refusal(429, Some(90_000)), ApiError::Flood(MAX_FLOOD_WAIT));
    assert_eq!(refusal(400, None), ApiError::Refused(400));
  }

  #[test]
  fn the_first_line_is_bold_in_utf16_units() {
    let message = Outgoing {
      text: "Shop 🍩 needs you\nPay?".into(),
      bold_first_line: true,
      buttons: Vec::new(),
    };
    let body = message.body(5);
    assert_eq!(body["entities"][0]["length"], 17);
    assert_eq!(body["link_preview_options"]["is_disabled"], true);
    assert!(body.get("parse_mode").is_none());
  }
}
