//! The short-lived agent token for agent tasks. Donut gets it with the
//! signed-in account and hands it over; the browser never sees the account's
//! refresh token.

use serde_json::Value;
use std::future::Future;
use std::sync::{Mutex, MutexGuard};

/// Mint a new token this long before the old one expires.
pub const REFRESH_MARGIN_SECS: u64 = 120;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AgentToken {
  pub token: String,
  /// Unix seconds.
  pub expires_at: u64,
  /// The cloud wants each browser's reply before it works, and answers with
  /// a token for that browser alone.
  pub ask: bool,
}

/// The token in use and the account it is for: the count goes up each time an
/// account leaves this device.
struct Held {
  account: u64,
  token: Option<AgentToken>,
}

/// The token in use, and the turn of the one caller that mints a new one.
struct Slot {
  held: Mutex<Held>,
  minting: tokio::sync::Mutex<()>,
}

static SLOT: Slot = Slot::new();

pub fn needs_refresh(now: u64, expires_at: u64) -> bool {
  now.saturating_add(REFRESH_MARGIN_SECS) >= expires_at
}

/// `expiresAt` as unix seconds, from seconds, milliseconds or an RFC 3339 date.
pub fn parse_expiry(value: &Value) -> Option<u64> {
  if let Some(number) = value.as_u64() {
    return Some(if number > 100_000_000_000 {
      number / 1000
    } else {
      number
    });
  }
  let text = value.as_str()?;
  if let Ok(number) = text.parse::<u64>() {
    return parse_expiry(&Value::from(number));
  }
  chrono::DateTime::parse_from_rfc3339(text)
    .ok()
    .and_then(|at| u64::try_from(at.timestamp()).ok())
}

pub fn decode(body: &Value) -> Option<AgentToken> {
  let token = body.get("token")?.as_str()?.trim();
  if token.is_empty() {
    return None;
  }
  Some(AgentToken {
    token: token.to_string(),
    expires_at: parse_expiry(body.get("expiresAt")?)?,
    ask: body.get("ask").and_then(Value::as_bool).unwrap_or(false),
  })
}

impl Slot {
  const fn new() -> Self {
    Self {
      held: Mutex::new(Held {
        account: 0,
        token: None,
      }),
      minting: tokio::sync::Mutex::const_new(()),
    }
  }

  fn held(&self) -> MutexGuard<'_, Held> {
    self.held.lock().unwrap_or_else(|p| p.into_inner())
  }

  fn cached(&self, now: u64) -> Option<AgentToken> {
    self
      .held()
      .token
      .clone()
      .filter(|token| !needs_refresh(now, token.expires_at))
  }

  /// One caller at a time mints; a caller that waited for it takes that token.
  /// A token that arrives after its account left goes to nobody.
  async fn current<F, Fut>(
    &self,
    now: impl Fn() -> u64,
    mint: F,
  ) -> Result<(AgentToken, bool), String>
  where
    F: FnOnce() -> Fut,
    Fut: Future<Output = Result<AgentToken, String>>,
  {
    if let Some(token) = self.cached(now()) {
      return Ok((token, false));
    }
    let _turn = self.minting.lock().await;
    if let Some(token) = self.cached(now()) {
      return Ok((token, false));
    }
    let account = self.account();
    let token = mint().await?;
    {
      let mut held = self.held();
      if held.account != account {
        return Err(crate::backend_error("CLOUD_NOT_SIGNED_IN"));
      }
      held.token = Some(token.clone());
    }
    log::info!(
      "Agent token minted expires_in_s={}",
      token.expires_at.saturating_sub(now())
    );
    Ok((token, true))
  }

  fn account(&self) -> u64 {
    self.held().account
  }

  fn clear(&self) {
    self.held().token = None;
  }

  fn account_left(&self) {
    let mut held = self.held();
    held.account += 1;
    held.token = None;
  }
}

/// A token good for at least the refresh margin, minted when needed.
/// Returns whether this call minted it, so the caller hands it to every
/// running browser.
pub async fn current() -> Result<(AgentToken, bool), String> {
  SLOT
    .current(crate::proxy_manager::now_secs, super::cloud::mint_token)
    .await
}

