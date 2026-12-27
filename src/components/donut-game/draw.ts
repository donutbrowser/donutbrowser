import {
  DISGUISE_EDGE,
  DISGUISE_PARTS,
  DISGUISE_SCALE,
} from "@/components/icons/disguise";
import { LOGO_PATHS, LOGO_RING } from "@/components/icons/logo";
import {
  COMBO_WINDOW,
  type GameState,
  GIVE_UP_FADE,
  GLASSES_LIFE,
  type Glasses,
  SCAN_WARNING,
  type Scan,
  type Sprinkle,
  TRACKER_RADIUS,
  TRACKER_WARNING,
  type Tracker,
  type TrackerWarning,
} from "@/lib/donut-game";
import type { Effects } from "./effects";

/** The theme's colors, resolved for the canvas. */
export interface Palette {
  ink: string;
  paper: string;
  danger: string;
  cookie: string;
  primary: string;
  nose: string;
  /** The lighter and the darker of ink and paper: a tracker's eye. */
  light: string;
  dark: string;
  sprinkles: string[];
  font: string;
}

const SPRINKLE_COLORS = [
  "--chart-1",
  "--chart-2",
  "--chart-3",
  "--chart-4",
  "--chart-5",
  "--success",
  "--warning",
];

export function readPalette(host: HTMLElement): Palette {
  const probe = document.createElement("span");
  probe.style.display = "none";
  host.appendChild(probe);
  const read = (name: string) => {
    probe.style.color = `var(${name})`;
    return getComputedStyle(probe).color;
  };
  const ink = read("--foreground");
  const paper = read("--background");
  const inkIsLight = lightness(ink) >= lightness(paper);
  const palette: Palette = {
    ink,
    paper,
    danger: read("--destructive"),
    cookie: read("--warning"),
    primary: read("--primary"),
    nose: read("--chart-1"),
    light: inkIsLight ? ink : paper,
    dark: inkIsLight ? paper : ink,
    sprinkles: SPRINKLE_COLORS.map(read),
    font: getComputedStyle(host).fontFamily,
  };
  probe.remove();
  return palette;
}

/** Lightness from 0 to 1 of a computed CSS color, roughly. */
function lightness(color: string): number {
  const numbers = color
    .match(/-?[\d.]+%?/g)
    ?.map((n) =>
      n.endsWith("%") ? Number.parseFloat(n) / 100 : Number.parseFloat(n),
    );
  if (!numbers || numbers.length < 3) return 0.5;
  if (color.startsWith("rgb")) {
    const [r, g, b] = numbers;
    return (0.2126 * r + 0.7152 * g + 0.0722 * b) / 255;
  }
  if (color.startsWith("color(")) {
    const [r, g, b] = numbers;
    return 0.2126 * r + 0.7152 * g + 0.0722 * b;
  }
  // oklch(), oklab(), lab(), lch(), hsl() lead with a lightness.
  const first = numbers[0];
  return first > 1 ? first / 100 : first;
}

/** The largest ring radius the donut is drawn at. */
const SPRITE_RADIUS = 56;

let logoPaths: Path2D[] | null = null;
let disguisePaths: Path2D[] | null = null;

function logo(): Path2D[] {
  logoPaths ??= LOGO_PATHS.map((d) => new Path2D(d));
  return logoPaths;
}

function disguise(): Path2D[] {
  disguisePaths ??= DISGUISE_PARTS.map((part) => new Path2D(part.d));
  return disguisePaths;
}

/** The donut drawn once per color, so a frame only copies it. */
export interface Sprites {
  ink: HTMLCanvasElement;
  danger: HTMLCanvasElement;
}

export function makeSprites(palette: Palette, dpr: number): Sprites {
  const make = (color: string) => {
    const canvas = document.createElement("canvas");
    const size = Math.ceil(((SPRITE_RADIUS * 2) / LOGO_RING) * dpr);
    canvas.width = size;
    canvas.height = size;
    const ctx = canvas.getContext("2d");
    if (ctx) {
      ctx.scale(size / 900, size / 900);
      ctx.fillStyle = color;
      for (const path of logo()) ctx.fill(path);
    }
    return canvas;
  };
  return { ink: make(palette.ink), danger: make(palette.danger) };
}

