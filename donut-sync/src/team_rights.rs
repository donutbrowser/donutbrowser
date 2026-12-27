//! The rules an owner or admin sets for one team member.
//!
//! A rule names a scope (the whole team, one group or one profile) and the
//! rights it allows and denies there. For each right the narrowest scope that
//! speaks about it decides. When two rules of that scope disagree, the answer
//! is no. A right no rule speaks about stays what the member's role gives, and
//! a rule never gives more than the role.
//!
//! The desktop app compiles this same file, so both sides decide alike.

use serde::{Deserialize, Serialize};
use serde_json::Value;

/// The group id of profiles in no group.
pub const NO_GROUP: &str = "__ungrouped__";

#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum Right {
  See,
  /// Run it, which also reads and writes its browser files.
  Start,
  Edit,
  Create,
  Delete,
  /// Import and export of cookies and storage state.
  Cookies,
  /// Export, or copy or move out of the team.
  TakeOut,
}

impl Right {
  pub const ALL: [Self; 7] = [
    Self::See,
    Self::Start,
    Self::Edit,
    Self::Create,
    Self::Delete,
    Self::Cookies,
    Self::TakeOut,
  ];

  pub fn name(self) -> &'static str {
    match self {
      Self::See => "see",
      Self::Start => "start",
      Self::Edit => "edit",
      Self::Create => "create",
      Self::Delete => "delete",
      Self::Cookies => "cookies",
      Self::TakeOut => "takeOut",
    }
  }

  pub fn named(name: &str) -> Option<Self> {
    Self::ALL.into_iter().find(|right| right.name() == name)
  }

  /// The right this one is worth nothing without.
  fn needs(self) -> Option<Self> {
    match self {
      Self::See => None,
      Self::Start | Self::Edit | Self::Create | Self::Delete => Some(Self::See),
      Self::Cookies | Self::TakeOut => Some(Self::Start),
    }
  }
}

/// What a right is asked for.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Place<'a> {
  /// The team's shared items: proxies, VPNs, extensions and the like.
  Team,
  Group(&'a str),
  Profile {
    id: &'a str,
    /// `None` when it is not known: a rule that denies any group then counts.
    group: Option<&'a str>,
  },
}

#[derive(Clone, Debug, PartialEq)]
enum Scope {
  Team,
  Group(String),
  Profile(String),
}

#[derive(Clone, Debug, PartialEq)]
struct Rule {
  scope: Scope,
  allow: Vec<Right>,
  deny: Vec<Right>,
}

impl Rule {
  fn parse(value: &Value) -> Option<Self> {
    let id = || Some(value.get("id")?.as_str()?.to_string());
    let scope = match value.get("scope")?.as_str()? {
      "team" => Scope::Team,
      "group" => Scope::Group(id()?),
      "profile" => Scope::Profile(id()?),
      _ => return None,
    };
    // A right this build does not know is one it cannot use either.
    let rights = |name| match value.get(name) {
      None => Some(Vec::new()),
      Some(list) => Some(
        list
          .as_array()?
          .iter()
          .filter_map(|right| Right::named(right.as_str()?))
          .collect(),
      ),
    };
    Some(Self {
      scope,
      allow: rights("allow")?,
      deny: rights("deny")?,
    })
  }
}

/// One member's rules.
#[derive(Clone, Debug, PartialEq)]
pub struct Rules(Vec<Rule>);

impl Rules {
  /// `None` when there are no rules. A value that cannot be read denies
  /// everything: a broken answer must not widen what a member may do.
  pub fn parse(value: Option<&Value>) -> Option<Self> {
    let value = value.filter(|value| !value.is_null())?;
    let rules = value
      .as_array()
      .and_then(|rules| rules.iter().map(Rule::parse).collect::<Option<Vec<_>>>());
    match rules {
      Some(rules) if rules.is_empty() => None,
      Some(rules) => Some(Self(rules)),
      None => Some(Self(vec![Rule {
        scope: Scope::Team,
        allow: Vec::new(),
        deny: Right::ALL.to_vec(),
      }])),
    }
  }

  pub fn allows(&self, right: Right, place: Place<'_>) -> bool {
    right
      .needs()
      .is_none_or(|needed| self.allows(needed, place))
      && self.says(right, place).unwrap_or(true)
  }

  /// Whether `after` gives a right that `before` does not.
  pub fn widens(&self, before: Place<'_>, after: Place<'_>) -> bool {
    Right::ALL
      .into_iter()
      .any(|right| self.allows(right, after) && !self.allows(right, before))
  }

  /// What the narrowest scope that speaks about `right` says.
  fn says(&self, right: Right, place: Place<'_>) -> Option<bool> {
    let by_profile = || match place {
      Place::Profile { id, .. } => {
        self.verdict(right, |s| matches!(s, Scope::Profile(p) if p == id))
      }
      _ => None,
    };
    let by_group = || match place {
      Place::Group(id)
      | Place::Profile {
        group: Some(id), ..
      } => self.verdict(right, |s| matches!(s, Scope::Group(g) if g == id)),
      Place::Profile { group: None, .. } => self
        .verdict(right, |s| matches!(s, Scope::Group(_)))
        .filter(|allowed| !allowed),
      Place::Team => None,
    };
    by_profile()
      .or_else(by_group)
      .or_else(|| self.verdict(right, |s| *s == Scope::Team))
  }

