//! The one-time code that ties one Telegram account to this app. It travels
//! in the link and the QR code the window shows, so only a person who sees
//! the window has it.

use rand::RngExt;
use serde::Serialize;
use std::time::{Duration, Instant};
use subtle::ConstantTimeEq;

/// How long a code can be used.
pub const LIFETIME: Duration = Duration::from_secs(10 * 60);
/// Wrong codes taken before the code is void.
const ATTEMPTS: u8 = 5;
/// Characters of a code. Telegram takes these in a start link, at most 64.
const ALPHABET: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789-_";
const CODE_CHARS: usize = 24;

/// `len` random characters of `ALPHABET`, six bits each.
pub fn random_token(len: usize) -> String {
  let mut rng = rand::rng();
  (0..len)
    .map(|_| char::from(ALPHABET[rng.random_range(0..ALPHABET.len())]))
    .collect()
}

#[derive(Debug)]
pub struct Pairing {
  code: String,
  ends: Instant,
  /// For the window's countdown, in milliseconds since 1970.
  pub expires_at: u64,
  attempts_left: u8,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Attempt {
  Paired,
  Wrong,
  /// The code is void: too old, or tried wrong too often.
  Void,
}

impl Pairing {
  pub fn new(now: Instant, now_ms: u64) -> Self {
    Self {
      code: random_token(CODE_CHARS),
      ends: now + LIFETIME,
      expires_at: now_ms + LIFETIME.as_millis() as u64,
      attempts_left: ATTEMPTS,
    }
  }

  pub fn expired(&self, now: Instant) -> bool {
    now >= self.ends
  }

  pub fn ends(&self) -> Instant {
    self.ends
  }

  /// Someone sent `code`. A code that paired is used up: the caller drops
  /// the pairing on every outcome but `Wrong`.
  pub fn attempt(&mut self, code: &str, now: Instant) -> Attempt {
    if self.expired(now) || self.attempts_left == 0 {
      return Attempt::Void;
    }
    if bool::from(code.as_bytes().ct_eq(self.code.as_bytes())) {
      return Attempt::Paired;
    }
    self.attempts_left -= 1;
    if self.attempts_left == 0 {
      Attempt::Void
    } else {
      Attempt::Wrong
    }
  }

  pub fn link(&self, username: &str) -> String {
    format!("https://t.me/{username}?start={}", self.code)
  }
}

/// A QR code: an SVG path of its dark modules, each one unit wide.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct QrCode {
  pub size: i32,
  pub path: String,
}

pub fn qr_code(text: &str) -> Option<QrCode> {
  use std::fmt::Write;
  let code = qrcodegen::QrCode::encode_text(text, qrcodegen::QrCodeEcc::Medium).ok()?;
  let mut path = String::new();
  for y in 0..code.size() {
    let mut x = 0;
    while x < code.size() {
      let start = x;
      while x < code.size() && code.get_module(x, y) {
        x += 1;
      }
      if x > start {
        let _ = write!(path, "M{start} {y}h{}v1H{start}z", x - start);
      }
      x += 1;
    }
  }
  Some(QrCode {
    size: code.size(),
    path,
  })
}

#[cfg(test)]
mod tests {
  use super::*;

  #[test]
  fn a_code_pairs_until_it_expires_or_is_guessed_at() {
    let now = Instant::now();
    let mut pairing = Pairing::new(now, 0);
    let code = pairing.code.clone();
    assert_eq!(pairing.attempt("nope", now), Attempt::Wrong);
    assert_eq!(pairing.attempt(&code, now), Attempt::Paired);
    assert_eq!(pairing.attempt(&code, now + LIFETIME), Attempt::Void);

    let mut guessed = Pairing::new(now, 0);
    let code = guessed.code.clone();
    for _ in 0..ATTEMPTS - 1 {
      assert_eq!(guessed.attempt("nope", now), Attempt::Wrong);
    }
    assert_eq!(guessed.attempt("nope", now), Attempt::Void);
    assert_eq!(guessed.attempt(&code, now), Attempt::Void);
  }

  #[test]
  fn a_link_fits_what_telegram_takes() {
    let pairing = Pairing::new(Instant::now(), 0);
    let link = pairing.link("my_agent_bot");
    let (address, code) = link.split_once("?start=").unwrap();
    assert_eq!(address, "https://t.me/my_agent_bot");
    assert!(code.len() <= 64 && code.bytes().all(|b| ALPHABET.contains(&b)));
    let qr = qr_code(&link).unwrap();
    assert!(qr.size >= 21 && qr.path.starts_with("M0 0h7"));
  }
}
