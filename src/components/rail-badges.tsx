import { motion } from "motion/react";
import { useEffect, useRef, useState } from "react";
import { useMotionAllowed } from "@/hooks/use-motion-allowed";
import { MOTION_EASE_OUT } from "@/lib/motion";
import { cn } from "@/lib/utils";

const BADGE_SPRING = { type: "spring" as const, stiffness: 600, damping: 26 };

/**
 * Pings a badge twice when `signal` changes to a new truthy value: a run
 * that starts, a request that arrives. Decorative.
 */
function usePing(signal: number): number {
  const animate = useMotionAllowed();
  const previous = useRef(signal);
  const [ping, setPing] = useState(0);
  useEffect(() => {
    if (signal > previous.current && animate) setPing((n) => n + 1);
    previous.current = signal;
  }, [signal, animate]);
  return ping;
}

function Ping({ id, className }: { id: number; className: string }) {
  const [done, setDone] = useState<number | null>(null);
  if (id === 0 || done === id) return null;
  return (
    <motion.span
      key={id}
      aria-hidden="true"
      className={cn("pointer-events-none absolute rounded-full", className)}
      initial={{ scale: 1, opacity: 0.7 }}
      animate={{ scale: 2.6, opacity: 0 }}
      transition={{ duration: 0.8, ease: MOTION_EASE_OUT, repeat: 1 }}
      onAnimationComplete={() => setDone(id)}
    />
  );
}

const DOT_TONES = {
  success: "bg-success",
  destructive: "bg-destructive",
} as const;

/** A dot on a rail button's corner: a job that runs, a problem that stands. */
export function StatusDot({
  shown,
  tone,
  testId,
}: {
  shown: boolean;
  tone: keyof typeof DOT_TONES;
  testId?: string;
}) {
  const animate = useMotionAllowed();
  const ping = usePing(shown ? 1 : 0);
  if (!shown) return null;
  return (
    <>
      <Ping
        id={ping}
        className={cn("top-1 right-1 size-1.5", DOT_TONES[tone])}
      />
      <motion.span
        aria-hidden="true"
        data-testid={testId}
        className={cn(
          "pointer-events-none absolute top-1 right-1 size-1.5 rounded-full",
          DOT_TONES[tone],
        )}
        initial={animate ? { scale: 0 } : false}
        animate={{ scale: 1 }}
        transition={animate ? BADGE_SPRING : { duration: 0 }}
      />
    </>
  );
}

/** How many things wait for the person, on a rail button's corner. */
export function WaitingBadge({
  count,
  testId,
}: {
  count: number;
  testId: string;
}) {
  const animate = useMotionAllowed();
  const ping = usePing(count);
  if (count <= 0) return null;
  return (
    <>
      <Ping id={ping} className="-top-1 -right-1 size-4 bg-warning" />
      <motion.span
        aria-hidden="true"
        data-testid={testId}
        className="pointer-events-none absolute -top-1 -right-1 grid h-4 min-w-4 place-items-center rounded-full bg-warning px-1 text-[11px] leading-none font-semibold tabular-nums text-warning-foreground"
        // The count is the content, so it starts half grown, never unseen.
        initial={animate ? { scale: 0.5 } : false}
        animate={{ scale: 1 }}
        transition={animate ? BADGE_SPRING : { duration: 0 }}
      >
        {count > 9 ? "9+" : count}
      </motion.span>
    </>
  );
}
