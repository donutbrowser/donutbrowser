import type { CSSProperties } from "react";
import {
  PRINT_CENTER,
  PRINT_PATHS,
  PRINT_SIZE,
  printDashes,
} from "@/lib/profile-print";
import { cn } from "@/lib/utils";

/**
 * A profile's print, still, in the color of the text around it. With
 * `forming` it is drawn ridge by ridge from the core: the ridges below that
 * number stand, that one draws itself again and again, and the rest wait.
 * Decoration only.
 */
export function ProfilePrint({
  seed,
  forming = null,
  className,
}: {
  /** The name of the profile. */
  seed: string;
  forming?: number | null;
  className?: string;
}) {
  return (
    <svg
      aria-hidden="true"
      viewBox={`5 4 ${PRINT_SIZE - 10} ${PRINT_SIZE - 10}`}
      data-slot="profile-print"
      data-forming={forming ?? undefined}
      className={cn("shrink-0", className)}
      fill="none"
      stroke="currentColor"
      strokeWidth={2}
      strokeLinecap="round"
    >
      <g transform={`rotate(-10 ${PRINT_CENTER} ${PRINT_CENTER})`}>
        {printDashes(seed).map((dash, ridge) => (
          <path
            key={PRINT_PATHS[ridge]}
            d={PRINT_PATHS[ridge]}
            pathLength={100}
            opacity={1 - ridge * 0.12}
            strokeDasharray={dash.array}
            strokeDashoffset={dash.offset}
            className={forming === null ? undefined : "print-ridge"}
            data-ridge={
              forming === null
                ? undefined
                : ridge < forming
                  ? "drawn"
                  : ridge === forming
                    ? "now"
                    : "waits"
            }
            style={
              forming === null
                ? undefined
                : ({ "--drawn": dash.offset } as CSSProperties)
            }
          />
        ))}
      </g>
    </svg>
  );
}
