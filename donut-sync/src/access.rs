//! What one member may reach in the team's namespace: the profile groups the
//! owner limited them to, and their rules (`team_rights`).

use std::collections::{HashMap, HashSet};
use std::sync::LazyLock;

use futures_util::{StreamExt, TryStreamExt};
use regex_lite::Regex;
use serde_json::json;
use tokio::time::Instant;

use super::{GROUP_KEY, PROFILE_KEY, SyncService, group_denied, spans_group_data, store_error};
use crate::auth::UserContext;
use crate::error::ApiError;
use crate::group_cache::Group;
use crate::store::StoreError;
use crate::team_rights::{Place, Right, Rules};

/// Profile groups read at a time for one request.
const GROUP_READS: usize = 32;

/// A tombstone: its team's part of the namespace, the kind and the id.
static TOMBSTONE_KEY: LazyLock<Regex> = LazyLock::new(|| {
  Regex::new(r"^((?:teams/[^/]+/)?)tombstones/([^/]+)/([^/]+?)(?:\.json)?$").unwrap()
});

/// What a request does to an object, or to all objects under a prefix.
#[derive(Clone, Copy)]
pub enum Change<'a> {
  /// Writes it, with this metadata.
  Put(Option<&'a [(String, String)]>),
  /// Changes the profile it belongs to: its restore points.
  Edit,
  Delete,
}

/// Why a member may not do something.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Refused {
  Group,
  Right(Right),
}

impl From<Refused> for ApiError {
  fn from(refused: Refused) -> Self {
    match refused {
      Refused::Group => group_denied(),
      Refused::Right(right) => ApiError::forbidden_body(json!({
        "code": "TEAM_RIGHT_DENIED",
        "message": "The team's rules do not allow this member to do that",
        "right": right.name(),
      })),
    }
  }
}

fn refused(refused: Option<Refused>) -> Result<(), ApiError> {
  refused.map_or(Ok(()), |why| Err(why.into()))
}

fn ask(rules: &Rules, right: Right, place: Place<'_>) -> Option<Refused> {
  (!rules.allows(right, place)).then_some(Refused::Right(right))
}

/// A profile's object: the profile's root, its id and the path below it.
struct ProfileObject<'a> {
  root: &'a str,
  id: &'a str,
  path: &'a str,
  /// It belongs to a restore point.
  kept: bool,
}

impl<'a> ProfileObject<'a> {
  fn of(relative: &'a str) -> Option<Self> {
    let found = PROFILE_KEY.captures(relative)?;
    let root = found.get(1)?;
    Some(Self {
      root: root.as_str(),
      id: found.get(2)?.as_str(),
      path: &relative[root.end()..],
      kept: root.start() > 0,
    })
  }

  fn is_metadata(&self) -> bool {
    !self.kept && self.path == "metadata.json"
  }

  /// A browser file, which only somebody who may run the profile gets.
  fn is_file(&self) -> bool {
    self.path.starts_with("files/") || (self.kept && self.path.contains("/files/"))
  }

