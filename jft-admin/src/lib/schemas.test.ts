import { describe, expect, it } from "vitest";
import {
  assetSchema,
  changePasswordSchema,
  createOrgSchema,
  createUserSchema,
  issueMap,
  loginSchema,
  policiesSchema,
  quotaSchema,
  releaseSchema,
  restoreSchema,
  roleFields,
  splitList,
  toCreateOrganization,
  toCreateUser,
  tokenResponseSchema,
  toPoliciesInput,
  toPublishRelease,
  toSetQuota,
  totpSchema,
} from "./schemas";

const SHA = "a".repeat(64);

function errors(result: { success: boolean; error?: unknown }) {
  expect(result.success).toBe(false);
  return issueMap(result.error as Parameters<typeof issueMap>[0]);
}

describe("sign-in", () => {
  it("checks the e-mail and requires a password", () => {
    expect(
      loginSchema.safeParse({ email: " a@b.org ", password: "x" }).data,
    ).toEqual({
      email: "a@b.org",
      password: "x",
    });
    expect(
      errors(loginSchema.safeParse({ email: "nope", password: "" })),
    ).toEqual({
      email: "email",
      password: "required",
    });
  });

  it("accepts six-digit TOTP codes only", () => {
    expect(totpSchema.safeParse({ code: " 123456 " }).success).toBe(true);
    expect(totpSchema.safeParse({ code: "12345" }).success).toBe(false);
    expect(totpSchema.safeParse({ code: "12a456" }).success).toBe(false);
  });

  it("asks for a 12-character password typed twice", () => {
    expect(
      errors(
        changePasswordSchema.safeParse({
          current: "x",
          next: "short",
          repeat: "short",
        }),
      ),
    ).toEqual({ next: "password" });
    expect(
      errors(
        changePasswordSchema.safeParse({
          current: "x",
          next: "long enough password",
          repeat: "another long password",
        }),
      ),
    ).toEqual({ repeat: "mismatch" });
  });

  it("reads a token response", () => {
    const ok = {
      access_token: "a",
      token_type: "Bearer",
      expires_in: 900,
      refresh_token: "r",
      session_id: "s",
      session_expires_at: "2027-01-01T00:00:00Z",
    };
    expect(tokenResponseSchema.safeParse(ok).success).toBe(true);
    expect(
      tokenResponseSchema.safeParse({ ...ok, expires_in: 0 }).success,
    ).toBe(false);
  });
});

describe("organizations", () => {
  it("normalizes the slug and builds the request", () => {
    const parsed = createOrgSchema.parse({
      name: " Acme ",
      slug: "Acme-1",
      ownerEmail: "owner@acme.test",
      ownerName: "",
      ownerPassword: "twelve chars!",
    });
    expect(toCreateOrganization(parsed)).toEqual({
      name: "Acme",
      slug: "acme-1",
      owner: {
        email: "owner@acme.test",
        display_name: null,
        password: "twelve chars!",
      },
    });
  });

  it("refuses bad slugs, short passwords and a password without an owner", () => {
    expect(
      errors(
        createOrgSchema.safeParse({
          name: "A",
          slug: "-bad",
          ownerEmail: "",
          ownerName: "",
          ownerPassword: "short",
        }),
      ),
    ).toMatchObject({ slug: "slug", ownerPassword: "password" });
    expect(
      errors(
        createOrgSchema.safeParse({
          name: "A",
          slug: "a",
          ownerEmail: "",
          ownerName: "",
          ownerPassword: "long enough password",
        }),
      ),
    ).toEqual({ ownerEmail: "ownerEmailRequired" });
  });

  it("creates an organization without an owner", () => {
    const parsed = createOrgSchema.parse({
      name: "A",
      slug: "a",
      ownerEmail: "",
      ownerName: "",
      ownerPassword: "",
    });
    expect(toCreateOrganization(parsed).owner).toBeNull();
  });
});

describe("users", () => {
  it("splits built-in and custom roles", () => {
    expect(roleFields("builtin:manager")).toEqual({
      role: "manager",
      custom_role_id: null,
    });
    const id = "6f1c2a4e-0000-4000-8000-000000000001";
    expect(roleFields(`custom:${id}`)).toEqual({
      role: null,
      custom_role_id: id,
    });
  });

  it("builds a user without a password for OIDC", () => {
    const parsed = createUserSchema.parse({
      email: "u@acme.test",
      displayName: "",
      password: "",
      role: "builtin:operator",
    });
    expect(toCreateUser(parsed)).toEqual({
      email: "u@acme.test",
      display_name: null,
      password: null,
      role: "operator",
      custom_role_id: null,
    });
    expect(
      errors(
        createUserSchema.safeParse({
          email: "u@acme.test",
          displayName: "",
          password: "",
          role: "",
        }),
      ),
    ).toEqual({ role: "required" });
  });
});

