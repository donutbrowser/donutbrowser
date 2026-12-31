import type { Place } from "@/components/profile-grid/grid-layout";

/** Half the line, so that it lies on the edge like the frame that follows. */
const EDGE = 1;
const RADIUS = 11;

/**
 * The line that runs once around a tile while the pointer is held on it: when
 * it closes, the selection starts. It waits a moment, so a click shows none.
 */
export function PressRing({ place, width }: { place: Place; width: number }) {
  const w = width + 2 * EDGE;
  const h = (width * 10) / 16 + 2 * EDGE;
  const r = RADIUS;
  return (
    <svg
      aria-hidden="true"
      data-slot="tile-press"
      width={w}
      height={h}
      className="pointer-events-none absolute z-10 overflow-visible"
      style={{ left: place.x - EDGE, top: place.y - EDGE }}
      fill="none"
    >
      <path
        className="tile-press-line stroke-primary"
        pathLength={1}
        strokeWidth={2}
        strokeLinecap="round"
        d={`M${w / 2} 0H${w - r}A${r} ${r} 0 0 1 ${w} ${r}V${h - r}A${r} ${r} 0 0 1 ${w - r} ${h}H${r}A${r} ${r} 0 0 1 0 ${h - r}V${r}A${r} ${r} 0 0 1 ${r} 0Z`}
      />
    </svg>
  );
}
