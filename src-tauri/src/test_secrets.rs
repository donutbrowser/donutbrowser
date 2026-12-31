//! Passwords for tests. Each run makes its own, so the repository holds none
//! and a secret scan finds none.

use std::sync::LazyLock;

fn made_up() -> String {
  uuid::Uuid::new_v4().to_string()
}

pub fn password() -> String {
  static PASSWORD: LazyLock<String> = LazyLock::new(made_up);
  PASSWORD.clone()
}

/// What a person changes the password to.
pub fn new_password() -> String {
  static NEW_PASSWORD: LazyLock<String> = LazyLock::new(made_up);
  NEW_PASSWORD.clone()
}

/// One that opens nothing.
pub fn wrong_password() -> String {
  static WRONG_PASSWORD: LazyLock<String> = LazyLock::new(made_up);
  WRONG_PASSWORD.clone()
}
