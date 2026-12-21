/**
 * Form and response schemas. Form schemas mirror the server's validation
 * (jft-server) so most mistakes are caught before a request; the server still
 * checks everything. Issue messages are keys under `validation.` in the
 * translations.
 */
import { z } from "zod";
import type { components } from "@/api/schema";
import type { QuotaScope } from "./permissions";

type Schemas = components["schemas"];

export const QUOTA_KINDS = [
  "profiles",
  "users",
  "devices",
  "concurrent_profiles",
  "network_connections",
  "storage_bytes",
  "api_requests_per_hour",
  "parallel_tasks",
] as const;
export type QuotaKind = (typeof QUOTA_KINDS)[number];

/** The levels at which each quota can be set (jft-server/src/quota.rs). */
export const QUOTA_KIND_SCOPES: Record<QuotaKind, readonly QuotaScope[]> = {
  profiles: ["org", "user", "group"],
  storage_bytes: ["org", "user", "group"],
  users: ["org"],
  devices: ["org", "user"],
  network_connections: ["org", "user"],
  api_requests_per_hour: ["org", "user"],
  concurrent_profiles: ["org", "user", "group", "device"],
  parallel_tasks: ["org", "user", "device"],
};

export const NETWORK_KINDS = [
  "http",
  "https",
  "socks4",
  "socks5",
  "wireguard",
  "openvpn",
] as const;
export const CHANNELS = ["stable", "beta", "nightly"] as const;
export const TARGETS = ["darwin", "linux", "windows"] as const;
export const ARCHES = ["x86_64", "aarch64", "i686", "armv7"] as const;

const required = (max: number) =>
  z.string().trim().min(1, "required").max(max, "tooLong");
const email = z.string().trim().pipe(z.email("email"));
const password = z.string().min(12, "password").max(1024, "password");
/** Empty: no password (the account signs in through OIDC only). */
const optionalPassword = z
  .string()
  .refine((v) => v === "" || (v.length >= 12 && v.length <= 1024), "password");
const wholeNumber = z
  .string()
  .trim()
  .regex(/^\d+$/, "wholeNumber")
  .transform(Number)
  .refine((n) => Number.isSafeInteger(n), "wholeNumber");

// --- sign-in ------------------------------------------------------------------

export const loginSchema = z.object({
  email,
  password: z.string().min(1, "required"),
});

export const totpSchema = z.object({
  code: z
    .string()
    .trim()
    .regex(/^\d{6}$/, "totp"),
});

export const changePasswordSchema = z
  .object({
    current: z.string().min(1, "required"),
    next: password,
    repeat: z.string(),
  })
  .refine((v) => v.next === v.repeat, {
    path: ["repeat"],
    message: "mismatch",
  });

export const tokenResponseSchema = z.object({
  access_token: z.string().min(1),
  token_type: z.literal("Bearer"),
  expires_in: z.number().int().positive(),
  refresh_token: z.string().min(1),
  session_id: z.string().min(1),
  session_expires_at: z.string().min(1),
});

// --- organizations --------------------------------------------------------------

export const slugSchema = z
  .string()
  .trim()
  .toLowerCase()
  .regex(/^[a-z0-9][a-z0-9-]{0,62}$/, "slug");

export const createOrgSchema = z
  .object({
    name: required(200),
    slug: slugSchema,
    ownerEmail: z.union([z.literal(""), email]),
    ownerName: z.string().trim().max(200, "tooLong"),
    ownerPassword: optionalPassword,
  })
  .refine((v) => v.ownerEmail !== "" || v.ownerPassword === "", {
    path: ["ownerEmail"],
    message: "ownerEmailRequired",
  });

export function toCreateOrganization(
  v: z.output<typeof createOrgSchema>,
): Schemas["CreateOrganization"] {
  return {
    name: v.name,
    slug: v.slug,
    owner:
      v.ownerEmail === ""
        ? null
        : {
            email: v.ownerEmail,
            display_name: v.ownerName || null,
            password: v.ownerPassword || null,
          },
  };
}

export const renameOrgSchema = z.object({ name: required(200) });

// --- users and roles ------------------------------------------------------------

