import type { AppPage } from "@/components/rail-nav";
import type { CoachAnchorId } from "@/lib/coach-mark";
import type { BrowserProfile, Entitlements } from "@/types";

/**
 * The plan capabilities a tip can be gated on. A tip that names one of these
 * is offered only when the signed-in plan grants it, so nobody is walked
 * through a feature they cannot open.
 */
export type TipRequirement = Extract<
  keyof Entitlements,
  | "cloudBackup"
  | "cookieBot"
  | "crossOsFingerprints"
  | "browserAutomation"
  | "teamCollaboration"
  | "remoteControl"
>;

/** Where a tip's action button takes the user. */
export type TipAction =
  | { kind: "page"; page: AppPage }
  | { kind: "settings"; section: string }
  | { kind: "palette" }
  | { kind: "feedback" }
  /** Puts an example query in the profile search box. */
  | { kind: "search"; query: string }
  | { kind: "createProfile" }
  /** The profiles as tiles. */
  | { kind: "grid" }
  /** The review that sorts profiles into groups. */
  | { kind: "sortIntoGroups" }
  | { kind: "totp" }
  /** The agent page, on a new chat or on the templates gallery. */
  | { kind: "agent"; pane: "new" | "templates" };

/**
 * The catalog groups tips by these; `plan` holds every tip a plan unlocks,
 * `agent` the tips shown only to an account with the agent.
 */
export type TipSection =
  "agent" | "everyday" | "network" | "privacy" | "connect" | "plan";

export const TIP_SECTIONS: readonly TipSection[] = [
  "agent",
  "everyday",
  "network",
  "privacy",
  "connect",
  "plan",
];

export type TipId =
  | "agentChat"
  | "agentRun"
  | "agentRoutine"
  | "agentTemplates"
  | "commandPalette"
  | "searchSyntax"
  | "shortcuts"
  | "livePictures"
  | "longPress"
  | "tileSize"
  | "groups"
  | "sortGroups"
  | "statuses"
  | "templates"
  | "extensionGroups"
  | "importProfiles"
  | "proxyCheck"
  | "vpn"
  | "dnsBlocklist"
  | "fingerprintGate"
  | "requireRoute"
  | "profilePassword"
  | "clearOnClose"
  | "totp"
  | "trash"
  | "selfHostedSync"
  | "defaultBrowser"
  | "localApi"
  | "feedback"
  | "cloudBackup"
  | "cookieBot"
  | "crossOs"
  | "synchronizer"
  | "automation"
  | "agent"
  | "team"
  | "remoteControl";

/**
 * Features that leave no trace in the data, so the app notes them as they
 * are used (`note_tip_feature_used`) and the tips for them stop coming.
 */
export type NotedFeature = Extract<
  TipId,
  | "commandPalette"
  | "searchSyntax"
  | "shortcuts"
  | "importProfiles"
  | "totp"
  | "synchronizer"
  | "livePictures"
  | "longPress"
  | "tileSize"
  | "sortGroups"
>;

/** The profile fields the relevance checks read. */
export type TipProfile = Pick<
  BrowserProfile,
  | "dns_blocklist"
  | "password_protected"
  | "clear_on_close"
  | "group_id"
  | "extension_group_id"
  | "sync_mode"
  | "host_os"
  | "vpn_id"
  | "status_id"
> & { wayfern_config?: { os?: string } };

/**
 * What this install already does, as far as the tips care. The first group
 * is data the app has loaded anyway; the optional facts are read from the
 * backend only when a tip that needs them is a candidate, and a fact that is
 * missing (not read, or the read failed) counts as "not in use".
 */
