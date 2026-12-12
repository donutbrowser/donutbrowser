import { motion } from "motion/react";
import { useEffect, useRef } from "react";
import { createPortal } from "react-dom";
import { useTranslation } from "react-i18next";
import { Logo } from "@/components/icons/logo";
import {
  type Bumper,
  bop,
  createBody,
  type DonutWorld,
  donutTransform,
  type Impact,
  onFloor,
  type PointerSample,
  releaseVelocity,
  SPRINKLE_LENGTH,
  SPRINKLE_STAY,
  SPRINKLE_WIDTH,
  type Sprinkle,
  spawnSprinkles,
  speedOf,
  sprinkleOpacity,
  stepDonut,
  stepHome,
  stepShape,
  stepSprinkle,
} from "@/lib/donut-physics";
import { MOTION_EASE_OUT } from "@/lib/motion";
import { playUiSound } from "@/lib/ui-sounds";
import { cn } from "@/lib/utils";

/** How a donut leaves the rail. */
export interface DonutLaunch {
  /** Center, viewport px. */
  x: number;
  y: number;
  /** The logo's own radius and the scale it is drawn at as it leaves. */
  radius: number;
  scale: number;
  vx: number;
  vy: number;
  spin: number;
  /** The pointer that pulled it out of the rail, still holding it. */
  pointer?: { id: number; x: number; y: number };
}

/** Out of the rail, the donut grows to this many times the logo. */
const TOY_SIZE = 1.8;
const SPRINKLE_POOL = 64;
const PING_POOL = 6;
const SPRINKLE_COLORS = [
  "bg-chart-1",
  "bg-chart-2",
  "bg-chart-3",
  "bg-chart-4",
  "bg-chart-5",
];
const BEST_KEY = "donut.keepyUppyBest";
/** A press that moves this far grabs the donut instead of bopping it. */
const DRAG_THRESHOLD = 6;
const BUMPER_COOLDOWN_MS = 140;
/** Distinct rail icons hit in one flight that pay out the jackpot. */
const JACKPOT_ICONS = 5;
/** A donut at rest this long goes home. */
const REST_MS = 2200;
/** Untouched this long, it goes home wherever it is. */
const IDLE_MS = 12000;
const EASE_OUT = `cubic-bezier(${MOTION_EASE_OUT.join(",")})`;

function readBest(): number {
  try {
    return Number(localStorage.getItem(BEST_KEY)) || 0;
  } catch {
    return 0;
  }
}

function writeBest(count: number) {
  try {
    localStorage.setItem(BEST_KEY, String(count));
  } catch {
    // A best score is a nicety; a blocked store forgets it.
  }
}

/** The rail icons the donut bounces off, in rail order. */
function findBumpers(): { items: HTMLElement[]; bumpers: Bumper[] } {
  const items: HTMLElement[] = [];
  const bumpers: Bumper[] = [];
  for (const item of document.querySelectorAll<HTMLElement>(
    "[data-rail-bumper]",
  )) {
    const rect = item.getBoundingClientRect();
    if (rect.width === 0) continue;
    const y = rect.top + rect.height / 2;
    // An item scrolled out of the rail's list is not in play.
    const clip = item.closest("[data-rail-scroll]")?.getBoundingClientRect();
    if (clip && (y < clip.top || y > clip.bottom)) continue;
    items.push(item);
    bumpers.push({
      x: rect.left + rect.width / 2,
      y,
      radius: rect.width / 2,
    });
  }
  return { items, bumpers };
}

/** A rail icon jumps; its neighbours follow, smaller and later. */
function ripple(items: HTMLElement[], hit: number, strength: number) {
  items.forEach((item, index) => {
    const distance = Math.abs(index - hit);
    const icon = item.querySelector("svg");
    if (distance > 3 || !icon) return;
    const amount = strength * 0.55 ** distance;
    const turn = (index % 2 === 0 ? 1 : -1) * 18 * amount;
    icon.animate(
      [
        { transform: "none" },
        {
          transform: `scale(${1 + 0.55 * amount}) rotate(${turn}deg)`,
          offset: 0.3,
        },
        {
          transform: `scale(${1 - 0.12 * amount}) rotate(${-turn / 3}deg)`,
          offset: 0.65,
        },
        { transform: "none" },
      ],
      { duration: 520, delay: distance * 55, easing: EASE_OUT },
    );
  });
}

