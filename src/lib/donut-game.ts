/**
 * The game behind the rail logo: the donut eats sprinkles, slips past
 * tracking cookies and keeps out of fingerprint scans. A pair of glasses puts
 * it undercover for a few seconds, and then it eats the trackers. Pure state
 * and math in viewport pixels and seconds, so node tests run it;
 * `components/donut-game` draws it.
 *
 * Screen axes: +x right, +y down.
 */

export const PLAYER_RADIUS = 22;
export const TRACKER_RADIUS = 17;
export const GLASSES_RADIUS = 18;
/** Kinds of sprinkle: one for each color the renderer has. */
export const SPRINKLE_KINDS = 7;
export const SPRINKLE_POINTS = 10;
export const EAT_POINTS = 50;
export const DODGE_POINTS = 25;
/** Seconds after a score in which the next one keeps the streak. */
export const COMBO_WINDOW = 2.5;
export const DISGUISE_SECONDS = 5.5;
export const GLASSES_LIFE = 7;
/** Seconds a tracker is announced at the edge before it comes in. */
export const TRACKER_WARNING = 0.9;
export const SCAN_WARNING = 1.3;
/** Seconds a scan line takes to cross the window. */
export const SCAN_SWEEP = 1.5;
export const FIRST_TRACKER_AT = 2.2;
export const FIRST_GLASSES_AT = 13;
export const FIRST_SCAN_AT = 24;
export const PLAYER_MAX_SPEED = 980;
/** Seconds a tracker shrinks away before it gives up. */
export const GIVE_UP_FADE = 0.6;

const FOLLOW = 150;
const FOLLOW_DAMPING = 2 * Math.sqrt(FOLLOW) * 0.82;
const SUBSTEP = 1 / 120;
const MAGNET_RANGE = 96;
const SPRINKLE_REACH = 12;
/** Contact counts at this share of the touching distance: a graze is a miss. */
const HIT_SHARE = 0.78;
const MARGIN = 36;
const SPRINKLE_POP_INTERVAL = 0.14;
const SPRINKLE_REFILL_DELAY = 0.5;

export interface Vec {
  x: number;
  y: number;
}

export interface Player {
  x: number;
  y: number;
  vx: number;
  vy: number;
  /** Radians: it rolls the way it travels. */
  angle: number;
  /** Seconds of disguise left. */
  disguise: number;
}

export interface Sprinkle {
  id: number;
  x: number;
  y: number;
  vx: number;
  vy: number;
  /** 0 to `SPRINKLE_KINDS - 1`: which color it wears. */
  kind: number;
  angle: number;
  spin: number;
  age: number;
}

export interface Tracker {
  id: number;
  x: number;
  y: number;
  vx: number;
  vy: number;
  age: number;
  /** Seconds it hunts before it gives up. */
  patience: number;
  /** Where its eye looks, radians. */
  look: number;
  /** Its heading while it has lost the donut. */
  wander: number;
  /** The donut is undercover: it cannot see it. */
  lost: boolean;
}

/** A tracker about to come in at this point of the edge. */
export interface TrackerWarning {
  id: number;
  x: number;
  y: number;
  /** Inward normal of the edge. */
  nx: number;
  ny: number;
  /** Seconds until it comes in. */
  left: number;
}

/**
 * A line that crosses the window and catches the donut unless it is in the
 * line's blind spot. Axis "x": a vertical line that travels along x, with a
 * blind spot from `gapFrom` to `gapTo` in y. Axis "y": the other way.
 */
export interface Scan {
  id: number;
  axis: "x" | "y";
  dir: 1 | -1;
  /** Seconds of warning left; then it sweeps. */
  warn: number;
  /** Where the line is along its axis. */
  at: number;
  gapFrom: number;
  gapTo: number;
  /** It has crossed the donut. */
  passed: boolean;
}

export interface Glasses {
  x: number;
  y: number;
  age: number;
}

export type CaughtBy = "tracker" | "scan";

