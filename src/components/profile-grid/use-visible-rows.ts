import {
  type RefObject,
  useEffect,
  useLayoutEffect,
  useMemo,
  useReducer,
  useRef,
  useState,
} from "react";
import {
  type GridLayout,
  gridLayout,
  keepInView,
  type VisibleRows,
  visibleRows,
} from "@/components/profile-grid/grid-layout";

/** The room beside the tiles, for their rings and for the scroll bar. */
const LEFT = 4;
const RIGHT = 12;

/**
 * The width of the tiles together, and with it their layout. It comes from
 * the outer size of the list: a scroll bar that comes or goes must not change
 * the tiles, because their height decides whether it is needed.
 */
export function useGridLayout(
  scroller: RefObject<HTMLElement | null>,
  size: number,
): { width: number; layout: GridLayout } | null {
  const [width, setWidth] = useState(0);
  useLayoutEffect(() => {
    const element = scroller.current;
    if (!element) return;
    const read = () => setWidth(element.offsetWidth - LEFT - RIGHT);
    read();
    const observer = new ResizeObserver(read);
    observer.observe(element);
    return () => observer.disconnect();
  }, [scroller]);
  return useMemo(
    () => (width > 0 ? { width, layout: gridLayout(width, size) } : null),
    [width, size],
  );
}

interface View {
  top: number;
  height: number;
  layout: GridLayout | null;
}

/**
 * The rows near the view. All rows have one height, so this is arithmetic on
 * the scroll position, and the list is drawn again only when another row comes
 * near.
 *
 * When the tiles change their size, the tile at the top of the view stays
 * there. The new position is computed before the draw, so one draw is enough.
 */
export function useVisibleRows({
  scroller,
  layout,
  rowCount,
}: {
  scroller: RefObject<HTMLElement | null>;
  layout: GridLayout | null;
  rowCount: number;
}): VisibleRows {
  const view = useRef<View>({ top: 0, height: 900, layout: null });
  const [, draw] = useReducer((count: number) => count + 1, 0);

  const { layout: before } = view.current;
  const row = layout?.row ?? 1;
  const top =
    before && layout && before !== layout
      ? keepInView(view.current.top, before, layout)
      : view.current.top;
  const rows = visibleRows(top, view.current.height, row, rowCount);
  const drawn = useRef(rows);

  useLayoutEffect(() => {
    drawn.current = rows;
  });

  useLayoutEffect(() => {
    const element = scroller.current;
    if (!element) return;
    const kept = view.current;
    if (kept.layout !== layout) {
      if (kept.layout && layout) {
        const next = keepInView(kept.top, kept.layout, layout);
        if (next !== element.scrollTop) element.scrollTop = next;
      }
      kept.layout = layout;
    }
    kept.top = element.scrollTop;
  }, [scroller, layout]);

  useEffect(() => {
    const element = scroller.current;
    if (!element) return;
    const read = () => {
      const kept = view.current;
      kept.top = element.scrollTop;
      kept.height = element.clientHeight;
      const next = visibleRows(kept.top, kept.height, row, rowCount);
      const { first, end, seenFirst, seenEnd } = drawn.current;
      if (
        next.first !== first ||
        next.end !== end ||
        next.seenFirst !== seenFirst ||
        next.seenEnd !== seenEnd
      ) {
        draw();
      }
    };
    read();
    element.addEventListener("scroll", read, { passive: true });
    const observer = new ResizeObserver(read);
    observer.observe(element);
    return () => {
      element.removeEventListener("scroll", read);
      observer.disconnect();
    };
  }, [scroller, row, rowCount]);

  return rows;
}
