import { AnimatePresence, motion, useReducedMotion } from "motion/react";
import { useCallback, useEffect, useRef, useState } from "react";
import { useTranslation } from "react-i18next";
import { DonutGame, type GameLaunch } from "@/components/donut-game/donut-game";
import {
  DISGUISE_EDGE,
  DISGUISE_PARTS,
  type DisguisePart,
} from "@/components/icons/disguise";
import { type AttentionState, targetPage } from "@/lib/app-attention";
import { tether } from "@/lib/donut-physics";
import { MOTION_EASE_OUT } from "@/lib/motion";
import { playUiSound } from "@/lib/ui-sounds";
import { cn } from "@/lib/utils";
import { LOGO_RING, Logo } from "./icons/logo";
import { StatusDot, WaitingBadge } from "./rail-badges";
import type { AppPage } from "./rail-nav";
import { FOCUS_RING } from "./ui/focus-ring";
import { Tooltip, TooltipContent, TooltipTrigger } from "./ui/tooltip";

const CLICK_THRESHOLD = 5;
const CLICK_WINDOW_MS = 2000;
/** A press that moves this far is a pull, not a click. */
const PULL_THRESHOLD = 6;
const DISGUISE_MS = 6000;
/** The tether's spring back: a jelly wobble. */
const WOBBLE = { frequency: 30, damping: 0.28 };

interface TetherShape {
  x: number;
  y: number;
  stretch: number;
  angle: number;
}

const REST: TetherShape = { x: 0, y: 0, stretch: 0, angle: 0 };

function tetherTransform({ x, y, stretch, angle }: TetherShape): string {
  if (x === 0 && y === 0 && stretch === 0) return "";
  return `translate(${x.toFixed(2)}px, ${y.toFixed(2)}px) rotate(${angle}rad) scale(${(1 + stretch).toFixed(4)}, ${(1 - stretch * 0.45).toFixed(4)}) rotate(${-angle}rad)`;
}

const DISGUISE_FILL: Record<NonNullable<DisguisePart["fill"]>, string> = {
  paper: "var(--background)",
  nose: "var(--chart-1)",
  ink: "currentColor",
};

/**
 * Groucho glasses: the donut goes undercover, as an antidetect browser's
 * logo should. Drawn in the theme's colors, with a background-colored edge
 * so it reads over the donut.
 */
function DonutDisguise() {
  const reduceMotion = useReducedMotion();
  return (
    <motion.svg
      aria-hidden="true"
      viewBox="0 0 24 24"
      data-slot="donut-disguise"
      className="pointer-events-none absolute -inset-0.5 overflow-visible"
      initial={
        reduceMotion ? { opacity: 0 } : { opacity: 0, y: -4, scale: 0.6 }
      }
      animate={{ opacity: 1, y: 0, scale: 1 }}
      exit={reduceMotion ? { opacity: 0 } : { opacity: 0, y: 3, scale: 0.9 }}
      transition={
        reduceMotion
          ? { duration: 0.2 }
          : { type: "spring", stiffness: 520, damping: 22 }
      }
    >
      <g
        fill="var(--background)"
        stroke="var(--background)"
        strokeWidth={DISGUISE_EDGE}
        strokeLinecap="round"
        strokeLinejoin="round"
      >
        {DISGUISE_PARTS.map((part) => (
          <path key={part.d} d={part.d} />
        ))}
      </g>
      <g stroke="currentColor" strokeLinecap="round" strokeLinejoin="round">
        {DISGUISE_PARTS.map((part) => (
          <path
            key={part.d}
            d={part.d}
            fill={part.fill ? DISGUISE_FILL[part.fill] : "none"}
            strokeWidth={part.width}
          />
        ))}
      </g>
    </motion.svg>
  );
}

const HALO_SPRINKLES = 10;
const HALO_COLORS = [
  "bg-chart-1",
  "bg-chart-2",
  "bg-chart-3",
  "bg-chart-4",
  "bg-chart-5",
];

/**
 * The calm form of the fifth click, for reduced motion: sprinkles appear
 * around the logo and fade away. Nothing moves.
 */
