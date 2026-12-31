import { useEffect, useRef } from "react";

/** The gap a dragged row would fill: before or after the row under it. */
export interface RowDrop {
  element: HTMLElement;
  id: string;
  after: boolean;
}

/** Alt+Shift+Arrow along `axis` moves the focused tab or row one place. */
export function reorderStep(
  event: Pick<
    KeyboardEvent,
    "key" | "altKey" | "shiftKey" | "ctrlKey" | "metaKey"
  >,
  axis: "x" | "y",
): -1 | 1 | null {
  if (!event.altKey || !event.shiftKey || event.ctrlKey || event.metaKey)
    return null;
  const [back, on] =
    axis === "x" ? ["ArrowLeft", "ArrowRight"] : ["ArrowUp", "ArrowDown"];
  return event.key === back ? -1 : event.key === on ? 1 : null;
}

/** What a drag can drop between: table rows, or the tiles of a grid. */
const DROP_ITEMS = "tr[data-table-row], [data-slot='profile-tile']";

/**
 * The row or tile of `scope` under a point, unless it is one being moved.
 * Tiles follow each other from left to right, so their gaps are at the sides.
 */
export function rowDropAt(
  x: number,
  y: number,
  scope: Element,
  moving: ReadonlySet<string>,
): RowDrop | null {
  const element = document
    .elementFromPoint(x, y)
    ?.closest<HTMLElement>(DROP_ITEMS);
  const id = element?.dataset.tableRow ?? element?.dataset.profileId;
  if (!element || !id || moving.has(id) || !scope.contains(element))
    return null;
  const rect = element.getBoundingClientRect();
  return {
    element,
    id,
    after: element.matches("tr")
      ? y > rect.top + rect.height / 2
      : x > rect.left + rect.width / 2,
  };
}

/** Moves the line that shows the gap from one row edge to the next. */
export function markRowDrop(
  previous: RowDrop | null,
  next: RowDrop | null,
): RowDrop | null {
  if (
    previous &&
    (previous.element !== next?.element || previous.after !== next.after)
  )
    previous.element.removeAttribute("data-drop-edge");
  next?.element.setAttribute("data-drop-edge", next.after ? "after" : "before");
  return next;
}

/**
 * Scrolls a list while a drag holds inside it, near its top or bottom edge.
 * Outside the list (on the group tabs above it) nothing scrolls.
 */
export function scrollNearEdge(
  scroller: HTMLElement,
  x: number,
  y: number,
): boolean {
  const rect = scroller.getBoundingClientRect();
  if (x < rect.left || x > rect.right || y < rect.top || y > rect.bottom)
    return false;
  const edge = Math.min(40, rect.height / 4);
  const step =
    y < rect.top + edge
      ? -Math.min(12, (rect.top + edge - y) / 3)
      : y > rect.bottom - edge
        ? Math.min(12, (y - rect.bottom + edge) / 3)
        : 0;
  if (!step) return false;
  const before = scroller.scrollTop;
  scroller.scrollBy({ top: step, behavior: "instant" });
  return scroller.scrollTop !== before;
}

export function scrollParent(element: Element): HTMLElement | null {
  for (let node = element.parentElement; node; node = node.parentElement) {
    const { overflowY } = getComputedStyle(node);
    if (overflowY === "auto" || overflowY === "scroll") return node;
  }
  return null;
}

export function RowGrip() {
  return (
    <svg
      aria-hidden="true"
      viewBox="0 0 16 16"
      className="size-3.5 shrink-0 fill-current"
    >
      <path d="M4 3h2v4H4zm0 6h2v4H4zm6-6h2v4h-2zm0 6h2v4h-2z" />
    </svg>
  );
}

interface Drag {
  pointerId: number;
  x: number;
  y: number;
  ids: string[];
  moving: Set<string>;
  scope: HTMLElement;
  scroller: HTMLElement | null;
  drop: RowDrop | null;
  dragging: boolean;
  frame: number | null;
}

function track(drag: Drag) {
  drag.drop = markRowDrop(
    drag.drop,
    rowDropAt(drag.x, drag.y, drag.scope, drag.moving),
  );
}

/**
 * A grip that drags its row, or the selection it belongs to, between the
 * other rows of the table. A line shows the gap; release drops, Escape
 * cancels. The keyboard way is Alt+Shift+Arrow on the row, handled by the
 * table.
 */
