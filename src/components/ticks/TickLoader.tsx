import type { ReactNode } from "react";
import { Ticks } from "./Ticks";

interface TickLoaderProps {
  loading: boolean;
  /** What is loading, for a screen reader. On the screen with `showLabel`. */
  label: string;
  showLabel?: boolean;
  className?: string;
  children?: ReactNode;
}

/** A small ring for work that takes a moment. Then the content takes its place. */
export function TickLoader({
  loading,
  label,
  showLabel,
  className = "",
  children,
}: TickLoaderProps) {
  if (!loading)
    return <div className={`tick-loaded ${className}`}>{children}</div>;
  return (
    <div className={`tick-loader ${className}`} role="status">
      <Ticks busy count={24} />
      <span className={showLabel ? "tick-loader-label" : "sr-only"}>
        {label}
      </span>
    </div>
  );
}