describe("quotas", () => {
  it("allows a kind only at its levels", () => {
    expect(
      errors(
        quotaSchema.safeParse({
          scope: "group",
          scopeId: "g",
          kind: "users",
          limit: "5",
        }),
      ),
    ).toEqual({ kind: "quotaScope" });
    expect(
      errors(
        quotaSchema.safeParse({
          scope: "user",
          scopeId: "",
          kind: "profiles",
          limit: "5",
        }),
      ),
    ).toEqual({ scopeId: "required" });
  });

  it("takes whole numbers only", () => {
    expect(
      errors(
        quotaSchema.safeParse({
          scope: "org",
          scopeId: "",
          kind: "profiles",
          limit: "-1",
        }),
      ),
    ).toEqual({ limit: "wholeNumber" });
    expect(
      errors(
        quotaSchema.safeParse({
          scope: "org",
          scopeId: "",
          kind: "profiles",
          limit: "1.5",
        }),
      ),
    ).toEqual({ limit: "wholeNumber" });
    const parsed = quotaSchema.parse({
      scope: "org",
      scopeId: "ignored",
      kind: "profiles",
      limit: " 50 ",
    });
    expect(toSetQuota(parsed)).toEqual({
      scope: "org",
      scope_id: null,
      kind: "profiles",
      limit: 50,
    });
  });
});

describe("policies", () => {
  const base = {
    allowProfileExport: false,
    allowApiKeys: true,
    allowSync: true,
    restrictBrowsers: true,
    browsers: "wayfern, chromium\nwayfern",
    maxSessionHours: "12",
  };

  it("builds the browser list and session limit", () => {
    expect(splitList(" a, b ,,a\n c ")).toEqual(["a", "b", "c"]);
    expect(toPoliciesInput(policiesSchema.parse(base))).toEqual({
      allow_profile_export: false,
      allow_api_keys: true,
      allow_sync: true,
      allowed_browsers: ["wayfern", "chromium"],
      max_session_hours: 12,
    });
    expect(
      toPoliciesInput(
        policiesSchema.parse({
          ...base,
          restrictBrowsers: false,
          maxSessionHours: "",
        }),
      ),
    ).toMatchObject({ allowed_browsers: null, max_session_hours: null });
  });

  it("refuses an empty browser list and out-of-range hours", () => {
    expect(
      errors(
        policiesSchema.safeParse({
          ...base,
          browsers: " , ",
          maxSessionHours: "9000",
        }),
      ),
    ).toEqual({ browsers: "browsers", maxSessionHours: "sessionHours" });
  });
});

describe("releases", () => {
  const asset = {
    name: "JFT.Browser_0.39.0_aarch64.dmg",
    url: "https://downloads.example.org/v0.39.0/JFT.dmg",
    size: "123",
    sha256: SHA,
    target: "darwin",
    arch: "aarch64",
    signature: "sig",
  };
  const release = {
    channel: "stable",
    version: "0.39.0",
    tagName: "",
    name: "",
    notes: "",
    publishedAt: "",
    assets: [asset],
  };

  it("builds a publish request", () => {
    const body = toPublishRelease(releaseSchema.parse(release));
    expect(body).toMatchObject({
      channel: "stable",
      version: "0.39.0",
      tag_name: null,
    });
    expect(body.assets[0]).toMatchObject({
      size: 123,
      target: "darwin",
      signature: "sig",
    });
  });

  it("enforces channel rules", () => {
    expect(
      errors(releaseSchema.safeParse({ ...release, version: "0.40.0-beta.1" })),
    ).toEqual({
      version: "stablePrerelease",
    });
    expect(
      errors(releaseSchema.safeParse({ ...release, channel: "beta" })),
    ).toEqual({
      version: "betaPrerelease",
    });
    expect(
      errors(releaseSchema.safeParse({ ...release, channel: "nightly" })),
    ).toEqual({
      tagName: "nightlyTag",
    });
    expect(
      releaseSchema.safeParse({
        ...release,
        channel: "nightly",
        tagName: "nightly-20261221-abc1234",
      }).success,
    ).toBe(true);
    expect(
      errors(releaseSchema.safeParse({ ...release, tagName: "v0.38.0" })),
    ).toEqual({
      tagName: "tagName",
    });
    expect(errors(releaseSchema.safeParse({ ...release, assets: [] }))).toEqual(
      { assets: "assets" },
    );
    expect(
      errors(releaseSchema.safeParse({ ...release, assets: [asset, asset] })),
    ).toEqual({
      assets: "duplicateAsset",
    });
  });

  it("checks each asset", () => {
    expect(
      errors(
        assetSchema.safeParse({
          ...asset,
          name: "a/b",
          url: "ftp://x",
          sha256: "zz",
          target: "linux",
          arch: "",
        }),
      ),
    ).toEqual({
      name: "assetName",
      url: "url",
      sha256: "sha256",
      arch: "targetArch",
    });
    expect(
      assetSchema.safeParse({ ...asset, sha256: `sha256:${"B".repeat(64)}` })
        .success,
    ).toBe(true);
  });
});

describe("backups", () => {
  it("restores only when the id is typed again", () => {
    const schema = restoreSchema("abc");
    expect(schema.safeParse({ confirm: " abc " }).success).toBe(true);
    expect(errors(schema.safeParse({ confirm: "xyz" }))).toEqual({
      confirm: "confirmId",
    });
  });
});
