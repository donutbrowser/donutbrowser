/**
 * The rail logo's elastic tether: pulled, the logo follows the pointer less
 * the further it goes, and tears out of the rail past `TEAR_DISTANCE`. Pure
 * math in viewport pixels, so node tests run it.
 */

/** How far the logo must be pulled before it comes out of the rail. */
export const TEAR_DISTANCE = 44;
const TETHER_GIVE = 28;

/**
 * The logo held on an elastic tether: it follows the pointer less the
 * further it is pulled, and stretches toward it. `torn` once the pull passes
 * `TEAR_DISTANCE`.
 */
export function tether(
  dx: number,
  dy: number,
): { x: number; y: number; stretch: number; angle: number; torn: boolean } {
  const distance = Math.hypot(dx, dy);
  if (distance === 0) {
    return { x: 0, y: 0, stretch: 0, angle: 0, torn: false };
  }
  const give = TETHER_GIVE / (TETHER_GIVE + distance);
  return {
    x: dx * give,
    y: dy * give,
    stretch: Math.min(distance / TEAR_DISTANCE, 1) * 0.3,
    angle: Math.atan2(dy, dx),
    torn: distance >= TEAR_DISTANCE,
  };
}
