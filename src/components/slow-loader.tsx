import { type ReactNode, useEffect, useState } from "react";
import { TickLoader } from "@/components/ticks/TickLoader";

/** A wait shorter than this shows nothing: a flash of motion reads as slower. */
const SLOW_MS = 400;

/** True once `waiting` has lasted long enough to be worth showing. */
export function useSlow(waiting: boolean): boolean {
  const [slow, setSlow] = useState(false);
  useEffect(() => {
    if (!waiting) return;
    const timer = window.setTimeout(() => {
      setSlow(true);
    }, SLOW_MS);
    return () => {
      window.clearTimeout(timer);
      setSlow(false);
    };
  }, [waiting]);
  return waiting && slow;
}

/**
 * Content that may take a moment. A short wait keeps the space empty, a long
 * one shows the ring of ticks. It never makes anyone wait longer.
 */
export function SlowLoader({
  loading,
  label,
  showLabel,
  className,
  children,
}: {
  loading: boolean;
  label: string;
  showLabel?: boolean;
  /** The space the wait holds, and the content after it. */
  className?: string;
  children?: ReactNode;
}) {
  const slow = useSlow(loading);
  const [showed, setShowed] = useState(false);
  if (slow && !showed) setShowed(true);

  if (showed) {
    return (
      <TickLoader
        loading={loading}
        label={label}
        showLabel={showLabel}
        className={className}
      >
        {children}
      </TickLoader>
    );
  }
  if (!loading) return children;
  return (
    <div className={className} role="status" aria-busy="true">
      <span className="sr-only">{label}</span>
    </div>
  );
}
