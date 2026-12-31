import {
  type RefObject,
  useEffect,
  useLayoutEffect,
  useRef,
  useState,
} from "react";
import { createPortal } from "react-dom";

/** A look first, then the words. */
const OPEN_MS = 300;
/** Going from one icon to the next shows the next one at once. */
const WARM_MS = 400;
const AWAY = 6;
const EDGE = 8;

interface Shown {
  target: HTMLElement;
  text: string;
}

/** The words of an element: `data-tip`, or `data-tip-cut` while its text is cut. */
function tipOf(target: EventTarget | null): Shown | null {
  const element = (target as Element | null)?.closest<HTMLElement>(
    "[data-tip], [data-tip-cut]",
  );
  if (!element) return null;
  const { tip, tipCut } = element.dataset;
  if (tip) return { target: element, text: tip };
  const box = element.firstElementChild ?? element;
  return tipCut && box.scrollWidth > box.clientWidth
    ? { target: element, text: tipCut }
    : null;
}

/**
 * One tooltip for everything in `root` that has a `data-tip`. A tooltip of its
 * own for each icon of a long grid costs more than the icons. The elements
 * carry their name for a screen reader themselves.
 */
export function SharedTooltip({
  root,
}: {
  root: RefObject<HTMLElement | null>;
}) {
  const [shown, setShown] = useState<Shown | null>(null);
  const box = useRef<HTMLDivElement>(null);

  useEffect(() => {
    const element = root.current;
    if (!element) return;
    let timer = 0;
    let current: HTMLElement | null = null;
    let closedAt = Number.NEGATIVE_INFINITY;
    const close = () => {
      window.clearTimeout(timer);
      if (!current) return;
      current = null;
      setShown((before) => {
        if (before) closedAt = performance.now();
        return null;
      });
    };
    const open = (event: Event, wait: number) => {
      const next = tipOf(event.target);
      if (next?.target === current) return;
      close();
      if (!next) return;
      current = next.target;
      const warm = performance.now() - closedAt < WARM_MS;
      timer = window.setTimeout(() => setShown(next), warm ? 0 : wait);
    };
    const onOver = (event: PointerEvent) => {
      if (event.pointerType !== "touch") open(event, OPEN_MS);
    };
    const onFocus = (event: FocusEvent) => {
      if ((event.target as Element).matches(":focus-visible")) open(event, 0);
      else close();
    };
    element.addEventListener("pointerover", onOver);
    element.addEventListener("pointerleave", close);
    element.addEventListener("pointerdown", close);
    element.addEventListener("focusin", onFocus);
    element.addEventListener("focusout", close);
    window.addEventListener("scroll", close, true);
    window.addEventListener("keydown", close, true);
    return () => {
      window.clearTimeout(timer);
      element.removeEventListener("pointerover", onOver);
      element.removeEventListener("pointerleave", close);
      element.removeEventListener("pointerdown", close);
      element.removeEventListener("focusin", onFocus);
      element.removeEventListener("focusout", close);
      window.removeEventListener("scroll", close, true);
      window.removeEventListener("keydown", close, true);
    };
  }, [root]);

  // Placed before the first paint: above the element, or below at the top.
  useLayoutEffect(() => {
    const tip = box.current;
    if (!shown || !tip) return;
    const at = shown.target.getBoundingClientRect();
    const { offsetWidth: width, offsetHeight: height } = tip;
    const left = Math.min(
      Math.max(EDGE, at.left + at.width / 2 - width / 2),
      window.innerWidth - width - EDGE,
    );
    const above = at.top - height - AWAY;
    const top = above >= EDGE ? above : at.bottom + AWAY;
    tip.style.transform = `translate(${Math.round(left)}px, ${Math.round(top)}px)`;
  }, [shown]);

  if (!shown) return null;
  return createPortal(
    <div
      ref={box}
      role="tooltip"
      data-slot="shared-tooltip"
      className="pointer-events-none fixed top-0 left-0 z-50000 w-fit max-w-[min(20rem,calc(100vw-1rem))] rounded-md bg-primary px-3 py-1.5 text-xs text-balance break-words whitespace-pre-line text-primary-foreground"
    >
      {shown.text}
    </div>,
    document.body,
  );
}
