import { motion } from "motion/react";
import { LuCircleAlert, LuPin } from "react-icons/lu";
import { ProfileGroupDragHandle } from "@/components/profile-group-drag";
import { ProfileHandoffStatus } from "@/components/profile-handoff-status";
import {
  getRowRuntime,
  readableError,
} from "@/components/profile-list/row-runtime";
import type { ProfileListMeta } from "@/components/profile-list/types";
import { AgentHoldMark } from "@/components/profile-table/agent-hold-mark";
import { OverflowTooltipText } from "@/components/profile-table/cells/cell-tooltips";
import { LiveDot } from "@/components/profile-table/launch-control";
import { TeamLockMark } from "@/components/profile-table/team-lock-mark";
import { FOCUS_RING } from "@/components/ui/focus-ring";
import { Input } from "@/components/ui/input";
import {
  Tooltip,
  TooltipContent,
  TooltipTrigger,
} from "@/components/ui/tooltip";
import { getBrowserDisplayName, isCrossOsProfile } from "@/lib/browser-utils";
import { MOTION_SPRING } from "@/lib/motion";
import { cn } from "@/lib/utils";
import type { BrowserProfile } from "@/types";

/** The name of a profile while it is edited in place, on its row or tile. */
export function RenameInput({
  profile,
  meta,
  className,
}: {
  profile: BrowserProfile;
  meta: ProfileListMeta;
  className?: string;
}) {
  return (
    <div
      ref={meta.renameContainerRef}
      className="relative w-full overflow-visible"
    >
      <Input
        autoFocus
        onFocus={(e) => e.target.select()}
        aria-label={meta.t("profileTable.aria.rename", {
          name: profile.name,
        })}
        value={meta.newProfileName}
        onChange={(e) => {
          meta.setNewProfileName(e.target.value);
          if (meta.renameError) meta.setRenameError(null);
        }}
        onKeyDown={(e) => {
          if (e.key === "Enter") {
            void meta.handleRename();
          } else if (e.key === "Escape") {
            meta.setProfileToRename(null);
            meta.setNewProfileName("");
            meta.setRenameError(null);
          }
        }}
        onBlur={() => {
          if (
            meta.newProfileName.trim().length > 0 &&
            meta.newProfileName.trim() !== profile.name
          ) {
            void meta.handleRename();
          } else {
            meta.setProfileToRename(null);
            meta.setNewProfileName("");
            meta.setRenameError(null);
          }
        }}
        className={cn(
          "h-6 w-full max-w-full min-w-0 border-0 px-2 py-1 text-sm leading-none font-medium shadow-none focus-visible:ring-0",
          className,
        )}
      />
    </div>
  );
}

/** The name of a row, with its marks, its grip and its editor. */
export function NameCell({
  profile,
  meta,
}: {
  profile: BrowserProfile;
  meta: ProfileListMeta;
}) {
  const name = getBrowserDisplayName(profile.name);
  const runtime = getRowRuntime(profile, meta);
  const isCrossOsBlocked = isCrossOsProfile(profile);
  const isEditing =
    meta.profileToRename?.id === profile.id &&
    meta.rights.may("edit", profile) &&
    !runtime.isRuntimeLocked &&
    !isCrossOsBlocked;

  if (isEditing) {
    return <RenameInput profile={profile} meta={meta} />;
  }

  const lock = meta.getProfileLock(profile.id);
  const agentHold = meta.agentHolds.get(profile.id);
  const isLocked = meta.isProfileLockedByAnother(profile.id);
  const dragProfiles = meta.selectedProfiles.includes(profile.id)
    ? meta.selectedDragProfiles
    : [profile];
  const launchError = meta.launchErrors[profile.id];
  const launchErrorText = launchError
    ? readableError(meta.t, launchError, meta.t("appFeedback.launch.failed"))
    : null;

  return (
    <div className="-ml-1 flex max-w-full min-w-0 items-center gap-0.5">
      <ProfileGroupDragHandle
        profile={profile}
        profiles={dragProfiles}
        disabled={!meta.isClient}
        canMove={meta.canDragProfiles}
        onReorder={meta.reorderProfiles}
        onChooseGroup={() =>
          meta.onAssignProfilesToGroup?.(
            dragProfiles.map((target) => target.id),
          )
        }
      />
      <button
        type="button"
        data-row-name
        className={cn(
          "mr-auto flex h-6 max-w-full min-w-0 cursor-pointer items-center gap-1.5 overflow-hidden rounded-md border-none bg-transparent px-2 py-1 text-left transition-colors duration-100 hover:bg-foreground/8",
          FOCUS_RING,
        )}
        onClick={(event) =>
          meta.openDetails(profile, event.detail === 0 ? "keyboard" : "pointer")
        }
      >
        <OverflowTooltipText
          text={name}
          className="text-left leading-none font-medium"
        />
        {meta.pinned.has(profile.id) && (
          <LuPin
            data-slot="profile-pinned"
            aria-label={meta.t("profileTable.pinned")}
            className="size-3 shrink-0 text-muted-foreground"
          />
        )}
        {runtime.isRunning && <LiveDot />}
      </button>
      {launchErrorText && (
        <Tooltip>
          <TooltipTrigger asChild>
            <button
              type="button"
              data-slot="profile-launch-error"
              aria-label={meta.t("profileTable.aria.launchError", {
                error: launchErrorText,
              })}
              className={cn(
                "grid size-5 shrink-0 cursor-pointer place-items-center rounded-md text-destructive-text hover:bg-destructive/10",
                FOCUS_RING,
              )}
              onClick={(event) =>
                meta.openDetails(
                  profile,
                  event.detail === 0 ? "keyboard" : "pointer",
                )
              }
            >
              <motion.span
                className="grid place-items-center"
                initial={meta.motionAllowed ? { scale: 0.6 } : false}
                animate={{ scale: 1 }}
                transition={MOTION_SPRING.snappy}
              >
                <LuCircleAlert className="size-3.5" />
              </motion.span>
            </button>
          </TooltipTrigger>
          <TooltipContent className="max-w-80">
            {launchErrorText}
          </TooltipContent>
        </Tooltip>
      )}
      <ProfileHandoffStatus
        profileId={profile.id}
        state={meta.getRemoteHandoff(profile.id)}
        syncStatus={meta.syncStatuses[profile.id]}
        compact
        onOpenSync={
          meta.onOpenProfileSyncDialog
            ? () => meta.onOpenProfileSyncDialog?.(profile)
            : undefined
        }
      />
      {isLocked && lock && (
        <TeamLockMark
          profileName={name}
          lock={lock}
          request={meta.getOwnRequest(profile.id)}
        />
      )}
      {agentHold && (
        <AgentHoldMark
          profileName={name}
          helping={agentHold.request_id !== null}
          onHandBack={() => meta.onAgentHandBack(profile.id)}
        />
      )}
    </div>
  );
}
