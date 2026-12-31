import type { PanInfo } from "motion/react";
import {
  type PointerEvent as ReactPointerEvent,
  type RefObject,
  useCallback,
  useEffect,
  useRef,
  useState,
} from "react";
import { type GridLayout, tileAt } from "@/components/profile-grid/grid-layout";
import {
  between,
  paint,
  paintedSelection,
} from "@/components/profile-grid/paint";
import { flyInto } from "@/components/profile-grid/tile-flight";
import { useProfileGroupDrag } from "@/components/profile-group-drag";
import type { ProfileList } from "@/components/profile-list/use-profile-list";
import { profileIdAt } from "@/components/profile-list/use-row-keys";
import { scrollNearEdge } from "@/components/row-reorder";
import { featureUsed } from "@/lib/feature-use";

/** A press this long starts the selection. */
export const LONG_PRESS_MS = 450;
/** A press that moves this far is no press. */
const MOVES_FROM = 5;
export const TILE_CONTROL =
  'button, a, input, textarea, [role="checkbox"], [contenteditable="true"]';
/** What a press must leave alone. */
const TYPING = 'input, textarea, [contenteditable="true"]';

const NO_SPEED = { x: 0, y: 0 };

interface Press {
  id: string;
  pointerId: number;
  /** In the window, and on the page. */
  start: { x: number; y: number; pageX: number; pageY: number };
  last: { x: number; y: number };
  /** It began on a button of the tile, which cannot be dragged by it. */
  onControl: boolean;
  phase: "waits" | "paints" | "drags";
  timer: number;
  frame: number;
  stroke: string[];
  before: string[];
}

/**
 * What a held pointer does with tiles. Before 450 ms a move drags the tile, or
 * the selection it is in, onto a group tab or between other tiles. After
 * 450 ms without a move the tile is selected, and the pointer selects every
 * tile it goes over.
 */