export interface GameState {
  width: number;
  height: number;
  /** Seconds played. */
  time: number;
  score: number;
  /** Scores in the current streak. */
  combo: number;
  /** Seconds the streak has left. */
  comboLeft: number;
  collected: number;
  eaten: number;
  dodged: number;
  player: Player;
  sprinkles: Sprinkle[];
  trackers: Tracker[];
  warnings: TrackerWarning[];
  scan: Scan | null;
  glasses: Glasses | null;
  nextSprinkleAt: number;
  nextTrackerAt: number;
  nextGlassesAt: number;
  nextScanAt: number;
  nextId: number;
  seed: number;
  caughtBy: CaughtBy | null;
}

export type GameEvent =
  | {
      kind: "collect";
      x: number;
      y: number;
      sprinkle: number;
      points: number;
      multiplier: number;
    }
  | { kind: "eat"; x: number; y: number; points: number; multiplier: number }
  | { kind: "dodge"; x: number; y: number; points: number; multiplier: number }
  | { kind: "glasses"; x: number; y: number }
  | { kind: "glassesGone"; x: number; y: number }
  | { kind: "exposed" }
  | { kind: "warning"; x: number; y: number }
  | { kind: "enter"; x: number; y: number }
  | { kind: "giveUp"; x: number; y: number }
  | { kind: "scanWarning" }
  | { kind: "scanSweep" }
  | { kind: "streakLost"; combo: number }
  | { kind: "caught"; x: number; y: number; by: CaughtBy };

/** Deterministic, so a seed replays a game. */
export function random(state: { seed: number }): number {
  state.seed = (state.seed + 0x6d2b79f5) | 0;
  let t = state.seed;
  t = Math.imul(t ^ (t >>> 15), t | 1);
  t ^= t + Math.imul(t ^ (t >>> 7), t | 61);
  return ((t ^ (t >>> 14)) >>> 0) / 4294967296;
}

/** The streak's multiplier: one step up every three scores, at most 8. */
export function multiplier(combo: number): number {
  return combo <= 0 ? 1 : Math.min(8, 1 + Math.floor((combo - 1) / 3));
}

/** 0 at the start, 1 after two and a half minutes. */
export function difficulty(time: number): number {
  return Math.min(1, Math.max(0, time / 150));
}

export function trackerSpeed(time: number): number {
  return 150 + 175 * difficulty(time);
}

export function maxTrackers(time: number): number {
  return Math.min(7, 1 + Math.floor(time / 15));
}

export function sprinkleTarget(time: number): number {
  return Math.min(7, 4 + Math.floor(time / 25));
}

/** Width of a scan's blind spot. */
export function scanGap(time: number): number {
  return PLAYER_RADIUS * 2 * (3.6 - difficulty(time));
}

export function createGame({
  width,
  height,
  seed,
  x = width / 2,
  y = height / 2,
}: {
  width: number;
  height: number;
  seed: number;
  x?: number;
  y?: number;
}): GameState {
  return {
    width,
    height,
    time: 0,
    score: 0,
    combo: 0,
    comboLeft: 0,
    collected: 0,
    eaten: 0,
    dodged: 0,
    player: { x, y, vx: 0, vy: 0, angle: 0, disguise: 0 },
    sprinkles: [],
    trackers: [],
    warnings: [],
    scan: null,
    glasses: null,
    nextSprinkleAt: 0.2,
    nextTrackerAt: FIRST_TRACKER_AT,
    nextGlassesAt: FIRST_GLASSES_AT,
    nextScanAt: FIRST_SCAN_AT,
    nextId: 1,
    seed,
    caughtBy: null,
  };
}

/** The window changed size: everything stays inside it. */
export function resizeGame(state: GameState, width: number, height: number) {
  state.width = width;
  state.height = height;
  const keep = (point: Vec, margin: number) => {
    point.x = clamp(point.x, margin, Math.max(margin, width - margin));
    point.y = clamp(point.y, margin, Math.max(margin, height - margin));
  };
  keep(state.player, PLAYER_RADIUS);
  for (const sprinkle of state.sprinkles) keep(sprinkle, MARGIN);
  if (state.glasses) keep(state.glasses, MARGIN);
}

/**
 * The donut follows `target` on a spring, a little loose so it overshoots
 * a quick move, and never faster than `PLAYER_MAX_SPEED`.
 */
