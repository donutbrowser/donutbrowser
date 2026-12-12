/**
 * The rail logo's toy: a donut pulled out of the rail that flies, bounces off
 * the window edges and the rail icons, rolls, squashes on impact, and springs
 * back home. Pure math in viewport pixels and seconds, so node tests run it;
 * `donut-toy.tsx` only paints what this module computes.
 *
 * Screen axes: +x right, +y down. A positive angle or spin turns clockwise, as
 * CSS `rotate()` does.
 */

export interface DonutBody {
  /** Center. */
  x: number;
  y: number;
  vx: number;
  vy: number;
  /** Radians. */
  angle: number;
  /** Radians per second. */
  spin: number;
  radius: number;
  /** Flattening along `axis`: positive squashes, negative stretches. */
  squash: number;
  squashVelocity: number;
  /** Radians: the impact normal, or the direction of flight. */
  axis: number;
  /** Size over the logo's own; a grown logo shrinks back after launch. */
  scale: number;
  scaleVelocity: number;
}

export interface Bumper {
  x: number;
  y: number;
  radius: number;
}

export interface DonutWorld {
  width: number;
  height: number;
  bumpers: readonly Bumper[];
}

export type Edge = "left" | "right" | "top" | "bottom";

export interface Impact {
  /** An edge of the window, or the index of a bumper. */
  target: Edge | number;
  /** Speed into the surface, px/s. */
  speed: number;
  /** Contact point. */
  x: number;
  y: number;
  /** Surface normal, pointing away from the surface. */
  nx: number;
  ny: number;
}

export const GRAVITY = 2600;
export const MAX_SPEED = 3600;
const SUBSTEP = 1 / 240;
const RESTITUTION: Record<Edge, number> = {
  left: 0.72,
  right: 0.72,
  top: 0.6,
  bottom: 0.56,
};
const BUMPER_RESTITUTION = 0.9;
/** A bumper pushes back like a pinball bumper, adding this much speed. */
export const BUMPER_KICK = 280;
/** Below this speed into the floor, the donut stops bouncing and rolls. */
const REST_SPEED = 140;
/** Share of the slip at a contact that friction removes in one impact. */
const GRIP = 0.45;
/** The ring's moment of inertia over m r². A thin ring is 1, a disc 0.5. */
const INERTIA = 0.8;
const AIR_SPIN_DRAG = 0.35;
const ROLL_DRAG = 0.8;
const FLOOR_GRIP = 14;
/** Impacts slower than this change the motion but are not reported. */
const QUIET_IMPACT = 40;

const SQUASH_STIFFNESS = 520;
const SQUASH_DAMPING = 12.8;
const SQUASH_GAIN = 0.006;
const SQUASH_MIN = -0.3;
const SQUASH_MAX = 0.42;
const SCALE_STIFFNESS = 300;
const SCALE_DAMPING = 21;

export function createBody(
  init: Partial<DonutBody> & Pick<DonutBody, "x" | "y" | "radius">,
): DonutBody {
  return {
    vx: 0,
    vy: 0,
    angle: 0,
    spin: 0,
    squash: 0,
    squashVelocity: 0,
    axis: -Math.PI / 2,
    scale: 1,
    scaleVelocity: 0,
    ...init,
  };
}

export function speedOf(body: Pick<DonutBody, "vx" | "vy">): number {
  return Math.hypot(body.vx, body.vy);
}

function clampSpeed(body: DonutBody) {
  const speed = speedOf(body);
  if (speed > MAX_SPEED) {
    body.vx *= MAX_SPEED / speed;
    body.vy *= MAX_SPEED / speed;
  }
}

/**
 * Bounce off a surface with normal (nx, ny): the normal speed reverses with
 * `restitution`, and friction at the contact trades slip between the
 * donut's sliding and its spin, so a spinning donut kicks sideways when it
 * lands and a sliding one starts to roll. Returns the speed into the surface.
 */
