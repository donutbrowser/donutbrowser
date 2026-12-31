import { TRAVEL } from "@/components/profile-grid/spring";

const FLIGHT_MS = 280;
const APART_MS = 18;
/** More of them are a cloud, not tiles. */
const MOST = 12;

/**
 * The dropped tiles fly into the group tab. Copies fly, over everything, and
 * remove themselves. The real tiles are already where they belong.
 */
export function flyInto(tiles: readonly Element[], tab: Element): void {
  const to = tab.getBoundingClientRect();
  tiles.slice(0, MOST).forEach((tile, order) => {
    const from = tile.getBoundingClientRect();
    if (from.width === 0) return;
    const copy = tile.cloneNode(true) as HTMLElement;
    for (const part of copy.querySelectorAll("canvas, button")) part.remove();
    copy.setAttribute("aria-hidden", "true");
    copy.removeAttribute("data-tip-anchor");
    Object.assign(copy.style, {
      position: "fixed",
      left: `${from.left}px`,
      top: `${from.top}px`,
      width: `${from.width}px`,
      height: `${from.height}px`,
      margin: "0",
      zIndex: "90",
      pointerEvents: "none",
    });
    document.body.append(copy);
    const x = to.left + to.width / 2 - (from.left + from.width / 2);
    const y = to.top + to.height / 2 - (from.top + from.height / 2);
    copy
      .animate(
        [
          { transform: "none", opacity: 1 },
          {
            transform: `translate(${x}px, ${y}px) scale(0.12)`,
            opacity: 0.2,
          },
        ],
        {
          duration: FLIGHT_MS,
          delay: order * APART_MS,
          easing: TRAVEL,
          fill: "both",
        },
      )
      .finished.finally(() => copy.remove());
  });
}