export interface FeatureUsage {
  profiles: readonly TipProfile[];
  /** The OS of this desktop, to tell a cross-OS fingerprint from a native one. */
  currentOs: string;
  groupCount: number;
  extensionGroupCount: number;
  vpnCount: number;
  inTeam: boolean;
  cookieBotEnrolled: boolean;
  syncServerConfigured: boolean;
  /** Features the app has seen in use (see `NotedFeature`). */
  noted: readonly string[];
  apiEnabled?: boolean;
  remoteControlEnabled?: boolean;
  /** The user turned the pre-launch fingerprint gate off, so they know it. */
  fingerprintGateChanged?: boolean;
  routeRequired?: boolean;
  proxyChecked?: boolean;
  isDefaultBrowser?: boolean;
  trashUsed?: boolean;
  templatesSaved?: boolean;
  /** An agent has connected over remote control during this app session. */
  agentUsed?: boolean;
  /** The person has sent feedback from the app. */
  feedbackSent?: boolean;
  /** This device has an agent chat. */
  agentChats?: boolean;
  /** This session ran the agent on several profiles. */
  agentRuns?: boolean;
  /** The account has a saved agent routine. */
  agentRoutines?: boolean;
}

/**
 * The agent's recordings, named for the website as well as for their tips:
 * `public/clips/agent-<name>-<light|dark>.webp`.
 */
export type AgentClipId =
  | "agent-chat"
  | "agent-run"
  | "agent-routine"
  | "agent-templates"
  | "agent-table";

export interface TipDefinition {
  id: TipId;
  section: TipSection;
  action: TipAction;
  /**
   * Where the day's tip points on the Profiles page, best first: the feature
   * itself when it is on the page (a column, the search box), then the rail
   * item that leads to it. The last one is always on screen.
   */
  anchors: readonly CoachAnchorId[];
  requires?: TipRequirement;
  /** Offered only to an account with the agent, on any plan. */
  agent?: true;
  /** The recording, when it is not named after the tip. */
  clip?: AgentClipId;
  /**
   * The feature changes team data, which a launcher seat may not do, so the
   * tip is not offered there.
   */
  editsTeamData?: true;
  /**
   * True when the user already uses the feature, so the day's tip skips it.
   * Every tip has one; a fact the app cannot read counts as "not in use".
   */
  inUse: (usage: FeatureUsage) => boolean;
}

function anyProfile(
  usage: FeatureUsage,
  test: (profile: TipProfile) => boolean,
): boolean {
  return usage.profiles.some(test);
}

function syncsProfiles(usage: FeatureUsage): boolean {
  return anyProfile(
    usage,
    (profile) => profile.sync_mode != null && profile.sync_mode !== "Disabled",
  );
}

function noted(feature: NotedFeature) {
  return (usage: FeatureUsage) => usage.noted.includes(feature);
}

/**
 * Every tip, in the order the catalog lists them: grouped by section, and
 * the plan tips last, each one skipped for a plan that lacks the capability.
 * The day's tip on the Profiles page does not follow this order: it picks at
 * random (see `pickInlineTip`).
 *
 * The copy lives under `tips.items.<id>` in every locale: `label`, `title`,
 * `body` and `action`. `src/lib/tips.test.mjs` checks that no tip is missing its text.
 */
