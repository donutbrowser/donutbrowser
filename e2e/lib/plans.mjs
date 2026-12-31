import { createHash, createHmac } from "node:crypto";

/** The length in LEB128, then the bytes. */
function lvCat(...parts) {
  return Buffer.concat(
    parts.flatMap((part) => {
      const bytes = Buffer.from(part);
      const length = [];
      let left = bytes.length;
      while (left > 0x7f) {
        length.push((left & 0x7f) | 0x80);
        left >>= 7;
      }
      return [Buffer.of(...length, left), bytes];
    }),
  );
}

/** JSON with its keys in order, as both sides sign it. */
function canonical(value) {
  if (Array.isArray(value)) return `[${value.map(canonical).join(",")}]`;
  if (value === null || typeof value !== "object") return JSON.stringify(value);
  const fields = Object.keys(value).sort();
  return `{${fields.map((name) => `${JSON.stringify(name)}:${canonical(value[name])}`).join(",")}}`;
}

/**
 * The signature of a plan, as `src-tauri/src/access/signing.rs` makes it. It has
 * a version that only grows.
 */
export function sealPlan(key, { kind, id, content }, version) {
  const digest = createHash("sha256").update(canonical(content)).digest();
  const at = Buffer.alloc(8);
  at.writeBigUInt64BE(BigInt(version));
  const tag = createHmac("sha256", Buffer.from(key.key, "base64url"))
    .update(lvCat("donut-seal/v2", kind, id, at, digest))
    .digest("base64url");
  return `s2.${key.id}.${version}.${tag}`;
}
