import type { TFunction } from "i18next";
import type { Dispatch, SetStateAction } from "react";
import * as React from "react";
import type { PreflightFix } from "@/components/cookie-bot-shared";
import type {
  AgentActivityStore,
  AgentSource,
} from "@/components/profile-table/agent-activity";
import type { NoteOverrides } from "@/components/profile-table/note-cell";
import { TrafficSnapshotStore } from "@/components/profile-table/traffic-snapshots";
import { useBrowserState } from "@/hooks/use-browser-state";
import type { ProxyHealth } from "@/hooks/use-proxy-health";
import type { AgentHold } from "@/lib/agent-console";
import type { CookieBotSchedule } from "@/lib/cookie-bot";
import type { RemoteHandoffState } from "@/lib/remote-sessions";
import type { TeamRights } from "@/lib/team-rights";
import type {
  BrowserProfile,
  ExtensionGroup,
  GroupWithCount,
  LocationItem,
  ProfileBotState,
  ProfileLockInfo,
  ProfileRequest,
  ProfileStatus,
  StoredProxy,
  SyncSessionInfo,
  VpnConfig,
} from "@/types";

/**
 * What the list of profiles knows and can do, for the rows of the table and the
 * tiles of the grid. One object, so both views always agree.
 */

export interface ProfileListMeta {
  t: TFunction;
  /** Decorative motion may run (pointer user, no reduced motion). */
  motionAllowed: boolean;
  /** Profile id -> raw error of its last failed launch. */
  launchErrors: Record<string, string>;
  /** What the member's team rules allow. */
  rights: TeamRights;
  /** Measured route health of running profiles. */
  proxyHealth: Map<string, ProxyHealth>;
  /** Profiles pinned above the rest on this device. */
  pinned: ReadonlySet<string>;
  openDetails: (
    profile: BrowserProfile,
    method: "pointer" | "keyboard",
  ) => void;
  startRename: (profile: BrowserProfile) => void;
  launchRow: (profile: BrowserProfile) => void;
  /** Stops a launch in progress before its browser opens. */
  cancelRow: (profile: BrowserProfile) => void;
  stopRow: (profile: BrowserProfile) => void;
  selectedProfiles: string[];
  selectedDragProfiles: BrowserProfile[];
  canDragProfiles: (profiles: BrowserProfile[]) => boolean;
  /** Puts profiles next to a row: the order they keep with no column sort. */
  reorderProfiles: (
    profileIds: string[],
    targetId: string,
    after: boolean,
  ) => void;
  isClient: boolean;
  runningProfiles: Set<string>;
  launchingProfiles: Set<string>;
  stoppingProfiles: Set<string>;
  isUpdating: (browser: string) => boolean;
  browserState: ReturnType<typeof useBrowserState>;

  // Tags editor state
  tagsOverrides: Record<string, string[]>;
  allTags: string[];
  openTagsEditorFor: string | null;
  setAllTags: React.Dispatch<React.SetStateAction<string[]>>;
  setOpenTagsEditorFor: React.Dispatch<React.SetStateAction<string | null>>;
  setTagsOverrides: React.Dispatch<
    React.SetStateAction<Record<string, string[]>>
  >;

  // Note editor state
  noteOverrides: NoteOverrides;
  openNoteEditorFor: string | null;
  setOpenNoteEditorFor: React.Dispatch<React.SetStateAction<string | null>>;
  setNoteOverrides: React.Dispatch<React.SetStateAction<NoteOverrides>>;

  // Proxy selector state
  openProxySelectorFor: string | null;
  setOpenProxySelectorFor: React.Dispatch<React.SetStateAction<string | null>>;
  proxyOverrides: Record<string, string | null>;
  storedProxies: StoredProxy[];
  /** The proxies a row's picker lists: the user's own, not cloud ones. */
  pickableProxies: StoredProxy[];
  handleProxySelection: (
    profileId: string,
    proxyId: string | null,
  ) => void | Promise<void>;

  // VPN selector state
  vpnConfigs: VpnConfig[];
  vpnOverrides: Record<string, string | null>;
  handleVpnSelection: (
    profileId: string,
    vpnId: string | null,
  ) => void | Promise<void>;

  // Extension groups (for Ext column lookup)
  extensionGroups: ExtensionGroup[];

  profileStatuses: ProfileStatus[];
  onManageStatuses: () => void;

  // Click handler for inline Ext cell editing
  onAssignExtensionGroup?: (profileIds: string[]) => void;

  // Selection helpers

