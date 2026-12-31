/**
 * Selecting by painting: after a long press the pointer goes over tiles and
 * selects them, and going back takes them out again. Kept free of runtime
 * imports so `paint.test.mjs` loads it directly.
 */

/**
 * The tiles of the stroke after the pointer reached `id`. A tile that the
 * stroke has already ends it there: what came later is taken back.
 */
export function paint(stroke: readonly string[], id: string): string[] {
  const at = stroke.indexOf(id);
  return at >= 0 ? stroke.slice(0, at + 1) : [...stroke, id];
}

/** What is selected during a stroke: what was, and what the stroke has. */
export function paintedSelection(
  before: readonly string[],
  stroke: readonly string[],
): string[] {
  const known = new Set(before);
  return [...before, ...stroke.filter((id) => !known.has(id))];
}

/** The points between two positions, close enough to miss no tile. */
export function between(
  from: { x: number; y: number },
  to: { x: number; y: number },
  step: number,
): { x: number; y: number }[] {
  const parts = Math.max(
    1,
    Math.ceil(Math.hypot(to.x - from.x, to.y - from.y) / step),
  );
  return Array.from({ length: parts }, (_, part) => {
    const share = (part + 1) / parts;
    return {
      x: from.x + (to.x - from.x) * share,
      y: from.y + (to.y - from.y) * share,
    };
  });
}
