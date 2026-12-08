import { invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import { useEffect, useRef, useState } from "react";

/** One picture of a profile's page, as `live-view-frame` sends it. */
export interface LiveFrame {
  image: string;
  /** The page's viewport in CSS pixels. */
  width: number;
  height: number;
  host: string;
}

/** How large and how often a view wants a profile's pictures. */
export interface LiveViewSize {
  maxWidth: number;
  maxHeight: number;
  fps: number;
}

interface FrameEvent extends LiveFrame {
  profileId: string;
}

/** Wait before a view that did not start, or whose page went, tries again. */
const RETRY_MS = 3000;

/**
 * Live pictures of profiles' windows, one stream per key of `sizes`, while
 * the app is in view. A stream that cannot start yet, or whose page closed,
 * starts again on the profile's page. A profile that leaves `sizes` keeps no
 * picture.
 */
export function useLiveViews(
  sizes: Record<string, LiveViewSize>,
  enabled: boolean,
): Record<string, LiveFrame> {
  const [frames, setFrames] = useState<Record<string, LiveFrame>>({});
  const [visible, setVisible] = useState(
    () => document.visibilityState === "visible",
  );
  const wanted = useRef<Record<string, LiveViewSize>>({});
  const begin = useRef<(profileId: string) => void>(() => {});
  const key = JSON.stringify(sizes);

  useEffect(() => {
    const onVisibility = () =>
      setVisible(document.visibilityState === "visible");
    document.addEventListener("visibilitychange", onVisibility);
    return () => document.removeEventListener("visibilitychange", onVisibility);
  }, []);

  useEffect(() => {
    let active = true;
    const timers = new Set<number>();
    const later = (profileId: string) => {
      const timer = window.setTimeout(() => {
        timers.delete(timer);
        begin.current(profileId);
      }, RETRY_MS);
      timers.add(timer);
    };
    begin.current = (profileId) => {
      const size = wanted.current[profileId];
      if (!active || !size) return;
      void invoke<boolean>("start_live_view", { profileId, size }).then(
        (started) => {
          if (!started) later(profileId);
        },
        (error: unknown) => console.warn("Live view did not start", error),
      );
    };
    const unlisten = Promise.all([
      listen<FrameEvent>("live-view-frame", ({ payload }) => {
        if (!active || !wanted.current[payload.profileId]) return;
        const { profileId, ...frame } = payload;
        setFrames((previous) => ({ ...previous, [profileId]: frame }));
      }),
      listen<{ profileId: string }>("live-view-ended", ({ payload }) =>
        later(payload.profileId),
      ),
    ]);
    return () => {
      active = false;
      for (const timer of timers) window.clearTimeout(timer);
      for (const id of Object.keys(wanted.current)) {
        void invoke("stop_live_view", { profileId: id });
      }
      wanted.current = {};
      void unlisten.then((stops) => {
        for (const stop of stops) stop();
      });
    };
  }, []);

  useEffect(() => {
    const next: Record<string, LiveViewSize> =
      enabled && visible ? JSON.parse(key) : {};
    const previous = wanted.current;
    wanted.current = next;
    for (const id of Object.keys(previous)) {
      if (!next[id]) void invoke("stop_live_view", { profileId: id });
    }
    for (const [id, size] of Object.entries(next)) {
      if (JSON.stringify(previous[id]) !== JSON.stringify(size)) {
        begin.current(id);
      }
    }
    setFrames((current) =>
      Object.fromEntries(Object.entries(current).filter(([id]) => next[id])),
    );
  }, [key, enabled, visible]);

  return frames;
}
