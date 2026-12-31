//! What a browser of the person and this computer say to each other, sealed
//! end to end. X25519 between their link keys and HKDF-SHA256 give one
//! AES-256-GCM key for each direction, so neither side takes its own words
//! for the other's. The website has the same in `lib/chat-sync/link.ts`, and
//! both check `test-vector.json`. base64url without padding.

use crate::agent_tasks::chat_sync::b64;
use aes_gcm::aead::{Aead, KeyInit, Payload};
use aes_gcm::{Aes256Gcm, Key, Nonce};
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use base64::Engine;
use boringtun::x25519::{PublicKey, StaticSecret};
use rand::RngExt;
use ring::hkdf;

const TO_COMPUTER: &[u8] = b"donut-link/v1 to computer";
const TO_BROWSER: &[u8] = b"donut-link/v1 to browser";

/// This computer's link key. Its private half never leaves the vault.
#[derive(Clone)]
pub struct LinkKey(StaticSecret);

impl std::fmt::Debug for LinkKey {
  fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
    f.debug_struct("LinkKey")
      .field("public", &self.public())
      .finish()
  }
}

fn bytes32(text: &str) -> Option<[u8; 32]> {
  URL_SAFE_NO_PAD.decode(text).ok()?.try_into().ok()
}

impl LinkKey {
  pub fn mint() -> Self {
    let bytes: [u8; 32] = rand::rng().random();
    Self(StaticSecret::from(bytes))
  }

  pub fn from_secret(text: &str) -> Option<Self> {
    bytes32(text).map(|bytes| Self(StaticSecret::from(bytes)))
  }

  pub fn secret(&self) -> String {
    b64(&self.0.to_bytes())
  }

  pub fn public(&self) -> String {
    b64(PublicKey::from(&self.0).as_bytes())
  }

  /// The same keys on the side of the browser.
  #[cfg(test)]
  pub fn as_guest(&self, computer_id: &str, own_id: &str, computer_key: &str) -> Option<Shared> {
    let mut shared = self.with(computer_id, own_id, computer_key)?;
    std::mem::swap(&mut shared.from_browser, &mut shared.to_browser);
    Some(shared)
  }

  /// The keys shared with one browser, or with a computer that was let in.
  pub fn with(&self, computer_id: &str, browser_id: &str, browser_key: &str) -> Option<Shared> {
    let shared = self
      .0
      .diffie_hellman(&PublicKey::from(bytes32(browser_key)?));
    // A key of low order gives the same secret to everybody.
    shared.was_contributory().then(|| Shared {
      from_browser: derive(shared.as_bytes(), TO_COMPUTER),
      to_browser: derive(shared.as_bytes(), TO_BROWSER),
      computer_id: computer_id.to_string(),
      browser_id: browser_id.to_string(),
    })
  }
}

struct Len32;

impl hkdf::KeyType for Len32 {
  fn len(&self) -> usize {
    32
  }
}

fn derive(secret: &[u8], info: &[u8]) -> Aes256Gcm {
  let mut key = Key::<Aes256Gcm>::default();
  // Going on after a failure would seal with a key of zeros.
  hkdf::Salt::new(hkdf::HKDF_SHA256, &[])
    .extract(secret)
    .expand(&[info], Len32)
    .and_then(|okm| okm.fill(key.as_mut_slice()))
    .expect("HKDF-SHA256 gives 32 bytes");
  Aes256Gcm::new(&key)
}

/// The two keys of one browser and this computer.
pub struct Shared {
  from_browser: Aes256Gcm,
  to_browser: Aes256Gcm,
  computer_id: String,
  browser_id: String,
}

impl Shared {
  /// `subject` is the order's id, or `live` for a word that is not kept, so
  /// one cannot stand in for the other.
  fn aad(&self, subject: &str) -> String {
    format!(
      "donut-link/v1|{subject}|{}|{}",
      self.browser_id, self.computer_id
    )
  }

  /// The words of the browser, when it really wrote them for this computer.
  pub fn open(&self, subject: &str, data: &str) -> Option<Vec<u8>> {
    open_with(&self.from_browser, &self.aad(subject), data)
  }

  pub fn seal(&self, subject: &str, plain: &[u8]) -> Option<String> {
    seal_with(
      &self.to_browser,
      &self.aad(subject),
      plain,
      rand::rng().random(),
    )
  }
}