/** Where and how the donut is drawn this frame. */
export interface DonutPose {
  x: number;
  y: number;
  /** Radius of the ring, px. */
  radius: number;
  angle: number;
  /** Positive flattens along `squashAxis`, negative stretches. */
  squash: number;
  squashAxis: number;
  /** 0 to 1: how much of the disguise shows. */
  disguise: number;
  /** 0 to 1: how torn up the picture is, after a catch. */
  glitch: number;
}

export interface Scene {
  width: number;
  height: number;
  /** Seconds, for idle motion. */
  now: number;
  state: GameState | null;
  pose: DonutPose;
  /** Where the donut is headed: drawn as a small sight. */
  sight: { x: number; y: number } | null;
  gridAlpha: number;
  /** 0 to 1: the board fades behind a card, under the effects. */
  veil: number;
}

export function drawScene(
  ctx: CanvasRenderingContext2D,
  scene: Scene,
  fx: Effects,
  palette: Palette,
  sprites: Sprites,
) {
  const { width, height, now, state, pose } = scene;
  ctx.clearRect(0, 0, width, height);
  ctx.save();
  if (fx.shake > 0) {
    ctx.translate(
      (Math.random() - 0.5) * 2 * fx.shake,
      (Math.random() - 0.5) * 2 * fx.shake,
    );
  }
  fx.grid.draw(ctx, palette.ink, scene.gridAlpha);

  let nearest = Number.POSITIVE_INFINITY;
  if (state) {
    if (state.scan) drawScan(ctx, state.scan, width, height, palette, now);
    if (state.glasses) drawGlasses(ctx, state.glasses, palette, now);
    for (const sprinkle of state.sprinkles) {
      drawSprinkle(ctx, sprinkle, palette, now);
    }
    for (const warning of state.warnings) {
      drawWarning(ctx, warning, palette, now);
    }
    for (const tracker of state.trackers) {
      const distance = Math.hypot(tracker.x - pose.x, tracker.y - pose.y);
      if (!tracker.lost) nearest = Math.min(nearest, distance);
      const near = Math.max(0, Math.min(1, 1 - (distance - 60) / 200));
      drawTracker(ctx, tracker, palette, now, near);
    }
  }

  drawTrail(ctx, fx.trail, pose.radius, palette);
  if (state && state.combo >= 2 && state.comboLeft > 0) {
    drawStreak(ctx, pose, state.comboLeft / COMBO_WINDOW, palette);
  }
  drawDonut(ctx, pose, palette, sprites);
  if (scene.veil > 0) {
    ctx.globalAlpha = scene.veil;
    ctx.fillStyle = palette.paper;
    ctx.fillRect(-40, -40, width + 80, height + 80);
    ctx.globalAlpha = 1;
  }
  drawParticles(ctx, fx);
  drawRings(ctx, fx);
  drawLabels(ctx, fx, palette);
  if (scene.sight) drawSight(ctx, scene.sight, pose, palette, now);
  ctx.restore();

  if (state && !state.caughtBy && Number.isFinite(nearest)) {
    drawDanger(ctx, width, height, nearest, palette);
  }
  if (fx.flash > 0) {
    ctx.globalAlpha = fx.flash * 0.45;
    ctx.fillStyle = fx.flashColor;
    ctx.fillRect(0, 0, width, height);
    ctx.globalAlpha = 1;
  }
}

export function drawDonut(
  ctx: CanvasRenderingContext2D,
  pose: DonutPose,
  palette: Palette,
  sprites: Sprites,
) {
  const box = (pose.radius / LOGO_RING) * 2;
  ctx.save();
  ctx.translate(pose.x, pose.y);
  if (pose.squash !== 0) {
    ctx.rotate(pose.squashAxis);
    ctx.scale(1 - pose.squash, 1 + pose.squash * 0.8);
    ctx.rotate(-pose.squashAxis);
  }
  ctx.save();
  ctx.rotate(pose.angle);
  if (pose.glitch > 0) {
    const split = pose.glitch * 5;
    ctx.globalAlpha = 0.85 * pose.glitch;
    ctx.drawImage(sprites.danger, -box / 2 - split, -box / 2, box, box);
    ctx.globalAlpha = 1;
    const slices = 7;
    const source = sprites.ink.height / slices;
    for (let i = 0; i < slices; i += 1) {
      const shift = (Math.random() - 0.5) * pose.glitch * 16;
      ctx.drawImage(
        sprites.ink,
        0,
        i * source,
        sprites.ink.width,
        source,
        -box / 2 + shift + split,
        -box / 2 + (i * box) / slices,
        box,
        box / slices,
      );
    }
  } else {
    ctx.drawImage(sprites.ink, -box / 2, -box / 2, box, box);
  }
  ctx.restore();
  if (pose.disguise > 0) {
    // The disguise stays upright while the donut rolls under it.
    const size = box * DISGUISE_SCALE;
    ctx.globalAlpha = pose.disguise;
    ctx.translate(0, (1 - pose.disguise) * -box * 0.4);
    drawDisguise(ctx, palette, size);
    ctx.globalAlpha = 1;
  }
  ctx.restore();
}