export function useTilePress({
  list,
  grid,
  scroller,
  layout,
  ids,
}: {
  list: ProfileList;
  /** The element whose top left corner is the first tile's. */
  grid: RefObject<HTMLElement | null>;
  scroller: RefObject<HTMLElement | null>;
  layout: GridLayout | null;
  /** The profiles in their order. */
  ids: readonly string[];
}) {
  const drag = useProfileGroupDrag();
  const latest = useRef({ drag, list, layout, ids });
  latest.current = { drag, list, layout, ids };
  const press = useRef<Press | null>(null);
  const [held, setHeld] = useState<string | null>(null);
  /** The release after a long press or a drag is no click. */
  const spent = useRef(false);
  const stop = useRef<() => void>(() => {});

  useEffect(() => () => stop.current(), []);

  const onPointerDown = useCallback(
    (event: ReactPointerEvent<HTMLElement>) => {
      stop.current();
      spent.current = false;
      const target = event.target as HTMLElement;
      const id = profileIdAt(target);
      const tile = target.closest<HTMLElement>("[data-slot='profile-tile']");
      if (event.button !== 0 || !id || !tile || target.closest(TYPING)) return;
      const { clientX: x, clientY: y, pageX, pageY, pointerId } = event;
      const now: Press = {
        id,
        pointerId,
        start: { x, y, pageX, pageY },
        last: { x, y },
        onControl: target.closest(TILE_CONTROL) !== null,
        phase: "waits",
        timer: 0,
        frame: 0,
        stroke: [],
        before: [],
      };
      press.current = now;
      setHeld(id);

      const show = () => {
        latest.current.list.props.onSelectedProfilesChange(
          paintedSelection(now.before, now.stroke),
        );
      };
      const paintTo = (to: { x: number; y: number }) => {
        const { layout: places, ids: order } = latest.current;
        const corner = grid.current?.getBoundingClientRect();
        if (!places || !corner) return;
        let { stroke } = now;
        for (const point of between(now.last, to, places.tile / 3)) {
          const index = tileAt(
            { x: point.x - corner.left, y: point.y - corner.top },
            places,
            order.length,
          );
          if (index !== null && order[index]) {
            if (stroke[stroke.length - 1] !== order[index]) {
              stroke = paint(stroke, order[index]);
            }
          }
        }
        now.last = to;
        if (stroke !== now.stroke) {
          now.stroke = stroke;
          show();
        }
      };
      const scroll = () => {
        now.frame = 0;
        if (now.phase !== "paints" || !scroller.current) return;
        if (scrollNearEdge(scroller.current, now.last.x, now.last.y)) {
          paintTo(now.last);
          now.frame = requestAnimationFrame(scroll);
        }
      };

      const info = (at: PointerEvent): PanInfo => ({
        point: { x: at.pageX, y: at.pageY },
        offset: { x: at.pageX - pageX, y: at.pageY - pageY },
        delta: NO_SPEED,
        velocity: NO_SPEED,
      });
      const startDrag = (at: PointerEvent) => {
        const { drag: carrier, list: from } = latest.current;
        const profile = from.profilesById.get(id);
        if (
          now.onControl ||
          !carrier ||
          !profile ||
          event.pointerType === "touch"
        ) {
          stop.current();
          return;
        }
        now.phase = "drags";
        spent.current = true;
        const { meta } = from;
        carrier.start(
          {
            profiles: meta.selectedProfiles.includes(id)
              ? meta.selectedDragProfiles
              : [profile],
            element: tile,
            rect: new DOMRect(x + 10, y + 10),
            canMove: (targets) =>
              latest.current.list.meta.canDragProfiles(targets),
            reorder: (...args) =>
              latest.current.list.order.reorderProfiles(...args),
          },
          info(at),
        );
      };

      now.timer = window.setTimeout(() => {
        if (now.phase !== "waits") return;
        now.phase = "paints";
        featureUsed("longPress");
        spent.current = true;
        now.before = latest.current.list.props.selectedProfiles;
        now.stroke = [id];
        setHeld(null);
        show();
      }, LONG_PRESS_MS);

      const onMove = (at: PointerEvent) => {
        if (at.pointerId !== pointerId) return;
        if (now.phase === "drags") {
          latest.current.drag?.move(info(at));
        } else if (now.phase === "paints") {
          paintTo({ x: at.clientX, y: at.clientY });
          if (now.frame === 0) now.frame = requestAnimationFrame(scroll);
        } else if (Math.hypot(at.clientX - x, at.clientY - y) >= MOVES_FROM) {
          window.clearTimeout(now.timer);
          setHeld(null);
          startDrag(at);
        }
      };
      const onUp = (at: PointerEvent) => {
        if (at.pointerId !== pointerId) return;
        const dragged = now.phase === "drags";
        stop.current();
        if (dragged) drop(at);
      };
      const drop = (at: PointerEvent) => {
        const tab = document
          .elementFromPoint(at.clientX, at.clientY)
          ?.closest("[data-profile-group-drop][data-drop-state='target']");
        if (tab && latest.current.list.motionAllowed) {
          flyInto(
            [
              ...document.querySelectorAll(
                "[data-slot='profile-tile'][data-moving] > [data-slot='tile-picture']",
              ),
            ],
            tab,
          );
        }
        latest.current.drag?.end(info(at));
      };
      const onCancel = (at: PointerEvent) => {
        if (at.pointerId === pointerId) stop.current();
      };
      // A finger that paints must not scroll the list under it.
      const onTouchMove = (at: TouchEvent) => {
        if (now.phase === "paints") at.preventDefault();
      };
      const onKey = (at: KeyboardEvent) => {
        if (at.key === "Escape" && now.phase !== "drags") stop.current();
      };
      // Ctrl+click on a Mac is a press and a menu: the menu has it. The pointer
      // of a window that lost the focus may never come up.
      const onMenu = (at: MouseEvent) => {
        if ((at as PointerEvent).pointerType !== "touch") stop.current();
      };
      const onBlur = () => stop.current();
      window.addEventListener("contextmenu", onMenu, true);
      window.addEventListener("blur", onBlur);
      window.addEventListener("pointermove", onMove);
      window.addEventListener("pointerup", onUp);
      window.addEventListener("pointercancel", onCancel);
      window.addEventListener("touchmove", onTouchMove, { passive: false });
      window.addEventListener("keydown", onKey, true);
      stop.current = () => {
        window.clearTimeout(now.timer);
        cancelAnimationFrame(now.frame);
        window.removeEventListener("contextmenu", onMenu, true);
        window.removeEventListener("blur", onBlur);
        window.removeEventListener("pointermove", onMove);
        window.removeEventListener("pointerup", onUp);
        window.removeEventListener("pointercancel", onCancel);
        window.removeEventListener("touchmove", onTouchMove);
        window.removeEventListener("keydown", onKey, true);
        press.current = null;
        stop.current = () => {};
        setHeld(null);
      };
    },
    [grid, scroller],
  );

  /** Answers whether a click belongs to a long press or a drag that ended. */
  const takeSpent = useCallback(() => {
    const was = spent.current;
    spent.current = false;
    return was;
  }, []);

  return {
    onPointerDown,
    takeSpent,
    /** The tile under a pointer that is held and not yet a long press. */
    held,
    isPressing: useCallback(() => press.current !== null, []),
    movingIds: drag?.movingIds,
  };
}
