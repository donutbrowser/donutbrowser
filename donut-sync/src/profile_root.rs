//! Where a profile lies in the bucket: its files, its restore points and the
//! mark that a deletion leaves.

use std::sync::LazyLock;

use regex_lite::Regex;

static KEY: LazyLock<Regex> = LazyLock::new(|| {
  Regex::new(r"^((?:users/[^/]+/)?)(?:snapshots/)?((?:teams/[^/]+/)?)profiles/([^/]+)/").unwrap()
});
static MARK: LazyLock<Regex> = LazyLock::new(|| {
  Regex::new(r"^((?:users/[^/]+/)?)((?:teams/[^/]+/)?)tombstones/profiles/([^/]+)\.json$").unwrap()
});

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct ProfileRoot {
  /// `users/<id>/`, or nothing on a server with one namespace.
  pub space: String,
  /// `teams/<id>/`, or nothing.
  pub team: String,
  pub id: String,
}

impl ProfileRoot {
  fn parse(pattern: &Regex, key: &str) -> Option<Self> {
    let found = pattern.captures(key)?;
    Some(Self {
      space: found[1].to_string(),
      team: found[2].to_string(),
      id: found[3].to_string(),
    })
  }

  /// The profile of one of its objects, or of an object of its restore points.
  pub fn of_key(key: &str) -> Option<Self> {
    Self::parse(&KEY, key)
  }

  pub fn of_mark(key: &str) -> Option<Self> {
    Self::parse(&MARK, key)
  }

  pub fn live(&self) -> String {
    format!("{}{}profiles/{}/", self.space, self.team, self.id)
  }

  pub fn restore_points(&self) -> String {
    format!("{}snapshots/{}profiles/{}/", self.space, self.team, self.id)
  }

  /// What the app writes when a person deletes the profile.
  pub fn mark(&self) -> String {
    format!("{}.json", self.plan_mark())
  }

  /// What the cleanup after the end of a plan writes. The app stores such a
  /// profile again when the plan is back.
  pub fn plan_mark(&self) -> String {
    format!("{}{}tombstones/profiles/{}", self.space, self.team, self.id)
  }
}

#[cfg(test)]
mod tests {
  use super::*;

  #[test]
  fn a_key_names_its_profile_and_the_mark_of_it() {
    for (key, live, mark) in [
      (
        "users/u/profiles/p/files/a/b",
        "users/u/profiles/p/",
        "users/u/tombstones/profiles/p.json",
      ),
      (
        "users/u/snapshots/profiles/p/s/files/a",
        "users/u/profiles/p/",
        "users/u/tombstones/profiles/p.json",
      ),
      (
        "profiles/p/manifest.json",
        "profiles/p/",
        "tombstones/profiles/p.json",
      ),
      (
        "snapshots/teams/t/profiles/p/s/x",
        "teams/t/profiles/p/",
        "teams/t/tombstones/profiles/p.json",
      ),
    ] {
      let root = ProfileRoot::of_key(key).unwrap();
      assert_eq!((root.live().as_str(), root.mark().as_str()), (live, mark));
      assert_eq!(ProfileRoot::of_mark(mark), Some(root));
    }
    for key in [
      "users/u/proxies/x.json",
      "profiles/p",
      "x/profiles/p/a",
      "users/u/tombstones/profiles/p.json",
    ] {
      assert_eq!(ProfileRoot::of_key(key), None, "{key}");
    }
    for key in ["tombstones/profiles/p", "tombstones/groups/p.json"] {
      assert_eq!(ProfileRoot::of_mark(key), None, "{key}");
    }
  }
}