/** The glasses in a box of `size` px centered on the origin. */
function drawDisguise(
  ctx: CanvasRenderingContext2D,
  palette: Palette,
  size: number,
) {
  const paths = disguise();
  ctx.save();
  ctx.scale(size / 24, size / 24);
  ctx.translate(-12, -12);
  ctx.lineCap = "round";
  ctx.lineJoin = "round";
  ctx.fillStyle = palette.paper;
  ctx.strokeStyle = palette.paper;
  ctx.lineWidth = DISGUISE_EDGE;
  for (const path of paths) {
    ctx.fill(path);
    ctx.stroke(path);
  }
  ctx.strokeStyle = palette.ink;
  DISGUISE_PARTS.forEach((part, index) => {
    if (part.fill) {
      ctx.fillStyle =
        part.fill === "paper"
          ? palette.paper
          : part.fill === "nose"
            ? palette.nose
            : palette.ink;
      ctx.fill(paths[index]);
    }
    ctx.lineWidth = part.width;
    ctx.stroke(paths[index]);
  });
  ctx.restore();
}

/** A ribbon behind the donut that narrows and fades toward its tail. */
function drawTrail(
  ctx: CanvasRenderingContext2D,
  trail: readonly { x: number; y: number }[],
  radius: number,
  palette: Palette,
) {
  const count = trail.length;
  if (count < 3) return;
  const left: [number, number][] = [];
  const right: [number, number][] = [];
  for (let i = 0; i < count; i += 1) {
    const before = trail[Math.max(0, i - 1)];
    const after = trail[Math.min(count - 1, i + 1)];
    const length = Math.hypot(after.x - before.x, after.y - before.y) || 1;
    const nx = -(after.y - before.y) / length;
    const ny = (after.x - before.x) / length;
    const width = radius * 0.8 * (i / (count - 1)) ** 1.3;
    left.push([trail[i].x + nx * width, trail[i].y + ny * width]);
    right.push([trail[i].x - nx * width, trail[i].y - ny * width]);
  }
  const tail = trail[0];
  const head = trail[count - 1];
  const fade = ctx.createLinearGradient(tail.x, tail.y, head.x, head.y);
  fade.addColorStop(0, invisible(palette.ink));
  fade.addColorStop(1, palette.ink);
  ctx.save();
  ctx.globalAlpha = 0.16;
  ctx.fillStyle = fade;
  ctx.beginPath();
  ctx.moveTo(left[0][0], left[0][1]);
  for (const [x, y] of left) ctx.lineTo(x, y);
  for (let i = right.length - 1; i >= 0; i -= 1) {
    ctx.lineTo(right[i][0], right[i][1]);
  }
  ctx.closePath();
  ctx.fill();
  ctx.restore();
}

/** What is left of the streak's window, as an arc around the donut. */
function drawStreak(
  ctx: CanvasRenderingContext2D,
  pose: DonutPose,
  left: number,
  palette: Palette,
) {
  const radius = pose.radius + 9;
  ctx.save();
  ctx.lineCap = "round";
  ctx.lineWidth = 3;
  ctx.strokeStyle = palette.ink;
  ctx.globalAlpha = 0.1;
  ctx.beginPath();
  ctx.arc(pose.x, pose.y, radius, 0, Math.PI * 2);
  ctx.stroke();
  ctx.globalAlpha = 0.95;
  ctx.strokeStyle = palette.primary;
  ctx.beginPath();
  ctx.arc(
    pose.x,
    pose.y,
    radius,
    -Math.PI / 2,
    -Math.PI / 2 + Math.PI * 2 * left,
  );
  ctx.stroke();
  ctx.restore();
}

