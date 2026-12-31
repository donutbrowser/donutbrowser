import assert from "node:assert/strict";
import { test } from "node:test";
import { between, paint, paintedSelection } from "./paint.ts";

test("a stroke takes each tile once, and going back takes them out", () => {
  let stroke = paint([], "a");
  for (const id of ["b", "b", "c", "d"]) stroke = paint(stroke, id);
  assert.deepEqual(stroke, ["a", "b", "c", "d"]);
  assert.deepEqual(paint(stroke, "c"), ["a", "b", "c"]);
  assert.deepEqual(paint(stroke, "a"), ["a"]);
});

test("a stroke keeps what was selected before, also when it goes back", () => {
  const before = ["x", "b"];
  assert.deepEqual(paintedSelection(before, ["a", "b", "c"]), [
    "x",
    "b",
    "a",
    "c",
  ]);
  assert.deepEqual(paintedSelection(before, ["a"]), ["x", "b", "a"]);
});

test("a fast pointer misses no tile", () => {
  const points = between({ x: 0, y: 0 }, { x: 300, y: 0 }, 40);
  assert.equal(points.length, 8);
  assert.deepEqual(points.at(-1), { x: 300, y: 0 });
  assert.equal(between({ x: 5, y: 5 }, { x: 5, y: 5 }, 40).length, 1);
});