  // Rename helpers
  renameContainerRef: React.RefObject<HTMLDivElement | null>;
  handleRename: () => void | Promise<void>;
  setProfileToRename: React.Dispatch<
    React.SetStateAction<BrowserProfile | null>
  >;
  setNewProfileName: React.Dispatch<React.SetStateAction<string>>;
  setRenameError: React.Dispatch<React.SetStateAction<string | null>>;
  profileToRename: BrowserProfile | null;
  newProfileName: string;
  isRenamingSaving: boolean;
  renameError: string | null;

  // Overflow actions
  onAssignProfilesToGroup?: (profileIds: string[]) => void;
  onConfigureWayfern?: (profile: BrowserProfile) => void;
  onCloneProfile?: (profile: BrowserProfile) => void;
  onCopyCookiesToProfile?: (profile: BrowserProfile) => void;
  onOpenCookieManagement?: (profile: BrowserProfile) => void;

  // Live traffic of running rows. A store, not state: a poll re-renders
  // only the traffic cells whose numbers changed.
  trafficStore: TrafficSnapshotStore;
  onOpenTrafficDialog?: (profileId: string) => void;

  // Sync
  syncStatuses: Record<string, { status: string; error?: string }>;
  onOpenProfileSyncDialog?: (profile: BrowserProfile) => void;
  onToggleProfileSync?: (profile: BrowserProfile) => void;
  crossOsUnlocked?: boolean;
  syncUnlocked?: boolean;

  // Country proxy creation (inline in proxy dropdown): the countries that
  // have no proxy yet.
  creatableCountries: LocationItem[];
  canCreateLocationProxy: boolean;
  loadCountries: () => Promise<void>;
  handleCreateCountryProxy: (
    profileId: string,
    country: LocationItem,
  ) => Promise<void>;

  // Team locks
  isProfileLockedByAnother: (profileId: string) => boolean;
  getProfileLock: (profileId: string) => ProfileLockInfo | undefined;
  /** This account's live ask for the profile. */
  getOwnRequest: (profileId: string) => ProfileRequest | undefined;

  // Remote execution.
  //
  // `getRemoteHandoff` is the authoritative answer to "can this be opened
  // here", read from the same store the backend gate reads. The team-lock cache
  // above cannot serve it: it refreshes on a 30-second poll and says nothing at
  // all about a session that has finished but whose work has not been pulled
  // back yet.
  getRemoteHandoff: (profileId: string) => RemoteHandoffState | null;

  // Synchronizer
  getProfileSyncInfo: (profileId: string) =>
    | {
        session: SyncSessionInfo;
        isLeader: boolean;
        failedAtUrl: string | null;
      }
    | undefined;
  onLaunchWithSync: (profile: BrowserProfile) => void;

  // Profiles the person holds against connected agents.
  agentHolds: ReadonlyMap<string, AgentHold>;
  onAgentHandBack: (profileId: string) => Promise<boolean>;

  // Agent: set only when the account has the agent.
  agentActivity: AgentActivityStore | null;
  onAgentOpen: (source: AgentSource, profile: BrowserProfile) => void;
  onAgentAsk: (profile: BrowserProfile) => void;

  // Cookie Bot
  cookieBotUnlocked: boolean;
  getProfileBotState: (profileId: string) => ProfileBotState;
  /** A run this desktop has just asked for, before the stream confirms it. */
  botPendingProfiles: Set<string>;
  /** A sync encryption password seals every synced profile for remote hosts. */
  syncPasswordSet: boolean;
  onBotEnrol: (profile: BrowserProfile) => void;
  onBotEdit: (profile: BrowserProfile, schedule: CookieBotSchedule) => void;
  onBotRunNow: (profile: BrowserProfile) => void;
  onBotStopRun: (runId: string) => void;
  onBotViewActivity: (profile: BrowserProfile) => void;
  onBotUnenrol: (profile: BrowserProfile) => void;
  /**
   * Perform the repair a failed preflight names, or null when this surface has
   * no way to reach it. A reason with no affordance is what the menu showed
   * before: "No proxy or VPN · Attach a proxy" as inert label text that reads
   * like a button and answers no click.
   */
  onBotFix: ((profile: BrowserProfile, fix: PreflightFix) => void) | null;
}

/** One question of an agent to the person, and the way to it. */
export interface AgentAsk {
  text: string;
  open: () => void;
}

