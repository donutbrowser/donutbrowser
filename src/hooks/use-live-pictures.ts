import { Channel, invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import { useCallback, useEffect, useState, useSyncExternalStore } from "react";
import { LivePictures } from "@/lib/live-pictures";

/** The person's choices about live pictures, kept on this device. */
interface LivePictureSettings {
  shown: boolean;
  hiddenProfileIds: string[];
}

/** An image element: WebKit keeps memory of each `createImageBitmap`. */
async function decode(jpeg: Blob): Promise<HTMLImageElement> {
  const url = URL.createObjectURL(jpeg);
  try {
    const image = new Image();
    image.src = url;
    await image.decode();
    return image;
  } finally {
    URL.revokeObjectURL(url);
  }
}

export const livePictures = new LivePictures({
  open: (onMessage) => {
    const channel = new Channel<ArrayBuffer>();
    channel.onmessage = onMessage;
    return invoke("open_live_pictures", { channel });
  },
  watch: (tiles, visible) => invoke("watch_live_pictures", { tiles, visible }),
  drawn: (count) => invoke("live_pictures_drawn", { count }),
  decode,
});

livePictures.setVisible(document.visibilityState === "visible");
document.addEventListener("visibilitychange", () =>
  livePictures.setVisible(document.visibilityState === "visible"),
);

// No picture before the stored choice is known.
let settings: LivePictureSettings = { shown: false, hiddenProfileIds: [] };
let settingsRead = false;
const settingsListeners = new Set<() => void>();

function keepSettings(next: LivePictureSettings): void {
  settings = next;
  for (const listener of settingsListeners) listener();
}

function subscribeSettings(listener: () => void): () => void {
  settingsListeners.add(listener);
  if (!settingsRead) {
    settingsRead = true;
    void listen<LivePictureSettings>(
      "live-picture-settings-changed",
      ({ payload }) => keepSettings(payload),
    );
    invoke<LivePictureSettings | null>("get_live_picture_settings").then(
      (stored) => {
        if (stored) keepSettings(stored);
      },
      (error: unknown) => console.warn("Live picture settings not read", error),
    );
  }
  return () => settingsListeners.delete(listener);
}

/** The site a profile shows, without "www.". Empty when unknown. */
export function useLiveHost(profileId: string): string {
  return useSyncExternalStore(
    useCallback(
      (listener) => livePictures.subscribe(profileId, listener),
      [profileId],
    ),
    () => livePictures.state(profileId).host,
  );
}

/** False while the last picture stands still, as the window is out of sight. */
export function useIsLive(profileId: string): boolean {
  return useSyncExternalStore(
    useCallback(
      (listener) => livePictures.subscribe(profileId, listener),
      [profileId],
    ),
    () => livePictures.state(profileId).live,
  );
}

/** The page's viewport in CSS pixels, once a picture came. */
export function useLivePageSize(
  profileId: string,
): { width: number; height: number } | null {
  const read = () => {
    const { width, height } = livePictures.state(profileId);
    return width > 0 && height > 0 ? `${width}x${height}` : "";
  };
  const key = useSyncExternalStore(
    useCallback(
      (listener) => livePictures.subscribe(profileId, listener),
      [profileId],
    ),
    read,
  );
  if (!key) return null;
  const [width = 0, height = 0] = key.split("x").map(Number);
  return { width, height };
}

/**
 * Whole minutes since the picture of a window out of sight was taken. Null
 * while the picture is live or younger than a minute.
 */
export function useLiveAge(profileId: string): number | null {
  const live = useIsLive(profileId);
  const [age, setAge] = useState<number | null>(null);
  useEffect(() => {
    if (live) {
      setAge(null);
      return;
    }
    const read = () => {
      const { takenAt } = livePictures.state(profileId);
      const minutes =
        takenAt === null ? 0 : Math.floor((Date.now() - takenAt) / 60_000);
      setAge(minutes >= 1 ? minutes : null);
    };
    read();
    const stop = livePictures.subscribe(profileId, read);
    const timer = window.setInterval(read, 20_000);
    return () => {
      stop();
      window.clearInterval(timer);
    };
  }, [live, profileId]);
  return age;
}

/** Whether the person hid the picture of this profile. */
export function usePictureHidden(profileId: string): boolean {
  return useSyncExternalStore(subscribeSettings, () =>
    settings.hiddenProfileIds.includes(profileId),
  );
}

export function setPictureHidden(
  profileId: string,
  hidden: boolean,
): Promise<void> {
  return invoke("set_profile_picture_hidden", { profileId, hidden });
}

/** The switch "Show live pictures" for all profiles. */
export function useLivePicturesShown(): boolean {
  return useSyncExternalStore(subscribeSettings, () => settings.shown);
}

/** Whether a profile may show its picture now, for a click on its tile. */
export function hasLivePicture(profileId: string): boolean {
  return settings.shown && !settings.hiddenProfileIds.includes(profileId);
}

export function setLivePicturesShown(shown: boolean): Promise<void> {
  return invoke("set_live_pictures_shown", { shown });
}
