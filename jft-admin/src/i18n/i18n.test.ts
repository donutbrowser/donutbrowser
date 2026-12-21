import { readdirSync, readFileSync, statSync } from "node:fs";
import { join } from "node:path";
import { describe, expect, it } from "vitest";
import { ERROR_CODES } from "@/lib/errors";
import { BUILTIN_ROLES, PERMISSIONS, SECTIONS } from "@/lib/permissions";
import { CHANNELS, QUOTA_KINDS } from "@/lib/schemas";
import { en } from "./en";
import { ru } from "./ru";

function flatten(value: unknown, prefix = ""): Map<string, unknown> {
  const out = new Map<string, unknown>();
  for (const [key, v] of Object.entries(value as Record<string, unknown>)) {
    const path = prefix ? `${prefix}.${key}` : key;
    if (v && typeof v === "object")
      for (const [k, inner] of flatten(v, path)) out.set(k, inner);
    else out.set(path, v);
  }
  return out;
}

const ruKeys = flatten(ru);
const enKeys = flatten(en);

function sources(dir: string): string[] {
  return readdirSync(dir).flatMap((name) => {
    const path = join(dir, name);
    if (statSync(path).isDirectory()) return sources(path);
    return /\.tsx?$/.test(name) &&
      !name.endsWith(".test.ts") &&
      !name.endsWith(".d.ts")
      ? [path]
      : [];
  });
}

describe("translations", () => {
  it("have the same keys in every language", () => {
    expect([...enKeys.keys()].sort()).toEqual([...ruKeys.keys()].sort());
  });

  it("have no empty strings", () => {
    for (const [key, value] of [...ruKeys, ...enKeys]) {
      expect(typeof value === "string" && value.trim().length > 0, key).toBe(
        true,
      );
    }
  });

  it("keep the same placeholders", () => {
    const placeholders = (s: unknown) =>
      [...String(s).matchAll(/{{(\w+)}}/g)].map((m) => m[1]).sort();
    for (const [key, value] of ruKeys) {
      expect(placeholders(enKeys.get(key)), key).toEqual(placeholders(value));
    }
  });

  it("cover every literal key used in the code", () => {
    const root = join(import.meta.dirname, "..");
    const missing: string[] = [];
    for (const file of sources(root)) {
      const text = readFileSync(file, "utf8");
      for (const match of text.matchAll(/\bt\(\s*"([a-zA-Z0-9_.]+)"/g)) {
        if (!ruKeys.has(match[1])) missing.push(`${file}: ${match[1]}`);
      }
    }
    expect(missing).toEqual([]);
  });

  it("cover every key built from a list", () => {
    const keys = [
      ...PERMISSIONS.map((p) => `permissions.${p}`),
      ...BUILTIN_ROLES.map((r) => `roles.${r}`),
      ...SECTIONS.map((s) => `nav.${s.id}`),
      ...QUOTA_KINDS.map((k) => `quotaKinds.${k}`),
      ...["org", "user", "group", "device"].map((s) => `quotaScopes.${s}`),
      ...ERROR_CODES.map((c) => `errors.codes.${c}`),
      ...["ok", "degraded", "down", "disabled"].map((s) => `status.${s}`),
      ...[
        "api",
        "database",
        "migrations",
        "sync_tokens",
        "sync_backend",
        "donut_sync",
        "oidc",
        "backups",
      ].map((c) => `components.${c}`),
      ...["running", "succeeded", "failed", "cancelled", "expired"].map(
        (s) => `tasks.statuses.${s}`,
      ),
      ...["success", "denied", "failure"].map((r) => `audit.results.${r}`),
      ...CHANNELS.map((c) => `updates.channels.${c}`),
      ...["delete", "revoke", "totp"].flatMap((k) => [
        `users.confirm.${k}.title`,
        `users.confirm.${k}.body`,
        `users.confirm.${k}.action`,
        `users.done.${k}`,
      ]),
      "auth.expired",
      "auth.revoked",
      "layout.languages.ru",
      "layout.languages.en",
    ];
    expect(keys.filter((k) => !ruKeys.has(k))).toEqual([]);
  });

  it("name every validation message the schemas use", () => {
    const schemas = readFileSync(
      join(import.meta.dirname, "../lib/schemas.ts"),
      "utf8",
    );
    const patterns = [
      /(?:message|error): "(\w+)"/g,
      /\.(?:min|max|regex|refine)\([^;]*?,\s*"(\w+)"\)/g,
      /z\.email\("(\w+)"\)/g,
    ];
    const used = new Set(
      patterns.flatMap((re) => [...schemas.matchAll(re)].map((m) => m[1])),
    );
    expect(used.size).toBeGreaterThan(15);
    expect([...used].filter((k) => !(k in ru.validation))).toEqual([]);
  });
});
