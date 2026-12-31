import type { Clock } from "./clock";
import { el, icon } from "./dom";
import type { Shop } from "./shops";

const ARROW =
  '<svg viewBox="0 0 20 22"><path d="M3 2.2 16.6 11l-6.2 1.2-3.2 5.6z" fill="#fff" stroke="#0b0b0b" stroke-width="1.5" stroke-linejoin="round"/></svg>';
const TICK = "M3.5 8.5 6.5 11.5 12.5 4.5";

/** What the agent did in the inbox. */
export type Step = "open" | "type" | "sent";

/** The box of an element inside `root`, in the pixels of the layout. */
function placeIn(root: HTMLElement, target: HTMLElement) {
  let x = 0;
  let y = 0;
  for (
    let node: HTMLElement | null = target;
    node && node !== root;
    node = node.offsetParent as HTMLElement | null
  ) {
    x += node.offsetLeft;
    y += node.offsetTop;
  }
  return { x, y, width: target.offsetWidth, height: target.offsetHeight };
}

/** The inbox of a shop, with the agent's pointer in it. */
export class Inbox {
  readonly page: HTMLElement;
  private readonly rows: HTMLElement[];
  private readonly thread = el("div", "sh-thread");
  private readonly field = el("p", "sh-field");
  private readonly send: HTMLElement;
  private readonly count = el("span", "sh-count");
  private readonly pointer = el("div", "sh-pointer");
  private at = { x: 300, y: 330 };

  constructor(readonly shop: Shop) {
    this.rows = shop.messages.map((message) =>
      el(
        "div",
        "sh-row",
        el("i", "sh-dot"),
        el("b", "", message.from),
        el("span", "", message.about),
        icon(TICK, "sh-tick"),
      ),
    );
    this.send = el("span", "sh-send", shop.send);
    this.count.textContent = String(shop.messages.length);
    this.pointer.innerHTML = ARROW;
    this.field.dataset.empty = shop.placeholder;
    this.page = el(
      "div",
      `sh sh-${shop.key}`,
      el(
        "header",
        "sh-head",
        el("strong", "", shop.name),
        el("span", "sh-inbox", shop.inbox, this.count),
      ),
      el("div", "sh-list", ...this.rows),
      el(
        "div",
        "sh-main",
        this.thread,
        el("div", "sh-reply", this.field, this.send),
      ),
      this.pointer,
    );
    this.page.lang = shop.lang;
    this.move();
  }

  private move(): void {
    this.pointer.style.transform = `translate(${this.at.x}px, ${this.at.y}px)`;
  }

  /** Goes to a place in `target` along a bent way, slow at its end. */
  private async go(clock: Clock, target: HTMLElement, right = 0.5) {
    const box = placeIn(this.page, target);
    const from = this.at;
    const to = { x: box.x + box.width * right, y: box.y + box.height * 0.55 };
    const dx = to.x - from.x;
    const dy = to.y - from.y;
    const { bends, moves } = this.shop;
    const long = Math.min(1.35, 0.55 + Math.hypot(dx, dy) / 340);
    await clock.tween(moves * long, (part) => {
      const eased =
        part < 0.36 ? 2.9 * part ** 2 : 1 - (1 - part) ** 2.6 * 1.99;
      const p = Math.min(1, Math.max(0, eased));
      const bow = Math.sin(p * Math.PI) * bends;
      this.at = {
        x: from.x + dx * p - dy * bow,
        y: from.y + dy * p + dx * bow,
      };
      this.move();
    });
  }

  private async press(clock: Clock, target: HTMLElement, right?: number) {
    await this.go(clock, target, right);
    target.dataset.down = "";
    this.pointer.dataset.down = "";
    await clock.wait(70);
    delete target.dataset.down;
    delete this.pointer.dataset.down;
  }

  private open(index: number): void {
    const message = this.shop.messages[index];
    if (!message) return;
    for (const [n, row] of this.rows.entries())
      row.toggleAttribute("data-open", n === index);
    this.rows[index]?.setAttribute("data-read", "");
    this.thread.replaceChildren(
      el("h4", "", message.about),
      el("p", "sh-ask", message.asks),
    );
    this.field.textContent = "";
  }

  private done(index: number): void {
    const message = this.shop.messages[index];
    if (!message) return;
    this.field.textContent = "";
    this.thread.append(
      el("p", "sh-answer", message.answer, el("small", "", this.shop.sent)),
    );
    this.rows[index]?.setAttribute("data-done", "");
    const left = this.shop.messages.length - index - 1;
    this.count.textContent = left ? String(left) : "";
  }

  /** Answers every message. `onStep` hears of each one that is opened and sent. */
  async work(
    clock: Clock,
    onStep: (step: Step, index: number) => void,
  ): Promise<void> {
    const { messages, types, after } = this.shop;
    await clock.wait(after);
    if (clock.ended) return;
    for (const [index, message] of messages.entries()) {
      const row = this.rows[index];
      if (!row || clock.ended) return;
      // On a phone there is no list, and the next message comes by itself.
      if (row.offsetWidth > 0) await this.press(clock, row, 0.42);
      this.open(index);
      onStep("open", index);
      await clock.wait(after / 3);
      await this.press(clock, this.field, 0.3);
      const letters = [...message.answer];
      this.field.dataset.typing = "";
      onStep("type", index);
      await clock.tween((letters.length / types) * 1000, (part) => {
        // People do not type like a clock: words come in runs.
        const run = part + Math.sin(part * 34) * 0.012 * (1 - part);
        const shown = letters
          .slice(0, Math.round(run * letters.length))
          .join("");
        if (this.field.textContent !== shown) this.field.textContent = shown;
      });
      this.field.textContent = message.answer;
      delete this.field.dataset.typing;
      await this.press(clock, this.send);
      this.done(index);
      onStep("sent", index);
      await clock.wait(after / 2);
    }
  }

  /** The page with every message answered. */
  finish(): void {
    for (const index of this.shop.messages.keys()) {
      this.open(index);
      this.done(index);
      this.rows[index]?.setAttribute("data-read", "");
    }
  }

  /** The page right after a step, for a picture of it. */
  after(step: Step, index: number): void {
    for (let n = 0; n < index; n += 1) {
      this.open(n);
      this.done(n);
    }
    this.open(index);
    if (step === "sent") this.done(index);
    if (step !== "type") return;
    const letters = [...(this.shop.messages[index]?.answer ?? "")];
    this.field.textContent = letters
      .slice(0, Math.round(letters.length * 0.7))
      .join("");
    this.field.dataset.typing = "";
    const box = placeIn(this.page, this.field);
    this.at = { x: box.x + box.width * 0.55, y: box.y + box.height * 0.7 };
    this.move();
  }
}
