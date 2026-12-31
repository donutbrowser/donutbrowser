import assert from "node:assert/strict";
import { createHash, randomBytes, randomUUID } from "node:crypto";
import { gunzipSync } from "node:zlib";
import { teamCloud } from "./cloud.mjs";
import { answerHello, drawCode } from "./pairing.mjs";
import { sealPlan } from "./plans.mjs";
import { acceptWebSocket } from "./websocket.mjs";

const { subtle } = globalThis.crypto;
const utf8 = (text) => new TextEncoder().encode(text);
const b64 = (bytes) => Buffer.from(bytes).toString("base64url");
const unb64 = (text) => Buffer.from(text, "base64url");

/** The code that the account page shows beside an MCP credential. */
export function codeOfCredential(id) {
  const hash = createHash("sha256").update(`donut-mcp/v1 code|${id}`).digest();
  return `0${String(hash.readBigUInt64BE(0) % 100_000n).padStart(5, "0")}`;
}

/**
 * Stands in for the routes of Donut cloud that carry tasks from the account
 * page: the chat key, sealed records, orders, the live words, and the bridge of
 * remote control with its MCP credentials. It keeps what it got, so a test can
 * look for words that must not be there.
 */
export async function accountCloud({
  credits = null,
  roles = { ann: "owner" },
} = {}) {
  const empty = () => ({
    keyId: null,
    /** Every one that the account ever had. */
    keyIds: new Set(),
    rev: 0,
    devices: new Map(),
    chats: new Map(),
    orders: new Map(),
    /** MCP credentials that are not revoked, by id. */
    keys: new Map(),
    seals: new Map(),
    /** The key of the first Donut that signs. */
    signsWith: null,
    /** Another Donut asks to be the first a moment before this one. */
    fasterKey: null,
    pairings: new Map(),
  });
  const account = empty();
  const calls = new Map();
  /** Which credentials the computer takes, as it said last. */
  let access = null;
  /** Everything that reached the server, as text. */
  const heard = [];
  const pages = new Set();
  let bridge = null;
  let refuseTakes = 0;
  let results = 0;
  const tell = (event) => {
    for (const page of pages) page(event);
  };

  /** The codes that somebody shows and nobody typed yet. */
  const shown = () =>
    [...account.pairings]
      .filter(([, said]) => !said.hello)
      .flatMap(([id, { deviceId }]) => {
        const device = account.devices.get(deviceId);
        if (!device) return [];
        const { linkKey, kind, label } = device;
        return [{ id, deviceId, linkKey, kind, label }];
      })
      .reverse();

  const routes = {
    "GET chat-key": () => [200, { keyId: account.keyId, wrappedKey: null }],
    "POST chat-key": (_, __, body) => {
      if (account.keyId) return [409, { code: "CHAT_KEY_EXISTS" }];
      if (account.keyIds.has(body.keyId))
        return [409, { code: "CHAT_KEY_USED" }];
      account.keyIds.add(body.keyId);
      account.keyId = body.keyId;
      return [201, {}];
    },
    "DELETE chat-key": () => {
      account.keyId = null;
      account.chats.clear();
      account.devices.clear();
      account.rev += 1;
      return [204, null];
    },
    // Donut signs nothing before it has read everything that runs by itself.
    // Its routines and playbooks come from the mock of the agent.
    "GET recipes": () => [200, []],
    "GET schedules": () => [200, []],
    "GET seals": () => [
      200,
      { seals: [...account.seals.values()], signsWith: account.signsWith },
    ],
    "PUT seals": (_, __, { keyId }) => {
      account.signsWith ??= account.fasterKey ?? keyId;
      return [200, { signsWith: account.signsWith }];
    },
    "PUT seals/:id/:id": ([kind, id], _, { seal }) => {
      account.seals.set(`${kind}/${id}`, { kind, id, maker: null, seal });
      return [204, null];
    },
    "GET chat-key/waiting": () => [
      200,
      { keyId: account.keyId, devices: shown(), codes: true },
    ],
    "PUT chat-key/devices/:id": ([id], _, body) => {
      account.devices.set(id, body);
      return [204, null];
    },
    "PUT pairings/:id": ([id], _, { deviceId }) => {
      if (!account.devices.has(deviceId))
        return [404, { code: "PAIRING_NOT_FOUND" }];
      if (!account.pairings.has(id)) account.pairings.set(id, { deviceId });
      return [204, null];
    },
    "GET pairings": () => [200, { pairings: shown() }],
    "GET pairings/:id": ([id]) => {
      const said = account.pairings.get(id);
      return said ? [200, said] : [404, { code: "PAIRING_NOT_FOUND" }];
    },
    "PUT pairings/:id/:id": ([id, step], _, { data }) => {
      const said = account.pairings.get(id);
      if (!said) return [404, { code: "PAIRING_NOT_FOUND" }];
      if (said[step]) return [409, { code: "PAIRING_STEP_TAKEN" }];
      said[step] = data;
      return [204, null];
    },
    "GET chats": (_, query) => {
      const after = Number(query.get("after") ?? 0);
      const chats = [...account.chats]
        .map(([id, chat]) => ({ id, ...chat }))
        .filter((chat) => chat.rev > after && (after > 0 || chat.data))
        .sort((a, b) => a.rev - b.rev);
      return [
        200,
        { chats, cursor: String(account.rev), more: false, reset: after === 0 },
      ];
    },
    "PUT chats/:id": ([id], _, body) => {
      // As the server: a record names the key that it is sealed with.
      if (!account.keyId || !body.data.startsWith(`v1.${account.keyId}.`))
        return [409, { code: "CHAT_KEY_CHANGED" }];
      const known = account.chats.get(id);
      if (known && known.data === null) return [410, { code: "CHAT_DELETED" }];
      if (known && known.rev !== body.baseRev)
        return [409, { code: "CHAT_CHANGED", ...known }];
      account.rev += 1;
      account.chats.set(id, { rev: account.rev, data: body.data });
      tell({ type: "chats", rev: account.rev });
      return [200, { rev: account.rev }];
    },
    "DELETE chats/:id": ([id]) => {
      account.rev += 1;
      account.chats.set(id, { rev: account.rev, data: null });
      bridge?.socket.send({ t: "chats", rev: account.rev });
      return [204, null];
    },
    "GET orders": (_, query) => [
      200,
      {
        orders: [...account.orders.values()].filter(
          (order) =>
            !order.claim && order.computerId === query.get("computerId"),
        ),
      },
    ],
    "POST orders/:id/take": ([id], _, body) => {
      if (refuseTakes > 0) {
        refuseTakes -= 1;
        return [503, { message: "E2E: the answer got lost" }];
      }
      const order = account.orders.get(id);
      const taken =
        order !== undefined &&
        order.computerId === body.computerId &&
        (!order.claim || order.claim === body.claim);
      if (taken) order.claim = body.claim;
      return [200, { taken }];
    },
  };

  const cloud = await teamCloud({
    roles,
    credits,
    entitlements: { agent: true, remoteControl: true },
    extra: (request, url, body, reply) => {
      if (request.method === "GET" && url.pathname === "/api/mcp/keys") {
        reply(200, { keys: [...account.keys.values()] });
        return true;
      }
      if (request.method === "GET" && url.pathname === "/api/oauth/grants") {
        reply(200, { grants: [] });
        return true;
      }
      const path = url.pathname.match(/^\/api\/agent\/(.*)$/)?.[1];
      if (!path) return false;
      for (const [route, answer] of Object.entries(routes)) {
        const [method, shape] = route.split(" ");
        if (method !== request.method) continue;
        const found = path.match(
          new RegExp(`^${shape.replaceAll(":id", "([^/]+)")}$`),
        );
        if (!found) continue;
        heard.push(JSON.stringify(body ?? ""));
        reply(...answer(found.slice(1), url.searchParams, body));
        return true;
      }
      return false;
    },
    upgrade: (request, socket) => {
      if (!request.url.startsWith("/api/mcp-bridge")) {
        socket.destroy();
        return;
      }
      const instanceId = request.headers["x-donut-instance"];
      const open = acceptWebSocket(request, socket, {
        onText: (text) => {
          heard.push(text);
          const frame = JSON.parse(text);
          if (frame.t === "live") tell({ ...frame, type: "live" });
          if (frame.t === "access") access = frame;
          if (frame.t === "result") {
            results += 1;
            calls.get(frame.cid)?.(frame);
          }
        },
        onClose: () => {
          if (bridge?.socket === open) bridge = null;
        },
      });
      bridge = { instanceId, socket: open };
      open.send({
        t: "hello",
        protocol: "donut-mcp-bridge/1",
        instanceId,
        callers: true,
      });
    },
  });

  return {
    ...cloud,
    account,
    heard,
    online: () => bridge !== null,
    /** How often the computer answered a relayed call. */
    results: () => results,
    /** Somebody else signs in, with `to` or with nothing. Gives what was here. */
    changeAccount: (to = empty()) => {
      const before = { ...account };
      Object.assign(account, to);
      return before;
    },
    /** The computer loses its network. */
    cutBridge: () => bridge?.socket.close(),
    /** The next answers to a take do not arrive. */
    loseTakes: (count) => {
      refuseTakes = count;
    },
    listen: (page) => {
      pages.add(page);
      return () => pages.delete(page);
    },
    /** What `PUT /api/agent/orders/{id}` does. */
    order: ({ id, computerId, browserId, data }) => {
      heard.push(data);
      if (!account.orders.has(id))
        account.orders.set(id, { id, computerId, browserId, data });
      bridge?.socket.send({ t: "order", id, from: browserId, data });
      return bridge ? "sent" : "waiting";
    },
    signal: ({ browserId, data }) =>
      bridge?.socket.send({ t: "live", from: browserId, data }),
    deleteChat: (id) => routes["DELETE chats/:id"]([id]),
    /** Somebody with a session erases the synced tasks. */
    eraseKey: () => routes["DELETE chat-key"](),
    /** The same, and they make a new key. */
    replaceKey: () => {
      routes["DELETE chat-key"]();
      account.keyId = b64(randomBytes(16));
    },
    /** The mailbox of the pairings, for whoever shows a code. */
    pairing: (id, step, data) =>
      routes[step ? "PUT pairings/:id/:id" : "PUT pairings/:id"](
        [id, step],
        null,
        step ? { data } : { deviceId: data },
      ),
    addKey: (label) => {
      const id = randomUUID();
      const tokenPrefix = `dmk_${id.slice(0, 8)}`;
      account.keys.set(id, { id, label, tokenPrefix, revokedAt: null });
      return { kind: "credential", id, name: label, prefix: tokenPrefix };
    },
    access: () => access,
    /** Relay a message from `caller`, and give the computer's answer. */
    relay: async (caller, method, params = {}) => {
      const cid = randomUUID();
      const answered = new Promise((resolve) => calls.set(cid, resolve));
      const payload = { jsonrpc: "2.0", id: 1, method, params };
      bridge.socket.send({ t: "rpc", cid, caller, payload });
      const { payload: answer } = await answered;
      calls.delete(cid);
      return answer.result ?? answer.error;
    },
  };
}

