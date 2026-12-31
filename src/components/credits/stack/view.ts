/** Puts the cut pictures of rings on their pegs and moves them. Nothing runs while nothing moves or nobody can see it. */
import type { StackColors } from "./colors";
import {
  GAP,
  type Heap,
  nextRingValue,
  Pile,
  pegHeight,
  pegPlaces,
  REST,
  ringsOf,
  Spring,
  WAIT_GAP,
} from "./model";
import {
  BITES,
  type Cut,
  FLOOR,
  FLOOR_DOWN,
  FOOT,
  floorCut,
  HIGH,
  IN_AIR,
  RING,
  ROD,
  ROD_OVER,
  ringCut,
  rodCut,
  topOf,
  UNDER_ALL,
  UNDER_FAR,
  UNIT,
  underOf,
} from "./sheet";
import { type Sheets, tintSheets } from "./tint";

/** Drawn pixels for one of the page, at most. */
const SHARP = 2;
/** A frame that takes longer missed its time. After a few of them, what moves is drawn with fewer pixels. */
const LATE = 24;
const PATIENCE = 4;
/** From this way between two rings on, light comes between them. */
const FAR_GAP = 0.65;
/** Half the width that belongs to one peg. */
const LANE = 1.72;
/** A hand put the rings there: none lies exactly over the other. */
const laid = (ring: number): number => Math.sin(ring * 2.4 + 0.6) * 0.035;

/** Where a peg stands in the picture, in percent of its width. */
export interface Anchor {
  id: string;
  x: number;
}

export interface StackViewOptions {
  colors: StackColors;
  /** No motion: each change shows its end. */
  still: boolean;
  onPoint: (id: string | null) => void;
  onAnchors: (anchors: Anchor[]) => void;
  /** The pictures did not load. */
  onFail: (error: unknown) => void;
}

/** The way between two rings: a heap that is pointed at opens a little, one that waits closes. */
function gapOf(heap: Heap, brought: string | null): number {
  if (heap.waits) return brought === heap.id ? GAP : WAIT_GAP;
  return brought === heap.id ? GAP + 0.09 : GAP;
}

export class StackView {
  private readonly canvas: HTMLCanvasElement;
  private readonly pen: CanvasRenderingContext2D;
  private sheets: Sheets | null = null;
  /** The colors that were asked for last. */
  private colors: StackColors | null = null;
  private readonly onFail: (error: unknown) => void;
  private readonly onPoint: (id: string | null) => void;
  private readonly onAnchors: (anchors: Anchor[]) => void;
  private readonly off = new AbortController();
  /** What one ring stands for now. */
  private value: number | null = null;
  private readonly watchers: { disconnect(): void }[] = [];
  private readonly piles = new Map<string, Pile>();
  /** The highest peg and the row of pegs, which the camera keeps in view. */
  private readonly tall = new Spring(3, 0.8);
  private readonly wide = new Spring(3, 0.8);
  private heaps: readonly Heap[] = [];
  private still: boolean;
  private brought: string | null = null;
  private frame = 0;
  private last = 0;
  private seen = false;
  private late = 0;

  constructor(
    canvas: HTMLCanvasElement,
    { colors, still, onPoint, onAnchors, onFail }: StackViewOptions,
  ) {
    const pen = canvas.getContext("2d");
    if (!pen) throw new Error("The web view has no canvas for the rings");
    this.canvas = canvas;
    this.pen = pen;
    this.onFail = onFail;
    this.still = still;
    this.onPoint = onPoint;
    this.onAnchors = onAnchors;
    const size = new ResizeObserver(() => {
      this.anchor();
      if (!this.frame) this.draw();
    });
    size.observe(canvas);
    const view = new IntersectionObserver(([entry]) => {
      this.seen = entry?.isIntersecting ?? false;
      if (this.seen) this.wake();
    });
    view.observe(canvas);
    this.watchers.push(size, view);
    const { signal } = this.off;
    canvas.addEventListener("pointermove", (event) => this.point(event), {
      signal,
      passive: true,
    });
    canvas.addEventListener("pointerdown", (event) => this.point(event), {
      signal,
      passive: true,
    });
    canvas.addEventListener("pointerleave", () => this.leave(), { signal });
    document.addEventListener("visibilitychange", () => this.wake(), {
      signal,
    });
    this.setColors(colors);
  }

