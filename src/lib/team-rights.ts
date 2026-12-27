import type { BrowserProfile } from "@/types";

/** What an owner can allow or deny a member, as the servers name it. */
export const TEAM_RIGHTS = [
  "see",
  "start",
  "edit",
  "create",
  "delete",
  "cookies",
  "takeOut",
] as const;

export type TeamRight = (typeof TEAM_RIGHTS)[number];

/** The id of "no group", as in access by group. */
export const NO_GROUP = "__ungrouped__";

/**
 * The rights the signed-in member does not have. The app's backend works them
 * out from the member's rules, and refuses the same things whatever is shown.
 */
export interface MissingRights {
  /** On the team's proxies, VPNs, extensions and the like. */
  team: TeamRight[];
  /** By group id. */
  groups: Record<string, TeamRight[]>;
  /** By profile id. A profile that is not listed misses none. */
  profiles: Record<string, TeamRight[]>;
}

type ProfileRef = Pick<BrowserProfile, "id">;

export interface TeamRights {
  may: (right: TeamRight, profile: ProfileRef) => boolean;
  mayShared: (right: TeamRight) => boolean;
  /** Whether there is any group, or none, to add a profile to. */
  mayCreateProfile: boolean;
  /** Whether a copy of the profile may be made. */
  mayDuplicate: (profile: BrowserProfile) => boolean;
}

/** The rights to offer actions by. `null`: the member has no rules. */
export function teamRightsOf(missing: MissingRights | null): TeamRights {
  const has = (list: TeamRight[] | undefined, right: TeamRight) =>
    !list?.includes(right);
  const may = (right: TeamRight, profile: ProfileRef) =>
    has(missing?.profiles[profile.id], right);
  return {
    may,
    mayShared: (right) => has(missing?.team, right),
    mayCreateProfile:
      !missing ||
      Object.values(missing.groups).some((list) => has(list, "create")),
    mayDuplicate: (profile) =>
      may("create", profile) && may("takeOut", profile),
  };
}

/** One rule of a member: what is allowed and denied in one place. */
export interface TeamRule {
  scope: "team" | "group" | "profile";
  /** The group or profile; none for the team. */
  id?: string;
  allow: TeamRight[];
  deny: TeamRight[];
}

export type RuleSays = "allow" | "deny" | null;

export function ruleSays(rule: TeamRule, right: TeamRight): RuleSays {
  if (rule.deny.includes(right)) return "deny";
  return rule.allow.includes(right) ? "allow" : null;
}

/** The rule after a click on a right: nothing, denied, allowed, nothing. */
export function withNextSay(rule: TeamRule, right: TeamRight): TeamRule {
  const said = ruleSays(rule, right);
  const next: RuleSays =
    said === null ? "deny" : said === "deny" ? "allow" : null;
  const without = (list: TeamRight[]) => list.filter((item) => item !== right);
  return {
    ...rule,
    allow:
      next === "allow" ? [...without(rule.allow), right] : without(rule.allow),
    deny: next === "deny" ? [...without(rule.deny), right] : without(rule.deny),
  };
}

/** The rules worth sending: each names its place and says something. */
export function completeRules(rules: TeamRule[]): TeamRule[] {
  return rules.filter(
    (rule) =>
      (rule.scope === "team" || Boolean(rule.id)) &&
      rule.allow.length + rule.deny.length > 0,
  );
}
