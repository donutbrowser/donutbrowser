/**
 * Groucho glasses for the donut logo, in a 24 by 24 box that is 1.2 times
 * the logo's own box, on the same center. Each part is stroked in the ink
 * color, at its own width, and filled as named.
 */
export interface DisguisePart {
  d: string;
  width: number;
  fill?: "paper" | "nose" | "ink";
}

export const DISGUISE_PARTS: readonly DisguisePart[] = [
  { d: "M5.3 6.4Q8.2 4.6 10.8 6.1M13.2 6.1Q15.8 4.6 18.7 6.4", width: 1.5 },
  { d: "M5.5 9.4 3.2 8.6M18.5 9.4l2.3-.8M11.3 9.6q.7-.7 1.4 0", width: 1 },
  {
    d: "M5.5 10a2.9 2.9 0 1 0 5.8 0a2.9 2.9 0 1 0-5.8 0Z",
    width: 1.1,
    fill: "paper",
  },
  {
    d: "M12.7 10a2.9 2.9 0 1 0 5.8 0a2.9 2.9 0 1 0-5.8 0Z",
    width: 1.1,
    fill: "paper",
  },
  {
    d: "M10.2 13.3a1.8 2.2 0 1 0 3.6 0a1.8 2.2 0 1 0-3.6 0Z",
    width: 0.6,
    fill: "nose",
  },
  {
    d: "M7.6 16.6c1.6-1.5 3.4-1.2 4.4-.5 1-.7 2.8-1 4.4.5-1.6.7-3.2.5-4.4 0-1.2.5-2.8.7-4.4 0Z",
    width: 0.4,
    fill: "ink",
  },
];

/** The paper-colored edge under every part, so the glasses read over the donut. */
export const DISGUISE_EDGE = 2.6;

/** The disguise box over the logo box. */
export const DISGUISE_SCALE = 1.2;
