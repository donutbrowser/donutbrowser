/**
 * The browser windows over the demo app, and the work in them. The website
 * loads this beside the frame of the app, because a window that opens is
 * larger than the frame: it lies over the edges of the app.
 */
import { Clock } from "./clock";
import { el } from "./dom";
import { type Identity, identityPage } from "./identity";
import { Inbox, type Step } from "./inbox";
import { SHOPS, type Shop } from "./shops";
import css from "./stage.css?inline";
import { WHO } from "./who";
import { type Box, BrowserWindow, WINDOW } from "./window";

/** What the frame with the app offers to the stage. */
export interface DemoApp {
  /** Selects three profiles and gives them the task. Answers where their tiles are, in the frame. */
  giveTask: (clock: Clock) => Promise<Box[]>;
  sitesSee: string;
  closeLabel: string;
  step: (order: number, step: Step | "start", index: number) => void;
  done: (order: number) => void;
  /** The visitor closed a browser that was at work. */
  stopped: (order: number) => void;
}

/** The window in the middle stands lower than the others. */
const LOWEST = 70;
const SEEN_BY = "whoami.example";
/** How far a window goes over the edge of the app at most. */
const OVER = 84;
/** Between two windows, and until a window leaves the page about itself. */
const APART_MS = 210;
const SEEN_MS = 1900;
/** The part of the app that the result needs, from its top. */
const RESULT = 0.56;

/** A browser that the visitor starts. */
export interface Opened {
  name: string;
  /** The place of its profile in the list. */
  order: number;
  closeLabel: string;
  sitesSee: string;
}

export class Stage {
  private readonly layer = el("div", "layer");
  private readonly dim = el("div", "dim");
  private readonly clocks = new Set<Clock>();
  private readonly host = document.createElement("div");
  private readonly watcher: IntersectionObserver;
  private seen = true;
  private front = 1;
  private working = false;
  private playing: Clock | null = null;
  private worked: BrowserWindow[] = [];

  constructor(
    /** The element that the windows lie over. It is as large as the app. */
    private readonly area: HTMLElement,
  ) {
    const root = this.host.attachShadow({ mode: "open" });
    const style = document.createElement("style");
    style.textContent = css;
    root.append(style, this.dim, this.layer);
    area.append(this.host);
    this.watcher = new IntersectionObserver(([entry]) => {
      this.seen = entry?.isIntersecting ?? false;
      // Who comes back later finds the end, not a play that goes on.
      if (!this.seen && this.working)
        for (const clock of this.clocks) clock.end();
      for (const clock of this.clocks) clock.see(this.seen);
      this.host.style.visibility = this.seen ? "" : "hidden";
    });
    this.watcher.observe(area);
  }

  private clock(): Clock {
    const clock = new Clock();
    clock.see(this.seen);
    this.clocks.add(clock);
    return clock;
  }

  /** The three places, and how much a window is smaller than drawn. */
  private places(): { boxes: Box[]; fit: number } {
    const { left, top, width, height } = this.area.getBoundingClientRect();
    // The windows go over the edges of the app, never over those of the page.
    const over = Math.max(0, Math.min(OVER, left - 14));
    const all = width + over * 2;
    const fit = Math.min(1.12, Math.max(0.68, (all / 3 + 3) / WINDOW.width));
    const w = WINDOW.width * fit;
    const h = WINDOW.height * fit;
    const step = (all - w) / 2;
    // At work they are in the first screen, also over the upper edge of the app.
    const room = innerHeight - top - h - LOWEST * fit - 14;
    const first = Math.min(150, height * 0.2, Math.max(-46, room));
    return {
      fit,
      boxes: [0, LOWEST, 26].map((y, n) => ({
        x: -over + step * n,
        y: first + y * fit,
        width: w,
        height: h,
      })),
    };
  }

  private raise(one: BrowserWindow): void {
    this.front += 1;
    one.root.style.zIndex = String(this.front);
  }

