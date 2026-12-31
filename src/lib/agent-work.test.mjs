import assert from "node:assert/strict";
import { registerHooks } from "node:module";
import { test } from "node:test";

// The bundler resolves `./agent-chat` without an extension; node needs `.ts`.
registerHooks({
  resolve(specifier, context, nextResolve) {
    if (specifier.startsWith(".") && !/\.[cm]?[jt]s$/.test(specifier)) {
      return nextResolve(`${specifier}.ts`, context);
    }
    return nextResolve(specifier, context);
  },
});

const {
  approvalEffect,
  clock,
  columnInSentence,
  endedCount,
  hasProblem,
  partialReason,
  problemColumn,
  resultLines,
  resultRows,
  rowCount,
  summaryOf,
  waitingRows,
  windowColumns,
  windowRows,
  workOfBatch,
  workOfTurn,
} = await import("./agent-work.ts");

const row = (profileId, status, extra = {}) => ({
  profileId,
  taskId: `t-${profileId}`,
  status,
  step: null,
  pointer: null,
  approval: null,
  result: null,
  error: null,
  data: null,
  finishedAt: ["done", "failed", "stopped"].includes(status) ? 10 : null,
  ...extra,
});
const COLUMNS = [
  { name: "Shop", type: "text" },
  { name: "New orders", type: "number" },
  { name: "Problems", type: "text" },
];
const done = (id, orders, problems) =>
  row(id, "done", {
    data: [{ Shop: id, "New orders": orders, Problems: problems }],
  });
const work = (rows, columns = COLUMNS) => ({
  kind: "run",
  id: "w",
  prompt: "Check",
  columns,
  rows,
  startedAt: 0,
  finishedAt: null,
  credits: 0,
  givenBy: null,
});

test("the window that needs the person comes first, finished ones have none", () => {
  const rows = [
    row("a", "done"),
    row("b", "running"),
    row("c", "queued"),
    row("d", "needs_approval"),
    row("e", "launching"),
  ];
  assert.deepEqual(
    windowRows(rows).map((r) => r.profileId),
    ["d", "b", "e"],
  );
});

test("fewer windows get more of the width", () => {
  assert.equal(windowColumns(1, 1), 1);
  assert.equal(windowColumns(4, 4), 2);
  assert.equal(windowColumns(8, 6), 3);
  assert.equal(windowColumns(8, 3), 3);
  assert.equal(windowColumns(8, 2), 2);
  assert.equal(windowColumns(8, 1), 1);
});

test("waiting profiles take the free places of the last row", () => {
  const rows = ["a", "b", "c"].map((id) => row(id, "queued"));
  assert.equal(waitingRows(rows, 5, 3).length, 1);
  assert.equal(waitingRows(rows, 4, 3).length, 2);
  assert.equal(waitingRows(rows, 6, 3).length, 0);
  assert.equal(waitingRows([], 5, 3).length, 0);
});

test("a column about problems is found in each language", () => {
  for (const name of [
    "Problems",
    "Errors",
    "Fehler",
    "Проблемы",
    "問題",
    "Sorunlar",
  ])
    assert.equal(problemColumn([{ name, type: "text" }])?.name, name);
  assert.equal(problemColumn([{ name: "Shop", type: "text" }]), null);
});

test("words for nothing are no problem", () => {
  const column = COLUMNS[2];
  for (const word of ["None", "no", "", " - ", "Keine", "нет", "なし", "无"])
    assert.equal(hasProblem(done("a", 1, word), column), false, word);
  assert.equal(hasProblem(done("a", 1, "1 late parcel"), column), true);
  assert.equal(hasProblem(done("a", 1, null), column), false);
  assert.equal(hasProblem(row("a", "running"), column), false);
});

test("the sentence adds up the numbers and the problems", () => {
  const summary = summaryOf(
    work([
      done("a", 5, "1 without address"),
      done("b", 2, "None"),
      row("c", "failed"),
    ]),
    ["New orders"],
  );
  assert.deepEqual(summary, {
    done: 2,
    failed: 1,
    total: 3,
    rows: null,
    sum: { column: "New orders", value: 7 },
    problems: 1,
  });
  const plain = summaryOf(work([row("a", "done")], []));
  assert.equal(plain.sum, null);
  assert.equal(plain.problems, null);
});

test("a number of problems is added up and is not the sum", () => {
  const columns = [{ name: "Errors", type: "number" }];
  const rows = [
    row("a", "done", { data: [{ Errors: 3 }] }),
    row("b", "done", { data: [{ Errors: 0 }] }),
  ];
  const summary = summaryOf(work(rows, columns));
  assert.equal(summary.problems, 3);
  assert.equal(summary.sum, null);
});

test("rows with a problem come first and keep their order", () => {
  const rows = [
    done("a", 1, "None"),
    done("b", 1, "Refund"),
    row("c", "failed"),
    done("d", 1, "Late"),
  ];
  assert.deepEqual(
    resultRows(work(rows)).map((r) => r.profileId),
    ["b", "d", "c", "a"],
  );
  assert.equal(rows[0].profileId, "a", "the work itself is not sorted");
});

const place = (name, rating, reviews) => ({
  Name: name,
  Rating: rating,
  Reviews: reviews,
});
const PLACES = [
  { name: "Name", type: "text" },
  { name: "Rating", type: "number" },
  { name: "Reviews", type: "number" },
];
const places = (id, data) => row(id, "done", { data });

