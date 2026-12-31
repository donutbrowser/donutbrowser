import { motion, useReducedMotion } from "motion/react";
import { useEffect, useMemo, useState } from "react";
import { LuFlame, LuLock } from "react-icons/lu";
import {
  PRINT_CENTER as CENTER,
  PRINT_PATHS as PATHS,
  printHash,
  printSegments,
  PRINT_SIZE as SIZE,
} from "@/lib/profile-print";
import { cn } from "@/lib/utils";

const ORBIT = 25.5;
/** How often the next ridge re-forms while the profile is created. */
const BUSY_STEP_MS = 140;

/**
 * The new profile's mark in the creation dialog: a fingerprint whose ridges
 * break where the name says, so they shift as it is typed. A proxy puts a dot
 * in orbit, password protection or ephemeral mode add their badge, and while
 * the profile is created the ridges re-form one by one from the core outward,
 * with the same spring as typing. It is decoration only: the form states every
 * one of these in words.
 */
export function ProfileGlyph({
  seed,
  routed,
  locked,
  ephemeral,
  busy = false,
  className,
}: {
  seed: string;
  routed: boolean;
  locked: boolean;
  ephemeral: boolean;
  busy?: boolean;
  className?: string;
}) {
  const reduceMotion = useReducedMotion() ?? false;
  const [step, setStep] = useState(0);
  useEffect(() => {
    setStep(0);
    if (!busy || reduceMotion) return;
    const timer = window.setInterval(
      () => setStep((current) => current + 1),
      BUSY_STEP_MS,
    );
    return () => window.clearInterval(timer);
  }, [busy, reduceMotion]);
  const segments = useMemo(() => printSegments(seed, step), [seed, step]);
  const empty = seed.trim().length === 0;
  const tone = `var(--chart-${(printHash(seed.trim().toLowerCase()) % 5) + 1})`;
  const spring = reduceMotion
    ? { duration: 0 }
    : { type: "spring" as const, stiffness: 140, damping: 18, mass: 0.8 };
  const pop = reduceMotion
    ? { duration: 0 }
    : { type: "spring" as const, stiffness: 520, damping: 24 };

  return (
    <span
      aria-hidden="true"
      className={cn("relative inline-grid size-11 shrink-0", className)}
    >
      <svg
        aria-hidden="true"
        viewBox={`0 0 ${SIZE} ${SIZE}`}
        className="size-full transition-[color] duration-500"
        style={{
          color: empty
            ? "var(--muted-foreground)"
            : `color-mix(in oklab, ${tone} 70%, var(--foreground))`,
        }}
      >
        <circle
          cx={CENTER}
          cy={CENTER}
          r={CENTER}
          className="fill-foreground/5"
        />
        <motion.g
          initial={false}
          animate={{ opacity: ephemeral ? 0.45 : 1 }}
          transition={{ duration: reduceMotion ? 0 : 0.3 }}
        >
          <g transform={`rotate(-10 ${CENTER} ${CENTER})`}>
            {PATHS.map((path, ridge) => (
              <g key={path} opacity={1 - ridge * 0.12}>
                {segments[ridge].map((segment) => (
                  <motion.path
                    key={segment.id}
                    d={path}
                    fill="none"
                    stroke="currentColor"
                    strokeWidth={2}
                    strokeLinecap="round"
                    initial={
                      reduceMotion
                        ? false
                        : { pathOffset: segment.offset, pathLength: 0 }
                    }
                    animate={{
                      pathOffset: segment.offset,
                      pathLength: segment.length,
                    }}
                    transition={spring}
                  />
                ))}
              </g>
            ))}
          </g>
        </motion.g>
        <g className="origin-center [transform-box:view-box] motion-safe:animate-[spin_7s_linear_infinite]">
          <motion.circle
            cx={CENTER}
            cy={CENTER - ORBIT}
            r={2}
            className="fill-primary"
            initial={false}
            animate={{ scale: routed ? 1 : 0 }}
            transition={pop}
          />
        </g>
      </svg>
      <motion.span
        className="absolute -right-0.5 -bottom-0.5 grid size-5 place-items-center rounded-full bg-background"
        initial={false}
        animate={{ scale: locked || ephemeral ? 1 : 0 }}
        transition={pop}
      >
        <span className="grid size-4 place-items-center rounded-full bg-foreground text-background">
          {ephemeral ? (
            <LuFlame className="size-2.5" />
          ) : (
            <LuLock className="size-2.5" />
          )}
        </span>
      </motion.span>
    </span>
  );
}
