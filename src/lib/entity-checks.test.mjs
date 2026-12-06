import assert from "node:assert/strict";
import test from "node:test";
import {
  checkFacts,
  checkFilters,
  keepSameFacts,
  runBulkChecks,
  throttledSubscribe,
} from "./entity-checks.ts";
import { filterTableRows } from "./table-tools.ts";

const LABELS = {
  status: "Status",
  ok: "Valid",
  failed: "Invalid",
  none: "Not checked",
  country: "Country",
  city: "City",
  usage: "Usage",
  inUse: "In use",
  unused: "Not in use",
};

test("a check result becomes the facts a filter reads", () => {
  assert.deepEqual(checkFacts(null), { outcome: "none" });
  assert.deepEqual(
    checkFacts({ ip: "", timestamp: 1, is_valid: false, country: "Spain" }),
    { outcome: "failed" },
  );
  assert.deepEqual(
    checkFacts({
      ip: "1.2.3.4",
      timestamp: 1,
      is_valid: true,
      country: "Germany",
      country_code: "de",
      city: "Berlin",
    }),
    {
      outcome: "ok",
      country: "DE",
      countryName: "Germany",
      city: "Berlin",
    },
  );
  assert.deepEqual(
    checkFacts({ ip: "1.2.3.4", timestamp: 1, is_valid: true }),
    {
      outcome: "ok",
      country: undefined,
      countryName: undefined,
      city: undefined,
    },
  );
});

test("the same facts keep the old map, so filters do not run again", () => {
  const before = new Map([["a", checkFacts(null)]]);
  assert.equal(
    keepSameFacts(before, new Map([["a", checkFacts(null)]])),
    before,
  );
  const after = new Map([
    ["a", checkFacts({ ip: "", timestamp: 2, is_valid: false })],
  ]);
  assert.equal(keepSameFacts(before, after), after);
  const more = new Map([...before, ["b", checkFacts(null)]]);
  assert.equal(keepSameFacts(before, more), more);
});

test("filters pick rows by outcome, place and use", () => {
  const rows = [{ id: "de" }, { id: "fr" }, { id: "dead" }, { id: "new" }];
  const facts = new Map([
    [
      "de",
      checkFacts({
        ip: "1",
        timestamp: 1,
        is_valid: true,
        country_code: "DE",
        country: "Germany",
        city: "Berlin",
      }),
    ],
    [
      "fr",
      checkFacts({
        ip: "2",
        timestamp: 1,
        is_valid: true,
        country_code: "FR",
        country: "France",
        city: "Paris",
      }),
    ],
    ["dead", checkFacts({ ip: "", timestamp: 1, is_valid: false })],
  ]);
  const used = new Set(["fr", "dead"]);
  const filters = checkFilters(rows, facts, (row) => used.has(row.id), LABELS);
  assert.deepEqual(
    filters.map((filter) => filter.id),
    ["check", "country", "city", "usage"],
  );
  assert.deepEqual(filters.find((filter) => filter.id === "country").options, [
    { value: "FR", label: "France" },
    { value: "DE", label: "Germany" },
  ]);
  const pick = (values) =>
    filterTableRows(rows, "", () => "", filters, values).map((row) => row.id);
  assert.deepEqual(pick({ check: ["failed", "none"] }), ["dead", "new"]);
  assert.deepEqual(pick({ country: ["DE"] }), ["de"]);
  assert.deepEqual(pick({ city: ["Paris"], usage: ["used"] }), ["fr"]);
  assert.deepEqual(pick({ usage: ["unused"] }), ["de", "new"]);

  const unchecked = checkFilters(rows, new Map(), () => false, LABELS);
  assert.deepEqual(
    unchecked.map((filter) => filter.id),
    ["check", "usage"],
    "no place filter before any check found a place",
  );
});

test("bulk checks run a few at a time and count each outcome", async () => {
  let running = 0;
  let peak = 0;
  const progress = [];
  const tally = await runBulkChecks(
    [true, false, null, true, "throws"],
    async (item) => {
      running += 1;
      peak = Math.max(peak, running);
      await new Promise((resolve) => setTimeout(resolve, 5));
      running -= 1;
      if (item === "throws") throw new Error("unreachable");
      return item;
    },
    { concurrency: 2, onProgress: (step) => progress.push(step.done) },
  );
  assert.equal(peak, 2);
  assert.deepEqual(tally, { done: 5, passed: 2, failed: 2 });
  assert.deepEqual(progress, [1, 2, 3, 4, 5]);
});

test("a stopped bulk check returns at once and starts nothing more", async () => {
  const controller = new AbortController();
  const started = [];
  const pending = runBulkChecks(
    [1, 2, 3, 4, 5, 6],
    (item) => {
      started.push(item);
      if (item === 3) controller.abort();
      return new Promise((resolve) => setTimeout(() => resolve(true), 20));
    },
    { concurrency: 3, signal: controller.signal },
  );
  const tally = await pending;
  assert.deepEqual(tally, { done: 0, passed: 0, failed: 0 });
  await new Promise((resolve) => setTimeout(resolve, 40));
  assert.deepEqual(started, [1, 2, 3]);
});

test("a throttled subscription tells once per window, and after the last change", async () => {
  let emit = () => {};
  const subscribe = (listener) => {
    emit = listener;
    return () => {
      emit = () => {};
    };
  };
  let calls = 0;
  const stop = throttledSubscribe(
    subscribe,
    30,
  )(() => {
    calls += 1;
  });
  emit();
  emit();
  emit();
  assert.equal(calls, 1, "the first change is told at once");
  await new Promise((resolve) => setTimeout(resolve, 45));
  assert.equal(calls, 2, "the burst after it is told once");
  stop();
  emit();
  assert.equal(calls, 2);
});
