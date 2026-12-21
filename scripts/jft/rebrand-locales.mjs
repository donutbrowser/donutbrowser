#!/usr/bin/env node
// JFT Browser: deterministic brand pass over the UI translations.
//
// Upstream (Donut Browser) changes its locale files almost daily. Instead of
// hand-editing ~140 strings in each of 11 files (and resolving the same
// conflicts on every merge), a merge takes upstream's locale files as they are
// and runs this script again. It only rewrites string VALUES, never keys, so
// `t("...")` call sites stay identical to upstream.
//
// Usage:
//   node scripts/jft/rebrand-locales.mjs           rewrite in place
//   node scripts/jft/rebrand-locales.mjs --check   exit 1 if anything is left

import { readdirSync, readFileSync, writeFileSync } from "node:fs";
import { dirname, join } from "node:path";
import { fileURLToPath } from "node:url";

const ROOT = join(dirname(fileURLToPath(import.meta.url)), "..", "..");
const LOCALES = join(ROOT, "src", "i18n", "locales");

export const PRODUCT_NAME = "JFT Browser";

// Order matters: the longer phrase first.
export const RULES = [
  [/\bDonut Browser\b/g, PRODUCT_NAME],
  [/\bDonut cloud\b/g, "JFT Server"],
  [/\bDonut Cloud\b/g, "JFT Server"],
  [/\bDonut Sync\b/g, "JFT Sync"],
  [/\bDonut account\b/g, "JFT account"],
  [/\bDonut\b(?!-(?:sync|proxy)\b|\.[a-z]|_)/g, PRODUCT_NAME],
];

// Phrases that name the upstream project on purpose (attribution, the
// vendor cloud JFT refuses to sign in to) and must keep the name "Donut".
export const PROTECTED = ["Donut vendor", "Donut Browser project"];

export function rebrandString(value) {
  const kept = [];
  let out = value;
  for (const phrase of PROTECTED) {
    out = out.replaceAll(phrase, () => {
      kept.push(phrase);
      return `\u0000${kept.length - 1}\u0000`;
    });
  }
  for (const [pattern, replacement] of RULES) {
    out = out.replace(pattern, replacement);
  }
  return out.replace(/\u0000(\d+)\u0000/g, (_, i) => kept[Number(i)]);
}

function walk(node, onString) {
  if (typeof node === "string") return onString(node);
  if (Array.isArray(node)) return node.map((v) => walk(v, onString));
  if (node && typeof node === "object") {
    const out = {};
    for (const [k, v] of Object.entries(node)) out[k] = walk(v, onString);
    return out;
  }
  return node;
}

export function rebrandLocale(json) {
  let changed = 0;
  const result = walk(json, (s) => {
    const next = rebrandString(s);
    if (next !== s) changed++;
    return next;
  });
  return { result, changed };
}

function main() {
  const check = process.argv.includes("--check");
  let total = 0;
  for (const file of readdirSync(LOCALES).filter((f) => f.endsWith(".json"))) {
    const path = join(LOCALES, file);
    const raw = readFileSync(path, "utf8");
    const { result, changed } = rebrandLocale(JSON.parse(raw));
    total += changed;
    if (!check && changed > 0) {
      const indent = raw.match(/^[ \t]+/m)?.[0] ?? "  ";
      writeFileSync(path, `${JSON.stringify(result, null, indent)}\n`);
    }
    console.log(`${file}: ${changed} string(s) ${check ? "to rebrand" : "rebranded"}`);
  }
  if (check && total > 0) process.exit(1);
}

if (process.argv[1] === fileURLToPath(import.meta.url)) main();
