import { type LiveMessage, readLiveMessage } from "./live-picture-message.ts";

/** `open` is the one window shown large; `agent` has an agent at work in it. */
export type LivePriority = "rest" | "watched" | "agent" | "open";

const RANK: Record<LivePriority, number> = {
  rest: 0,
  agent: 1,
  watched: 2,
  open: 3,
};

/** One place on the page that shows a profile. */
export interface LivePlace {
  priority: LivePriority;
  /** Size in device pixels, and whether it can be seen. */
  width: number;
  height: number;
  onScreen: boolean;
  draw: (picture: HTMLImageElement) => void;
  clear: () => void;
}

/** What the backend is asked for, one entry per profile. */
export interface WantedPicture {
  profileId: string;
  width: number;
  height: number;
  priority: LivePriority;
}

/** What is known of a profile's picture besides its pixels. */
export interface LiveState {
  host: string;
  live: boolean;
  /** Milliseconds since the epoch. Null before the first picture. */
  takenAt: number | null;
  width: number;
  height: number;
}

export interface LiveBackend {
  /** Opens the way back for the pictures. Called once. */
  open: (onMessage: (buffer: ArrayBuffer) => void) => Promise<unknown>;
  watch: (wanted: WantedPicture[], visible: boolean) => Promise<unknown>;
  /** Tells that `count` messages were handled, so more may come. */
  drawn: (count: number) => Promise<unknown>;
  decode: (jpeg: Blob) => Promise<HTMLImageElement>;
}

/** Changes that come together, as in a scroll, are sent together. */
const PUSH_MS = 60;
/** Pictures are asked for in steps of this size, so a slider does not restart them. */
const SIZE_STEP = 80;
const NOTHING: LiveState = {
  host: "",
  live: false,
  takenAt: null,
  width: 0,
  height: 0,
};

interface Entry {
  places: Set<LivePlace>;
  state: LiveState;
  /** The last picture as it came, for a place that opens later. */
  jpeg: Blob | null;
  /** Counts pictures, so a slow decode never draws over a newer one. */
  serial: number;
  decoding: boolean;
}

/**
 * The live pictures on the page, outside React: a picture goes from the
 * backend to the canvases of its profile, and only what a component asked to
 * know (the site, whether it is live) reaches React.
 */
export class LivePictures {
  private entries = new Map<string, Entry>();
  private listeners = new Map<string, Set<() => void>>();
  private opened: Promise<unknown> | null = null;
  private timer: ReturnType<typeof setTimeout> | null = null;
  private sent = "";
  private visible = true;
  private readonly backend: LiveBackend;

  constructor(backend: LiveBackend) {
    this.backend = backend;
  }

  state = (profileId: string): LiveState =>
    this.entries.get(profileId)?.state ?? NOTHING;

  subscribe = (profileId: string, listener: () => void): (() => void) => {
    const set = this.listeners.get(profileId) ?? new Set();
    set.add(listener);
    this.listeners.set(profileId, set);
    return () => {
      set.delete(listener);
      if (set.size === 0) this.listeners.delete(profileId);
    };
  };

  /** Shows the profile in `place` until the returned function is called. */
  add(profileId: string, place: LivePlace): () => void {
    let entry = this.entries.get(profileId);
    if (!entry) {
      entry = {
        places: new Set(),
        state: NOTHING,
        jpeg: null,
        serial: 0,
        decoding: false,
      };
      this.entries.set(profileId, entry);
    }
    const mine = entry;
    mine.places.add(place);
    if (mine.jpeg) void this.show(mine);
    this.schedule();
    return () => {
      mine.places.delete(place);
      if (mine.places.size === 0) {
        this.entries.delete(profileId);
        this.tell(profileId);
      }
      this.schedule();
    };
  }

  /** A place changed its size, priority or whether it can be seen. */
  changed(): void {
    this.schedule();
  }

  setVisible(visible: boolean): void {
    this.visible = visible;
    this.schedule();
  }

  wanted(): WantedPicture[] {
    const wanted: WantedPicture[] = [];
    for (const [profileId, entry] of this.entries) {
      const seen = [...entry.places].filter(
        (place) => place.onScreen && place.width > 0,
      );
      if (seen.length === 0) continue;
      const width = Math.max(...seen.map((place) => place.width));
      const height = Math.max(...seen.map((place) => place.height));
      const step = Math.ceil(width / SIZE_STEP) * SIZE_STEP;
      wanted.push({
        profileId,
        width: step,
        height: Math.ceil((height * step) / width / SIZE_STEP) * SIZE_STEP,
        priority: seen.reduce<LivePriority>(
          (best, { priority }) =>
            RANK[priority] > RANK[best] ? priority : best,
          "rest",
        ),
      });
    }
    // The large window lies over the tiles.
    const open = wanted.filter(({ priority }) => priority === "open");
    return open.length > 0 ? open : wanted;
  }

  private schedule(): void {
    if (this.timer !== null) return;
    this.timer = setTimeout(() => {
      this.timer = null;
      void this.push();
    }, PUSH_MS);
  }

  private async push(): Promise<void> {
    const wanted = this.wanted();
    const key = JSON.stringify([wanted, this.visible]);
    if (key === this.sent || (!this.opened && wanted.length === 0)) return;
    this.sent = key;
    try {
      this.opened ??= this.backend.open((buffer) => this.receive(buffer));
      await this.opened;
      await this.backend.watch(wanted, this.visible);
    } catch (error) {
      this.sent = "";
      this.opened = null;
      console.warn("Live pictures did not start", error);
    }
  }

  private receive(buffer: ArrayBuffer): void {
    void this.backend.drawn(1).catch(() => {});
    const message = readLiveMessage(buffer);
    const entry = message && this.entries.get(message.profileId);
    if (!message || !entry) return;
    if (message.kind === "gone") {
      entry.jpeg = null;
      entry.serial++;
      entry.state = NOTHING;
      for (const place of entry.places) place.clear();
      this.tell(message.profileId);
      return;
    }
    if (message.kind === "picture") {
      // A copy: the message would keep its whole buffer alive.
      entry.jpeg = new Blob([message.jpeg], { type: "image/jpeg" });
      entry.serial++;
      if (!entry.decoding) void this.show(entry);
    }
    this.note(message, entry);
  }

  private note(message: LiveMessage, entry: Entry): void {
    const { state } = entry;
    const picture = message.kind === "picture";
    entry.state = {
      host: message.host,
      live: message.live,
      takenAt: picture ? Date.now() - message.ageMs : state.takenAt,
      width: picture ? message.width : state.width,
      height: picture ? message.height : state.height,
    };
    if (
      state.host !== entry.state.host ||
      state.live !== entry.state.live ||
      state.width !== entry.state.width ||
      state.height !== entry.state.height ||
      (state.takenAt === null) !== (entry.state.takenAt === null)
    ) {
      this.tell(message.profileId);
    }
  }

  private async show(entry: Entry): Promise<void> {
    entry.decoding = true;
    try {
      let shown = -1;
      while (entry.jpeg && shown !== entry.serial && entry.places.size > 0) {
        shown = entry.serial;
        const picture = await this.backend.decode(entry.jpeg);
        if (entry.jpeg) for (const place of entry.places) place.draw(picture);
      }
    } catch (error) {
      console.warn("Live picture not drawn", error);
    } finally {
      entry.decoding = false;
    }
  }

  private tell(profileId: string): void {
    for (const listener of this.listeners.get(profileId) ?? []) listener();
  }
}
