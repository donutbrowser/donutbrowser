/**
 * Selecting by drawing a rectangle: which tiles it covers. Kept free of runtime
 * imports so `area.test.mjs` loads it directly.
 */

import { GAP_X, GAP_Y, type GridLayout, type Place } from "./grid-layout.ts";

export interface Area {
  left: number;
  top: number;
  right: number;
  bottom: number;
}

export function areaBetween(a: Place, b: Place): Area {
  return {
    left: Math.min(a.x, b.x),
    top: Math.min(a.y, b.y),
    right: Math.max(a.x, b.x),
    bottom: Math.max(a.y, b.y),
  };
}

/** What two areas share, or null when they do not touch. */
export function sharedArea(a: Area, b: Area): Area | null {
  const shared = {
    left: Math.max(a.left, b.left),
    top: Math.max(a.top, b.top),
    right: Math.min(a.right, b.right),
    bottom: Math.min(a.bottom, b.bottom),
  };
  return shared.left <= shared.right && shared.top <= shared.bottom
    ? shared
    : null;
}

export function nearestIn(point: Place, area: Area): Place {
  return {
    x: Math.min(area.right, Math.max(area.left, point.x)),
    y: Math.min(area.bottom, Math.max(area.top, point.y)),
  };
}

/** The first and last cell of one direction that an edge pair touches. */
function cells(
  from: number,
  to: number,
  step: number,
  size: number,
  count: number,
): [number, number] {
  const first = Math.floor(from / step);
  return [
    // Only the gap after a cell is no part of it.
    Math.max(0, from - first * step > size ? first + 1 : first),
    Math.min(count - 1, Math.floor(to / step)),
  ];
}

/** The places in the order of the tiles that an area of the grid covers. */
export function tilesIn(
  area: Area,
  layout: GridLayout,
  count: number,
): number[] {
  const rows = Math.ceil(count / layout.columns);
  const [firstColumn, lastColumn] = cells(
    area.left,
    area.right,
    layout.tile + GAP_X,
    layout.tile,
    layout.columns,
  );
  const [firstRow, lastRow] = cells(
    area.top,
    area.bottom,
    layout.row,
    layout.row - GAP_Y,
    rows,
  );
  const found: number[] = [];
  for (let row = firstRow; row <= lastRow; row++) {
    for (let column = firstColumn; column <= lastColumn; column++) {
      const index = row * layout.columns + column;
      if (index < count) found.push(index);
    }
  }
  return found;
}
