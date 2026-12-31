import { invoke } from "@tauri-apps/api/core";

/**
 * The account's credits. One balance pays for the agent, cloud browsers,
 * Cookie Bot and scheduled recipes. The thin client over
 * `src-tauri/src/credits.rs`: each call answers null when the cloud has no
 * credit routes, and the app then shows remote hours as before.
 */

export type CreditKind =
  "agent" | "cookieBot" | "cloudBrowser" | "recipes" | "cloudProfiles";

export type CreditSpend = Record<CreditKind, number>;

export interface CreditBalance {
  plan: string;
  unlimited: boolean;
  monthly: {
    granted: number;
    used: number;
    left: number;
    resetsAt: string | null;
  };
  /** The gift and the bought credits that are left. */
  extra: number;
  /** The part of `extra` that was given. Missing for a cloud without gifts. */
  gift?: { left: number; endsAt: string } | null;
  left: number;
  rates: {
    cloudBrowserHour: number;
    profileStart?: number | null;
    storageGbMonth?: number | null;
  } | null;
  /** False for a team member who does not pay. */
  canBuy: boolean;
  /** Set on the website. Missing for one who does not pay. */
  autoTopUp?: AutoTopUp | null;
  /** The weekly credits of an account without a plan. */
  free?: FreeCredits | null;
}

const FREE_STATES = [
  "available",
  "active",
  "used_up",
  "other_account",
  "blocked",
  "network_limit",
  "update_browser",
  "off",
] as const;
export type FreeState = (typeof FREE_STATES)[number];

export interface FreeCredits {
  /** A `FreeState`, or one this app does not know yet. */
  state: string;
  /** What a week gives. */
  weekly: number;
  /** Left of the week's, beside the balance's own. For the agent only. */
  left: number;
  /** The end of the week. Null while no week runs: it starts with the first use. */
  resetsAt: string | null;
}

/** What a week gives when the cloud does not say. */
export const WEEKLY_FREE_CREDITS = 100;

/** The state the app can name; an unknown one shows as off. */
export function freeState(free: FreeCredits | null | undefined): FreeState {
  return FREE_STATES.find((state) => state === free?.state) ?? "off";
}

/** The free credits that the agent can spend now. */
export function freeLeft(balance: CreditBalance): number {
  const { free } = balance;
  const usable = ["available", "active"].includes(freeState(free));
  return free && usable ? Math.max(0, free.left) : 0;
}

/** All free credits are there, and the first use starts their week. */
export function isFreeWeekWaiting(balance: CreditBalance): boolean {
  return freeState(balance.free) === "available" && freeLeft(balance) > 0;
}

export interface AutoTopUp {
  enabled: boolean;
  below: number;
  /** The pack it buys, for example `credits_2500`. */
  pack: string;
  problem: string | null;
}

export type CreditDay = { date: string } & CreditSpend;

export interface CreditMember {
  userId: string;
  email: string;
  credits: number;
}

/** A day as the cloud counts it: a profile's start and its storage apart. */
export type CloudDay = Omit<CreditDay, "cloudProfiles"> & {
  profileStarts?: number;
  storage?: number;
};

type CloudUsage = Omit<CreditUsage, "days"> & { days: CloudDay[] };

export function asCreditDay({
  profileStarts = 0,
  storage = 0,
  ...day
}: CloudDay): CreditDay {
  return { ...day, cloudProfiles: profileStarts + storage };
}

/** The kind of a history line, by the name the chart gives it. */
export function kindOf(entry: string): CreditKind | null {
  if (entry === "profileStarts" || entry === "storage") return "cloudProfiles";
  return CREDIT_KINDS.find((kind) => kind === entry) ?? null;
}

export interface CreditUsage {
  days: CreditDay[];
  members: CreditMember[] | null;
}

export interface CreditEntry {
  id: string;
  at: string;
  /** A `CreditKind`, `purchase`, `grant` or `refund`. */
  kind: string;
  credits: number;
  label: string | null;
}

export interface CreditHistory {
  items: CreditEntry[];
  next: string | null;
}