/** `builtin:<key>` or `custom:<role id>`. */
export const roleChoice = z
  .string()
  .regex(/^(builtin:[a-z_]+|custom:[0-9a-f-]{36})$/, "required");

export function roleFields(choice: string): {
  role: string | null;
  custom_role_id: string | null;
} {
  const [kind, value] = choice.split(":", 2);
  return kind === "custom"
    ? { role: null, custom_role_id: value }
    : { role: value, custom_role_id: null };
}

export const createUserSchema = z.object({
  email,
  displayName: z.string().trim().max(200, "tooLong"),
  password: optionalPassword,
  role: roleChoice,
});

export function toCreateUser(
  v: z.output<typeof createUserSchema>,
): Schemas["CreateUser"] {
  return {
    email: v.email,
    display_name: v.displayName || null,
    password: v.password || null,
    ...roleFields(v.role),
  };
}

export const editUserSchema = z.object({
  displayName: z.string().trim().max(200, "tooLong"),
  role: roleChoice,
  isActive: z.boolean(),
  password: optionalPassword,
});

export const roleSchema = z.object({
  name: required(100),
  description: z.string().trim().max(1000, "tooLong"),
  permissions: z.array(z.string()),
});

// --- quotas ---------------------------------------------------------------------

export const quotaSchema = z
  .object({
    scope: z.enum(["org", "user", "group", "device"]),
    scopeId: z.string(),
    kind: z.enum(QUOTA_KINDS),
    limit: wholeNumber,
  })
  .superRefine((v, ctx) => {
    if (!QUOTA_KIND_SCOPES[v.kind].includes(v.scope)) {
      ctx.addIssue({ code: "custom", path: ["kind"], message: "quotaScope" });
    }
    if (v.scope !== "org" && v.scopeId === "") {
      ctx.addIssue({ code: "custom", path: ["scopeId"], message: "required" });
    }
  });

export function toSetQuota(
  v: z.output<typeof quotaSchema>,
): Schemas["SetQuota"] {
  return {
    scope: v.scope,
    scope_id: v.scope === "org" ? null : v.scopeId,
    kind: v.kind,
    limit: v.limit,
  };
}

// --- network connections ----------------------------------------------------------

export const networkSchema = z.object({
  name: required(200),
  kind: z.enum(NETWORK_KINDS),
  host: z.string().trim().max(255, "tooLong"),
  port: z
    .string()
    .trim()
    .refine(
      (v) => v === "" || (/^\d+$/.test(v) && +v >= 1 && +v <= 65535),
      "port",
    ),
  username: z.string().trim().max(255, "tooLong"),
  hasCredentials: z.boolean(),
  notes: z.string().max(2000, "tooLong"),
});

export function toNetworkInput(
  v: z.output<typeof networkSchema>,
): Schemas["NetworkConnectionInput"] {
  return {
    name: v.name,
    kind: v.kind,
    host: v.host,
    port: v.port === "" ? null : Number(v.port),
    username: v.username || null,
    has_credentials: v.hasCredentials,
    notes: v.notes,
  };
}

// --- policies --------------------------------------------------------------------

export const policiesSchema = z
  .object({
    allowProfileExport: z.boolean(),
    allowApiKeys: z.boolean(),
    allowSync: z.boolean(),
    restrictBrowsers: z.boolean(),
    browsers: z.string(),
    maxSessionHours: z
      .string()
      .trim()
      .refine(
        (v) => v === "" || (/^\d+$/.test(v) && +v >= 1 && +v <= 8760),
        "sessionHours",
      ),
  })
  .superRefine((v, ctx) => {
    if (v.restrictBrowsers && splitList(v.browsers).length === 0) {
      ctx.addIssue({ code: "custom", path: ["browsers"], message: "browsers" });
    }
  });

/** Comma- or newline-separated names, trimmed, without duplicates. */
export function splitList(text: string): string[] {
  return [
    ...new Set(
      text
        .split(/[,\n]/)
        .map((s) => s.trim())
        .filter(Boolean),
    ),
  ];
}

export function toPoliciesInput(
  v: z.output<typeof policiesSchema>,
): Schemas["PoliciesInput"] {
  return {
    allow_profile_export: v.allowProfileExport,
    allow_api_keys: v.allowApiKeys,
    allow_sync: v.allowSync,
    allowed_browsers: v.restrictBrowsers ? splitList(v.browsers) : null,
    max_session_hours:
      v.maxSessionHours === "" ? null : Number(v.maxSessionHours),
  };
}

