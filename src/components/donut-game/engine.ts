import {
  type CaughtBy,
  createGame,
  DISGUISE_SECONDS,
  type GameState,
  movePlayer,
  multiplier,
  PLAYER_RADIUS,
  resizeGame,
  stepGame,
} from "@/lib/donut-game";
import { playUiSound } from "@/lib/ui-sounds";
import {
  type DonutPose,
  drawScene,
  easeOut,
  makeSprites,
  type Palette,
  readPalette,
  type Sprites,
} from "./draw";
import { Effects } from "./effects";
import { react } from "./reactions";

/** Where the rail logo was when it opened the game. */
export interface GameLaunch {
  x: number;
  y: number;
  /** The logo's ring radius in the rail, and the scale it was drawn at. */
  radius: number;
  scale: number;
}

export type Phase =
  | "opening"
  | "title"
  | "countdown"
  | "play"
  | "paused"
  | "caught"
  | "over"
  | "closing";

export interface RoundResult {
  score: number;
  best: number;
  record: boolean;
  time: number;
  collected: number;
  eaten: number;
  by: CaughtBy;
}

/** What the engine tells the page around it. */
export interface EngineView {
  phase: (phase: Phase) => void;
  score: (score: number) => void;
  multiplier: (value: number) => void;
  undercover: (share: number) => void;
  /** 3, 2, 1, then 0 for "go", and -1 when nothing shows. */
  count: (value: number) => void;
  result: (result: RoundResult | null) => void;
  text: (key: "dodged" | "undercover" | "multiplier", value?: number) => string;
  /** The donut is back in the rail. */
  home: () => { x: number; y: number } | null;
  done: () => void;
}

export const TITLE_RADIUS = 46;
export const CLOSE_MS = 620;
const OPEN_MS = 820;
const COUNT_MS = 560;
const CAUGHT_MS = 1200;
const BEST_KEY = "donut.undetectedBest";
const MOVE_KEYS: Record<string, [number, number]> = {
  arrowleft: [-1, 0],
  arrowright: [1, 0],
  arrowup: [0, -1],
  arrowdown: [0, 1],
  a: [-1, 0],
  d: [1, 0],
  w: [0, -1],
  s: [0, 1],
};

export function readBest(): number {
  try {
    return Number(localStorage.getItem(BEST_KEY)) || 0;
  } catch {
    return 0;
  }
}

function writeBest(score: number) {
  try {
    localStorage.setItem(BEST_KEY, String(score));
  } catch {
    // A best score is a nicety; a blocked store forgets it.
  }
}

function easeInOut(k: number) {
  return k < 0.5 ? 4 * k ** 3 : 1 - (-2 * k + 2) ** 3 / 2;
}

interface Flight {
  x: number;
  y: number;
  radius: number;
  angle: number;
}

/** A swoop from `from` to `to`: sideways first, then into place. */
function fly(pose: DonutPose, from: Flight, to: Flight, k: number) {
  const t = easeInOut(k);
  const a = (1 - t) ** 2;
  const b = 2 * (1 - t) * t;
  const c = t ** 2;
  pose.x = a * from.x + b * to.x + c * to.x;
  pose.y = a * from.y + b * from.y + c * to.y;
  pose.radius = from.radius + (to.radius - from.radius) * t;
  pose.angle = from.angle + (to.angle - from.angle) * easeOut(k);
}

/**
 * Runs the game on a canvas: the phases from the logo's flight in to its
 * flight home, the input, the springs that make the donut wobble, and one
 * frame loop. React only hears about what it draws (`EngineView`).
 */
export class GameEngine {
  private readonly ctx: CanvasRenderingContext2D;
  private palette: Palette;
  private sprites: Sprites;
  private dpr = window.devicePixelRatio || 1;
  private width = window.innerWidth;
  private height = window.innerHeight;
  private phase: Phase = "opening";
  private since = performance.now();
  private pausedAt = 0;
  private resumeTo: Phase = "play";
  private state: GameState | null = null;
  private readonly fx = new Effects();
  private pointer: { x: number; y: number } | null = null;
  private readonly keys = new Set<string>();
  private keyboard = false;
  private readonly pose: DonutPose;
  private previous: { x: number; y: number };
  private readonly size: { value: number; velocity: number };
  private readonly squash = { value: 0, velocity: 0, axis: Math.PI / 2 };
  private from: Flight;
  private count = -1;
  private shownScore = 0;
  private shownMultiplier = 1;
  private shownDisguise = 0;
  private hitStop = 0;
  private confettiAt = 0;
  private last = performance.now();
  private frame = 0;
  private finished = false;
  private readonly cleanups: (() => void)[] = [];

