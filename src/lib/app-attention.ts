import type { AppPage } from "@/components/rail-nav";
import type { AgentWait } from "./agent-inbox";

/**
 * What the app's own icon (Dock, taskbar, launcher) and the Donut logo say:
 * how many things wait for the person, whether a problem they have not seen
 * stands, and how far long work has come. Pure; `use-app-attention.ts` feeds
 * it from the app's events and `app_icon.rs` draws it.
 */

/** A sync runs this long before the icon shows its progress. */
export const LONG_SYNC_MS = 3000;
/** A transfer with no news for this long is taken as gone. */
export const STALE_TRANSFER_MS = 10 * 60_000;

/** A problem worth a mark until the person sees its page or it ends. */
export interface AttentionMark {
  key: string;
  kind: "syncStopped" | "browserQuit";
  /** The page that shows the problem; opening it counts as seeing it. */
  page: AppPage;
}

/** Where a click on the logo takes the person. */
export type AttentionTarget =
  | { kind: "agentConsole" }
  | { kind: "agentWait"; wait: AgentWait }
  | { kind: "page"; page: AppPage };

export type IconProgress =
  | { kind: "percent"; value: number }
  | { kind: "unknown" };

/** A download or a sync, in bytes; `total` 0 when the share done is unknown. */
export interface Transfer {
  key: string;
  kind: "download" | "sync";
  startedAt: number;
  updatedAt: number;
  done: number;
  total: number;
}

export interface AttentionSignals {
  /** Ids of open agent questions and help requests, oldest first. */
  agentRequests: readonly number[];
  /** Questions and changes of agent runs and chats. */
  agentWaits: readonly AgentWait[];
  /** The code of the sync failure that stands, or null. */
  syncProblem: string | null;
  /** Browsers that quit soon after their launch on oversized site data. */
  browserQuits: readonly { profileId: string; at: number }[];
}

export interface AttentionState {
  count: number;
  /** Unseen problems, newest last. */
  marks: AttentionMark[];
  target: AttentionTarget | null;
}

/** What `set_app_icon_state` draws. */
export interface AppIconPayload {
  count: number;
  mark: boolean;
  progress: IconProgress | null;
  /** Ask for the person: the Dock bounces, the taskbar button flashes. */
  attention: boolean;
}

export function allMarks(signals: AttentionSignals): AttentionMark[] {
  const marks: AttentionMark[] = [];
  if (signals.syncProblem) {
    marks.push({
      key: `sync:${signals.syncProblem}`,
      kind: "syncStopped",
      page: "account",
    });
  }
  for (const quit of signals.browserQuits) {
    marks.push({
      key: `quit:${quit.profileId}:${quit.at}`,
      kind: "browserQuit",
      page: "profiles",
    });
  }
  return marks;
}

/**
 * The seen keys that still name a mark, plus the marks on `page` when the
 * person looks at it. A problem that ends and comes back marks again.
 */
export function seeMarks(
  seen: ReadonlySet<string>,
  marks: readonly AttentionMark[],
  page: AppPage,
  focused: boolean,
): Set<string> {
  const next = new Set<string>();
  for (const mark of marks) {
    if (seen.has(mark.key) || (focused && mark.page === page)) {
      next.add(mark.key);
    }
  }
  return next;
}

export function attentionState(
  signals: AttentionSignals,
  seen: ReadonlySet<string>,
): AttentionState {
  const marks = allMarks(signals).filter((mark) => !seen.has(mark.key));
  const count = signals.agentRequests.length + signals.agentWaits.length;
  return { count, marks, target: attentionTarget(signals, marks) };
}

/**
 * Agents first, since one is blocked until the person answers; then the
 * newest problem.
 */
function attentionTarget(
  signals: AttentionSignals,
  marks: readonly AttentionMark[],
): AttentionTarget | null {
  if (signals.agentRequests.length > 0) return { kind: "agentConsole" };
  const oldest = signals.agentWaits.reduce<AgentWait | null>(
    (first, wait) => (first === null || wait.at < first.at ? wait : first),
    null,
  );
  if (oldest) return { kind: "agentWait", wait: oldest };
  const newest = marks.at(-1);
  return newest ? { kind: "page", page: newest.page } : null;
}

/** The page a target opens, so a click there from that page goes home. */
export function targetPage(target: AttentionTarget): AppPage {
  return target.kind === "page" ? target.page : "agent";
}

/** Keys of everything that waits, for telling a new arrival. */
export function waitKeys(signals: AttentionSignals): string[] {
  return [
    ...signals.agentRequests.map((id) => `request:${id}`),
    ...signals.agentWaits.map((wait) => `wait:${wait.key}`),
  ];
}

