import { invoke } from "@tauri-apps/api/core";
import type { SyncMode } from "@/types";

/**
 * Profiles in Donut cloud and what they cost, over
 * `src-tauri/src/cloud_profiles.rs`. Each read answers null when nothing has a
 * price: a sync server of one's own, or a cloud without these routes.
 */

export type StartBlock = "PLAN" | "NO_CREDITS" | "STORAGE_OPEN" | "ROLE";

export interface CloudProfiles {
  price: { start: number; storageGbMonth: number; restartDays: number };
  profiles: { count: number; bytes: number };
  storage: { creditsThisMonth: number; creditsAMonth: number; open: number };
  canStart: boolean;
  /** A `StartBlock`, or one this app does not know yet. */
  blocked: string | null;
  measuredAt: string | null;
}

export interface StartQuote {
  credits: number;
  /** Profiles that pay the start. */
  new: number;
  /** In the cloud already, or out of it for a short time only. */
  free: number;
  left: number;
  enough: boolean;
  blocked: string | null;
}

export const getCloudProfiles = () =>
  invoke<CloudProfiles | null>("get_cloud_profiles");

export const quoteCloudProfiles = (profileIds: string[]) =>
  invoke<StartQuote | null>("quote_cloud_profiles", { profileIds });

export const startCloudProfiles = (profileIds: string[]) =>
  invoke("start_cloud_profiles", { profileIds });

export const getCloudProfileSize = (profileId: string) =>
  invoke<number | null>("get_cloud_profile_size", { profileId });

/** Why these profiles cannot start, or null when they can. */
export function blockOf(quote: StartQuote): string | null {
  if (quote.credits <= 0 && quote.blocked !== "PLAN") return null;
  return quote.blocked ?? (quote.enough ? null : "NO_CREDITS");
}

/** Whether a person has something to decide or to read before the start. */
export function needsAnswer(quote: StartQuote | null): quote is StartQuote {
  return quote !== null && (quote.credits > 0 || blockOf(quote) !== null);
}

/** Bytes as the bill counts them: 1 GB is a thousand million bytes. */
export function storedSize(bytes: number, language: string): string {
  const units = [
    ["gigabyte", 1e9],
    ["megabyte", 1e6],
    ["kilobyte", 1e3],
  ] as const;
  const [unit, size] =
    units.find(([, least]) => bytes >= least) ?? units[units.length - 1];
  return new Intl.NumberFormat(language, {
    style: "unit",
    unit,
    maximumFractionDigits: 1,
  }).format(bytes / size);
}

/** What a start asks a person: the profiles, their price, and the answer. */
export interface StartQuestion {
  /** Each question is a new one, also about the same profiles. */
  id: number;
  profileIds: string[];
  quote: StartQuote;
  answer: (start: boolean) => void;
}

/** A question before a change deletes something in the cloud. */
export interface StopQuestion {
  name: string;
  answer: (yes: boolean) => void;
}

let asked = 0;

/** One open question that a dialog shows. A new one answers the old with no. */
function questionStore<Q extends { answer: (yes: boolean) => void }>() {
  let open: Q | null = null;
  const listeners = new Set<() => void>();
  const set = (next: Q | null) => {
    open = next;
    for (const listener of listeners) listener();
  };
  return {
    subscribe(listener: () => void) {
      listeners.add(listener);
      return () => {
        listeners.delete(listener);
      };
    },
    get: () => open,
    ask(question: Omit<Q, "answer">): Promise<boolean> {
      open?.answer(false);
      return new Promise((resolve) => {
        const answer = (yes: boolean) => {
          set(null);
          resolve(yes);
        };
        set({ ...question, answer } as Q);
      });
    },
  };
}

export const startQuestion = questionStore<StartQuestion>();
export const stopQuestion = questionStore<StopQuestion>();
/** The switch to end-to-end encryption deletes the open restore points. */
export const encryptQuestion = questionStore<StopQuestion>();

async function hasRestorePoints(profileId: string): Promise<boolean> {
  try {
    const points = await invoke<unknown[]>("list_restore_points", {
      profileId,
    });
    return points.length > 0;
  } catch {
    // Offline, or a server without them: the person reads it all the same.
    return true;
  }
}

/**
 * Turn sync on for these profiles. A start with a price shows it first, and
 * pays for all of them in one step. False when the person said no.
 */
export async function confirmCloudStart(
  profileIds: string[],
): Promise<boolean> {
  const quote = await quoteCloudProfiles(profileIds);
  if (!needsAnswer(quote)) return true;
  asked += 1;
  const agreed = await startQuestion.ask({ id: asked, profileIds, quote });
  if (agreed) await startCloudProfiles(profileIds);
  return agreed;
}

/**
 * One profile's sync mode. Turning it on can ask for a price. Turning it off
 * deletes the cloud copy, and end-to-end encryption the restore points made
 * before it, so both ask. False when the person said no.
 */
export async function setProfileSync(
  profile: { id: string; name: string; sync_mode?: SyncMode },
  mode: SyncMode,
): Promise<boolean> {
  const off = (profile.sync_mode ?? "Disabled") === "Disabled";
  if (off && mode !== "Disabled" && !(await confirmCloudStart([profile.id])))
    return false;
  if (
    !off &&
    mode === "Disabled" &&
    !(await stopQuestion.ask({ name: profile.name }))
  )
    return false;
  if (
    profile.sync_mode === "Regular" &&
    mode === "Encrypted" &&
    (await hasRestorePoints(profile.id)) &&
    !(await encryptQuestion.ask({ name: profile.name }))
  )
    return false;
  await invoke("set_profile_sync_mode", {
    profileId: profile.id,
    syncMode: mode,
  });
  return true;
}
