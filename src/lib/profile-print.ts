/**
 * The fingerprint a profile wears: five ridges whose breaks come from its
 * name. The creation dialog draws it in motion, the tiles draw it still.
 */
export const PRINT_SIZE = 56;
export const PRINT_CENTER = PRINT_SIZE / 2;
const CORE_Y = 25;
const BOUND = 21;
const RIDGES = [2.5, 6.75, 11, 15.25, 19.5];
export const PRINT_RIDGES = RIDGES.length;

export function printHash(text: string): number {
  let value = 0x811c9dc5;
  for (let i = 0; i < text.length; i += 1) {
    value ^= text.charCodeAt(i);
    value = Math.imul(value, 0x01000193);
  }
  return value >>> 0;
}

function random(seed: number) {
  let state = seed || 1;
  return () => {
    state = (state + 0x6d2b79f5) | 0;
    let t = Math.imul(state ^ (state >>> 15), 1 | state);
    t = (t + Math.imul(t ^ (t >>> 7), 61 | t)) ^ t;
    return ((t ^ (t >>> 14)) >>> 0) / 4294967296;
  };
}

const round = (n: number) => Number(n.toFixed(2));

/** One loop of the print: an arch over the core whose legs run down to the
 * print's round edge, so the inner loops reach further down. */
function ridgePath(radius: number): string {
  const end = PRINT_CENTER + Math.sqrt(BOUND * BOUND - radius * radius);
  const drop = end - CORE_Y;
  const flare = radius < RIDGES[RIDGES.length - 1] ? 1 : 0;
  const left = PRINT_CENTER - radius;
  const right = PRINT_CENTER + radius;
  return [
    `M${round(left - flare)} ${round(end)}`,
    `C${round(left - flare)} ${round(end - drop * 0.5)} ${left} ${round(CORE_Y + drop * 0.3)} ${left} ${CORE_Y}`,
    `A${radius} ${radius} 0 0 1 ${right} ${CORE_Y}`,
    `C${right} ${round(CORE_Y + drop * 0.3)} ${round(right + flare)} ${round(end - drop * 0.5)} ${round(right + flare)} ${round(end)}`,
  ].join("");
}

/** The ridges, core first. */
export const PRINT_PATHS = RIDGES.map(ridgePath);

export interface PrintSegment {
  id: "head" | "tail";
  offset: number;
  length: number;
}

/**
 * Where each ridge breaks and ends, drawn from the name, in parts of its
 * length. `step` counts the ridges formed again while the profile is created,
 * core first. 0 is the name's own print.
 */
export function printSegments(seed: string, step = 0): PrintSegment[][] {
  const base = seed.trim().toLowerCase();
  return RIDGES.map((_, ridge) => {
    const turn =
      step > ridge ? Math.floor((step - 1 - ridge) / RIDGES.length) + 1 : 0;
    const next = random(printHash(`${base}#${ridge}#${turn}`));
    const start = next() * 0.1;
    const stop = 0.9 + next() * 0.1;
    const middle = 0.25 + next() * 0.5;
    const half = 0.025 + next() * 0.03;
    return [
      { id: "head", offset: start, length: middle - half - start },
      { id: "tail", offset: middle + half, length: stop - middle - half },
    ];
  });
}

/** One ridge as a dash pattern over a path length of 100. */
export interface PrintDash {
  array: string;
  /** Where the pattern starts, as `stroke-dashoffset`. */
  offset: number;
}

const DASHES_KEPT = 2000;
const dashes = new Map<string, PrintDash[]>();

/** The still print of a name. Kept, because a scroll asks for it again. */
export function printDashes(seed: string): PrintDash[] {
  let print = dashes.get(seed);
  if (!print) {
    if (dashes.size > DASHES_KEPT) dashes.clear();
    print = printSegments(seed).map(([head, tail]) => {
      const gap = tail.offset - head.offset - head.length;
      return {
        array: [head.length, gap, tail.length, 2]
          .map((part) => round(part * 100))
          .join(" "),
        offset: round(-head.offset * 100),
      };
    });
    dashes.set(seed, print);
  }
  return print;
}