/** Every rail icon in turn, top to bottom: a hop, or a full turn. */
function wave(items: HTMLElement[], spin: boolean) {
  items.forEach((item, index) => {
    const icon = item.querySelector("svg");
    if (!icon) return;
    icon.animate(
      spin
        ? [
            { transform: "none" },
            { transform: "scale(1.4) rotate(180deg)", offset: 0.45 },
            { transform: "rotate(360deg)" },
          ]
        : [
            { transform: "none" },
            { transform: "translateX(3px) scale(1.3)", offset: 0.35 },
            { transform: "none" },
          ],
      { duration: spin ? 720 : 420, delay: index * 45, easing: EASE_OUT },
    );
  });
}

/**
 * The rail logo, out of the rail: a donut that can be thrown, bopped into
 * the air (a streak of bops is counted), bounced off the window edges and
 * the rail icons (five icons in one flight pay out), and that sheds
 * sprinkles when it lands hard. It flies home when it has rested a moment,
 * after a while untouched, on Escape, when a dialog opens, or when the
 * empty logo spot is clicked (`recall`).
 *
 * Decorative and pointer-only: the layer is hidden from assistive tech and
 * passes every pointer event through, except on the donut itself.
 */
export function DonutToy({
  launch,
  home,
  disguise,
  recall,
  onLand,
  onDone,
}: {
  launch: DonutLaunch;
  /** The rail logo button: home, and where the donut lands. */
  home: React.RefObject<HTMLElement | null>;
  /** Drawn over the donut. */
  disguise?: React.ReactNode;
  /** Changes to a new value to send the donut home. */
  recall: number;
  /** The donut is home: the rail shows its logo again. */
  onLand: () => void;
  /** The last sprinkle has faded: the layer can go. */
  onDone: () => void;
}) {
  const { t } = useTranslation();
  const donutRef = useRef<HTMLDivElement>(null);
  const comboRef = useRef<HTMLSpanElement>(null);
  const comboTextRef = useRef<HTMLSpanElement>(null);
  const noteRef = useRef<HTMLSpanElement>(null);
  const jackpotRef = useRef<HTMLSpanElement>(null);
  const sprinkleRefs = useRef<(HTMLSpanElement | null)[]>([]);
  const pingRefs = useRef<(HTMLSpanElement | null)[]>([]);
  const recallRef = useRef<() => void>(() => undefined);
  const latest = useRef({ t, onLand, onDone, home });
  latest.current = { t, onLand, onDone, home };

  const recallSeen = useRef(recall);
  useEffect(() => {
    if (recall === recallSeen.current) return;
    recallSeen.current = recall;
    recallRef.current();
  }, [recall]);

  useEffect(() => {
    const donut = donutRef.current;
    if (!donut) return;
    const body = createBody({
      x: launch.x,
      y: launch.y,
      radius: launch.radius * TOY_SIZE,
      vx: launch.vx,
      vy: launch.vy,
      spin: launch.spin,
      scale: launch.scale / TOY_SIZE,
    });
    const world: DonutWorld = {
      width: window.innerWidth,
      height: window.innerHeight,
      bumpers: [],
    };
    let railItems: HTMLElement[] = [];
    const measure = () => {
      world.width = window.innerWidth;
      world.height = window.innerHeight;
      const found = findBumpers();
      railItems = found.items;
      world.bumpers = found.bumpers;
    };
    measure();

    let mode: "free" | "held" | "home" | "landed" = launch.pointer
      ? "held"
      : "free";
    let held: {
      id: number;
      offsetX: number;
      offsetY: number;
      x: number;
      y: number;
      samples: PointerSample[];
    } | null = launch.pointer
      ? {
          id: launch.pointer.id,
          offsetX: launch.pointer.x - body.x,
          offsetY: launch.pointer.y - body.y,
          x: launch.pointer.x,
          y: launch.pointer.y,
          samples: [],
        }
      : null;
    let press: { id: number; x: number; y: number; combo: number } | null =
      null;
    let combo = 0;
    const flight = new Set<number>();
    let jackpotPaid = false;
    const bumperHitAt = new Map<number, number>();
    let lastTouch = performance.now();
    let restingSince: number | null = null;
    let finished = false;

    const sprinkles: (Sprinkle | null)[] = Array(SPRINKLE_POOL).fill(null);
    const shown: boolean[] = Array(SPRINKLE_POOL).fill(false);
    let nextSprinkle = 0;
    let nextPing = 0;

    const spawn = (list: Sprinkle[]) => {
      for (const sprinkle of list) {
        sprinkles[nextSprinkle] = sprinkle;
        nextSprinkle = (nextSprinkle + 1) % SPRINKLE_POOL;
      }
    };

    const ping = (bumper: Bumper) => {
      const ring = pingRefs.current[nextPing];
      nextPing = (nextPing + 1) % PING_POOL;
      if (!ring) return;
      const size = bumper.radius * 2;
      const at = `translate(${bumper.x - size / 2}px, ${bumper.y - size / 2}px)`;
      ring.style.width = `${size}px`;
      ring.style.height = `${size}px`;
      ring.animate(
        [
          { transform: `${at} scale(0.6)`, opacity: 0.6 },
          { transform: `${at} scale(1.8)`, opacity: 0 },
        ],
        { duration: 480, easing: EASE_OUT },
      );
    };

    const float = (
      label: HTMLElement | null,
      text: string,
      x: number,
      y: number,
    ) => {
      if (!label) return;
      label.textContent = text;
      const at = (dy: number, scale: number) =>
        `translate(${x}px, ${y + dy}px) translate(-50%, -100%) scale(${scale})`;
      label.animate(
        [
          { transform: at(0, 0.7), opacity: 0 },
          { transform: at(-6, 1.1), opacity: 1, offset: 0.15 },
          { transform: at(-12, 1), opacity: 1, offset: 0.7 },
          { transform: at(-30, 1), opacity: 0 },
        ],
        { duration: 1500, easing: EASE_OUT },
      );
    };

    const setCombo = (count: number) => {
      combo = count;
      const label = comboRef.current;
      const text = comboTextRef.current;
      if (!label || !text) return;
      if (count < 2) {
        label.style.opacity = "0";
        return;
      }
      label.style.opacity = "1";
      text.textContent = latest.current.t("easterEgg.donut.combo", { count });
      text.animate(
        [
          { transform: "scale(1.5)" },
          { transform: "scale(0.92)", offset: 0.5 },
          { transform: "scale(1)" },
        ],
        { duration: 320, easing: EASE_OUT },
      );
    };

    const endCombo = (show: boolean) => {
      const count = combo;
      setCombo(0);
      if (!show || count < 3) return;
      const best = readBest();
      const record = count > best;
      if (record) {
        writeBest(count);
        playUiSound("success");
      }
      float(
        noteRef.current,
        record
          ? latest.current.t("easterEgg.donut.best", { count })
          : latest.current.t("easterEgg.donut.combo", { count }),
        body.x,
        body.y - body.radius - 6,
      );
    };

    const land = () => {
      if (combo > 0) endCombo(true);
      flight.clear();
      jackpotPaid = false;
    };

    const payJackpot = (bumper: Bumper) => {
      jackpotPaid = true;
      wave(railItems, true);
      for (const item of world.bumpers) {
        spawn(
          spawnSprinkles(
            {
              x: item.x + item.radius,
              y: item.y,
              nx: 0.6,
              ny: -0.8,
              speed: 900,
            },
            4,
          ),
        );
      }
      playUiSound("success");
      float(
        jackpotRef.current,
        latest.current.t("easterEgg.donut.jackpot"),
        bumper.x + bumper.radius + 34,
        bumper.y + 8,
      );
    };

    const handleImpact = (impact: Impact, now: number) => {
      if (typeof impact.target === "number") {
        const index = impact.target;
        if (now - (bumperHitAt.get(index) ?? -Infinity) < BUMPER_COOLDOWN_MS) {
          return;
        }
        bumperHitAt.set(index, now);
        const bumper = world.bumpers[index];
        ripple(railItems, index, Math.min(1, 0.5 + impact.speed / 1600));
        ping(bumper);
        spawn(spawnSprinkles(impact, 3));
        playUiSound("toggleOn");
        flight.add(index);
        if (
          !jackpotPaid &&
          flight.size >= Math.min(JACKPOT_ICONS, world.bumpers.length)
        ) {
          payJackpot(bumper);
        }
        return;
      }
      if (impact.speed > 320) {
        spawn(
          spawnSprinkles(impact, Math.min(9, Math.round(impact.speed / 260))),
        );
      }
      if (impact.speed > 700) playUiSound("drop");
      if (impact.target === "bottom") land();
    };

    const homeSpot = () => {
      const rect = latest.current.home.current?.getBoundingClientRect();
      return rect
        ? { x: rect.left + rect.width / 2, y: rect.top + rect.height / 2 }
        : { x: body.x, y: body.y };
    };

    const goHome = () => {
      if (mode === "home" || mode === "landed") return;
      mode = "home";
      held = null;
      press = null;
      donut.style.cursor = "";
      endCombo(false);
      if (onFloor(body, world)) body.vy = -650;
      // Sprinkles on the floor fade as the donut leaves.
      for (const sprinkle of sprinkles) {
        if (sprinkle && sprinkle.rested >= 0) {
          sprinkle.rested = Math.max(sprinkle.rested, SPRINKLE_STAY);
        }
      }
    };
    recallRef.current = goHome;

    const finish = () => {
      if (finished) return;
      finished = true;
      cancelAnimationFrame(frame);
      if (mode !== "landed") latest.current.onLand();
      latest.current.onDone();
    };

    const paintSprinkles = () => {
      for (let i = 0; i < SPRINKLE_POOL; i += 1) {
        const sprinkle = sprinkles[i];
        const element = sprinkleRefs.current[i];
        if (!element) continue;
        const opacity = sprinkle ? sprinkleOpacity(sprinkle) : 0;
        if (!sprinkle || opacity <= 0) {
          sprinkles[i] = null;
          if (shown[i]) {
            element.style.opacity = "0";
            shown[i] = false;
          }
          continue;
        }
        shown[i] = true;
        element.style.opacity = opacity.toFixed(3);
        element.style.transform = `translate3d(${(sprinkle.x - SPRINKLE_LENGTH / 2).toFixed(2)}px, ${(sprinkle.y - SPRINKLE_WIDTH / 2).toFixed(2)}px, 0) rotate(${sprinkle.angle.toFixed(3)}rad)`;
      }
    };

    let last = performance.now();
    let frame = 0;
    const tick = (now: number) => {
      const dt = Math.min(0.04, Math.max(0, (now - last) / 1000));
      last = now;

      if (mode === "held" && held) {
        // A far grab glides under the pointer instead of jumping to it.
        const reach = body.radius * 0.8;
        const offset = Math.hypot(held.offsetX, held.offsetY);
        if (offset > reach) {
          const keep = Math.max(reach / offset, Math.exp(-14 * dt));
          held.offsetX *= keep;
          held.offsetY *= keep;
        }
        const r = body.radius * body.scale;
        const x = Math.min(world.width - r, Math.max(r, held.x - held.offsetX));
        const y = Math.min(
          world.height - r,
          Math.max(r, held.y - held.offsetY),
        );
        if (dt > 0) {
          const follow = Math.min(1, 20 * dt);
          body.vx += ((x - body.x) / dt - body.vx) * follow;
          body.vy += ((y - body.y) / dt - body.vy) * follow;
        }
        body.x = x;
        body.y = y;
        // Dragged, it turns the way it travels, as if rolling on the air.
        body.spin +=
          ((body.vx / body.radius) * 0.4 - body.spin) * Math.min(1, 8 * dt);
        body.angle += body.spin * dt;
        stepShape(body, dt);
      } else if (mode === "home") {
        if (stepHome(body, homeSpot(), dt, 1 / TOY_SIZE)) {
          mode = "landed";
          donut.style.visibility = "hidden";
          latest.current.onLand();
        }
      } else if (mode === "free") {
        for (const impact of stepDonut(body, dt, world)) {
          handleImpact(impact, now);
        }
        if (onFloor(body, world)) {
          land();
          if (speedOf(body) < 12 && Math.abs(body.spin) < 1) {
            restingSince ??= now;
            if (now - restingSince > REST_MS) goHome();
          } else {
            restingSince = null;
          }
        } else {
          restingSince = null;
        }
        if (now - lastTouch > IDLE_MS) goHome();
      }

      for (const sprinkle of sprinkles) {
        if (sprinkle) stepSprinkle(sprinkle, dt, world);
      }
      paintSprinkles();

      if (mode === "landed") {
        if (sprinkles.every((sprinkle) => sprinkle === null)) {
          finish();
          return;
        }
      } else {
        donut.style.transform = donutTransform(body);
        const label = comboRef.current;
        if (label && combo >= 2) {
          label.style.transform = `translate3d(${body.x.toFixed(1)}px, ${(body.y - body.radius * body.scale - 8).toFixed(1)}px, 0) translate(-50%, -100%)`;
        }
      }
      frame = requestAnimationFrame(tick);
    };

    const onPointerDown = (event: PointerEvent) => {
      if (event.button !== 0 || press || held || mode === "landed") return;
      event.preventDefault();
      try {
        donut.setPointerCapture(event.pointerId);
      } catch {
        // The pointer is already gone.
      }
      lastTouch = performance.now();
      if (mode === "home") mode = "free";
      press = {
        id: event.pointerId,
        x: event.clientX,
        y: event.clientY,
        combo,
      };
      const airborne = !onFloor(body, world);
      bop(body, event.clientX, event.clientY);
      setCombo(airborne ? combo + 1 : 1);
      spawn(
        spawnSprinkles(
          {
            x: body.x,
            y: body.y + body.radius,
            nx: 0,
            ny: 1,
            speed: 260,
          },
          2,
        ),
      );
      playUiSound("tap");
    };

    const onPointerMove = (event: PointerEvent) => {
      if (held && event.pointerId === held.id) {
        held.x = event.clientX;
        held.y = event.clientY;
        const now = performance.now();
        held.samples.push({ t: now, x: event.clientX, y: event.clientY });
        while (held.samples.length > 2 && now - held.samples[0].t > 120) {
          held.samples.shift();
        }
        return;
      }
      if (
        press &&
        event.pointerId === press.id &&
        Math.hypot(event.clientX - press.x, event.clientY - press.y) >
          DRAG_THRESHOLD
      ) {
        // A drag, not a bop: take the bop back and pick the donut up.
        setCombo(press.combo);
        held = {
          id: press.id,
          offsetX: event.clientX - body.x,
          offsetY: event.clientY - body.y,
          x: event.clientX,
          y: event.clientY,
          samples: [],
        };
        press = null;
        mode = "held";
        donut.style.cursor = "grabbing";
      }
    };

    const onPointerUp = (event: PointerEvent) => {
      if (held && event.pointerId === held.id) {
        const now = performance.now();
        const throwVelocity = releaseVelocity(held.samples, now);
        body.vx = throwVelocity.vx;
        body.vy = throwVelocity.vy;
        held = null;
        mode = "free";
        lastTouch = now;
        donut.style.cursor = "";
        return;
      }
      if (press && event.pointerId === press.id) press = null;
    };

    const onKeyDown = (event: KeyboardEvent) => {
      if (event.key === "Escape") goHome();
    };
    const onVisibility = () => {
      if (document.visibilityState === "hidden") finish();
    };
    const onResize = () => {
      measure();
      body.x = Math.min(
        world.width - body.radius,
        Math.max(body.radius, body.x),
      );
      body.y = Math.min(
        world.height - body.radius,
        Math.max(body.radius, body.y),
      );
    };
    // A modal dialog means the person has moved on.
    const dialogCheck = window.setInterval(() => {
      if (document.querySelector('[data-slot="dialog-overlay"]')) goHome();
    }, 500);
    const railScroll = document.querySelector("[data-rail-scroll]");

    donut.addEventListener("pointerdown", onPointerDown);
    window.addEventListener("pointermove", onPointerMove);
    window.addEventListener("pointerup", onPointerUp);
    window.addEventListener("pointercancel", onPointerUp);
    window.addEventListener("keydown", onKeyDown);
    window.addEventListener("resize", onResize);
    window.addEventListener("blur", goHome);
    document.addEventListener("visibilitychange", onVisibility);
    railScroll?.addEventListener("scroll", measure, { passive: true });

    if (!launch.pointer) wave(railItems, false);
    donut.style.transform = donutTransform(body);
    frame = requestAnimationFrame(tick);

    return () => {
      finished = true;
      cancelAnimationFrame(frame);
      window.clearInterval(dialogCheck);
      donut.removeEventListener("pointerdown", onPointerDown);
      window.removeEventListener("pointermove", onPointerMove);
      window.removeEventListener("pointerup", onPointerUp);
      window.removeEventListener("pointercancel", onPointerUp);
      window.removeEventListener("keydown", onKeyDown);
      window.removeEventListener("resize", onResize);
      window.removeEventListener("blur", goHome);
      document.removeEventListener("visibilitychange", onVisibility);
      railScroll?.removeEventListener("scroll", measure);
    };
  }, [launch]);

  const size = launch.radius * TOY_SIZE * 2;
  return createPortal(
    <div
      aria-hidden="true"
      data-slot="donut-toy"
      className="pointer-events-none fixed inset-0 z-[65] overflow-hidden"
    >
      {Array.from({ length: PING_POOL }, (_, index) => (
        <span
          key={index}
          ref={(node) => {
            pingRefs.current[index] = node;
          }}
          className="absolute top-0 left-0 rounded-full bg-foreground/15 opacity-0"
        />
      ))}
      {Array.from({ length: SPRINKLE_POOL }, (_, index) => (
        <span
          key={index}
          ref={(node) => {
            sprinkleRefs.current[index] = node;
          }}
          style={{ width: SPRINKLE_LENGTH, height: SPRINKLE_WIDTH }}
          className={cn(
            "absolute top-0 left-0 rounded-full opacity-0 will-change-transform",
            SPRINKLE_COLORS[index % SPRINKLE_COLORS.length],
          )}
        />
      ))}
      <div
        ref={donutRef}
        data-slot="donut-toy-donut"
        style={{ width: size, height: size }}
        className="pointer-events-auto absolute top-0 left-0 grid cursor-grab touch-none place-items-center text-foreground will-change-transform select-none"
      >
        <Logo className="size-full" />
        {disguise}
      </div>
      <span
        ref={comboRef}
        className="absolute top-0 left-0 opacity-0 transition-opacity duration-150"
      >
        <span
          ref={comboTextRef}
          className="inline-block rounded-md bg-background/90 px-1 text-xs font-semibold text-foreground tabular-nums"
        />
      </span>
      <span
        ref={noteRef}
        className="absolute top-0 left-0 rounded-md bg-background/90 px-1 text-xs font-semibold whitespace-nowrap text-foreground tabular-nums opacity-0"
      />
      <span
        ref={jackpotRef}
        className="absolute top-0 left-0 rounded-md bg-background/90 px-1 text-xs font-semibold whitespace-nowrap text-foreground opacity-0"
      />
    </div>,
    document.body,
  );
}

