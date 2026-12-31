import assert from "node:assert/strict";
import { test } from "node:test";
import { areaBetween, nearestIn, sharedArea, tilesIn } from "./area.ts";
import { GAP_X, GAP_Y } from "./grid-layout.ts";

const LAYOUT = { columns: 4, tile: 100, row: 120 };
const at = (x, y) => ({ x, y });
const covered = (a, b, count = 10) => tilesIn(areaBetween(a, b), LAYOUT, count);

test("an area takes each tile that it touches, from any corner", () => {
  const right = 100 + GAP_X + 5;
  assert.deepEqual(covered(at(50, 50), at(right, 130)), [0, 1, 4, 5]);
  assert.deepEqual(covered(at(right, 130), at(50, 50)), [0, 1, 4, 5]);
  assert.deepEqual(covered(at(50, 50), at(60, 51)), [0]);
});

test("a gap is no tile", () => {
  assert.deepEqual(covered(at(101, 10), at(100 + GAP_X - 1, 90)), []);
  const gap = LAYOUT.row - GAP_Y + 1;
  assert.deepEqual(covered(at(10, gap), at(90, LAYOUT.row - 1)), []);
});

test("an area larger than the grid takes all, and no tile that is not there", () => {
  assert.deepEqual(
    covered(at(-500, -500), at(5000, 5000)),
    Array.from({ length: 10 }, (_, index) => index),
  );
  assert.deepEqual(covered(at(230, 250), at(440, 330)), []);
  assert.deepEqual(covered(at(-50, -50), at(-10, 300)), []);
  assert.deepEqual(covered(at(0, 0), at(50, 50), 0), []);
});

test("only the part in the view counts", () => {
  const view = { left: 100, top: 100, right: 500, bottom: 400 };
  assert.deepEqual(sharedArea(areaBetween(at(20, 20), at(200, 150)), view), {
    left: 100,
    top: 100,
    right: 200,
    bottom: 150,
  });
  assert.equal(sharedArea(areaBetween(at(20, 20), at(90, 300)), view), null);
  assert.deepEqual(nearestIn(at(20, 900), view), at(100, 400));
});
