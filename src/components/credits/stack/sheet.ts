/**
 * Where each cut picture is on a sheet. `scripts/rings/render.mjs` makes the
 * sheets from the same numbers. Lengths are in units of the scene.
 */
import { HIGHEST } from "./model.ts";

/** Pixels of a sheet for one unit. The floor is soft, so half of it is enough. */
export const UNIT = 104;
export const FLOOR_UNIT = UNIT / 2;
/** The camera looks down a little, and all lines of sight are parallel. */
export const DOWN = 0.243;
export const HIGH = Math.sqrt(1 - DOWN * DOWN);
/** So many pictures of a ring that is being eaten. The last one is whole. */
export const BITES = 16;

/** Width and height of a ring's picture, with the middle of the ring in its middle. */
export const RING = [2.84, 1.24] as const;
/** The floor. The foot of the peg is this far under its upper edge. */
export const FLOOR = [4.4, 1.6] as const;
export const FLOOR_DOWN = 0.85;
/** The peg, from a little over its round end down. */
export const ROD = [0.5, 7.9] as const;
export const ROD_OVER = 0.24;

/** The pictures of a ring: one under others, one under others that float, one in the air, and the bites. */
export const UNDER_ALL = 0;
export const UNDER_FAR = 1;
export const IN_AIR = 2;
/** The top ring, and the one that lies under it, with `bite` sixteenths left of the top one. */
export const topOf = (bite: number): number => 2 + bite;
export const underOf = (bite: number): number => 2 + BITES + bite;
export const FOOT = 3 + 2 * BITES;
const RINGS = FOOT + 1;

const px = (units: number, unit = UNIT): number => Math.round(units * unit);
const COLUMNS = 8;
const [ringWide, ringHigh] = [px(RING[0]), px(RING[1])];
const [floorWide, floorHigh] = [
  px(FLOOR[0], FLOOR_UNIT),
  px(FLOOR[1], FLOOR_UNIT),
];
/** Empty pixels between two pictures, because a smaller one is mixed from its neighbours too. */
const AIR = 8;
const FLOORS_IN_ROW = 10;
const ringRows = Math.ceil((RINGS * 2) / COLUMNS);
const floorRows = Math.ceil((HIGHEST + 1) / FLOORS_IN_ROW);
const rodAt = Math.max(
  COLUMNS * (ringWide + AIR),
  FLOORS_IN_ROW * (floorWide + AIR),
);

export const SHEET = {
  width: rodAt + px(ROD[0]),
  height: Math.max(
    ringRows * (ringHigh + AIR) + floorRows * (floorHigh + AIR),
    px(ROD[1]),
  ),
};

/** Left, top, width and height on the sheet. */
export type Cut = readonly [x: number, y: number, w: number, h: number];

/** `front` is only the half of the ring before the peg. */
export function ringCut(cell: number, front = false): Cut {
  const at = cell * 2 + (front ? 1 : 0);
  return [
    (at % COLUMNS) * (ringWide + AIR),
    Math.floor(at / COLUMNS) * (ringHigh + AIR),
    ringWide,
    ringHigh,
  ];
}
export const floorCut = (rings: number): Cut => [
  (rings % FLOORS_IN_ROW) * (floorWide + AIR),
  ringRows * (ringHigh + AIR) +
    Math.floor(rings / FLOORS_IN_ROW) * (floorHigh + AIR),
  floorWide,
  floorHigh,
];
export const rodCut: Cut = [rodAt, 0, px(ROD[0]), px(ROD[1])];