  /** Shows the heaps. The first ones fall onto their pegs unless `now` is set. */
  set(heaps: readonly Heap[], { now = false }: { now?: boolean } = {}): void {
    this.heaps = heaps.slice();
    const stand = now || this.still;
    const value = nextRingValue(this.value, this.heaps);
    this.value = value;
    let tall = 2.4;
    for (const heap of this.heaps) {
      const rings = ringsOf(heap.left, value);
      const height = pegHeight(Math.max(rings, ringsOf(heap.full, value)));
      tall = Math.max(tall, pegHeight(rings, gapOf(heap, null)), height);
      let pile = this.piles.get(heap.id);
      if (!pile) {
        pile = new Pile(0, height);
        this.piles.set(heap.id, pile);
        pile.gap.jump(gapOf(heap, this.brought));
      }
      pile.set(rings, stand);
      pile.height.goal = height;
      if (stand) pile.height.jump(height);
    }
    const ids = new Set(this.heaps.map(({ id }) => id));
    for (const id of this.piles.keys()) if (!ids.has(id)) this.piles.delete(id);
    const wide = pegPlaces(this.heaps.length).at(-1) ?? 0;
    const first = this.last === 0;
    this.tall.goal = tall;
    this.wide.goal = wide + 1.9;
    if (stand || first) {
      this.tall.jump(tall);
      this.wide.jump(wide + 1.9);
    }
    this.anchor();
    this.wake();
  }

  setColors(colors: StackColors): void {
    if (JSON.stringify(colors) === JSON.stringify(this.colors)) return;
    this.colors = colors;
    tintSheets(colors).then((sheets) => {
      // Meanwhile the theme may have changed again, or the page is gone.
      if (this.colors !== colors || this.off.signal.aborted) return;
      this.sheets = sheets;
      if (this.seen) this.wake();
      if (!this.frame) this.draw();
    }, this.onFail);
  }

  setStill(still: boolean): void {
    this.still = still;
    if (still) this.settle();
    this.wake();
  }

  /** Brings one heap forward: its rings part, and the others lose light. */
  bring(id: string | null): void {
    if (this.brought === id) return;
    this.brought = id;
    for (const [key, pile] of this.piles) {
      const heap = this.heaps.find((one) => one.id === key);
      pile.gap.goal = heap ? gapOf(heap, id) : GAP;
      pile.light.goal = id === null || key === id ? 1 : 0.5;
      if (this.still) {
        pile.gap.jump(pile.gap.goal);
        pile.light.jump(pile.light.goal);
      }
    }
    this.wake();
  }

  destroy(): void {
    cancelAnimationFrame(this.frame);
    this.off.abort();
    for (const watcher of this.watchers) watcher.disconnect();
  }

  private springs(): Spring[] {
    return [this.tall, this.wide];
  }

  private settle(): void {
    for (const spring of this.springs()) spring.jump(spring.goal);
    const value = this.value ?? 1;
    for (const heap of this.heaps) {
      const pile = this.piles.get(heap.id);
      if (!pile) continue;
      pile.set(ringsOf(heap.left, value), true);
      for (const spring of [pile.gap, pile.light, pile.height])
        spring.jump(spring.goal);
    }
  }

  private point(event: PointerEvent): void {
    const box = this.canvas.getBoundingClientRect();
    const x = ((event.clientX - box.left) / box.width) * 2 - 1;
    const across = x * this.view().across;
    const places = pegPlaces(this.heaps.length);
    const near = this.heaps.find(
      (_, i) => Math.abs((places[i] ?? 99) - across) < 1.6,
    );
    this.onPoint(near?.id ?? null);
  }

  private leave(): void {
    this.onPoint(null);
  }

  private wake(): void {
    if (this.frame || !this.seen || !this.sheets || document.hidden) return;
    if (this.still) {
      this.draw();
      return;
    }
    this.last = performance.now() - 1000 / 60;
    this.frame = requestAnimationFrame(this.tick);
  }

  private readonly tick = (at: number) => {
    const took = at - this.last;
    this.last = at;
    if (took > LATE) this.late += 1;
    const parts = 4;
    const dt = Math.min(0.05, took / 1000) / parts;
    for (let i = 0; i < parts; i += 1) {
      for (const spring of this.springs()) spring.step(dt);
      for (const pile of this.piles.values()) pile.step(dt);
    }
    if (this.still) this.settle();
    const moves =
      this.springs().some((one) => !one.rests) ||
      [...this.piles.values()].some((pile) => !pile.rests);
    const going = moves && this.seen && !document.hidden;
    this.draw(going);
    this.frame = going ? requestAnimationFrame(this.tick) : 0;
  };

  /** The picture is as large as the pegs allow: half its width in units, and pixels of the page for one unit. */
  private view(
    tall = this.tall.now,
    wideOf = this.wide.now,
  ): { across: number; unit: number } {
    const { clientWidth, clientHeight } = this.canvas;
    const unit = Math.min(
      clientHeight / (tall + 1.5),
      clientWidth / (2 * wideOf + 1),
    );
    return { across: clientWidth / 2 / unit, unit };
  }

  /** Tells where the pegs will stand when the picture has its size. */
  private anchor(): void {
    if (this.canvas.clientWidth === 0) return;
    const { across } = this.view(this.tall.goal, this.wide.goal);
    const places = pegPlaces(this.heaps.length);
    this.onAnchors(
      this.heaps.map(({ id }, i) => ({
        id,
        x: 50 + (50 * (places[i] ?? 0)) / across,
      })),
    );
  }