function resolveContact(
  body: DonutBody,
  nx: number,
  ny: number,
  restitution: number,
  grip: number,
): number {
  const into = body.vx * nx + body.vy * ny;
  if (into >= 0) return 0;
  body.vx -= (1 + restitution) * into * nx;
  body.vy -= (1 + restitution) * into * ny;
  // The contact point sits at -r·n from the center; its velocity is the
  // center's plus the spin's ω × p.
  const r = body.radius;
  const px = -r * nx;
  const py = -r * ny;
  const tx = -ny;
  const ty = nx;
  const contactVx = body.vx - body.spin * py;
  const contactVy = body.vy + body.spin * px;
  const slip = contactVx * tx + contactVy * ty;
  const impulse = (-slip / (1 + 1 / INERTIA)) * grip;
  body.vx += impulse * tx;
  body.vy += impulse * ty;
  body.spin += ((px * ty - py * tx) * impulse) / (INERTIA * r * r);
  return -into;
}

function kickSquash(body: DonutBody, speed: number, nx: number, ny: number) {
  body.axis = Math.atan2(ny, nx);
  body.squashVelocity += Math.min(speed, 2400) * SQUASH_GAIN;
}

/** The squash and scale springs, and a slight stretch along the flight. */
export function stepShape(body: DonutBody, dt: number) {
  const speed = speedOf(body);
  const stretch = -Math.min(speed / 12000, 0.08);
  if (Math.abs(body.squash - stretch) < 0.06 && speed > 200) {
    body.axis = Math.atan2(body.vy, body.vx);
  }
  body.squashVelocity +=
    (-SQUASH_STIFFNESS * (body.squash - stretch) -
      SQUASH_DAMPING * body.squashVelocity) *
    dt;
  body.squash = Math.min(
    SQUASH_MAX,
    Math.max(SQUASH_MIN, body.squash + body.squashVelocity * dt),
  );
  body.scaleVelocity +=
    (-SCALE_STIFFNESS * (body.scale - 1) - SCALE_DAMPING * body.scaleVelocity) *
    dt;
  body.scale += body.scaleVelocity * dt;
}

/** Whether the donut sits on the bottom edge of the window. */
export function onFloor(body: DonutBody, world: DonutWorld): boolean {
  return body.y >= world.height - body.radius - 0.5 && Math.abs(body.vy) < 1;
}

/**
 * Advance a free donut by `dt` seconds in fixed substeps, so a fast throw
 * cannot pass through a bumper. Returns the impacts worth showing.
 */