const rest = (ms) => new Promise((resolve) => setTimeout(resolve, ms));

/** The account page in one browser: its keys, the code, orders and records. */
export class AccountPage {
  constructor(cloud, label = "Chrome, Linux", account = "user-ann") {
    this.cloud = cloud;
    this.id = randomUUID();
    this.label = label;
    this.account = account;
    this.pictures = [];
    /** What the last computer gave where the person typed a code of this page. */
    this.keys = null;
  }

  /** `kind: "app"` signs up as a computer does. */
  async open({ kind = "web" } = {}) {
    this.linkKeys = await subtle.generateKey({ name: "X25519" }, false, [
      "deriveBits",
    ]);
    this.linkKey = b64(await subtle.exportKey("raw", this.linkKeys.publicKey));
    this.kind = kind;
    this.register();
    this.stop = this.cloud.listen((event) => {
      if (event.type === "live" && event.to === this.id)
        this.pictures.push(event);
    });
    this.showCode();
    return this;
  }

  register() {
    const { linkKey, kind, label } = this;
    this.cloud.account.devices.set(this.id, { linkKey, kind, label });
  }

  close() {
    this.closed = true;
    clearInterval(this.asking);
    this.stop?.();
  }

  /** The page is closed, and its code is on no screen any more. */
  leave() {
    this.close();
    this.cloud.account.pairings.delete(this.shown.id);
  }

