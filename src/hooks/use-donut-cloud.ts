import { invoke } from "@tauri-apps/api/core";
import { useEffect, useState } from "react";
import type { BrowserProfile, SyncSourceState } from "@/types";
import { isSyncEnabled } from "@/types";

/**
 * Whether this device syncs with Donut cloud, and whether a profile here does.
 * Read again each time `active` turns true. Only Donut cloud has a known time
 * after which it removes its last copies of deleted data.
 */
export function useDonutCloud(active: boolean): {
  cloud: boolean;
  profiles: boolean;
} {
  const [state, setState] = useState({ cloud: false, profiles: false });
  useEffect(() => {
    if (!active) return;
    let live = true;
    Promise.all([
      invoke<SyncSourceState>("get_sync_source"),
      invoke<BrowserProfile[]>("list_browser_profiles"),
    ]).then(
      ([source, profiles]) => {
        if (!live) return;
        const cloud = source.active === "cloud";
        setState({ cloud, profiles: cloud && profiles.some(isSyncEnabled) });
      },
      (error: unknown) => {
        console.warn("Failed to read the sync source:", error);
      },
    );
    return () => {
      live = false;
    };
  }, [active]);
  return state;
}