export function stepDonut(
  body: DonutBody,
  dt: number,
  world: DonutWorld,
): Impact[] {
  const impacts: Impact[] = [];
  const steps = Math.max(1, Math.ceil(dt / SUBSTEP));
  const h = dt / steps;
  const r = body.radius;
  for (let i = 0; i < steps; i += 1) {
    const resting = onFloor(body, world);
    if (!resting) body.vy += GRAVITY * h;
    body.x += body.vx * h;
    body.y += body.vy * h;
    body.angle += body.spin * h;
    if (!resting) body.spin *= Math.exp(-AIR_SPIN_DRAG * h);

    const edges: [Edge, boolean, number, number][] = [
      ["left", body.x < r, 1, 0],
      ["right", body.x > world.width - r, -1, 0],
      ["top", body.y < r, 0, 1],
      ["bottom", body.y > world.height - r, 0, -1],
    ];
    for (const [edge, hit, nx, ny] of edges) {
      if (!hit) continue;
      if (edge === "left") body.x = r;
      if (edge === "right") body.x = world.width - r;
      if (edge === "top") body.y = r;
      if (edge === "bottom") body.y = world.height - r;
      const into = -(body.vx * nx + body.vy * ny);
      const settle = edge === "bottom" && into < REST_SPEED;
      const speed = resolveContact(
        body,
        nx,
        ny,
        settle ? 0 : RESTITUTION[edge],
        GRIP,
      );
      if (settle) body.vy = 0;
      if (speed > QUIET_IMPACT && !settle) {
        kickSquash(body, speed, nx, ny);
        impacts.push({
          target: edge,
          speed,
          x: body.x - r * nx,
          y: body.y - r * ny,
          nx,
          ny,
        });
      }
    }

    world.bumpers.forEach((bumper, index) => {
      const dx = body.x - bumper.x;
      const dy = body.y - bumper.y;
      const reach = r + bumper.radius;
      const distance = Math.hypot(dx, dy);
      if (distance >= reach) return;
      const nx = distance > 0 ? dx / distance : 0;
      const ny = distance > 0 ? dy / distance : -1;
      body.x = bumper.x + nx * reach;
      body.y = bumper.y + ny * reach;
      const speed = resolveContact(body, nx, ny, BUMPER_RESTITUTION, GRIP);
      if (speed <= 0) return;
      body.vx += nx * BUMPER_KICK;
      body.vy += ny * BUMPER_KICK;
      // Bumpers line the left edge: a donut that lands square on top is
      // nudged out into the window, so it never bounces in place.
      if (Math.abs(nx) < 0.2) body.vx += 140;
      kickSquash(body, speed + BUMPER_KICK, nx, ny);
      impacts.push({
        target: index,
        speed,
        x: bumper.x + nx * bumper.radius,
        y: bumper.y + ny * bumper.radius,
        nx,
        ny,
      });
    });

    if (onFloor(body, world)) {
      // Rolling: friction pulls the spin and the slide together until the
      // donut rolls without slipping, and the floor slows both.
      const slip = body.vx - body.spin * r;
      const share = Math.min(1, FLOOR_GRIP * h);
      const impulse = (-slip / (1 + 1 / INERTIA)) * share;
      body.vx += impulse;
      body.spin -= impulse / (INERTIA * r);
      const drag = Math.exp(-ROLL_DRAG * h);
      body.vx *= drag;
      body.spin *= drag;
    }
    clampSpeed(body);
  }
  stepShape(body, dt);
  return impacts;
}

/**
 * Hit the donut from below at (hitX, hitY): it flies up, sideways away from
 * the side that was hit, and spins the way an off-center push turns it.
 */
export function bop(body: DonutBody, hitX: number, hitY: number) {
  const r = body.radius * body.scale;
  const offset = Math.max(-1, Math.min(1, (body.x - hitX) / r));
  body.vx = body.vx * 0.4 + offset * 420;
  body.vy = Math.min(body.vy * 0.2, 0) - 980;
  body.spin += offset * 16;
  const below = hitY > body.y ? 1 : -1;
  kickSquash(body, 900, 0, -below);
}

export interface Spring {
  /** Radians per second. */
  frequency: number;
  damping: number;
}

export const HOME_SPRING: Spring = { frequency: 13, damping: 0.8 };

/** The multiple of a full turn nearest to `angle`. */
export function nearestTurn(angle: number): number {
  return Math.round(angle / (Math.PI * 2)) * Math.PI * 2;
}

/**
 * Pull the donut home on a spring: position, angle (to the nearest full
 * turn, so it never unwinds), squash, and scale (to `homeScale`, the size it
 * has at home). Returns true once it has arrived and stopped.
 */
