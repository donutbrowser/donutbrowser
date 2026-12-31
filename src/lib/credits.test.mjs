import assert from "node:assert/strict";
import test from "node:test";
import {
  asCreditDay,
  boughtCredits,
  dayTotal,
  freeLeft,
  freeState,
  heapsOf,
  hoursToCredits,
  isAgentOutOfCredits,
  isFreeWeekWaiting,
  isOutOfCredits,
  isRenewalLate,
  kindOf,
  packCredits,
  rankOf,
  ringsByPart,
  ringWorth,
  roundCredits,
  shareLeft,
  sumDays,
  taskPriceOf,
  tasksFor,
} from "./credits.ts";

const BALANCE = {
  plan: "pro",
  unlimited: false,
  monthly: { granted: 12000, used: 1830, left: 10170, resetsAt: null },
  extra: 2500,
  left: 12670,
  rates: { cloudBrowserHour: 30 },
  canBuy: true,
};

test("the gauge shows the share that is left", () => {
  assert.equal(shareLeft(BALANCE).toFixed(3), "0.874");
  assert.equal(shareLeft({ ...BALANCE, unlimited: true, left: 0 }), 1);
  const empty = {
    ...BALANCE,
    monthly: { ...BALANCE.monthly, granted: 0, left: 0 },
    extra: 0,
    left: 0,
  };
  assert.equal(shareLeft(empty), 0);
  assert.ok(isOutOfCredits(empty));
  assert.ok(!isOutOfCredits({ ...empty, unlimited: true }));
  // Bought credits alone fill it.
  assert.equal(shareLeft({ ...empty, extra: 1000, left: 1000 }), 1);
});

test("hours become credits at the cloud's rate", () => {
  assert.equal(hoursToCredits(2, BALANCE), 60);
  assert.equal(hoursToCredits(2, null), 60);
  assert.equal(
    hoursToCredits(2, { ...BALANCE, rates: { cloudBrowserHour: 20 } }),
    40,
  );
});

test("small amounts keep a decimal", () => {
  assert.equal(roundCredits(-12.44), -12);
  assert.equal(roundCredits(3.46), 3.5);
  assert.equal(roundCredits(0), 0);
});

test("a hidden kind leaves the day's total", () => {
  const day = {
    date: "2026-12-28",
    agent: 120,
    cookieBot: 10,
    cloudBrowser: 60,
    recipes: 5,
    cloudProfiles: 0,
  };
  assert.equal(dayTotal(day, new Set()), 195);
  assert.equal(dayTotal(day, new Set(["agent", "recipes"])), 70);
  assert.deepEqual(sumDays([day, day]), {
    agent: 240,
    cookieBot: 20,
    cloudBrowser: 120,
    recipes: 10,
    cloudProfiles: 0,
  });
});

test("a profile's start and its storage are one kind", () => {
  const spent = { agent: 1, cookieBot: 0, cloudBrowser: 0, recipes: 0 };
  assert.deepEqual(
    asCreditDay({
      date: "2026-12-29",
      ...spent,
      profileStarts: 20,
      storage: 3,
    }),
    { date: "2026-12-29", ...spent, cloudProfiles: 23 },
  );
  // A cloud without cloud profiles that cost something sends neither.
  assert.equal(asCreditDay({ date: "2026-12-29", ...spent }).cloudProfiles, 0);
  assert.equal(kindOf("storage"), "cloudProfiles");
  assert.equal(kindOf("profileStarts"), "cloudProfiles");
  assert.equal(kindOf("agent"), "agent");
  assert.equal(kindOf("purchase"), null);
});

test("one ring is a round number and the largest day fits", () => {
  for (const max of [0.4, 1, 7, 34, 195, 200, 999, 12345]) {
    const worth = ringWorth(max, 16);
    assert.ok(max / worth <= 16 + 1e-9, `${max} has rings of ${worth}`);
    assert.match(String(worth).replace(/[0.]/g, ""), /^[125]$/);
  }
  assert.equal(ringWorth(153, 17), 10);
  assert.equal(ringWorth(0, 16), 1);
});

