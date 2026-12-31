import { useEffect, useState } from "react";

/**
 * False for the first frame of a chart, so its bars have a baseline to grow
 * from. True at once in a hidden window or with reduced motion: a frame may
 * never come there, and the data must not wait for one.
 */
export function useDrawn(): boolean {
  const [drawn, setDrawn] = useState(
    () =>
      document.hidden ||
      window.matchMedia("(prefers-reduced-motion: reduce)").matches,
  );
  useEffect(() => {
    if (drawn) return;
    const frame = requestAnimationFrame(() => {
      setDrawn(true);
    });
    // A busy or throttled window still shows the data.
    const limit = window.setTimeout(() => {
      setDrawn(true);
    }, 200);
    return () => {
      cancelAnimationFrame(frame);
      window.clearTimeout(limit);
    };
  }, [drawn]);
  return drawn;
}
