//! The chat sync crypto, byte for byte as the web reads it. AES-256-GCM seals
//! each chat, gzipped JSON, under the account's chat key. base64url without
//! padding. The key itself goes from one device to another inside a pairing
//! (`access::pairing`).

use crate::access::pairing::NamedKey;
use aes_gcm::aead::{Aead, KeyInit, Payload};
use aes_gcm::{Aes256Gcm, Key, Nonce};
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use base64::Engine;
use flate2::read::GzDecoder;
use flate2::write::GzEncoder;
use flate2::Compression;
use rand::RngExt;
use std::io::{Read, Write};
use zeroize::Zeroizing;

/// The most a sealed chat may unpack to; more is not a chat.
const MAX_PLAIN: u64 = 64 << 20;

pub fn b64(bytes: &[u8]) -> String {
  URL_SAFE_NO_PAD.encode(bytes)
}

fn unb64(text: &str) -> Option<Vec<u8>> {
  URL_SAFE_NO_PAD.decode(text).ok()
}

/// The account's chat key and its id.
#[derive(Clone, PartialEq, Eq)]
pub struct ChatKey {
  pub id: String,
  pub key: Zeroizing<[u8; 32]>,
}

impl std::fmt::Debug for ChatKey {
  fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
    f.debug_struct("ChatKey").field("id", &self.id).finish()
  }
}

impl ChatKey {
  pub fn mint() -> Self {
    let id: [u8; 16] = rand::rng().random();
    Self {
      id: b64(&id),
      key: Zeroizing::new(rand::rng().random()),
    }
  }

  pub fn from_parts(id: &str, key: &str) -> Option<Self> {
    let key: [u8; 32] = unb64(key)?.try_into().ok()?;
    Some(Self {
      id: id.to_string(),
      key: Zeroizing::new(key),
    })
  }

  pub fn key_b64(&self) -> String {
    b64(&*self.key)
  }

  /// As it goes to another side of a pairing.
  pub fn named(&self) -> NamedKey {
    NamedKey {
      id: self.id.clone(),
      key: Zeroizing::new(self.key_b64()),
    }
  }

  fn cipher(&self) -> Aes256Gcm {
    Aes256Gcm::new(&Key::<Aes256Gcm>::from(*self.key))
  }
}

fn chat_aad(chat_id: &str) -> String {
  format!("donut-chat/v1 chat|{chat_id}")
}

/// A chat's JSON, gzipped and sealed under the chat key.
pub fn seal_chat(key: &ChatKey, chat_id: &str, json: &[u8]) -> Option<String> {
  let mut gzip = GzEncoder::new(Vec::new(), Compression::default());
  gzip.write_all(json).ok()?;
  seal_plain(key, chat_id, &gzip.finish().ok()?, rand::rng().random())
}

fn seal_plain(key: &ChatKey, chat_id: &str, plain: &[u8], nonce: [u8; 12]) -> Option<String> {
  let aad = chat_aad(chat_id);
  let sealed = key
    .cipher()
    .encrypt(
      &Nonce::from(nonce),
      Payload {
        msg: plain,
        aad: aad.as_bytes(),
      },
    )
    .ok()?;
  Some(format!("v1.{}.{}.{}", key.id, b64(&nonce), b64(&sealed)))
}

/// The JSON of a sealed chat, when it opens under the chat key.
pub fn open_chat(key: &ChatKey, chat_id: &str, data: &str) -> Option<Vec<u8>> {
  let mut parts = data.split('.');
  let (Some("v1"), Some(key_id), Some(nonce), Some(sealed), None) = (
    parts.next(),
    parts.next(),
    parts.next(),
    parts.next(),
    parts.next(),
  ) else {
    return None;
  };
  if key_id != key.id {
    return None;
  }
  let nonce: [u8; 12] = unb64(nonce)?.try_into().ok()?;
  let aad = chat_aad(chat_id);
  let plain = key
    .cipher()
    .decrypt(
      &Nonce::from(nonce),
      Payload {
        msg: &unb64(sealed)?,
        aad: aad.as_bytes(),
      },
    )
    .ok()?;
  let mut json = Vec::new();
  GzDecoder::new(plain.as_slice())
    .take(MAX_PLAIN + 1)
    .read_to_end(&mut json)
    .ok()?;
  (json.len() as u64 <= MAX_PLAIN).then_some(json)
}

#[cfg(test)]
mod tests {
  use super::*;
  use serde_json::Value;

  /// The vector the web checks too (infra `apps/web/src/lib/chat-sync/test-vector.json`).
  const VECTOR: &str = include_str!("test-vector.json");

  fn vector() -> Value {
    serde_json::from_str(VECTOR).unwrap()
  }

  fn text<'a>(v: &'a Value, path: &[&str]) -> &'a str {
    path
      .iter()
      .fold(v, |v, key| &v[*key])
      .as_str()
      .unwrap_or_else(|| panic!("{path:?}"))
  }

  fn bytes(v: &Value, path: &[&str]) -> Vec<u8> {
    unb64(text(v, path)).unwrap()
  }

  fn vector_key(v: &Value) -> ChatKey {
    ChatKey::from_parts(text(v, &["keyId"]), text(v, &["chatKey"])).unwrap()
  }

  #[test]
  fn the_test_vector_opens_and_seals_byte_for_byte() {
    let v = vector();
    let key = vector_key(&v);
    // The chat record: the given gzip bytes seal to `data`, and `data` opens
    // to the chat JSON, which reads as a chat.
    assert_eq!(chat_aad(text(&v, &["chatId"])), text(&v, &["chatAad"]));
    let nonce: [u8; 12] = bytes(&v, &["chatNonce"]).try_into().unwrap();
    let data = seal_plain(
      &key,
      text(&v, &["chatId"]),
      &bytes(&v, &["chatGzip"]),
      nonce,
    )
    .unwrap();
    assert_eq!(data, text(&v, &["data"]));
    let json = open_chat(&key, text(&v, &["chatId"]), &data).unwrap();
    assert_eq!(json, text(&v, &["chatJson"]).as_bytes());
    let chat: crate::agent_tasks::chat::Chat = serde_json::from_slice(&json).unwrap();
    assert_eq!(chat.profile_name.as_deref(), Some("Travel"));
    assert_eq!(chat.turns[0].task.steps.len(), 2);
  }

  #[test]
  fn a_chat_round_trips_and_opens_only_where_it_was_sealed() {
    let key = ChatKey::mint();
    let json = br#"{"id":"a"}"#;
    let data = seal_chat(&key, "chat-a", json).unwrap();
    assert!(data.starts_with(&format!("v1.{}.", key.id)));
    assert_eq!(open_chat(&key, "chat-a", &data).unwrap(), json);
    // Another chat id is another AAD.
    assert_eq!(open_chat(&key, "chat-b", &data), None);
    // Another key with the same id opens nothing.
    let other = ChatKey {
      id: key.id.clone(),
      key: ChatKey::mint().key,
    };
    assert_eq!(open_chat(&other, "chat-a", &data), None);
    // A changed byte fails the tag.
    let mut tampered = data.clone().into_bytes();
    let last = tampered.len() - 2;
    tampered[last] = if tampered[last] == b'A' { b'B' } else { b'A' };
    assert_eq!(
      open_chat(&key, "chat-a", &String::from_utf8(tampered).unwrap()),
      None
    );
    assert_eq!(open_chat(&key, "chat-a", "v1.x.y"), None);
  }
}
