import { writeLiveMessage } from "@/lib/live-picture-message";
import type { WantedPicture } from "@/lib/live-pictures";
import type { Handler } from "./bridge";
import { profiles, routeOf, shopOf, shopPage } from "./business";
import { words } from "./words";

/**
 * The live pictures of the demo, over the same channel and in the same bytes
 * as in the app. A shop walks through its pages, another profile shows what a
 * website sees of it.
 */
const PAGE = { width: 1280, height: 800 };
const EVERY_MS = 1000;
/** The page of a shop changes after this many pictures. */
const STAY = 6;

interface Channel {
  onmessage: (buffer: ArrayBuffer) => void;
}

let channel: Channel | null = null;
let wanted: WantedPicture[] = [];
let isRunning: (profileId: string) => boolean = () => false;
let pageOf: (profileId: string) => { image: string; host: string } | null =
  () => null;
const files = new Map<string, Promise<Uint8Array<ArrayBuffer>>>();
const sent = new Map<string, string>();
let onFirst: () => void = () => {};
/** The open profiles that show at the start have their picture. */
export const firstPictures = new Promise<void>((resolve) => {
  onFirst = resolve;
});

function file(url: string): Promise<Uint8Array<ArrayBuffer>> {
  let bytes = files.get(url);
  if (!bytes) {
    bytes = fetch(url)
      .then((answer) => answer.arrayBuffer())
      .then((buffer) => new Uint8Array(buffer));
    files.set(url, bytes);
  }
  return bytes;
}

/** The colors of the drawn page. It is a website, not a part of the app. */
const INK = { back: "#17171a", text: "#f4f4f5", quiet: "#8b8b93" };

async function drawnPage(profileId: string): Promise<Uint8Array<ArrayBuffer>> {
  const route = routeOf(profiles.find((one) => one.id === profileId)?.proxy_id);
  const canvas = new OffscreenCanvas(PAGE.width / 2, PAGE.height / 2);
  // It becomes a file, so it stays in the memory of the page.
  const pen = canvas.getContext("2d", { willReadFrequently: true });
  if (pen) {
    pen.scale(0.5, 0.5);
    pen.fillStyle = INK.back;
    pen.fillRect(0, 0, PAGE.width, PAGE.height);
    const line = (text: string, y: number, size: number, color: string) => {
      pen.fillStyle = color;
      pen.font = `500 ${size}px Geist, sans-serif`;
      pen.fillText(text, 96, y);
    };
    line(words.sitesSee, 150, 34, INK.quiet);
    line(route?.city ?? "", 270, 104, INK.text);
    line(
      new Date().toLocaleTimeString("en-GB", { timeZone: route?.timezone }),
      420,
      104,
      INK.text,
    );
    line(route?.ip ?? "", 520, 48, INK.quiet);
    line(route?.language ?? "", 590, 48, INK.quiet);
  }
  const blob = await canvas.convertToBlob({ type: "image/jpeg" });
  return new Uint8Array(await blob.arrayBuffer());
}

async function picture(
  profileId: string,
  tick: number,
): Promise<{ key: string; host: string; bytes: Uint8Array<ArrayBuffer> }> {
  const working = pageOf(profileId);
  if (working?.image) {
    return {
      key: working.image,
      host: working.host,
      bytes: await file(working.image),
    };
  }
  const shop = shopOf(profileId);
  if (shop) {
    const pages = ["home", "orders", "order"];
    const order = profiles.findIndex((one) => one.id === profileId);
    const view =
      pages[Math.floor(tick / STAY + order) % pages.length] ?? "home";
    const url = shopPage(shop.key, view);
    return { key: url, host: shop.host, bytes: await file(url) };
  }
  return {
    key: String(tick),
    host: "whoami.example",
    bytes: await drawnPage(profileId),
  };
}

function start(): void {
  let tick = 0;
  const run = async () => {
    tick += 1;
    await Promise.all(
      wanted.map(async ({ profileId }) => {
        if (!isRunning(profileId)) {
          sent.delete(profileId);
          return;
        }
        const { key, host, bytes } = await picture(profileId, tick);
        // As in the app: a page that did not change sends nothing.
        if (sent.get(profileId) === key) return;
        sent.set(profileId, key);
        channel?.onmessage(
          writeLiveMessage({
            kind: "picture",
            profileId,
            ...PAGE,
            ageMs: 0,
            live: true,
            host,
            jpeg: bytes,
          }),
        );
      }),
    );
    if (sent.size > 0) onFirst();
    // The first tiles ask for their pictures a moment after the channel opens.
    window.setTimeout(() => void run(), sent.size > 0 ? EVERY_MS : 60);
  };
  void run();
}

export const liveHandlers: Record<string, Handler> = {
  open_live_pictures: (args) => {
    if (!channel) start();
    channel = args.channel as Channel;
  },
  watch_live_pictures: ({ tiles }) => {
    const next = tiles as WantedPicture[];
    const known = new Set(wanted.map((tile) => tile.profileId));
    // A tile that came back into view has an empty canvas.
    for (const { profileId } of next) {
      if (!known.has(profileId)) sent.delete(profileId);
    }
    wanted = next;
  },
  live_pictures_drawn: () => null,
  get_live_picture_settings: () => ({ shown: true, hiddenProfileIds: [] }),
};

/** Tells the pictures which profiles run, and what an agent has open there. */
export function watchProfiles(
  running: typeof isRunning,
  working: typeof pageOf,
): void {
  isRunning = running;
  pageOf = working;
}
