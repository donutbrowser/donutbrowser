/**
 * The play on a phone: the task on top, and the three windows as a fan that
 * pass the front to each other. Its first view is the still picture that the
 * website shows until this runs.
 */
import { Clock } from "./clock";
import { el, icon } from "./dom";
import { identityPage } from "./identity";
import { Inbox } from "./inbox";
import { SHOPS } from "./shops";
import css from "./stage.css?inline";
import { WHO } from "./who";
import { BrowserWindow } from "./window";

export interface PhoneWords {
  task: string;
  sitesSee: string;
  result: string;
}

const TICK = "M3.5 8.5 6.5 11.5 12.5 4.5";
const SEEN_BY = "whoami.example";
const SEEN_MS = 1250;
/** How long a window has the front. */
const FRONT_MS = 3300;

export class PhonePlay {
  private readonly host = document.createElement("div");
  private readonly clock = new Clock();
  private readonly task: HTMLElement;
  private readonly windows: BrowserWindow[];
  private readonly watcher: IntersectionObserver;
  private working = false;

  constructor(
    area: HTMLElement,
    private readonly words: PhoneWords,
  ) {
    const root = this.host.attachShadow({ mode: "open" });
    const style = document.createElement("style");
    style.textContent = css;
    this.task = el(
      "p",
      "ph-task",
      el("span", "", words.task),
      icon(TICK, "ph-tick"),
    );
    this.windows = SHOPS.map((shop, order) => {
      const one = new BrowserWindow(shop.name, "", true);
      const who = WHO[order];
      if (who) {
        one.show(identityPage(who, words.sitesSee), {
          title: SEEN_BY,
          url: SEEN_BY,
          mark: "",
        });
      }
      return one;
    });
    this.stand([0, 1, 2]);
    const phone = el(
      "div",
      "ph",
      this.task,
      el("div", "ph-fan", ...this.windows.map((one) => one.root)),
    );
    phone.setAttribute("aria-hidden", "true");
    phone.inert = true;
    root.append(style, phone);
    area.append(this.host);
    this.watcher = new IntersectionObserver(([entry]) => {
      const seen = entry?.isIntersecting ?? false;
      if (!seen && this.working) this.clock.end();
      this.clock.see(seen);
      this.host.style.visibility = seen ? "" : "hidden";
    });
    this.watcher.observe(area);
  }

  /** `order` names the windows from the front to the back. */
  private stand(order: number[]): void {
    for (const [depth, index] of order.entries()) {
      const root = this.windows[index]?.root;
      if (!root) continue;
      root.dataset.depth = String(depth);
      root.style.zIndex = String(3 - depth);
    }
  }

  private async visit(order: number): Promise<void> {
    const { clock } = this;
    const one = this.windows[order];
    const shop = SHOPS[order];
    if (!one || !shop) return;
    await clock.wait(SEEN_MS);
    one.load(true);
    await clock.wait(180);
    const inbox = new Inbox(shop);
    one.show(inbox.page, { title: shop.title, url: shop.host, mark: shop.key });
    one.load(false);
    await inbox.work(clock, () => {});
    if (clock.ended) inbox.finish();
  }

  async play(): Promise<void> {
    const { clock } = this;
    this.working = true;
    const visits: Promise<void>[] = [];
    const all = this.windows.map((_, n) => n);
    for (const front of all) {
      visits.push(this.visit(front));
      if (front === all.length - 1) break;
      await clock.wait(FRONT_MS);
      this.windows[front]?.root.setAttribute("data-leaves", "");
      await clock.wait(230);
      this.stand([...all.slice(front + 1), ...all.slice(0, front + 1)]);
      this.windows[front]?.root.removeAttribute("data-leaves");
    }
    await Promise.all(visits);
    this.working = false;
    this.task.toggleAttribute("data-done", true);
    this.task.firstChild?.replaceWith(el("span", "", this.words.result));
  }

  /** Stops the play where it is, for a picture of it. */
  hold(): void {
    this.clock.see(false);
  }

  clear(): void {
    this.clock.end();
    this.watcher.disconnect();
    this.host.remove();
  }
}
