import assert from "node:assert/strict";
import test from "node:test";
import {
  COMBO_WINDOW,
  createGame,
  DISGUISE_SECONDS,
  DODGE_POINTS,
  EAT_POINTS,
  FIRST_TRACKER_AT,
  movePlayer,
  multiplier,
  PLAYER_MAX_SPEED,
  PLAYER_RADIUS,
  resizeGame,
  SCAN_WARNING,
  SPRINKLE_POINTS,
  sprinkleTarget,
  stepGame,
  TRACKER_WARNING,
} from "./donut-game.ts";

const DT = 1 / 60;

function game(overrides = {}) {
  const state = createGame({ width: 1200, height: 800, seed: 7 });
  // Nothing comes unless a test asks for it.
  state.nextTrackerAt = Number.POSITIVE_INFINITY;
  state.nextGlassesAt = Number.POSITIVE_INFINITY;
  state.nextScanAt = Number.POSITIVE_INFINITY;
  state.nextSprinkleAt = Number.POSITIVE_INFINITY;
  return Object.assign(state, overrides);
}

function run(state, seconds, target = state.player) {
  const events = [];
  for (let t = 0; t < seconds; t += DT) {
    events.push(...stepGame(state, { x: target.x, y: target.y }, DT));
  }
  return events;
}

function sprinkle(state, x, y) {
  state.sprinkles.push({
    id: state.nextId++,
    x,
    y,
    vx: 0,
    vy: 0,
    kind: 0,
    angle: 0,
    spin: 0,
    age: 0,
  });
}

test("the multiplier steps up every three scores and stops at 8", () => {
  assert.deepEqual(
    [0, 1, 2, 3, 4, 6, 7, 21, 22, 99].map(multiplier),
    [1, 1, 1, 1, 2, 2, 3, 7, 8, 8],
  );
});

test("the donut settles on its target, inside the window, never too fast", () => {
  const state = game();
  let fastest = 0;
  for (let t = 0; t < 2; t += DT) {
    movePlayer(state, { x: 5000, y: -300 }, DT);
    fastest = Math.max(fastest, Math.hypot(state.player.vx, state.player.vy));
  }
  assert.ok(fastest <= PLAYER_MAX_SPEED + 1e-6);
  assert.equal(state.player.x, state.width - PLAYER_RADIUS);
  assert.equal(state.player.y, PLAYER_RADIUS);

  for (let t = 0; t < 3; t += DT) movePlayer(state, { x: 400, y: 300 }, DT);
  assert.ok(Math.hypot(state.player.x - 400, state.player.y - 300) < 1);
});

test("sprinkles pop in one at a time up to the target count", () => {
  const state = game({ nextSprinkleAt: 0 });
  run(state, 0.05);
  assert.equal(state.sprinkles.length, 1);
  run(state, 2);
  assert.equal(state.sprinkles.length, sprinkleTarget(state.time));
  for (const s of state.sprinkles) {
    assert.ok(Math.hypot(s.x - state.player.x, s.y - state.player.y) >= 150);
  }
});

test("a streak multiplies points and ends when its window runs out", () => {
  const state = game();
  const { x, y } = state.player;
  const scores = [];
  for (let i = 0; i < 4; i += 1) {
    sprinkle(state, x + 20, y);
    const [event] = run(state, DT);
    assert.equal(event.kind, "collect");
    scores.push(event.points);
  }
  assert.deepEqual(scores, [
    SPRINKLE_POINTS,
    SPRINKLE_POINTS,
    SPRINKLE_POINTS,
    SPRINKLE_POINTS * 2,
  ]);
  assert.equal(state.score, SPRINKLE_POINTS * 5);

  const later = run(state, COMBO_WINDOW + 0.1);
  assert.deepEqual(later, [{ kind: "streakLost", combo: 4 }]);
  assert.equal(state.combo, 0);
});

test("a sprinkle close by is pulled in", () => {
  const state = game();
  sprinkle(state, state.player.x + PLAYER_RADIUS + 80, state.player.y);
  const events = run(state, 0.5);
  assert.equal(events[0]?.kind, "collect");
  assert.equal(state.sprinkles.length, 0);
});

