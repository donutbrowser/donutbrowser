import assert from "node:assert/strict";
import { test } from "node:test";
import { tileRoom } from "./tile-room.ts";

test("the place goes before any icon folds", () => {
  assert.deepEqual(tileRoom({ width: 150, place: 48, icons: 2 }), {
    place: true,
    icons: 2,
  });
  assert.deepEqual(tileRoom({ width: 150, place: 48, icons: 4 }), {
    place: false,
    icons: 4,
  });
});

test("icons fold when there is no room for all, and the system stays", () => {
  const room = tileRoom({ width: 118, place: 60, icons: 8 });
  assert.equal(room.place, false);
  assert.ok(room.icons >= 2 && room.icons < 8);
  assert.equal(tileRoom({ width: 300, place: 60, icons: 8 }).icons, 8);
});

test("a long place is cut, a short one needs only its own width", () => {
  assert.equal(tileRoom({ width: 150, place: 400, icons: 2 }).place, true);
  assert.equal(tileRoom({ width: 118, place: 30, icons: 2 }).place, true);
  assert.equal(tileRoom({ width: 118, place: 400, icons: 2 }).place, false);
  assert.equal(tileRoom({ width: 300, place: 0, icons: 1 }).place, false);
});
