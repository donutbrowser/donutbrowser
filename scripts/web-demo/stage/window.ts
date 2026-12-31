import { el, icon } from "./dom";

export interface Box {
  x: number;
  y: number;
  width: number;
  height: number;
}

/** The size of a window before it is fitted to the stage. */
export const WINDOW = { width: 474, height: 424 };

const ICONS = {
  down: "M4.5 6.5 8 10l3.5-3.5",
  close: "M4.5 4.5 11.5 11.5M11.5 4.5 4.5 11.5",
  plus: "M8 3.5V12.5M3.5 8H12.5",
  back: "M13 8H3.5M7.5 4 3.5 8l4 4",
  forward: "M3 8H12.5M8.5 4l4 4-4 4",
  reload: "M12.8 8A4.8 4.8 0 1 1 11 4.3M12.8 2.8V5.6H10",
  route:
    "M2.5 5H9M12 5h1.500M2.500 11H4M7 11h6.500M10.500 3.600a1.400 1.400 0 1 1 0 2.800 1.400 1.400 0 0 1 0-2.800M5.500 9.600a1.400 1.400 0 1 1 0 2.800 1.400 1.400 0 0 1 0-2.800",
  star: "M8 2.800 9.600 6.200 13.300 6.700 10.600 9.200 11.300 12.900 8 11.100 4.700 12.900 5.400 9.200 2.700 6.700 6.400 6.200Z",
  menu: "M8 3.600V3.700M8 8V8.100M8 12.400V12.500",
};

/**
 * Where a spring stands at `t` seconds, from 0 to 1. It passes its end once by
 * a little and settles.
 */
function springAt(t: number, response: number, damping: number): number {
  const w = (2 * Math.PI) / response;
  const d = w * Math.sqrt(1 - damping ** 2);
  return (
    1 -
    Math.exp(-damping * w * t) *
      (Math.cos(d * t) + ((damping * w) / d) * Math.sin(d * t))
  );
}

/** A browser window on the stage: it comes out of a tile, and a visitor can move and close it. */
export class BrowserWindow {
  readonly root: HTMLElement;
  private readonly page = el("div", "wf-page");
  private readonly title = el("span", "wf-title");
  private readonly mark = el("i", "wf-mark");
  private readonly url = el("span", "wf-url");
  private readonly shade = el("div", "wf-shade");
  private readonly frame: HTMLElement;
  onFront = () => {};
  onClose = () => {};

  constructor(
    readonly name: string,
    closeLabel: string,
    /** Drawn for a phone: narrow, with letters of the same size. */
    small = false,
  ) {
    const close = el("button", "wf-close");
    close.type = "button";
    close.setAttribute("aria-label", `${closeLabel}: ${name}`);
    close.addEventListener("click", () => this.onClose());
    const strip = el(
      "div",
      "wf-strip",
      el("div", "wf-lights", close, el("i"), el("i")),
      el("span", "wf-search", icon(ICONS.down)),
      el("div", "wf-tab", this.mark, this.title, icon(ICONS.close)),
      icon(ICONS.plus, "wf-icon wf-plus"),
    );
    const bar = el(
      "div",
      "wf-bar",
      icon(ICONS.back),
      icon(ICONS.forward, "wf-icon wf-off"),
      icon(ICONS.reload),
      el(
        "div",
        "wf-address",
        el("span", "wf-profile", icon(ICONS.route), name),
        this.url,
        icon(ICONS.star),
      ),
      icon(ICONS.menu, "wf-icon wf-menu"),
    );
    this.frame = el("section", "wf-frame", strip, bar, this.page);
    this.frame.setAttribute("aria-label", name);
    this.root = el("div", small ? "wf wf-small" : "wf", this.shade, this.frame);
    this.root.addEventListener("pointerdown", () => this.onFront(), true);
    if (!small) this.drag(strip);
  }

  show(page: HTMLElement, tab: { title: string; url: string; mark: string }) {
    this.page.replaceChildren(page);
    this.title.textContent = tab.title;
    this.url.textContent = tab.url;
    this.mark.className = `wf-mark wf-mark-${tab.mark}`;
  }