  private put(name: string, closeLabel: string, box: Box, fit: number) {
    const one = new BrowserWindow(name, closeLabel);
    one.place(box, fit);
    one.onFront = () => this.raise(one);
    this.raise(one);
    this.layer.append(one.root);
    return one;
  }

  private tellWho(one: BrowserWindow, who: Identity, sitesSee: string): void {
    one.show(identityPage(who, sitesSee), {
      title: SEEN_BY,
      url: SEEN_BY,
      mark: "",
    });
  }

  /** One browser that the visitor starts in the app. It shows what a website sees. */
  open(
    { name, order, closeLabel, sitesSee }: Opened,
    from: Box,
    onClose: () => void,
  ): { close: () => void; toFront: () => void } {
    const { boxes, fit } = this.places();
    const box = { ...(boxes[order % 3] as Box) };
    // A window more at the same place shows the one below it.
    const more = this.layer.childElementCount;
    box.y += (more % 5) * 22;
    const one = this.put(name, closeLabel, box, fit);
    const who = WHO[order % WHO.length];
    if (who) this.tellWho(one, who, sitesSee);
    one.onClose = onClose;
    void one.fly(from, box);
    return {
      close: () => void one.leave(),
      toFront: () => this.raise(one),
    };
  }

  private async visit(app: DemoApp, order: number, shop: Shop, from: Box) {
    const { boxes, fit } = this.places();
    const box = boxes[order];
    const who = WHO[order];
    if (!box || !who) return;
    const clock = this.clock();
    const one = this.put(shop.name, app.closeLabel, box, fit);
    let open = true;
    one.onClose = () => {
      const atWork = open && !clock.ended && this.clocks.has(clock);
      open = false;
      clock.end();
      if (atWork) app.stopped(order);
      void one.leave();
    };
    this.tellWho(one, who, app.sitesSee);
    void one.fly(from, box);
    app.step(order, "start", 0);
    await clock.wait(SEEN_MS - order * 50);
    one.load(true);
    await clock.wait(180);
    const inbox = new Inbox(shop);
    one.show(inbox.page, { title: shop.title, url: shop.host, mark: shop.key });
    one.load(false);
    await inbox.work(clock, (step, index) => {
      // A closed browser has no last step to tell.
      if (open) app.step(order, step, index);
    });
    this.clocks.delete(clock);
    if (!open) return;
    if (clock.ended) inbox.finish();
    app.done(order);
    this.worked.push(one);
  }

  /** The whole story, once. */
  async play(app: DemoApp): Promise<void> {
    const clock = this.clock();
    this.playing = clock;
    const from = await app.giveTask(clock);
    this.playing = null;
    if (from.length === 0) return;
    this.dim.toggleAttribute("data-on", true);
    this.working = true;
    await Promise.all(
      SHOPS.map(async (shop, order) => {
        await clock.wait(order * APART_MS);
        const box = from[order];
        if (box) await this.visit(app, order, shop, box);
      }),
    );
    await clock.wait(500);
    this.clocks.delete(clock);
    this.working = false;
    this.dim.toggleAttribute("data-on", false);
    this.makeRoom();
  }

  /** The windows go down and apart, so that the result in the app can be read. */
  private makeRoom(): void {
    const { boxes } = this.places();
    const { height } = this.area.getBoundingClientRect();
    for (const one of this.worked) {
      const order = SHOPS.findIndex((shop) => shop.name === one.name);
      const box = boxes[order];
      if (!box || one.moved || !one.root.isConnected) continue;
      one.glide(
        {
          x: box.x + (order - 1) * 12,
          y: height * RESULT + (order === 1 ? 34 : order * 6),
        },
        this.seen,
      );
    }
  }

  /** Stops the play where it is, for a picture of it. */
  hold(): void {
    for (const clock of this.clocks) clock.see(false);
  }

  /** The visitor takes the app while the pointer of the play is in it. */
  takeOver(): void {
    this.playing?.end();
  }

  clear(): void {
    for (const clock of this.clocks) clock.end();
    this.watcher.disconnect();
    this.host.remove();
  }
}
