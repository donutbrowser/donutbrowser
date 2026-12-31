import { LuTriangleAlert } from "react-icons/lu";
import {
  getRowRuntime,
  hasLocalWindow,
} from "@/components/profile-list/row-runtime";
import type { ProfileListMeta } from "@/components/profile-list/types";
import { RunningFor } from "@/components/profile-table/cells/launched-cell";
import { LaunchControl } from "@/components/profile-table/launch-control";
import {
  Tooltip,
  TooltipContent,
  TooltipTrigger,
} from "@/components/ui/tooltip";
import type { BrowserProfile } from "@/types";

/** Launch and stop of a row, with what holds the profile in its tooltip. */
export function LaunchCell({
  profile,
  meta,
}: {
  profile: BrowserProfile;
  meta: ProfileListMeta;
}) {
  const runtime = getRowRuntime(profile, meta);
  const lock = meta.getProfileLock(profile.id);
  const tooltipContent = runtime.isRunningRemotely
    ? meta.t("profiles.remote.runningTooltip")
    : runtime.isPendingRemotePull
      ? meta.t("profiles.remote.pendingSyncTooltip")
      : runtime.isLockedByAnother
        ? meta.t(
            lock?.state === "saving"
              ? "sync.team.cannotLaunchSaving"
              : "sync.team.cannotLaunchLocked",
            { email: lock?.lockedByEmail },
          )
        : meta.browserState.getLaunchTooltipContent(profile);

  const syncInfo = meta.getProfileSyncInfo(profile.id);
  const isLeader = syncInfo?.isLeader === true;
  const isFollower = syncInfo?.isLeader === false;
  const isDesynced = isFollower && syncInfo.failedAtUrl != null;
  const stopLabel = isLeader
    ? meta.t("profiles.synchronizer.stopLeader")
    : isFollower
      ? meta.t("profiles.synchronizer.stopFollower", {
          leaderName: syncInfo.session.leader_profile_name ?? "",
        })
      : tooltipContent;
  const stopTooltip =
    hasLocalWindow(profile, meta) && profile.last_launch ? (
      <>
        {stopLabel && <span className="block">{stopLabel}</span>}
        <RunningFor since={profile.last_launch} />
      </>
    ) : (
      stopLabel
    );

  return (
    <div className="flex items-center gap-2">
      {isDesynced && (
        <Tooltip>
          <TooltipTrigger asChild>
            <span>
              <LuTriangleAlert className="size-4 text-warning-text" />
            </span>
          </TooltipTrigger>
          <TooltipContent>
            {meta.t("profiles.synchronizer.desyncedTooltip", {
              url: syncInfo?.failedAtUrl ?? "",
            })}
          </TooltipContent>
        </Tooltip>
      )}
      <LaunchControl
        profileId={profile.id}
        profileName={profile.name}
        isRunning={runtime.isRunning}
        isLaunching={runtime.isLaunching}
        isStopping={runtime.isStopping}
        canLaunch={runtime.canLaunch}
        isFollower={isFollower}
        tooltip={runtime.isRunning ? stopTooltip : tooltipContent}
        onLaunch={() => meta.launchRow(profile)}
        onStop={() => meta.stopRow(profile)}
        onCancel={() => meta.cancelRow(profile)}
      />
    </div>
  );
}
