/**
 * What the signed-in user may see and do, mirroring the server's rules
 * (jft-server/src/rbac.rs and the handlers). The UI uses this only to hide
 * what would be refused; the server decides every request on its own.
 */

export const PERMISSIONS = [
  "profiles.view",
  "profiles.create",
  "profiles.edit",
  "profiles.delete",
  "profiles.launch",
  "profiles.stop",
  "profiles.export",
  "groups.manage",
  "network.manage",
  "extensions.manage",
  "tasks.manage",
  "users.manage",
  "roles.manage",
  "server.manage",
  "audit.view",
  "backups.create",
  "backups.restore",
  "policies.manage",
] as const;

export type Permission = (typeof PERMISSIONS)[number];

/** Permissions that act on the whole server; never part of an organization role. */
export const SERVER_SCOPED: readonly Permission[] = [
  "server.manage",
  "backups.create",
  "backups.restore",
];

export const BUILTIN_ROLES = [
  "super_admin",
  "org_owner",
  "admin",
  "manager",
  "operator",
  "auditor",
  "read_only",
] as const;

export type BuiltinRole = (typeof BUILTIN_ROLES)[number];

/** The fields of `GET /api/v1/auth/me` this module reads. */
export interface Viewer {
  role: string;
  permissions: readonly string[];
  org_id?: string | null;
}

export function isSuperAdmin(viewer: Viewer): boolean {
  return viewer.role === "super_admin";
}

export function can(viewer: Viewer, permission: Permission): boolean {
  return viewer.permissions.includes(permission);
}

export function canAny(viewer: Viewer, permissions: readonly Permission[]) {
  return permissions.some((p) => can(viewer, p));
}

/** Every permission in `wanted` is one the viewer holds. */
export function holdsAll(viewer: Viewer, wanted: readonly string[]): boolean {
  return wanted.every((p) => viewer.permissions.includes(p));
}

export type SectionId =
  | "dashboard"
  | "organizations"
  | "users"
  | "roles"
  | "devices"
  | "profiles"
  | "network"
  | "policies"
  | "quotas"
  | "tasks"
  | "backups"
  | "audit"
  | "monitoring"
  | "updates"
  | "settings";

export interface Section {
  id: SectionId;
  path: string;
  /** Works inside one organization; a Super Administrator picks it first. */
  orgScoped: boolean;
  visible: (viewer: Viewer) => boolean;
}

const always = () => true;

export const SECTIONS: readonly Section[] = [
  { id: "dashboard", path: "/", orgScoped: false, visible: always },
  {
    id: "organizations",
    path: "/organizations",
    orgScoped: false,
    visible: always,
  },
  {
    id: "users",
    path: "/users",
    orgScoped: true,
    visible: (v) => canAny(v, ["users.manage", "audit.view"]),
  },
  { id: "roles", path: "/roles", orgScoped: true, visible: always },
  { id: "devices", path: "/devices", orgScoped: true, visible: always },
  {
    id: "profiles",
    path: "/profiles",
    orgScoped: true,
    visible: (v) => can(v, "profiles.view"),
  },
  {
    id: "network",
    path: "/network",
    orgScoped: true,
    visible: (v) => can(v, "profiles.view"),
  },
  { id: "policies", path: "/policies", orgScoped: true, visible: always },
  { id: "quotas", path: "/quotas", orgScoped: true, visible: always },
  {
    id: "tasks",
    path: "/tasks",
    orgScoped: true,
    visible: (v) => canAny(v, ["tasks.manage", "profiles.view"]),
  },
  {
    id: "backups",
    path: "/backups",
    orgScoped: false,
    visible: (v) => isSuperAdmin(v) && can(v, "backups.create"),
  },
  {
    id: "audit",
    path: "/audit",
    orgScoped: false,
    visible: (v) => can(v, "audit.view"),
  },
  {
    id: "monitoring",
    path: "/monitoring",
    orgScoped: false,
    visible: (v) => isSuperAdmin(v) && can(v, "server.manage"),
  },
  {
    id: "updates",
    path: "/updates",
    orgScoped: false,
    visible: (v) => can(v, "server.manage"),
  },
  { id: "settings", path: "/settings", orgScoped: false, visible: always },
];

export function visibleSections(viewer: Viewer): Section[] {
  return SECTIONS.filter((s) => s.visible(viewer));
}

export function sectionFor(id: SectionId): Section {
  const section = SECTIONS.find((s) => s.id === id);
  if (!section) throw new Error(`unknown section ${id}`);
  return section;
}

/** Permissions the viewer may put into a custom role or an API key. */
export function grantablePermissions(
  viewer: Viewer,
  all: readonly string[] = PERMISSIONS,
): string[] {
  return all.filter(
    (p) =>
      viewer.permissions.includes(p) &&
      !SERVER_SCOPED.includes(p as Permission),
  );
}

/** A role (its permissions) the viewer may hand out: never wider than their own. */
export function canAssign(viewer: Viewer, rolePermissions: readonly string[]) {
  return holdsAll(viewer, rolePermissions);
}

/** The viewer may manage a user holding `targetPermissions` (not more powerful). */
export function canManageUser(
  viewer: Viewer,
  targetPermissions: readonly string[],
): boolean {
  if (!can(viewer, "users.manage")) return false;
  return isSuperAdmin(viewer) || holdsAll(viewer, targetPermissions);
}

export const canCreateOrganization = isSuperAdmin;
export const canDeleteOrganization = isSuperAdmin;

export function canRenameOrganization(viewer: Viewer): boolean {
  return isSuperAdmin(viewer) || viewer.role === "org_owner";
}

export type QuotaScope = "org" | "user" | "group" | "device";

/** Organization limits belong to the Super Administrator; sub-quotas to users.manage. */
export function canSetQuota(viewer: Viewer, scope: QuotaScope): boolean {
  return scope === "org" ? isSuperAdmin(viewer) : can(viewer, "users.manage");
}
