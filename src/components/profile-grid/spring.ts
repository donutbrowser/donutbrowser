/**
 * The spring of every small motion of a tile, as a curve that the compositor
 * runs by itself: it goes over the end by 4 % and settles. A webview without
 * `linear()` gets the plain curve.
 */
const SPRING =
  "linear(0, 0.18 8%, 0.51 18%, 0.82 29%, 0.98 39%, 1.036 48%, 1.04 55%, 1.02 69%, 1.004 84%, 1)";
const PLAIN = "cubic-bezier(0.23, 1, 0.32, 1)";

/** For what crosses the page: over the end by 4 % would be a long way there. */
export const TRAVEL = PLAIN;

let easing: string | null = null;

export function springEasing(): string {
  easing ??= CSS.supports("transition-timing-function", SPRING)
    ? SPRING
    : PLAIN;
  return easing;
}