test("the rings of the parts add up to the rings of the day", () => {
  assert.deepEqual(ringsByPart([80, 25, 4, 0, 0], 10), [8, 3, 0, 0, 0]);
  assert.deepEqual(ringsByPart([0.2, 0], 10), [1, 0]);
  assert.deepEqual(ringsByPart([0, 0], 10), [0, 0]);
});

test("the picture has a heap for the month, the week and what was bought", () => {
  assert.deepEqual(
    heapsOf(BALANCE).map(({ id, left, full }) => [id, left, full]),
    [
      ["month", 10170, 12000],
      ["bought", 2500, 2500],
    ],
  );
  const parts = (gift, extra = 2500) =>
    heapsOf({
      ...BALANCE,
      extra,
      gift: gift && { left: gift, endsAt: "2027-12-31T10:00:00Z" },
    }).map(({ id, left }) => [id, left]);
  assert.deepEqual(parts(1000), [
    ["month", 10170],
    ["gift", 1000],
    ["bought", 1500],
  ]);
  assert.deepEqual(parts(2500), [
    ["month", 10170],
    ["gift", 2500],
  ]);
  assert.deepEqual(parts(null), parts(0));
  // An older cloud leaves the gift out.
  assert.equal(boughtCredits(BALANCE), 2500);
  const free = {
    state: "active",
    weekly: 100,
    left: 82,
    resetsAt: null,
  };
  const without = {
    ...BALANCE,
    monthly: { granted: 0, used: 0, left: 0, resetsAt: null },
    extra: 0,
    left: 0,
    free,
  };
  assert.deepEqual(
    heapsOf(without).map(({ id, left }) => [id, left]),
    [["week", 82]],
  );
});

test("the worth in tasks uses the person's own tasks once there are enough", () => {
  const typical = taskPriceOf([]);
  assert.equal(taskPriceOf([50, 50]), typical);
  assert.equal(taskPriceOf(Array.from({ length: 8 }, () => 10)), 10);
  // It never claims more than the balance pays for.
  for (const credits of [0, 3, 82, 640, 12150])
    assert.ok(tasksFor(credits, 5.4) <= credits / 5.4);
  assert.equal(tasksFor(82, 5.4), 15);
});

test("ranks follow the values and ties stay put", () => {
  assert.deepEqual(rankOf([5, 20, 5, 0]), [1, 0, 2, 3]);
});

test("a pack says how many credits it has", () => {
  assert.equal(packCredits("credits_2500"), 2500);
  assert.equal(packCredits("starter"), null);
  assert.equal(packCredits(""), null);
});

test("free credits pay for the agent beside the balance", () => {
  const free = (state, left = 60) => ({
    ...BALANCE,
    monthly: { granted: 0, used: 0, left: 0, resetsAt: null },
    extra: 0,
    left: 0,
    free: { state, left, resetsAt: "2027-01-04T00:00:00Z" },
  });
  assert.equal(freeLeft(free("active")), 60);
  assert.equal(shareLeft(free("active")), 0.6);
  assert.ok(!isAgentOutOfCredits(free("active")));
  assert.ok(isOutOfCredits(free("active")), "nothing else can spend them");
  // Before the first use all of them are there, and nothing has to be asked for.
  assert.equal(freeLeft(free("available", 100)), 100);
  assert.ok(!isAgentOutOfCredits(free("available", 100)));
  assert.ok(isFreeWeekWaiting(free("available", 100)));
  assert.ok(!isFreeWeekWaiting(free("active")));
  assert.ok(!isFreeWeekWaiting(BALANCE));
  for (const state of ["used_up", "blocked", "other_account", "off"])
    assert.ok(isAgentOutOfCredits(free(state)), state);
  assert.equal(freeState({ state: "new_state" }), "off");
});

test("a renewal that is not paid yet is late, and only with a plan", () => {
  const at = (days, granted = 3500) => ({
    ...BALANCE,
    monthly: {
      ...BALANCE.monthly,
      granted,
      resetsAt: new Date(Date.now() + days * 864e5).toISOString(),
    },
  });
  assert.ok(isRenewalLate(at(-1)));
  assert.ok(!isRenewalLate(at(3)));
  assert.ok(!isRenewalLate(at(-1, 0)), "no plan, no renewal");
});
