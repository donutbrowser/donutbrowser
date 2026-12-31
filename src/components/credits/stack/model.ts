/** The numbers behind the rings: how many, how high, and how they move. Pure. */

/** One heap of credits. */
export interface Heap {
  id: string;
  left: number;
  /** What it held when it was full. The bare part of the peg is what is gone. */
  full: number;
  /** Given and bought credits are of the darker clay. */
  deep: boolean;
  /** Not there yet: the rings float over the peg and settle when the heap is pointed at. */
  waits?: boolean;
}

/** More rings than this on one peg are hard to tell apart. */
export const MOST_RINGS = 10;
/** The highest pile, when one heap is much larger than the other one. */
export const HIGHEST = 13;
/** The middle of the lowest ring, and the way to the next one. The same as in the shader. */
export const REST = 0.34;
export const GAP = 0.525;
export const WAIT_GAP = 0.78;
const APART = 3.45;

/** What one ring stands for: a round number that gives the largest heap ten rings at most. */
export function ringValue(heaps: readonly Heap[]): number {
  const most = Math.max(
    0,
    ...heaps.map(({ full, left }) => Math.max(full, left)),
  );
  if (most <= 0) return 1;
  // A small heap beside a large one still gets a ring of its own.
  const least = Math.min(
    ...heaps.map(({ full, left }) => Math.max(full, left)).filter((n) => n > 0),
  );
  const wanted = Math.min(
    most / MOST_RINGS,
    Math.max(least / 2, most / HIGHEST),
  );
  const power = 10 ** Math.floor(Math.log10(wanted));
  const step =
    [1, 2, 2.5, 5, 10].find((n) => n * power >= wanted * 0.9999) ?? 10;
  return step * power;
}

/**
 * The value of a ring after a change. It stays while the heaps fit, or a
 * purchase would take rings off the heap beside it, as if they were spent.
 */
export function nextRingValue(
  before: number | null,
  heaps: readonly Heap[],
): number {
  const most = Math.max(
    0,
    ...heaps.map(({ full, left }) => Math.max(full, left)),
  );
  const rings = before === null ? 0 : most / before;
  return before !== null && rings >= 2 && rings <= HIGHEST
    ? before
    : ringValue(heaps);
}

/** Rings on a peg for an amount. A crumb counts as nothing, so that an empty heap looks empty. */
export function ringsOf(amount: number, value: number): number {
  const rings = Math.min(HIGHEST, Math.max(0, amount) / value);
  if (rings < 0.02) return 0;
  // The last bit of a ring still shows.
  const part = rings % 1;
  return part > 0 && part < 0.07 ? Math.floor(rings) + 0.07 : rings;
}

export const pegHeight = (rings: number, gap = GAP): number =>
  REST + Math.max(0, Math.ceil(rings - 0.001) - 1) * gap + 0.42;

/** Where the pegs stand, side by side around the middle. */
export const pegPlaces = (count: number): number[] =>
  Array.from({ length: count }, (_, i) => (i - (count - 1) / 2) * APART);

/** A value that follows its goal and keeps its speed when the goal moves. */
export class Spring {
  speed = 0;
  now: number;
  goal: number;
  response: number;
  damping: number;
  constructor(now: number, response: number, damping = 1) {
    this.now = this.goal = now;
    this.response = response;
    this.damping = damping;
  }
  step(dt: number): void {
    const w = (Math.PI * 2) / this.response;
    this.speed +=
      (w * w * (this.goal - this.now) - 2 * this.damping * w * this.speed) * dt;
    this.now += this.speed * dt;
  }
  jump(to: number): void {
    this.now = this.goal = to;
    this.speed = 0;
  }
  get rests(): boolean {
    return (
      Math.abs(this.goal - this.now) < 0.002 && Math.abs(this.speed) < 0.01
    );
  }
}

const FALL_FROM = 3.4;
const FALL_TIME = 0.46;
/** The next ring starts this long after the one before it. */
const BEAT = 0.085;
/** A pile of a few rings comes slower than one of many. */
const beatOf = (count: number): number =>
  Math.min(0.17, Math.max(BEAT, 0.8 / Math.max(1, count)));

interface Falling {
  /** Seconds until it starts. */
  wait: number;
  time: number;
  tilt: number;
}

/** One peg in motion. */
export class Pile {
  /** Rings that lie, with the share of the top one. */
  rings: Spring;
  /** The way from one ring to the next: it gives when a ring lands or the pile is pointed at. */
  gap = new Spring(GAP, 0.34, 0.42);
  light = new Spring(1, 0.3);
  height: Spring;
  falling: Falling[] = [];
  private goal: number;

  constructor(rings: number, height: number) {
    this.rings = new Spring(rings, 1.5);
    this.height = new Spring(height, 0.7);
    this.goal = rings;
  }

  /** Moves the pile to a new number of rings. More of them fall from above, fewer are eaten from the top. */
  set(rings: number, now = false): void {
    if (now) {
      this.falling = [];
      this.rings.jump(rings);
      this.goal = rings;
      return;
    }
    if (rings === this.goal) return;
    this.goal = rings;
    // What was in the air lands first.
    const lying = Math.ceil(this.rings.now - 0.001) + this.falling.length;
    const more = Math.ceil(rings - 0.001) - lying;
    if (more > 0) {
      const beat = beatOf(more);
      const wait = this.falling.at(-1)?.wait ?? 0;
      for (let i = 0; i < more; i += 1)
        this.falling.push({
          wait: wait + i * beat,
          time: 0,
          tilt: (((lying + i) * 37) % 11) / 11 - 0.5,
        });
      // A ring that was half eaten is whole again under the new ones.
      this.rings.goal = Math.ceil(this.rings.now - 0.001);
    } else if (this.falling.length === 0) this.rings.goal = rings;
  }

  step(dt: number): void {
    for (const ring of this.falling) {
      if (ring.wait > 0) ring.wait -= dt;
      else ring.time += dt;
    }
    while (this.falling[0] && this.falling[0].time >= FALL_TIME) {
      this.falling.shift();
      this.rings.jump(Math.ceil(this.rings.now - 0.001) + 1);
      // The pile gives a little under each ring.
      this.gap.speed -= 0.95 / Math.sqrt(Math.max(1, this.rings.now));
      if (this.falling.length === 0) this.rings.goal = this.goal;
    }
    this.rings.step(dt);
    this.gap.step(dt);
    this.light.step(dt);
    this.height.step(dt);
  }

  /** The rings in the air: their height over the floor and their tilt. */
  air(): { y: number; tilt: number }[] {
    const lying = Math.ceil(this.rings.now - 0.001);
    return this.falling.flatMap((ring, i) => {
      if (ring.wait > 0) return [];
      const left = 1 - Math.min(1, ring.time / FALL_TIME) ** 2;
      return [
        {
          y: REST + (lying + i) * this.gap.now + left * FALL_FROM,
          tilt: ring.tilt * left * 0.5,
        },
      ];
    });
  }

  get rests(): boolean {
    return (
      this.falling.length === 0 &&
      this.rings.rests &&
      this.gap.rests &&
      this.light.rests &&
      this.height.rests
    );
  }
}