  constructor(
    private readonly canvas: HTMLCanvasElement,
    private readonly root: HTMLElement,
    private readonly launch: GameLaunch,
    private readonly view: EngineView,
  ) {
    const ctx = canvas.getContext("2d");
    if (!ctx) throw new Error("No 2D canvas");
    this.ctx = ctx;
    this.palette = readPalette(root);
    this.sprites = makeSprites(this.palette, this.dpr);
    const radius = launch.radius * launch.scale;
    this.pose = {
      x: launch.x,
      y: launch.y,
      radius,
      angle: 0,
      squash: 0,
      squashAxis: 0,
      disguise: 0,
      glitch: 0,
    };
    this.previous = { x: launch.x, y: launch.y };
    this.size = { value: radius, velocity: 0 };
    this.from = { x: launch.x, y: launch.y, radius, angle: 0 };
    this.resize();
    this.listen();
    this.frame = requestAnimationFrame(this.tick);
  }

  destroy() {
    this.finished = true;
    cancelAnimationFrame(this.frame);
    for (const cleanup of this.cleanups) cleanup();
  }

  /** A new round, from the title or after the last one. */
  start = () => {
    const { fx, palette } = this;
    for (const tracker of this.state?.trackers ?? []) {
      fx.burst(tracker.x, tracker.y, [palette.cookie], 10, {
        shape: "crumb",
        speed: [80, 260],
        size: [5, 9],
        gravity: 700,
      });
    }
    for (const sprinkle of this.state?.sprinkles ?? []) {
      fx.ring(sprinkle.x, sprinkle.y, palette.ink, { from: 10, to: 2 });
    }
    const at =
      this.phase === "title"
        ? { x: this.width / 2, y: this.height / 2 }
        : this.pose;
    this.state = createGame({
      width: this.width,
      height: this.height,
      seed: Math.floor(Math.random() * 2 ** 31),
      x: at.x,
      y: at.y,
    });
    this.count = -1;
    this.shownScore = 0;
    this.shownMultiplier = 1;
    this.shownDisguise = 0;
    this.confettiAt = 0;
    this.pose.glitch = 0;
    this.view.score(0);
    this.view.multiplier(1);
    this.view.undercover(0);
    this.view.result(null);
    this.go("countdown");
  };

  /** The donut flies back into the rail and the game closes. */
  close = () => {
    if (this.phase === "closing") return;
    const { pose } = this;
    this.from = {
      x: pose.x,
      y: pose.y,
      radius: pose.radius,
      angle: pose.angle,
    };
    this.setCount(-1);
    this.view.undercover(0);
    this.go("closing");
    playUiSound("close");
  };

  private go(next: Phase) {
    this.phase = next;
    this.since = performance.now();
    this.view.phase(next);
  }

  private pause = () => {
    if (this.phase !== "play" && this.phase !== "countdown") return;
    this.resumeTo = this.phase;
    this.pausedAt = performance.now();
    this.keys.clear();
    this.phase = "paused";
    this.view.phase("paused");
  };

  private resume() {
    if (this.phase !== "paused") return;
    this.since += performance.now() - this.pausedAt;
    this.phase = this.resumeTo;
    this.view.phase(this.resumeTo);
  }

  private setCount(value: number) {
    if (value === this.count) return;
    this.count = value;
    this.view.count(value);
  }

  private resize = () => {
    const dpr = window.devicePixelRatio || 1;
    this.width = window.innerWidth;
    this.height = window.innerHeight;
    this.canvas.width = Math.round(this.width * dpr);
    this.canvas.height = Math.round(this.height * dpr);
    this.fx.grid.resize(this.width, this.height);
    if (this.state) resizeGame(this.state, this.width, this.height);
    if (dpr !== this.dpr) {
      this.dpr = dpr;
      this.sprites = makeSprites(this.palette, dpr);
    }
  };

