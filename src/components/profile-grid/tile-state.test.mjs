import assert from "node:assert/strict";
import { test } from "node:test";
import { canOpen, hasPicture, tileState } from "./tile-state.ts";

const quiet = {
  isLaunching: false,
  isStopping: false,
  isRunning: false,
  isRunningRemotely: false,
  isPendingRemotePull: false,
  isLockedByAnother: false,
  isOnOtherDevice: false,
  isCrossOs: false,
  asks: false,
  failed: false,
};
const state = (now) => tileState({ ...quiet, ...now });

test("each state has one tile", () => {
  assert.equal(state({}), "stopped");
  assert.equal(state({ isLaunching: true }), "starting");
  assert.equal(state({ isRunning: true }), "running");
  assert.equal(state({ isRunning: true, isStopping: true }), "stopping");
  assert.equal(state({ isRunning: true, asks: true }), "asks");
  assert.equal(state({ isRunning: true, isRunningRemotely: true }), "cloud");
  assert.equal(state({ isPendingRemotePull: true }), "returning");
  assert.equal(state({ isLockedByAnother: true }), "taken");
  assert.equal(state({ isOnOtherDevice: true }), "elsewhere");
  assert.equal(state({ isCrossOs: true }), "foreign");
  assert.equal(state({ failed: true }), "failed");
});

test("a launch covers the error of the last one", () => {
  assert.equal(state({ failed: true, isLaunching: true }), "starting");
});

test("a profile that somebody uses is taken, whatever failed before", () => {
  assert.equal(state({ failed: true, isLockedByAnother: true }), "taken");
  // The person's own cloud session holds the lock too, and stays theirs.
  assert.equal(
    state({
      isLockedByAnother: true,
      isRunning: true,
      isRunningRemotely: true,
    }),
    "cloud",
  );
});

test("an old question of an agent does not mark a stopped profile", () => {
  assert.equal(state({ asks: true }), "stopped");
});

test("only a profile with a window has a picture", () => {
  assert.deepEqual(
    ["running", "asks", "cloud", "starting", "stopping", "stopped"].map(
      hasPicture,
    ),
    [true, true, true, false, true, false],
  );
  assert.equal(canOpen("running"), true);
  assert.equal(canOpen("stopping"), false);
});