  fn place(&self, group: &'a Group) -> Place<'a> {
    Place::Profile {
      id: self.id,
      group: named(group),
    }
  }

  fn read_refusal(&self, rules: &Rules, group: &Group) -> Option<Refused> {
    match (self.is_file(), group) {
      (true, _) => ask(rules, Right::Start, self.place(group)),
      // Nothing is there yet: a device asks before it adds a profile.
      (false, Group::Missing) => None,
      (false, _) => ask(rules, Right::See, self.place(group)),
    }
  }

  fn change_refusal(&self, rules: &Rules, group: &Group, change: Change<'_>) -> Option<Refused> {
    let here = self.place(group);
    match change {
      Change::Put(metadata) if self.is_metadata() => {
        let Some(to) = group_named_in(metadata) else {
          return Some(Refused::Right(Right::Edit));
        };
        let there = Place::Profile {
          id: self.id,
          group: Some(to),
        };
        if *group == Group::Missing {
          return ask(rules, Right::Create, there);
        }
        if let Some(refused) = ask(rules, Right::Edit, here) {
          return Some(refused);
        }
        if named(group) == Some(to) {
          return None;
        }
        // Into another group: like a new profile there, and never a way to
        // a right the member does not have on it now.
        ask(rules, Right::Create, there).or_else(|| {
          rules
            .widens(here, there)
            .then_some(Refused::Right(Right::Edit))
        })
      }
      Change::Put(_) if !self.kept => ask(rules, Right::Start, here),
      Change::Put(_) | Change::Edit => ask(rules, Right::Edit, here),
      Change::Delete if self.kept => ask(rules, Right::Edit, here),
      Change::Delete if self.is_file() && self.path != "files/" => ask(rules, Right::Start, here),
      // What is left of a profile that is gone belongs to nobody.
      Change::Delete if *group == Group::Missing => None,
      Change::Delete => ask(rules, Right::Delete, here),
    }
  }
}

fn named(group: &Group) -> Option<&str> {
  match group {
    Group::Named(group) => Some(group),
    Group::Missing | Group::Unnamed => None,
  }
}

fn group_named_in(metadata: Option<&[(String, String)]>) -> Option<&str> {
  metadata?
    .iter()
    .find(|(name, _)| name == "group-id")
    .map(|(_, group)| group.as_str())
}

fn is_limited(ctx: &UserContext) -> bool {
  ctx.group_ids.is_some() || ctx.rules.is_some()
}

impl SyncService {
  async fn profile_group(&self, ctx: &UserContext, root: &str) -> Result<Group, ApiError> {
    let key = format!("{}{root}metadata.json", ctx.prefix);
    if let Some(group) = self.groups.get(&key) {
      return Ok(group);
    }
    let began = Instant::now();
    let group = match self.store.head_object(&key).await {
      Ok(head) => Group::from_id(head.metadata_value("group-id")),
      Err(StoreError::NotFound) => Group::Missing,
      Err(e) => return Err(store_error(e)),
    };
    self.groups.insert(key, group.clone(), began);
    Ok(group)
  }

  /// `profile_group`, where "no such profile" is never from memory: another
  /// device may have added it since.
  async fn profile_group_now(&self, ctx: &UserContext, root: &str) -> Result<Group, ApiError> {
    match self.profile_group(ctx, root).await? {
      Group::Missing => {
        self
          .groups
          .forget(&format!("{}{root}metadata.json", ctx.prefix));
        self.profile_group(ctx, root).await
      }
      group => Ok(group),
    }
  }

  /// For each of the objects at `keys`, why a limited member may not read it.
  /// A profile's objects follow its group; a group's config object follows
  /// the group itself; everything else is shared team config.
  async fn read_refusals(
    &self,
    ctx: &UserContext,
    keys: &[&str],
  ) -> Result<Vec<Option<Refused>>, ApiError> {
    let roots: HashSet<String> = keys
      .iter()
      .filter_map(|key| Some(ProfileObject::of(self.relative(ctx, key))?.root.to_string()))
      .collect();
    let profiles: HashMap<String, Group> = futures_util::stream::iter(roots)
      .map(|root| async move {
        let group = self.profile_group(ctx, &root).await?;
        Ok::<_, ApiError>((root, group))
      })
      .buffer_unordered(GROUP_READS)
      .try_collect()
      .await?;
    let refusal = |key: &&str| {
      let relative = self.relative(ctx, key);
      if let Some(found) = GROUP_KEY.captures(relative) {
        let group = found.get(1)?.as_str();
        return outside_groups(ctx, Some(group)).or_else(|| {
          let rules = ctx.rules.as_ref()?;
          ask(rules, Right::See, Place::Group(group))
        });
      }
      let object = ProfileObject::of(relative)?;
      let group = profiles.get(object.root)?;
      outside_groups(ctx, named(group)).or_else(|| object.read_refusal(ctx.rules.as_ref()?, group))
    };
    Ok(keys.iter().map(refusal).collect())
  }

