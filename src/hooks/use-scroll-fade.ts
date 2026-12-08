import { type RefObject, useEffect } from "react";

/**
 * Track scroll position on a vertical scroll container and write the result
 * to `data-fade-top` / `data-fade-bottom` attributes on the element. The
 * `.scroll-fade` CSS utility in `globals.css` reads these attributes and
 * shows fade gradients only in directions that are actually scrollable.
 *
 * A ResizeObserver watches the container AND its direct children, so a
 * content height change (rows added, a virtualizer's padding rows) computes
 * the fade state again. The state is read once per frame at most, and an
 * attribute is written only when it changes: a scroll or a row that mounts
 * forces no extra layout.
 */
export function useScrollFade<T extends HTMLElement>(
  ref: RefObject<T | null>,
): void {
  useEffect(() => {
    const el = ref.current;
    if (!el) return;

    let frame = 0;
    let fadeTop: boolean | null = null;
    let fadeBottom: boolean | null = null;
    const measure = () => {
      frame = 0;
      const top = el.scrollTop > 1;
      const bottom = el.scrollHeight - el.clientHeight - el.scrollTop > 1;
      if (top !== fadeTop) {
        fadeTop = top;
        el.setAttribute("data-fade-top", top ? "true" : "false");
      }
      if (bottom !== fadeBottom) {
        fadeBottom = bottom;
        el.setAttribute("data-fade-bottom", bottom ? "true" : "false");
      }
    };
    const update = () => {
      if (!frame) frame = requestAnimationFrame(measure);
    };

    measure();
    el.addEventListener("scroll", update, { passive: true });

    const ro = new ResizeObserver(update);
    const observeChildren = () => {
      ro.disconnect();
      ro.observe(el);
      for (const child of Array.from(el.children)) {
        ro.observe(child);
      }
    };
    observeChildren();

    // A new direct child gets the ResizeObserver too. Deeper changes resize
    // a direct child, which the ResizeObserver already reports.
    const mo = new MutationObserver(() => {
      observeChildren();
      update();
    });
    mo.observe(el, { childList: true });

    return () => {
      cancelAnimationFrame(frame);
      el.removeEventListener("scroll", update);
      ro.disconnect();
      mo.disconnect();
    };
  }, [ref]);
}