export function stepHome(
  body: DonutBody,
  home: { x: number; y: number },
  dt: number,
  homeScale = 1,
  spring: Spring = HOME_SPRING,
): boolean {
  const k = spring.frequency * spring.frequency;
  const c = 2 * spring.damping * spring.frequency;
  const steps = Math.max(1, Math.ceil(dt / SUBSTEP));
  const h = dt / steps;
  const angleTarget = nearestTurn(body.angle);
  for (let i = 0; i < steps; i += 1) {
    body.vx += (k * (home.x - body.x) - c * body.vx) * h;
    body.vy += (k * (home.y - body.y) - c * body.vy) * h;
    body.spin += (k * (angleTarget - body.angle) - c * body.spin) * h;
    body.x += body.vx * h;
    body.y += body.vy * h;
    body.angle += body.spin * h;
  }
  body.squashVelocity += -SQUASH_STIFFNESS * body.squash * dt;
  body.squashVelocity *= Math.exp(-SQUASH_DAMPING * dt);
  body.squash += body.squashVelocity * dt;
  body.scaleVelocity +=
    (-SCALE_STIFFNESS * (body.scale - homeScale) -
      SCALE_DAMPING * body.scaleVelocity) *
    dt;
  body.scale += body.scaleVelocity * dt;
  return (
    Math.hypot(home.x - body.x, home.y - body.y) < 0.75 &&
    speedOf(body) < 30 &&
    Math.abs(angleTarget - body.angle) < 0.05 &&
    Math.abs(body.squash) < 0.02 &&
    Math.abs(body.scale - homeScale) < 0.02
  );
}

/**
 * The CSS transform of a donut drawn at the top left of a fixed layer. A
 * squash flattens it against the surface it hit, so its edge stays on the
 * surface instead of shrinking away from it.
 */
export function donutTransform(body: DonutBody): string {
  const r = body.radius;
  const s = body.squash;
  const along = 1 - s;
  const across = 1 + s * 0.6;
  const press = Math.max(s, 0) * r * body.scale;
  const nx = Math.cos(body.axis);
  const ny = Math.sin(body.axis);
  const x = body.x - r - nx * press;
  const y = body.y - r - ny * press;
  const axis = (body.axis * 180) / Math.PI;
  const angle = (body.angle * 180) / Math.PI;
  return `translate3d(${x.toFixed(2)}px, ${y.toFixed(2)}px, 0) rotate(${axis.toFixed(2)}deg) scale(${(along * body.scale).toFixed(4)}, ${(across * body.scale).toFixed(4)}) rotate(${(angle - axis).toFixed(2)}deg)`;
}

export interface PointerSample {
  t: number;
  x: number;
  y: number;
}

/** The velocity a throw hands over: the last `window` ms of the drag. */
export function releaseVelocity(
  samples: readonly PointerSample[],
  now: number,
  window = 80,
): { vx: number; vy: number } {
  const recent = samples.filter((sample) => now - sample.t <= window);
  if (recent.length < 2) return { vx: 0, vy: 0 };
  const first = recent[0];
  const last = recent[recent.length - 1];
  const dt = (last.t - first.t) / 1000;
  if (dt < 0.008) return { vx: 0, vy: 0 };
  let vx = (last.x - first.x) / dt;
  let vy = (last.y - first.y) / dt;
  const speed = Math.hypot(vx, vy);
  if (speed > MAX_SPEED) {
    vx *= MAX_SPEED / speed;
    vy *= MAX_SPEED / speed;
  }
  return { vx, vy };
}

/** How far the logo must be pulled before it comes out of the rail. */
export const TEAR_DISTANCE = 44;
const TETHER_GIVE = 28;

/**
 * The logo held on an elastic tether: it follows the pointer less the
 * further it is pulled, and stretches toward it. `torn` once the pull passes
 * `TEAR_DISTANCE`.
 */
export function tether(
  dx: number,
  dy: number,
): { x: number; y: number; stretch: number; angle: number; torn: boolean } {
  const distance = Math.hypot(dx, dy);
  if (distance === 0) {
    return { x: 0, y: 0, stretch: 0, angle: 0, torn: false };
  }
  const give = TETHER_GIVE / (TETHER_GIVE + distance);
  return {
    x: dx * give,
    y: dy * give,
    stretch: Math.min(distance / TEAR_DISTANCE, 1) * 0.3,
    angle: Math.atan2(dy, dx),
    torn: distance >= TEAR_DISTANCE,
  };
}

export interface Sprinkle {
  x: number;
  y: number;
  vx: number;
  vy: number;
  angle: number;
  spin: number;
  /** 0 to 4: which chart color it wears. */
  color: number;
  age: number;
  /** Seconds since it came to rest; -1 while it still moves. */
  rested: number;
}

