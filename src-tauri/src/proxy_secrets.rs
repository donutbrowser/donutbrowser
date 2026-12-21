//! Proxy credentials at rest.
//!
//! A stored proxy keeps its username, password, share link (which carries the
//! credential of VLESS/VMess/Trojan/Hysteria2 servers) and its provider URLs
//! (which often carry an API token) on disk under `proxies/<id>.json` and in
//! the entity trash. Those fields are written sealed with AES-256-GCM under a
//! key derived from this installation's vault key (`vault.rs`), so the files
//! no longer hold the secrets in plain text. In memory and over sync the
//! fields stay as they were: only the file boundary seals and opens.
//!
//! A sealed value is `jftenc:v1:<base64(nonce || ciphertext)>`. Plain values
//! written by older builds are read as they are and re-saved sealed.

use aes_gcm::aead::{Aead, KeyInit};
use aes_gcm::{Aes256Gcm, Key, Nonce};
use base64::Engine as _;
use rand::RngExt;
use sha2::{Digest, Sha256};

use crate::proxy_manager::StoredProxy;

const PREFIX: &str = "jftenc:v1:";
const KEY_LABEL: &[u8] = b"jft-browser/proxy-credentials/v1";
const NONCE_LEN: usize = 12;

fn field_key(install_key: &[u8]) -> Key<Aes256Gcm> {
  let mut hasher = Sha256::new();
  hasher.update(KEY_LABEL);
  hasher.update(install_key);
  Key::<Aes256Gcm>::from(<[u8; 32]>::from(hasher.finalize()))
}

pub fn is_sealed(value: &str) -> bool {
  value.starts_with(PREFIX)
}

fn seal_value(key: &Key<Aes256Gcm>, plain: &str) -> Result<String, String> {
  let nonce_bytes: [u8; NONCE_LEN] = rand::rng().random();
  let ciphertext = Aes256Gcm::new(key)
    .encrypt(&Nonce::from(nonce_bytes), plain.as_bytes())
    .map_err(|_| "seal failed".to_string())?;
  let mut blob = nonce_bytes.to_vec();
  blob.extend_from_slice(&ciphertext);
  Ok(format!(
    "{PREFIX}{}",
    base64::engine::general_purpose::STANDARD.encode(blob)
  ))
}

fn open_value(key: &Key<Aes256Gcm>, sealed: &str) -> Result<String, String> {
  let encoded = sealed.strip_prefix(PREFIX).ok_or("not sealed")?;
  let blob = base64::engine::general_purpose::STANDARD
    .decode(encoded)
    .map_err(|_| "bad encoding".to_string())?;
  if blob.len() <= NONCE_LEN {
    return Err("too short".to_string());
  }
  let (nonce, ciphertext) = blob.split_at(NONCE_LEN);
  let nonce: [u8; NONCE_LEN] = nonce.try_into().map_err(|_| "bad nonce".to_string())?;
  let plain = Aes256Gcm::new(key)
    .decrypt(&Nonce::from(nonce), ciphertext)
    .map_err(|_| "wrong key or tampered value".to_string())?;
  String::from_utf8(plain).map_err(|_| "not utf-8".to_string())
}

/// The secret-bearing fields of a stored proxy, in one place so seal and open
/// can never disagree about which fields they cover.
fn secret_fields(proxy: &mut StoredProxy) -> [&mut Option<String>; 5] {
  [
    &mut proxy.proxy_settings.username,
    &mut proxy.proxy_settings.password,
    &mut proxy.proxy_settings.vless_uri,
    &mut proxy.dynamic_proxy_url,
    &mut proxy.rotation_url,
  ]
}

/// The secret-bearing fields, read-only.
fn secret_values(proxy: &StoredProxy) -> [Option<&str>; 5] {
  [
    proxy.proxy_settings.username.as_deref(),
    proxy.proxy_settings.password.as_deref(),
    proxy.proxy_settings.vless_uri.as_deref(),
    proxy.dynamic_proxy_url.as_deref(),
    proxy.rotation_url.as_deref(),
  ]
}

/// Whether the copy read from disk still holds a secret in plain text.
pub fn has_plain_secret(proxy: &StoredProxy) -> bool {
  secret_values(proxy)
    .into_iter()
    .flatten()
    .any(|v| !v.is_empty() && !is_sealed(v))
}

fn seal_with(key: &Key<Aes256Gcm>, proxy: &StoredProxy) -> Result<StoredProxy, String> {
  let mut sealed = proxy.clone();
  for field in secret_fields(&mut sealed) {
    if let Some(value) = field.as_ref().filter(|v| !v.is_empty() && !is_sealed(v)) {
      *field = Some(seal_value(key, value)?);
    }
  }
  Ok(sealed)
}

fn open_with(key: &Key<Aes256Gcm>, proxy: &mut StoredProxy) -> Result<(), String> {
  let mut failure = None;
  for field in secret_fields(proxy) {
    if let Some(value) = field.as_ref().filter(|v| is_sealed(v)) {
      match open_value(key, value) {
        Ok(plain) => *field = Some(plain),
        Err(e) => failure = Some(e),
      }
    }
  }
  failure.map_or(Ok(()), Err)
}

