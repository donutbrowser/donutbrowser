/**
 * What fits into the line of facts under a tile. The width of a tile is known,
 * so nothing is measured in the page. Kept free of runtime imports so
 * `tile-room.test.mjs` loads it directly.
 */

/** A flag or a sign for the route, with the space after it. */
const ROUTE = 22;
/** One icon and its share of the space between two. */
export const ICON = 18;
/** "+12", where icons are folded. */
const MORE = 24;
/** Space between the place and the icons. */
const APART = 6;
/** A place cut shorter than this says nothing. */
const PLACE_MIN = 52;

interface TileRoom {
  /** Whether the name of the place is written. */
  place: boolean;
  /** How many of the icons are drawn. The rest fold into "+N". */
  icons: number;
}

/**
 * The place goes first, then the icons fold. The system always stays: it has
 * its own icon at the end, which `width` still includes.
 */
export function tileRoom({
  width,
  place,
  icons,
}: {
  width: number;
  /** The width of the place in full, 0 without one. */
  place: number;
  icons: number;
}): TileRoom {
  const free = width - ROUTE - ICON;
  const taken = icons * ICON;
  if (taken <= free) {
    const left = free - taken - APART;
    return { place: place > 0 && left >= Math.min(place, PLACE_MIN), icons };
  }
  return {
    place: false,
    icons: Math.max(0, Math.floor((free - MORE) / ICON)),
  };
}