export const TIPS: readonly TipDefinition[] = [
  {
    id: "agentChat",
    section: "agent",
    agent: true,
    clip: "agent-chat",
    action: { kind: "agent", pane: "new" },
    anchors: ["column-agent", "rail-agent"],
    inUse: (usage) => usage.agentChats === true,
  },
  {
    id: "agentRun",
    section: "agent",
    agent: true,
    clip: "agent-run",
    action: { kind: "page", page: "profiles" },
    anchors: ["column-agent", "rail-agent"],
    inUse: (usage) => usage.agentRuns === true,
  },
  {
    id: "agentRoutine",
    section: "agent",
    agent: true,
    clip: "agent-routine",
    action: { kind: "agent", pane: "new" },
    anchors: ["column-agent", "rail-agent"],
    inUse: (usage) => usage.agentRoutines === true,
  },
  {
    id: "agentTemplates",
    section: "agent",
    agent: true,
    clip: "agent-templates",
    action: { kind: "agent", pane: "templates" },
    anchors: ["rail-agent"],
    inUse: (usage) => usage.agentRoutines === true,
  },
  {
    id: "commandPalette",
    section: "everyday",
    action: { kind: "palette" },
    anchors: ["profile-search"],
    inUse: noted("commandPalette"),
  },
  {
    id: "searchSyntax",
    section: "everyday",
    action: { kind: "search", query: "proxy:none" },
    anchors: ["profile-search"],
    inUse: noted("searchSyntax"),
  },
  {
    id: "shortcuts",
    section: "everyday",
    action: { kind: "page", page: "shortcuts" },
    anchors: ["rail-more"],
    inUse: noted("shortcuts"),
  },
  {
    id: "livePictures",
    section: "everyday",
    action: { kind: "grid" },
    anchors: ["tile", "profile-view", "rail-profiles"],
    inUse: noted("livePictures"),
  },
  {
    id: "longPress",
    section: "everyday",
    action: { kind: "grid" },
    anchors: ["tile", "profile-view", "rail-profiles"],
    inUse: noted("longPress"),
  },
  {
    id: "tileSize",
    section: "everyday",
    action: { kind: "grid" },
    anchors: ["tile-size", "profile-view", "rail-profiles"],
    inUse: noted("tileSize"),
  },
  {
    id: "groups",
    section: "everyday",
    editsTeamData: true,
    action: { kind: "page", page: "groups" },
    anchors: ["group-strip", "rail-groups"],
    inUse: (usage) =>
      usage.groupCount > 0 ||
      anyProfile(usage, (profile) => !!profile.group_id),
  },
  {
    id: "sortGroups",
    section: "everyday",
    editsTeamData: true,
    action: { kind: "sortIntoGroups" },
    anchors: ["group-strip", "rail-groups"],
    inUse: noted("sortGroups"),
  },
  {
    id: "statuses",
    section: "everyday",
    editsTeamData: true,
    action: { kind: "page", page: "profiles" },
    anchors: ["column-state", "row-status", "row-inspect", "rail-profiles"],
    inUse: (usage) => anyProfile(usage, (profile) => !!profile.status_id),
  },
  {
    id: "templates",
    section: "everyday",
    editsTeamData: true,
    action: { kind: "createProfile" },
    anchors: ["new-profile", "row-inspect", "rail-profiles"],
    inUse: (usage) => usage.templatesSaved === true,
  },
  {
    id: "extensionGroups",
    section: "everyday",
    editsTeamData: true,
    action: { kind: "page", page: "extensions" },
    anchors: ["column-ext", "rail-extensions"],
    inUse: (usage) =>
      usage.extensionGroupCount > 0 ||
      anyProfile(usage, (profile) => !!profile.extension_group_id),
  },
  {
    id: "importProfiles",
    section: "everyday",
    editsTeamData: true,
    action: { kind: "page", page: "import" },
    anchors: ["rail-more"],
    inUse: noted("importProfiles"),
  },
  {
    id: "proxyCheck",
    section: "network",
    action: { kind: "page", page: "proxies" },
    anchors: ["column-proxy", "row-proxy", "rail-proxies"],
    inUse: (usage) => usage.proxyChecked === true,
  },
  {
    id: "vpn",
    section: "network",
    editsTeamData: true,
    action: { kind: "page", page: "vpns" },
    anchors: ["rail-proxies"],
    inUse: (usage) =>
      usage.vpnCount > 0 || anyProfile(usage, (profile) => !!profile.vpn_id),
  },
  {
    id: "dnsBlocklist",
    section: "network",
    editsTeamData: true,
    action: { kind: "settings", section: "dns" },
    anchors: ["column-dns", "rail-settings"],
    inUse: (usage) => anyProfile(usage, (profile) => !!profile.dns_blocklist),
  },
  {
    id: "fingerprintGate",
    section: "network",
    action: { kind: "settings", section: "launches" },
    anchors: ["rail-settings"],
    inUse: (usage) => usage.fingerprintGateChanged === true,
  },
  {
    id: "requireRoute",
    section: "network",
    action: { kind: "settings", section: "launches" },
    anchors: ["rail-settings"],
    inUse: (usage) => usage.routeRequired === true,
  },
  {
    id: "profilePassword",
    section: "privacy",
    editsTeamData: true,
    action: { kind: "page", page: "profiles" },
    anchors: ["row-inspect", "rail-profiles"],
    inUse: (usage) =>
      anyProfile(usage, (profile) => profile.password_protected === true),
  },
  {
    id: "clearOnClose",
    section: "privacy",
    editsTeamData: true,
    action: { kind: "page", page: "profiles" },
    anchors: ["row-inspect", "rail-profiles"],
    inUse: (usage) =>
      anyProfile(usage, (profile) => profile.clear_on_close === true),
  },
  {
    id: "totp",
    section: "privacy",
    editsTeamData: true,
    action: { kind: "totp" },
    anchors: ["row-inspect", "rail-profiles"],
    inUse: noted("totp"),
  },
  {
    id: "trash",
    section: "privacy",
    editsTeamData: true,
    action: { kind: "page", page: "trash" },
    anchors: ["rail-more"],
    inUse: (usage) => usage.trashUsed === true,
  },
  {
    id: "selfHostedSync",
    section: "privacy",
    action: { kind: "page", page: "account" },
    anchors: ["rail-account"],
    inUse: (usage) => usage.syncServerConfigured || syncsProfiles(usage),
  },
  {
    id: "defaultBrowser",
    section: "connect",
    action: { kind: "settings", section: "default" },
    anchors: ["rail-settings"],
    inUse: (usage) => usage.isDefaultBrowser === true,
  },
  {
    id: "localApi",
    section: "connect",
    action: { kind: "page", page: "integrations" },
    anchors: ["rail-integrations"],
    inUse: (usage) => usage.apiEnabled === true,
  },
  {
    id: "feedback",
    section: "connect",
    action: { kind: "feedback" },
    anchors: ["rail-more"],
    inUse: (usage) => usage.feedbackSent === true,
  },
  {
    id: "remoteControl",
    section: "connect",
    action: { kind: "page", page: "integrations" },
    anchors: ["rail-integrations"],
    inUse: (usage) => usage.remoteControlEnabled === true,
  },
  {
    id: "cloudBackup",
    section: "plan",
    action: { kind: "page", page: "account" },
    anchors: ["rail-account"],
    requires: "cloudBackup",
    inUse: syncsProfiles,
  },
  {
    id: "cookieBot",
    section: "plan",
    action: { kind: "page", page: "cookieBot" },
    anchors: ["rail-cookieBot"],
    requires: "cookieBot",
    inUse: (usage) => usage.cookieBotEnrolled,
  },
  {
    id: "crossOs",
    section: "plan",
    editsTeamData: true,
    action: { kind: "page", page: "profiles" },
    anchors: ["row-inspect", "new-profile", "rail-profiles"],
    requires: "crossOsFingerprints",
    inUse: (usage) =>
      anyProfile(usage, (profile) => {
        const reported = profile.wayfern_config?.os;
        const native = profile.host_os ?? usage.currentOs;
        return !!reported && reported !== native;
      }),
  },
  {
    id: "synchronizer",
    section: "plan",
    action: { kind: "page", page: "profiles" },
    anchors: ["row-inspect", "rail-profiles"],
    requires: "crossOsFingerprints",
    inUse: noted("synchronizer"),
  },
  {
    id: "automation",
    section: "plan",
    action: { kind: "page", page: "integrations" },
    anchors: ["rail-integrations"],
    requires: "browserAutomation",
    inUse: (usage) => usage.apiEnabled === true,
  },
  {
    id: "agent",
    section: "plan",
    action: { kind: "page", page: "agent" },
    anchors: ["rail-agent"],
    requires: "browserAutomation",
    inUse: (usage) => usage.agentUsed === true,
  },
  {
    id: "team",
    section: "plan",
    action: { kind: "page", page: "account" },
    anchors: ["rail-account"],
    requires: "teamCollaboration",
    inUse: (usage) => usage.inTeam,
  },
];