export function movePlayer(
  state: Pick<GameState, "player" | "width" | "height">,
  target: Vec,
  dt: number,
) {
  const player = state.player;
  const r = PLAYER_RADIUS;
  let left = dt;
  while (left > 1e-6) {
    const step = Math.min(SUBSTEP, left);
    left -= step;
    player.vx +=
      (FOLLOW * (target.x - player.x) - FOLLOW_DAMPING * player.vx) * step;
    player.vy +=
      (FOLLOW * (target.y - player.y) - FOLLOW_DAMPING * player.vy) * step;
    // Against a wall, the push into it is spent there, not in the speed cap.
    if (player.x <= r) player.vx = Math.max(0, player.vx);
    if (player.x >= state.width - r) player.vx = Math.min(0, player.vx);
    if (player.y <= r) player.vy = Math.max(0, player.vy);
    if (player.y >= state.height - r) player.vy = Math.min(0, player.vy);
    const speed = Math.hypot(player.vx, player.vy);
    if (speed > PLAYER_MAX_SPEED) {
      player.vx *= PLAYER_MAX_SPEED / speed;
      player.vy *= PLAYER_MAX_SPEED / speed;
    }
    player.x += player.vx * step;
    player.y += player.vy * step;
    if (player.x < r) {
      player.x = r;
      player.vx = Math.max(0, player.vx);
    } else if (player.x > state.width - r) {
      player.x = state.width - r;
      player.vx = Math.min(0, player.vx);
    }
    if (player.y < r) {
      player.y = r;
      player.vy = Math.max(0, player.vy);
    } else if (player.y > state.height - r) {
      player.y = state.height - r;
      player.vy = Math.min(0, player.vy);
    }
  }
  player.angle += (player.vx / r) * 0.35 * dt;
}

/** Advance the game by `dt` seconds with the donut chasing `target`. */
export function stepGame(
  state: GameState,
  target: Vec,
  dt: number,
): GameEvent[] {
  if (state.caughtBy) {
    windDown(state, dt);
    return [];
  }
  const events: GameEvent[] = [];
  state.time += dt;
  movePlayer(state, target, dt);
  const player = state.player;
  if (player.disguise > 0) {
    player.disguise = Math.max(0, player.disguise - dt);
    if (player.disguise === 0) events.push({ kind: "exposed" });
  }
  if (state.comboLeft > 0) {
    state.comboLeft -= dt;
    if (state.comboLeft <= 0) {
      state.comboLeft = 0;
      if (state.combo >= 3) {
        events.push({ kind: "streakLost", combo: state.combo });
      }
      state.combo = 0;
    }
  }
  stepSprinkles(state, dt, events);
  stepGlasses(state, dt, events);
  stepWarnings(state, dt, events);
  stepTrackers(state, dt, events);
  if (!state.caughtBy) stepScan(state, dt, events);
  return events;
}

/** After a catch, the world slows to a stop around the donut. */
function windDown(state: GameState, dt: number) {
  const player = state.player;
  const drag = Math.exp(-5 * dt);
  player.vx *= drag;
  player.vy *= drag;
  player.x += player.vx * dt;
  player.y += player.vy * dt;
  const trackerDrag = Math.exp(-3 * dt);
  for (const tracker of state.trackers) {
    tracker.vx *= trackerDrag;
    tracker.vy *= trackerDrag;
    tracker.x += tracker.vx * dt;
    tracker.y += tracker.vy * dt;
    tracker.look = Math.atan2(player.y - tracker.y, player.x - tracker.x);
  }
  for (const sprinkle of state.sprinkles) {
    sprinkle.age += dt;
    sprinkle.angle += sprinkle.spin * dt;
  }
  if (state.glasses) state.glasses.age += dt;
}

function award(state: GameState, base: number) {
  state.combo = state.comboLeft > 0 ? state.combo + 1 : 1;
  state.comboLeft = COMBO_WINDOW;
  const m = multiplier(state.combo);
  const points = base * m;
  state.score += points;
  return { points, multiplier: m };
}

