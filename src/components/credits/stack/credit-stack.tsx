import { useReducedMotion } from "motion/react";
import { type ReactNode, useEffect, useRef, useState } from "react";
import { cn } from "@/lib/utils";
import { onThemeChange, readStackColors } from "./colors";
import type { Heap } from "./model";
import { type Anchor, StackView } from "./view";

/** The rings fall when the picture is seen for the first time in a session, and stand after that. */
const greeted = new Set<string>();

/**
 * What an account holds, as rings on pegs in the light of a lamp. Rings are
 * eaten when credits are spent and fall from above when they arrive.
 */
export function CreditStack({
  id,
  heaps,
  pointed,
  onPoint,
  label,
  className,
}: {
  /** Names the picture, so that it greets once. */
  id: string;
  heaps: readonly Heap[];
  /** The heap that comes forward, for example while its line is pointed at. */
  pointed: string | null;
  onPoint: (heap: string | null) => void;
  /** Stands under each heap. */
  label: (heap: Heap) => ReactNode;
  className?: string;
}) {
  const canvas = useRef<HTMLCanvasElement>(null);
  const view = useRef<StackView | null>(null);
  const still = useReducedMotion() ?? false;
  const [anchors, setAnchors] = useState<readonly Anchor[]>([]);
  const point = useRef(onPoint);
  const first = useRef({ heaps, still });
  useEffect(() => {
    point.current = onPoint;
    first.current = { heaps, still };
  });

  useEffect(() => {
    const element = canvas.current;
    if (!element) return;
    const made = new StackView(element, {
      colors: readStackColors(element),
      still: first.current.still,
      onPoint: (heap) => {
        point.current(heap);
      },
      onAnchors: setAnchors,
      onFail: (error) => {
        // The amounts stand beside the picture, so the page is complete without it.
        console.error("The pictures of the rings did not load", error);
      },
    });
    view.current = made;
    made.set(first.current.heaps, { now: greeted.has(id) });
    greeted.add(id);
    const off = onThemeChange(() => {
      made.setColors(readStackColors(element));
    });
    return () => {
      off();
      made.destroy();
      view.current = null;
    };
  }, [id]);

  useEffect(() => {
    view.current?.set(heaps);
  }, [heaps]);
  useEffect(() => {
    view.current?.setStill(still);
  }, [still]);
  useEffect(() => {
    view.current?.bring(pointed);
  }, [pointed]);

  return (
    <div data-slot="credit-stack" className={cn("relative", className)}>
      <div aria-hidden="true" className="absolute inset-x-0 top-0 bottom-4">
        <canvas ref={canvas} className="absolute inset-0 size-full" />
      </div>
      {heaps.map((heap) => {
        const anchor = anchors.find((one) => one.id === heap.id);
        return (
          anchor && (
            <span
              key={heap.id}
              className={cn(
                "pointer-events-none absolute bottom-1 -translate-x-1/2 text-center text-xs whitespace-nowrap transition-opacity duration-200",
                pointed && pointed !== heap.id && "opacity-50",
              )}
              style={{ left: `${anchor.x}%` }}
            >
              {label(heap)}
            </span>
          )
        );
      })}
    </div>
  );
}
