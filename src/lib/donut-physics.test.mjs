import assert from "node:assert/strict";
import test from "node:test";
import { TEAR_DISTANCE, tether } from "./donut-physics.ts";

test("the tether gives less the further it is pulled and tears past the limit", () => {
  const near = tether(20, 0);
  const far = tether(TEAR_DISTANCE - 1, 0);
  assert.ok(near.x > 0 && near.x < 20);
  assert.ok(far.x > near.x);
  assert.ok(far.x < TEAR_DISTANCE / 2);
  assert.equal(far.torn, false);
  assert.equal(tether(0, -TEAR_DISTANCE).torn, true);
  assert.deepEqual(tether(0, 0), {
    x: 0,
    y: 0,
    stretch: 0,
    angle: 0,
    torn: false,
  });
});
