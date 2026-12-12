import assert from "node:assert/strict";
import test from "node:test";
import {
  allMarks,
  applyDownload,
  applySyncProgress,
  applySyncStatus,
  attentionState,
  dropStale,
  iconPayload,
  LONG_SYNC_MS,
  nextAttention,
  STALE_TRANSFER_MS,
  seeMarks,
  settleSyncProblem,
  targetPage,
  transferProgress,
  waitKeys,
} from "./app-attention.ts";

const NONE = {
  agentRequests: [],
  agentWaits: [],
  syncProblem: null,
  browserQuits: [],
};

function wait(key, at) {
  return {
    key,
    kind: "question",
    profileId: "p1",
    batchId: "b1",
    chatId: null,
    routineId: null,
    title: "Run",
    text: "Which one?",
    subject: null,
    at,
  };
}

test("nothing to say gives an empty icon", () => {
  const state = attentionState(NONE, new Set());
  assert.deepEqual(state, { count: 0, marks: [], target: null });
  assert.deepEqual(iconPayload(state, null, true), {
    count: 0,
    mark: false,
    progress: null,
    attention: false,
  });
});

test("agent requests and agent waits are counted together", () => {
  const signals = {
    ...NONE,
    agentRequests: [4, 7],
    agentWaits: [wait("w2", 20), wait("w1", 10)],
  };
  const state = attentionState(signals, new Set());
  assert.equal(state.count, 4);
  assert.deepEqual(state.target, { kind: "agentConsole" });
  assert.deepEqual(waitKeys(signals), [
    "request:4",
    "request:7",
    "wait:w2",
    "wait:w1",
  ]);
});

test("without agent requests the oldest wait is the target", () => {
  const state = attentionState(
    { ...NONE, agentWaits: [wait("w2", 20), wait("w1", 10)] },
    new Set(),
  );
  assert.equal(state.target.kind, "agentWait");
  assert.equal(state.target.wait.key, "w1");
  assert.equal(targetPage(state.target), "agent");
});

test("a stopped sync and a quit browser are marks with their pages", () => {
  const signals = {
    ...NONE,
    syncProblem: "SYNC_AUTH_FAILED",
    browserQuits: [{ profileId: "p9", at: 50 }],
  };
  assert.deepEqual(allMarks(signals), [
    { key: "sync:SYNC_AUTH_FAILED", kind: "syncStopped", page: "account" },
    { key: "quit:p9:50", kind: "browserQuit", page: "profiles" },
  ]);
  const state = attentionState(signals, new Set());
  assert.equal(state.count, 0);
  assert.deepEqual(state.target, { kind: "page", page: "profiles" });
  assert.equal(iconPayload(state, null, false).mark, true);
});

test("a mark clears when the person looks at its page", () => {
  const signals = { ...NONE, syncProblem: "SYNC_AUTH_FAILED" };
  const marks = allMarks(signals);
  // Another page, or the right page behind another window, sees nothing.
  assert.equal(seeMarks(new Set(), marks, "profiles", true).size, 0);
  assert.equal(seeMarks(new Set(), marks, "account", false).size, 0);
  const seen = seeMarks(new Set(), marks, "account", true);
  assert.deepEqual([...seen], ["sync:SYNC_AUTH_FAILED"]);
  assert.deepEqual(attentionState(signals, seen).marks, []);
  // Seen stays seen on other pages while the problem lasts.
  assert.deepEqual(
    [...seeMarks(seen, marks, "profiles", false)],
    ["sync:SYNC_AUTH_FAILED"],
  );
});

test("a problem that ends and comes back marks again", () => {
  const failing = allMarks({ ...NONE, syncProblem: "SYNC_AUTH_FAILED" });
  let seen = seeMarks(new Set(), failing, "account", true);
  seen = seeMarks(seen, allMarks(NONE), "profiles", true);
  assert.equal(seen.size, 0);
  assert.equal(
    attentionState({ ...NONE, syncProblem: "SYNC_AUTH_FAILED" }, seen).marks
      .length,
    1,
  );
});

test("agent waits stay counted on their page until handled", () => {
  const signals = { ...NONE, agentRequests: [1] };
  const seen = seeMarks(new Set(), allMarks(signals), "agent", true);
  assert.equal(attentionState(signals, seen).count, 1);
});

