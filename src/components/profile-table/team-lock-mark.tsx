import { invoke } from "@tauri-apps/api/core";
import { useState } from "react";
import { useTranslation } from "react-i18next";
import { LuCloudUpload, LuLock } from "react-icons/lu";
import { Button } from "@/components/ui/button";
import { FOCUS_RING } from "@/components/ui/focus-ring";
import {
  Popover,
  PopoverContent,
  PopoverTrigger,
} from "@/components/ui/popover";
import {
  Tooltip,
  TooltipContent,
  TooltipTrigger,
} from "@/components/ui/tooltip";
import { useAskForProfile } from "@/hooks/use-profile-requests";
import { translateBackendError } from "@/lib/backend-errors";
import { type LockMark, lockMark } from "@/lib/profile-requests";
import { showErrorToast } from "@/lib/toast-utils";
import { cn } from "@/lib/utils";
import type { ProfileLockInfo, ProfileRequest } from "@/types";

/** The one line that says what holds a profile, for the mark and tooltips. */
export const LOCK_MARK_TEXT: Record<LockMark["kind"], string> = {
  inUse: "sync.team.profileLocked",
  saving: "sync.team.profileSaving",
  asked: "teamRequests.waiting",
  handingOver: "teamRequests.granted",
};

/**
 * On the row of a profile a team member holds: who holds it, whether their
 * session is being saved, and a way to ask for it.
 */
export function TeamLockMark({
  profileName,
  lock,
  request,
}: {
  profileName: string;
  lock: ProfileLockInfo;
  /** This account's own live ask for the profile. */
  request: ProfileRequest | undefined;
}) {
  const { t } = useTranslation();
  const ask = useAskForProfile();
  const [open, setOpen] = useState(false);
  const [busy, setBusy] = useState(false);
  const mark = lockMark(lock, request);
  const text = t(LOCK_MARK_TEXT[mark.kind], { email: lock.lockedByEmail });
  const Icon =
    mark.kind === "saving" || mark.kind === "handingOver"
      ? LuCloudUpload
      : LuLock;

  const act = async (work: () => Promise<boolean>) => {
    setBusy(true);
    const done = await work();
    setBusy(false);
    if (done) setOpen(false);
  };
  const cancel = async (requestId: string) => {
    try {
      await invoke("cancel_profile_request", { requestId });
      return true;
    } catch (err) {
      showErrorToast(translateBackendError(t, err));
      return false;
    }
  };

  return (
    <Popover open={open} onOpenChange={setOpen}>
      <Tooltip open={open ? false : undefined}>
        <TooltipTrigger asChild>
          <PopoverTrigger asChild>
            <button
              type="button"
              data-slot="profile-team-lock"
              data-state-kind={mark.kind}
              aria-label={`${profileName}: ${text}`}
              className={cn(
                "grid size-5 shrink-0 cursor-pointer place-items-center rounded-md text-muted-foreground hover:bg-foreground/8",
                FOCUS_RING,
              )}
            >
              <Icon className="size-3" aria-hidden="true" />
            </button>
          </PopoverTrigger>
        </TooltipTrigger>
        <TooltipContent>{text}</TooltipContent>
      </Tooltip>
      <PopoverContent align="start" className="flex w-64 flex-col gap-2 p-3">
        <p className="text-sm font-medium break-words" aria-live="polite">
          {text}
        </p>
        {mark.kind === "inUse" && mark.canAsk && (
          <Button
            type="button"
            size="sm"
            className="self-end rounded-lg text-xs"
            disabled={busy}
            data-testid="profile-team-ask"
            onClick={() => void act(() => ask(lock.profileId, profileName))}
          >
            {t("teamRequests.ask")}
          </Button>
        )}
        {mark.kind === "asked" && (
          <Button
            type="button"
            variant="soft"
            size="sm"
            className="self-end rounded-lg text-xs"
            disabled={busy}
            data-testid="profile-team-cancel"
            onClick={() => void act(() => cancel(mark.requestId))}
          >
            {t("teamRequests.cancel")}
          </Button>
        )}
      </PopoverContent>
    </Popover>
  );
}