/** A free spot at least `clear` from the donut, or null after a few tries. */
function openSpot(state: GameState, clear: number): Vec | null {
  const { player } = state;
  for (let i = 0; i < 14; i += 1) {
    const x = MARGIN + random(state) * Math.max(0, state.width - 2 * MARGIN);
    const y = MARGIN + random(state) * Math.max(0, state.height - 2 * MARGIN);
    if (Math.hypot(x - player.x, y - player.y) < clear) continue;
    if (state.sprinkles.some((s) => Math.hypot(x - s.x, y - s.y) < 64)) {
      continue;
    }
    if (state.trackers.some((t) => Math.hypot(x - t.x, y - t.y) < 70)) {
      continue;
    }
    const glasses = state.glasses;
    if (glasses && Math.hypot(x - glasses.x, y - glasses.y) < 80) continue;
    return { x, y };
  }
  return null;
}

function stepSprinkles(state: GameState, dt: number, events: GameEvent[]) {
  if (
    state.time >= state.nextSprinkleAt &&
    state.sprinkles.length < sprinkleTarget(state.time)
  ) {
    state.nextSprinkleAt = state.time + SPRINKLE_POP_INTERVAL;
    const spot = openSpot(state, 150);
    if (spot) {
      state.sprinkles.push({
        id: state.nextId++,
        ...spot,
        vx: 0,
        vy: 0,
        kind: Math.floor(random(state) * SPRINKLE_KINDS),
        angle: random(state) * Math.PI,
        spin: (random(state) - 0.5) * 3,
        age: 0,
      });
    }
  }
  const player = state.player;
  const reach = PLAYER_RADIUS + SPRINKLE_REACH;
  const range = PLAYER_RADIUS + MAGNET_RANGE;
  const drag = Math.exp(-8 * dt);
  state.sprinkles = state.sprinkles.filter((sprinkle) => {
    sprinkle.age += dt;
    sprinkle.angle += sprinkle.spin * dt;
    const dx = player.x - sprinkle.x;
    const dy = player.y - sprinkle.y;
    const distance = Math.hypot(dx, dy);
    if (distance < reach) {
      state.collected += 1;
      state.nextSprinkleAt = Math.max(
        state.nextSprinkleAt,
        state.time + SPRINKLE_REFILL_DELAY,
      );
      events.push({
        kind: "collect",
        x: sprinkle.x,
        y: sprinkle.y,
        sprinkle: sprinkle.kind,
        ...award(state, SPRINKLE_POINTS),
      });
      return false;
    }
    if (distance < range) {
      const pull = 1 - (distance - PLAYER_RADIUS) / MAGNET_RANGE;
      const speed = 200 + 1300 * pull * pull;
      sprinkle.vx = (dx / distance) * speed;
      sprinkle.vy = (dy / distance) * speed;
    } else {
      sprinkle.vx *= drag;
      sprinkle.vy *= drag;
    }
    sprinkle.x += sprinkle.vx * dt;
    sprinkle.y += sprinkle.vy * dt;
    return true;
  });
}

function stepGlasses(state: GameState, dt: number, events: GameEvent[]) {
  const player = state.player;
  if (!state.glasses && state.time >= state.nextGlassesAt) {
    const spot = openSpot(state, 220);
    if (spot) state.glasses = { ...spot, age: 0 };
    else state.nextGlassesAt = state.time + 1;
  }
  const glasses = state.glasses;
  if (!glasses) return;
  glasses.age += dt;
  if (
    Math.hypot(player.x - glasses.x, player.y - glasses.y) <
    PLAYER_RADIUS + GLASSES_RADIUS
  ) {
    player.disguise = DISGUISE_SECONDS;
    state.glasses = null;
    state.nextGlassesAt = state.time + 16 + random(state) * 8;
    events.push({ kind: "glasses", x: glasses.x, y: glasses.y });
  } else if (glasses.age > GLASSES_LIFE) {
    state.glasses = null;
    state.nextGlassesAt = state.time + 10 + random(state) * 6;
    events.push({ kind: "glassesGone", x: glasses.x, y: glasses.y });
  }
}

