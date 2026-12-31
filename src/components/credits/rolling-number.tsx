import { animate, useReducedMotion } from "motion/react";
import { useLayoutEffect, useRef } from "react";
import { MOTION_DURATION, MOTION_EASE_OUT } from "@/lib/motion";
import { cn } from "@/lib/utils";

/**
 * A number that rolls to its new value. With reduced motion, or in a window
 * nobody sees, it is there at once.
 */
export function RollingNumber({
  value,
  format,
  className,
}: {
  value: number;
  format: (value: number) => string;
  className?: string;
}) {
  const reduceMotion = useReducedMotion();
  const ref = useRef<HTMLSpanElement>(null);
  const shown = useRef(value);
  const formatRef = useRef(format);
  formatRef.current = format;
  const text = format(value);

  // The text is written here, not rendered, so a frame of the roll never
  // fights React over the same text node.
  useLayoutEffect(() => {
    const node = ref.current;
    if (!node) return;
    const from = shown.current;
    if (reduceMotion || document.hidden || from === value) {
      shown.current = value;
      node.textContent = text;
      return;
    }
    const controls = animate(from, value, {
      duration: MOTION_DURATION.draw,
      ease: MOTION_EASE_OUT,
      onUpdate: (latest) => {
        shown.current = latest;
        node.textContent = formatRef.current(latest);
      },
      onComplete: () => {
        shown.current = value;
        node.textContent = formatRef.current(value);
      },
    });
    return () => {
      controls.stop();
    };
  }, [value, reduceMotion, text]);

  return <span ref={ref} className={cn("tabular-nums", className)} />;
}