test("only a column that counts things is added up", () => {
  const rows = [
    places("a", [place("One", 4.6, 10), place("Two", 4.1, 5)]),
    places("b", []),
    places("c", [place("Three", null, 7)]),
  ];
  const list = { ...work(rows, PLACES), list: true };
  assert.deepEqual(summaryOf(list), {
    done: 3,
    failed: 0,
    total: 3,
    rows: 3,
    sum: null,
    problems: null,
  });
  const marked = PLACES.map((column) =>
    column.name === "Reviews" ? { ...column, count: true } : column,
  );
  assert.deepEqual(summaryOf({ ...list, columns: marked }).sum, {
    column: "Reviews",
    value: 22,
  });
  assert.equal(rowCount(list), 3);
});

test("a list has a line for each row, with the name once", () => {
  const rows = [
    places("a", [place("One", 4.6, 10), place("Two", 4.1, 5)]),
    places("b", []),
    places("c", [place("Three", null, 7), place("Four", 5, 100)]),
  ];
  const nameOf = (id) => ({ a: "Berlin", b: "Paris", c: "Athens" })[id];
  const read = (order, query) =>
    resultLines(rows, nameOf, order, query).map(
      ({ row, data, first }) =>
        `${first ? nameOf(row.profileId) : "-"} ${data?.Name ?? ""}`,
    );
  assert.deepEqual(read(), [
    "Berlin One",
    "- Two",
    "Paris ",
    "Athens Three",
    "- Four",
  ]);
  assert.deepEqual(read({ column: null, descending: false }), [
    "Athens Three",
    "- Four",
    "Berlin One",
    "- Two",
    "Paris ",
  ]);
  // Over all rows by a number, and a row without one is last both ways.
  assert.deepEqual(read({ column: "Rating", descending: true }), [
    "Athens Four",
    "Berlin One",
    "- Two",
    "Paris ",
    "Athens Three",
  ]);
  assert.deepEqual(read({ column: "Rating", descending: false }).slice(0, 3), [
    "Berlin Two",
    "- One",
    "Athens Four",
  ]);
  assert.deepEqual(read(null, "THREE"), ["Athens Three"]);
  assert.deepEqual(read(null, "berlin"), ["Berlin One", "- Two"]);
  assert.deepEqual(read(null, "x"), []);
  const keys = resultLines(rows, nameOf).map((line) => line.key);
  assert.equal(new Set(keys).size, keys.length);
});

test("a profile is over when it has an end", () => {
  const rows = [row("a", "done"), row("b", "stopped"), row("c", "running")];
  assert.equal(endedCount(work(rows)), 2);
});

test("a column reads as a part of the sentence", () => {
  assert.equal(columnInSentence("New orders", "en"), "new orders");
  assert.equal(columnInSentence("IP", "en"), "IP");
  assert.equal(columnInSentence("Bestellungen", "de"), "Bestellungen");
  assert.equal(columnInSentence("Заказы", "ru"), "заказы");
});

test("the clock counts minutes, then hours", () => {
  assert.equal(clock(127_000), "2:07");
  assert.equal(clock(3_727_000), "1:02:07");
  assert.equal(clock(-5), "0:00");
});

test("a batch and a chat turn read as the same work", () => {
  const point = { x: 1, y: 2, width: 10, height: 10 };
  const batch = {
    id: "b",
    prompt: "p",
    columns: undefined,
    createdAt: 5,
    finished: true,
    tally: { creditsUsed: 4 },
    tasks: [{ profileId: "a", status: "done", finishedAt: 9, lastStep: null }],
  };
  const run = workOfBatch(batch);
  assert.equal(run.finishedAt, 9);
  assert.deepEqual(run.columns, []);
  assert.equal(run.rows[0].pointer, null);
  const turn = {
    text: "p",
    taskId: "t",
    status: "running",
    steps: [{ index: 0, point }, { index: 1 }],
    approval: null,
    startedAt: 1,
    finishedAt: null,
    creditsUsed: 0,
  };
  const chat = { id: "c", profileId: "a", createdAt: 0, updatedAt: 2 };
  const one = workOfTurn(chat, turn);
  assert.equal(one.finishedAt, null);
  assert.deepEqual(one.rows[0].pointer, point);
  assert.equal(one.rows[0].step.index, 1);
});

test("an approval names its action, and an older engine names none", () => {
  assert.equal(approvalEffect({ effect: "post", content: "Hi" }), "post");
  assert.equal(approvalEffect({ effect: "confirm" }), "other");
  assert.equal(approvalEffect({ content: "Hi" }), "other");
  assert.equal(approvalEffect({}), null);
});

test("an answer that is not complete says why", () => {
  const early = "The agent stopped after 40 steps without finishing.";
  assert.deepEqual(partialReason({ status: "failed", error: early }), {
    reason: "steps",
    steps: 40,
  });
  assert.equal(
    partialReason({ status: "budget", error: null }).reason,
    "budget",
  );
  assert.equal(
    partialReason({ status: "no_credits", error: null }).reason,
    "credits",
  );
  assert.equal(partialReason({ status: "failed", error: "x" }).reason, "early");
  // A newer engine names the limit, whatever its words are.
  const named = (partial) =>
    partialReason({ status: "failed", error: "Stopped.", partial });
  assert.deepEqual(named({ reason: "steps", steps: 12 }), {
    reason: "steps",
    steps: 12,
  });
  assert.equal(named({ reason: "credits_set", steps: 12 }).reason, "budget");
  assert.equal(named({ reason: "no_credits" }).reason, "credits");
  assert.equal(named({ reason: "actions" }).reason, "actions");
  assert.equal(named({ reason: "something new" }).reason, "early");
});
