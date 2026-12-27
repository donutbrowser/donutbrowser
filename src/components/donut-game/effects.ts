/**
 * What the game shows on top of its state: a field of dots that gives way
 * around the donut and ripples with every shock, bursts of sprinkles and
 * crumbs, rings, rising numbers, a trail, screen shake and a flash. Effects
 * never change the game; they only answer its events.
 */

export type ParticleShape = "sprinkle" | "crumb" | "spark";

export interface Particle {
  x: number;
  y: number;
  vx: number;
  vy: number;
  age: number;
  life: number;
  size: number;
  color: string;
  angle: number;
  spin: number;
  gravity: number;
  drag: number;
  shape: ParticleShape;
}

export interface Ring {
  x: number;
  y: number;
  age: number;
  life: number;
  from: number;
  to: number;
  color: string;
  width: number;
}

export interface Label {
  x: number;
  y: number;
  text: string;
  color: string;
  age: number;
  life: number;
  size: number;
}

interface Wave {
  x: number;
  y: number;
  age: number;
  strength: number;
}

const MAX_PARTICLES = 420;
const TRAIL_LENGTH = 16;
const GRID_SPACING = 34;
const GRID_STIFFNESS = 52;
const GRID_DAMPING = 7;
const WAVE_SPEED = 760;
const WAVE_LIFE = 1.3;
const WAVE_BAND = 26;

/**
 * Dots on a grid, each on a spring to its place. The donut and the trackers
 * push them aside; a wave pushes them out as it passes.
 */
export class DotGrid {
  cols = 0;
  rows = 0;
  restX = new Float32Array(0);
  restY = new Float32Array(0);
  dx = new Float32Array(0);
  dy = new Float32Array(0);
  vx = new Float32Array(0);
  vy = new Float32Array(0);
  waves: Wave[] = [];

  resize(width: number, height: number) {
    this.cols = Math.ceil(width / GRID_SPACING) + 1;
    this.rows = Math.ceil(height / GRID_SPACING) + 1;
    const count = this.cols * this.rows;
    this.restX = new Float32Array(count);
    this.restY = new Float32Array(count);
    this.dx = new Float32Array(count);
    this.dy = new Float32Array(count);
    this.vx = new Float32Array(count);
    this.vy = new Float32Array(count);
    const offsetX = (width - (this.cols - 1) * GRID_SPACING) / 2;
    const offsetY = (height - (this.rows - 1) * GRID_SPACING) / 2;
    for (let row = 0; row < this.rows; row += 1) {
      for (let col = 0; col < this.cols; col += 1) {
        const i = row * this.cols + col;
        this.restX[i] = offsetX + col * GRID_SPACING;
        this.restY[i] = offsetY + row * GRID_SPACING;
      }
    }
  }

  wave(x: number, y: number, strength: number) {
    this.waves.push({ x, y, age: 0, strength });
    if (this.waves.length > 8) this.waves.shift();
  }

  /** `pushers`: x, y, radius and strength of everything that dents the field. */
  step(dt: number, pushers: readonly [number, number, number, number][]) {
    if (dt <= 0) return;
    for (const wave of this.waves) wave.age += dt;
    this.waves = this.waves.filter((wave) => wave.age < WAVE_LIFE);
    const count = this.restX.length;
    const damping = Math.exp(-GRID_DAMPING * dt);
    for (let i = 0; i < count; i += 1) {
      const px = this.restX[i] + this.dx[i];
      const py = this.restY[i] + this.dy[i];
      let ax = -GRID_STIFFNESS * this.dx[i];
      let ay = -GRID_STIFFNESS * this.dy[i];
      for (const [x, y, radius, strength] of pushers) {
        const ox = px - x;
        const oy = py - y;
        const distanceSq = ox * ox + oy * oy;
        if (distanceSq > radius * radius || distanceSq < 1) continue;
        const distance = Math.sqrt(distanceSq);
        const k = 1 - distance / radius;
        ax += (ox / distance) * strength * k * k;
        ay += (oy / distance) * strength * k * k;
      }
      for (const wave of this.waves) {
        const front = wave.age * WAVE_SPEED;
        const ox = this.restX[i] - wave.x;
        const oy = this.restY[i] - wave.y;
        const distance = Math.hypot(ox, oy);
        const off = Math.abs(distance - front);
        if (off > WAVE_BAND || distance < 1) continue;
        const k =
          (1 - off / WAVE_BAND) *
          (1 - wave.age / WAVE_LIFE) *
          wave.strength *
          9000;
        ax += (ox / distance) * k;
        ay += (oy / distance) * k;
      }
      this.vx[i] = (this.vx[i] + ax * dt) * damping;
      this.vy[i] = (this.vy[i] + ay * dt) * damping;
      this.dx[i] += this.vx[i] * dt;
      this.dy[i] += this.vy[i] * dt;
    }
  }