/// Forget the token: the entitlement went, or an engine cannot use it.
pub fn clear() {
  SLOT.clear();
}

/// Forget the token and refuse one that is on its way: its account signed out.
pub fn account_left() {
  SLOT.account_left();
}

/// Changes when an account leaves this device.
pub fn account() -> u64 {
  SLOT.account()
}

#[cfg(test)]
mod tests {
  use super::*;
  use serde_json::json;

  #[test]
  fn a_token_is_renewed_before_it_expires() {
    assert!(!needs_refresh(1_000, 1_000 + REFRESH_MARGIN_SECS + 1));
    assert!(needs_refresh(1_000, 1_000 + REFRESH_MARGIN_SECS));
    assert!(needs_refresh(2_000, 1_000));
  }

  #[test]
  fn the_expiry_reads_seconds_milliseconds_or_a_date() {
    assert_eq!(parse_expiry(&json!(1_800_000_000)), Some(1_800_000_000));
    assert_eq!(
      parse_expiry(&json!(1_800_000_000_000u64)),
      Some(1_800_000_000)
    );
    assert_eq!(parse_expiry(&json!("1800000000")), Some(1_800_000_000));
    assert_eq!(
      parse_expiry(&json!("2027-01-15T08:00:00Z")),
      Some(1_800_000_000)
    );
    assert_eq!(parse_expiry(&json!("soon")), None);
    assert_eq!(parse_expiry(&json!(null)), None);
  }

  #[test]
  fn a_token_reply_needs_both_fields() {
    let good = decode(&json!({"token": "jwt", "expiresAt": 1_800_000_000})).unwrap();
    assert_eq!(good.token, "jwt");
    assert!(!good.ask);
    let asks = json!({"token": "jwt", "expiresAt": 1_800_000_000, "ask": true});
    assert!(decode(&asks).unwrap().ask);
    assert!(decode(&json!({"token": "  ", "expiresAt": 1})).is_none());
    assert!(decode(&json!({"token": "jwt"})).is_none());
  }

  fn a_token(name: &str) -> AgentToken {
    AgentToken {
      token: name.into(),
      expires_at: 10_000,
      ask: false,
    }
  }

  #[tokio::test]
  async fn the_next_account_gets_its_own_token() {
    let slot = Slot::new();
    let first = slot.current(|| 1_000, || async { Ok(a_token("first")) });
    assert_eq!(first.await.unwrap().0.token, "first");
    slot.account_left();
    let second = slot.current(|| 1_000, || async { Ok(a_token("second")) });
    assert_eq!(second.await.unwrap(), (a_token("second"), true));
  }

  #[tokio::test]
  async fn a_token_that_arrives_after_the_sign_out_is_dropped() {
    let slot = Slot::new();
    let late = slot.current(
      || 1_000,
      || async {
        slot.account_left();
        Ok(a_token("first"))
      },
    );
    let refused = late.await.unwrap_err();
    assert!(refused.contains("CLOUD_NOT_SIGNED_IN"), "{refused}");
    assert_eq!(slot.cached(1_000), None);
  }

  #[tokio::test]
  async fn many_callers_share_one_mint() {
    static MINTS: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
    static SHARED: Slot = Slot::new();
    let callers = (0..8).map(|_| {
      tokio::spawn(async {
        SHARED
          .current(
            || 1_000,
            || async {
              MINTS.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
              tokio::time::sleep(std::time::Duration::from_millis(20)).await;
              Ok(AgentToken {
                token: "jwt".into(),
                expires_at: 10_000,
                ask: false,
              })
            },
          )
          .await
      })
    });
    let mut minted = 0;
    for caller in callers {
      let (token, new) = caller.await.unwrap().unwrap();
      assert_eq!(token.token, "jwt");
      minted += usize::from(new);
    }
    assert_eq!(MINTS.load(std::sync::atomic::Ordering::SeqCst), 1);
    assert_eq!(minted, 1, "only the caller that minted hands it out");
  }
}