/// The copy of `proxy` to write to disk: every secret field sealed.
pub fn seal(proxy: &StoredProxy) -> Result<StoredProxy, String> {
  let key = field_key(&crate::vault::install_key()?);
  seal_with(&key, proxy)
}

/// Opens the sealed fields of a proxy read from disk, in place. A field that
/// cannot be opened (another installation's key, a damaged file) is left
/// sealed and reported, so the proxy is never used with a wrong credential.
pub fn open(proxy: &mut StoredProxy) -> Result<(), String> {
  if !secret_values(proxy).into_iter().flatten().any(is_sealed) {
    return Ok(());
  }
  let key = field_key(&crate::vault::install_key()?);
  open_with(&key, proxy)
}

#[cfg(test)]
mod tests {
  use super::*;

  fn sample() -> StoredProxy {
    let mut proxy = StoredProxy::new(
      "p".to_string(),
      crate::browser::ProxySettings {
        proxy_type: "socks5".to_string(),
        host: "proxy.example.com".to_string(),
        port: 1080,
        username: Some("alice".to_string()),
        password: Some("s3cret-pass".to_string()),
        vless_uri: None,
      },
    );
    proxy.rotation_url = Some("https://provider.example/rotate?token=abc".to_string());
    proxy
  }

  fn key(byte: u8) -> Key<Aes256Gcm> {
    field_key(&[byte; 32])
  }

  #[test]
  fn sealed_file_copy_holds_no_plain_secret() {
    let proxy = sample();
    let sealed = seal_with(&key(7), &proxy).unwrap();
    let json = serde_json::to_string(&sealed).unwrap();
    assert!(!json.contains("s3cret-pass"));
    assert!(!json.contains("alice"));
    assert!(!json.contains("token=abc"));
    assert!(
      json.contains("proxy.example.com"),
      "non-secret fields stay readable"
    );
    assert!(!has_plain_secret(&sealed));
    assert!(has_plain_secret(&proxy));
  }

  #[test]
  fn open_restores_the_original_values() {
    let proxy = sample();
    let mut read_back = seal_with(&key(7), &proxy).unwrap();
    open_with(&key(7), &mut read_back).unwrap();
    assert_eq!(read_back.proxy_settings.username.as_deref(), Some("alice"));
    assert_eq!(
      read_back.proxy_settings.password.as_deref(),
      Some("s3cret-pass")
    );
    assert_eq!(read_back.rotation_url, proxy.rotation_url);
  }

  #[test]
  fn sealing_twice_does_not_double_encrypt() {
    let once = seal_with(&key(7), &sample()).unwrap();
    let twice = seal_with(&key(7), &once).unwrap();
    assert_eq!(
      once.proxy_settings.password, twice.proxy_settings.password,
      "already sealed values are kept as they are"
    );
  }

  #[test]
  fn another_installations_key_cannot_open_and_leaves_the_value_sealed() {
    let mut sealed = seal_with(&key(7), &sample()).unwrap();
    let err = open_with(&key(8), &mut sealed).unwrap_err();
    assert!(err.contains("wrong key"));
    assert!(sealed
      .proxy_settings
      .password
      .as_deref()
      .is_some_and(is_sealed));
  }

  #[test]
  fn each_seal_uses_a_fresh_nonce() {
    let a = seal_value(&key(1), "same").unwrap();
    let b = seal_value(&key(1), "same").unwrap();
    assert_ne!(a, b);
  }

  #[test]
  fn plain_values_from_older_builds_pass_through_open() {
    let mut proxy = sample();
    open_with(&key(7), &mut proxy).unwrap();
    assert_eq!(
      proxy.proxy_settings.password.as_deref(),
      Some("s3cret-pass")
    );
  }

  #[test]
  fn a_plain_proxy_file_from_an_older_build_is_sealed_on_load() {
    let tmp = tempfile::tempdir().unwrap();
    let _guard = crate::app_dirs::set_test_data_dir(tmp.path().to_path_buf());
    let proxy = sample();
    let dir = crate::app_dirs::proxies_dir();
    std::fs::create_dir_all(&dir).unwrap();
    let file = dir.join(format!("{}.json", proxy.id));
    std::fs::write(&file, serde_json::to_string_pretty(&proxy).unwrap()).unwrap();

    let manager = crate::proxy_manager::ProxyManager::new();
    let on_disk = std::fs::read_to_string(&file).unwrap();
    assert!(
      !on_disk.contains("s3cret-pass"),
      "the file is rewritten sealed"
    );
    assert!(!on_disk.contains("token=abc"));
    let loaded = manager
      .get_stored_proxies()
      .into_iter()
      .find(|p| p.id == proxy.id)
      .unwrap();
    assert_eq!(
      loaded.proxy_settings.password.as_deref(),
      Some("s3cret-pass")
    );

    let reopened = crate::proxy_manager::ProxyManager::new()
      .get_stored_proxies()
      .into_iter()
      .find(|p| p.id == proxy.id)
      .unwrap();
    assert_eq!(reopened.proxy_settings.username.as_deref(), Some("alice"));
    assert_eq!(reopened.rotation_url, proxy.rotation_url);
  }
}
