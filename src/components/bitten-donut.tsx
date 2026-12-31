import { useId, useState } from "react";
import { LOGO_PATHS } from "@/components/icons/logo";
import { useMotionAllowed } from "@/hooks/use-motion-allowed";
import { playUiSound } from "@/lib/ui-sounds";
import { cn } from "@/lib/utils";

/** Bites around the ring of the 900 by 900 logo; the first is always there. */
const BITES = [-0.8, 0.4, 1.6, 2.8, 4.1].map((angle) => ({
  x: 450 + Math.cos(angle) * 330,
  y: 450 + Math.sin(angle) * 330,
}));
const BITE_RADIUS = 235;
/** The teeth: small circles along the edge of a bite, toward the center. */
const TEETH = [-0.9, -0.3, 0.3, 0.9];

const CRUMBS = [
  { x: 300, y: 560, r: 34 },
  { x: 430, y: 640, r: 22 },
  { x: 560, y: 590, r: 40 },
  { x: 640, y: 660, r: 18 },
];

/**
 * A donut under a page that has nothing to show. It stands still. A click
 * takes a bite, the last one leaves crumbs, and one more brings a new donut.
 * Only for a person who tries it: a screen reader and the Tab key pass it.
 */
export function BittenDonut({ className }: { className?: string }) {
  const id = useId();
  const animate = useMotionAllowed();
  const [bites, setBites] = useState(1);
  const eaten = bites >= BITES.length;
  return (
    <button
      type="button"
      tabIndex={-1}
      aria-hidden="true"
      data-slot="bitten-donut"
      data-bites={bites}
      className={cn(
        "size-12 cursor-pointer rounded-full text-foreground/25 outline-none hover:text-foreground/40",
        className,
      )}
      onClick={(event) => {
        playUiSound(eaten ? "tap" : "crunch");
        setBites(eaten ? 1 : bites + 1);
        if (animate)
          event.currentTarget.animate(
            [
              { transform: "none" },
              { transform: "scale(0.88) rotate(-6deg)", offset: 0.35 },
              { transform: "none" },
            ],
            { duration: 220, easing: "ease-out" },
          );
      }}
    >
      <svg viewBox="0 0 900 900" className="size-full" fill="currentColor">
        <title>Donut</title>
        {eaten ? (
          CRUMBS.map((crumb) => (
            <circle key={crumb.x} cx={crumb.x} cy={crumb.y} r={crumb.r} />
          ))
        ) : (
          <>
            <mask id={id} maskUnits="userSpaceOnUse">
              <rect width={900} height={900} fill="white" />
              {BITES.slice(0, bites).map((bite) => {
                const inward = Math.atan2(450 - bite.y, 450 - bite.x);
                return (
                  <g key={bite.x} fill="black">
                    <circle cx={bite.x} cy={bite.y} r={BITE_RADIUS * 0.8} />
                    {TEETH.map((turn) => (
                      <circle
                        key={turn}
                        cx={
                          bite.x + Math.cos(inward + turn) * BITE_RADIUS * 0.72
                        }
                        cy={
                          bite.y + Math.sin(inward + turn) * BITE_RADIUS * 0.72
                        }
                        r={BITE_RADIUS * 0.28}
                      />
                    ))}
                  </g>
                );
              })}
            </mask>
            <g mask={`url(#${id})`}>
              {LOGO_PATHS.map((path) => (
                <path key={path.slice(0, 24)} d={path} />
              ))}
            </g>
          </>
        )}
      </svg>
    </button>
  );
}