function drawSprinkle(
  ctx: CanvasRenderingContext2D,
  sprinkle: Sprinkle,
  palette: Palette,
  now: number,
) {
  const pop = easeOutBack(Math.min(1, sprinkle.age / 0.35));
  const speed = Math.hypot(sprinkle.vx, sprinkle.vy);
  ctx.save();
  ctx.translate(sprinkle.x, sprinkle.y + Math.sin(now * 3 + sprinkle.id) * 1.5);
  if (speed > 40) {
    const stretch = 1 + Math.min(0.9, speed / 1400);
    ctx.rotate(Math.atan2(sprinkle.vy, sprinkle.vx));
    ctx.scale(stretch, 1 / Math.sqrt(stretch));
  } else {
    ctx.rotate(sprinkle.angle);
  }
  ctx.scale(pop, pop);
  ctx.fillStyle = palette.sprinkles[sprinkle.kind % palette.sprinkles.length];
  ctx.beginPath();
  ctx.roundRect(-9, -3.2, 18, 6.4, 3.2);
  ctx.fill();
  ctx.restore();
}

function drawWarning(
  ctx: CanvasRenderingContext2D,
  warning: TrackerWarning,
  palette: Palette,
  now: number,
) {
  const k = 1 - warning.left / TRACKER_WARNING;
  const pulse = 0.5 + 0.5 * Math.sin(now * 22);
  ctx.save();
  ctx.translate(warning.x, warning.y);
  ctx.rotate(Math.atan2(warning.ny, warning.nx));
  ctx.fillStyle = palette.danger;
  ctx.globalAlpha = 0.1 + 0.16 * pulse;
  ctx.beginPath();
  ctx.arc(0, 0, 24 + k * 14, -Math.PI / 2, Math.PI / 2);
  ctx.fill();
  ctx.globalAlpha = 0.55 + 0.45 * pulse;
  ctx.strokeStyle = palette.danger;
  ctx.lineWidth = 3;
  ctx.lineCap = "round";
  ctx.lineJoin = "round";
  ctx.beginPath();
  const x = 7 + k * 8;
  ctx.moveTo(x, -8);
  ctx.lineTo(x + 9, 0);
  ctx.lineTo(x, 8);
  ctx.stroke();
  ctx.restore();
}

function drawTracker(
  ctx: CanvasRenderingContext2D,
  tracker: Tracker,
  palette: Palette,
  now: number,
  near: number,
) {
  const r = TRACKER_RADIUS;
  const enter = easeOutBack(Math.min(1, tracker.age / 0.35));
  const fade = Math.max(
    0,
    Math.min(1, (tracker.patience - tracker.age) / GIVE_UP_FADE),
  );
  ctx.save();
  ctx.translate(tracker.x, tracker.y);
  ctx.scale(enter * (0.3 + 0.7 * fade), enter * (0.3 + 0.7 * fade));
  ctx.globalAlpha = fade;

  if (!tracker.lost && near > 0) {
    ctx.save();
    ctx.globalAlpha = fade * near * 0.65;
    ctx.strokeStyle = palette.danger;
    ctx.lineWidth = 2;
    ctx.beginPath();
    ctx.arc(0, 0, r + 6 + Math.sin(now * 14 + tracker.id) * 2, 0, Math.PI * 2);
    ctx.stroke();
    ctx.restore();
  }

  ctx.save();
  ctx.rotate(tracker.age * 0.7 + tracker.id);
  ctx.fillStyle = palette.cookie;
  ctx.beginPath();
  for (let k = 0; k < 14; k += 1) {
    const angle = (k / 14) * Math.PI * 2;
    const bump = r * (1 + 0.055 * Math.sin(k * 2.3 + tracker.id * 1.7));
    if (k === 0) ctx.moveTo(Math.cos(angle) * bump, Math.sin(angle) * bump);
    else ctx.lineTo(Math.cos(angle) * bump, Math.sin(angle) * bump);
  }
  ctx.closePath();
  ctx.fill();
  ctx.fillStyle = palette.dark;
  ctx.globalAlpha = fade * 0.55;
  for (let k = 0; k < 5; k += 1) {
    const angle = k * 1.26 + tracker.id;
    const distance = r * (0.62 + 0.12 * Math.sin(k * 3.1 + tracker.id));
    ctx.beginPath();
    ctx.arc(
      Math.cos(angle) * distance,
      Math.sin(angle) * distance,
      2 + (k % 2) * 0.8,
      0,
      Math.PI * 2,
    );
    ctx.fill();
  }
  ctx.restore();

  const blinking = (now + tracker.id * 1.37) % 3.1 < 0.12;
  const open = blinking ? 0.12 : 1;
  ctx.fillStyle = palette.light;
  ctx.beginPath();
  ctx.ellipse(0, -1, r * 0.48, r * 0.4 * open, 0, 0, Math.PI * 2);
  ctx.fill();
  if (!blinking) {
    const reach = r * 0.17;
    const px = Math.cos(tracker.look) * reach;
    const py = Math.sin(tracker.look) * reach * 0.8 - 1;
    ctx.fillStyle = palette.dark;
    ctx.beginPath();
    ctx.arc(px, py, r * 0.2, 0, Math.PI * 2);
    ctx.fill();
    ctx.fillStyle = palette.light;
    ctx.beginPath();
    ctx.arc(px - 1.3, py - 1.3, 1.2, 0, Math.PI * 2);
    ctx.fill();
  }
  if (tracker.lost) {
    ctx.fillStyle = palette.ink;
    ctx.font = `700 15px ${palette.font}`;
    ctx.textAlign = "center";
    ctx.textBaseline = "middle";
    ctx.fillText("?", Math.sin(now * 4 + tracker.id) * 3, -r - 10);
  }
  ctx.restore();
}