test("a tracker is announced at the edge, comes in, and catches the donut", () => {
  const state = game({ nextTrackerAt: FIRST_TRACKER_AT });
  const events = run(state, FIRST_TRACKER_AT + DT);
  assert.equal(events.at(-1).kind, "warning");
  assert.equal(state.warnings.length, 1);
  const warning = state.warnings[0];
  assert.ok(
    Math.hypot(warning.x - state.player.x, warning.y - state.player.y) >= 280,
  );

  const entered = run(state, TRACKER_WARNING);
  assert.equal(entered[0].kind, "enter");
  assert.equal(state.trackers.length, 1);

  state.nextTrackerAt = Number.POSITIVE_INFINITY;
  const caught = run(state, 8);
  assert.equal(caught.at(-1).kind, "caught");
  assert.equal(caught.at(-1).by, "tracker");
  assert.equal(state.caughtBy, "tracker");
  // After the catch, nothing scores or spawns.
  assert.deepEqual(run(state, 1), []);
});

test("undercover, the donut eats a tracker it touches", () => {
  const state = game();
  state.player.disguise = DISGUISE_SECONDS;
  state.trackers.push({
    id: 99,
    x: state.player.x + 20,
    y: state.player.y,
    vx: 0,
    vy: 0,
    age: 1,
    patience: 10,
    look: 0,
    wander: 0,
    lost: false,
  });
  const [event] = run(state, DT);
  assert.equal(event.kind, "eat");
  assert.equal(event.points, EAT_POINTS);
  assert.equal(state.trackers.length, 0);
  assert.equal(state.caughtBy, null);
});

test("glasses put the donut undercover until the disguise runs out", () => {
  const state = game();
  state.glasses = { x: state.player.x + 10, y: state.player.y, age: 0 };
  const [event] = run(state, DT);
  assert.equal(event.kind, "glasses");
  assert.equal(state.player.disguise, DISGUISE_SECONDS);
  const later = run(state, DISGUISE_SECONDS + 0.1);
  assert.deepEqual(later, [{ kind: "exposed" }]);
});

function scanOver(state, hiddenAt) {
  state.nextScanAt = 0;
  const events = run(state, DT, hiddenAt);
  assert.equal(events[0].kind, "scanWarning");
  return state.scan;
}

test("a scan misses the donut in its blind spot and pays for the dodge", () => {
  const state = game();
  state.seed = 3;
  const scan = scanOver(state, state.player);
  const middle = (scan.gapFrom + scan.gapTo) / 2;
  const spot =
    scan.axis === "x"
      ? { x: state.player.x, y: middle }
      : { x: middle, y: state.player.y };
  const events = run(state, SCAN_WARNING + 2, spot);
  assert.ok(events.some((e) => e.kind === "scanSweep"));
  const dodge = events.find((e) => e.kind === "dodge");
  assert.equal(dodge?.points, DODGE_POINTS);
  assert.equal(state.caughtBy, null);
  assert.equal(state.scan, null);
});

test("a scan catches the donut outside its blind spot, unless undercover", () => {
  for (const undercover of [false, true]) {
    const state = game();
    const scan = scanOver(state, state.player);
    const away = scan.gapFrom > 200 ? 60 : scan.gapTo + 150;
    const spot =
      scan.axis === "x"
        ? { x: state.player.x, y: away }
        : { x: away, y: state.player.y };
    if (undercover) state.player.disguise = 60;
    run(state, SCAN_WARNING + 2, spot);
    assert.equal(state.caughtBy, undercover ? null : "scan");
  }
});

test("the same seed plays the same game", () => {
  const play = () => {
    const state = createGame({ width: 1000, height: 700, seed: 42 });
    const log = [];
    for (let i = 0; i < 60 * 40; i += 1) {
      const t = i * DT;
      const target = {
        x: 500 + Math.cos(t) * 300,
        y: 350 + Math.sin(t * 1.3) * 250,
      };
      for (const event of stepGame(state, target, DT)) log.push(event.kind);
    }
    return { log, score: state.score, caughtBy: state.caughtBy };
  };
  assert.deepEqual(play(), play());
});

test("a smaller window pulls everything inside it", () => {
  const state = game();
  state.player.x = 1150;
  sprinkle(state, 1100, 700);
  resizeGame(state, 600, 400);
  assert.equal(state.player.x, 600 - PLAYER_RADIUS);
  assert.ok(state.sprinkles[0].x <= 600 && state.sprinkles[0].y <= 400);
});
