//! Access tokens (HS256, short-lived, bound to a session), refresh tokens and
//! API keys (opaque, stored as SHA-256), and sync tokens (RS256, for donut-sync).

use jsonwebtoken::{Algorithm, DecodingKey, EncodingKey, Header, Validation};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::util::{random_bytes, random_token, sha256_hex};

pub const ISSUER: &str = "jft-server";
pub const REFRESH_PREFIX: &str = "jftr_";
pub const API_KEY_PREFIX: &str = "jft_";

#[derive(Debug, Serialize, Deserialize)]
pub struct AccessClaims {
  pub sub: Uuid,
  pub sid: Uuid,
  pub iat: u64,
  pub exp: u64,
  pub iss: String,
  pub typ: String,
}

pub struct AccessKeys {
  encoding: EncodingKey,
  decoding: DecodingKey,
}

impl AccessKeys {
  pub fn new(secret: &[u8]) -> anyhow::Result<Self> {
    Ok(Self {
      encoding: EncodingKey::from_secret(secret)?,
      decoding: DecodingKey::from_secret(secret)?,
    })
  }

  pub fn issue(&self, user: Uuid, session: Uuid, ttl_secs: u64) -> anyhow::Result<(String, u64)> {
    let now = jsonwebtoken::get_current_timestamp();
    let claims = AccessClaims {
      sub: user,
      sid: session,
      iat: now,
      exp: now + ttl_secs,
      iss: ISSUER.to_string(),
      typ: "access".to_string(),
    };
    let token = jsonwebtoken::encode(&Header::new(Algorithm::HS256), &claims, &self.encoding)?;
    Ok((token, claims.exp))
  }

  pub fn verify(&self, token: &str) -> Option<AccessClaims> {
    let mut validation = Validation::new(Algorithm::HS256);
    validation.leeway = 5;
    validation.set_issuer(&[ISSUER]);
    validation.validate_aud = false;
    let data = jsonwebtoken::decode::<AccessClaims>(token, &self.decoding, &validation).ok()?;
    (data.claims.typ == "access").then_some(data.claims)
  }
}

/// A new refresh token and the hash to store.
pub fn new_refresh_token() -> (String, String) {
  let token = format!("{REFRESH_PREFIX}{}", random_token::<32>());
  let hash = sha256_hex(token.as_bytes());
  (token, hash)
}

/// A new API key: `(full key, public prefix, secret hash)`. The prefix is the
/// lookup id; only the hash of the whole key is stored.
pub fn new_api_key() -> (String, String, String) {
  let prefix = hex::encode(random_bytes::<6>());
  let key = format!("{API_KEY_PREFIX}{prefix}_{}", random_token::<32>());
  let hash = sha256_hex(key.as_bytes());
  (key, prefix, hash)
}

/// The lookup prefix of a key shaped like one of ours.
pub fn api_key_prefix(key: &str) -> Option<&str> {
  let rest = key.strip_prefix(API_KEY_PREFIX)?;
  let (prefix, secret) = rest.split_once('_')?;
  (prefix.len() == 12 && prefix.bytes().all(|b| b.is_ascii_hexdigit()) && secret.len() >= 32)
    .then_some(prefix)
}

#[derive(Debug, Serialize, Deserialize)]
pub struct SyncClaims {
  pub sub: String,
  pub scope: String,
  /// The namespace donut-sync scopes the token to (`users/{id}/`).
  pub prefix: String,
  /// Profile limit donut-sync enforces in its own namespace (0 = unlimited).
  #[serde(rename = "profileLimit")]
  pub profile_limit: i64,
  pub iat: u64,
  pub nbf: u64,
  pub exp: u64,
  pub iss: String,
  pub jti: Uuid,
  #[serde(skip_serializing_if = "Option::is_none")]
  pub org: Option<Uuid>,
  #[serde(skip_serializing_if = "Option::is_none")]
  pub device: Option<Uuid>,
}

pub struct SyncSigner {
  encoding: EncodingKey,
}

impl SyncSigner {
  pub fn from_pem(pem: &str) -> anyhow::Result<Self> {
    Ok(Self {
      encoding: EncodingKey::from_rsa_pem(pem.as_bytes())
        .map_err(|e| anyhow::anyhow!("JFT_SYNC_JWT_PRIVATE_KEY is not an RSA private key: {e}"))?,
    })
  }

  pub fn sign(&self, claims: &SyncClaims) -> anyhow::Result<String> {
    let mut header = Header::new(Algorithm::RS256);
    header.typ = Some("JWT".to_string());
    Ok(jsonwebtoken::encode(&header, claims, &self.encoding)?)
  }
}

#[cfg(test)]
mod tests {
  use super::*;

  #[test]
  fn access_tokens_verify_and_reject_tampering() {
    let keys = AccessKeys::new(b"0123456789abcdef0123456789abcdef").unwrap();
    let (user, session) = (Uuid::new_v4(), Uuid::new_v4());
    let (token, _) = keys.issue(user, session, 60).unwrap();
    let claims = keys.verify(&token).unwrap();
    assert_eq!((claims.sub, claims.sid), (user, session));
    let other = AccessKeys::new(b"another-secret-another-secret-xx").unwrap();
    assert!(other.verify(&token).is_none());
    let mut forged = token.clone();
    forged.pop();
    assert!(keys.verify(&forged).is_none());
  }

  #[test]
  fn api_keys_have_a_lookup_prefix() {
    let (key, prefix, hash) = new_api_key();
    assert_eq!(api_key_prefix(&key), Some(prefix.as_str()));
    assert_eq!(hash, sha256_hex(key.as_bytes()));
    assert_eq!(api_key_prefix("jft_short_x"), None);
    assert_eq!(api_key_prefix("Bearer abc"), None);
  }
}
