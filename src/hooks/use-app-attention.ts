import { invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import { getCurrentWindow } from "@tauri-apps/api/window";
import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import type { AppPage } from "@/components/rail-nav";
import type { SyncHealth } from "@/hooks/use-sync-health";
import type { AgentThreadItem } from "@/lib/agent-console";
import type { AgentWait } from "@/lib/agent-inbox";
import {
  type AttentionSignals,
  type AttentionState,
  allMarks,
  applyDownload,
  applySyncProgress,
  applySyncStatus,
  attentionState,
  type DownloadEvent,
  dropStale,
  iconPayload,
  nextAttention,
  type SyncProgressEvent,
  seeMarks,
  settleSyncProblem,
  type Transfer,
  transferProgress,
  waitKeys,
} from "@/lib/app-attention";

/** How often a running transfer is looked at again, for a sync turning long. */
const TICK_MS = 1000;

function sameSet(a: ReadonlySet<string>, b: ReadonlySet<string>): boolean {
  return a.size === b.size && [...a].every((key) => b.has(key));
}

/** Whether the window has the focus, live. */
function useWindowFocused(): boolean {
  const [focused, setFocused] = useState(
    () => typeof document === "undefined" || document.hasFocus(),
  );
  useEffect(() => {
    let disposed = false;
    const window = getCurrentWindow();
    void window
      .isFocused()
      .then((value) => {
        if (!disposed) setFocused(value);
      })
      .catch(() => undefined);
    const off = window.onFocusChanged(({ payload }) => {
      if (!disposed) setFocused(payload);
    });
    return () => {
      disposed = true;
      void off.then((stop) => stop());
    };
  }, []);
  return focused;
}

/** Browsers that quit soon after their launch on oversized site data. */
function useBrowserQuits(): AttentionSignals["browserQuits"] {
  const [quits, setQuits] = useState<AttentionSignals["browserQuits"]>([]);
  useEffect(() => {
    const off = listen<{ profile_id: string; sites: unknown[] }>(
      "site-storage-oversized",
      (event) => {
        const { profile_id: profileId, sites } = event.payload;
        if (sites.length === 0) return;
        const at = Date.now();
        setQuits((current) => [
          ...current.filter((quit) => quit.profileId !== profileId),
          { profileId, at },
        ]);
      },
    );
    return () => {
      void off.then((stop) => stop());
    };
  }, []);
  return quits;
}

/**
 * What needs the person, for the Donut logo and the app's own icon (Dock,
 * taskbar, launcher): waiting agents as a count, unseen problems as a mark,
 * downloads and long syncs as a progress bar. A new wait while the window is
 * behind asks for attention. Problems clear when the person looks at their
 * page; waits clear when handled.
 */
export function useAppAttention({
  agentRequests,
  agentWaits,
  syncHealth,
  currentPage,
}: {
  agentRequests: readonly AgentThreadItem[];
  agentWaits: readonly AgentWait[];
  syncHealth: SyncHealth | null;
  currentPage: AppPage;
}): AttentionState {
  const focused = useWindowFocused();
  const browserQuits = useBrowserQuits();
  const [syncProblem, setSyncProblem] = useState<string | null>(null);
  useEffect(() => {
    setSyncProblem((previous) => settleSyncProblem(previous, syncHealth));
  }, [syncHealth]);

  const requestIds = useMemo(
    () => agentRequests.map((item) => item.id),
    [agentRequests],
  );
  const signals = useMemo<AttentionSignals>(
    () => ({
      agentRequests: requestIds,
      agentWaits,
      syncProblem,
      browserQuits,
    }),
    [requestIds, agentWaits, syncProblem, browserQuits],
  );

  const [seen, setSeen] = useState<ReadonlySet<string>>(() => new Set());
  useEffect(() => {
    setSeen((previous) => {
      const next = seeMarks(previous, allMarks(signals), currentPage, focused);
      return sameSet(previous, next) ? previous : next;
    });
  }, [signals, currentPage, focused]);
  const state = useMemo(() => attentionState(signals, seen), [signals, seen]);

  const transfers = useRef<readonly Transfer[]>([]);
  const latest = useRef({ state, attention: false });
  const asking = useRef({ attention: false, known: new Set<string>() });
  const sent = useRef("");

  const push = useCallback(() => {
    const payload = iconPayload(
      latest.current.state,
      transferProgress(transfers.current, Date.now()),
      latest.current.attention,
    );
    const key = JSON.stringify(payload);
    if (key === sent.current) return;
    sent.current = key;
    invoke("set_app_icon_state", { state: payload }).catch((error: unknown) => {
      console.warn("Failed to update the app icon:", error);
    });
  }, []);

  useEffect(() => {
    asking.current = nextAttention(asking.current, waitKeys(signals), focused);
    latest.current = { state, attention: asking.current.attention };
    push();
  }, [signals, state, focused, push]);

  useEffect(() => {
    let tick: number | null = null;
    const update = (
      change: (current: readonly Transfer[]) => readonly Transfer[],
    ) => {
      transfers.current = dropStale(change(transfers.current), Date.now());
      push();
      if (transfers.current.length > 0 && tick === null) {
        tick = window.setInterval(() => update((current) => current), TICK_MS);
      } else if (transfers.current.length === 0 && tick !== null) {
        window.clearInterval(tick);
        tick = null;
      }
    };
    const offs = [
      listen<DownloadEvent>("download-progress", (event) => {
        update((current) => applyDownload(current, event.payload, Date.now()));
      }),
      listen<SyncProgressEvent>("profile-sync-progress", (event) => {
        update((current) =>
          applySyncProgress(current, event.payload, Date.now()),
        );
      }),
      listen<{ profile_id: string; status: string }>(
        "profile-sync-status",
        (event) => {
          update((current) => applySyncStatus(current, event.payload));
        },
      ),
    ];
    return () => {
      if (tick !== null) window.clearInterval(tick);
      for (const off of offs) void off.then((stop) => stop());
    };
  }, [push]);

  return state;
}
