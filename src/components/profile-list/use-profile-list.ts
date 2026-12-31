import { listen } from "@tauri-apps/api/event";
import * as React from "react";
import { useTranslation } from "react-i18next";
import { getRowRuntime } from "@/components/profile-list/row-runtime";
import type {
  ProfileListMeta,
  ProfilesListProps,
} from "@/components/profile-list/types";
import { useCellEditing } from "@/components/profile-list/use-cell-editing";
import { useCookieBotRows } from "@/components/profile-list/use-cookie-bot-rows";
import { useInlineRename } from "@/components/profile-list/use-inline-rename";
import { useLaunchControl } from "@/components/profile-list/use-launch-control";
import { useProfileOrder } from "@/components/profile-list/use-profile-order";
import { useRouteEditing } from "@/components/profile-list/use-route-editing";
import type { AgentSource } from "@/components/profile-table/agent-activity";
import { useTrafficPolling } from "@/components/profile-table/traffic-cell";
import { TrafficSnapshotStore } from "@/components/profile-table/traffic-snapshots";
import { useBrowserState } from "@/hooks/use-browser-state";
import { useCloudAuth } from "@/hooks/use-cloud-auth";
import { useMotionAllowed } from "@/hooks/use-motion-allowed";
import { useProfileRequests } from "@/hooks/use-profile-requests";
import { useProxyHealth } from "@/hooks/use-proxy-health";
import { useRemoteHandoff } from "@/hooks/use-remote-handoff";
import { useTeamLocks } from "@/hooks/use-team-locks";
import { useTeamRights } from "@/hooks/use-team-rights";
import { confirmLeave } from "@/hooks/use-unsaved-changes";
import { isCrossOsProfile } from "@/lib/browser-utils";
import { ownRequest } from "@/lib/profile-requests";
import type { TeamRight } from "@/lib/team-rights";
import type { BrowserProfile, ProfileStatus } from "@/types";

const EMPTY_LAUNCH_ERRORS: Record<string, string> = {};

const EMPTY_STATUSES: ProfileStatus[] = [];

/**
 * The state behind the list of profiles, for the table and the grid: what
 * runs, starts or stops, what is selected, edited or asked, and what a row or
 * a tile can do. The views only draw it.
 */