function drawGlasses(
  ctx: CanvasRenderingContext2D,
  glasses: Glasses,
  palette: Palette,
  now: number,
) {
  if (glasses.age > GLASSES_LIFE - 2 && Math.floor(now * 12) % 2 === 0) return;
  const pop = easeOutBack(Math.min(1, glasses.age / 0.4));
  ctx.save();
  ctx.translate(glasses.x, glasses.y + Math.sin(now * 3) * 3);
  ctx.scale(pop, pop);
  const glow = ctx.createRadialGradient(0, 0, 0, 0, 0, 38);
  glow.addColorStop(0, palette.primary);
  glow.addColorStop(1, invisible(palette.primary));
  ctx.globalAlpha = 0.28;
  ctx.fillStyle = glow;
  ctx.beginPath();
  ctx.arc(0, 0, 38, 0, Math.PI * 2);
  ctx.fill();
  ctx.globalAlpha = 0.85;
  ctx.strokeStyle = palette.primary;
  ctx.lineWidth = 2;
  ctx.setLineDash([4, 6]);
  ctx.lineDashOffset = -now * 30;
  ctx.beginPath();
  ctx.arc(0, 0, 26, 0, Math.PI * 2);
  ctx.stroke();
  ctx.setLineDash([]);
  ctx.globalAlpha = 1;
  ctx.rotate(Math.sin(now * 2.2) * 0.18);
  drawDisguise(ctx, palette, 40);
  ctx.restore();
}

