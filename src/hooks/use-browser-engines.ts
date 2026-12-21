import { invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import type { TFunction } from "i18next";
import { useCallback, useEffect, useState } from "react";
import type { EngineSummary, EngineVersion } from "@/types";

/**
 * How an installed build is named: a Chromium snapshot by its revision, a
 * local Chromium as local, each with the version it reports. A Wayfern build
 * is its version.
 */
export function engineVersionLabel(
  t: TFunction,
  engine: string,
  version: EngineVersion,
): string {
  if (engine !== "chromium") return version.version;
  const name =
    version.source === "local"
      ? t("engines.local")
      : t("engines.revision", {
          revision: version.revision ?? version.version,
        });
  return [name, version.browser_version].filter(Boolean).join(" · ");
}

/**
 * The browser engines and what is installed of each, read again whenever a
 * browser download ends, so an install or a failed one shows at once.
 */
export function useBrowserEngines() {
  const [engines, setEngines] = useState<EngineSummary[]>([]);
  const [loading, setLoading] = useState(true);

  const reload = useCallback(async () => {
    try {
      setEngines(await invoke<EngineSummary[]>("list_browser_engines"));
    } catch (error) {
      console.error("Failed to list browser engines:", error);
    } finally {
      setLoading(false);
    }
  }, []);

  useEffect(() => {
    void reload();
    let alive = true;
    let unlisten: (() => void) | undefined;
    void listen<{ stage: string }>("download-progress", (event) => {
      const stage = event.payload.stage;
      if (stage === "completed" || stage === "error" || stage === "cancelled") {
        void reload();
      }
    }).then((stop) => {
      if (alive) unlisten = stop;
      else stop();
    });
    return () => {
      alive = false;
      unlisten?.();
    };
  }, [reload]);

  return {
    engines,
    chromium: engines.find((engine) => engine.id === "chromium"),
    loading,
    reload,
  };
}
