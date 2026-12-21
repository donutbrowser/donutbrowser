//! Permissions and the built-in roles.
//!
//! `server.manage`, `backups.create` and `backups.restore` act on the whole
//! server (every organization), so only Super Administrators hold them and no
//! organization role may include them.

use serde::Serialize;
use utoipa::ToSchema;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[repr(u8)]
pub enum Permission {
  ProfilesView,
  ProfilesCreate,
  ProfilesEdit,
  ProfilesDelete,
  ProfilesLaunch,
  ProfilesStop,
  ProfilesExport,
  GroupsManage,
  NetworkManage,
  ExtensionsManage,
  TasksManage,
  UsersManage,
  RolesManage,
  ServerManage,
  AuditView,
  BackupsCreate,
  BackupsRestore,
  PoliciesManage,
}

impl Permission {
  pub const ALL: [Permission; 18] = [
    Self::ProfilesView,
    Self::ProfilesCreate,
    Self::ProfilesEdit,
    Self::ProfilesDelete,
    Self::ProfilesLaunch,
    Self::ProfilesStop,
    Self::ProfilesExport,
    Self::GroupsManage,
    Self::NetworkManage,
    Self::ExtensionsManage,
    Self::TasksManage,
    Self::UsersManage,
    Self::RolesManage,
    Self::ServerManage,
    Self::AuditView,
    Self::BackupsCreate,
    Self::BackupsRestore,
    Self::PoliciesManage,
  ];

  pub fn as_str(self) -> &'static str {
    match self {
      Self::ProfilesView => "profiles.view",
      Self::ProfilesCreate => "profiles.create",
      Self::ProfilesEdit => "profiles.edit",
      Self::ProfilesDelete => "profiles.delete",
      Self::ProfilesLaunch => "profiles.launch",
      Self::ProfilesStop => "profiles.stop",
      Self::ProfilesExport => "profiles.export",
      Self::GroupsManage => "groups.manage",
      Self::NetworkManage => "network.manage",
      Self::ExtensionsManage => "extensions.manage",
      Self::TasksManage => "tasks.manage",
      Self::UsersManage => "users.manage",
      Self::RolesManage => "roles.manage",
      Self::ServerManage => "server.manage",
      Self::AuditView => "audit.view",
      Self::BackupsCreate => "backups.create",
      Self::BackupsRestore => "backups.restore",
      Self::PoliciesManage => "policies.manage",
    }
  }

  pub fn parse(value: &str) -> Option<Self> {
    Self::ALL.into_iter().find(|p| p.as_str() == value)
  }

  /// Acts beyond one organization.
  pub fn is_server_scoped(self) -> bool {
    matches!(
      self,
      Self::ServerManage | Self::BackupsCreate | Self::BackupsRestore
    )
  }

  fn bit(self) -> u32 {
    1 << (self as u8)
  }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct PermSet(u32);

impl PermSet {
  pub const EMPTY: PermSet = PermSet(0);

  pub fn all() -> Self {
    Self::of(&Permission::ALL)
  }

  pub fn of(permissions: &[Permission]) -> Self {
    Self(permissions.iter().fold(0, |acc, p| acc | p.bit()))
  }

  pub fn contains(self, permission: Permission) -> bool {
    self.0 & permission.bit() != 0
  }

  pub fn is_subset_of(self, other: PermSet) -> bool {
    self.0 & !other.0 == 0
  }

  pub fn intersect(self, other: PermSet) -> PermSet {
    PermSet(self.0 & other.0)
  }

  pub fn without_server_scoped(self) -> PermSet {
    PermSet(
      self.0
        & !(Permission::ServerManage.bit()
          | Permission::BackupsCreate.bit()
          | Permission::BackupsRestore.bit()),
    )
  }

  pub fn iter(self) -> impl Iterator<Item = Permission> {
    Permission::ALL
      .into_iter()
      .filter(move |p| self.contains(*p))
  }

  pub fn names(self) -> Vec<String> {
    self.iter().map(|p| p.as_str().to_string()).collect()
  }

  /// Parses names, refusing unknown ones.
  pub fn parse_names(names: &[String]) -> Result<PermSet, String> {
    let mut set = PermSet::EMPTY;
    for name in names {
      let permission =
        Permission::parse(name).ok_or_else(|| format!("unknown permission {name}"))?;
      set.0 |= permission.bit();
    }
    Ok(set)
  }

