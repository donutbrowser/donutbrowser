import assert from "node:assert/strict";
import test from "node:test";
import {
  lockMark,
  ownRequest,
  requestNotice,
  reservedFor,
} from "./profile-requests.ts";

const request = (overrides = {}) => ({
  id: "r1",
  profileId: "p1",
  role: "asker",
  status: "open",
  reason: null,
  holderEmail: "mate@example.com",
  requesterEmail: "me@example.com",
  createdAt: "2026-12-01T00:00:00.000Z",
  expiresAt: "2026-12-01T00:10:00.000Z",
  reservedUntil: null,
  ...overrides,
});

test("a lock mark offers the ask only when the cloud allows it", () => {
  const running = { state: "running", canRequest: true };
  assert.deepEqual(lockMark(running, undefined), {
    kind: "inUse",
    canAsk: true,
  });
  assert.deepEqual(
    lockMark({ state: "running", canRequest: false }, undefined),
    { kind: "inUse", canAsk: false },
  );
  assert.deepEqual(lockMark(running, request()), {
    kind: "asked",
    requestId: "r1",
  });
});

test("a profile being saved says so, and a promised one says for whom", () => {
  const saving = { state: "saving", canRequest: false };
  assert.deepEqual(lockMark(saving, undefined), { kind: "saving" });
  assert.deepEqual(lockMark(saving, request()), { kind: "saving" });
  assert.deepEqual(lockMark(saving, request({ status: "granted" })), {
    kind: "handingOver",
  });
});

test("an ask to this account is not this account's own", () => {
  const list = [request({ id: "r0", role: "holder" }), request()];
  assert.equal(ownRequest(list, "p1")?.id, "r1");
  assert.equal(ownRequest(list, "p2"), undefined);
  assert.equal(ownRequest([list[0]], "p1"), undefined);
});

test("each side hears only what it must act on or waits for", () => {
  const says = (overrides) => requestNotice(request(overrides));
  assert.equal(says({ role: "holder" }), "answer");
  for (const status of ["granted", "ready", "declined", "ended"]) {
    assert.equal(says({ role: "holder", status }), null);
  }
  assert.equal(says({}), null);
  assert.equal(says({ status: "granted" }), null);
  assert.equal(says({ status: "ready" }), "ready");
  assert.equal(says({ status: "declined" }), "declined");
  assert.equal(says({ status: "ended", reason: "released" }), "free");
  assert.equal(says({ status: "ended", reason: "expired" }), "unanswered");
  assert.equal(
    says({ status: "ended", reason: "handed_over" }),
    "givenToOther",
  );
  for (const reason of ["cancelled", "taken", "unclaimed", null]) {
    assert.equal(says({ status: "ended", reason }), null);
  }
});

test("a reservation counts down to zero", () => {
  const ready = request({ reservedUntil: "2026-12-01T00:01:00.000Z" });
  const start = Date.parse("2026-12-01T00:00:00.000Z");
  assert.equal(reservedFor(ready, start), 60_000);
  assert.equal(reservedFor(ready, start + 90_000), 0);
  assert.equal(reservedFor(request(), start), 0);
});
