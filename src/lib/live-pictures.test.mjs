import assert from "node:assert/strict";
import test from "node:test";
import { readLiveMessage, writeLiveMessage } from "./live-picture-message.ts";
import { LivePictures } from "./live-pictures.ts";

const A = "00112233-4455-6677-8899-aabbccddeeff";
const B = "10112233-4455-6677-8899-aabbccddeeff";

const message = (change = {}) =>
  writeLiveMessage({
    kind: "picture",
    profileId: A,
    width: 1280,
    height: 800,
    ageMs: 1500,
    live: true,
    host: "shop.test",
    jpeg: new Uint8Array([0xff, 0xd8]),
    ...change,
  });

const settle = (ms = 80) => new Promise((resolve) => setTimeout(resolve, ms));

function fakeBackend() {
  const calls = { opened: 0, watched: [], drawn: 0 };
  let send = () => {};
  const waiting = [];
  return {
    calls,
    send: (buffer) => send(buffer),
    /** Lets the oldest decode end. */
    decoded: () => waiting.shift()?.(),
    backend: {
      open: async (onMessage) => {
        calls.opened++;
        send = onMessage;
      },
      watch: async (tiles, visible) => calls.watched.push({ tiles, visible }),
      drawn: async (count) => {
        calls.drawn += count;
      },
      decode: (jpeg) =>
        new Promise((resolve) =>
          waiting.push(async () =>
            resolve({
              byte: new Uint8Array(await jpeg.arrayBuffer())[0],
            }),
          ),
        ),
    },
  };
}

function place(change = {}) {
  const drawn = [];
  return {
    drawn,
    priority: "rest",
    width: 300,
    height: 190,
    onScreen: true,
    draw: (picture) => drawn.push(picture.byte),
    clear: () => drawn.push("clear"),
    ...change,
  };
}

test("a message has the layout that the backend writes", () => {
  // The same bytes are written in `src-tauri/src/live_view/message.rs`.
  const hex =
    "0100112233445566778899aabbccddeeff00052003dc05000001090073686f702e74657374ffd8";
  assert.equal(Buffer.from(message()).toString("hex"), hex);
  assert.deepEqual(readLiveMessage(message()), {
    kind: "picture",
    profileId: A,
    width: 1280,
    height: 800,
    ageMs: 1500,
    live: true,
    host: "shop.test",
    jpeg: new Uint8Array([0xff, 0xd8]),
  });
  assert.equal(readLiveMessage(new ArrayBuffer(5)), null);
  assert.equal(readLiveMessage(new ArrayBuffer(28)), null, "an unknown kind");
});

test("only places in view are asked for, once for each profile", async () => {
  const { backend, calls } = fakeBackend();
  const live = new LivePictures(backend);
  const tile = place();
  live.add(A, tile);
  const removeLarge = live.add(
    A,
    place({ priority: "open", width: 900, height: 600 }),
  );
  const behind = place();
  live.add(B, behind);
  await settle();
  assert.equal(calls.opened, 1);
  assert.deepEqual(calls.watched, [
    {
      tiles: [{ profileId: A, width: 960, height: 640, priority: "open" }],
      visible: true,
    },
  ]);

  removeLarge();
  behind.onScreen = false;
  tile.width = 310;
  live.changed();
  live.setVisible(false);
  await settle();
  assert.equal(calls.watched.length, 2, "changes that come together are one");
  assert.equal(calls.watched[1].tiles[0].width, 320);
  assert.equal(calls.watched[1].visible, false);

  tile.width = 316;
  live.changed();
  await settle();
  assert.equal(calls.watched.length, 2, "a small change asks for nothing new");
});

test("a slow decode skips to the newest picture", async () => {
  const { backend, calls, send, decoded } = fakeBackend();
  const live = new LivePictures(backend);
  const tile = place();
  live.add(A, tile);
  await settle();
  for (const byte of [1, 2, 3]) send(message({ jpeg: new Uint8Array([byte]) }));
  decoded();
  await settle(10);
  decoded();
  await settle(10);
  assert.deepEqual(tile.drawn, [1, 3]);
  assert.equal(calls.drawn, 3, "each message is answered");
});

test("listeners hear of the site and the state, not of each picture", async () => {
  const { backend, send, decoded } = fakeBackend();
  const live = new LivePictures(backend);
  const tile = place();
  const remove = live.add(A, tile);
  let told = 0;
  live.subscribe(A, () => told++);
  await settle();
  send(message());
  send(message());
  assert.equal(told, 1);
  assert.equal(live.state(A).host, "shop.test");
  send(message({ kind: "state", live: false, jpeg: new Uint8Array() }));
  assert.equal(told, 2);
  assert.equal(live.state(A).live, false);
  assert.ok(live.state(A).takenAt, "the picture stays");
  send(message({ kind: "gone", jpeg: new Uint8Array(), host: "" }));
  assert.equal(told, 3);
  assert.equal(live.state(A).takenAt, null);
  decoded();
  await settle(10);
  assert.deepEqual(tile.drawn, ["clear"], "no picture after the end");
  remove();
  assert.equal(live.state(A).host, "");
});

test("a place that opens later shows the last picture", async () => {
  const { backend, send, decoded } = fakeBackend();
  const live = new LivePictures(backend);
  live.add(A, place());
  await settle();
  send(message({ jpeg: new Uint8Array([9]) }));
  decoded();
  await settle(10);
  const later = place();
  live.add(A, later);
  decoded();
  await settle(10);
  assert.deepEqual(later.drawn, [9]);
});