/**
 * The attention request stands from a new wait that arrives while the window
 * is not in front until the window comes back.
 */
export function nextAttention(
  current: { attention: boolean; known: ReadonlySet<string> },
  keys: readonly string[],
  focused: boolean,
): { attention: boolean; known: Set<string> } {
  const known = new Set(keys);
  if (focused) return { attention: false, known };
  const arrived = keys.some((key) => !current.known.has(key));
  return { attention: current.attention || arrived, known };
}

/**
 * The failure that stands after the last finished sync pass. A pass in
 * progress or a lost network keeps what was; a clean pass clears it.
 */
export function settleSyncProblem(
  previous: string | null,
  health: { state: string; code?: string } | null,
): string | null {
  if (!health) return null;
  if (health.state === "error") return health.code ?? "SYNC_FAILED";
  if (health.state === "idle") return null;
  return previous;
}

export interface DownloadEvent {
  browser: string;
  version: string;
  downloaded_bytes: number;
  total_bytes?: number | null;
  stage: string;
}

function upsert(
  transfers: readonly Transfer[],
  key: string,
  change: (current: Transfer | undefined) => Transfer | null,
): Transfer[] {
  const current = transfers.find((transfer) => transfer.key === key);
  const rest = transfers.filter((transfer) => transfer.key !== key);
  const next = change(current);
  return next ? [...rest, next] : rest;
}

/** A browser download: bytes while it downloads, unknown while it unpacks. */
export function applyDownload(
  transfers: readonly Transfer[],
  event: DownloadEvent,
  now: number,
): Transfer[] {
  const key = `download:${event.browser}:${event.version}`;
  const active = ["downloading", "extracting", "verifying"].includes(
    event.stage,
  );
  return upsert(transfers, key, (current) => {
    if (!active) return null;
    const total =
      event.stage === "downloading" ? Math.max(0, event.total_bytes ?? 0) : 0;
    return {
      key,
      kind: "download",
      startedAt: current?.startedAt ?? now,
      updatedAt: now,
      done: total > 0 ? Math.min(event.downloaded_bytes, total) : 0,
      total,
    };
  });
}

export interface SyncProgressEvent {
  profile_id: string;
  phase: string;
  total_bytes?: number;
  completed_bytes?: number;
}

/** A profile's sync: each phase counts its own bytes. */
export function applySyncProgress(
  transfers: readonly Transfer[],
  event: SyncProgressEvent,
  now: number,
): Transfer[] {
  const key = `sync:${event.profile_id}`;
  return upsert(transfers, key, (current) => {
    const total = Math.max(0, event.total_bytes ?? current?.total ?? 0);
    const done = event.phase === "started" ? 0 : (event.completed_bytes ?? 0);
    return {
      key,
      kind: "sync",
      startedAt: current?.startedAt ?? now,
      updatedAt: now,
      done: Math.min(done, total),
      total,
    };
  });
}

/** A sync that is no longer running leaves the bar. */
export function applySyncStatus(
  transfers: readonly Transfer[],
  event: { profile_id: string; status: string },
): readonly Transfer[] {
  if (event.status === "syncing") return transfers;
  return transfers.filter(
    (transfer) => transfer.key !== `sync:${event.profile_id}`,
  );
}

export function dropStale(
  transfers: readonly Transfer[],
  now: number,
): Transfer[] {
  return transfers.filter(
    (transfer) => now - transfer.updatedAt < STALE_TRANSFER_MS,
  );
}

/**
 * One bar for every download and every sync that has run a while: the bytes
 * done of all whose size is known, or unknown when none is known.
 */
export function transferProgress(
  transfers: readonly Transfer[],
  now: number,
): IconProgress | null {
  const shown = transfers.filter(
    (transfer) =>
      now - transfer.updatedAt < STALE_TRANSFER_MS &&
      (transfer.kind === "download" ||
        now - transfer.startedAt >= LONG_SYNC_MS),
  );
  if (shown.length === 0) return null;
  let done = 0;
  let total = 0;
  for (const transfer of shown) {
    done += transfer.done;
    total += transfer.total;
  }
  if (total === 0) return { kind: "unknown" };
  return {
    kind: "percent",
    value: Math.min(100, Math.floor((done / total) * 100)),
  };
}

export function iconPayload(
  state: AttentionState,
  progress: IconProgress | null,
  attention: boolean,
): AppIconPayload {
  return {
    count: state.count,
    mark: state.marks.length > 0,
    progress,
    attention: attention && state.count > 0,
  };
}