  pub(super) async fn assert_reachable<'a>(
    &self,
    ctx: &UserContext,
    keys: impl IntoIterator<Item = Option<&'a str>>,
  ) -> Result<(), ApiError> {
    if !is_limited(ctx) {
      return Ok(());
    }
    let keys: Vec<&str> = keys.into_iter().map(Option::unwrap_or_default).collect();
    let refusals = self.read_refusals(ctx, &keys).await?;
    refused(refusals.into_iter().flatten().next())
  }

  /// `items` without the ones a limited member may not see, order kept.
  pub(crate) async fn reachable_only<T>(
    &self,
    ctx: &UserContext,
    items: Vec<T>,
    key_of: impl Fn(&T) -> String,
  ) -> Result<Vec<T>, ApiError> {
    if !is_limited(ctx) {
      return Ok(items);
    }
    let keys: Vec<String> = items.iter().map(&key_of).collect();
    let keys: Vec<&str> = keys.iter().map(String::as_str).collect();
    let refusals = self.read_refusals(ctx, &keys).await?;
    Ok(
      items
        .into_iter()
        .zip(refusals)
        .filter_map(|(item, refusal)| refusal.is_none().then_some(item))
        .collect(),
    )
  }

  /// A limited member may change a profile only inside its groups and as its
  /// rules say: for the group it is in now, and the group a new metadata
  /// object names. A new profile starts with its metadata, so its first write
  /// names its group.
  pub(super) async fn assert_change(
    &self,
    ctx: &UserContext,
    key: Option<&str>,
    change: Change<'_>,
  ) -> Result<(), ApiError> {
    if !is_limited(ctx) {
      return Ok(());
    }
    let key = key.unwrap_or("");
    let relative = self.relative(ctx, key);
    let Some(object) = ProfileObject::of(relative) else {
      return refused(self.shared_change_refusal(ctx, key, change).await?);
    };
    let settles = object.is_metadata() || matches!(change, Change::Delete);
    let group = if settles && ctx.rules.is_some() {
      self.profile_group_now(ctx, object.root).await?
    } else {
      self.profile_group(ctx, object.root).await?
    };
    refused(outside_groups_after(ctx, &object, &group, change))?;
    if let Some(rules) = &ctx.rules {
      refused(object.change_refusal(rules, &group, change))?;
    }
    if object.is_metadata() {
      // The next read must see the group this write gives the profile.
      self
        .groups
        .forget(&format!("{}{}metadata.json", ctx.prefix, object.root));
    }
    Ok(())
  }

  /// A change outside profiles: a group, a tombstone or a shared item.
  async fn shared_change_refusal(
    &self,
    ctx: &UserContext,
    key: &str,
    change: Change<'_>,
  ) -> Result<Option<Refused>, ApiError> {
    let relative = self.relative(ctx, key);
    let group = GROUP_KEY
      .captures(relative)
      .and_then(|found| Some(found.get(1)?.as_str()));
    if let Some(group) = group
      && let Some(refused) = outside_groups(ctx, Some(group))
    {
      return Ok(Some(refused));
    }
    let Some(rules) = &ctx.rules else {
      return Ok(None);
    };
    if let Some(found) = TOMBSTONE_KEY.captures(relative) {
      return self
        .tombstone_refusal(ctx, rules, [&found[1], &found[2], &found[3]], change)
        .await;
    }
    let right = match change {
      Change::Delete if group.is_none() && spans_group_data(relative) => {
        return Ok(Some(Refused::Right(Right::Delete)));
      }
      Change::Delete => Right::Delete,
      Change::Edit => Right::Edit,
      Change::Put(_) => match self.store.head_object(key).await {
        Ok(_) => Right::Edit,
        Err(StoreError::NotFound) => Right::Create,
        Err(e) => return Err(store_error(e)),
      },
    };
    Ok(ask(rules, right, group.map_or(Place::Team, Place::Group)))
  }

