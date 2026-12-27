import assert from "node:assert/strict";
import test from "node:test";
import {
  completeRules,
  NO_GROUP,
  ruleSays,
  TEAM_RIGHTS,
  teamRightsOf,
  withNextSay,
} from "./team-rights.ts";

test("without rules every right is there", () => {
  const rights = teamRightsOf(null);
  for (const right of TEAM_RIGHTS) {
    assert.ok(rights.may(right, { id: "p" }), right);
    assert.ok(rights.mayShared(right), right);
  }
  assert.ok(rights.mayCreateProfile);
  assert.ok(rights.mayDuplicate({ id: "p" }));
});

test("a listed right is missing only where it is listed", () => {
  const rights = teamRightsOf({
    team: ["create"],
    groups: { g1: ["create"], [NO_GROUP]: [] },
    profiles: { p1: ["start"], p2: ["takeOut"] },
  });
  assert.ok(!rights.may("start", { id: "p1" }));
  assert.ok(rights.may("edit", { id: "p1" }));
  assert.ok(rights.may("start", { id: "p3" }));
  assert.ok(!rights.mayShared("create"));
  assert.ok(rights.mayCreateProfile, "profiles in no group");
  assert.ok(!rights.mayDuplicate({ id: "p2" }));
});

test("no place to add a profile to is no right to create", () => {
  const rights = teamRightsOf({
    team: [],
    groups: { g1: ["create"], [NO_GROUP]: ["create"] },
    profiles: {},
  });
  assert.ok(!rights.mayCreateProfile);
});

test("a click goes from nothing to denied, allowed and back", () => {
  let rule = { scope: "team", allow: [], deny: ["edit"] };
  const said = [];
  for (let i = 0; i < 3; i += 1) {
    rule = withNextSay(rule, "start");
    said.push(ruleSays(rule, "start"));
  }
  assert.deepEqual(said, ["deny", "allow", null]);
  assert.deepEqual(rule, { scope: "team", allow: [], deny: ["edit"] });
});

test("a rule that names no place or says nothing is not sent", () => {
  const kept = { scope: "group", id: "g1", allow: [], deny: ["see"] };
  assert.deepEqual(
    completeRules([
      kept,
      { scope: "team", allow: [], deny: [] },
      { scope: "profile", allow: ["see"], deny: [] },
    ]),
    [kept],
  );
});
