import type { TFunction } from "i18next";
import { parseBackendError, translateBackendError } from "@/lib/backend-errors";
import { formatRelativeTime } from "@/lib/flag-utils";
import type { BrowserProfile } from "@/types";

/** What the backend says about the sync of one profile. */
export type ProfileSyncStatus =
  "syncing" | "waiting" | "synced" | "error" | "disabled";

interface SyncStatusDot {
  color: string;
  tooltip: string;
  animate: boolean;
  encrypted: boolean;
}

/** Formatted last-sync times: formatting a date per row per render is slow. */
const syncTimeLabels = new Map<number, string>();

function formatSyncTime(seconds: number): string {
  let label = syncTimeLabels.get(seconds);
  if (label === undefined) {
    if (syncTimeLabels.size > 1000) syncTimeLabels.clear();
    label = new Date(seconds * 1000).toLocaleString();
    syncTimeLabels.set(seconds, label);
  }
  return label;
}

export function getProfileSyncStatusDot(
  profile: BrowserProfile,
  liveStatus: ProfileSyncStatus | undefined,
  t: TFunction,
  errorMessage?: string,
): SyncStatusDot | null {
  const encrypted = profile.sync_mode === "Encrypted";
  const status =
    liveStatus ??
    (profile.sync_mode && profile.sync_mode !== "Disabled"
      ? "synced"
      : "disabled");

  switch (status) {
    case "syncing":
      return {
        color: "bg-warning",
        tooltip: t("profileTable.syncTooltipSyncing"),
        animate: true,
        encrypted,
      };
    case "waiting":
      return {
        color: "bg-warning",
        tooltip: t("profileTable.syncTooltipCloseToSync"),
        animate: false,
        encrypted,
      };
    case "synced":
      return {
        color: "bg-success",
        tooltip: profile.last_sync
          ? t("profileTable.syncTooltipSyncedAt", {
              time: formatSyncTime(profile.last_sync),
            })
          : t("profileTable.syncTooltipSynced"),
        animate: false,
        encrypted,
      };
    case "error":
      // The backend now sends error codes; an older plain English string
      // stays out of the UI and reads as the generic line.
      return {
        color: "bg-destructive",
        tooltip:
          errorMessage && parseBackendError(errorMessage)
            ? t("profileTable.syncTooltipErrorWith", {
                error: translateBackendError(t as never, errorMessage),
              })
            : t("profileTable.syncTooltipError"),
        animate: false,
        encrypted,
      };
    case "disabled":
      if (profile.last_sync) {
        return {
          color: "bg-muted-foreground",
          tooltip: t("profileTable.syncTooltipDisabledWithLast", {
            time: formatRelativeTime(profile.last_sync),
          }),
          animate: false,
          encrypted: false,
        };
      }
      return null;
    default:
      return null;
  }
}