export const SPRINKLE_LENGTH = 7;
export const SPRINKLE_WIDTH = 2.5;
const SPRINKLE_GRAVITY = 1800;
const SPRINKLE_BOUNCE = 0.3;
/** Seconds a sprinkle lies on the floor before it fades. */
export const SPRINKLE_STAY = 3.2;
export const SPRINKLE_FADE = 0.6;
/** A sprinkle that never lands (stuck in a corner) fades after this long. */
const SPRINKLE_MAX_AGE = 8;

/** Sprinkles knocked off at an impact, thrown off along the normal. */
export function spawnSprinkles(
  impact: Pick<Impact, "x" | "y" | "nx" | "ny" | "speed">,
  count: number,
  random: () => number = Math.random,
): Sprinkle[] {
  const base = Math.atan2(impact.ny, impact.nx);
  const sprinkles: Sprinkle[] = [];
  for (let i = 0; i < count; i += 1) {
    const direction = base + (random() - 0.5) * 2.2;
    const speed = 160 + Math.min(impact.speed, 2400) * (0.18 + random() * 0.3);
    sprinkles.push({
      x: impact.x + impact.nx * 3,
      y: impact.y + impact.ny * 3,
      vx: Math.cos(direction) * speed,
      vy: Math.sin(direction) * speed,
      angle: random() * Math.PI,
      spin: (random() - 0.5) * 40,
      color: Math.floor(random() * 5),
      age: 0,
      rested: -1,
    });
  }
  return sprinkles;
}

/** Advance a sprinkle; it bounces low, slides, and lies flat on the floor. */
export function stepSprinkle(
  sprinkle: Sprinkle,
  dt: number,
  world: Pick<DonutWorld, "width" | "height">,
) {
  sprinkle.age += dt;
  if (sprinkle.rested >= 0) {
    sprinkle.rested += dt;
    sprinkle.vx *= Math.exp(-12 * dt);
    sprinkle.x += sprinkle.vx * dt;
    const flat = Math.round(sprinkle.angle / Math.PI) * Math.PI;
    sprinkle.angle += (flat - sprinkle.angle) * Math.min(1, 18 * dt);
    return;
  }
  const floor = world.height - SPRINKLE_WIDTH / 2;
  sprinkle.vy += SPRINKLE_GRAVITY * dt;
  const drag = Math.exp(-0.6 * dt);
  sprinkle.vx *= drag;
  sprinkle.x += sprinkle.vx * dt;
  sprinkle.y += sprinkle.vy * dt;
  sprinkle.angle += sprinkle.spin * dt;
  const half = SPRINKLE_LENGTH / 2;
  if (sprinkle.x < half || sprinkle.x > world.width - half) {
    sprinkle.x = Math.min(world.width - half, Math.max(half, sprinkle.x));
    sprinkle.vx *= -0.4;
  }
  if (sprinkle.y < 0 && sprinkle.vy < 0) {
    sprinkle.y = 0;
    sprinkle.vy *= -0.3;
  }
  if (sprinkle.y >= floor) {
    sprinkle.y = floor;
    if (sprinkle.vy > 120) {
      sprinkle.vy *= -SPRINKLE_BOUNCE;
      sprinkle.vx *= 0.7;
      sprinkle.spin *= 0.5;
    } else {
      sprinkle.vy = 0;
      sprinkle.spin = 0;
      sprinkle.rested = 0;
    }
  }
}

/** 1 while it lies or flies, then down to 0 as it fades away. */
export function sprinkleOpacity(sprinkle: Sprinkle): number {
  const left =
    sprinkle.rested >= 0
      ? SPRINKLE_STAY + SPRINKLE_FADE - sprinkle.rested
      : SPRINKLE_MAX_AGE - sprinkle.age;
  return Math.max(0, Math.min(1, left / SPRINKLE_FADE));
}
