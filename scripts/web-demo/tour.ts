/**
 * What the demo shows in the app before a visitor touches it: the pointer draws
 * a box over three shops and gives them one task. The first press of the
 * visitor ends it, and the app is theirs.
 */
import type { Clock } from "./stage/clock";
import type { Box } from "./stage/window";
import { words } from "./words";

const CURSOR =
  '<svg viewBox="0 0 18 18"><path d="M2 1.5 15.2 8.3l-5.6 1.5-2.5 5.4z" fill="#fff" stroke="#070707" stroke-width="1.2" stroke-linejoin="round"/></svg>';
const TILE = "[data-slot=profile-tile]";
/** The profiles of a running task. */
const WORKING = "[data-slot=agent-window]";
/** No real pointer has this number. */
const POINTER_ID = 7001;

interface Point {
  x: number;
  y: number;
}

async function find(clock: Clock, selector: string) {
  for (let tries = 0; tries < 80 && !clock.ended; tries += 1) {
    const found = document.querySelector<HTMLElement>(selector);
    if (found) return found;
    await clock.wait(40);
  }
  return null;
}

const middle = (target: Element): Point => {
  const box = target.getBoundingClientRect();
  return {
    x: box.left + Math.min(box.width / 2, 60),
    y: box.top + box.height / 2,
  };
};

/** A text field of React hears of a value only through its own setter. */
function write(field: HTMLTextAreaElement, text: string): void {
  Object.getOwnPropertyDescriptor(
    HTMLTextAreaElement.prototype,
    "value",
  )?.set?.call(field, text);
  field.dispatchEvent(new InputEvent("input", { bubbles: true }));
}

const boxOf = (target: Element): Box => {
  const { left, top, width, height } = target.getBoundingClientRect();
  return { x: left, y: top, width, height };
};

/** Answers where the tiles of the working profiles are. */
export async function giveTask(clock: Clock): Promise<Box[]> {
  const cursor = document.createElement("div");
  cursor.className = "demo-cursor";
  cursor.innerHTML = CURSOR;
  let at: Point = { x: innerWidth * 0.9, y: innerHeight * 0.62 };
  const draw = () => {
    cursor.style.transform = `translate(${at.x}px, ${at.y}px)`;
  };
  draw();
  document.body.append(cursor);

  const point = (type: string, target: EventTarget = window) => {
    target.dispatchEvent(
      new PointerEvent(type, {
        pointerId: POINTER_ID,
        pointerType: "mouse",
        isPrimary: true,
        button: type === "pointermove" ? -1 : 0,
        buttons: type === "pointerup" ? 0 : 1,
        clientX: at.x,
        clientY: at.y,
        bubbles: true,
        cancelable: true,
      }),
    );
  };
  /** The way from here to `to`: slow at its end, and a little bent. */
  const wayTo = (to: Point) => {
    const from = at;
    return (part: number): Point => {
      const eased = part < 0.4 ? 3.1 * part ** 2.2 : 1 - (1 - part) ** 3 * 1.4;
      const p = Math.min(1, Math.max(0, part === 1 ? 1 : eased));
      const bow = Math.sin(p * Math.PI) * 0.08;
      return {
        x: from.x + (to.x - from.x) * p - (to.y - from.y) * bow,
        y: from.y + (to.y - from.y) * p + (to.x - from.x) * bow * 0.5,
      };
    };
  };
  /**
   * Goes to `to`. The graphics card moves the pointer, so it does not stop
   * while the app builds a page.
   */
  const glide = async (to: Point, ms: number) => {
    if (clock.ended) return;
    const way = wayTo(to);
    const steps = Array.from({ length: 25 }, (_, n) => way(n / 24));
    at = to;
    draw();
    cursor.animate(
      steps.map(({ x, y }) => ({ transform: `translate(${x}px, ${y}px)` })),
      { duration: ms },
    );
    await clock.wait(ms);
  };
  /** Goes to `to` with the button down. The app hears of each step. */
  const pull = (to: Point, ms: number) => {
    const way = wayTo(to);
    return clock.tween(ms, (part) => {
      if (clock.ended) return;
      at = way(part);
      draw();
      point("pointermove");
    });
  };
  const press = async (selector: string, ms: number) => {
    const target = await find(clock, selector);
    if (!target || clock.ended) return;
    await glide(middle(target), ms);
    if (clock.ended) return;
    point("pointerdown", target);
    point("pointerup", target);
    target.click();
  };

  try {
    await find(clock, TILE);
    await clock.wait(180);
    const tiles = [...document.querySelectorAll(TILE)].map(boxOf);
    const [first, , last] = tiles;
    if (!first || !last) return [];
    // The empty strip between the two rows, at the right end.
    await glide(
      { x: last.x + last.width - 14, y: last.y + last.height + 5 },
      190,
    );
    if (clock.ended) return [];
    point("pointerdown", document.elementFromPoint(at.x, at.y) ?? window);
    await pull({ x: first.x + 46, y: first.y + 40 }, 560);
    if (clock.ended) return [];
    point("pointerup");
    await clock.wait(90);
    await press('[data-bulk-action="agent-task"]', 330);
    // It is on its way to the words while the app opens the page for them.
    const onWay = glide({ x: innerWidth * 0.52, y: innerHeight * 0.245 }, 520);
    const field = await find(
      clock,
      '[data-slot="chat-composer"] textarea, textarea[data-slot]',
    );
    if (!(field instanceof HTMLTextAreaElement)) return [];
    const letters = [...words.messages.task];
    // The box opens in the middle of the sentence: nobody waits for a typist.
    await clock.tween(420, (part) => {
      if (clock.ended) return;
      const text = letters
        .slice(0, Math.ceil((0.45 + part * 0.55) * letters.length))
        .join("");
      if (field.value !== text) write(field, text);
    });
    await onWay;
    await press('[data-slot="chat-send"]', 280);
    await find(clock, WORKING);
    await clock.wait(60);
    const working = [...document.querySelectorAll(WORKING)].map(boxOf);
    void cursor
      .animate([{ opacity: 1 }, { opacity: 0 }], {
        duration: 250,
        fill: "forwards",
      })
      .finished.then(() => cursor.remove());
    return working;
  } finally {
    if (clock.ended) {
      point("pointercancel");
      cursor.remove();
    }
  }
}