  private listen() {
    const on = <E extends Event>(
      target: EventTarget,
      type: string,
      handler: (event: E) => void,
      capture = false,
    ) => {
      const listener = handler as EventListener;
      target.addEventListener(type, listener, capture);
      this.cleanups.push(() =>
        target.removeEventListener(type, listener, capture),
      );
    };
    on(window, "keydown", this.onKeyDown, true);
    on<KeyboardEvent>(
      window,
      "keyup",
      (event) => this.keys.delete(event.key.toLowerCase()),
      true,
    );
    on(window, "resize", this.resize);
    on(window, "blur", this.pause);
    on(document, "visibilitychange", () => {
      if (document.visibilityState === "hidden") this.pause();
    });
    on<PointerEvent>(this.root, "pointermove", (event) => {
      this.pointer = { x: event.clientX, y: event.clientY };
      this.keyboard = false;
    });
    on<PointerEvent>(this.root, "pointerdown", (event) => {
      if (event.button !== 0) return;
      if ((event.target as Element | null)?.closest("button")) return;
      this.pointer = { x: event.clientX, y: event.clientY };
      this.keyboard = false;
      if (this.phase === "title") this.start();
      else if (this.phase === "paused") this.resume();
    });

    const themeWatch = new MutationObserver(() => {
      this.palette = readPalette(this.root);
      this.sprites = makeSprites(this.palette, this.dpr);
    });
    themeWatch.observe(document.documentElement, {
      attributes: true,
      attributeFilter: ["style", "class", "data-theme"],
    });
    this.cleanups.push(() => themeWatch.disconnect());

    // A dialog that opens underneath means the app wants the person.
    const dialogCheck = window.setInterval(() => {
      if (document.querySelector('[data-slot="dialog-overlay"]')) this.close();
    }, 500);
    this.cleanups.push(() => window.clearInterval(dialogCheck));
  }

  private onKeyDown = (event: KeyboardEvent) => {
    // App shortcuts pass; a dialog they open closes the game.
    if (event.metaKey || event.ctrlKey || event.altKey) return;
    event.stopPropagation();
    const key = event.key.toLowerCase();
    if (key === "escape") {
      event.preventDefault();
      this.close();
    } else if (MOVE_KEYS[key]) {
      event.preventDefault();
      this.keys.add(key);
      this.keyboard = true;
    } else if (key === "p") {
      if (this.phase === "paused") this.resume();
      else this.pause();
    } else if (key === " " || key === "enter") {
      if (this.phase === "title") {
        event.preventDefault();
        this.start();
      } else if (this.phase === "paused") {
        event.preventDefault();
        this.resume();
      }
    }
  };

  /** Where the donut is headed: the pointer, or a step along the keys. */
  private target() {
    const player = this.state?.player ?? this.pose;
    if (!this.keyboard) return this.pointer ?? { x: player.x, y: player.y };
    let x = 0;
    let y = 0;
    for (const key of this.keys) {
      const move = MOVE_KEYS[key];
      if (move) {
        x += move[0];
        y += move[1];
      }
    }
    const length = Math.hypot(x, y);
    if (length === 0) return { x: player.x, y: player.y };
    return {
      x: player.x + (x / length) * 160,
      y: player.y + (y / length) * 160,
    };
  }

  private punch = (amount: number, axis = Math.PI / 2) => {
    this.squash.axis = axis;
    this.squash.velocity += amount * 18;
  };

  private land() {
    const { fx, pose, palette } = this;
    fx.trail = [];
    this.punch(0.34);
    fx.ring(pose.x, pose.y, palette.ink, {
      from: TITLE_RADIUS,
      to: TITLE_RADIUS * 3.4,
      life: 0.65,
      width: 2.5,
    });
    fx.burst(pose.x, pose.y, palette.sprinkles, 16, {
      speed: [220, 560],
      gravity: 900,
    });
    fx.grid.wave(pose.x, pose.y, 1.6);
    playUiSound("drop");
  }

  private followPlayer(state: GameState, now: number) {
    const { player } = state;
    const pose = this.pose;
    pose.x = player.x;
    pose.y = player.y;
    pose.angle = player.angle;
    const wearing =
      player.disguise <= 0
        ? 0
        : player.disguise < 1.2 && Math.floor(now / 90) % 2 === 0
          ? 0.35
          : 1;
    pose.disguise += (wearing - pose.disguise) * 0.35;
    if (pose.disguise < 0.01) pose.disguise = 0;
  }

