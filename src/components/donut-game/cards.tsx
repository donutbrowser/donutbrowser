import { AnimatePresence, motion } from "motion/react";
import { useEffect, useMemo, useRef } from "react";
import { useTranslation } from "react-i18next";
import { Button } from "@/components/ui/button";
import { MOTION_EASE_OUT } from "@/lib/motion";
import { easeOut } from "./draw";
import { type RoundResult, TITLE_RADIUS } from "./engine";

function useGameText() {
  const { t } = useTranslation();
  return (key: string, options: Record<string, unknown> = {}) =>
    t(`easterEgg.game.${key}`, options);
}

function formatTime(seconds: number) {
  const whole = Math.floor(seconds);
  return `${Math.floor(whole / 60)}:${String(whole % 60).padStart(2, "0")}`;
}

/** The name above the donut, the way to start below it. */
export function TitleCard({
  best,
  onLeave,
}: {
  best: number;
  onLeave: () => void;
}) {
  const text = useGameText();
  return (
    <motion.div
      className="pointer-events-none absolute inset-0"
      exit={{ opacity: 0, scale: 1.04, transition: { duration: 0.18 } }}
    >
      <div
        className="absolute inset-x-0 top-1/2 flex flex-col items-center gap-3 text-center"
        style={{
          transform: `translateY(calc(-100% - ${TITLE_RADIUS + 44}px))`,
        }}
      >
        <SplitText text={text("title")} className="text-5xl font-semibold" />
        <motion.p
          className="text-base text-muted-foreground"
          initial={{ opacity: 0, y: 8 }}
          animate={{ opacity: 1, y: 0 }}
          transition={{ delay: 0.45, duration: 0.4, ease: MOTION_EASE_OUT }}
        >
          {text("tagline")}
        </motion.p>
      </div>
      <div
        className="absolute inset-x-0 top-1/2 flex flex-col items-center gap-2 text-center"
        style={{ transform: `translateY(${TITLE_RADIUS + 40}px)` }}
      >
        <motion.p
          className="text-lg font-medium"
          initial={{ opacity: 0 }}
          animate={{ opacity: [0, 1, 0.45, 1] }}
          transition={{
            delay: 0.7,
            duration: 2.4,
            times: [0, 0.2, 0.6, 1],
            repeat: Number.POSITIVE_INFINITY,
            repeatType: "reverse",
          }}
        >
          {text("start")}
        </motion.p>
        <motion.p
          className="text-xs text-muted-foreground"
          initial={{ opacity: 0 }}
          animate={{ opacity: 1 }}
          transition={{ delay: 0.9, duration: 0.4 }}
        >
          {text("controls")}
        </motion.p>
        {best > 0 ? (
          <motion.p
            className="text-xs text-muted-foreground tabular-nums"
            initial={{ opacity: 0 }}
            animate={{ opacity: 1 }}
            transition={{ delay: 1, duration: 0.4 }}
          >
            {text("best", { score: best })}
          </motion.p>
        ) : null}
      </div>
      <motion.div
        className="pointer-events-auto absolute inset-x-0 bottom-8 flex justify-center"
        initial={{ opacity: 0, y: 12 }}
        animate={{ opacity: 1, y: 0 }}
        transition={{ delay: 1.1, duration: 0.35, ease: MOTION_EASE_OUT }}
      >
        <Button variant="soft" size="sm" onClick={onLeave}>
          {text("leave")}
        </Button>
      </motion.div>
    </motion.div>
  );
}

