//! What may not leave in a message: Telegram can read what a bot sends. An
//! agent asks in its own words, and a page can put a password, a code or a
//! cookie in them. The window shows the text as it is.

use regex_lite::Regex;
use std::sync::LazyLock;

const MASK: &str = "•••";

struct Rule {
  find: Regex,
  put: &'static str,
}

// Case folding here is ASCII only, so other scripts name both cases.
static RULES: LazyLock<Vec<Rule>> = LazyLock::new(|| {
  let rule = |find: &str, put: &'static str| Rule {
    find: Regex::new(find).expect("a valid mask"),
    put,
  };
  vec![
    rule(
      r"(?s)-----BEGIN [^-\r\n]*PRIVATE KEY-----.*?(?:-----END [^-\r\n]*PRIVATE KEY-----|$)",
      MASK,
    ),
    // Everything a cookie header carries, to the end of its line.
    rule(r"(?i)\b((?:set-)?cookie\s*:)[^\r\n]+", "${1} •••"),
    rule(
      r"(?i)\b(authorization\s*:\s*(?:[a-z]+\s+)?|bearer\s+)[A-Za-z0-9._~+/=-]{8,}",
      "${1}•••",
    ),
    rule(r"(?i)([a-z][a-z0-9+.-]*://)[^\s/@:]+:[^\s/@]+@", "${1}•••@"),
    rule(
      r"(?i)([?&#](?:[a-z0-9_-]*(?:token|secret|key|code|password|session|sig|signature|auth)[a-z0-9_-]*)=)[^\s&#]+",
      "${1}•••",
    ),
    rule(
      r"\beyJ[A-Za-z0-9_-]{8,}\.[A-Za-z0-9_-]{8,}(?:\.[A-Za-z0-9_-]*)?",
      MASK,
    ),
    // "password: x", "password is x", in the languages of the app.
    rule(
      r"(?i)((?:password|passwd|passcode|passphrase|pwd|api[ _-]?key|secret|token|contraseña|senha|mot de passe|passwort|kennwort|[Пп]арол[ья]|[Şş]ifre|parola|mật khẩu|パスワード|비밀번호|密码|密碼)\s*(?:is|es|est|ist|é|:|=|：|は|是|为)\s*)[^\s,;]+",
      "${1}•••",
    ),
    // A one-time code: digits after a word that names one.
    rule(
      r"(?i)((?:code|codes|otp|pin|código|codigo|[Кк]ода?|kodu?|mã|コード|코드|인증번호|验证码|驗證碼)[^0-9\r\n]{0,24})[0-9](?:[ -]?[0-9]){3,9}\b",
      "${1}•••",
    ),
    // The same, with the word after the digits: "482913 is your code".
    rule(
      r"(?i)\b[0-9](?:[ -]?[0-9]){3,9}(\s+(?:is|es|est|ist|é)\s+[^\r\n]{0,20}(?:code|código|codigo|pin)\b)",
      "•••${1}",
    ),
  ]
});

/// `text` as it may go to the phone.
pub fn mask(text: &str) -> String {
  let scrubbed = crate::mcp_secrets::scrub_text(text);
  let mut out = crate::mcp_redact::mask_cards(&scrubbed, MASK).into_owned();
  for rule in RULES.iter() {
    if rule.find.is_match(&out) {
      out = rule.find.replace_all(&out, rule.put).into_owned();
    }
  }
  out
}

#[cfg(test)]
mod tests {
  use super::*;

  #[test]
  fn secrets_stay_on_the_computer() {
    for (text, kept) in [
      (
        "The code is 482913. Enter it?",
        "The code is •••. Enter it?",
      ),
      ("Your code: 482 913", "Your code: •••"),
      ("482913 is your login code", "••• is your login code"),
      ("Код 482913 подходит?", "Код ••• подходит?"),
      ("验证码：482913", "验证码：•••"),
      ("Пароль: hunter2", "Пароль: •••"),
      (
        "Use password: hunter2, then go on",
        "Use password: •••, then go on",
      ),
      ("El contraseña es hunter2", "El contraseña es •••"),
      (
        "Cookie: sid=abc; theme=dark\nSend it?",
        "Cookie: •••\nSend it?",
      ),
      ("Bearer abcdefgh12345678 works", "Bearer ••• works"),
      (
        "Open https://shop.example/reset?token=abc123&lang=en ?",
        "Open https://shop.example/reset?token=••• ?",
      ),
      ("https://bob:pw@shop.example/", "https://•••@shop.example/"),
      ("Pay with 4242 4242 4242 4242 12/34?", "Pay with ••• 12/34?"),
    ] {
      assert_eq!(mask(text), kept);
    }
  }

  #[test]
  fn an_ordinary_question_is_left_alone() {
    for text in [
      "Pay $1,249.90 to Example GmbH for order 100482913?",
      "Delete 12 drafts from 2026-11-04?",
      "Which card: Visa 4242 or Mastercard 4444?",
      "Submit the search form on this page?",
      "Send the message to https://shop.example/orders/48291?",
    ] {
      assert_eq!(mask(text), text);
    }
  }
}
