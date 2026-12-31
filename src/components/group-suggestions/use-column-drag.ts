import {
  type PointerEvent as ReactPointerEvent,
  useCallback,
  useEffect,
  useRef,
  useState,
} from "react";

/** A press becomes a drag after this many pixels. */
const SLOP = 5;
const EDGE = 40;

const columnAt = (x: number, y: number): string | null =>
  document.elementFromPoint(x, y)?.closest<HTMLElement>("[data-sort-column]")
    ?.dataset.sortColumn ?? null;

/**
 * Drags a profile between the columns of the review. By the pointer, since
 * the web views of some systems keep the drags of a page to themselves.
 */
export function useColumnDrag(onDrop: (id: string, column: string) => void) {
  const [dragged, setDragged] = useState<string | null>(null);
  const [over, setOver] = useState<string | null>(null);
  const scroller = useRef<HTMLDivElement | null>(null);
  const drop = useRef(onDrop);
  drop.current = onDrop;
  const stop = useRef<(() => void) | null>(null);
  useEffect(() => () => stop.current?.(), []);

  const grab = useCallback(
    (event: ReactPointerEvent<HTMLElement>, id: string) => {
      if (event.button !== 0 || !event.isPrimary) return;
      stop.current?.();
      const source = event.currentTarget;
      const box = source.getBoundingClientRect();
      const from = { x: event.clientX, y: event.clientY };
      let ghost: HTMLElement | null = null;

      const move = (now: PointerEvent) => {
        const x = now.clientX - from.x;
        const y = now.clientY - from.y;
        if (!ghost) {
          if (Math.hypot(x, y) < SLOP) return;
          ghost = source.cloneNode(true) as HTMLElement;
          ghost.removeAttribute("id");
          ghost.setAttribute("aria-hidden", "true");
          Object.assign(ghost.style, {
            position: "fixed",
            left: `${box.left}px`,
            top: `${box.top}px`,
            width: `${box.width}px`,
            zIndex: "10001",
            pointerEvents: "none",
          });
          document.body.append(ghost);
          setDragged(id);
        }
        ghost.style.transform = `translate(${x}px, ${y}px)`;
        setOver(columnAt(now.clientX, now.clientY));
        const list = scroller.current;
        const edges = list?.getBoundingClientRect();
        if (list && edges) {
          if (now.clientY < edges.top + EDGE) list.scrollTop -= 8;
          else if (now.clientY > edges.bottom - EDGE) list.scrollTop += 8;
        }
      };
      const end = (now: PointerEvent | null) => {
        window.removeEventListener("pointermove", move);
        window.removeEventListener("pointerup", end);
        window.removeEventListener("pointercancel", cancel);
        window.removeEventListener("keydown", escape, true);
        stop.current = null;
        if (!ghost) return;
        ghost.remove();
        setDragged(null);
        setOver(null);
        // The click that ends a drag is not a choice.
        const swallow = (click: MouseEvent) => {
          click.preventDefault();
          click.stopPropagation();
        };
        window.addEventListener("click", swallow, { capture: true });
        window.setTimeout(
          () => window.removeEventListener("click", swallow, true),
          0,
        );
        const to = now && columnAt(now.clientX, now.clientY);
        if (to) drop.current(id, to);
      };
      const cancel = () => end(null);
      const escape = (key: KeyboardEvent) => {
        if (key.key !== "Escape" || !ghost) return;
        key.preventDefault();
        key.stopPropagation();
        cancel();
      };
      window.addEventListener("pointermove", move);
      window.addEventListener("pointerup", end);
      window.addEventListener("pointercancel", cancel);
      window.addEventListener("keydown", escape, true);
      stop.current = cancel;
    },
    [],
  );

  return { grab, dragged, over, scroller };
}