  /** The tab turns while the next page comes. */
  load(on: boolean): void {
    this.frame.toggleAttribute("data-loading", on);
  }

  place({ x, y }: { x: number; y: number }, scale: number): void {
    this.root.style.translate = `${x}px ${y}px`;
    this.root.style.setProperty("--fit", String(scale));
  }

  /**
   * Grows out of `from` and settles at its place.
   * The keyframes are the spring itself, so the graphics card can play them
   * while the page is busy.
   */
  fly(from: Box, to: Box): Promise<unknown> {
    if (matchMedia("(prefers-reduced-motion: reduce)").matches) {
      return Promise.resolve();
    }
    // It starts well inside its tile, so that the eye sees where it comes from.
    const start = (from.width * 0.56) / to.width;
    const dx = from.x + from.width / 2 - (to.x + to.width / 2);
    const dy = from.y + from.height / 2 - (to.y + to.height / 2);
    const seconds = 1.15;
    const steps = 48;
    const moves: Keyframe[] = [];
    for (let n = 0; n <= steps; n += 1) {
      const t = (n / steps) * seconds;
      const go = n === steps ? 1 : springAt(t, 0.7, 0.8);
      const grow = n === steps ? 1 : springAt(t, 0.64, 0.86);
      const rest = 1 - go;
      moves.push({
        transform: `translate(${dx * rest}px, ${dy * rest}px) scale(${start + (1 - start) * grow})`,
      });
    }
    const timing = { duration: seconds * 1000, fill: "backwards" } as const;
    const flights = [
      this.root.animate(moves, timing),
      this.frame.animate([{ opacity: 0 }, { opacity: 1 }], {
        duration: 90,
        fill: "backwards",
      }),
    ];
    return Promise.all(flights.map((one) => one.finished)).catch(
      () => undefined,
    );
  }

  /** Glides to another place on the stage. */
  glide(to: { x: number; y: number }, moves: boolean): void {
    const from = this.root.style.translate;
    this.root.style.translate = `${to.x}px ${to.y}px`;
    if (!moves) return;
    this.root.animate(
      [{ translate: from }, { translate: this.root.style.translate }],
      { duration: 900, easing: "cubic-bezier(0.3, 0.7, 0.1, 1)" },
    );
  }

  /** The visitor put it somewhere. The play leaves it there. */
  moved = false;

  async leave(): Promise<void> {
    if (!matchMedia("(prefers-reduced-motion: reduce)").matches) {
      await this.root.animate(
        [
          { transform: "scale(1)", opacity: 1 },
          { transform: "scale(0.94)", opacity: 0 },
        ],
        { duration: 150, easing: "ease-in" },
      ).finished;
    }
    this.root.remove();
  }

  private drag(strip: HTMLElement): void {
    strip.addEventListener("pointerdown", (down) => {
      if (down.button !== 0 || (down.target as Element).closest("button"))
        return;
      const [x = 0, y = 0] = this.root.style.translate
        .split(" ")
        .map((part) => Number.parseFloat(part));
      this.moved = true;
      strip.setPointerCapture(down.pointerId);
      const stage = this.root.parentElement;
      const move = (event: PointerEvent) => {
        const width = stage?.clientWidth ?? innerWidth;
        const height = stage?.clientHeight ?? innerHeight;
        const box = this.root.getBoundingClientRect();
        // A part of the title bar always stays where a hand can reach it.
        const nx = Math.min(
          Math.max(x + event.clientX - down.clientX, 90 - box.width),
          width - 90,
        );
        const ny = Math.min(
          Math.max(y + event.clientY - down.clientY, -60),
          height - 40,
        );
        this.root.style.translate = `${nx}px ${ny}px`;
      };
      strip.addEventListener("pointermove", move);
      strip.addEventListener(
        "lostpointercapture",
        () => strip.removeEventListener("pointermove", move),
        { once: true },
      );
    });
  }
}