fn open_with(cipher: &Aes256Gcm, aad: &str, data: &str) -> Option<Vec<u8>> {
  let mut parts = data.split('.');
  let (Some("v1"), Some(nonce), Some(sealed), None) =
    (parts.next(), parts.next(), parts.next(), parts.next())
  else {
    return None;
  };
  let nonce: [u8; 12] = URL_SAFE_NO_PAD.decode(nonce).ok()?.try_into().ok()?;
  cipher
    .decrypt(
      &Nonce::from(nonce),
      Payload {
        msg: &URL_SAFE_NO_PAD.decode(sealed).ok()?,
        aad: aad.as_bytes(),
      },
    )
    .ok()
}

fn seal_with(cipher: &Aes256Gcm, aad: &str, plain: &[u8], nonce: [u8; 12]) -> Option<String> {
  let sealed = cipher
    .encrypt(
      &Nonce::from(nonce),
      Payload {
        msg: plain,
        aad: aad.as_bytes(),
      },
    )
    .ok()?;
  Some(format!("v1.{}.{}", b64(&nonce), b64(&sealed)))
}

#[cfg(test)]
mod tests {
  use super::*;
  use serde_json::Value;

  const COMPUTER: &str = "11111111-1111-4111-8111-111111111111";
  const BROWSER: &str = "22222222-2222-4222-8222-222222222222";

  #[test]
  fn words_open_only_for_whom_and_as_what_they_were_written() {
    let (computer, browser) = (LinkKey::mint(), LinkKey::mint());
    let here = computer.with(COMPUTER, BROWSER, &browser.public()).unwrap();
    let there = browser
      .as_guest(COMPUTER, BROWSER, &computer.public())
      .unwrap();
    let order = there.seal("order-1", b"start").unwrap();
    assert_eq!(here.open("order-1", &order).unwrap(), b"start");
    assert_eq!(here.open("order-2", &order), None, "another order");
    assert_eq!(here.open("live", &order), None, "another kind of word");
    assert_eq!(there.open("order-1", &order), None, "its own words");
    let picture = here.seal("live", b"jpeg").unwrap();
    assert_eq!(there.open("live", &picture).unwrap(), b"jpeg");

    let stranger = LinkKey::mint()
      .as_guest(COMPUTER, BROWSER, &computer.public())
      .unwrap();
    let forged = stranger.seal("order-1", b"start").unwrap();
    assert_eq!(here.open("order-1", &forged), None);
    let elsewhere = computer.with(BROWSER, BROWSER, &browser.public()).unwrap();
    assert_eq!(
      elsewhere.open("order-1", &order),
      None,
      "for another computer"
    );
    for bad in ["", "v1.x", "v2.AAAA.AAAA", "v1.AAAA.AAAA.AAAA"] {
      assert_eq!(here.open("order-1", bad), None);
    }
  }

  #[test]
  fn a_key_that_everybody_can_compute_is_refused() {
    let zero = b64(&[0u8; 32]);
    assert!(LinkKey::mint().with(COMPUTER, BROWSER, &zero).is_none());
    assert!(LinkKey::mint().with(COMPUTER, BROWSER, "short").is_none());
  }

  /// The vector the website checks too.
  #[test]
  fn the_test_vector_opens_and_seals_byte_for_byte() {
    let v: Value = serde_json::from_str(include_str!("test-vector.json")).unwrap();
    let text = |path: &str| v.pointer(path).and_then(Value::as_str).unwrap().to_string();
    let computer = LinkKey::from_secret(&text("/computer/secret")).unwrap();
    let browser = LinkKey::from_secret(&text("/browser/secret")).unwrap();
    assert_eq!(computer.public(), text("/computer/linkKey"));
    assert_eq!(browser.public(), text("/browser/linkKey"));
    let (computer_id, browser_id) = (text("/computer/id"), text("/browser/id"));
    let shared = computer
      .with(&computer_id, &browser_id, &browser.public())
      .unwrap();
    let plain = shared
      .open(&text("/order/id"), &text("/order/data"))
      .unwrap();
    assert_eq!(String::from_utf8(plain).unwrap(), text("/order/plain"));
    let nonce: [u8; 12] = URL_SAFE_NO_PAD
      .decode(text("/live/nonce"))
      .unwrap()
      .try_into()
      .unwrap();
    let sealed = seal_with(
      &shared.to_browser,
      &shared.aad("live"),
      text("/live/plain").as_bytes(),
      nonce,
    );
    assert_eq!(sealed.unwrap(), text("/live/data"));
    let there = browser
      .as_guest(&computer_id, &browser_id, &computer.public())
      .unwrap();
    let live = there.open("live", &text("/live/data")).unwrap();
    assert_eq!(String::from_utf8(live).unwrap(), text("/live/plain"));
  }
}