  private play(state: GameState, dt: number, now: number) {
    const stage = {
      fx: this.fx,
      palette: this.palette,
      pose: this.pose,
      punch: this.punch,
      freeze: (seconds: number) => {
        this.hitStop = seconds;
      },
      text: (key: "dodged" | "undercover") => this.view.text(key),
    };
    for (const event of stepGame(state, this.target(), dt)) {
      react(event, stage);
      if (event.kind === "caught") {
        this.pose.glitch = 1;
        this.view.undercover(0);
        this.go("caught");
      }
    }
    this.followPlayer(state, now);
    if (this.phase !== "play") return;
    if (this.shownScore !== state.score) {
      this.shownScore = state.score;
      this.view.score(state.score);
    }
    const disguise = state.player.disguise / DISGUISE_SECONDS;
    if (disguise !== this.shownDisguise) {
      this.shownDisguise = disguise;
      this.view.undercover(disguise);
    }
    const m = state.comboLeft > 0 ? multiplier(state.combo) : 1;
    if (m !== this.shownMultiplier) {
      if (m > this.shownMultiplier) {
        const { pose, fx, palette } = this;
        fx.label(
          pose.x,
          pose.y - pose.radius - 26,
          this.view.text("multiplier", m),
          palette.primary,
          24,
        );
        fx.ring(pose.x, pose.y, palette.primary, {
          from: pose.radius,
          to: pose.radius * 4,
          life: 0.55,
          width: 2.5,
        });
        playUiSound("toggleOn");
      }
      this.shownMultiplier = m;
      this.view.multiplier(m);
    }
  }

  private finishRound(state: GameState) {
    const previous = readBest();
    const record = state.score > previous;
    if (record) {
      writeBest(state.score);
      this.confettiAt = performance.now() + 950;
    }
    this.view.result({
      score: state.score,
      best: Math.max(previous, state.score),
      record,
      time: state.time,
      collected: state.collected,
      eaten: state.eaten,
      by: state.caughtBy ?? "tracker",
    });
    this.go("over");
  }

  private confetti() {
    for (const [x, direction] of [
      [0, -Math.PI / 3.2],
      [this.width, -Math.PI + Math.PI / 3.2],
    ]) {
      this.fx.burst(x, this.height * 0.62, this.palette.sprinkles, 44, {
        speed: [700, 1250],
        size: [9, 14],
        life: [1.6, 2.4],
        gravity: 1000,
        direction,
        spread: 0.9,
      });
    }
    playUiSound("success");
  }

