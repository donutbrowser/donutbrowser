/**
 * Where each tile stands. Pure arithmetic: the virtual rows, the keyboard and
 * the motion ask here, and no tile is measured. Kept free of runtime imports
 * so `grid-layout.test.mjs` loads it directly.
 */

/** Tile widths in pixels, the same as in `settings_manager.rs`. */
export const TILE_MIN = 118;
export const TILE_MAX = 300;
export const TILE_DEFAULT = 150;
/** Never one tile per row: that would be a list. */
const COLUMNS_MIN = 2;

export const GAP_X = 12;
export const GAP_Y = 14;
/** The name and the facts under the picture. */
export const TILE_TEXT_HEIGHT = 50;

export interface GridLayout {
  columns: number;
  /** The width a tile really has: the columns fill the whole width. */
  tile: number;
  /** From the top of one row to the top of the next. */
  row: number;
}

function columnsAt(width: number, size: number): number {
  return Math.max(COLUMNS_MIN, Math.floor((width + GAP_X) / (size + GAP_X)));
}

export function gridLayout(width: number, size: number): GridLayout {
  const columns = columnsAt(width, size);
  const tile = Math.max(0, (width - GAP_X * (columns - 1)) / columns);
  return { columns, tile, row: (tile * 10) / 16 + TILE_TEXT_HEIGHT + GAP_Y };
}

export function clampTile(size: number): number {
  return Math.round(Math.min(TILE_MAX, Math.max(TILE_MIN, size)));
}

/**
 * The size that gives one column less (larger tiles, 1) or one more (smaller,
 * -1), so each step is seen. The size stays when there is no such step.
 */
export function stepTile(width: number, size: number, step: -1 | 1): number {
  const columns = columnsAt(width, size) - step;
  if (columns < COLUMNS_MIN) return TILE_MAX;
  const next = clampTile(Math.floor((width + GAP_X) / columns) - GAP_X);
  return step > 0 ? Math.max(size, next) : Math.min(size, next);
}

export interface Place {
  x: number;
  y: number;
}

export function placeOf(index: number, layout: GridLayout): Place {
  return {
    x: (index % layout.columns) * (layout.tile + GAP_X),
    y: Math.floor(index / layout.columns) * layout.row,
  };
}

/**
 * The place in the order of the tile at a point of the grid, or null in a gap
 * and outside.
 */
export function tileAt(
  point: Place,
  layout: GridLayout,
  count: number,
): number | null {
  if (point.x < 0 || point.y < 0) return null;
  const column = Math.floor(point.x / (layout.tile + GAP_X));
  const row = Math.floor(point.y / layout.row);
  if (
    column >= layout.columns ||
    point.x - column * (layout.tile + GAP_X) > layout.tile ||
    point.y - row * layout.row > layout.row - GAP_Y
  ) {
    return null;
  }
  const index = row * layout.columns + column;
  return index < count ? index : null;
}

/**
 * The scroll position that keeps the tile at the top of the view where it
 * was, after the layout changed.
 */
export function keepInView(
  scrollTop: number,
  from: GridLayout,
  to: GridLayout,
): number {
  if (scrollTop <= 0) return 0;
  const row = Math.floor(scrollTop / from.row);
  const part = scrollTop / from.row - row;
  const nextRow = Math.floor((row * from.columns) / to.columns);
  return Math.round((nextRow + part) * to.row);
}

/** Rows drawn outside the view on each side, for a fast wheel. */
const OVERSCAN = 2;

export interface VisibleRows {
  first: number;
  /** One past the last. */
  end: number;
  /** The same without the rows drawn around the view. */
  seenFirst: number;
  seenEnd: number;
}

export function visibleRows(
  top: number,
  height: number,
  row: number,
  rowCount: number,
): VisibleRows {
  const seenFirst = Math.min(
    Math.max(0, Math.floor(top / row)),
    Math.max(0, rowCount - 1),
  );
  const seenEnd = Math.min(rowCount, Math.ceil((top + height) / row));
  return {
    first: Math.max(0, seenFirst - OVERSCAN),
    end: Math.min(rowCount, seenEnd + OVERSCAN),
    seenFirst,
    seenEnd,
  };
}

/** The tile an arrow, Home, End or a page key leads to, or null for another key. */
export function nextTile(
  key: string,
  index: number,
  count: number,
  columns: number,
  rowsOnPage: number,
): number | null {
  const last = count - 1;
  const down = (by: number) => {
    const next = index + by * columns;
    // The last row can be short: down from above its gap lands on its end.
    if (next <= last) return next;
    const lastRow = Math.floor(last / columns);
    return Math.floor(index / columns) < lastRow ? last : index;
  };
  const up = (by: number) => {
    const next = index - by * columns;
    return next >= 0 ? next : index % columns;
  };
  switch (key) {
    case "ArrowRight":
      return Math.min(last, index + 1);
    case "ArrowLeft":
      return Math.max(0, index - 1);
    case "ArrowDown":
      return down(1);
    case "ArrowUp":
      return index < columns ? index : up(1);
    case "PageDown":
      return down(Math.max(1, rowsOnPage));
    case "PageUp":
      return up(Math.max(1, rowsOnPage));
    case "Home":
      return 0;
    case "End":
      return last;
    default:
      return null;
  }
}