/** Rust emits it when something here may have spent credits. */
export const CREDITS_CHANGED = "credits-changed";

/** The website's account page, at the purchase. */
export const BUY_CREDITS_URL = "https://donutbrowser.com/account?buy=credits";

/** The website's account page, at the automatic top-up. */
export const TOP_UP_URL = "https://donutbrowser.com/account?buy=top-up";

export const PRIVACY_URL = "https://donutbrowser.com/privacy-policy";

/** What an hour of cloud browser costs when the cloud does not say. */
const CLOUD_BROWSER_HOUR = 30;

/** Bottom to top in a stack: neighbors are far apart in tone. */
export const CREDIT_KINDS: readonly CreditKind[] = [
  "agent",
  "cookieBot",
  "cloudBrowser",
  "recipes",
  "cloudProfiles",
];

/** The agent has the accent. The others are steps of grey beside a label. */
export const CREDIT_COLORS: Record<CreditKind | "purchase", string> = {
  agent: "var(--tone-1)",
  cookieBot: "var(--tone-5)",
  cloudBrowser: "var(--tone-3)",
  recipes: "var(--tone-6)",
  cloudProfiles: "var(--tone-2)",
  purchase: "var(--foreground)",
};

export const getCredits = () => invoke<CreditBalance | null>("get_credits");
/** Whether the cloud counts credits, asked without an account. Null when it cannot say. */
export const areCreditsOffered = () =>
  invoke<boolean | null>("are_credits_offered");
export async function getCreditUsage(
  days: number,
): Promise<CreditUsage | null> {
  const usage = await invoke<CloudUsage | null>("get_credit_usage", { days });
  return usage && { ...usage, days: usage.days.map(asCreditDay) };
}
export const getCreditHistory = (before: string | null = null) =>
  invoke<CreditHistory | null>("get_credit_history", { before });

/** The paid month is over and its renewal is not paid yet. */
export function isRenewalLate(balance: CreditBalance): boolean {
  const { granted, resetsAt } = balance.monthly;
  return granted > 0 && resetsAt !== null && Date.parse(resetsAt) < Date.now();
}

/** The share of the balance that is left, 0 to 1. */
export function shareLeft(balance: CreditBalance): number {
  if (balance.unlimited) return 1;
  const free = freeLeft(balance);
  const weekly = free > 0 ? balance.free?.weekly || WEEKLY_FREE_CREDITS : 0;
  const total = balance.monthly.granted + weekly + balance.extra;
  if (total <= 0) return 0;
  return Math.min(1, Math.max(0, (balance.left + free) / total));
}

/** The credits that were bought. They do not expire. */
export function boughtCredits({ extra, gift }: CreditBalance): number {
  return Math.max(0, extra - Math.max(0, gift?.left ?? 0));
}

/** The heaps that a balance is made of, in the order they are spent. */
export function heapsOf(balance: CreditBalance): {
  id: "month" | "week" | "gift" | "bought";
  left: number;
  full: number;
  deep: boolean;
}[] {
  if (balance.unlimited)
    return [{ id: "month", left: 10, full: 10, deep: false }];
  const { monthly, extra, free } = balance;
  const weekly = free?.weekly || WEEKLY_FREE_CREDITS;
  const month = {
    id: "month" as const,
    left: Math.max(0, monthly.left),
    full: Math.max(monthly.granted, monthly.left),
    deep: false,
  };
  const week = {
    id: "week" as const,
    left: Math.min(weekly, freeLeft(balance)),
    full: weekly,
    deep: false,
  };
  // How much was given or bought is not known, so what is left is all of it.
  const whole = <Id extends "gift" | "bought">(id: Id, left: number) =>
    left > 0 ? [{ id, left, full: left, deep: true }] : [];
  return [
    // An account with neither has the empty peg of the month.
    ...(monthly.granted > 0 || (!free && extra <= 0) ? [month] : []),
    ...(free && monthly.granted <= 0 ? [week] : []),
    ...whole("gift", Math.min(extra, balance.gift?.left ?? 0)),
    ...whole("bought", boughtCredits(balance)),
  ];
}