/** How long the Profiles page has to sit quiet before the day's tip enters. */
export const INLINE_TIP_DELAY_MS = 4000;

/**
 * A sign-in younger than this counts as "just came back from the website",
 * which is when a paid account seen for the first time gets its welcome.
 */
export const FRESH_LOGIN_WINDOW_MS = 15 * 60 * 1000;

export function isPlanTip(tip: TipDefinition): boolean {
  return tip.requires !== undefined;
}

/**
 * The tips this seat may see: every essential, plus the plan tips its plan
 * unlocks, without the ones that change team data on a launcher seat.
 */
export function tipsFor(
  entitlements: Pick<Entitlements, "active" | TipRequirement> &
    Partial<Pick<Entitlements, "agent">>,
  launcher = false,
): TipDefinition[] {
  return TIPS.filter(
    (tip) =>
      (tip.requires === undefined ||
        (entitlements.active && entitlements[tip.requires])) &&
      (!tip.agent || entitlements.agent === true) &&
      !(launcher && tip.editsTeamData),
  );
}

/** The recording a tip shows. */
export function tipClip(tip: Pick<TipDefinition, "id" | "clip">) {
  return tip.clip ?? tip.id;
}

export function isKnownTip(id: string): id is TipId {
  return TIPS.some((tip) => tip.id === id);
}

