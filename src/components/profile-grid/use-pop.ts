import { type RefObject, useEffect, useRef } from "react";
import { springEasing } from "@/components/profile-grid/spring";

const POP_MS = 280;

/**
 * Pops an icon once when what it stands for changes. An icon that comes with
 * its tile, as on a scroll, stays still. `fresh` says that the tile was there
 * before the icon, so the icon itself is the change.
 */
export function usePop(
  ref: RefObject<HTMLElement | null>,
  value: string,
  fresh: boolean,
) {
  const last = useRef(fresh ? null : value);
  useEffect(() => {
    if (last.current === value) return;
    last.current = value;
    if (matchMedia("(prefers-reduced-motion: reduce)").matches) return;
    ref.current?.animate(
      [{ scale: 1 }, { scale: 1.45, offset: 0.3 }, { scale: 1 }],
      { duration: POP_MS, easing: springEasing() },
    );
  }, [ref, value]);
}
