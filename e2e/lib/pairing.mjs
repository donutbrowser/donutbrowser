import { randomBytes, randomInt, webcrypto } from "node:crypto";
import { ristretto255, ristretto255_hasher } from "@noble/curves/ed25519.js";

/**
 * The side of a pairing that shows the code, as the account page plays it:
 * CPace (draft-irtf-cfrg-cpace-21, CPACE-RISTR255-SHA512) with the key
 * confirmation of its section 10.4. The app's side is
 * `src-tauri/src/access/pairing/`.
 */

const { subtle } = webcrypto;
const b64 = (bytes) => Buffer.from(bytes).toString("base64url");
const unb64 = (text) => Buffer.from(text, "base64url");
const DSI = Buffer.from("CPaceRistretto255");
const BLOCK = 128;

/** Every part here is shorter than 128 bytes, so its length is one byte. */
const lvCat = (...parts) =>
  Buffer.concat(
    parts.flatMap((part) => [Buffer.of(part.length), Buffer.from(part)]),
  );
const sha512 = async (...parts) =>
  Buffer.from(await subtle.digest("SHA-512", Buffer.concat(parts)));

/** A new code, and the id of its pairing. */
export const drawCode = () => ({
  id: b64(randomBytes(16)),
  code: String(randomInt(100_000, 1_000_000)),
});

/**
 * Answers the hello of a computer. `me` has the account and what this side is
 * (`web` or `app`). `ends` gives that computer and the keys that it gave, when
 * its last word proves that the person typed `code` there.
 */
export async function answerHello({ id, code }, me, text) {
  const hello = JSON.parse(text);
  const session = Buffer.concat([unb64(id), unb64(hello.nonce)]);
  const channel = lvCat(
    Buffer.from("donut-pair/v1"),
    me.account,
    hello.computerId,
    me.id,
    me.kind,
  );
  const used = code.length + 1 + DSI.length + 1 + 1;
  const zeros = Buffer.alloc(BLOCK - used);
  const generator = ristretto255_hasher.deriveToCurve(
    await sha512(lvCat(DSI, code, zeros, channel, session)),
  );
  const bytes = randomBytes(32);
  bytes[0] &= 0x0f;
  const secret = BigInt(`0x${bytes.toString("hex")}`);
  const share = generator.multiply(secret).toBytes();
  const theirs = unb64(hello.share);
  const shared = ristretto255.Point.fromBytes(theirs)
    .multiply(secret)
    .toBytes();
  const said = {
    computer: lvCat(theirs, unb64(hello.linkKey)),
    guest: lvCat(share, unb64(me.linkKey)),
  };
  const isk = await sha512(
    lvCat(Buffer.from("CPaceRistretto255_ISK"), session, shared),
    said.computer,
    said.guest,
  );
  const key = await subtle.importKey(
    "raw",
    await sha512(Buffer.from("CPaceMac"), session, isk),
    { name: "HMAC", hash: "SHA-512" },
    false,
    ["sign", "verify"],
  );
  return {
    answer: JSON.stringify({
      share: b64(share),
      tag: b64(await subtle.sign("HMAC", key, said.guest)),
    }),
    ends: async (finish) => {
      const { tag, keys } = JSON.parse(finish);
      const proved = await subtle.verify(
        "HMAC",
        key,
        unb64(tag),
        said.computer,
      );
      if (!proved || !keys) return null;
      const [, nonce, sealed] = keys.split(".");
      const run = await subtle.importKey("raw", isk, "HKDF", false, [
        "deriveKey",
      ]);
      const ofKeys = await subtle.deriveKey(
        {
          name: "HKDF",
          hash: "SHA-256",
          salt: new Uint8Array(0),
          info: Buffer.from("donut-pair/v1 keys"),
        },
        run,
        { name: "AES-GCM", length: 256 },
        false,
        ["decrypt"],
      );
      const plain = await subtle.decrypt(
        { name: "AES-GCM", iv: unb64(nonce) },
        ofKeys,
        unb64(sealed),
      );
      return {
        id: hello.computerId,
        linkKey: hello.linkKey,
        keys: JSON.parse(Buffer.from(plain).toString("utf8")),
      };
    },
  };
}