function SprinkleHalo({ onDone }: { onDone: () => void }) {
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
            key={angle}
            style={{
              width: 7,
              height: 2.5,
              transform: `translate(${x}px, ${y}px) rotate(${(angle * 180) / Math.PI + 90 + (index % 3) * 25}deg)`,
            }}
            className={cn(
              "absolute rounded-full",
              HALO_COLORS[index % HALO_COLORS.length],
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

/**
 * The Donut logo at the top of the rail. A click from another page goes
 * home to Profiles. On Profiles, quick clicks swell it until the fifth pops
 * it out of the rail; a pull past its elastic tether tears it out by hand.
 * Out of the rail it opens `DonutGame` over the window, and flies back in
 * when the game closes. Under reduced motion the fifth click only rings it
 * with sprinkles. Option- or Alt-click puts it in disguise for a few seconds.
 *
 * What needs the person (`useAppAttention`) sits on its corner: a count of
 * waiting agents, or a dot for a problem not seen yet. A click then goes
 * there instead, unless the person is on that page already.
 */
export function RailLogo({
  currentPage,
  onNavigate,
  attention,
  onOpenAttention,
}: {
  currentPage: AppPage;
  onNavigate: (page: AppPage) => void;
  attention: AttentionState;
  onOpenAttention: () => void;
}) {
  const { t, i18n } = useTranslation();
  const reduceMotion = useReducedMotion() ?? false;
  const buttonRef = useRef<HTMLButtonElement>(null);
  const tetherRef = useRef<HTMLSpanElement>(null);
  const logoRef = useRef<HTMLSpanElement>(null);
  const clicks = useRef<number[]>([]);
  const resetTimer = useRef<number | null>(null);
  const pull = useRef<{
    id: number;
    x: number;
    y: number;
    pulled: boolean;
    torn: boolean;
  } | null>(null);
  const suppressClick = useRef(false);
  const shape = useRef<TetherShape>(REST);
  const wobbleFrame = useRef(0);
  const [isPressed, setIsPressed] = useState(false);
  /**
   * Clicks toward the pop on the Profiles page. Each grows the logo by 25%,
   * so step 4 has doubled it; the fifth click pops it out.
   */
  const [growStep, setGrowStep] = useState(0);
  const [wobbleKey, setWobbleKey] = useState(0);
  /** Wiggles earned by the cheat code, which arrives by keyboard by nature. */
  const [cheerKey, setCheerKey] = useState(0);
  const [launch, setLaunch] = useState<GameLaunch | null>(null);
  const [landed, setLanded] = useState(false);
  const [halo, setHalo] = useState(0);
  const [disguised, setDisguised] = useState(false);
  const [tipOpen, setTipOpen] = useState(false);
  const out = launch !== null && !landed;

  const resetStreak = useCallback(() => {
    clicks.current = [];
    setGrowStep(0);
    if (resetTimer.current !== null) {
      window.clearTimeout(resetTimer.current);
      resetTimer.current = null;
    }
  }, []);

  const paintTether = useCallback((next: TetherShape) => {
    shape.current = next;
    if (tetherRef.current) {
      tetherRef.current.style.transform = tetherTransform(next);
    }
  }, []);

  /** Let go short of tearing: the logo snaps back and wobbles. */
  const springBack = useCallback(() => {
    cancelAnimationFrame(wobbleFrame.current);
    const state = { ...shape.current, vx: 0, vy: 0, vs: 0 };
    const k = WOBBLE.frequency ** 2;
    const c = 2 * WOBBLE.damping * WOBBLE.frequency;
    let last = performance.now();
    const step = (now: number) => {
      const dt = Math.min(0.032, (now - last) / 1000);
      last = now;
      state.vx += (-k * state.x - c * state.vx) * dt;
      state.vy += (-k * state.y - c * state.vy) * dt;
      state.vs += (-k * state.stretch - c * state.vs) * dt;
      state.x += state.vx * dt;
      state.y += state.vy * dt;
      state.stretch += state.vs * dt;
      const still =
        Math.hypot(state.x, state.y) < 0.05 &&
        Math.abs(state.stretch) < 0.002 &&
        Math.hypot(state.vx, state.vy) < 2;
      if (still) {
        paintTether(REST);
        return;
      }
      paintTether(state);
      wobbleFrame.current = requestAnimationFrame(step);
    };
    wobbleFrame.current = requestAnimationFrame(step);
  }, [paintTether]);

  /** Where the logo sits and how big it is drawn, for the game to take over. */
  const measureLogo = useCallback((): GameLaunch | null => {
    const button = buttonRef.current;
    const logo = logoRef.current;
    if (!button || !logo) return null;
    const rect = button.getBoundingClientRect();
    return {
      x: rect.left + rect.width / 2,
      y: rect.top + rect.height / 2,
      radius: (logo.offsetWidth / 2) * LOGO_RING,
      scale: 1 + growStep * 0.25,
    };
  }, [growStep]);

  const popOut = useCallback(() => {
    const logo = measureLogo();
    if (!logo) return;
    setLaunch(logo);
    resetStreak();
    playUiSound("launch");
  }, [measureLogo, resetStreak]);

  const handleClick = useCallback(
    (event: React.MouseEvent<HTMLButtonElement>) => {
      if (suppressClick.current) {
        suppressClick.current = false;
        return;
      }
      if (event.altKey) {
        setDisguised((current) => !current);
        return;
      }
      if (attention.target && targetPage(attention.target) !== currentPage) {
        onOpenAttention();
        resetStreak();
        return;
      }
      // Any click from elsewhere in the app goes back to Profiles. The donut
      // only plays at home, so normal navigation never feeds the streak.
      if (currentPage !== "profiles") {
        onNavigate("profiles");
        resetStreak();
        return;
      }
      // Enter or Space on the focused logo (detail 0) never counts.
      if (event.detail === 0 || launch) return;

      const now = Date.now();
      clicks.current = clicks.current.filter((t) => now - t < CLICK_WINDOW_MS);
      clicks.current.push(now);
      if (clicks.current.length >= CLICK_THRESHOLD) {
        if (reduceMotion) {
          resetStreak();
          setHalo((n) => n + 1);
          playUiSound("toggleOn");
        } else {
          popOut();
        }
        return;
      }
      if (!reduceMotion) {
        setGrowStep(Math.min(clicks.current.length, CLICK_THRESHOLD - 1));
        setWobbleKey((k) => k + 1);
      }
      if (resetTimer.current !== null) window.clearTimeout(resetTimer.current);
      resetTimer.current = window.setTimeout(resetStreak, CLICK_WINDOW_MS);
    },
    [
      attention.target,
      currentPage,
      launch,
      onNavigate,
      onOpenAttention,
      popOut,
      reduceMotion,
      resetStreak,
    ],
  );

  const handlePointerDown = (event: React.PointerEvent<HTMLButtonElement>) => {
    setIsPressed(true);
    // A pull released off the logo fires no click to swallow.
    suppressClick.current = false;
    if (event.button !== 0 || launch || reduceMotion) return;
    cancelAnimationFrame(wobbleFrame.current);
    paintTether(REST);
    pull.current = {
      id: event.pointerId,
      x: event.clientX,
      y: event.clientY,
      pulled: false,
      torn: false,
    };
    event.currentTarget.setPointerCapture(event.pointerId);
  };

  const handlePointerMove = (event: React.PointerEvent<HTMLButtonElement>) => {
    const current = pull.current;
    if (!current || current.torn || event.pointerId !== current.id) return;
    const dx = event.clientX - current.x;
    const dy = event.clientY - current.y;
    if (!current.pulled) {
      if (Math.hypot(dx, dy) < PULL_THRESHOLD) return;
      current.pulled = true;
      suppressClick.current = true;
    }
    const next = tether(dx, dy);
    if (!next.torn) {
      paintTether(next);
      return;
    }
    current.torn = true;
    const logo = measureLogo();
    paintTether(REST);
    if (!logo) return;
    setLaunch({ ...logo, x: logo.x + next.x, y: logo.y + next.y });
    resetStreak();
    playUiSound("launch");
  };

  const handlePointerUp = (event: React.PointerEvent<HTMLButtonElement>) => {
    setIsPressed(false);
    const current = pull.current;
    if (!current || event.pointerId !== current.id) return;
    pull.current = null;
    if (current.pulled && !current.torn) springBack();
  };

  const handleLand = useCallback(() => {
    setLanded(true);
    playUiSound("drop");
    tetherRef.current?.animate(
      [
        { transform: "scale(1.25, 0.75)" },
        { transform: "scale(0.92, 1.08)", offset: 0.45 },
        { transform: "none" },
      ],
      {
        duration: 420,
        easing: `cubic-bezier(${MOTION_EASE_OUT.join(",")})`,
      },
    );
  }, []);

  const handleDone = useCallback(() => {
    setLaunch(null);
    setLanded(false);
  }, []);

  // Leaving Profiles mid-streak drops the growth, so the logo is never left
  // oversized.
  useEffect(() => {
    if (currentPage !== "profiles" || reduceMotion) resetStreak();
  }, [currentPage, reduceMotion, resetStreak]);

  useEffect(() => {
    if (!reduceMotion) return;
    cancelAnimationFrame(wobbleFrame.current);
    paintTether(REST);
    setLaunch(null);
    setLanded(false);
  }, [reduceMotion, paintTether]);

  // The cheat code (see useKonamiCode) is received with the same wiggle a
  // click earns, so the donut visibly takes the credit.
  useEffect(() => {
    if (reduceMotion) return;
    const onCheatCode = () => setCheerKey((k) => k + 1);
    window.addEventListener("donut-cheat-code", onCheatCode);
    return () => {
      window.removeEventListener("donut-cheat-code", onCheatCode);
    };
  }, [reduceMotion]);

  useEffect(() => {
    if (!disguised) return;
    const timer = window.setTimeout(() => setDisguised(false), DISGUISE_MS);
    return () => window.clearTimeout(timer);
  }, [disguised]);

  useEffect(
    () => () => {
      cancelAnimationFrame(wobbleFrame.current);
      if (resetTimer.current !== null) window.clearTimeout(resetTimer.current);
    },
    [],
  );

  const grow = 1 + growStep * 0.25;
  const needs = [
    ...(attention.count > 0
      ? [t("appAttention.waiting", { count: attention.count })]
      : []),
    ...[...new Set(attention.marks.map((mark) => mark.kind))].map((kind) =>
      t(`appAttention.${kind}`),
    ),
  ];
  const needsText =
    needs.length > 0
      ? new Intl.ListFormat(i18n.language, { type: "unit" }).format(needs)
      : null;
  return (
    <>
      <Tooltip
        delayDuration={300}
        open={needsText !== null && tipOpen}
        onOpenChange={setTipOpen}
      >
        <TooltipTrigger asChild>
          <button
            ref={buttonRef}
            type="button"
            data-slot="rail-logo"
            aria-label={
              needsText
                ? t("appAttention.logoLabel", { what: needsText })
                : t("header.donutLogo")
            }
            className={cn(
              "relative grid size-7 shrink-0 cursor-pointer touch-none place-items-center rounded-md bg-transparent text-foreground select-none [@media(max-height:460px)]:size-6",
              FOCUS_RING,
            )}
            onClick={handleClick}
            onPointerDown={handlePointerDown}
            onPointerMove={handlePointerMove}
            onPointerUp={handlePointerUp}
            onPointerCancel={handlePointerUp}
            onPointerLeave={() => setIsPressed(false)}
          >
            <span
              aria-hidden="true"
              className={cn(
                "pointer-events-none absolute inset-1 rounded-full bg-foreground/5 transition-opacity duration-200",
                out ? "opacity-100" : "opacity-0",
              )}
            />
            <span
              ref={tetherRef}
              className="inline-grid place-items-center"
              style={{ visibility: out ? "hidden" : undefined }}
            >
              {/* Survives clicks (no `key`), so the growth animates smoothly
              across the wiggle layer's remounts. */}
              <span
                style={{
                  transform: reduceMotion
                    ? "none"
                    : `scale(${isPressed ? grow * 0.9 : grow})`,
                }}
                className="inline-grid place-items-center transition-transform duration-300 ease-out motion-reduce:transition-none"
              >
                <span
                  ref={logoRef}
                  key={`${wobbleKey}:${cheerKey}`}
                  className={cn(
                    "relative inline-grid place-items-center",
                    !isPressed &&
                      (wobbleKey > 0 || cheerKey > 0) &&
                      "animate-[wiggle_0.3s_ease-in-out]",
                  )}
                >
                  <Logo className="size-5 will-change-transform" />
                  <AnimatePresence>
                    {disguised ? <DonutDisguise key="disguise" /> : null}
                  </AnimatePresence>
                </span>
              </span>
            </span>
            {halo > 0 ? (
              <SprinkleHalo key={halo} onDone={() => setHalo(0)} />
            ) : null}
            <WaitingBadge count={attention.count} testId="rail-logo-badge" />
            <StatusDot
              shown={attention.count === 0 && attention.marks.length > 0}
              tone="destructive"
              testId="rail-logo-mark"
            />
          </button>
        </TooltipTrigger>
        <TooltipContent side="right">{needsText}</TooltipContent>
      </Tooltip>
      {launch ? (
        <DonutGame
          launch={launch}
          home={buttonRef}
          onLand={handleLand}
          onDone={handleDone}
        />
      ) : null}
    </>
  );
}