  /** The six digits that the page shows now. */
  code() {
    return this.shown.code;
  }

  /** Shows a code, and another one after each that was used up. */
  showCode() {
    this.shown = drawCode();
    this.cloud.pairing(this.shown.id, null, this.id);
    void this.wait(this.shown);
  }

  async wait(shown) {
    const read = async (step) => {
      for (let look = 0; !this.closed; look++) {
        const said = this.cloud.account.pairings.get(shown.id);
        if (said?.[step]) return said[step];
        if (step === "finish" && look > 100) return null;
        await rest(100);
      }
      return null;
    };
    const hello = await read("hello");
    if (!hello) return;
    const { id, linkKey, account, kind } = this;
    const me = { id, linkKey, account, kind };
    const { answer, ends } = await answerHello(shown, me, hello);
    this.cloud.pairing(shown.id, "answer", answer);
    // Used up from now on, whatever comes.
    const finish = await read("finish");
    const computer = finish && (await ends(finish));
    if (computer) await this.takeKeys(computer.keys);
    if (!this.closed) this.showCode();
  }

  /** The caller of a request from this page. */
  async caller() {
    const { data } = await this.seal("mcp", { at: Date.now() });
    return { kind: "account", browserId: this.id, proof: data };
  }

  /** The keys shared with a computer. */
  async sharedWith(id, linkKey) {
    const theirs = await subtle.importKey(
      "raw",
      unb64(linkKey),
      { name: "X25519" },
      false,
      [],
    );
    const shared = await subtle.deriveBits(
      { name: "X25519", public: theirs },
      this.linkKeys.privateKey,
      256,
    );
    return {
      computerId: id,
      out: await derive(shared, "donut-link/v1 to computer"),
      back: await derive(shared, "donut-link/v1 to browser"),
    };
  }

