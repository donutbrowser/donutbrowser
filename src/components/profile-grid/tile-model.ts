import type { TFunction } from "i18next";
import {
  type TileState,
  tileState,
} from "@/components/profile-grid/tile-state";
import {
  getRowRuntime,
  hasLocalWindow,
  profileSystem,
  readableError,
} from "@/components/profile-list/row-runtime";
import {
  getProfileSyncStatusDot,
  type ProfileSyncStatus,
} from "@/components/profile-list/sync-status";
import type { ProfileListMeta } from "@/components/profile-list/types";
import { LOCK_MARK_TEXT } from "@/components/profile-table/team-lock-mark";
import { proxyHealthLabel } from "@/components/profile-table/traffic-cell";
import {
  getBrowserDisplayName,
  getOSDisplayName,
  isCrossOsProfile,
} from "@/lib/browser-utils";
import { dnsBlocklistLabelKey } from "@/lib/dns-blocklist-levels";
import {
  isEmptyNoteValue,
  type NoteColor,
  type NoteIcon,
  notePlainText,
  profileNoteValue,
} from "@/lib/note-format";
import { type LockMark, lockMark } from "@/lib/profile-requests";
import type { ProxyPlace } from "@/lib/proxy-check-store";
import { formatTimeAgo } from "@/lib/relative-time";
import type { BrowserProfile, StoredProxy, VpnConfig } from "@/types";

/** The facts of a profile that have an icon under its name, in their order. */
export type TileFactId =
  | "password"
  | "sync"
  | "note"
  | "extensions"
  | "tags"
  | "bot"
  | "forget"
  | "dns";

export interface TileFact {
  id: TileFactId;
  /** Its tooltip, and its name for a screen reader. */
  label: string;
  /** The color of its text, when the fact needs a look. */
  tone: "quiet" | "warning" | "destructive";
  busy: boolean;
}

export interface TileRoute {
  kind: "proxy" | "vpn" | "none";
  country: string | null;
  place: string;
  label: string;
  health: "degraded" | "down" | null;
}

/** What a tile says of the team member who has the profile. */
interface TileHolder {
  initial: string;
  /** Who, in a line that is cut when the name is long. */
  line: string;
  /** What happens now. It has its own line, so a long name never hides it. */
  state: string | null;
  /** The whole sentence, with the address. */
  tip: string;
  canAsk: boolean;
}

/** Everything a tile draws, as plain values, so an equal one is not drawn again. */
export interface TileModel {
  state: TileState;
  name: string;
  isPinned: boolean;
  /** Launch is possible right now. */
  canLaunch: boolean;
  /** Its browser window is on this computer. */
  hasWindow: boolean;
  /** A password opens it, so its launch button is a lock. */
  hasPassword: boolean;
  /** Why it cannot start, or what a stop does. */
  hint: string | null;
  /** The state in words, where the tile writes them. */
  text: string | null;
  /** When it was last open. */
  ago: string | null;
  /** What a stop does beyond this profile, in a synchronizer session. */
  stopHint: string;
  /** Said when a follower lost its leader. */
  desynced: string | null;
  /** The team member who has it. */
  holder: TileHolder | null;
  status: { name: string; color: string } | null;
  /** The person uses statuses, so a profile without one shows an open dot. */
  usesStatuses: boolean;
  canEdit: boolean;
  /** Runs, starts or stops: its route is in use. */
  isBusy: boolean;
  route: TileRoute;
  facts: TileFact[];
  note: { icon: NoteIcon | null; color: NoteColor | null } | null;
  system: string | null;
  systemName: string;
  isInspected: boolean;
  isMoving: boolean;
}

/** Lists by ID, made once for the whole grid. */
export interface TileLookups {
  proxies: ReadonlyMap<string, StoredProxy>;
  vpns: ReadonlyMap<string, VpnConfig>;
  statuses: ReadonlyMap<string, { name: string; color: string }>;
  extensionGroups: ReadonlyMap<string, string>;
  countries: ReadonlyMap<string, string>;
  places: ReadonlyMap<string, ProxyPlace>;
  /** Profile ID to what an agent asks the person there. */
  asks: ReadonlyMap<string, string>;
  /** The signed-in account, which can hold a profile on another device. */
  userId: string | null;
  /** Unix seconds, to the minute. */
  now: number;
  language: string;
}

/** An override of what a cell or tile just changed, else the saved value. */
function current<T>(
  overrides: Record<string, T>,
  id: string,
  saved: T | undefined,
): T | undefined {
  return Object.hasOwn(overrides, id) ? overrides[id] : saved;
}

