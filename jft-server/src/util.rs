//! Small shared helpers: random tokens, hashing, validation, pagination.

use base64::Engine;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use utoipa::{IntoParams, ToSchema};

use crate::error::AppError;

pub fn random_bytes<const N: usize>() -> [u8; N] {
  let mut bytes = [0u8; N];
  rand::fill(&mut bytes[..]);
  bytes
}

pub fn b64url(bytes: &[u8]) -> String {
  base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(bytes)
}

/// A random, URL-safe token with `bytes` bytes of entropy.
pub fn random_token<const N: usize>() -> String {
  b64url(&random_bytes::<N>())
}

pub fn sha256_hex(data: &[u8]) -> String {
  hex::encode(Sha256::digest(data))
}

/// Constant-time string comparison.
pub fn constant_time_eq(a: &str, b: &str) -> bool {
  use subtle::ConstantTimeEq;
  a.len() == b.len() && bool::from(a.as_bytes().ct_eq(b.as_bytes()))
}

pub fn normalize_email(email: &str) -> Result<String, AppError> {
  let email = email.trim().to_lowercase();
  let valid = email.len() <= 320
    && email.split_once('@').is_some_and(|(local, domain)| {
      !local.is_empty()
        && domain.contains('.')
        && !domain.starts_with('.')
        && !domain.ends_with('.')
    })
    && !email.chars().any(char::is_whitespace);
  if valid {
    Ok(email)
  } else {
    Err(AppError::validation("email is not a valid address"))
  }
}

pub fn validate_password(password: &str) -> Result<(), AppError> {
  let length = password.chars().count();
  if length < 12 {
    return Err(AppError::validation(
      "password must be at least 12 characters",
    ));
  }
  if length > 1024 {
    return Err(AppError::validation(
      "password must be at most 1024 characters",
    ));
  }
  Ok(())
}

pub fn validate_name(field: &str, value: &str, max: usize) -> Result<String, AppError> {
  let value = value.trim();
  if value.is_empty() || value.chars().count() > max {
    return Err(AppError::validation(format!(
      "{field} must be 1 to {max} characters"
    )));
  }
  Ok(value.to_string())
}

#[derive(Debug, Deserialize, IntoParams)]
#[into_params(parameter_in = Query)]
pub struct PageParams {
  /// 1-based page number.
  pub page: Option<u32>,
  /// Items per page, 1 to 200 (default 50).
  pub per_page: Option<u32>,
}

impl PageParams {
  pub fn resolve(page: Option<u32>, per_page: Option<u32>) -> (i64, i64, u32, u32) {
    let page = page.unwrap_or(1).max(1);
    let per_page = per_page.unwrap_or(50).clamp(1, 200);
    (
      i64::from(per_page),
      i64::from(page - 1) * i64::from(per_page),
      page,
      per_page,
    )
  }
}

#[derive(Serialize, ToSchema)]
pub struct Page<T: ToSchema> {
  pub items: Vec<T>,
  pub page: u32,
  pub per_page: u32,
  pub total: i64,
}

#[cfg(test)]
mod tests {
  use super::*;

  #[test]
  fn emails_are_normalized_and_checked() {
    assert_eq!(normalize_email(" A@Example.COM ").unwrap(), "a@example.com");
    assert!(normalize_email("no-at-sign").is_err());
    assert!(normalize_email("a@b").is_err());
    assert!(normalize_email("a b@example.com").is_err());
  }

  #[test]
  fn tokens_are_random_and_url_safe() {
    let a = random_token::<32>();
    let b = random_token::<32>();
    assert_ne!(a, b);
    assert_eq!(a.len(), 43);
    assert!(
      a.bytes()
        .all(|c| c.is_ascii_alphanumeric() || c == b'-' || c == b'_')
    );
    assert!(constant_time_eq("abc", "abc"));
    assert!(!constant_time_eq("abc", "abd"));
    assert!(!constant_time_eq("abc", "abcd"));
  }
}
