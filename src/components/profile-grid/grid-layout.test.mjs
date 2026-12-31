import assert from "node:assert/strict";
import { test } from "node:test";
import {
  GAP_X,
  gridLayout,
  keepInView,
  nextTile,
  placeOf,
  stepTile,
  TILE_DEFAULT,
  TILE_MAX,
  TILE_MIN,
  tileAt,
  visibleRows,
} from "./grid-layout.ts";

test("the columns fill every width, with no empty band", () => {
  for (let width = 200; width <= 2600; width += 7) {
    for (const size of [TILE_MIN, TILE_DEFAULT, 210, TILE_MAX]) {
      const { columns, tile } = gridLayout(width, size);
      const filled = tile * columns + GAP_X * (columns - 1);
      assert.ok(Math.abs(filled - width) < 0.001);
      if (columns > 2) assert.ok(tile >= size, `${width} ${size} ${tile}`);
      assert.ok(tile < size + (size + GAP_X) / columns + 1 || columns === 2);
    }
  }
});

test("the smallest window shows two columns, also with the largest tiles", () => {
  assert.equal(gridLayout(576, TILE_MAX).columns, 2);
  assert.equal(gridLayout(240, TILE_MAX).columns, 2);
  assert.equal(gridLayout(576, TILE_DEFAULT).columns, 3);
  assert.equal(gridLayout(1152, TILE_DEFAULT).columns, 7);
});

test("each size step changes the columns by one, until an end", () => {
  const width = 1152;
  let size = TILE_MIN;
  let { columns } = gridLayout(width, size);
  while (size < TILE_MAX) {
    const next = stepTile(width, size, 1);
    const now = gridLayout(width, next).columns;
    if (next === TILE_MAX) break;
    assert.equal(now, columns - 1);
    size = next;
    columns = now;
  }
  assert.equal(stepTile(width, TILE_MAX, 1), TILE_MAX);
  assert.equal(stepTile(width, TILE_MIN, -1), TILE_MIN);
  assert.equal(
    gridLayout(width, stepTile(width, TILE_DEFAULT, -1)).columns,
    gridLayout(width, TILE_DEFAULT).columns + 1,
  );
});

test("the arrows move in two directions and stop at the edges", () => {
  // Ten tiles in four columns: the last row has two.
  const go = (key, index) => nextTile(key, index, 10, 4, 2);
  assert.equal(go("ArrowRight", 3), 4);
  assert.equal(go("ArrowLeft", 4), 3);
  assert.equal(go("ArrowLeft", 0), 0);
  assert.equal(go("ArrowRight", 9), 9);
  assert.equal(go("ArrowDown", 1), 5);
  assert.equal(go("ArrowDown", 7), 9);
  assert.equal(go("ArrowDown", 9), 9);
  assert.equal(go("ArrowUp", 2), 2);
  assert.equal(go("ArrowUp", 6), 2);
  assert.equal(go("PageDown", 1), 9);
  assert.equal(go("PageUp", 9), 1);
  assert.equal(go("Home", 6), 0);
  assert.equal(go("End", 0), 9);
  assert.equal(go("a", 3), null);
});

test("a new layout keeps the tile at the top of the view", () => {
  const small = gridLayout(1152, TILE_MIN);
  const large = gridLayout(1152, TILE_MAX);
  assert.equal(keepInView(0, small, large), 0);
  const top = 10 * small.row;
  const first = 10 * small.columns;
  const next = keepInView(top, small, large);
  const { y } = placeOf(first, large);
  assert.ok(Math.abs(next - y) < 1);
});

test("a point finds its tile, and nothing in a gap or past the last one", () => {
  const layout = gridLayout(1152, TILE_DEFAULT);
  for (const index of [0, 3, 7, 16]) {
    const { x, y } = placeOf(index, layout);
    assert.equal(tileAt({ x: x + 10, y: y + 10 }, layout, 17), index);
  }
  assert.equal(tileAt({ x: layout.tile + 4, y: 10 }, layout, 17), null);
  assert.equal(tileAt({ x: 10, y: layout.row - 4 }, layout, 17), null);
  const past = placeOf(17, layout);
  assert.equal(tileAt({ x: past.x + 10, y: past.y + 10 }, layout, 17), null);
  assert.equal(tileAt({ x: -3, y: 10 }, layout, 17), null);
});

test("only the rows near the view are drawn, and never none", () => {
  // 100 rows of 150 px in a view of 600 px.
  assert.deepEqual(visibleRows(0, 600, 150, 100), {
    first: 0,
    end: 6,
    seenFirst: 0,
    seenEnd: 4,
  });
  assert.deepEqual(visibleRows(1_575, 600, 150, 100), {
    first: 8,
    end: 17,
    seenFirst: 10,
    seenEnd: 15,
  });
  // A filter left two rows while the view was far down.
  const left = visibleRows(12_000, 600, 150, 2);
  assert.ok(left.first < left.end && left.end === 2);
  assert.equal(visibleRows(0, 600, 150, 0).end, 0);
});
