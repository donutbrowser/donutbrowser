import assert from "node:assert/strict";
import { test } from "node:test";
import { isCalm, PAUSE_MS } from "./calm.ts";

const calm = {
  pressed: false,
  since: PAUSE_MS,
  over: false,
  selected: false,
  typing: false,
  open: false,
};

test("the line comes only when it gets in nobody's way", () => {
  assert.equal(isCalm(calm), true);
  assert.equal(isCalm({ ...calm, since: Number.POSITIVE_INFINITY }), true);
  assert.equal(isCalm({ ...calm, since: PAUSE_MS - 1 }), false);
  for (const doing of ["pressed", "over", "selected", "typing", "open"]) {
    assert.equal(isCalm({ ...calm, [doing]: true }), false, doing);
  }
});