  /// Writing a tombstone deletes the item on every device. Removing one
  /// brings it back.
  async fn tombstone_refusal(
    &self,
    ctx: &UserContext,
    rules: &Rules,
    [team, kind, id]: [&str; 3],
    change: Change<'_>,
  ) -> Result<Option<Refused>, ApiError> {
    let right = match change {
      Change::Delete => Right::Create,
      Change::Put(_) | Change::Edit => Right::Delete,
    };
    Ok(match kind {
      "profiles" => {
        let group = self
          .profile_group(ctx, &format!("{team}profiles/{id}/"))
          .await?;
        let group = named(&group);
        ask(rules, right, Place::Profile { id, group })
      }
      "groups" => ask(rules, right, Place::Group(id)),
      _ => ask(rules, right, Place::Team),
    })
  }

  /// The tombstone a delete leaves. One for the profile the same request
  /// deletes is covered by that delete.
  pub(super) async fn assert_tombstone(
    &self,
    ctx: &UserContext,
    deleted: Option<&str>,
    tombstone: Option<&str>,
  ) -> Result<(), ApiError> {
    let deleted = self.relative(ctx, deleted.unwrap_or(""));
    let marked = self.relative(ctx, tombstone.unwrap_or(""));
    let same_profile = TOMBSTONE_KEY.captures(marked).is_some_and(|found| {
      &found[2] == "profiles" && deleted == format!("{}profiles/{}/", &found[1], &found[3])
    });
    if same_profile {
      return Ok(());
    }
    self.assert_change(ctx, tombstone, Change::Put(None)).await
  }

  /// Whether the member may use `right` on the profile at `root`.
  pub(super) async fn assert_profile_right(
    &self,
    ctx: &UserContext,
    root: &str,
    right: Right,
  ) -> Result<(), ApiError> {
    if !is_limited(ctx) {
      return Ok(());
    }
    let group = self.profile_group(ctx, root).await?;
    refused(self.profile_right_refusal(ctx, root, &group, right))
  }

  fn profile_right_refusal(
    &self,
    ctx: &UserContext,
    root: &str,
    group: &Group,
    right: Right,
  ) -> Option<Refused> {
    outside_groups(ctx, named(group)).or_else(|| {
      let object = ProfileObject::of(root)?;
      ask(ctx.rules.as_ref()?, right, object.place(group))
    })
  }

  /// `assert_profile_right` for a caller that knows only the profile's id: the
  /// backend, before it lets a member open the profile.
  pub async fn may(
    &self,
    ctx: &UserContext,
    team_id: Option<&str>,
    profile_id: &str,
    right: Right,
  ) -> Result<bool, ApiError> {
    if !is_limited(ctx) {
      return Ok(true);
    }
    let own = format!("profiles/{profile_id}/");
    let mut roots = vec![own.clone()];
    roots.extend(team_id.map(|team| format!("teams/{team}/{own}")));
    for root in &roots {
      let group = self.profile_group_now(ctx, root).await?;
      if group != Group::Missing {
        return Ok(
          self
            .profile_right_refusal(ctx, root, &group, right)
            .is_none(),
        );
      }
    }
    Ok(
      self
        .profile_right_refusal(ctx, &own, &Group::Missing, right)
        .is_none(),
    )
  }
}

/// A refusal for a member limited to groups that `group` is not one of.
fn outside_groups(ctx: &UserContext, group: Option<&str>) -> Option<Refused> {
  let groups = ctx.group_ids.as_ref()?;
  let inside = group.is_some_and(|group| groups.iter().any(|own| own == group));
  (!inside).then_some(Refused::Group)
}

/// `outside_groups` for a change of a profile's object, which may be the one
/// that puts the profile in a group.
fn outside_groups_after(
  ctx: &UserContext,
  object: &ProfileObject<'_>,
  group: &Group,
  change: Change<'_>,
) -> Option<Refused> {
  if object.is_metadata() {
    let metadata = match change {
      Change::Put(metadata) => metadata,
      Change::Edit | Change::Delete => None,
    };
    if let Some(refused) = outside_groups(ctx, group_named_in(metadata)) {
      return Some(refused);
    }
    if *group == Group::Missing {
      return None;
    }
  }
  outside_groups(ctx, named(group))
}

#[cfg(test)]
#[path = "access_tests.rs"]
mod tests;