/** A point on a random edge, away from the donut, with the inward normal. */
function edgeSpot(state: GameState) {
  const { width, height, player } = state;
  let best = { x: 0, y: 0, nx: 1, ny: 0 };
  let bestDistance = -1;
  for (let i = 0; i < 6; i += 1) {
    const edge = Math.floor(random(state) * 4);
    const along = random(state);
    const spot =
      edge === 0
        ? { x: 0, y: lerp(60, height - 60, along), nx: 1, ny: 0 }
        : edge === 1
          ? { x: width, y: lerp(60, height - 60, along), nx: -1, ny: 0 }
          : edge === 2
            ? { x: lerp(60, width - 60, along), y: 0, nx: 0, ny: 1 }
            : { x: lerp(60, width - 60, along), y: height, nx: 0, ny: -1 };
    const distance = Math.hypot(spot.x - player.x, spot.y - player.y);
    if (distance >= 280) return spot;
    if (distance > bestDistance) {
      best = spot;
      bestDistance = distance;
    }
  }
  return best;
}

function stepWarnings(state: GameState, dt: number, events: GameEvent[]) {
  if (state.time >= state.nextTrackerAt) {
    const d = difficulty(state.time);
    state.nextTrackerAt = state.time + 3.4 - 2 * d + random(state) * 0.8;
    if (
      state.trackers.length + state.warnings.length <
      maxTrackers(state.time)
    ) {
      const spot = edgeSpot(state);
      state.warnings.push({
        id: state.nextId++,
        ...spot,
        left: TRACKER_WARNING,
      });
      events.push({ kind: "warning", x: spot.x, y: spot.y });
    }
  }
  const speed = trackerSpeed(state.time);
  state.warnings = state.warnings.filter((warning) => {
    warning.left -= dt;
    if (warning.left > 0) return true;
    const x = warning.x - warning.nx * TRACKER_RADIUS * 1.2;
    const y = warning.y - warning.ny * TRACKER_RADIUS * 1.2;
    state.trackers.push({
      id: warning.id,
      x,
      y,
      vx: warning.nx * speed,
      vy: warning.ny * speed,
      age: 0,
      patience: 9 + random(state) * 5,
      look: Math.atan2(warning.ny, warning.nx),
      wander: Math.atan2(warning.ny, warning.nx),
      lost: false,
    });
    events.push({ kind: "enter", x: warning.x, y: warning.y });
    return false;
  });
}

function stepTrackers(state: GameState, dt: number, events: GameEvent[]) {
  const player = state.player;
  const d = difficulty(state.time);
  const speed = trackerSpeed(state.time);
  const steer = Math.min(1, (2.1 + 1.3 * d) * dt);
  const undercover = player.disguise > 0;
  const trackers = state.trackers;
  const r = TRACKER_RADIUS;

  for (let i = 0; i < trackers.length; i += 1) {
    const tracker = trackers[i];
    tracker.age += dt;
    tracker.lost = undercover;
    let wantX: number;
    let wantY: number;
    if (undercover) {
      tracker.wander += (random(state) - 0.5) * 6 * dt;
      wantX = Math.cos(tracker.wander) * speed * 0.4;
      wantY = Math.sin(tracker.wander) * speed * 0.4;
      tracker.look += 5 * dt;
    } else {
      const distance = Math.hypot(player.x - tracker.x, player.y - tracker.y);
      const lead = Math.min(0.4, distance / 1000);
      const aimX = player.x + player.vx * lead - tracker.x;
      const aimY = player.y + player.vy * lead - tracker.y;
      const aim = Math.hypot(aimX, aimY) || 1;
      wantX = (aimX / aim) * speed;
      wantY = (aimY / aim) * speed;
      tracker.look = Math.atan2(player.y - tracker.y, player.x - tracker.x);
    }
    tracker.vx += (wantX - tracker.vx) * steer;
    tracker.vy += (wantY - tracker.vy) * steer;
    for (let j = i + 1; j < trackers.length; j += 1) {
      const other = trackers[j];
      const dx = tracker.x - other.x;
      const dy = tracker.y - other.y;
      const apart = Math.hypot(dx, dy) || 1;
      if (apart < r * 2.3) {
        const push = (r * 2.3 - apart) * 8;
        tracker.vx += (dx / apart) * push;
        tracker.vy += (dy / apart) * push;
        other.vx -= (dx / apart) * push;
        other.vy -= (dy / apart) * push;
      }
    }
  }

  const reach = (PLAYER_RADIUS + r) * HIT_SHARE;
  const kept: Tracker[] = [];
  for (const tracker of trackers) {
    tracker.x += tracker.vx * dt;
    tracker.y += tracker.vy * dt;
    if (tracker.age > 0.5) {
      if (tracker.x < r || tracker.x > state.width - r) {
        tracker.x = clamp(tracker.x, r, state.width - r);
        tracker.vx = -tracker.vx;
        tracker.wander = Math.atan2(tracker.vy, tracker.vx);
      }
      if (tracker.y < r || tracker.y > state.height - r) {
        tracker.y = clamp(tracker.y, r, state.height - r);
        tracker.vy = -tracker.vy;
        tracker.wander = Math.atan2(tracker.vy, tracker.vx);
      }
    }
    if (
      !state.caughtBy &&
      Math.hypot(player.x - tracker.x, player.y - tracker.y) < reach
    ) {
      if (undercover) {
        state.eaten += 1;
        events.push({
          kind: "eat",
          x: tracker.x,
          y: tracker.y,
          ...award(state, EAT_POINTS),
        });
        continue;
      }
      state.caughtBy = "tracker";
      events.push({ kind: "caught", x: player.x, y: player.y, by: "tracker" });
    }
    if (!state.caughtBy && tracker.age > tracker.patience) {
      events.push({ kind: "giveUp", x: tracker.x, y: tracker.y });
      continue;
    }
    kept.push(tracker);
  }
  state.trackers = kept;
}

