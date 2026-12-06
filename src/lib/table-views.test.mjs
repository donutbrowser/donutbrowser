import assert from "node:assert/strict";
import test from "node:test";
import {
  captureTableView,
  findTableViewByName,
  movableColumnOrder,
  moveRows,
  moveTableColumn,
  orderRows,
  orderTableColumns,
  pruneTableViewFilters,
  ROW_ORDER_LIMIT,
  stepRows,
  TABLE_VIEW_LIMIT,
  tableViewMatches,
  upsertTableView,
} from "./table-views.ts";

const state = {
  query: "  tag:work ",
  filters: { tag: ["b", "a", "a"], status: [], proxy: [""] },
  sorting: [{ id: "name", desc: true }],
  visibility: { note: false, dns: true },
  column_order: ["tags", "name"],
};

test("a captured view is trimmed and stable", () => {
  const view = captureTableView("v1", "  Work  ", state);
  assert.equal(view.name, "Work");
  assert.equal(view.query, "tag:work");
  assert.deepEqual(view.filters, { proxy: [""], tag: ["a", "b"] });
  assert.deepEqual(Object.keys(view.visibility), ["dns", "note"]);
  assert.equal(captureTableView("v", "x".repeat(200), state).name.length, 80);
});

test("a view matches the state it was saved from, and nothing else", () => {
  const view = captureTableView("v1", "Work", state);
  assert.equal(tableViewMatches(view, state), true);
  assert.equal(
    tableViewMatches(view, {
      ...state,
      filters: { tag: ["a", "b"], proxy: [""] },
    }),
    true,
    "empty filters and duplicate values do not count",
  );
  assert.equal(tableViewMatches(view, { ...state, query: "tag:home" }), false);
  assert.equal(
    tableViewMatches(view, {
      ...state,
      sorting: [{ id: "name", desc: false }],
    }),
    false,
  );
  assert.equal(
    tableViewMatches(view, { ...state, column_order: ["name", "tags"] }),
    false,
  );
  assert.equal(
    tableViewMatches(view, { ...state, visibility: { note: true } }),
    false,
  );
});

test("saving under a known name replaces that view and keeps its id", () => {
  const first = captureTableView("a", "Work", state);
  const views = upsertTableView([], first);
  const replaced = upsertTableView(
    views,
    captureTableView("b", "work", { ...state, query: "new" }),
  );
  assert.equal(replaced.length, 1);
  assert.equal(replaced[0].id, "a");
  assert.equal(replaced[0].query, "new");
  assert.equal(findTableViewByName(replaced, " WORK ")?.id, "a");
  assert.equal(findTableViewByName(replaced, "  "), undefined);
  const full = Array.from({ length: TABLE_VIEW_LIMIT }, (_, i) =>
    captureTableView(`v${i}`, `View ${i}`, state),
  );
  assert.equal(
    upsertTableView(full, captureTableView("n", "New", state)),
    null,
  );
  assert.equal(
    upsertTableView(full, captureTableView("n", "View 3", state))?.length,
    TABLE_VIEW_LIMIT,
  );
});

test("filters the table no longer offers are dropped", () => {
  assert.deepEqual(
    pruneTableViewFilters(
      { tag: ["gone", "work"], proxy: ["p1"], old: ["x"] },
      [
        { id: "tag", options: [{ value: "work" }, { value: "" }] },
        { id: "proxy", options: [{ value: "p2" }] },
      ],
    ),
    { tag: ["work"] },
  );
});

test("columns the saved order does not know take their place by their neighbour", () => {
  assert.deepEqual(
    movableColumnOrder(
      ["name", "tags", "note", "dns"],
      ["dns", "name", "gone", "dns"],
    ),
    ["dns", "name", "tags", "note"],
  );
  assert.deepEqual(movableColumnOrder(["name", "tags"], []), ["name", "tags"]);
});

test("fixed columns keep their slots in the full order", () => {
  assert.deepEqual(
    orderTableColumns(
      ["select", "name", "tags", "note", "actions"],
      ["name", "tags", "note", "missing"],
      ["note", "name"],
    ),
    ["select", "note", "name", "tags", "actions"],
  );
});

