//! The limit on open files. Every device keeps a connection for its
//! subscription and each request opens some to storage, which passes the
//! usual limit of 1024 with a few hundred devices.

/// Raises the soft limit to the hard one, which needs no privilege. Some
/// systems report a hard limit they do not accept, so a refusal is logged and
/// the server starts with the limit it has.
#[cfg(unix)]
pub fn raise_limit() {
  use rustix::process::{Resource, getrlimit, setrlimit};
  let mut limit = getrlimit(Resource::Nofile);
  if limit.current == limit.maximum {
    return;
  }
  limit.current = limit.maximum;
  if let Err(e) = setrlimit(Resource::Nofile, limit) {
    crate::log::warn("Limits", &format!("Open file limit not raised err=\"{e}\""));
  }
}

#[cfg(not(unix))]
pub fn raise_limit() {}

#[cfg(all(test, unix))]
mod tests {
  #[test]
  fn the_soft_limit_reaches_the_hard_one() {
    use rustix::process::{Resource, getrlimit};
    super::raise_limit();
    let limit = getrlimit(Resource::Nofile);
    // macOS reports no hard limit and refuses to have none.
    if !cfg!(target_os = "macos") {
      assert_eq!(limit.current, limit.maximum);
    }
  }
}