  /// What the rules of one scope say together.
  fn verdict(&self, right: Right, in_scope: impl Fn(&Scope) -> bool) -> Option<bool> {
    let mut said = None;
    for rule in self.0.iter().filter(|rule| in_scope(&rule.scope)) {
      if rule.deny.contains(&right) {
        return Some(false);
      }
      if rule.allow.contains(&right) {
        said = Some(true);
      }
    }
    said
  }
}

#[cfg(test)]
mod tests {
  use super::*;
  use serde_json::json;

  fn rules(value: Value) -> Rules {
    Rules::parse(Some(&value)).expect("rules")
  }

  fn profile<'a>(id: &'a str, group: &'a str) -> Place<'a> {
    Place::Profile {
      id,
      group: Some(group),
    }
  }

  #[test]
  fn the_narrowest_rule_wins() {
    let rules = rules(json!([
      { "scope": "team", "deny": ["edit", "delete"] },
      { "scope": "group", "id": "g1", "allow": ["edit"] },
      { "scope": "profile", "id": "p1", "deny": ["edit"], "allow": ["delete"] },
    ]));
    assert!(!rules.allows(Right::Edit, Place::Team));
    assert!(rules.allows(Right::Edit, Place::Group("g1")));
    assert!(rules.allows(Right::Edit, profile("p2", "g1")));
    assert!(!rules.allows(Right::Edit, profile("p1", "g1")));
    assert!(!rules.allows(Right::Edit, profile("p2", "g2")));
    assert!(rules.allows(Right::Delete, profile("p1", "g1")));
    assert!(!rules.allows(Right::Delete, profile("p2", "g1")));
  }

  #[test]
  fn a_right_no_rule_speaks_about_stays() {
    let rules = rules(json!([{ "scope": "team", "deny": ["takeOut"] }]));
    for right in Right::ALL {
      assert_eq!(
        rules.allows(right, profile("p", NO_GROUP)),
        right != Right::TakeOut,
        "{right:?}"
      );
    }
  }

  #[test]
  fn two_rules_of_one_scope_that_disagree_refuse() {
    for scope in [
      json!({ "scope": "team" }),
      json!({ "scope": "group", "id": "g" }),
      json!({ "scope": "profile", "id": "p" }),
    ] {
      let (mut yes, mut no) = (scope.clone(), scope.clone());
      yes["allow"] = json!(["start"]);
      no["deny"] = json!(["start"]);
      for pair in [json!([yes, no]), json!([no, yes])] {
        assert!(
          !rules(pair).allows(Right::Start, profile("p", "g")),
          "{scope}"
        );
      }
    }
  }

  #[test]
  fn nothing_is_left_of_a_profile_the_member_may_not_see_or_start() {
    let hidden = rules(json!([
      { "scope": "team", "deny": ["see"] },
      { "scope": "profile", "id": "mine", "allow": ["see"] },
    ]));
    for right in Right::ALL {
      assert!(!hidden.allows(right, profile("other", "g")), "{right:?}");
      assert!(hidden.allows(right, profile("mine", "g")), "{right:?}");
    }
    let idle = rules(json!([{ "scope": "team", "deny": ["start"], "allow": ["cookies"] }]));
    assert!(!idle.allows(Right::Cookies, profile("p", "g")));
    assert!(!idle.allows(Right::TakeOut, profile("p", "g")));
    assert!(idle.allows(Right::Edit, profile("p", "g")));
  }

  #[test]
  fn an_unknown_group_counts_as_the_strictest_one() {
    let rules = rules(json!([
      { "scope": "group", "id": "g1", "deny": ["start"] },
      { "scope": "group", "id": "g2", "allow": ["edit"] },
      { "scope": "team", "deny": ["edit"] },
      { "scope": "profile", "id": "p1", "allow": ["start"] },
    ]));
    let unknown = |id| Place::Profile { id, group: None };
    assert!(!rules.allows(Right::Start, unknown("p2")));
    assert!(rules.allows(Right::Start, unknown("p1")));
    assert!(!rules.allows(Right::Edit, unknown("p2")));
  }

  #[test]
  fn a_move_that_gives_a_right_is_seen() {
    let rules = rules(json!([{ "scope": "group", "id": "g1", "deny": ["delete"] }]));
    assert!(rules.widens(profile("p", "g1"), profile("p", "g2")));
    assert!(!rules.widens(profile("p", "g2"), profile("p", "g1")));
  }

  #[test]
  fn no_rules_are_none_and_broken_ones_deny() {
    assert_eq!(Rules::parse(None), None);
    assert_eq!(Rules::parse(Some(&Value::Null)), None);
    assert_eq!(Rules::parse(Some(&json!([]))), None);
    for broken in [
      json!("x"),
      json!([1]),
      json!([{ "scope": "galaxy" }]),
      json!([{ "scope": "group", "deny": ["see"] }]),
      json!([{ "scope": "team", "deny": "see" }]),
    ] {
      assert!(
        !rules(broken.clone()).allows(Right::See, Place::Team),
        "{broken}"
      );
    }
    let newer = rules(json!([{ "scope": "team", "deny": ["teleport", "edit"] }]));
    assert!(newer.allows(Right::See, Place::Team));
    assert!(!newer.allows(Right::Edit, Place::Team));
  }

  #[test]
  fn names_are_the_wire_names() {
    for right in Right::ALL {
      assert_eq!(serde_json::to_value(right).unwrap(), json!(right.name()));
      assert_eq!(Right::named(right.name()), Some(right));
    }
  }
}