export function useProfileList(props: ProfilesListProps) {
  const {
    profiles,
    allProfiles = profiles,
    runningProfiles,
    extensionGroups,
    profileStatuses = EMPTY_STATUSES,
    launchErrors = EMPTY_LAUNCH_ERRORS,
    isUpdating,
    selectedProfiles,
    onSelectedProfilesChange,
    onRenameProfile,
    onDeleteProfile,
    onDeleteSelectedProfiles,
    onBulkDelete,
    onCloneProfile,
    onAssignProfilesToGroup,
    onConfigureWayfern,
    onCopyCookiesToProfile,
    onOpenCookieManagement,
    onAssignExtensionGroup,
    onOpenProfileSyncDialog,
    onToggleProfileSync,
    crossOsUnlocked = false,
    syncUnlocked = false,
    getProfileSyncInfo,
    onLaunchWithSync,
    infoDialogProfile,
    onInfoOpenMethodChange,
    onInfoDialogProfileChange,
    onAskAgent,
    agentActivity,
    onOpenAgentSource,
    agentHolds,
    onAgentHandBack,
  } = props;
  const { t } = useTranslation();
  const motionAllowed = useMotionAllowed();
  const proxyHealth = useProxyHealth();
  const rights = useTeamRights();
  const order = useProfileOrder(profiles, allProfiles);
  const { pinned, reorderProfiles } = order;
  const { launchingProfiles, stoppingProfiles, launchRow, cancelRow, stopRow } =
    useLaunchControl({
      onLaunchProfile: props.onLaunchProfile,
      onCancelLaunch: props.onCancelLaunch,
      onKillProfile: props.onKillProfile,
      getProfileSyncInfo,
    });
  const route = useRouteEditing(allProfiles);
  const bot = useCookieBotRows({
    profiles,
    selectedProfiles,
    onAssignProfilesToProxy: props.onAssignProfilesToProxy,
    onOpenProfileSyncDialog,
  });
  const cells = useCellEditing();
  const browserState = useBrowserState(
    profiles,
    runningProfiles,
    isUpdating,
    launchingProfiles,
    stoppingProfiles,
  );
  const rename = useInlineRename({
    onRenameProfile,
    isRuntimeLocked: (profileId) =>
      runningProfiles.has(profileId) ||
      launchingProfiles.has(profileId) ||
      stoppingProfiles.has(profileId),
  });
  const { startRename } = rename;
  const { isClient } = browserState;
  const { user } = useCloudAuth();
  const { isProfileLocked, getLockInfo } = useTeamLocks(user?.id);
  const profileRequests = useProfileRequests();
  // Which profiles cannot be opened on this computer, and why. Event-driven and
  // read from the backend's own gate, so the button state and the refusal the
  // backend would give can never disagree.
  const { handoffFor } = useRemoteHandoff();

  const [internalInfoOpenMethod, setInternalInfoOpenMethod] = React.useState<
    "pointer" | "keyboard"
  >("pointer");
  const [profileToDelete, setProfileToDelete] =
    React.useState<BrowserProfile | null>(null);
  const [isDeleting, setIsDeleting] = React.useState(false);
  const [internalInfoDialogProfile, setInternalInfoDialogProfile] =
    React.useState<BrowserProfile | null>(null);
  const isInfoDialogControlled = onInfoDialogProfileChange !== undefined;
  const profileForInfoDialog = isInfoDialogControlled
    ? (infoDialogProfile ?? null)
    : internalInfoDialogProfile;
  const setProfileForInfoDialog = React.useCallback(
    (p: BrowserProfile | null) => {
      if (isInfoDialogControlled) {
        onInfoDialogProfileChange?.(p);
      } else {
        setInternalInfoDialogProfile(p);
      }
    },
    [isInfoDialogControlled, onInfoDialogProfileChange],
  );
  React.useEffect(() => {
    if (
      profileForInfoDialog &&
      !allProfiles.some((profile) => profile.id === profileForInfoDialog.id)
    ) {
      setProfileForInfoDialog(null);
    }
  }, [allProfiles, profileForInfoDialog, setProfileForInfoDialog]);

  const [statusesDialogOpen, setStatusesDialogOpen] = React.useState(false);
  const [bulkEditOpen, setBulkEditOpen] = React.useState(false);
  const [templateProfile, setTemplateProfile] =
    React.useState<BrowserProfile | null>(null);
  const [trafficStore] = React.useState(() => new TrafficSnapshotStore());
  const [trafficDialogProfile, setTrafficDialogProfile] = React.useState<{
    id: string;
    name?: string;
  } | null>(null);
  const [syncStatuses, setSyncStatuses] = React.useState<
    Record<string, { status: string; error?: string }>
  >({});

  // Listen for sync status events
  React.useEffect(() => {
    let unlisten: (() => void) | undefined;
    void (async () => {
      try {
        unlisten = await listen<{
          profile_id: string;
          status: string;
          error?: string;
        }>("profile-sync-status", (event) => {
          const { profile_id, status, error } = event.payload;
          setSyncStatuses((prev) =>
            prev[profile_id]?.status === status &&
            prev[profile_id]?.error === error
              ? prev
              : { ...prev, [profile_id]: { status, error } },
          );
        });
      } catch (error) {
        console.error("Failed to listen for sync status events:", error);
      }
    })();
    return () => {
      if (unlisten) unlisten();
    };
  }, []);

  // Live traffic of running rows, polled into a store the traffic cells
  // read: a tick never re-renders the table.
  const runningProfileIds = React.useMemo(
    () => Array.from(runningProfiles).sort(),
    [runningProfiles],
  );
  useTrafficPolling(trafficStore, runningProfileIds, isClient);

  // A search keeps the selection; only profiles that no longer exist leave.
  React.useLayoutEffect(() => {
    const existing = new Set(allProfiles.map((profile) => profile.id));
    onSelectedProfilesChange((prev) =>
      prev.every((id) => existing.has(id))
        ? prev
        : prev.filter((id) => existing.has(id)),
    );
  }, [allProfiles, onSelectedProfilesChange]);

  // Read through a ref so `openDetails`, and with it the table meta, stays
  // the same while the panel switches profiles.
  const shownInfoProfileRef = React.useRef(profileForInfoDialog);
  shownInfoProfileRef.current = profileForInfoDialog;
  const openDetails = React.useCallback(
    (profile: BrowserProfile, method: "pointer" | "keyboard") => {
      void (async () => {
        const shown = shownInfoProfileRef.current;
        // Switching rows unmounts the panel's draft: ask first.
        if (shown && shown.id !== profile.id && !(await confirmLeave())) {
          return;
        }
        setInternalInfoOpenMethod(method);
        onInfoOpenMethodChange?.(method);
        setProfileForInfoDialog(profile);
      })();
    },
    [onInfoOpenMethodChange, setProfileForInfoDialog],
  );

  const handleDelete = async () => {
    if (!profileToDelete) return;

    setIsDeleting(true);
    // Minimum loading time for visual feedback
    const minLoadingTime = new Promise((r) => setTimeout(r, 300));
    try {
      await Promise.all([onDeleteProfile(profileToDelete), minLoadingTime]);
      setProfileToDelete(null);
    } catch (error) {
      console.error("Failed to delete profile:", error);
    } finally {
      setIsDeleting(false);
    }
  };

  const selectedDragProfiles = React.useMemo(() => {
    const ids = new Set(selectedProfiles);
    return allProfiles.filter((profile) => ids.has(profile.id));
  }, [allProfiles, selectedProfiles]);
  const profilesById = React.useMemo(
    () => new Map(allProfiles.map((profile) => [profile.id, profile])),
    [allProfiles],
  );
  const canDragProfiles = React.useCallback(
    (targets: BrowserProfile[]) => {
      return (
        isClient &&
        targets.length > 0 &&
        targets.every((captured) => {
          const profile = profilesById.get(captured.id);
          return (
            profile !== undefined &&
            profile.process_id == null &&
            !runningProfiles.has(profile.id) &&
            !launchingProfiles.has(profile.id) &&
            !stoppingProfiles.has(profile.id) &&
            !isCrossOsProfile(profile) &&
            !isProfileLocked(profile.id) &&
            !handoffFor(profile.id)
          );
        })
      );
    },
    [
      isClient,
      profilesById,
      runningProfiles,
      launchingProfiles,
      stoppingProfiles,
      isProfileLocked,
      handoffFor,
    ],
  );
  // Callbacks in the meta that read props through a ref: a parent that
  // passes a new function on each render must not re-render every row.
  const latestRef = React.useRef({
    profiles,
    onLaunchWithSync,
    onAskAgent,
    onOpenAgentSource,
  });
  latestRef.current = {
    profiles,
    onLaunchWithSync,
    onAskAgent,
    onOpenAgentSource,
  };
  const agentOpen = React.useCallback((source: AgentSource) => {
    latestRef.current.onOpenAgentSource?.(source);
  }, []);
  const agentAsk = React.useCallback((profile: BrowserProfile) => {
    latestRef.current.onAskAgent?.(profile);
  }, []);
  const agentEnabled = Boolean(agentActivity);
  const holdsById = React.useMemo(
    () => new Map((agentHolds ?? []).map((hold) => [hold.profile_id, hold])),
    [agentHolds],
  );
  const handBack = React.useCallback(
    (profileId: string) =>
      onAgentHandBack ? onAgentHandBack(profileId) : Promise.resolve(false),
    [onAgentHandBack],
  );
  const openTrafficDialog = React.useCallback((profileId: string) => {
    const profile = latestRef.current.profiles.find((p) => p.id === profileId);
    setTrafficDialogProfile({ id: profileId, name: profile?.name });
  }, []);
  const launchWithSync = React.useCallback((profile: BrowserProfile) => {
    latestRef.current.onLaunchWithSync?.(profile);
  }, []);
  const meta = React.useMemo<ProfileListMeta>(
    () => ({
      t,
      motionAllowed,
      launchErrors,
      rights,
      proxyHealth,
      pinned,
      openDetails,
      launchRow: (profile: BrowserProfile) => {
        void launchRow(profile);
      },
      cancelRow: (profile: BrowserProfile) => {
        void cancelRow(profile);
      },
      stopRow: (profile: BrowserProfile) => {
        void stopRow(profile);
      },
      selectedProfiles,
      selectedDragProfiles,
      canDragProfiles,
      reorderProfiles,
      isClient: browserState.isClient,
      runningProfiles,
      launchingProfiles,
      stoppingProfiles,
      isUpdating,
      browserState,

      ...cells,
      ...route,

      // Extension groups
      extensionGroups,
      onAssignExtensionGroup,

      profileStatuses,
      onManageStatuses: () => setStatusesDialogOpen(true),

      ...rename,

      // Overflow actions
      onAssignProfilesToGroup,
      onCloneProfile: onCloneProfile
        ? (profile: BrowserProfile) => {
            void onCloneProfile(profile);
          }
        : undefined,
      onConfigureWayfern,
      onCopyCookiesToProfile,
      onOpenCookieManagement,

      trafficStore,
      onOpenTrafficDialog: openTrafficDialog,

      // Sync
      syncStatuses,
      onOpenProfileSyncDialog,
      onToggleProfileSync,
      crossOsUnlocked,
      syncUnlocked,

      // Team locks
      isProfileLockedByAnother: isProfileLocked,
      getProfileLock: getLockInfo,
      getOwnRequest: (profileId: string) =>
        ownRequest(profileRequests, profileId),

      // Remote execution
      getRemoteHandoff: handoffFor,

      // Synchronizer
      getProfileSyncInfo: getProfileSyncInfo ?? (() => undefined),
      onLaunchWithSync: launchWithSync,

      // Cookie Bot
      cookieBotUnlocked: bot.cookieBotUnlocked,
      getProfileBotState: bot.getProfileBotState,
      botPendingProfiles: bot.botPendingProfiles,
      agentHolds: holdsById,
      onAgentHandBack: handBack,
      agentActivity: agentActivity ?? null,
      onAgentOpen: agentOpen,
      onAgentAsk: agentAsk,

      syncPasswordSet: bot.syncPasswordSet,
      onBotEnrol: bot.handleBotEnrol,
      onBotEdit: bot.handleBotEdit,
      onBotRunNow: (profile: BrowserProfile) => {
        void bot.handleBotRunNow(profile);
      },
      onBotStopRun: (runId: string) => {
        void bot.handleBotStopRun(runId);
      },
      onBotViewActivity: bot.handleBotViewActivity,
      onBotUnenrol: bot.setUnenrolProfile,
      onBotFix: bot.botFixHandler,
    }),
    [
      t,
      motionAllowed,
      launchErrors,
      rights,
      proxyHealth,
      pinned,
      openDetails,
      launchRow,
      cancelRow,
      stopRow,
      selectedProfiles,
      selectedDragProfiles,
      canDragProfiles,
      reorderProfiles,
      runningProfiles,
      launchingProfiles,
      stoppingProfiles,
      isUpdating,
      browserState,
      cells,
      route,
      rename,
      bot,
      extensionGroups,
      onAssignExtensionGroup,
      profileStatuses,
      onAssignProfilesToGroup,
      onCloneProfile,
      onConfigureWayfern,
      onCopyCookiesToProfile,
      onOpenCookieManagement,
      trafficStore,
      openTrafficDialog,
      syncStatuses,
      onOpenProfileSyncDialog,
      onToggleProfileSync,
      crossOsUnlocked,
      syncUnlocked,
      isProfileLocked,
      getLockInfo,
      profileRequests,
      handoffFor,
      getProfileSyncInfo,
      launchWithSync,
      holdsById,
      handBack,
      agentActivity,
      agentOpen,
      agentAsk,
    ],
  );

  /**
   * Moves profiles to the Trash: the selection when there is one, else the
   * given row. Running rows stay; the page refuses them anyway.
   */
  const trashProfiles = React.useCallback(
    (focused: BrowserProfile | undefined, onlyFocused = false) => {
      const ids =
        !onlyFocused && selectedProfiles.length > 0
          ? selectedProfiles
          : focused
            ? [focused.id]
            : [];
      const targets = ids
        .map((id) => profilesById.get(id))
        .filter((profile): profile is BrowserProfile => {
          if (!profile) return false;
          const runtime = getRowRuntime(profile, meta);
          return (
            !runtime.isRuntimeLocked &&
            !runtime.isRunningRemotely &&
            rights.may("delete", profile)
          );
        });
      if (targets.length === 0) return;
      // The Trash takes a profile back with Undo; an ephemeral profile is
      // deleted for good, so it alone still asks first.
      if (targets.length === 1) {
        if (targets[0].ephemeral) setProfileToDelete(targets[0]);
        else void onDeleteProfile(targets[0]);
      } else if (targets.some((profile) => profile.ephemeral) && onBulkDelete) {
        onBulkDelete();
        return;
      } else {
        void onDeleteSelectedProfiles(targets.map((profile) => profile.id));
      }
      if (ids === selectedProfiles) onSelectedProfilesChange([]);
    },
    [
      selectedProfiles,
      profilesById,
      meta,
      onDeleteProfile,
      onDeleteSelectedProfiles,
      onSelectedProfilesChange,
      onBulkDelete,
      rights,
    ],
  );

  // How many selected rows each bulk action applies to.
  const bulkCounts = React.useMemo(() => {
    let run = 0;
    let stop = 0;
    for (const profile of selectedDragProfiles) {
      const runtime = getRowRuntime(profile, meta);
      if (runtime.isLaunching || runtime.isStopping) continue;
      if (runtime.isRunning) stop += 1;
      else if (rights.may("start", profile)) run += 1;
    }
    return { run, stop };
  }, [selectedDragProfiles, meta, rights]);
  const selectionMay = (right: TeamRight) =>
    selectedDragProfiles.every((profile) => rights.may(right, profile));

  return {
    props,
    /** No profile at all: the page shows only the invitation. */
    isEmpty:
      Boolean(props.showOnboardingEmptyState) && !(props.isLoading ?? false),
    profiles,
    allProfiles,
    profilesById,
    runningProfiles,
    profileStatuses,
    launchingProfiles,
    stoppingProfiles,
    isClient,
    order,
    meta,
    bot,
    route,
    rename,
    cells,
    rights,
    motionAllowed,
    agentEnabled,
    syncStatuses,
    crossOsUnlocked,
    openDetails,
    startRename,
    trashProfiles,
    bulkCounts,
    selectionMay,
    handoffFor,
    info: {
      profile: profileForInfoDialog,
      setProfile: setProfileForInfoDialog,
      openMethod: props.infoOpenMethod ?? internalInfoOpenMethod,
    },
    deletion: {
      profile: profileToDelete,
      setProfile: setProfileToDelete,
      isDeleting,
      confirm: handleDelete,
    },
    statusesDialogOpen,
    setStatusesDialogOpen,
    bulkEditOpen,
    setBulkEditOpen,
    templateProfile,
    setTemplateProfile,
    trafficDialogProfile,
    setTrafficDialogProfile,
  };
}

export type ProfileList = ReturnType<typeof useProfileList>;