function profileRoute(
  profile: BrowserProfile,
  meta: ProfileListMeta,
  lookups: TileLookups,
): TileRoute {
  const { t } = meta;
  const vpnId = current(meta.vpnOverrides, profile.id, profile.vpn_id ?? null);
  const proxyId = current(
    meta.proxyOverrides,
    profile.id,
    profile.proxy_id ?? null,
  );
  const measured = meta.proxyHealth.get(profile.id);
  const health =
    measured?.status === "down" || measured?.status === "degraded"
      ? measured.status
      : null;
  const said = (name: string) =>
    measured && health
      ? `${t("profileTable.route", { name })}. ${proxyHealthLabel(t, measured)}`
      : t("profileTable.route", { name });
  const vpn = vpnId ? lookups.vpns.get(vpnId) : undefined;
  if (vpn) {
    return {
      kind: "vpn",
      country: null,
      place: vpn.name,
      label: said(vpn.name),
      health,
    };
  }
  const proxy = proxyId ? lookups.proxies.get(proxyId) : undefined;
  if (proxyId && proxy) {
    const place =
      lookups.places.get(proxyId)?.city ??
      proxy.geo_city ??
      // A table import names a proxy like its profile. The tile says that name
      // already.
      (proxy.name === profile.name ? proxy.proxy_settings.host : proxy.name);
    return {
      kind: "proxy",
      country: lookups.countries.get(proxyId) ?? null,
      place,
      label: said(proxy.name),
      health,
    };
  }
  return {
    kind: "none",
    country: null,
    place: t("tables.noProxy"),
    label: t("profileTable.routeNone"),
    health,
  };
}

function profileFacts(
  profile: BrowserProfile,
  meta: ProfileListMeta,
  lookups: TileLookups,
): TileFact[] {
  const { t } = meta;
  const facts: TileFact[] = [];
  const add = (
    id: TileFactId,
    label: string,
    tone: TileFact["tone"] = "quiet",
    busy = false,
  ) => facts.push({ id, label, tone, busy });

  if (profile.password_protected) add("password", t("search.fields.locked"));

  const synced = meta.syncStatuses[profile.id];
  const sync = getProfileSyncStatusDot(
    profile,
    synced?.status as ProfileSyncStatus | undefined,
    t,
    synced?.error,
  );
  if (sync && (profile.sync_mode ?? "Disabled") !== "Disabled") {
    add(
      "sync",
      sync.encrypted
        ? `${sync.tooltip}. ${t("sync.mode.encrypted")}`
        : sync.tooltip,
      sync.color === "bg-destructive" ? "destructive" : "quiet",
      sync.animate,
    );
  }

  const note = meta.noteOverrides[profile.id] ?? profileNoteValue(profile);
  if (!isEmptyNoteValue(note)) {
    add("note", notePlainText(note.text) || t("profileTable.noteHeader"));
  }

  const extensions = lookups.extensionGroups.get(
    profile.extension_group_id ?? "",
  );
  if (extensions) {
    add("extensions", `${t("profiles.table.ext")}: ${extensions}`);
  }

  const tags = current(meta.tagsOverrides, profile.id, profile.tags) ?? [];
  if (tags.length > 0) {
    add("tags", `${t("profileTable.tagsHeader")}: ${tags.join(", ")}`);
  }

  if (meta.cookieBotUnlocked) {
    const { schedule, liveSession } = meta.getProfileBotState(profile.id);
    const busy =
      liveSession !== null || meta.botPendingProfiles.has(profile.id);
    if (schedule || busy) {
      add(
        "bot",
        busy
          ? t("rail.cookieBotRunning")
          : schedule?.enabled
            ? t("rail.cookieBot")
            : `${t("rail.cookieBot")}: ${t("cookieBot.state.paused")}`,
        schedule && !schedule.enabled ? "warning" : "quiet",
        busy,
      );
    }
  }

  if (profile.ephemeral) add("forget", t("search.fields.ephemeral"));
  else if (profile.clear_on_close) add("forget", t("clearOnClose.label"));

  if (profile.dns_blocklist) {
    add(
      "dns",
      t("profiles.table.dnsLevel", {
        level: t(dnsBlocklistLabelKey(profile.dns_blocklist)),
      }),
    );
  }
  return facts;
}

/** The first sentence: a tile has room for a few words, its tooltip for all. */
function firstSentence(text: string): string {
  return text.split(/(?<=[.!?。！？])\s*/u)[0]?.replace(/[.。]$/u, "") ?? text;
}

/** The cloud sends no name. The part before the @ is the closest. */
const nameOf = (email: string) => email.split("@")[0];

function holderLines(
  t: TFunction,
  kind: LockMark["kind"],
  name: string,
): Pick<TileHolder, "line" | "state"> {
  switch (kind) {
    case "inUse":
      return { line: name, state: null };
    case "saving":
      return { line: name, state: t("profileGrid.holder.saving") };
    case "asked":
      return {
        line: t("profileGrid.holder.asked", { name }),
        state: t("profileGrid.holder.waiting"),
      };
    case "handingOver":
      return {
        line: t("profileGrid.holder.agreed", { name }),
        state: t("profileGrid.holder.saving"),
      };
  }
}