  async takeKeys(keys) {
    this.keys = keys;
    this.key = await subtle.importKey(
      "raw",
      unb64(keys.chat.key),
      "AES-GCM",
      false,
      ["decrypt"],
    );
  }

  /** The chat key, while it is the one of the account. */
  chatKey() {
    const current = this.keys?.chat.id === this.cloud.account.keyId;
    return current ? this.key : null;
  }

  /** Signs what another computer of the person made, as Donut there does. */
  sign(kind, id, content, version = Date.now()) {
    return sealPlan(this.keys.sign, { kind, id, content }, version);
  }

  /** Every record that opens, newest change last. */
  async records() {
    const key = this.chatKey();
    if (!key) return [];
    const live = [...this.cloud.account.chats].filter(([, { data }]) => data);
    live.sort(([, a], [, b]) => a.rev - b.rev);
    return Promise.all(
      live.map(async ([id, { data }]) => {
        const [, , nonce, sealed] = data.split(".");
        const plain = await subtle.decrypt(
          {
            name: "AES-GCM",
            iv: unb64(nonce),
            additionalData: utf8(`donut-chat/v1 chat|${id}`),
          },
          key,
          unb64(sealed),
        );
        return JSON.parse(gunzipSync(Buffer.from(plain)).toString("utf8"));
      }),
    );
  }

  async record(id) {
    return (await this.records()).find((record) => record.id === id) ?? null;
  }

  async computer() {
    const records = await this.records();
    return records.find((record) => record.kind === "computer") ?? null;
  }

  /** `told`: the computer as somebody else reads it, for one without a key. */
  async link() {
    const computer = this.told ?? (await this.computer());
    assert.ok(computer, "the page knows the computer");
    return this.sharedWith(computer.computerId, computer.linkKey);
  }

  async seal(subject, words) {
    const { computerId, out } = await this.link();
    const nonce = crypto.getRandomValues(new Uint8Array(12));
    const sealed = await subtle.encrypt(
      {
        name: "AES-GCM",
        iv: nonce,
        additionalData: utf8(
          `donut-link/v1|${subject}|${this.id}|${computerId}`,
        ),
      },
      out,
      utf8(JSON.stringify(words)),
    );
    return { computerId, data: `v1.${b64(nonce)}.${b64(sealed)}` };
  }

  /** Write an order and send it. Gives its id and the frame. */
  async order(act, { id = randomUUID(), at = Date.now(), until } = {}) {
    const words = { at, until: until ?? at + 3_600_000, ...act };
    const sent = { id, browserId: this.id, ...(await this.seal(id, words)) };
    return { ...sent, state: this.cloud.order(sent) };
  }

  /** Say which windows the page shows. */
  async watch(profileIds) {
    clearInterval(this.asking);
    const ask = async () => {
      const { data } = await this.seal("live", { at: Date.now(), profileIds });
      this.cloud.signal({ browserId: this.id, data });
    };
    this.asking = setInterval(() => void ask().catch(() => {}), 8_000);
    await ask();
  }

  /** The newest picture of each profile. */
  async seen() {
    const { computerId, back } = await this.link();
    const found = new Map();
    for (const { data } of this.pictures) {
      const [, nonce, sealed] = data.split(".");
      const plain = Buffer.from(
        await subtle.decrypt(
          {
            name: "AES-GCM",
            iv: unb64(nonce),
            additionalData: utf8(`donut-link/v1|live|${this.id}|${computerId}`),
          },
          back,
          unb64(sealed),
        ),
      );
      const length = plain.readUInt16LE(0);
      const header = JSON.parse(plain.subarray(2, 2 + length).toString("utf8"));
      found.set(header.profileId, {
        ...header,
        jpeg: plain.subarray(2 + length),
      });
    }
    return found;
  }
}

async function derive(shared, info) {
  const ikm = await subtle.importKey("raw", shared, "HKDF", false, [
    "deriveKey",
  ]);
  return subtle.deriveKey(
    {
      name: "HKDF",
      hash: "SHA-256",
      salt: new Uint8Array(0),
      info: utf8(info),
    },
    ikm,
    { name: "AES-GCM", length: 256 },
    false,
    ["encrypt", "decrypt"],
  );
}
