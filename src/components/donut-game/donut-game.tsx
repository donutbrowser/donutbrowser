import { AnimatePresence, motion } from "motion/react";
import { useEffect, useRef, useState } from "react";
import { createPortal } from "react-dom";
import { useTranslation } from "react-i18next";
import { MOTION_EASE_IN, MOTION_EASE_OUT } from "@/lib/motion";
import { cn } from "@/lib/utils";
import { CaughtCard, Countdown, Hud, PausedCard, TitleCard } from "./cards";
import {
  CLOSE_MS,
  GameEngine,
  type GameLaunch,
  type Phase,
  type RoundResult,
  readBest,
} from "./engine";

export type { GameLaunch };

/**
 * The game behind the rail logo, over the whole window. It opens out of the
 * logo like an iris, plays rounds of "eat the sprinkles, dodge the trackers"
 * until the donut is detected, and flies back into the rail on Escape or
 * Leave. `GameEngine` draws it on one canvas; React draws the cards.
 */
export function DonutGame({
  launch,
  home,
  onLand,
  onDone,
}: {
  launch: GameLaunch;
  /** The rail logo button: where the donut flies back to. */
  home: React.RefObject<HTMLElement | null>;
  /** The donut is home: the rail shows its logo again. */
  onLand: () => void;
  /** The game has closed. */
  onDone: () => void;
}) {
  const { t } = useTranslation();
  const rootRef = useRef<HTMLDivElement>(null);
  const canvasRef = useRef<HTMLCanvasElement>(null);
  const barRef = useRef<HTMLSpanElement>(null);
  const engineRef = useRef<GameEngine | null>(null);
  const [phase, setPhase] = useState<Phase>("opening");
  const [score, setScore] = useState(0);
  const [multiplier, setMultiplier] = useState(1);
  const [undercover, setUndercover] = useState(false);
  const [count, setCount] = useState(-1);
  const [result, setResult] = useState<RoundResult | null>(null);
  const [best, setBest] = useState(readBest);
  const latest = useRef({ t, onLand, onDone, home });
  latest.current = { t, onLand, onDone, home };

  useEffect(() => {
    const canvas = canvasRef.current;
    const root = rootRef.current;
    if (!canvas || !root) return;
    const engine = new GameEngine(canvas, root, launch, {
      phase: setPhase,
      score: setScore,
      multiplier: setMultiplier,
      undercover: (share) => {
        setUndercover(share > 0);
        if (barRef.current) barRef.current.style.transform = `scaleX(${share})`;
      },
      count: setCount,
      result: (next) => {
        setResult(next);
        if (next) setBest(next.best);
      },
      text: (key, value) =>
        latest.current.t(`easterEgg.game.${key}`, { value }),
      home: () => {
        const rect = latest.current.home.current?.getBoundingClientRect();
        return rect
          ? { x: rect.left + rect.width / 2, y: rect.top + rect.height / 2 }
          : null;
      },
      done: () => {
        latest.current.home.current?.focus({ preventScroll: true });
        latest.current.onLand();
        latest.current.onDone();
      },
    });
    engineRef.current = engine;
    root.focus({ preventScroll: true });
    return () => {
      engine.destroy();
      engineRef.current = null;
    };
    // One engine for the life of the game; `launch` is where it began.
  }, [launch]);

  const reach = Math.hypot(window.screen.width, window.screen.height) * 1.2;
  const iris = (open: boolean) =>
    `circle(${open ? reach : 0}px at ${launch.x}px ${launch.y}px)`;
  const closing = phase === "closing";
  const irisMotion = {
    initial: { clipPath: iris(false) },
    animate: { clipPath: iris(!closing) },
    transition: closing
      ? { duration: CLOSE_MS / 1000, ease: MOTION_EASE_IN }
      : { duration: 0.75, ease: MOTION_EASE_OUT },
  };
  const start = () => engineRef.current?.start();
  const close = () => engineRef.current?.close();
  const inRound =
    phase === "countdown" ||
    phase === "play" ||
    phase === "paused" ||
    phase === "caught";

  return createPortal(
    <div data-slot="donut-game" className="fixed inset-0 z-[10002] select-none">
      <motion.div
        aria-hidden="true"
        className="absolute inset-0 bg-background/85 backdrop-blur-md"
        {...irisMotion}
      />
      <motion.div
        ref={rootRef}
        role="dialog"
        aria-modal="true"
        aria-label={t("easterEgg.game.title")}
        tabIndex={-1}
        className={cn(
          "absolute inset-0 overflow-hidden text-foreground outline-none",
          (phase === "play" || phase === "countdown") && "cursor-none",
        )}
        {...irisMotion}
      >
        <canvas ref={canvasRef} className="absolute inset-0 size-full" />
        <AnimatePresence>
          {phase === "title" ? (
            <TitleCard key="title" best={best} onLeave={close} />
          ) : null}
        </AnimatePresence>
        <AnimatePresence>
          {inRound ? (
            <Hud
              key="hud"
              score={score}
              best={best}
              multiplier={multiplier}
              undercover={undercover}
              barRef={barRef}
            />
          ) : null}
        </AnimatePresence>
        <AnimatePresence>
          {count >= 0 && (phase === "countdown" || phase === "play") ? (
            <Countdown key={count} count={count} />
          ) : null}
        </AnimatePresence>
        <AnimatePresence>
          {phase === "paused" ? <PausedCard key="paused" /> : null}
        </AnimatePresence>
        <AnimatePresence>
          {phase === "caught" || phase === "over" ? (
            <CaughtCard
              key="caught"
              result={phase === "over" ? result : null}
              onAgain={start}
              onLeave={close}
            />
          ) : null}
        </AnimatePresence>
      </motion.div>
    </div>,
    document.body,
  );
}