export function tileModel(
  profile: BrowserProfile,
  meta: ProfileListMeta,
  lookups: TileLookups,
  extra: { isInspected: boolean; isMoving: boolean },
): TileModel {
  const { t } = meta;
  const runtime = getRowRuntime(profile, meta);
  const lock = meta.getProfileLock(profile.id);
  const asks = lookups.asks.get(profile.id);
  const error = meta.launchErrors[profile.id];
  const errorText = error
    ? readableError(t, error, t("appFeedback.launch.failed"))
    : null;
  const isCrossOs = isCrossOsProfile(profile);
  const system = profileSystem(profile);
  const state = tileState({
    ...runtime,
    isOnOtherDevice:
      lock !== undefined &&
      lock.state === "running" &&
      lock.lockedBy === lookups.userId,
    isCrossOs,
    asks: asks !== undefined,
    failed: errorText !== null,
  });
  const madeOn = getOSDisplayName(profile.host_os || system || "");

  const text = (): string | null => {
    switch (state) {
      case "asks":
        return asks ?? null;
      case "stopping":
        return t("profileTable.launchTooltip.stopping");
      case "returning":
        return t("profileMotion.handoffReturning");
      case "taken":
        return lock?.lockedByEmail ?? "";
      case "elsewhere":
        return t("profileGrid.elsewhere");
      case "foreign":
        return t("profileGrid.foreign", { os: madeOn });
      case "failed":
        return errorText && firstSentence(errorText);
      default:
        return null;
    }
  };
  const hint = (): string | null => {
    switch (state) {
      case "returning":
        return t("profiles.remote.pendingSyncTooltip");
      case "foreign":
        return t("crossOs.viewOnly", { os: madeOn });
      case "failed":
        return errorText;
      case "cloud":
        return t("profiles.remote.runningTooltip");
      case "elsewhere":
        return t("backendErrors.profileLockedElsewhere");
      default:
        return meta.browserState.getLaunchTooltipContent(profile);
    }
  };
  const note = meta.noteOverrides[profile.id] ?? profileNoteValue(profile);
  const sync = meta.getProfileSyncInfo(profile.id);
  const mark =
    state === "taken" && lock
      ? lockMark(lock, meta.getOwnRequest(profile.id))
      : null;
  return {
    state,
    name: getBrowserDisplayName(profile.name),
    isPinned: meta.pinned.has(profile.id),
    canLaunch: runtime.canLaunch,
    hasWindow: hasLocalWindow(profile, meta),
    hasPassword: Boolean(profile.password_protected),
    hint: hint(),
    text: text(),
    ago: profile.last_launch
      ? formatTimeAgo(
          profile.last_launch,
          lookups.now,
          lookups.language,
          "narrow",
        )
      : null,
    stopHint: !sync
      ? t("profiles.actions.stop")
      : sync.isLeader
        ? t("profiles.synchronizer.stopLeader")
        : t("profiles.synchronizer.stopFollower", {
            leaderName: sync.session.leader_profile_name ?? "",
          }),
    desynced:
      sync && !sync.isLeader && sync.failedAtUrl !== null
        ? t("profiles.synchronizer.stateDesynced")
        : null,
    holder:
      mark && lock
        ? {
            ...holderLines(t, mark.kind, nameOf(lock.lockedByEmail)),
            initial: lock.lockedByEmail.slice(0, 1),
            tip: t(LOCK_MARK_TEXT[mark.kind], { email: lock.lockedByEmail }),
            canAsk: mark.kind === "inUse" && mark.canAsk,
          }
        : null,
    status: lookups.statuses.get(profile.status_id ?? "") ?? null,
    usesStatuses: lookups.statuses.size > 0,
    canEdit: !isCrossOs && meta.rights.may("edit", profile),
    isBusy: runtime.isRuntimeLocked || runtime.isRunning,
    route: profileRoute(profile, meta, lookups),
    facts: profileFacts(profile, meta, lookups),
    note: isEmptyNoteValue(note)
      ? null
      : { icon: note.icon ?? null, color: note.color ?? null },
    system,
    systemName: getOSDisplayName(system ?? ""),
    ...extra,
  };
}

/** Whether two models draw the same tile. */
function sameModel(a: unknown, b: unknown): boolean {
  if (Object.is(a, b)) return true;
  if (typeof a !== "object" || typeof b !== "object" || !a || !b) return false;
  const keys = Object.keys(a);
  return (
    keys.length === Object.keys(b).length &&
    keys.every((key) =>
      sameModel(
        (a as Record<string, unknown>)[key],
        (b as Record<string, unknown>)[key],
      ),
    )
  );
}

/** For `memo` of a part of a tile: its model by value, the rest as it is. */
export function sameProps<P extends { model: TileModel }>(a: P, b: P): boolean {
  const { model: before, ...rest } = a;
  const { model: after, ...next } = b;
  return (
    Object.keys(rest).every((key) =>
      Object.is(rest[key as keyof typeof rest], next[key as keyof typeof next]),
    ) && sameModel(before, after)
  );
}
