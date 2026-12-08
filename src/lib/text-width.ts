let context: CanvasRenderingContext2D | null | undefined;
const widths = new Map<string, number>();
/** Room for every name in a table of a few thousand rows, several columns. */
const MAX_CACHED_WIDTHS = 20_000;

/**
 * The canvas font for a size and weight in the app's sans or mono font.
 * Reading the font variable computes the root's style, so a caller that
 * measures many texts reads it once.
 */
function canvasFont(
  size: number,
  kind: "sans" | "mono",
  weight: number,
): string {
  const family =
    getComputedStyle(document.documentElement)
      .getPropertyValue(`--font-${kind}`)
      .trim() || (kind === "mono" ? "monospace" : "sans-serif");
  return `${weight} ${size}px ${family}`;
}

function measure(font: string, text: string): number {
  const key = `${font}\n${text}`;
  const cached = widths.get(key);
  if (cached !== undefined) return cached;
  if (context === undefined)
    context = document.createElement("canvas").getContext("2d");
  if (!context) return 0;
  context.font = font;
  const width = Math.ceil(context.measureText(text).width);
  if (widths.size >= MAX_CACHED_WIDTHS) widths.clear();
  widths.set(key, width);
  return width;
}

/** Width in px of `text` in a CSS `font` (weight, size, family). */
export function fontTextWidth(font: string, text: string): number {
  if (typeof document === "undefined") return 0;
  return measure(font, text);
}

/** Width in px of `text` at `size` px in the app's sans or mono font. */
export function textWidth(
  text: string,
  size: number,
  kind: "sans" | "mono" = "sans",
  weight = 400,
): number {
  if (typeof document === "undefined") return 0;
  return measure(canvasFont(size, kind, weight), text);
}

/**
 * The width a column needs to show its longest value whole: the text plus
 * `chrome` (padding, icons), between `min` and `max`. `min` when every value
 * is empty.
 */
export function contentColumnWidth(
  texts: readonly string[],
  {
    size = 14,
    kind = "sans",
    chrome,
    min,
    max,
  }: {
    size?: number;
    kind?: "sans" | "mono";
    chrome: number;
    min: number;
    max: number;
  },
): number {
  if (typeof document === "undefined") return min;
  const font = canvasFont(size, kind, 400);
  let longest = 0;
  for (const text of new Set(texts)) {
    if (text) longest = Math.max(longest, measure(font, text));
  }
  if (longest === 0) return min;
  return Math.min(max, Math.max(min, longest + chrome));
}
