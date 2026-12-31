import { type RefObject, useEffect, useRef } from "react";
import {
  type Area,
  areaBetween,
  nearestIn,
  sharedArea,
  tilesIn,
} from "@/components/profile-grid/area";
import type { GridLayout, Place } from "@/components/profile-grid/grid-layout";
import { paintedSelection } from "@/components/profile-grid/paint";
import { scrollNearEdge } from "@/components/row-reorder";

/** A press that moves less is a click. */
const MOVES_FROM = 5;
/** What a press belongs to instead: controls, tiles, text and open layers. */
const NOT_EMPTY = [
  "button, a, input, textarea, select, label, summary, canvas",
  "[role='button'], [role='tab'], [role='checkbox'], [role='switch']",
  "[role='slider'], [role='option'], [role='menu'], [role='listbox']",
  "[role='separator'], [role='dialog'], [role='alertdialog']",
  "[contenteditable='true'], [data-slot='profile-tile']",
  "[data-slot='profile-inspector-frame'], [data-slot='table-action-bar']",
  "[data-sonner-toaster], [data-radix-popper-content-wrapper]",
].join(", ");
const OPEN_LAYER =
  "[data-radix-popper-content-wrapper], [role='dialog'], [role='alertdialog']";

/** A press on a scroll bar is inside the element and outside its content. */
function onScrollBar(target: Element, x: number, y: number): boolean {
  const box = target.getBoundingClientRect();
  return (
    x > box.left + target.clientLeft + target.clientWidth ||
    y > box.top + target.clientTop + target.clientHeight
  );
}

/**
 * Selects the tiles under a rectangle drawn from an empty place. While
 * something is selected it can start anywhere in the window, else only between
 * the tiles. What was selected before stays.
 */
export function useAreaSelect({
  box,
  grid,
  scroller,
  layout,
  ids,
  selected,
  onSelect,
}: {
  /** The hidden layer over the window with the rectangle in it. */
  box: RefObject<HTMLElement | null>;
  /** The element whose top left corner is the first tile's. */
  grid: RefObject<HTMLElement | null>;
  scroller: RefObject<HTMLElement | null>;
  layout: GridLayout | null;
  ids: readonly string[];
  selected: readonly string[];
  onSelect: (ids: string[]) => void;
}) {
  const latest = useRef({ layout, ids, selected, onSelect });
  latest.current = { layout, ids, selected, onSelect };

  useEffect(() => {
    let stop = () => {};

    const onDown = (event: PointerEvent) => {
      stop();
      const { target, clientX, clientY, pointerId } = event;
      const view = scroller.current;
      if (
        event.button !== 0 ||
        event.pointerType === "touch" ||
        !(target instanceof Element) ||
        !view?.checkVisibility() ||
        target.closest(NOT_EMPTY) ||
        document.querySelector(OPEN_LAYER) ||
        onScrollBar(target, clientX, clientY)
      ) {
        return;
      }
      const before = [...latest.current.selected];
      if (!view.contains(target)) {
        if (before.length === 0) return;
        // The top bar would move the window with this pointer.
        event.stopPropagation();
      }

      const start: Place = { x: clientX, y: clientY };
      let last = start;
      let from: Place | null = null;
      let shown = "";
      let frame = 0;

      const visible = (): Area => {
        const { left, top } = view.getBoundingClientRect();
        return {
          left,
          top,
          right: left + view.clientWidth,
          bottom: top + view.clientHeight,
        };
      };
      const draw = () => {
        const corner = grid.current?.getBoundingClientRect();
        const { layout: places, ids: order } = latest.current;
        if (!from || !corner || !places) return;
        const area = visible();
        // The first corner stays on its tile when the grid scrolls, and at its
        // place in the window when it is outside the grid.
        const moved = {
          x: corner.left + from.x,
          y: corner.top + from.y,
        };
        const inside = nearestIn(start, area);
        const first = {
          x: inside.x === start.x ? moved.x : start.x,
          y: inside.y === start.y ? nearestIn(moved, area).y : start.y,
        };
        const drawn = areaBetween(first, last);
        const element = box.current?.firstElementChild;
        if (box.current && element instanceof HTMLElement) {
          element.style.translate = `${drawn.left}px ${drawn.top}px`;
          element.style.width = `${drawn.right - drawn.left}px`;
          element.style.height = `${drawn.bottom - drawn.top}px`;
          box.current.dataset.state = "open";
        }
        const end = nearestIn(last, area);
        const covered = sharedArea(drawn, area)
          ? tilesIn(
              areaBetween(from, {
                x: end.x - corner.left,
                y: end.y - corner.top,
              }),
              places,
              order.length,
            )
          : [];
        const key = `${covered[0]}-${covered.at(-1)}-${covered.length}`;
        if (key === shown) return;
        shown = key;
        latest.current.onSelect(
          paintedSelection(
            before,
            covered.map((index) => order[index]),
          ),
        );
      };
      const step = () => {
        frame = 0;
        const area = visible();
        const reaches = sharedArea(areaBetween(start, last), area);
        const near = nearestIn(last, area);
        const scrolls = reaches && scrollNearEdge(view, near.x, near.y);
        draw();
        if (scrolls) frame = requestAnimationFrame(step);
      };

      const onMove = (at: PointerEvent) => {
        if (at.pointerId !== pointerId) return;
        last = { x: at.clientX, y: at.clientY };
        if (!from) {
          const corner = grid.current?.getBoundingClientRect();
          if (!corner) return;
          if (Math.hypot(last.x - start.x, last.y - start.y) < MOVES_FROM) {
            return;
          }
          const inside = nearestIn(start, visible());
          from = { x: inside.x - corner.left, y: inside.y - corner.top };
        }
        if (frame === 0) frame = requestAnimationFrame(step);
      };
      const onUp = (at: PointerEvent) => {
        if (at.pointerId !== pointerId) return;
        if (from) {
          cancelAnimationFrame(frame);
          draw();
          // The release is no click: one between the tiles ends the selection.
          window.addEventListener("click", swallow, true);
          window.setTimeout(
            () => window.removeEventListener("click", swallow, true),
            0,
          );
        }
        stop();
      };
      const swallow = (at: MouseEvent) => {
        at.preventDefault();
        at.stopPropagation();
      };
      const onKey = (at: KeyboardEvent) => {
        if (at.key !== "Escape" || !from) return;
        at.preventDefault();
        at.stopPropagation();
        latest.current.onSelect(before);
        stop();
      };
      const onEnd = () => stop();
      const noText = (at: Event) => at.preventDefault();
      window.addEventListener("pointermove", onMove);
      window.addEventListener("pointerup", onUp);
      window.addEventListener("pointercancel", onEnd);
      window.addEventListener("contextmenu", onEnd, true);
      window.addEventListener("blur", onEnd);
      window.addEventListener("keydown", onKey, true);
      document.addEventListener("selectstart", noText, true);
      stop = () => {
        cancelAnimationFrame(frame);
        window.removeEventListener("pointermove", onMove);
        window.removeEventListener("pointerup", onUp);
        window.removeEventListener("pointercancel", onEnd);
        window.removeEventListener("contextmenu", onEnd, true);
        window.removeEventListener("blur", onEnd);
        window.removeEventListener("keydown", onKey, true);
        document.removeEventListener("selectstart", noText, true);
        if (box.current) box.current.dataset.state = "closed";
        stop = () => {};
      };
    };

    window.addEventListener("pointerdown", onDown, true);
    return () => {
      window.removeEventListener("pointerdown", onDown, true);
      stop();
    };
  }, [box, grid, scroller]);
}