// --- update releases ---------------------------------------------------------------

const SEMVER =
  /^v?(0|[1-9]\d*)\.(0|[1-9]\d*)\.(0|[1-9]\d*)(?:-([0-9A-Za-z-]+(?:\.[0-9A-Za-z-]+)*))?(?:\+[0-9A-Za-z-]+(?:\.[0-9A-Za-z-]+)*)?$/;
const NIGHTLY_TAG = /^nightly-\d{8}-[0-9a-f]{7,40}$/;

export const assetSchema = z
  .object({
    name: required(255).refine((v) => !/[/\\]/.test(v), "assetName"),
    url: z
      .string()
      .trim()
      .pipe(z.url({ protocol: /^https?$/, error: "url" })),
    size: wholeNumber,
    sha256: z
      .string()
      .trim()
      .regex(/^(sha256:)?[0-9a-fA-F]{64}$/, "sha256"),
    target: z.enum(["", ...TARGETS]),
    arch: z.enum(["", ...ARCHES]),
    signature: z.string().trim().max(8192, "tooLong"),
  })
  .refine((v) => (v.target === "") === (v.arch === ""), {
    path: ["arch"],
    message: "targetArch",
  });

export const releaseSchema = z
  .object({
    channel: z.enum(CHANNELS),
    version: z.string().trim().regex(SEMVER, "semver"),
    tagName: z.string().trim(),
    name: z.string().trim().max(200, "tooLong"),
    notes: z.string().max(100_000, "tooLong"),
    /** `datetime-local` value, or empty for now. */
    publishedAt: z.string(),
    assets: z.array(assetSchema).min(1, "assets").max(100, "assets"),
  })
  .superRefine((v, ctx) => {
    const version = v.version.replace(/^v/, "");
    const prerelease = version.split("+")[0].includes("-");
    if (v.channel === "stable" && prerelease) {
      ctx.addIssue({
        code: "custom",
        path: ["version"],
        message: "stablePrerelease",
      });
    }
    if (v.channel === "beta" && !prerelease) {
      ctx.addIssue({
        code: "custom",
        path: ["version"],
        message: "betaPrerelease",
      });
    }
    if (v.channel === "nightly" && !NIGHTLY_TAG.test(v.tagName)) {
      ctx.addIssue({
        code: "custom",
        path: ["tagName"],
        message: "nightlyTag",
      });
    }
    if (
      v.channel !== "nightly" &&
      v.tagName !== "" &&
      v.tagName !== `v${version}`
    ) {
      ctx.addIssue({ code: "custom", path: ["tagName"], message: "tagName" });
    }
    const names = v.assets.map((a) => a.name.trim());
    if (new Set(names).size !== names.length) {
      ctx.addIssue({
        code: "custom",
        path: ["assets"],
        message: "duplicateAsset",
      });
    }
  });

export function toPublishRelease(
  v: z.output<typeof releaseSchema>,
): Schemas["PublishRelease"] {
  return {
    channel: v.channel,
    version: v.version.replace(/^v/, ""),
    tag_name: v.tagName || null,
    name: v.name || null,
    notes: v.notes || null,
    published_at: v.publishedAt ? new Date(v.publishedAt).toISOString() : null,
    assets: v.assets.map((a) => ({
      name: a.name,
      url: a.url,
      size: a.size,
      sha256: a.sha256,
      target: a.target || null,
      arch: a.arch || null,
      signature: a.signature || null,
    })),
  };
}

// --- backups ------------------------------------------------------------------------

/** A restore replaces every table: the form asks for the backup id again. */
export function restoreSchema(backupId: string) {
  return z.object({
    confirm: z
      .string()
      .trim()
      .refine((v) => v === backupId, "confirmId"),
  });
}

/** Maps Zod issues to `{ field path: message key }`, first issue per field. */
export function issueMap(error: z.ZodError): Record<string, string> {
  const map: Record<string, string> = {};
  for (const issue of error.issues) {
    const key = issue.path.join(".");
    if (!(key in map)) map[key] = issue.message;
  }
  return map;
}
