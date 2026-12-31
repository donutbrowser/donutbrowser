//! Secrets an MCP client holds without the model ever seeing them: passwords,
//! tokens and one-time codes read from a page or received through a transfer,
//! kept in memory under a reference, typed or sent onward by that reference.
//!
//! Any held value that would leave through a tool result, an error or a log
//! line is replaced by its reference first.

use std::collections::HashMap;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Mutex;
use std::time::{Duration, Instant};

const REF_PREFIX: &str = "secret_";

/// The bytes of one secret, overwritten when dropped.
struct Value(Vec<u8>);

impl Drop for Value {
  fn drop(&mut self) {
    self.0.fill(0);
  }
}

struct Held {
  /// A credential, or a session that came without one.
  holder: String,
  value: Value,
  expires: Instant,
}

static HELD: Mutex<Option<HashMap<String, Held>>> = Mutex::new(None);
/// How many secrets are held: lets every log line skip the scrub when none are.
static HELD_COUNT: AtomicUsize = AtomicUsize::new(0);

#[derive(Debug, PartialEq)]
pub enum SecretError {
  /// The relay sent no secret policy.
  Unavailable,
  TooLarge {
    max_bytes: usize,
  },
  Empty,
  LimitReached {
    max: usize,
  },
  NotFound,
}

impl SecretError {
  pub fn code(&self) -> &'static str {
    match self {
      Self::Unavailable => "SECRETS_UNAVAILABLE",
      Self::TooLarge { .. } => "SECRET_TOO_LARGE",
      Self::Empty => "SECRET_EMPTY",
      Self::LimitReached { .. } => "SECRET_LIMIT_REACHED",
      Self::NotFound => "SECRET_NOT_FOUND",
    }
  }
}

fn with_held<T>(f: impl FnOnce(&mut HashMap<String, Held>) -> T) -> T {
  let mut guard = HELD
    .lock()
    .unwrap_or_else(std::sync::PoisonError::into_inner);
  let held = guard.get_or_insert_with(HashMap::new);
  let now = Instant::now();
  held.retain(|_, secret| secret.expires > now);
  let result = f(held);
  HELD_COUNT.store(held.len(), Ordering::SeqCst);
  result
}

fn new_ref() -> String {
  let bytes: [u8; 8] = rand::random();
  format!(
    "{REF_PREFIX}{}",
    bytes.iter().map(|b| format!("{b:02x}")).collect::<String>()
  )
}

/// A reference for a secret that arrives later, through [`store_as`].
pub fn reserve_ref() -> String {
  new_ref()
}

/// Holds `value` for `holder` and answers its reference.
pub fn store(holder: &str, value: Vec<u8>) -> Result<String, SecretError> {
  let reference = new_ref();
  store_as(holder, &reference, value)?;
  Ok(reference)
}

/// Holds `value` for `holder` under `reference`.
pub fn store_as(holder: &str, reference: &str, value: Vec<u8>) -> Result<(), SecretError> {
  let policy = crate::mcp_policy::current()
    .secrets
    .ok_or(SecretError::Unavailable)?;
  store_with(
    holder,
    reference,
    value,
    policy.max_bytes,
    policy.max_per_session,
    Duration::from_secs(policy.ttl_seconds),
  )
}

fn store_with(
  holder: &str,
  reference: &str,
  value: Vec<u8>,
  max_bytes: usize,
  max_per_session: usize,
  ttl: Duration,
) -> Result<(), SecretError> {
  let value = Value(value);
  if value.0.is_empty() {
    return Err(SecretError::Empty);
  }
  if value.0.len() > max_bytes {
    return Err(SecretError::TooLarge { max_bytes });
  }
  with_held(|held| {
    let count = held.values().filter(|s| s.holder == holder).count();
    if count >= max_per_session {
      return Err(SecretError::LimitReached {
        max: max_per_session,
      });
    }
    held.insert(
      reference.to_string(),
      Held {
        holder: holder.to_string(),
        value,
        expires: Instant::now() + ttl,
      },
    );
    Ok(())
  })
}

/// Holds `value` for a test, whatever the policy says.
#[cfg(test)]
pub fn hold_for_test(holder: &str, value: &[u8]) -> String {
  let reference = new_ref();
  let kept = Duration::from_secs(60);
  store_with(
    holder,
    &reference,
    value.to_vec(),
    value.len(),
    usize::MAX,
    kept,
  )
  .expect("a value that is not empty is held");
  reference
}

/// Runs `f` on the value of `reference`, held for `holder`.
pub fn with_value<T>(
  holder: &str,
  reference: &str,
  f: impl FnOnce(&[u8]) -> T,
) -> Result<T, SecretError> {
  with_held(|held| match held.get(reference) {
    Some(secret) if secret.holder == holder => Ok(f(&secret.value.0)),
    _ => Err(SecretError::NotFound),
  })
}

pub fn length(holder: &str, reference: &str) -> Result<usize, SecretError> {
  with_value(holder, reference, <[u8]>::len)
}

pub fn forget(holder: &str, reference: &str) -> bool {
  with_held(|held| {
    if held
      .get(reference)
      .is_some_and(|secret| secret.holder == holder)
    {
      held.remove(reference);
      true
    } else {
      false
    }
  })
}

pub fn session_ended(session: &str) {
  with_held(|held| held.retain(|_, secret| secret.holder != session));
}