export function RowReorderHandle({
  title,
  ids,
  onDrop,
}: {
  title: string;
  /** The rows the grip carries, read when the drag starts. */
  ids: () => string[];
  onDrop: (ids: string[], target: string, after: boolean) => void;
}) {
  const dragRef = useRef<Drag | null>(null);
  const onDropRef = useRef(onDrop);
  onDropRef.current = onDrop;

  const markMoving = (drag: Drag, on: boolean) => {
    for (const row of drag.scope.querySelectorAll<HTMLElement>(
      "tr[data-table-row]",
    ))
      if (drag.moving.has(row.dataset.tableRow ?? ""))
        on
          ? row.setAttribute("data-moving", "true")
          : row.removeAttribute("data-moving");
  };

  const finishRef = useRef((_commit: boolean) => {});
  finishRef.current = (commit) => {
    const drag = dragRef.current;
    if (!drag) return;
    dragRef.current = null;
    if (drag.frame !== null) cancelAnimationFrame(drag.frame);
    markRowDrop(drag.drop, null);
    markMoving(drag, false);
    if (commit && drag.dragging && drag.drop)
      onDropRef.current(drag.ids, drag.drop.id, drag.drop.after);
  };

  useEffect(() => {
    const onKeyDown = (event: KeyboardEvent) => {
      if (event.key !== "Escape" || !dragRef.current?.dragging) return;
      event.preventDefault();
      event.stopImmediatePropagation();
      finishRef.current(false);
    };
    // A wheel turned during the drag moves rows under a still pointer.
    const onScroll = () => {
      const drag = dragRef.current;
      if (drag?.dragging) track(drag);
    };
    const cancel = () => finishRef.current(false);
    window.addEventListener("keydown", onKeyDown, true);
    window.addEventListener("scroll", onScroll, true);
    window.addEventListener("blur", cancel);
    return () => {
      window.removeEventListener("keydown", onKeyDown, true);
      window.removeEventListener("scroll", onScroll, true);
      window.removeEventListener("blur", cancel);
      cancel();
    };
  }, []);

  const scroll = () => {
    const drag = dragRef.current;
    if (!drag) return;
    drag.frame = null;
    if (drag.scroller && scrollNearEdge(drag.scroller, drag.x, drag.y)) {
      track(drag);
      drag.frame = requestAnimationFrame(scroll);
    }
  };

  // A pointer grip, hidden from assistive tech: the keyboard moves rows with
  // Alt+Shift+Arrow on the row itself.
  return (
    <span
      aria-hidden="true"
      data-slot="row-reorder-handle"
      title={title}
      className="row-reveal grid h-6 w-4 shrink-0 cursor-grab touch-none place-items-center rounded-md text-muted-foreground hover:bg-foreground/8 hover:text-foreground active:cursor-grabbing"
      onPointerDown={(event) => {
        const scope = event.currentTarget.closest<HTMLElement>("tbody");
        if (event.button !== 0 || !scope) return;
        event.preventDefault();
        event.stopPropagation();
        event.currentTarget.setPointerCapture(event.pointerId);
        const carried = ids();
        dragRef.current = {
          pointerId: event.pointerId,
          x: event.clientX,
          y: event.clientY,
          ids: carried,
          moving: new Set(carried),
          scope,
          scroller: scrollParent(scope),
          drop: null,
          dragging: false,
          frame: null,
        };
      }}
      onPointerMove={(event) => {
        const drag = dragRef.current;
        if (!drag || drag.pointerId !== event.pointerId) return;
        if (
          !drag.dragging &&
          Math.hypot(event.clientX - drag.x, event.clientY - drag.y) < 4
        )
          return;
        if (!drag.dragging) {
          drag.dragging = true;
          markMoving(drag, true);
        }
        drag.x = event.clientX;
        drag.y = event.clientY;
        track(drag);
        if (drag.frame === null) drag.frame = requestAnimationFrame(scroll);
      }}
      onPointerUp={(event) => {
        if (dragRef.current?.pointerId === event.pointerId)
          finishRef.current(true);
      }}
      onPointerCancel={() => finishRef.current(false)}
      onClick={(event) => event.stopPropagation()}
    >
      <RowGrip />
    </span>
  );
}
