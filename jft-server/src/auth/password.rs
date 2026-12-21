//! Argon2id password hashes in PHC string form.

use argon2::Argon2;
use argon2::password_hash::phc::PasswordHash;
use argon2::password_hash::{PasswordHasher, PasswordVerifier};

pub fn hash(password: &str) -> anyhow::Result<String> {
  let hash: PasswordHash = Argon2::default()
    .hash_password(password.as_bytes())
    .map_err(|e| anyhow::anyhow!("password hashing failed: {e}"))?;
  Ok(hash.to_string())
}

pub fn verify(password: &str, stored: &str) -> bool {
  let Ok(parsed) = PasswordHash::new(stored) else {
    return false;
  };
  Argon2::default()
    .verify_password(password.as_bytes(), &parsed)
    .is_ok()
}

/// A hash to verify against when the account does not exist, so a missing
/// account takes as long to refuse as a wrong password.
pub fn dummy_hash() -> &'static str {
  static DUMMY: std::sync::OnceLock<String> = std::sync::OnceLock::new();
  DUMMY.get_or_init(|| hash("dummy-password-for-timing").expect("argon2 works"))
}

/// Runs the (CPU-heavy) hash off the async workers.
pub async fn hash_async(password: String) -> anyhow::Result<String> {
  tokio::task::spawn_blocking(move || hash(&password)).await?
}

pub async fn verify_async(password: String, stored: String) -> bool {
  tokio::task::spawn_blocking(move || verify(&password, &stored))
    .await
    .unwrap_or(false)
}

#[cfg(test)]
mod tests {
  #[test]
  fn hashes_verify_only_their_password() {
    let stored = super::hash("correct horse battery staple").unwrap();
    assert!(stored.starts_with("$argon2id$"));
    assert!(super::verify("correct horse battery staple", &stored));
    assert!(!super::verify("wrong", &stored));
    assert!(!super::verify("x", "not a hash"));
  }
}