/** Score, streak and disguise at the top, during a round. */
export function Hud({
  score,
  best,
  multiplier,
  undercover,
  barRef,
}: {
  score: number;
  best: number;
  multiplier: number;
  undercover: boolean;
  barRef: React.RefObject<HTMLSpanElement | null>;
}) {
  const text = useGameText();
  return (
    <motion.div
      className="pointer-events-none absolute inset-x-0 top-6 flex flex-col items-center gap-1"
      initial={{ y: -48, opacity: 0 }}
      animate={{ y: 0, opacity: 1 }}
      exit={{ y: -48, opacity: 0 }}
      transition={{ type: "spring", stiffness: 420, damping: 30 }}
    >
      <div className="relative">
        <motion.span
          key={score}
          className="inline-block text-4xl font-semibold tabular-nums"
          initial={{ scale: score > 0 ? 1.28 : 1 }}
          animate={{ scale: 1 }}
          transition={{ type: "spring", stiffness: 600, damping: 18 }}
        >
          {score}
        </motion.span>
        <AnimatePresence>
          {multiplier > 1 ? (
            <motion.span
              key={multiplier}
              className="absolute bottom-1.5 left-full ml-2 text-xl font-semibold text-primary tabular-nums"
              initial={{ scale: 0, rotate: -25 }}
              animate={{ scale: 1, rotate: 0 }}
              exit={{ scale: 0, opacity: 0 }}
              transition={{ type: "spring", stiffness: 700, damping: 15 }}
            >
              {text("multiplier", { value: multiplier })}
            </motion.span>
          ) : null}
        </AnimatePresence>
      </div>
      {best > 0 ? (
        <span className="text-xs text-muted-foreground tabular-nums">
          {text("best", { score: best })}
        </span>
      ) : null}
      <AnimatePresence>
        {undercover ? (
          <motion.div
            className="mt-2 flex flex-col items-center gap-1"
            initial={{ opacity: 0, y: -6, scale: 0.9 }}
            animate={{ opacity: 1, y: 0, scale: 1 }}
            exit={{ opacity: 0, y: -6 }}
          >
            <span className="text-xs font-medium text-primary">
              {text("undercover")}
            </span>
            <span className="h-1 w-28 overflow-hidden rounded-full bg-foreground/10">
              <span
                ref={barRef}
                className="block h-full origin-left rounded-full bg-primary"
              />
            </span>
          </motion.div>
        ) : null}
      </AnimatePresence>
    </motion.div>
  );
}

/** 3, 2, 1, go: each number lands hard and leaves small. */
export function Countdown({ count }: { count: number }) {
  const text = useGameText();
  return (
    <motion.div
      className="pointer-events-none absolute inset-x-0 top-1/2 flex justify-center"
      style={{ marginTop: -150 }}
      initial={{ scale: 2.4, opacity: 0, filter: "blur(10px)" }}
      animate={{ scale: 1, opacity: 1, filter: "blur(0px)" }}
      exit={{ scale: 0.4, opacity: 0, filter: "blur(6px)" }}
      transition={{ type: "spring", stiffness: 520, damping: 24 }}
    >
      <span className="text-7xl font-bold tabular-nums">
        {count > 0 ? count : text("go")}
      </span>
    </motion.div>
  );
}

export function PausedCard() {
  const text = useGameText();
  return (
    <motion.div
      className="pointer-events-none absolute inset-0 grid place-items-center"
      initial={{ opacity: 0, scale: 0.94 }}
      animate={{ opacity: 1, scale: 1 }}
      exit={{ opacity: 0, scale: 1.04 }}
    >
      <div className="flex flex-col items-center gap-1">
        <span className="text-3xl font-semibold">{text("paused")}</span>
        <span className="text-sm text-muted-foreground">{text("resume")}</span>
      </div>
    </motion.div>
  );
}

/** "Detected" slams in; once the world has stopped, the score follows. */
export function CaughtCard({
  result,
  onAgain,
  onLeave,
}: {
  result: RoundResult | null;
  onAgain: () => void;
  onLeave: () => void;
}) {
  const text = useGameText();
  return (
    <motion.div
      className="pointer-events-none absolute inset-0 grid place-items-center"
      exit={{ opacity: 0, transition: { duration: 0.15 } }}
    >
      <div className="flex flex-col items-center">
        <motion.h2
          className="text-6xl font-bold text-destructive"
          initial={{ scale: 2.8, opacity: 0, rotate: -12 }}
          animate={{ scale: 1, opacity: 1, rotate: -4 }}
          transition={{ type: "spring", stiffness: 650, damping: 16 }}
        >
          {text("caught")}
        </motion.h2>
        {result ? (
          <>
            <motion.p
              className="mt-3 text-sm text-muted-foreground"
              initial={{ opacity: 0, y: 8 }}
              animate={{ opacity: 1, y: 0 }}
              transition={{ duration: 0.35, ease: MOTION_EASE_OUT }}
            >
              {text(result.by === "scan" ? "byScan" : "byTracker")}
            </motion.p>
            <ScoreCard result={result} onAgain={onAgain} onLeave={onLeave} />
          </>
        ) : null}
      </div>
    </motion.div>
  );
}

const ITEM = {
  hidden: { opacity: 0, y: 14, filter: "blur(4px)" },
  shown: {
    opacity: 1,
    y: 0,
    filter: "blur(0px)",
    transition: { type: "spring" as const, stiffness: 380, damping: 28 },
  },
};