export interface ProfilesListProps {
  filterControls?: React.ReactNode;
  onClearFilters?: () => void;
  profiles: BrowserProfile[];
  allProfiles?: BrowserProfile[];
  /** All groups, for the profiles that could be sorted into one. */
  groups: GroupWithCount[];
  onLaunchProfile: (profile: BrowserProfile) => void | Promise<unknown>;
  onCancelLaunch: (profile: BrowserProfile) => Promise<void>;
  onKillProfile: (profile: BrowserProfile) => void | Promise<void>;
  onCloneProfile: (profile: BrowserProfile) => void | Promise<void>;
  onDeleteProfile: (profile: BrowserProfile) => void | Promise<void>;
  onRenameProfile: (profileId: string, newName: string) => Promise<void>;
  onConfigureWayfern: (profile: BrowserProfile) => void;
  onCopyCookiesToProfile?: (profile: BrowserProfile) => void;
  onOpenCookieManagement?: (profile: BrowserProfile) => void;
  runningProfiles: Set<string>;
  /**
   * Loaded by the page rather than here, because the search filter resolves
   * `ext:` to a group name and needs the same list. One invoke, one listener.
   */
  extensionGroups: ExtensionGroup[];
  /** Loaded by the page for the same reason: `state:` resolves to names. */
  profileStatuses?: ProfileStatus[];
  isUpdating: (browser: string) => boolean;
  onDeleteSelectedProfiles: (profileIds: string[]) => Promise<void>;
  onAssignProfilesToGroup: (profileIds: string[]) => void;
  /** Opens proxy assignment for a specific set of profiles. */
  onAssignProfilesToProxy?: (profileIds: string[]) => void;
  selectedGroupId: string | null;
  selectedProfiles: string[];
  onSelectedProfilesChange: Dispatch<SetStateAction<string[]>>;
  onBulkDelete?: () => void;
  onBulkGroupAssignment?: () => void;
  onBulkProxyAssignment?: () => void;
  onBulkProxyDistribution?: () => void;
  onBulkCopyCookies?: () => void;
  onBulkRun?: () => void;
  onBulkStop?: () => void;
  /** Start an agent task on the selection. Set only when the agent is on. */
  onRunAgentTask?: () => void;
  bulkActionsUnlocked?: boolean;
  onBulkExtensionGroupAssignment?: () => void;
  onAssignExtensionGroup?: (profileIds: string[]) => void;
  onOpenProfileSyncDialog?: (profile: BrowserProfile) => void;
  onToggleProfileSync?: (profile: BrowserProfile) => void;
  crossOsUnlocked?: boolean;
  syncUnlocked?: boolean;
  getProfileSyncInfo?: (profileId: string) =>
    | {
        session: SyncSessionInfo;
        isLeader: boolean;
        failedAtUrl: string | null;
      }
    | undefined;
  onLaunchWithSync?: (profile: BrowserProfile) => void;
  /**
   * When provided, the info dialog is controlled by the parent. Allows the
   * command palette in page.tsx to open the dialog directly without lifting
   * every other piece of internal table state.
   */
  infoDialogProfile?: BrowserProfile | null;
  infoOpenMethod?: "pointer" | "keyboard";
  onInfoOpenMethodChange?: (method: "pointer" | "keyboard") => void;
  onInfoDialogProfileChange?: (profile: BrowserProfile | null) => void;
  /** Initial data load in flight: renders skeleton rows instead of "empty". */
  isLoading?: boolean;
  /** True when the app has zero profiles overall (not just a filtered view). */
  showOnboardingEmptyState?: boolean;
  /** Profiles exist but none could be read: never invite to a first one. */
  profilesUnavailable?: boolean;
  onRetryLoad?: () => void;
  onShowProfilesFolder?: () => void;
  onCreateProfile?: () => void;
  onImportProfiles?: () => void;
  /** Profile id -> raw error of its last failed launch. */
  launchErrors?: Record<string, string>;
  /** Opens profile creation with the selected group preset. */
  onCreateProfileInGroup?: () => void;
  /** Opens a picker that moves existing profiles into the selected group. */
  onMoveProfilesHere?: () => void;
  onBulkEnableSync?: () => void;
  onDuplicateProfile?: (profile: BrowserProfile) => void;
  onLockProfile?: (profile: BrowserProfile) => void;
  onRunRemote?: (profile: BrowserProfile) => void;
  /** Opens a chat with the agent on the profile; only with the agent. */
  onAskAgent?: (profile: BrowserProfile) => void;
  /**
   * What the agent did in each profile, for the Agent column. Set only when
   * the account has the agent; without it the column does not exist.
   */
  agentActivity?: AgentActivityStore;
  /** Opens the chat or run a row's Agent cell names. */
  onOpenAgentSource?: (source: AgentSource) => void;
  /** What agents wait for, by the profile they work in. */
  agentAsks?: ReadonlyMap<string, AgentAsk>;
  /** Profiles the person holds against connected agents. */
  agentHolds?: readonly AgentHold[];
  onAgentHandBack?: (profileId: string) => Promise<boolean>;
}