  /// Parses names stored in the database; unknown ones grant nothing.
  pub fn from_stored(names: &[String]) -> PermSet {
    names
      .iter()
      .filter_map(|n| Permission::parse(n))
      .fold(PermSet::EMPTY, |acc, p| PermSet(acc.0 | p.bit()))
  }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BuiltinRole {
  SuperAdmin,
  OrgOwner,
  Admin,
  Manager,
  Operator,
  Auditor,
  ReadOnly,
}

#[derive(Serialize, ToSchema)]
pub struct RoleInfo {
  pub key: &'static str,
  pub name: &'static str,
  pub permissions: Vec<String>,
  pub server_wide: bool,
}

impl BuiltinRole {
  pub const ALL: [BuiltinRole; 7] = [
    Self::SuperAdmin,
    Self::OrgOwner,
    Self::Admin,
    Self::Manager,
    Self::Operator,
    Self::Auditor,
    Self::ReadOnly,
  ];

  pub fn key(self) -> &'static str {
    match self {
      Self::SuperAdmin => "super_admin",
      Self::OrgOwner => "org_owner",
      Self::Admin => "admin",
      Self::Manager => "manager",
      Self::Operator => "operator",
      Self::Auditor => "auditor",
      Self::ReadOnly => "read_only",
    }
  }

  pub fn name(self) -> &'static str {
    match self {
      Self::SuperAdmin => "Super Administrator",
      Self::OrgOwner => "Organization Owner",
      Self::Admin => "Administrator",
      Self::Manager => "Manager",
      Self::Operator => "Operator",
      Self::Auditor => "Auditor",
      Self::ReadOnly => "Read Only",
    }
  }

  pub fn parse(key: &str) -> Option<Self> {
    Self::ALL.into_iter().find(|r| r.key() == key)
  }

  pub fn permissions(self) -> PermSet {
    use Permission::*;
    match self {
      Self::SuperAdmin => PermSet::all(),
      Self::OrgOwner => PermSet::all().without_server_scoped(),
      // Everything an owner has except defining roles, so an administrator can
      // never hand out the owner role (its permissions are not a subset).
      Self::Admin => PermSet::of(&[
        ProfilesView,
        ProfilesCreate,
        ProfilesEdit,
        ProfilesDelete,
        ProfilesLaunch,
        ProfilesStop,
        ProfilesExport,
        GroupsManage,
        NetworkManage,
        ExtensionsManage,
        TasksManage,
        UsersManage,
        AuditView,
        PoliciesManage,
      ]),
      Self::Manager => PermSet::of(&[
        ProfilesView,
        ProfilesCreate,
        ProfilesEdit,
        ProfilesDelete,
        ProfilesLaunch,
        ProfilesStop,
        ProfilesExport,
        GroupsManage,
        NetworkManage,
        ExtensionsManage,
        TasksManage,
      ]),
      Self::Operator => PermSet::of(&[ProfilesView, ProfilesLaunch, ProfilesStop, TasksManage]),
      Self::Auditor => PermSet::of(&[ProfilesView, AuditView]),
      Self::ReadOnly => PermSet::of(&[ProfilesView]),
    }
  }

  pub fn info(self) -> RoleInfo {
    RoleInfo {
      key: self.key(),
      name: self.name(),
      permissions: self.permissions().names(),
      server_wide: self == Self::SuperAdmin,
    }
  }
}

#[cfg(test)]
mod tests {
  use super::*;

  #[test]
  fn names_round_trip_and_unknown_names_are_refused() {
    for p in Permission::ALL {
      assert_eq!(Permission::parse(p.as_str()), Some(p));
    }
    assert!(PermSet::parse_names(&["profiles.view".into(), "nope".into()]).is_err());
    let stored = PermSet::from_stored(&["profiles.view".into(), "legacy.thing".into()]);
    assert_eq!(stored, PermSet::of(&[Permission::ProfilesView]));
  }

  #[test]
  fn role_hierarchy_is_strict() {
    let owner = BuiltinRole::OrgOwner.permissions();
    let admin = BuiltinRole::Admin.permissions();
    assert!(admin.is_subset_of(owner));
    assert!(!owner.is_subset_of(admin));
    assert!(BuiltinRole::Manager.permissions().is_subset_of(admin));
    assert!(
      BuiltinRole::Operator
        .permissions()
        .is_subset_of(BuiltinRole::Manager.permissions())
    );
    assert!(
      BuiltinRole::ReadOnly
        .permissions()
        .is_subset_of(BuiltinRole::Auditor.permissions())
    );
    for role in BuiltinRole::ALL {
      if role != BuiltinRole::SuperAdmin {
        assert!(role.permissions().iter().all(|p| !p.is_server_scoped()));
      }
    }
  }
}