  draw(ctx: CanvasRenderingContext2D, color: string, alpha: number) {
    if (alpha <= 0) return;
    const levels = [new Path2D(), new Path2D(), new Path2D(), new Path2D()];
    const count = this.restX.length;
    for (let i = 0; i < count; i += 1) {
      const shift = Math.abs(this.dx[i]) + Math.abs(this.dy[i]);
      const level = shift < 1.5 ? 0 : shift < 6 ? 1 : shift < 14 ? 2 : 3;
      const size = 1.4 + level * 0.35;
      levels[level].rect(
        this.restX[i] + this.dx[i] - size / 2,
        this.restY[i] + this.dy[i] - size / 2,
        size,
        size,
      );
    }
    ctx.fillStyle = color;
    const shades = [0.09, 0.2, 0.36, 0.55];
    for (let level = 0; level < levels.length; level += 1) {
      ctx.globalAlpha = shades[level] * alpha;
      ctx.fill(levels[level]);
    }
    ctx.globalAlpha = 1;
  }
}

export class Effects {
  readonly grid = new DotGrid();
  particles: Particle[] = [];
  rings: Ring[] = [];
  labels: Label[] = [];
  trail: { x: number; y: number }[] = [];
  /** Shake amplitude, px. */
  shake = 0;
  flash = 0;
  flashColor = "";

  burst(
    x: number,
    y: number,
    colors: readonly string[],
    count: number,
    {
      shape = "sprinkle",
      speed = [140, 420],
      size = [8, 13],
      life = [0.5, 0.95],
      gravity = 700,
      direction = 0,
      spread = Math.PI * 2,
    }: {
      shape?: ParticleShape;
      speed?: [number, number];
      size?: [number, number];
      life?: [number, number];
      gravity?: number;
      direction?: number;
      spread?: number;
    } = {},
  ) {
    for (let i = 0; i < count; i += 1) {
      const angle =
        direction +
        (spread >= Math.PI * 2
          ? (i / count) * spread + Math.random() * 0.6
          : (Math.random() - 0.5) * spread);
      const velocity = between(speed);
      this.particles.push({
        x,
        y,
        vx: Math.cos(angle) * velocity,
        vy: Math.sin(angle) * velocity,
        age: 0,
        life: between(life),
        size: between(size),
        color: colors[i % colors.length],
        angle: Math.random() * Math.PI * 2,
        spin: (Math.random() - 0.5) * 24,
        gravity,
        drag: 2.2,
        shape,
      });
    }
    if (this.particles.length > MAX_PARTICLES) {
      this.particles.splice(0, this.particles.length - MAX_PARTICLES);
    }
  }

  ring(
    x: number,
    y: number,
    color: string,
    { from = 0, to = 60, life = 0.45, width = 2 } = {},
  ) {
    this.rings.push({ x, y, age: 0, life, from, to, color, width });
  }

  label(x: number, y: number, text: string, color: string, size = 15) {
    this.labels.push({ x, y, text, color, age: 0, life: 1, size });
  }

  kick(amount: number) {
    this.shake = Math.max(this.shake, amount);
  }

  flashWith(color: string, amount: number) {
    this.flashColor = color;
    this.flash = Math.max(this.flash, amount);
  }

  follow(x: number, y: number) {
    const last = this.trail.at(-1);
    if (last && Math.hypot(last.x - x, last.y - y) < 0.5) {
      // At rest, the trail draws itself in.
      this.trail.shift();
      return;
    }
    this.trail.push({ x, y });
    if (this.trail.length > TRAIL_LENGTH) this.trail.shift();
  }

  step(dt: number) {
    if (dt <= 0) return;
    for (const particle of this.particles) {
      particle.age += dt;
      const drag = Math.exp(-particle.drag * dt);
      particle.vx *= drag;
      particle.vy = particle.vy * drag + particle.gravity * dt;
      particle.x += particle.vx * dt;
      particle.y += particle.vy * dt;
      particle.angle += particle.spin * dt;
    }
    this.particles = this.particles.filter((p) => p.age < p.life);
    for (const ring of this.rings) ring.age += dt;
    this.rings = this.rings.filter((ring) => ring.age < ring.life);
    for (const label of this.labels) label.age += dt;
    this.labels = this.labels.filter((label) => label.age < label.life);
    this.shake *= Math.exp(-9 * dt);
    if (this.shake < 0.2) this.shake = 0;
    this.flash *= Math.exp(-5 * dt);
    if (this.flash < 0.01) this.flash = 0;
  }

  clear() {
    this.particles = [];
    this.rings = [];
    this.labels = [];
    this.trail = [];
    this.shake = 0;
    this.flash = 0;
  }
}

function between([min, max]: [number, number]) {
  return min + Math.random() * (max - min);
}
