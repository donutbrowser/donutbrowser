import { LuLock } from "react-icons/lu";
import {
  getProfileSyncStatusDot,
  type ProfileSyncStatus,
} from "@/components/profile-list/sync-status";
import type { ProfileListMeta } from "@/components/profile-list/types";
import { FOCUS_RING } from "@/components/ui/focus-ring";
import {
  Tooltip,
  TooltipContent,
  TooltipTrigger,
} from "@/components/ui/tooltip";
import { cn } from "@/lib/utils";
import type { BrowserProfile } from "@/types";

/** The cloud sync state of a row; a click opens the sync dialog. */
export function SyncCell({
  profile,
  meta,
}: {
  profile: BrowserProfile;
  meta: ProfileListMeta;
}) {
  const syncEntry = meta.syncStatuses[profile.id];
  const liveStatus = syncEntry?.status as ProfileSyncStatus | undefined;

  const dot = getProfileSyncStatusDot(
    profile,
    liveStatus,
    meta.t,
    syncEntry?.error,
  );
  if (!dot) return null;

  return (
    <div className="flex h-9 w-full items-center justify-center">
      <Tooltip>
        <TooltipTrigger asChild>
          <button
            type="button"
            data-slot="profile-sync-status"
            aria-label={meta.t("profileTable.aria.sync", {
              name: profile.name,
              status: dot.tooltip,
            })}
            className={cn(
              "grid size-6 cursor-pointer place-items-center rounded-md transition-colors duration-100 hover:bg-foreground/8",
              FOCUS_RING,
            )}
            onClick={() => meta.onOpenProfileSyncDialog?.(profile)}
          >
            {dot.encrypted ? (
              <LuLock
                aria-hidden="true"
                className={cn(
                  "size-3",
                  dot.color.replace("bg-", "text-"),
                  dot.animate && "animate-pulse",
                )}
              />
            ) : (
              <span
                aria-hidden="true"
                className={cn(
                  "size-2 rounded-full",
                  dot.color,
                  dot.animate && "animate-pulse",
                )}
              />
            )}
          </button>
        </TooltipTrigger>
        <TooltipContent>{dot.tooltip}</TooltipContent>
      </Tooltip>
    </div>
  );
}