/** What a task of the agent costs on average in the recorded runs of the templates. */
const TYPICAL_TASK = 5.4;
/** So many tasks of the person's own say more than ours. */
const ENOUGH_TASKS = 8;

/** The usual price of a task, from what the person's finished tasks cost. */
export function taskPriceOf(costs: readonly number[]): number {
  const paid = costs.filter((cost) => cost > 0);
  if (paid.length < ENOUGH_TASKS) return TYPICAL_TASK;
  return paid.reduce((sum, cost) => sum + cost, 0) / paid.length;
}

/** About how many tasks a balance pays for, rounded to a number that does not claim more. */
export function tasksFor(credits: number, price: number): number {
  const tasks = Math.max(0, credits) / price;
  if (tasks < 10) return Math.floor(tasks);
  const step = 10 ** Math.floor(Math.log10(tasks)) / 2;
  return Math.floor(tasks / step) * step;
}

/** The credits in a pack, from its id. Null for a pack this app cannot read. */
export function packCredits(pack: string): number | null {
  const credits = Number(/^credits_(\d+)$/.exec(pack)?.[1]);
  return credits > 0 ? credits : null;
}

/** Nothing is left for the agent, which can also spend free credits. */
export function isAgentOutOfCredits(balance: CreditBalance): boolean {
  return isOutOfCredits(balance) && freeLeft(balance) <= 0;
}

export function isOutOfCredits(balance: CreditBalance): boolean {
  return !balance.unlimited && balance.left <= 0;
}

/** The credits that hours in the cloud cost. */
export function hoursToCredits(
  hours: number,
  balance: CreditBalance | null,
): number {
  return hours * (balance?.rates?.cloudBrowserHour ?? CLOUD_BROWSER_HOUR);
}

/** Whole credits, or one decimal while the number is small. */
export function roundCredits(credits: number): number {
  return Math.abs(credits) < 10
    ? Math.round(credits * 10) / 10
    : Math.round(credits);
}

export function sumDays(days: readonly CreditDay[]): CreditSpend {
  const totals: CreditSpend = {
    agent: 0,
    cookieBot: 0,
    cloudBrowser: 0,
    recipes: 0,
    cloudProfiles: 0,
  };
  for (const day of days)
    for (const kind of CREDIT_KINDS) totals[kind] += day[kind];
  return totals;
}

/** What a day cost, of the kinds that show. */
export function dayTotal(
  day: CreditSpend,
  hidden: ReadonlySet<CreditKind>,
): number {
  return CREDIT_KINDS.reduce(
    (sum, kind) => sum + (hidden.has(kind) ? 0 : day[kind]),
    0,
  );
}

/** What one ring of the daily chart is worth: a round number that keeps the largest day within `most` rings. */
export function ringWorth(max: number, most: number): number {
  if (!(max > 0) || !(most > 0)) return 1;
  const rough = max / most;
  const power = 10 ** Math.floor(Math.log10(rough));
  const unit = [1, 2, 5].find((n) => n * power >= rough * (1 - 1e-9)) ?? 10;
  // Tenths as a product carry an error in the last place.
  return Number((unit * power).toPrecision(1));
}

/** Whole rings for each part, so that they add up to the rings of the sum. A sum that is not zero has one ring or more. */
export function ringsByPart(parts: readonly number[], worth: number): number[] {
  const sum = parts.reduce((total, part) => total + part, 0);
  const all = sum > 0 ? Math.max(1, Math.round(sum / worth)) : 0;
  let spent = 0;
  let given = 0;
  return parts.map((part) => {
    spent += part;
    const upTo = sum > 0 ? Math.round((spent / sum) * all) : 0;
    const rings = upTo - given;
    given = upTo;
    return rings;
  });
}

/** The place of each item once sorted by value; ties keep their order. */
export function rankOf(values: readonly number[]): number[] {
  const order = values
    .map((_, index) => index)
    .sort((a, b) => values[b] - values[a] || a - b);
  const ranks = new Array<number>(values.length);
  order.forEach((index, rank) => {
    ranks[index] = rank;
  });
  return ranks;
}
