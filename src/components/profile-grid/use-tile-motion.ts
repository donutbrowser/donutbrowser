import { type RefObject, useLayoutEffect, useRef } from "react";
import {
  type GridLayout,
  placeOf,
} from "@/components/profile-grid/grid-layout";
import { TRAVEL } from "@/components/profile-grid/spring";

const MOVE_MS = 240;
const COME_MS = 160;
/** With more tiles on the page they stand at their new places at once. */
const MOST = 60;

interface Before {
  order: ReadonlyMap<string, number>;
  layout: GridLayout;
  scrollTop: number;
}

/** Where a tile is drawn now, with the motion it is in. */
function drift(element: HTMLElement): { x: number; y: number; scale: number } {
  if (element.getAnimations().length === 0) return { x: 0, y: 0, scale: 1 };
  const matrix = new DOMMatrixReadOnly(getComputedStyle(element).transform);
  return { x: matrix.e, y: matrix.f, scale: matrix.a };
}

/**
 * Tiles slide and grow to their new place when their order or the number of
 * columns changes, so the eye keeps the one it looks at. The places are
 * computed, not measured, and a change in the middle of a slide goes on from
 * where the tile is.
 */
export function useTileMotion({
  scroller,
  order,
  layout,
  enabled,
}: {
  scroller: RefObject<HTMLElement | null>;
  /** Profile ID to place in the order. */
  order: ReadonlyMap<string, number>;
  layout: GridLayout;
  enabled: boolean;
}) {
  const before = useRef<Before | null>(null);
  const { columns } = layout;

  // biome-ignore lint/correctness/useExhaustiveDependencies: a new width with the same columns moves nothing
  useLayoutEffect(() => {
    const element = scroller.current;
    if (!element) return;
    const last = before.current;
    const { scrollTop, clientHeight } = element;
    before.current = { order, layout, scrollTop };
    if (!enabled || !last || last.order.size === 0) return;
    const tiles = element.querySelectorAll<HTMLElement>(
      "[data-slot='profile-tile']",
    );
    if (tiles.length > MOST) return;
    const easing = TRAVEL;
    const width = layout.columns * layout.tile;
    // What is not in the view before or after does not move: nobody sees it.
    const shows = (y: number, row: number) => y + row > 0 && y < clientHeight;
    for (const tile of tiles) {
      const id = tile.dataset.profileId ?? "";
      const at = order.get(id);
      const from = last.order.get(id);
      if (at === undefined) continue;
      const old = from === undefined ? null : placeOf(from, last.layout);
      const next = placeOf(at, layout);
      if (
        !shows(next.y - scrollTop, layout.row) &&
        !(old && shows(old.y - last.scrollTop, last.layout.row))
      ) {
        continue;
      }
      // From one end of a row to the other: it comes up where it belongs, and
      // does not cut through all the others.
      if (!old || Math.abs(old.x - next.x) > width / 2) {
        tile.animate([{ opacity: 0.3 }, { opacity: 1 }], {
          duration: COME_MS,
          easing,
        });
        continue;
      }
      const now = drift(tile);
      const x = old.x - next.x + now.x;
      const y = old.y - last.scrollTop - (next.y - scrollTop) + now.y;
      const scale = (last.layout.tile / layout.tile) * now.scale;
      if (Math.abs(x) < 1 && Math.abs(y) < 1 && Math.abs(scale - 1) < 0.01) {
        continue;
      }
      // From further than a page away it comes from the edge of the page.
      const far = Math.sign(y) * Math.min(Math.abs(y), clientHeight);
      tile.animate(
        [
          {
            transform: `translate(${x}px, ${far}px) scale(${scale})`,
            transformOrigin: "0 0",
          },
          { transform: "none", transformOrigin: "0 0" },
        ],
        { duration: MOVE_MS, easing },
      );
    }
  }, [order, columns]);

  // The place before the next change: a scroll moves it without a render.
  useLayoutEffect(() => {
    const element = scroller.current;
    if (!element) return;
    const note = () => {
      if (before.current) before.current.scrollTop = element.scrollTop;
    };
    element.addEventListener("scroll", note, { passive: true });
    return () => element.removeEventListener("scroll", note);
  }, [scroller]);

  // A new width with the same columns: tiles grow in place.
  useLayoutEffect(() => {
    if (before.current) before.current.layout = layout;
  }, [layout]);
}