function drawScan(
  ctx: CanvasRenderingContext2D,
  scan: Scan,
  width: number,
  height: number,
  palette: Palette,
  now: number,
) {
  const alongX = scan.axis === "x";
  const along = alongX ? width : height;
  const across = alongX ? height : width;
  const line = (at: number, from: number, to: number) => {
    if (alongX) {
      ctx.moveTo(at, from);
      ctx.lineTo(at, to);
    } else {
      ctx.moveTo(from, at);
      ctx.lineTo(to, at);
    }
  };
  const rect = (at: number, size: number, from: number, to: number) => {
    if (alongX) ctx.fillRect(at, from, size, to - from);
    else ctx.fillRect(from, at, to - from, size);
  };
  const lane = (alpha: number) => {
    ctx.globalAlpha = alpha * 0.08;
    ctx.fillStyle = palette.ink;
    rect(0, along, scan.gapFrom, scan.gapTo);
    ctx.globalAlpha = alpha * 0.45;
    ctx.strokeStyle = palette.ink;
    ctx.lineWidth = 1.5;
    ctx.setLineDash([6, 8]);
    ctx.lineDashOffset = -now * 40 * scan.dir;
    ctx.beginPath();
    for (const edge of [scan.gapFrom, scan.gapTo]) {
      if (alongX) {
        ctx.moveTo(0, edge);
        ctx.lineTo(width, edge);
      } else {
        ctx.moveTo(edge, 0);
        ctx.lineTo(edge, height);
      }
    }
    ctx.stroke();
    ctx.setLineDash([]);
  };

  ctx.save();
  ctx.lineCap = "round";
  if (scan.warn > 0) {
    const k = 1 - scan.warn / SCAN_WARNING;
    const blink = 0.4 + 0.6 * (0.5 + 0.5 * Math.sin(now * 16));
    lane(blink);
    // The line charges up at its edge, from the far ends toward the gap,
    // with arrows the way it will sweep.
    const charge = easeOut(Math.min(1, k * 1.5));
    const start = scan.dir > 0 ? 3 : along - 3;
    const lowEnd = scan.gapFrom * (1 - charge);
    const highEnd = scan.gapTo + (across - scan.gapTo) * charge;
    ctx.strokeStyle = palette.danger;
    for (const [width, alpha] of [
      [18, 0.22],
      [5, 1],
    ]) {
      ctx.globalAlpha = blink * alpha;
      ctx.lineWidth = width;
      ctx.beginPath();
      line(start, lowEnd, scan.gapFrom);
      line(start, scan.gapTo, highEnd);
      ctx.stroke();
    }
    const point = (at: number, side: number): [number, number] =>
      alongX ? [at, side] : [side, at];
    const tip = start + scan.dir * (16 + 10 * k);
    ctx.globalAlpha = blink * 0.85;
    ctx.lineWidth = 2.5;
    ctx.lineJoin = "round";
    ctx.beginPath();
    for (let side = 45; side < across - 20; side += 90) {
      const charged =
        (side > lowEnd && side < scan.gapFrom - 14) ||
        (side > scan.gapTo + 14 && side < highEnd);
      if (!charged) continue;
      ctx.moveTo(...point(tip - scan.dir * 6, side - 7));
      ctx.lineTo(...point(tip, side));
      ctx.lineTo(...point(tip - scan.dir * 6, side + 7));
    }
    ctx.stroke();
  } else {
    const at = scan.at;
    const passed = scan.dir > 0 ? at / along : 1 - at / along;
    lane(Math.max(0, 1 - passed * 1.4));
    const tail = 120 * scan.dir;
    const glow = alongX
      ? ctx.createLinearGradient(at - tail, 0, at, 0)
      : ctx.createLinearGradient(0, at - tail, 0, at);
    glow.addColorStop(0, invisible(palette.danger));
    glow.addColorStop(1, palette.danger);
    ctx.globalAlpha = 0.3;
    ctx.fillStyle = glow;
    const back = scan.dir > 0 ? at - tail : at;
    rect(back, Math.abs(tail), 0, scan.gapFrom);
    rect(back, Math.abs(tail), scan.gapTo, across);
    ctx.strokeStyle = palette.danger;
    ctx.globalAlpha = 0.28;
    ctx.lineWidth = 12;
    ctx.beginPath();
    line(at, 0, scan.gapFrom);
    line(at, scan.gapTo, across);
    ctx.stroke();
    ctx.globalAlpha = 1;
    ctx.lineWidth = 2.5;
    ctx.beginPath();
    line(at, 0, scan.gapFrom);
    line(at, scan.gapTo, across);
    ctx.stroke();
    ctx.fillStyle = palette.danger;
    for (const edge of [scan.gapFrom, scan.gapTo]) {
      ctx.beginPath();
      if (alongX) ctx.arc(at, edge, 4, 0, Math.PI * 2);
      else ctx.arc(edge, at, 4, 0, Math.PI * 2);
      ctx.fill();
    }
  }
  ctx.restore();
}

function drawParticles(ctx: CanvasRenderingContext2D, fx: Effects) {
  for (const particle of fx.particles) {
    const k = particle.age / particle.life;
    ctx.save();
    ctx.globalAlpha = 1 - k * k;
    ctx.translate(particle.x, particle.y);
    ctx.rotate(particle.angle);
    ctx.fillStyle = particle.color;
    const size = particle.size * (1 - k * 0.4);
    ctx.beginPath();
    if (particle.shape === "sprinkle") {
      ctx.roundRect(-size / 2, -size * 0.18, size, size * 0.36, size * 0.18);
    } else if (particle.shape === "crumb") {
      ctx.moveTo(-size * 0.5, -size * 0.3);
      ctx.lineTo(size * 0.45, -size * 0.4);
      ctx.lineTo(size * 0.1, size * 0.5);
      ctx.closePath();
    } else {
      ctx.arc(0, 0, size * 0.25, 0, Math.PI * 2);
    }
    ctx.fill();
    ctx.restore();
  }
}