/// The held values as text, longest first so a value that contains another
/// is replaced whole.
fn replacements() -> Vec<(String, String)> {
  if HELD_COUNT.load(Ordering::SeqCst) == 0 {
    return Vec::new();
  }
  let mut pairs: Vec<(String, String)> = with_held(|held| {
    held
      .iter()
      .filter_map(|(reference, secret)| {
        std::str::from_utf8(&secret.value.0)
          .ok()
          .filter(|text| !text.is_empty())
          .map(|text| (text.to_string(), format!("[{reference}]")))
      })
      .collect()
  });
  pairs.sort_by_key(|(text, _)| std::cmp::Reverse(text.len()));
  pairs
}

fn replace_all(text: &str, pairs: &[(String, String)]) -> Option<String> {
  let mut out: Option<String> = None;
  for (secret, reference) in pairs {
    let current = out.as_deref().unwrap_or(text);
    if current.contains(secret.as_str()) {
      out = Some(current.replace(secret.as_str(), reference));
    }
  }
  out
}

/// `text` with every held value replaced by its reference.
pub fn scrub_text(text: &str) -> std::borrow::Cow<'_, str> {
  let pairs = replacements();
  match replace_all(text, &pairs) {
    Some(scrubbed) => std::borrow::Cow::Owned(scrubbed),
    None => std::borrow::Cow::Borrowed(text),
  }
}

/// Every string inside `value`, scrubbed in place.
pub fn scrub_json(value: &mut serde_json::Value) {
  let pairs = replacements();
  if pairs.is_empty() {
    return;
  }
  scrub_json_with(value, &pairs);
}

fn scrub_json_with(value: &mut serde_json::Value, pairs: &[(String, String)]) {
  match value {
    serde_json::Value::String(text) => {
      if let Some(scrubbed) = replace_all(text, pairs) {
        *text = scrubbed;
      }
    }
    serde_json::Value::Array(items) => items
      .iter_mut()
      .for_each(|item| scrub_json_with(item, pairs)),
    serde_json::Value::Object(map) => map
      .values_mut()
      .for_each(|item| scrub_json_with(item, pairs)),
    _ => {}
  }
}

/// The values `holder` holds, as text, to find them on a page.
pub fn values_of(holder: &str) -> Vec<String> {
  with_held(|held| {
    held
      .values()
      .filter(|secret| secret.holder == holder)
      .filter_map(|secret| {
        std::str::from_utf8(&secret.value.0)
          .ok()
          .map(str::to_string)
      })
      .collect()
  })
}

/// Whether any secret is held, for the log formatter's fast path.
pub fn any_held() -> bool {
  HELD_COUNT.load(Ordering::SeqCst) > 0
}

#[cfg(test)]
mod tests {
  use super::*;

  const TTL: Duration = Duration::from_secs(60);

  fn held(
    session: &str,
    value: &[u8],
    max_bytes: usize,
    max_per_session: usize,
    ttl: Duration,
  ) -> Result<String, SecretError> {
    let reference = new_ref();
    store_with(
      session,
      &reference,
      value.to_vec(),
      max_bytes,
      max_per_session,
      ttl,
    )?;
    Ok(reference)
  }

  #[test]
  fn a_held_value_never_leaves_in_text_or_json() {
    let session = uuid::Uuid::new_v4().to_string();
    let reference = held(&session, b"hunter2-otp-913377", 64, 4, TTL).unwrap();
    assert!(reference.starts_with(REF_PREFIX));
    assert_eq!(length(&session, &reference), Ok(18));

    let scrubbed = scrub_text("typed hunter2-otp-913377 into the field");
    assert_eq!(scrubbed, format!("typed [{reference}] into the field"));

    let mut result = serde_json::json!({
      "content": [{ "type": "text", "text": "value=hunter2-otp-913377" }],
      "nested": { "list": ["hunter2-otp-913377", 7] }
    });
    scrub_json(&mut result);
    assert!(!result.to_string().contains("hunter2-otp-913377"));
    assert_eq!(result["nested"]["list"][1], 7);

    session_ended(&session);
    assert_eq!(length(&session, &reference), Err(SecretError::NotFound));
    assert_eq!(scrub_text("hunter2-otp-913377"), "hunter2-otp-913377");
  }

  #[test]
  fn a_longer_secret_is_replaced_before_one_it_contains() {
    let session = uuid::Uuid::new_v4().to_string();
    let short = held(&session, b"abc123", 64, 4, TTL).unwrap();
    let long = held(&session, b"xxabc123yy", 64, 4, TTL).unwrap();
    assert_eq!(
      scrub_text("a xxabc123yy b abc123"),
      format!("a [{long}] b [{short}]")
    );
    session_ended(&session);
  }

  #[test]
  fn another_session_cannot_read_a_secret_and_limits_hold() {
    let session = uuid::Uuid::new_v4().to_string();
    let reference = held(&session, b"s3cret-value", 64, 1, TTL).unwrap();
    assert_eq!(
      with_value("someone-else", &reference, <[u8]>::to_vec),
      Err(SecretError::NotFound)
    );
    assert_eq!(
      held(&session, b"second", 64, 1, TTL),
      Err(SecretError::LimitReached { max: 1 })
    );
    assert_eq!(
      held(&session, &[b'x'; 65], 64, 4, TTL),
      Err(SecretError::TooLarge { max_bytes: 64 })
    );
    assert_eq!(held(&session, b"", 64, 4, TTL), Err(SecretError::Empty));
    assert!(forget(&session, &reference));
    assert!(!forget(&session, &reference));
  }

  #[test]
  fn an_expired_secret_is_gone() {
    let session = uuid::Uuid::new_v4().to_string();
    let reference = held(&session, b"expiring-secret", 64, 4, Duration::ZERO).unwrap();
    assert_eq!(length(&session, &reference), Err(SecretError::NotFound));
    assert_eq!(scrub_text("expiring-secret"), "expiring-secret");
  }
}
