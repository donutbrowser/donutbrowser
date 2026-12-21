//! RFC 6238 time-based one-time passwords (HMAC-SHA1, 6 digits, 30 s), the
//! parameters every authenticator app supports.

use aws_lc_rs::hmac;

pub const STEP_SECS: u64 = 30;
pub const DIGITS: u32 = 6;
/// One step either side, for clock skew.
const SKEW: i64 = 1;
const ALPHABET: &[u8; 32] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZ234567";

pub fn base32_encode(data: &[u8]) -> String {
  let mut out = String::with_capacity(data.len().div_ceil(5) * 8);
  let mut buffer: u32 = 0;
  let mut bits = 0;
  for &byte in data {
    buffer = (buffer << 8) | u32::from(byte);
    bits += 8;
    while bits >= 5 {
      bits -= 5;
      out.push(ALPHABET[((buffer >> bits) & 31) as usize] as char);
    }
  }
  if bits > 0 {
    out.push(ALPHABET[((buffer << (5 - bits)) & 31) as usize] as char);
  }
  out
}

pub fn base32_decode(text: &str) -> Option<Vec<u8>> {
  let mut out = Vec::with_capacity(text.len() * 5 / 8);
  let mut buffer: u32 = 0;
  let mut bits = 0;
  for c in text.chars().filter(|c| *c != '=' && !c.is_whitespace()) {
    let value = ALPHABET
      .iter()
      .position(|&a| a as char == c.to_ascii_uppercase())? as u32;
    buffer = (buffer << 5) | value;
    bits += 5;
    if bits >= 8 {
      bits -= 8;
      out.push((buffer >> bits) as u8);
    }
  }
  Some(out)
}

/// The code for one time step (HOTP of the step counter, RFC 4226).
pub fn code_at_step(secret: &[u8], step: u64, digits: u32) -> String {
  let key = hmac::Key::new(hmac::HMAC_SHA1_FOR_LEGACY_USE_ONLY, secret);
  let tag = hmac::sign(&key, &step.to_be_bytes());
  let hash = tag.as_ref();
  let offset = (hash[hash.len() - 1] & 0x0f) as usize;
  let binary = (u32::from(hash[offset] & 0x7f) << 24)
    | (u32::from(hash[offset + 1]) << 16)
    | (u32::from(hash[offset + 2]) << 8)
    | u32::from(hash[offset + 3]);
  let code = binary % 10u32.pow(digits);
  format!("{code:0width$}", width = digits as usize)
}

pub fn current_step(unix_secs: u64) -> u64 {
  unix_secs / STEP_SECS
}

/// The step `code` matches within the skew window, if any, and only if it is
/// later than `last_used_step` (a code is accepted once).
pub fn verify(
  secret: &[u8],
  code: &str,
  unix_secs: u64,
  last_used_step: Option<i64>,
) -> Option<u64> {
  let code = code.trim();
  if code.len() != DIGITS as usize || !code.bytes().all(|b| b.is_ascii_digit()) {
    return None;
  }
  let now = current_step(unix_secs) as i64;
  for delta in -SKEW..=SKEW {
    let step = now + delta;
    if step < 0 || last_used_step.is_some_and(|last| step <= last) {
      continue;
    }
    let expected = code_at_step(secret, step as u64, DIGITS);
    if crate::util::constant_time_eq(&expected, code) {
      return Some(step as u64);
    }
  }
  None
}

pub fn otpauth_url(issuer: &str, account: &str, secret_b32: &str) -> String {
  let label = format!("{issuer}:{account}");
  let mut url = url::Url::parse("otpauth://totp/").expect("static URL");
  url.set_path(&label);
  url
    .query_pairs_mut()
    .append_pair("secret", secret_b32)
    .append_pair("issuer", issuer)
    .append_pair("algorithm", "SHA1")
    .append_pair("digits", &DIGITS.to_string())
    .append_pair("period", &STEP_SECS.to_string());
  url.to_string()
}

#[cfg(test)]
mod tests {
  use super::*;

  #[test]
  fn rfc6238_sha1_vectors() {
    // RFC 6238 appendix B, SHA1 secret, 8 digits.
    let secret = b"12345678901234567890";
    for (time, expected) in [
      (59u64, "94287082"),
      (1_111_111_109, "07081804"),
      (1_111_111_111, "14050471"),
      (1_234_567_890, "89005924"),
      (2_000_000_000, "69279037"),
      (20_000_000_000, "65353130"),
    ] {
      assert_eq!(code_at_step(secret, time / 30, 8), expected, "time {time}");
    }
  }

  #[test]
  fn base32_round_trip_and_rfc4648_vectors() {
    assert_eq!(base32_encode(b"foobar"), "MZXW6YTBOI");
    assert_eq!(base32_decode("MZXW6YTBOI======").unwrap(), b"foobar");
    let data: Vec<u8> = (0..=255).collect();
    assert_eq!(base32_decode(&base32_encode(&data)).unwrap(), data);
    assert!(base32_decode("not base32!").is_none());
  }

  #[test]
  fn a_code_is_accepted_once_and_only_near_its_time() {
    let secret = b"12345678901234567890";
    let now = 1_700_000_000;
    let code = code_at_step(secret, current_step(now), DIGITS);
    let step = verify(secret, &code, now, None).unwrap();
    assert_eq!(verify(secret, &code, now, Some(step as i64)), None);
    assert!(verify(secret, &code, now + 30, None).is_some());
    assert_eq!(verify(secret, &code, now + 120, None), None);
    assert_eq!(verify(secret, "12345", now, None), None);
  }
}
