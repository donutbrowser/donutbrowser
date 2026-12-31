import { useCallback, useEffect, useRef, useState } from "react";
import { isCalm } from "./calm";

const LIST = '[data-slot="profile-workspace"]';
const SELECTED = `${LIST} [aria-selected="true"], ${LIST} [aria-checked="true"]`;
const OPEN =
  '[role="menu"], [role="dialog"], [role="alertdialog"], [role="listbox"]';
/** While a change waits, this often is looked if it may come. */
const LOOK_MS = 400;

/** Presses and keys of the whole window, for as long as somebody asks. */
function watchHands() {
  let pressed = false;
  let last = 0;
  /** Where the pointer is; null outside of the window. */
  let point: { x: number; y: number } | null = null;
  const down = () => {
    pressed = true;
    last = performance.now();
  };
  const up = () => {
    pressed = false;
    last = performance.now();
  };
  const key = () => {
    last = performance.now();
  };
  const move = (event: PointerEvent) => {
    point = { x: event.clientX, y: event.clientY };
  };
  const leave = () => {
    point = null;
  };
  const options = { capture: true, passive: true };
  window.addEventListener("pointerdown", down, options);
  window.addEventListener("pointerup", up, options);
  window.addEventListener("pointercancel", up, options);
  window.addEventListener("dragend", up, options);
  window.addEventListener("keydown", key, options);
  window.addEventListener("pointermove", move, options);
  document.documentElement.addEventListener("pointerleave", leave);
  return {
    calm: () => {
      const focused = document.activeElement;
      return isCalm({
        pressed,
        since: last === 0 ? Number.POSITIVE_INFINITY : performance.now() - last,
        over:
          point !== null &&
          document.elementFromPoint(point.x, point.y)?.closest(LIST) != null,
        selected: document.querySelector(SELECTED) !== null,
        typing:
          focused instanceof HTMLElement &&
          (focused.isContentEditable ||
            focused.matches('input:not([type="checkbox"]), textarea')),
        open: document.querySelector(OPEN) !== null,
      });
    },
    stop: () => {
      window.removeEventListener("pointerdown", down, options);
      window.removeEventListener("pointerup", up, options);
      window.removeEventListener("pointercancel", up, options);
      window.removeEventListener("dragend", up, options);
      window.removeEventListener("keydown", key, options);
      window.removeEventListener("pointermove", move, options);
      document.documentElement.removeEventListener("pointerleave", leave);
    },
  };
}

/**
 * `value`, but a change of it waits until it gets in nobody's way. `now` takes
 * a value at once, for what the person did themselves.
 */
export function useCalmly<T>(
  value: T,
  isSame: (a: T, b: T) => boolean,
): [shown: T, now: (value: T) => void] {
  const [shown, setShown] = useState(value);
  const hands = useRef<ReturnType<typeof watchHands> | null>(null);
  useEffect(() => {
    const own = watchHands();
    hands.current = own;
    return own.stop;
  }, []);
  const waits = !isSame(value, shown);
  const next = useRef(value);
  next.current = value;
  useEffect(() => {
    if (!waits) return;
    const timer = window.setInterval(() => {
      if (hands.current?.calm()) setShown(next.current);
    }, LOOK_MS);
    return () => window.clearInterval(timer);
  }, [waits]);
  return [shown, useCallback((own: T) => setShown(own), [])];
}
