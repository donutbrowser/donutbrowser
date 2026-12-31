/**
 * What the review holds while a person looks at it: columns with profiles.
 * Free of imports that Node cannot load, for the tests.
 */
import type { GroupSuggestion, SuggestedReason } from "./types";

export interface PlanProfile {
  id: string;
  name: string;
}

export interface PlanColumn {
  key: string;
  groupId: string | null;
  name: string;
  /** Null once the person put another profile in: it may not be true of it. */
  reason: SuggestedReason | null;
  profiles: PlanProfile[];
}

export interface Plan {
  columns: PlanColumn[];
  /** Profiles that stay where they are. */
  left: ReadonlySet<string>;
}

/** The suggestions that still hold for the profiles as they are now. */
export function stillTrue(
  suggestions: readonly GroupSuggestion[],
  free: ReadonlySet<string>,
  groups: ReadonlySet<string>,
): GroupSuggestion[] {
  return suggestions.flatMap((one) => {
    if (one.group_id !== null && !groups.has(one.group_id)) return [];
    const profile_ids = one.profile_ids.filter((id) => free.has(id));
    return profile_ids.length > 0 ? [{ ...one, profile_ids }] : [];
  });
}

export const countOf = (suggestions: readonly GroupSuggestion[]): number =>
  suggestions.reduce((sum, one) => sum + one.profile_ids.length, 0);

export function planOf(
  suggestions: readonly GroupSuggestion[],
  nameOf: (one: GroupSuggestion) => string,
  profiles: ReadonlyMap<string, PlanProfile>,
): Plan {
  return {
    left: new Set(),
    columns: suggestions.map((one, place) => ({
      key: one.group_id ?? `new-${place}`,
      groupId: one.group_id,
      name: nameOf(one),
      reason: one.reason,
      profiles: one.profile_ids.flatMap((id) => {
        const profile = profiles.get(id);
        return profile ? [{ id, name: profile.name }] : [];
      }),
    })),
  };
}

/** Leaves a profile out, or takes it in again. */
export function toggled(plan: Plan, id: string): Plan {
  const left = new Set(plan.left);
  if (!left.delete(id)) left.add(id);
  return { ...plan, left };
}

export function renamed(plan: Plan, key: string, name: string): Plan {
  return {
    ...plan,
    columns: plan.columns.map((one) =>
      one.key === key ? { ...one, name } : one,
    ),
  };
}

/** Puts a profile into another column, and takes it in. */
export function moved(plan: Plan, id: string, to: string): Plan {
  const from = plan.columns.find((one) =>
    one.profiles.some((profile) => profile.id === id),
  );
  const profile = from?.profiles.find((one) => one.id === id);
  if (!profile || !from || from.key === to) return plan;
  if (!plan.columns.some((one) => one.key === to)) return plan;
  const left = new Set(plan.left);
  left.delete(id);
  return {
    left,
    columns: plan.columns.map((one) =>
      one.key === to
        ? { ...one, reason: null, profiles: [...one.profiles, profile] }
        : one === from
          ? {
              ...one,
              profiles: one.profiles.filter((item) => item !== profile),
            }
          : one,
    ),
  };
}

export interface Move {
  /** Null: the group is made first. */
  groupId: string | null;
  name: string;
  profileIds: string[];
}

/**
 * The moves of a plan, one for each group. A new group with the name of
 * another one is that one.
 */
export function movesOf(
  plan: Plan,
  groups: readonly { id: string; name: string }[],
): Move[] {
  const same = (a: string, b: string) =>
    a.localeCompare(b, undefined, { sensitivity: "accent" }) === 0;
  const moves: Move[] = [];
  for (const column of plan.columns) {
    const profileIds = column.profiles
      .map((one) => one.id)
      .filter((id) => !plan.left.has(id));
    if (profileIds.length === 0) continue;
    const name = column.name.trim();
    const groupId =
      column.groupId ?? groups.find((one) => same(one.name, name))?.id ?? null;
    const known = moves.find((one) =>
      groupId === null
        ? one.groupId === null && same(one.name, name)
        : one.groupId === groupId,
    );
    if (known) known.profileIds.push(...profileIds);
    else moves.push({ groupId, name, profileIds });
  }
  return moves;
}

/** With more profiles than this, a column starts with the first rows. */
const FULL = 30;
/** Eight rows of three. */
const FIRST_ROWS = 24;

export const shownOf = (count: number, open: boolean): number =>
  open || count <= FULL ? count : FIRST_ROWS;

/**
 * What tells each name of a column apart: without the beginning that all have,
 * up to its last sign that divides words. "mail-anna", "mail-bo": "anna", "bo".
 */
export function ownParts(names: readonly string[]): string[] {
  const first = names[0] ?? "";
  if (names.length < 2) return [...names];
  let same = first.length;
  for (const name of names) {
    let at = 0;
    while (at < same && name[at] === first[at]) at += 1;
    same = at;
  }
  const divided = /^.*[\s\-_.:/|#]/su.exec(first.slice(0, same));
  const cut = divided?.[0].length ?? 0;
  // One that is only the beginning keeps all of them whole.
  if (names.some((name) => name.slice(cut).trim() === "")) return [...names];
  return names.map((name) => name.slice(cut));
}

/** Whether the line may show, from what this device remembers. */
export function restsAt(remembered: string | null, now: number): boolean {
  if (remembered === "never") return true;
  const until = Number(remembered);
  return remembered !== null && Number.isFinite(until) && now < until;
}

export const REST_MS = 30 * 24 * 60 * 60 * 1000;
