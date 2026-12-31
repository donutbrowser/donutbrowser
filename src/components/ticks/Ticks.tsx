import { type CSSProperties, useState } from "react";
import "./ticks.css";

/** The longest time a change takes to run around the ring, in milliseconds. */
const SWEEP = 700;

interface TicksProps {
  /** The lit share of the ring, 0 to 1. */
  share?: number;
  /** Work goes on and nobody knows how long: a light runs around the ring. */
  busy?: boolean;
  /** Raise it to send one light around the ring, for something that has arrived. */
  signal?: number;
  count?: number;
  className?: string;
}

/**
 * A ring of ticks. It counts (`share`), waits (`busy`) and confirms
 * (`signal`). It is markup and CSS: only opacity changes, and nothing runs
 * while nothing happens.
 */
export function Ticks({
  share = 0,
  busy = false,
  signal = 0,
  count = 72,
  className = "",
}: TicksProps) {
  // A share above zero always shows at least one tick.
  const lit = Math.min(count, Math.ceil(share * count));
  const [was, setWas] = useState({ lit, from: lit });
  if (was.lit !== lit) setWas({ lit, from: was.lit });
  // The change runs from the old end of the light to the new one.
  const pace = Math.min(12, SWEEP / Math.max(1, Math.abs(lit - was.from)));
  return (
    <svg
      key={signal}
      className={`ticks ${className}`}
      viewBox="-50 -50 100 100"
      data-busy={busy || undefined}
      data-signal={signal > 0 || undefined}
      style={{ "--ticks": count } as CSSProperties}
      aria-hidden="true"
    >
      {Array.from({ length: count }, (_, i) => (
        <path
          key={i}
          d="M0-48V-36"
          transform={`rotate(${(i * 360) / count})`}
          data-lit={i < lit || undefined}
          style={
            {
              "--i": i,
              transitionDelay: `${Math.round(Math.abs(i - was.from) * pace)}ms`,
            } as CSSProperties
          }
        />
      ))}
    </svg>
  );
}