/**
 * What becomes of the tip pinned on the page. An id the app no longer has is
 * closed; a known tip this seat is not offered (its plan is gone) is
 * released unread, back to the pool; an offered one is checked for use.
 * Call it only once the account has loaded, so a plan still loading never
 * releases its tip.
 */
export function pinnedTipFate(
  pinned: string,
  offered: readonly TipDefinition[],
): "close" | "release" | "check" {
  if (!isKnownTip(pinned)) return "close";
  return offered.some((tip) => tip.id === pinned) ? "check" : "release";
}

/** The tips the inline flow may still show: unseen, and not in use. */
export function inlineTipCandidates(
  tips: readonly TipDefinition[],
  seen: readonly string[],
  usage: FeatureUsage,
): TipDefinition[] {
  return tips.filter((tip) => !seen.includes(tip.id) && !tip.inUse(usage));
}

/**
 * The one tip the inline flow shows: a random unseen tip for a feature the
 * user does not use yet, or null when none is left. `random` returns a
 * number in [0, 1), like `Math.random`.
 */
export function pickInlineTip(
  tips: readonly TipDefinition[],
  seen: readonly string[],
  usage: FeatureUsage,
  random: () => number = Math.random,
): TipDefinition | null {
  const candidates = inlineTipCandidates(tips, seen, usage);
  if (candidates.length === 0) return null;
  const index = Math.min(
    candidates.length - 1,
    Math.floor(random() * candidates.length),
  );
  return candidates[index];
}

/**
 * Whether the action would only lead to `page`, where the person already is.
 * The coach mark on that page then shows no action button: it points at
 * where the feature is.
 */
export function actionStaysOn(
  action: TipAction,
  page: AppPage,
  view: "grid" | "table" = "grid",
): boolean {
  if (action.kind === "grid") return page === "profiles" && view === "grid";
  return action.kind === "page" && action.page === page;
}

export function tipTextKeys(id: TipId): {
  /** The short name the catalog lists the tip under. */
  label: string;
  title: string;
  body: string;
  action: string;
} {
  return {
    label: `tips.items.${id}.label`,
    title: `tips.items.${id}.title`,
    body: `tips.items.${id}.body`,
    action: `tips.items.${id}.action`,
  };
}
