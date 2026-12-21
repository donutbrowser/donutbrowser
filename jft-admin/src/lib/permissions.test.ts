import { describe, expect, it } from "vitest";
import {
  canAssign,
  canManageUser,
  canRenameOrganization,
  canSetQuota,
  grantablePermissions,
  PERMISSIONS,
  type Viewer,
  visibleSections,
} from "./permissions";

// The built-in roles as GET /api/v1/roles reports them (jft-server/src/rbac.rs).
const ALL = [...PERMISSIONS];
const ownerPerms = ALL.filter(
  (p) => !["server.manage", "backups.create", "backups.restore"].includes(p),
);
const adminPerms = ownerPerms.filter((p) => p !== "roles.manage");
const managerPerms = [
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
];

const superAdmin: Viewer = {
  role: "super_admin",
  permissions: ALL,
  org_id: null,
};
const owner: Viewer = {
  role: "org_owner",
  permissions: ownerPerms,
  org_id: "o",
};
const admin: Viewer = { role: "admin", permissions: adminPerms, org_id: "o" };
const operator: Viewer = {
  role: "operator",
  permissions: [
    "profiles.view",
    "profiles.launch",
    "profiles.stop",
    "tasks.manage",
  ],
  org_id: "o",
};
const auditor: Viewer = {
  role: "auditor",
  permissions: ["profiles.view", "audit.view"],
  org_id: "o",
};
const readOnly: Viewer = {
  role: "read_only",
  permissions: ["profiles.view"],
  org_id: "o",
};

const ids = (v: Viewer) => visibleSections(v).map((s) => s.id);

describe("visibleSections", () => {
  it("shows a Super Administrator every section", () => {
    expect(ids(superAdmin)).toHaveLength(15);
  });

  it("hides server-wide sections from an organization owner", () => {
    const sections = ids(owner);
    expect(sections).toContain("users");
    expect(sections).toContain("audit");
    expect(sections).not.toContain("backups");
    expect(sections).not.toContain("monitoring");
    expect(sections).not.toContain("updates");
  });

  it("gives Read Only the reading sections only", () => {
    expect(ids(readOnly)).toEqual([
      "dashboard",
      "organizations",
      "roles",
      "devices",
      "profiles",
      "network",
      "policies",
      "quotas",
      "tasks",
      "settings",
    ]);
  });

  it("lets an auditor read users and the audit log", () => {
    expect(ids(auditor)).toEqual(expect.arrayContaining(["users", "audit"]));
    expect(ids(operator)).not.toContain("users");
    expect(ids(operator)).toContain("tasks");
  });

  it("hides profile sections without profiles.view", () => {
    const none: Viewer = { role: "custom:empty", permissions: [], org_id: "o" };
    expect(ids(none)).not.toContain("profiles");
    expect(ids(none)).not.toContain("tasks");
  });
});

describe("granting", () => {
  it("never offers server-wide permissions for a role", () => {
    const grantable = grantablePermissions(superAdmin);
    expect(grantable).not.toContain("server.manage");
    expect(grantable).not.toContain("backups.restore");
    expect(grantable).toContain("policies.manage");
  });

  it("offers only what the viewer holds", () => {
    expect(grantablePermissions(operator)).toEqual([
      "profiles.view",
      "profiles.launch",
      "profiles.stop",
      "tasks.manage",
    ]);
  });

  it("refuses to hand out a wider role", () => {
    expect(canAssign(admin, managerPerms)).toBe(true);
    expect(canAssign(admin, ownerPerms)).toBe(false);
    expect(canAssign(owner, ownerPerms)).toBe(true);
  });

  it("manages only users who are not more powerful", () => {
    expect(canManageUser(admin, managerPerms)).toBe(true);
    expect(canManageUser(admin, ownerPerms)).toBe(false);
    expect(canManageUser(superAdmin, ownerPerms)).toBe(true);
    expect(canManageUser(auditor, ["profiles.view"])).toBe(false);
  });
});

describe("organization and quota rules", () => {
  it("lets only owners and Super Administrators rename", () => {
    expect(canRenameOrganization(owner)).toBe(true);
    expect(canRenameOrganization(superAdmin)).toBe(true);
    expect(canRenameOrganization(admin)).toBe(false);
  });

  it("keeps organization limits for the Super Administrator", () => {
    expect(canSetQuota(superAdmin, "org")).toBe(true);
    expect(canSetQuota(owner, "org")).toBe(false);
    expect(canSetQuota(owner, "user")).toBe(true);
    expect(canSetQuota(operator, "device")).toBe(false);
  });
});
