import assert from "node:assert/strict";
import test from "node:test";
import {
  BUMPER_KICK,
  bop,
  createBody,
  donutTransform,
  nearestTurn,
  onFloor,
  releaseVelocity,
  SPRINKLE_FADE,
  SPRINKLE_STAY,
  spawnSprinkles,
  sprinkleOpacity,
  stepDonut,
  stepHome,
  stepSprinkle,
  TEAR_DISTANCE,
  tether,
} from "./donut-physics.ts";

const WORLD = { width: 800, height: 600, bumpers: [] };

function run(body, seconds, world = WORLD, dt = 1 / 60) {
  const impacts = [];
  for (let t = 0; t < seconds; t += dt) {
    impacts.push(...stepDonut(body, dt, world));
  }
  return impacts;
}

function seeded(seed) {
  let state = seed;
  return () => {
    state = (state * 1664525 + 1013904223) % 4294967296;
    return state / 4294967296;
  };
}

test("a thrown donut bounces, stays inside the window, and comes to rest", () => {
  const body = createBody({ x: 100, y: 100, radius: 10, vx: 900, vy: -600 });
  let inside = true;
  for (let t = 0; t < 8; t += 1 / 60) {
    stepDonut(body, 1 / 60, WORLD);
    if (
      body.x < body.radius - 0.01 ||
      body.x > WORLD.width - body.radius + 0.01 ||
      body.y < body.radius - 0.01 ||
      body.y > WORLD.height - body.radius + 0.01
    ) {
      inside = false;
    }
  }
  assert.ok(inside);
  assert.ok(onFloor(body, WORLD));
  assert.ok(Math.abs(body.vx) < 15, `still sliding at ${body.vx}`);
});

test("every bounce off the floor is lower than the one before", () => {
  const body = createBody({ x: 400, y: 100, radius: 10 });
  const impacts = run(body, 3).filter((impact) => impact.target === "bottom");
  assert.ok(impacts.length >= 3);
  for (let i = 1; i < impacts.length; i += 1) {
    assert.ok(impacts[i].speed < impacts[i - 1].speed);
  }
  assert.deepEqual([impacts[0].nx, impacts[0].ny], [0, -1]);
  assert.equal(impacts[0].y, WORLD.height);
});

test("a donut spinning clockwise kicks right when it lands", () => {
  const body = createBody({ x: 400, y: 500, radius: 10, spin: 30 });
  run(body, 0.4);
  assert.ok(body.vx > 20, `vx ${body.vx}`);
});

test("a donut sliding along the floor ends up rolling without slipping", () => {
  const body = createBody({ x: 100, y: 590, radius: 10, vx: 400 });
  run(body, 0.5);
  assert.ok(body.spin > 0);
  assert.ok(Math.abs(body.vx - body.spin * body.radius) < 2);
});

test("a bumper throws the donut back harder than it came", () => {
  const world = {
    ...WORLD,
    bumpers: [{ x: 20, y: 300, radius: 14 }],
  };
  const body = createBody({ x: 60, y: 300, radius: 10, vx: -600 });
  const impacts = run(body, 0.3, world);
  const hit = impacts.find((impact) => impact.target === 0);
  assert.ok(hit);
  assert.ok(body.vx > 0);
  assert.ok(Math.abs(body.vx) > 600 * 0.9 + BUMPER_KICK * 0.5);
});

test("a donut resting square on a bumper is nudged off it", () => {
  const world = {
    ...WORLD,
    bumpers: [{ x: 20, y: 300, radius: 14 }],
  };
  const body = createBody({ x: 20, y: 270, radius: 10, vy: 200 });
  run(body, 1, world);
  assert.ok(body.x > 60);
});

test("a squash flattens the donut against what it hit", () => {
  const body = createBody({ x: 400, y: 560, radius: 10, vy: 1500 });
  run(body, 0.05);
  assert.ok(body.squash > 0.1, `squash ${body.squash}`);
  // The normal points up, so the donut is drawn pressed down onto the floor.
  assert.ok(Math.abs(Math.sin(body.axis) + 1) < 1e-6);
  run(body, 2);
  assert.ok(Math.abs(body.squash) < 0.02);
});

