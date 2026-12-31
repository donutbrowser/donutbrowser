import assert from "node:assert/strict";
import { test } from "node:test";
import {
  countOf,
  moved,
  movesOf,
  ownParts,
  planOf,
  REST_MS,
  renamed,
  restsAt,
  shownOf,
  stillTrue,
  toggled,
} from "./plan.ts";

const suggestions = [
  {
    group_id: "g1",
    name: { kind: "text", value: "Ads" },
    reason: { kind: "names_start", value: "Ads" },
    profile_ids: ["a", "b"],
  },
  {
    group_id: null,
    name: { kind: "text", value: "Social" },
    reason: { kind: "names_topic", value: "social" },
    profile_ids: ["c", "d", "e"],
  },
];
const profiles = new Map(
  ["a", "b", "c", "d", "e"].map((id) => [id, { id, name: `Profile ${id}` }]),
);
const plan = () => planOf(suggestions, (one) => one.name.value, profiles);
const groups = [
  { id: "g1", name: "Ads" },
  { id: "g2", name: "Research" },
];

test("a profile that has a group by now, and a group that is gone, leave", () => {
  const still = stillTrue(
    suggestions,
    new Set(["a", "c", "d"]),
    new Set(["g2"]),
  );
  assert.equal(countOf(suggestions), 5);
  assert.deepEqual(
    still.map((one) => one.profile_ids),
    [["c", "d"]],
  );
});

test("the plan moves every profile that is not left out", () => {
  assert.deepEqual(movesOf(toggled(plan(), "d"), groups), [
    { groupId: "g1", name: "Ads", profileIds: ["a", "b"] },
    { groupId: null, name: "Social", profileIds: ["c", "e"] },
  ]);
  assert.equal(toggled(toggled(plan(), "d"), "d").left.size, 0);
});

test("a profile goes to another column and is taken in", () => {
  const next = moved(toggled(plan(), "a"), "a", "new-1");
  assert.deepEqual(
    movesOf(next, groups).map((one) => one.profileIds),
    [["b"], ["c", "d", "e", "a"]],
  );
  assert.equal(next.columns[1].reason, null);
  assert.deepEqual(next.columns[0].reason, suggestions[0].reason);
  assert.equal(moved(next, "a", "nowhere"), next);
  assert.equal(moved(next, "a", "new-1"), next);
});

test("a new group with a name that exists is that group", () => {
  const moves = movesOf(renamed(plan(), "new-1", " research "), groups);
  assert.equal(moves[1].groupId, "g2");
  assert.equal(movesOf(renamed(plan(), "new-1", "ads"), groups).length, 1);
});

test("a column with nobody in it makes no group", () => {
  let next = plan();
  for (const id of ["c", "d", "e"]) next = toggled(next, id);
  assert.deepEqual(
    movesOf(next, groups).map((one) => one.groupId),
    ["g1"],
  );
});

test("Not now rests for 30 days, Never for good", () => {
  const now = 1_790_000_000_000;
  const until = String(now + REST_MS);
  assert.equal(restsAt(null, now), false);
  assert.equal(restsAt(until, now + REST_MS - 1), true);
  assert.equal(restsAt(until, now + REST_MS), false);
  assert.equal(restsAt("never", now + 100 * REST_MS), true);
  assert.equal(restsAt("broken", now), false);
});

test("a column shows the part of the names that differs", () => {
  assert.deepEqual(ownParts(["mail-anna@a.example", "mail-bo@b.example"]), [
    "anna@a.example",
    "bo@b.example",
  ]);
  assert.deepEqual(ownParts(["Social BR", "Social ES"]), ["BR", "ES"]);
  assert.deepEqual(ownParts(["game-steam1", "game-steam2"]), [
    "steam1",
    "steam2",
  ]);
  // No sign divides them, one is the beginning itself, or there is only one.
  assert.deepEqual(ownParts(["Etsyshop", "Etsymail"]), [
    "Etsyshop",
    "Etsymail",
  ]);
  assert.deepEqual(ownParts(["Ads ", "Ads US"]), ["Ads ", "Ads US"]);
  assert.deepEqual(ownParts(["mail-anna"]), ["mail-anna"]);
  assert.deepEqual(ownParts([]), []);
});

test("a long column starts with its first rows", () => {
  assert.equal(shownOf(30, false), 30);
  assert.equal(shownOf(252, false), 24);
  assert.equal(shownOf(252, true), 252);
});