test("sync problem stands through passes and ends with a clean one", () => {
  let problem = settleSyncProblem(null, {
    state: "error",
    code: "SYNC_AUTH_FAILED",
  });
  assert.equal(problem, "SYNC_AUTH_FAILED");
  problem = settleSyncProblem(problem, { state: "syncing" });
  assert.equal(problem, "SYNC_AUTH_FAILED");
  problem = settleSyncProblem(problem, { state: "offline", code: "OFFLINE" });
  assert.equal(problem, "SYNC_AUTH_FAILED");
  assert.equal(settleSyncProblem(problem, { state: "idle" }), null);
  assert.equal(settleSyncProblem(problem, null), null);
  assert.equal(settleSyncProblem(null, { state: "offline" }), null);
  assert.equal(settleSyncProblem(null, { state: "error" }), "SYNC_FAILED");
});

test("attention starts with a new wait behind the window, ends in front", () => {
  let state = { attention: false, known: new Set() };
  state = nextAttention(state, ["request:1"], true);
  assert.equal(state.attention, false);
  // Known waits never ask again; a new one does.
  state = nextAttention(state, ["request:1"], false);
  assert.equal(state.attention, false);
  state = nextAttention(state, ["request:1", "wait:a"], false);
  assert.equal(state.attention, true);
  state = nextAttention(state, ["wait:a"], false);
  assert.equal(state.attention, true);
  state = nextAttention(state, ["wait:a"], true);
  assert.equal(state.attention, false);
});

test("attention is not asked once nothing waits", () => {
  const state = attentionState(NONE, new Set());
  assert.equal(iconPayload(state, null, true).attention, false);
});

test("a download shows its bytes, then unknown while it unpacks", () => {
  const event = {
    browser: "wayfern",
    version: "1.0",
    downloaded_bytes: 25,
    total_bytes: 100,
    stage: "downloading",
  };
  let transfers = applyDownload([], event, 1000);
  assert.deepEqual(transferProgress(transfers, 1000), {
    kind: "percent",
    value: 25,
  });
  transfers = applyDownload(transfers, { ...event, stage: "extracting" }, 2000);
  assert.equal(transfers.length, 1);
  assert.equal(transfers[0].startedAt, 1000);
  assert.deepEqual(transferProgress(transfers, 2000), { kind: "unknown" });
  for (const stage of ["completed", "cancelled", "error"]) {
    assert.deepEqual(applyDownload(transfers, { ...event, stage }, 3000), []);
  }
});

test("a download without a size has an unknown share", () => {
  const transfers = applyDownload(
    [],
    {
      browser: "wayfern",
      version: "1.0",
      downloaded_bytes: 25,
      stage: "downloading",
    },
    0,
  );
  assert.deepEqual(transferProgress(transfers, 0), { kind: "unknown" });
});

test("a short sync never reaches the icon; a long one does", () => {
  let transfers = applySyncProgress(
    [],
    { profile_id: "p1", phase: "started", total_bytes: 200 },
    0,
  );
  transfers = applySyncProgress(
    transfers,
    {
      profile_id: "p1",
      phase: "uploading",
      completed_bytes: 50,
      total_bytes: 200,
    },
    500,
  );
  assert.equal(transferProgress(transfers, LONG_SYNC_MS - 1), null);
  assert.deepEqual(transferProgress(transfers, LONG_SYNC_MS), {
    kind: "percent",
    value: 25,
  });
  assert.equal(
    applySyncStatus(transfers, { profile_id: "p1", status: "syncing" }),
    transfers,
  );
  assert.deepEqual(
    applySyncStatus(transfers, { profile_id: "p1", status: "synced" }),
    [],
  );
  assert.equal(
    applySyncStatus(transfers, { profile_id: "p2", status: "error" }).length,
    1,
  );
});

test("downloads and syncs share one bar by bytes", () => {
  let transfers = applyDownload(
    [],
    {
      browser: "wayfern",
      version: "1.0",
      downloaded_bytes: 100,
      total_bytes: 100,
      stage: "downloading",
    },
    0,
  );
  transfers = applySyncProgress(
    transfers,
    {
      profile_id: "p1",
      phase: "downloading",
      completed_bytes: 0,
      total_bytes: 300,
    },
    0,
  );
  assert.deepEqual(transferProgress(transfers, LONG_SYNC_MS), {
    kind: "percent",
    value: 25,
  });
});

test("a transfer with no news leaves the bar", () => {
  const transfers = applyDownload(
    [],
    {
      browser: "wayfern",
      version: "1.0",
      downloaded_bytes: 1,
      total_bytes: 2,
      stage: "downloading",
    },
    0,
  );
  assert.equal(transferProgress(transfers, STALE_TRANSFER_MS), null);
  assert.deepEqual(dropStale(transfers, STALE_TRANSFER_MS), []);
  assert.equal(dropStale(transfers, STALE_TRANSFER_MS - 1).length, 1);
});
