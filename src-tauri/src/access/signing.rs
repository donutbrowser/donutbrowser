//! The key that the person's computers sign with. Each of them has the same
//! one, and nobody else has: a computer gets it inside a pairing, after its code
//! was typed on one that has it. A browser never gets it, and nothing here comes
//! from the chat key, which browsers have.
//!
//! `s2.<key id>.<version>.<tag>`: the version only grows, so an old signature
//! that somebody puts back is recognized (`plans`).

use super::cpace::lv_cat;
use super::pairing::NamedKey;
use crate::agent_tasks::chat_sync::b64;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use base64::Engine;
use rand::RngExt;
use ring::hmac;
use serde::{Deserialize, Serialize};
use zeroize::Zeroizing;

const PROTOCOL: &[u8] = b"donut-seal/v2";

#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SigningKey {
  pub id: String,
  key: Zeroizing<String>,
  /// The chat key that it came with. It counts while that one is the account's:
  /// new keys for the account are always both. None: it counts for no account.
  pub chat_key_id: Option<String>,
}

impl std::fmt::Debug for SigningKey {
  fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
    f.debug_struct("SigningKey").field("id", &self.id).finish()
  }
}

/// What a signature is about.
#[derive(Clone, Copy)]
pub struct Subject<'a> {
  pub kind: &'a str,
  pub id: &'a str,
  pub digest: &'a [u8; 32],
}

impl SigningKey {
  pub fn mint() -> Self {
    let mut rng = rand::rng();
    let id: [u8; 8] = rng.random();
    let key: Zeroizing<[u8; 32]> = Zeroizing::new(rng.random());
    Self {
      id: b64(&id),
      key: Zeroizing::new(b64(&*key)),
      chat_key_id: None,
    }
  }

  pub fn from_pairing(key: NamedKey, chat_key_id: &str) -> Self {
    Self {
      id: key.id,
      key: key.key,
      chat_key_id: Some(chat_key_id.to_string()),
    }
  }

  /// It counts as long as this chat key does.
  pub fn with_chat_key(self, id: &str) -> Self {
    Self {
      chat_key_id: Some(id.to_string()),
      ..self
    }
  }

  pub fn named(&self) -> NamedKey {
    NamedKey {
      id: self.id.clone(),
      key: self.key.clone(),
    }
  }

  fn hmac(&self) -> Option<hmac::Key> {
    let key = Zeroizing::new(URL_SAFE_NO_PAD.decode(self.key.as_bytes()).ok()?);
    (key.len() == 32).then(|| hmac::Key::new(hmac::HMAC_SHA256, &key))
  }

  fn words(subject: Subject, version: u64) -> Vec<u8> {
    lv_cat(&[
      PROTOCOL,
      subject.kind.as_bytes(),
      subject.id.as_bytes(),
      &version.to_be_bytes(),
      subject.digest,
    ])
  }

  pub fn seal(&self, subject: Subject, version: u64) -> Option<String> {
    let tag = hmac::sign(&self.hmac()?, &Self::words(subject, version));
    let tag = b64(tag.as_ref());
    Some(format!("s2.{}.{version}.{tag}", self.id))
  }

  /// The version of a right signature of this key.
  pub fn version_of(&self, subject: Subject, seal: &str) -> Option<u64> {
    let mut parts = seal.split('.');
    let (Some("s2"), Some(id), Some(version), Some(tag), None) = (
      parts.next(),
      parts.next(),
      parts.next(),
      parts.next(),
      parts.next(),
    ) else {
      return None;
    };
    let version: u64 = version.parse().ok()?;
    let tag = URL_SAFE_NO_PAD.decode(tag).ok()?;
    let right =
      id == self.id && hmac::verify(&self.hmac()?, &Self::words(subject, version), &tag).is_ok();
    right.then_some(version)
  }
}

#[cfg(test)]
mod tests {
  use super::*;

  #[test]
  fn a_signature_counts_for_one_subject_one_version_and_one_key() {
    let key = SigningKey::mint();
    let subject = Subject {
      kind: "recipe",
      id: "r1",
      digest: &[7; 32],
    };
    let seal = key.seal(subject, 12).unwrap();
    assert_eq!(key.version_of(subject, &seal), Some(12));
    assert_eq!(SigningKey::mint().version_of(subject, &seal), None);
    for other in [
      Subject {
        kind: "schedule",
        ..subject
      },
      Subject {
        id: "r2",
        ..subject
      },
      Subject {
        digest: &[8; 32],
        ..subject
      },
    ] {
      assert_eq!(key.version_of(other, &seal), None);
    }
    let newer = seal.replace(".12.", ".13.");
    assert_ne!(newer, seal);
    assert_eq!(key.version_of(subject, &newer), None);
    for odd in ["", "s1.a.1.b", "s2.a.b.c", &format!("{seal}.x")] {
      assert_eq!(key.version_of(subject, odd), None, "{odd}");
    }
  }

  #[test]
  fn a_key_that_came_over_a_pairing_signs_the_same() {
    let there = SigningKey::mint();
    let here = SigningKey::from_pairing(there.named(), "chat");
    let subject = Subject {
      kind: "recipe",
      id: "r1",
      digest: &[7; 32],
    };
    assert_eq!(here.seal(subject, 1), there.seal(subject, 1));
    let written = serde_json::to_string(&here).unwrap();
    assert_eq!(serde_json::from_str::<SigningKey>(&written).unwrap(), here);
    assert!(!format!("{here:?}").contains(&*here.key));
  }
}