function ScoreCard({
  result,
  onAgain,
  onLeave,
}: {
  result: RoundResult;
  onAgain: () => void;
  onLeave: () => void;
}) {
  const text = useGameText();
  const againRef = useRef<HTMLButtonElement>(null);
  // Focused once the card is in, so a key still held from the round does
  // not start the next one.
  useEffect(() => {
    const timer = window.setTimeout(
      () => againRef.current?.focus({ preventScroll: true }),
      600,
    );
    return () => window.clearTimeout(timer);
  }, []);
  const stats = [
    { id: "time", value: formatTime(result.time) },
    { id: "sprinkles", value: String(result.collected) },
    { id: "eaten", value: String(result.eaten) },
  ];
  return (
    <motion.div
      className="pointer-events-auto mt-10 flex flex-col items-center gap-7"
      initial="hidden"
      animate="shown"
      variants={{
        shown: { transition: { staggerChildren: 0.09, delayChildren: 0.05 } },
      }}
    >
      <motion.div variants={ITEM} className="flex flex-col items-center gap-1">
        <CountUp
          value={result.score}
          className="text-6xl font-semibold tabular-nums"
        />
        {result.record ? (
          <motion.span
            className="text-sm font-semibold text-primary"
            initial={{ scale: 0, opacity: 0 }}
            animate={{ scale: 1, opacity: 1 }}
            transition={{
              delay: 0.95,
              type: "spring",
              stiffness: 520,
              damping: 13,
            }}
          >
            {text("newBest")}
          </motion.span>
        ) : (
          <span className="text-sm text-muted-foreground tabular-nums">
            {text("best", { score: result.best })}
          </span>
        )}
      </motion.div>
      <motion.dl
        variants={ITEM}
        className="grid grid-cols-3 gap-10 text-center"
      >
        {stats.map((stat) => (
          <div key={stat.id} className="flex flex-col gap-1">
            <dt className="text-xs text-muted-foreground">{text(stat.id)}</dt>
            <dd className="text-xl font-semibold tabular-nums">{stat.value}</dd>
          </div>
        ))}
      </motion.dl>
      <motion.div variants={ITEM} className="flex gap-2">
        <Button ref={againRef} onClick={onAgain}>
          {text("again")}
        </Button>
        <Button variant="soft" onClick={onLeave}>
          {text("leave")}
        </Button>
      </motion.div>
    </motion.div>
  );
}

/** A number that runs up to `value`, fast at first. */
function CountUp({ value, className }: { value: number; className?: string }) {
  const ref = useRef<HTMLSpanElement>(null);
  useEffect(() => {
    const node = ref.current;
    if (!node) return;
    const start = performance.now();
    const duration = Math.min(1400, 450 + value * 1.5);
    let frame = 0;
    const step = (now: number) => {
      const k = Math.min(1, (now - start) / duration);
      node.textContent = String(Math.round(value * easeOut(k)));
      if (k < 1) frame = requestAnimationFrame(step);
    };
    frame = requestAnimationFrame(step);
    return () => cancelAnimationFrame(frame);
  }, [value]);
  return (
    <span ref={ref} className={className}>
      0
    </span>
  );
}

/** Text whose letters drop in one after another. */
function SplitText({ text, className }: { text: string; className?: string }) {
  const parts = useMemo(() => {
    if (typeof Intl.Segmenter !== "function") {
      return Array.from(text, (segment, index) => ({ segment, index }));
    }
    return Array.from(
      new Intl.Segmenter(undefined, { granularity: "grapheme" }).segment(text),
      ({ segment, index }) => ({ segment, index }),
    );
  }, [text]);
  return (
    <h2 className={className} aria-label={text} style={{ perspective: 600 }}>
      {parts.map(({ segment, index }, order) => (
        <motion.span
          key={index}
          aria-hidden="true"
          className="inline-block whitespace-pre"
          initial={{ y: 28, opacity: 0, rotateX: -90, filter: "blur(8px)" }}
          animate={{ y: 0, opacity: 1, rotateX: 0, filter: "blur(0px)" }}
          transition={{
            type: "spring",
            stiffness: 420,
            damping: 20,
            delay: 0.05 + order * 0.045,
          }}
        >
          {segment}
        </motion.span>
      ))}
    </h2>
  );
}