const HALO_SPRINKLES = 10;

/**
 * The toy's calm form, for reduced motion: sprinkles appear around the logo
 * and fade away. Nothing moves.
 */
export function SprinkleHalo({ onDone }: { onDone: () => void }) {
  return (
    <span
      aria-hidden="true"
      className="pointer-events-none absolute inset-0 grid place-items-center"
    >
      {Array.from({ length: HALO_SPRINKLES }, (_, index) => {
        const angle = (index / HALO_SPRINKLES) * Math.PI * 2;
        const x = Math.cos(angle) * 15;
        const y = Math.sin(angle) * 15;
        return (
          <motion.span
            key={index}
            style={{
              width: SPRINKLE_LENGTH,
              height: SPRINKLE_WIDTH,
              transform: `translate(${x}px, ${y}px) rotate(${(angle * 180) / Math.PI + 90 + (index % 3) * 25}deg)`,
            }}
            className={cn(
              "absolute rounded-full",
              SPRINKLE_COLORS[index % SPRINKLE_COLORS.length],
            )}
            initial={{ opacity: 0 }}
            animate={{ opacity: [0, 1, 1, 0] }}
            transition={{
              duration: 2.4,
              times: [0, 0.2, 0.75, 1],
              delay: index * 0.04,
              ease: "easeOut",
            }}
            onAnimationComplete={
              index === HALO_SPRINKLES - 1 ? onDone : undefined
            }
          />
        );
      })}
    </span>
  );
}