function stepScan(state: GameState, dt: number, events: GameEvent[]) {
  const player = state.player;
  if (!state.scan && state.time >= state.nextScanAt) {
    const axis = random(state) < 0.5 ? "x" : "y";
    const dir = random(state) < 0.5 ? 1 : -1;
    const across = axis === "x" ? state.height : state.width;
    const along = axis === "x" ? state.width : state.height;
    const gap = Math.min(scanGap(state.time), across * 0.5);
    const from =
      MARGIN + random(state) * Math.max(0, across - 2 * MARGIN - gap);
    state.scan = {
      id: state.nextId++,
      axis,
      dir,
      warn: SCAN_WARNING,
      at: dir > 0 ? 0 : along,
      gapFrom: from,
      gapTo: from + gap,
      passed: false,
    };
    events.push({ kind: "scanWarning" });
  }
  const scan = state.scan;
  if (!scan) return;
  if (scan.warn > 0) {
    scan.warn -= dt;
    if (scan.warn <= 0) {
      scan.warn = 0;
      events.push({ kind: "scanSweep" });
    }
    return;
  }
  const along = scan.axis === "x" ? state.width : state.height;
  const before = scan.at;
  scan.at += scan.dir * (along / SCAN_SWEEP) * dt;
  const position = scan.axis === "x" ? player.x : player.y;
  if (!scan.passed && (before - position) * (scan.at - position) <= 0) {
    scan.passed = true;
    const across = scan.axis === "x" ? player.y : player.x;
    const slack = PLAYER_RADIUS * 0.35;
    const hidden = across > scan.gapFrom - slack && across < scan.gapTo + slack;
    if (hidden && player.disguise === 0) {
      state.dodged += 1;
      events.push({
        kind: "dodge",
        x: player.x,
        y: player.y,
        ...award(state, DODGE_POINTS),
      });
    } else if (!hidden && player.disguise === 0) {
      state.caughtBy = "scan";
      events.push({ kind: "caught", x: player.x, y: player.y, by: "scan" });
    }
  }
  if (scan.at < -40 || scan.at > along + 40) {
    state.scan = null;
    state.nextScanAt =
      state.time + 13 - 5 * difficulty(state.time) + random(state) * 3;
  }
}

function clamp(value: number, min: number, max: number) {
  return Math.min(max, Math.max(min, value));
}

function lerp(from: number, to: number, k: number) {
  return from + (to - from) * k;
}
