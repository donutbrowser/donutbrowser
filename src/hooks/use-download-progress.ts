import { listen } from "@tauri-apps/api/event";
import { useEffect, useState } from "react";

const RUNNING = new Set(["downloading", "extracting", "verifying"]);

/** The browser download that runs now, in percent, or null for none. */
export function useDownloadProgress(enabled: boolean): number | null {
  const [percent, setPercent] = useState<number | null>(null);
  useEffect(() => {
    if (!enabled) return;
    const unlisten = listen<{ stage: string; percentage: number }>(
      "download-progress",
      ({ payload }) => {
        setPercent(
          !RUNNING.has(payload.stage)
            ? null
            : payload.stage === "downloading"
              ? Math.min(100, Math.floor(payload.percentage))
              : 100,
        );
      },
    );
    return () => {
      setPercent(null);
      void unlisten.then((off) => {
        off();
      });
    };
  }, [enabled]);
  return percent;
}