  private draw(moves = false): void {
    const { canvas, pen, sheets } = this;
    const { clientWidth, clientHeight } = canvas;
    if (!sheets || clientWidth === 0 || clientHeight === 0) return;
    const coarse = moves && this.late > PATIENCE;
    const ratio = Math.min(coarse ? 1 : SHARP, devicePixelRatio || 1);
    const w = Math.round(clientWidth * ratio);
    const h = Math.round(clientHeight * ratio);
    if (canvas.width !== w || canvas.height !== h) {
      canvas.width = w;
      canvas.height = h;
    }
    const unit = this.view().unit * ratio;
    const floor = h - 0.95 * unit;
    pen.setTransform(1, 0, 0, 1, 0, 0);
    pen.clearRect(0, 0, w, h);
    const places = pegPlaces(this.heaps.length);
    this.heaps.forEach((heap, i) => {
      const pile = this.piles.get(heap.id);
      if (!pile) return;
      const sheet = heap.deep ? sheets.deep : sheets.bright;
      const middle = w / 2 + (places[i] ?? 0) * unit;
      this.peg(sheet, pile, middle, floor, unit);
      if (pile.light.now < 0.995) {
        // The others step back: they lose a part of what they cover.
        pen.globalCompositeOperation = "destination-out";
        pen.globalAlpha = Math.min(1, 1 - pile.light.now);
        pen.fillRect(middle - LANE * unit, 0, 2 * LANE * unit, h);
        pen.globalCompositeOperation = "source-over";
        pen.globalAlpha = 1;
      }
    });
  }

  /** One peg with its rings, from the floor up. */
  private peg(
    sheet: HTMLCanvasElement,
    pile: Pile,
    middle: number,
    floor: number,
    unit: number,
  ): void {
    const { pen } = this;
    /** `y` is over the floor, in units. */
    const put = (
      [sx, sy, sw, sh]: Cut,
      x: number,
      y: number,
      tilt = 0,
    ): void => {
      const [wide, high] = [RING[0] * unit, RING[1] * unit];
      pen.setTransform(1, 0, 0, 1, middle + x * unit, floor - y * HIGH * unit);
      if (tilt) pen.rotate(Math.atan(tilt));
      pen.drawImage(sheet, sx, sy, sw, sh, -wide / 2, -high / 2, wide, high);
    };
    const lying = Math.max(0, pile.rings.now);
    const count = Math.ceil(lying - 0.001);
    const share = count === 0 ? 1 : lying - (count - 1);
    const bite = Math.min(BITES, Math.max(1, Math.round(share * BITES)));
    const gap = pile.gap.now;
    const yOf = (ring: number) => REST + ring * gap;
    const cellOf = (ring: number) => {
      if (ring === count - 1) return topOf(bite);
      if (gap > FAR_GAP) return UNDER_FAR;
      return ring === count - 2 ? underOf(bite) : UNDER_ALL;
    };

    pen.setTransform(1, 0, 0, 1, middle, floor);
    const [fx, fy, fw, fh] = floorCut(count);
    pen.drawImage(
      sheet,
      fx,
      fy,
      fw,
      fh,
      (-FLOOR[0] / 2) * unit,
      -FLOOR_DOWN * unit,
      FLOOR[0] * unit,
      FLOOR[1] * unit,
    );
    put(ringCut(FOOT), 0, 0);
    for (let ring = 0; ring < count; ring += 1)
      put(ringCut(cellOf(ring)), laid(ring), yOf(ring));
    const air = pile.air();
    for (const { y, tilt } of air) put(ringCut(IN_AIR), 0, y, tilt);

    // The peg stands in the holes: before the far half of the rings, behind the near one.
    // It ends lower than the near edge of the last hole, which covers its end.
    const bottom =
      count > 1 ? yOf(count - 2) - 0.12 : count > 0 ? REST - 0.12 : 0.05;
    const high = (pile.height.now - bottom + ROD_OVER) * HIGH;
    const [rx, ry, rw, rh] = rodCut;
    const cut = Math.min(rh, high * UNIT);
    pen.setTransform(1, 0, 0, 1, middle, floor - bottom * HIGH * unit);
    pen.drawImage(
      sheet,
      rx,
      ry,
      rw,
      cut,
      (-ROD[0] / 2) * unit,
      -high * unit,
      ROD[0] * unit,
      (cut / UNIT) * unit,
    );
    for (let ring = Math.max(0, count - 2); ring < count; ring += 1)
      put(ringCut(cellOf(ring), true), laid(ring), yOf(ring));
    for (const { y, tilt } of air) put(ringCut(IN_AIR, true), 0, y, tilt);
  }
}