function drawRings(ctx: CanvasRenderingContext2D, fx: Effects) {
  ctx.save();
  for (const ring of fx.rings) {
    const k = ring.age / ring.life;
    ctx.globalAlpha = (1 - k) * 0.9;
    ctx.strokeStyle = ring.color;
    ctx.lineWidth = ring.width * (1 - k * 0.6);
    ctx.beginPath();
    ctx.arc(
      ring.x,
      ring.y,
      ring.from + (ring.to - ring.from) * easeOut(k),
      0,
      Math.PI * 2,
    );
    ctx.stroke();
  }
  ctx.restore();
}

function drawLabels(
  ctx: CanvasRenderingContext2D,
  fx: Effects,
  palette: Palette,
) {
  ctx.save();
  ctx.textAlign = "center";
  ctx.textBaseline = "middle";
  ctx.lineJoin = "round";
  for (const label of fx.labels) {
    const k = label.age / label.life;
    const scale =
      k < 0.12
        ? 0.6 + (k / 0.12) * 0.55
        : k < 0.25
          ? 1.15 - ((k - 0.12) / 0.13) * 0.15
          : 1;
    ctx.save();
    ctx.globalAlpha = k < 0.7 ? 1 : 1 - (k - 0.7) / 0.3;
    ctx.translate(label.x, label.y - easeOut(k) * 28);
    ctx.scale(scale, scale);
    ctx.font = `700 ${label.size}px ${palette.font}`;
    ctx.strokeStyle = palette.paper;
    ctx.lineWidth = 4;
    ctx.strokeText(label.text, 0, 0);
    ctx.fillStyle = label.color;
    ctx.fillText(label.text, 0, 0);
    ctx.restore();
  }
  ctx.restore();
}

function drawSight(
  ctx: CanvasRenderingContext2D,
  sight: { x: number; y: number },
  pose: DonutPose,
  palette: Palette,
  now: number,
) {
  ctx.save();
  ctx.strokeStyle = palette.ink;
  ctx.fillStyle = palette.ink;
  const distance = Math.hypot(sight.x - pose.x, sight.y - pose.y);
  if (distance > pose.radius + 14) {
    ctx.globalAlpha = 0.14;
    ctx.lineWidth = 1.5;
    ctx.setLineDash([2, 6]);
    ctx.beginPath();
    ctx.moveTo(pose.x, pose.y);
    ctx.lineTo(sight.x, sight.y);
    ctx.stroke();
    ctx.setLineDash([]);
  }
  ctx.globalAlpha = 0.55;
  ctx.lineWidth = 1.5;
  ctx.beginPath();
  ctx.arc(sight.x, sight.y, 7 + Math.sin(now * 6) * 1, 0, Math.PI * 2);
  ctx.stroke();
  ctx.beginPath();
  ctx.arc(sight.x, sight.y, 1.6, 0, Math.PI * 2);
  ctx.fill();
  ctx.restore();
}

/** The window's edges warm up as a tracker closes in. */
function drawDanger(
  ctx: CanvasRenderingContext2D,
  width: number,
  height: number,
  nearest: number,
  palette: Palette,
) {
  const level = Math.max(0, Math.min(1, 1 - (nearest - 50) / 170));
  if (level <= 0) return;
  const inner = Math.min(width, height) * 0.35;
  const outer = Math.hypot(width, height) / 2;
  const glow = ctx.createRadialGradient(
    width / 2,
    height / 2,
    inner,
    width / 2,
    height / 2,
    outer,
  );
  glow.addColorStop(0, invisible(palette.danger));
  glow.addColorStop(1, palette.danger);
  ctx.globalAlpha = level * 0.3;
  ctx.fillStyle = glow;
  ctx.fillRect(0, 0, width, height);
  ctx.globalAlpha = 1;
}

/**
 * The color at zero alpha, for gradient stops: plain "transparent" is black
 * at zero alpha, and a gradient to it darkens on the way.
 */
function invisible(color: string): string {
  const channels = color.match(/^rgba?\(([^)]+)\)$/)?.[1].split(/[\s,/]+/);
  if (!channels || channels.length < 3) return "transparent";
  return `rgba(${channels[0]}, ${channels[1]}, ${channels[2]}, 0)`;
}

export function easeOut(k: number) {
  return 1 - (1 - k) ** 3;
}

export function easeOutBack(k: number) {
  const c = 1.9;
  return 1 + (c + 1) * (k - 1) ** 3 + c * (k - 1) ** 2;
}