test("bop sends the donut up and away from the side that was hit", () => {
  const body = createBody({ x: 400, y: 300, radius: 10, vy: 500 });
  bop(body, 395, 305);
  assert.ok(body.vy < -900);
  assert.ok(body.vx > 0);
  assert.ok(body.spin > 0);
});

test("the home spring lands on the spot without unwinding its turns", () => {
  const body = createBody({
    x: 500,
    y: 580,
    radius: 10,
    vx: 300,
    vy: -600,
    angle: 13.2,
    spin: 20,
    squash: 0.3,
    scale: 1.4,
  });
  const home = { x: 20, y: 22 };
  let arrived = false;
  for (let t = 0; t < 3 && !arrived; t += 1 / 60) {
    arrived = stepHome(body, home, 1 / 60, 0.5);
  }
  assert.ok(arrived);
  assert.ok(Math.abs(body.scale - 0.5) < 0.02);
  assert.ok(Math.abs(body.x - home.x) < 1);
  assert.ok(Math.abs(body.y - home.y) < 1);
  assert.ok(Math.abs(body.angle - nearestTurn(body.angle)) < 0.05);
  assert.ok(Math.abs(nearestTurn(13.2) - 4 * Math.PI) < 1e-9);
});

test("the tether gives less the further it is pulled and tears past the limit", () => {
  const near = tether(20, 0);
  const far = tether(TEAR_DISTANCE - 1, 0);
  assert.ok(near.x > 0 && near.x < 20);
  assert.ok(far.x > near.x);
  assert.ok(far.x < TEAR_DISTANCE / 2);
  assert.equal(far.torn, false);
  assert.equal(tether(0, -TEAR_DISTANCE).torn, true);
  assert.deepEqual(tether(0, 0), {
    x: 0,
    y: 0,
    stretch: 0,
    angle: 0,
    torn: false,
  });
});

test("a throw takes the pointer's last 80 ms of motion", () => {
  const samples = [
    { t: 0, x: 0, y: 0 },
    { t: 100, x: 100, y: 0 },
    { t: 150, x: 150, y: -50 },
    { t: 180, x: 180, y: -80 },
  ];
  const { vx, vy } = releaseVelocity(samples, 180);
  assert.ok(Math.abs(vx - 1000) < 1e-6);
  assert.ok(Math.abs(vy + 1000) < 1e-6);
  assert.deepEqual(releaseVelocity(samples, 400), { vx: 0, vy: 0 });
});

test("sprinkles fly off the impact, settle flat on the floor, and fade", () => {
  const sprinkles = spawnSprinkles(
    { x: 300, y: 600, nx: 0, ny: -1, speed: 1200 },
    12,
    seeded(7),
  );
  assert.equal(sprinkles.length, 12);
  assert.ok(sprinkles.every((s) => s.vy < 0));
  assert.ok(sprinkles.every((s) => s.color >= 0 && s.color < 5));
  for (let t = 0; t < 4; t += 1 / 60) {
    for (const sprinkle of sprinkles) stepSprinkle(sprinkle, 1 / 60, WORLD);
  }
  for (const sprinkle of sprinkles) {
    assert.ok(sprinkle.rested >= 0);
    assert.ok(sprinkle.y <= WORLD.height);
    assert.ok(Math.abs(Math.sin(sprinkle.angle)) < 0.05);
  }
  const done = { ...sprinkles[0], rested: SPRINKLE_STAY + SPRINKLE_FADE };
  assert.equal(sprinkleOpacity(done), 0);
  assert.equal(sprinkleOpacity({ ...sprinkles[0], rested: 0 }), 1);
});

test("the transform keeps the donut's edge on the floor while it squashes", () => {
  const body = createBody({ x: 50, y: 590, radius: 10 });
  body.squash = 0.3;
  body.axis = -Math.PI / 2;
  const css = donutTransform(body);
  // Pressed 3 px down: the top of the 20 px box moves from 580 to 583.
  assert.match(
    css,
    /^translate3d\(40\.00px, 583\.00px, 0\) rotate\(-90\.00deg\)/,
  );
  assert.match(css, /scale\(0\.7000, 1\.1800\)/);
});