  private tick = (now: number) => {
    if (this.finished) return;
    const real = Math.min(0.05, Math.max(0, (now - this.last) / 1000));
    this.last = now;
    let dt = real;
    if (this.hitStop > 0) {
      this.hitStop -= real;
      dt = 0;
    }
    const elapsed = now - this.since;
    const { pose, state } = this;
    const center = { x: this.width / 2, y: this.height / 2 };
    let sight: { x: number; y: number } | null = null;
    let gridAlpha = 1;
    let veil = 0;
    let sizeTarget = PLAYER_RADIUS;
    let timeScale = 1;

    switch (this.phase) {
      case "opening": {
        const k = Math.min(1, elapsed / OPEN_MS);
        fly(
          pose,
          this.from,
          { ...center, radius: TITLE_RADIUS, angle: Math.PI * 5 },
          k,
        );
        this.size.value = pose.radius;
        gridAlpha = easeOut(k);
        if (k >= 1) {
          pose.angle %= Math.PI * 2;
          this.land();
          this.go("title");
        }
        break;
      }
      case "title":
        pose.x = center.x;
        pose.y = center.y + Math.sin(now / 450) * 5;
        pose.angle += 0.35 * real;
        sizeTarget = TITLE_RADIUS;
        break;
      case "countdown":
        if (!state) break;
        if (elapsed >= COUNT_MS * 3) {
          this.setCount(0);
          this.fx.grid.wave(pose.x, pose.y, 1.4);
          this.fx.ring(pose.x, pose.y, this.palette.ink, {
            from: PLAYER_RADIUS,
            to: 220,
            life: 0.6,
            width: 3,
          });
          playUiSound("toggleOn");
          this.go("play");
        } else {
          const left = 3 - Math.floor(elapsed / COUNT_MS);
          if (left !== this.count) {
            this.setCount(left);
            this.fx.grid.wave(center.x, center.y - 120, 0.6);
            playUiSound("tap");
          }
        }
        movePlayer(state, this.target(), dt);
        this.followPlayer(state, now);
        break;
      case "play":
        if (!state) break;
        this.play(state, dt, now);
        if (this.count === 0 && elapsed > 650) this.setCount(-1);
        if (!this.keyboard && this.pointer) sight = this.pointer;
        break;
      case "paused":
        dt = 0;
        timeScale = 0;
        break;
      case "caught":
        if (!state) break;
        timeScale =
          elapsed < 380 ? 0.1 : 0.1 + Math.min(1, (elapsed - 380) / 700) * 0.6;
        stepGame(state, this.target(), dt * timeScale);
        this.followPlayer(state, now);
        pose.glitch = Math.max(0, 1 - elapsed / 900);
        if (elapsed >= CAUGHT_MS) this.finishRound(state);
        break;
      case "over":
        if (state) {
          stepGame(state, this.target(), dt * 0.5);
          this.followPlayer(state, now);
        }
        pose.glitch = Math.random() < 0.025 ? 0.7 : 0;
        veil = 0.8 * easeOut(Math.min(1, elapsed / 600));
        if (this.confettiAt > 0 && now >= this.confettiAt) {
          this.confettiAt = 0;
          this.confetti();
        }
        break;
      case "closing": {
        const k = Math.min(1, elapsed / CLOSE_MS);
        const home = this.view.home() ?? this.launch;
        fly(
          pose,
          this.from,
          {
            ...home,
            radius: this.launch.radius,
            angle: this.from.angle - Math.PI * 4,
          },
          k,
        );
        this.size.value = pose.radius;
        pose.disguise = 0;
        pose.glitch = 0;
        gridAlpha = 1 - easeOut(k);
        if (k >= 1) {
          this.finished = true;
          this.view.done();
          return;
        }
        break;
      }
    }

    this.stepSprings(real, sizeTarget);
    if (this.phase !== "title" && this.phase !== "paused") {
      this.fx.follow(pose.x, pose.y);
    }
    if (dt > 0 || this.phase === "caught") {
      this.fx.step(real * timeScale);
      const pushers: [number, number, number, number][] = [
        [pose.x, pose.y, pose.radius * 6, 1500],
      ];
      for (const tracker of state?.trackers ?? []) {
        pushers.push([tracker.x, tracker.y, 90, 600]);
      }
      this.fx.grid.step(real * timeScale, pushers);
    }

    const showWorld =
      this.phase !== "opening" &&
      this.phase !== "title" &&
      this.phase !== "closing";
    this.ctx.setTransform(this.dpr, 0, 0, this.dpr, 0, 0);
    drawScene(
      this.ctx,
      {
        width: this.width,
        height: this.height,
        now: now / 1000,
        state: showWorld ? state : null,
        pose,
        sight,
        gridAlpha,
        veil,
      },
      this.fx,
      this.palette,
      this.sprites,
    );
    this.frame = requestAnimationFrame(this.tick);
  };

  /** Size and squash ride on springs, so every change wobbles. */
  private stepSprings(dt: number, sizeTarget: number) {
    const { pose, size, squash } = this;
    if (
      this.phase !== "opening" &&
      this.phase !== "closing" &&
      this.phase !== "paused"
    ) {
      size.velocity +=
        (260 * (sizeTarget - size.value) - 16 * size.velocity) * dt;
      size.value += size.velocity * dt;
      pose.radius = Math.max(4, size.value);
    }
    squash.velocity += (-420 * squash.value - 13 * squash.velocity) * dt;
    squash.value += squash.velocity * dt;
    pose.squash = squash.value;
    pose.squashAxis = squash.axis;
    if (dt > 0) {
      // A fast donut stretches the way it travels.
      const vx = (pose.x - this.previous.x) / dt;
      const vy = (pose.y - this.previous.y) / dt;
      const stretch = Math.min(0.2, Math.hypot(vx, vy) / 5200);
      if (stretch > Math.abs(squash.value)) {
        pose.squash = -stretch;
        pose.squashAxis = Math.atan2(vy, vx);
      }
    }
    this.previous = { x: pose.x, y: pose.y };
  }
}