test("a column moves past the next listed column and stops at the ends", () => {
  const listed = new Set(["name", "tags", "dns"]);
  const order = ["name", "created_at", "tags", "dns"];
  assert.deepEqual(moveTableColumn(order, "name", 1, listed), [
    "created_at",
    "tags",
    "name",
    "dns",
  ]);
  assert.deepEqual(moveTableColumn(order, "dns", -1, listed), [
    "name",
    "created_at",
    "dns",
    "tags",
  ]);
  assert.equal(moveTableColumn(order, "name", -1, listed), order);
  assert.equal(moveTableColumn(order, "dns", 1, listed), order);
  assert.equal(moveTableColumn(order, "missing", 1, listed), order);
});

const ids = (rows) => rows.map((row) => row.id);
const rowsOf = (...list) => list.map((id) => ({ id }));

test("rows follow the dragged order; new rows go last in the order they came", () => {
  assert.deepEqual(
    ids(
      orderRows(rowsOf("a", "b", "new1", "c", "new2"), ["c", "gone", "a", "b"]),
    ),
    ["c", "a", "b", "new1", "new2"],
  );
  assert.deepEqual(ids(orderRows(rowsOf("b", "a"), [])), ["b", "a"]);
});

test("a move puts the block in the gap and drops deleted rows", () => {
  const all = ["a", "b", "c", "d", "e"];
  const move = (moving, target, after, shown = all, order = all) =>
    moveRows({ order, all, shown, moving, target, after });
  assert.deepEqual(move(["d"], "b", false), ["a", "d", "b", "c", "e"]);
  assert.deepEqual(move(["a"], "c", true), ["b", "c", "a", "d", "e"]);
  // A selection travels as one block in its own order.
  assert.deepEqual(move(["e", "b"], "a", false), ["b", "e", "a", "c", "d"]);
  // A deleted row leaves the order; a new one is placed last.
  assert.deepEqual(
    moveRows({
      order: ["x", "a", "b"],
      all: ["b", "a", "c"],
      shown: ["a", "b", "c"],
      moving: ["c"],
      target: "a",
      after: false,
    }),
    ["c", "a", "b"],
  );
  // A target that is itself moving changes nothing.
  assert.deepEqual(move(["b"], "b", true), all);
});

test("rows a filter hides keep their places, and a column sort becomes the order", () => {
  const all = ["a", "b", "c", "d", "e"];
  // Only b, d and e are on screen: d goes before b, a and c stay put.
  assert.deepEqual(
    moveRows({
      order: all,
      all,
      shown: ["b", "d", "e"],
      moving: ["d"],
      target: "b",
      after: false,
    }),
    ["a", "d", "c", "b", "e"],
  );
  // Sorted by a column (e, d, c, b, a on screen), a drop keeps what is seen.
  assert.deepEqual(
    moveRows({
      order: all,
      all,
      shown: ["e", "d", "c", "b", "a"],
      moving: ["a"],
      target: "e",
      after: true,
    }),
    ["e", "a", "d", "c", "b"],
  );
  assert.equal(
    moveRows({
      order: [],
      all: Array.from({ length: ROW_ORDER_LIMIT + 5 }, (_, i) => `r${i}`),
      shown: [],
      moving: [],
      target: "r0",
      after: false,
    }).length,
    ROW_ORDER_LIMIT,
  );
});

test("a keyboard step goes past the nearest row outside the moving block", () => {
  const shown = ["a", "b", "c", "d"];
  assert.deepEqual(stepRows(shown, ["c"], -1), { target: "b", after: false });
  assert.deepEqual(stepRows(shown, ["b"], 1), { target: "c", after: true });
  assert.deepEqual(stepRows(shown, ["b", "c"], 1), {
    target: "d",
    after: true,
  });
  assert.equal(stepRows(shown, ["a"], -1), null);
  assert.equal(stepRows(shown, ["d"], 1), null);
  assert.equal(stepRows(shown, ["z"], 1), null);
});
