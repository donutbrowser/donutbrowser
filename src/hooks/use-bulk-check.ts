import { useCallback, useSyncExternalStore } from "react";
import { toast } from "sonner";
import i18n from "@/i18n";
import { type BulkCheckTally, runBulkChecks } from "@/lib/entity-checks";
import {
  dismissToast,
  showErrorToast,
  showSuccessToast,
  showToast,
} from "@/lib/toast-utils";

export type BulkCheckKind = "proxy" | "vpn";

/** A proxy check runs a local worker; a VPN check runs a tunnel and one. */
const CONCURRENCY: Record<BulkCheckKind, number> = { proxy: 6, vpn: 2 };

const running = new Map<BulkCheckKind, AbortController>();
const listeners = new Set<() => void>();

function changed() {
  for (const listener of listeners) listener();
}

function subscribe(listener: () => void) {
  listeners.add(listener);
  return () => {
    listeners.delete(listener);
  };
}

/** Whether a bulk check of this kind runs now. */
export function useBulkCheckRunning(kind: BulkCheckKind): boolean {
  const read = useCallback(() => running.has(kind), [kind]);
  return useSyncExternalStore(subscribe, read, read);
}

/**
 * Checks `items` a few at a time behind one toast that counts them and can
 * stop them, then reports the tally once. It outlives the page that started
 * it; one runs per kind at a time.
 */
export async function startBulkCheck<T>(
  kind: BulkCheckKind,
  items: readonly T[],
  check: (item: T) => Promise<boolean | null>,
) {
  if (items.length === 0 || running.has(kind)) return;
  const t = i18n.t;
  const controller = new AbortController();
  running.set(kind, controller);
  changed();
  const toastId = `bulk-check-${kind}`;
  const show = ({ done, passed, failed }: BulkCheckTally) =>
    showToast({
      type: "loading",
      id: toastId,
      title: t(
        kind === "proxy"
          ? "entities.bulkCheck.proxies"
          : "entities.bulkCheck.vpns",
        { done, total: items.length },
      ),
      description: t("entities.bulkCheck.tally", { passed, failed }),
      duration: Number.POSITIVE_INFINITY,
      action: {
        label: t("common.buttons.stop"),
        onClick: () => controller.abort(),
      },
    });
  show({ done: 0, passed: 0, failed: 0 });
  let tally: BulkCheckTally;
  try {
    tally = await runBulkChecks(items, check, {
      concurrency: CONCURRENCY[kind],
      signal: controller.signal,
      onProgress: show,
    });
  } finally {
    running.delete(kind);
    changed();
    dismissToast(toastId);
  }
  const { passed, failed } = tally;
  const left = items.length - tally.done;
  if (left > 0) {
    toast.warning(t("entities.bulkCheck.stopped", { passed, failed, left }));
    return;
  }
  const summary = t("proxies.management.checkSummary", { passed, failed });
  if (failed === 0) showSuccessToast(summary);
  else if (passed === 0) showErrorToast(summary);
  else toast.warning(summary);
}
