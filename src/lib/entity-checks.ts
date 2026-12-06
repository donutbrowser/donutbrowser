import type { TableFilter } from "@/lib/table-tools";
import type { ProxyCheckResult } from "@/types";

/** What the last check of a proxy or VPN said. */
export type CheckOutcome = "ok" | "failed" | "none";

/** The facts a filter can read from an entity's last check. */
export interface CheckFacts {
  outcome: CheckOutcome;
  /** The exit's ISO code, or its country name when the check found no code. */
  country?: string;
  countryName?: string;
  city?: string;
}

const UNCHECKED: CheckFacts = { outcome: "none" };
const FAILED: CheckFacts = { outcome: "failed" };

export function checkFacts(
  result: ProxyCheckResult | null | undefined,
): CheckFacts {
  if (!result) return UNCHECKED;
  // A failed check reached no exit, so it has no place.
  if (!result.is_valid) return FAILED;
  const code = result.country_code?.trim().toUpperCase() || undefined;
  const name = result.country?.trim() || undefined;
  return {
    outcome: "ok",
    country: code ?? name,
    countryName: name ?? code,
    city: result.city?.trim() || undefined,
  };
}

function sameFacts(a: CheckFacts | undefined, b: CheckFacts) {
  return (
    a !== undefined &&
    a.outcome === b.outcome &&
    a.country === b.country &&
    a.countryName === b.countryName &&
    a.city === b.city
  );
}

/**
 * `next`, or `previous` when both hold the same facts: readers keyed on the
 * map run again only for a real change, not for a check that started.
 */
export function keepSameFacts(
  previous: ReadonlyMap<string, CheckFacts>,
  next: ReadonlyMap<string, CheckFacts>,
): ReadonlyMap<string, CheckFacts> {
  if (previous.size !== next.size) return next;
  for (const [id, facts] of next)
    if (!sameFacts(previous.get(id), facts)) return next;
  return previous;
}

/**
 * A store subscription that tells its listener at most once per `ms`, and
 * always after the last change, so a burst of results costs a few renders.
 */
export function throttledSubscribe(
  subscribe: (listener: () => void) => () => void,
  ms: number,
) {
  return (listener: () => void) => {
    let timer: ReturnType<typeof setTimeout> | null = null;
    let last = 0;
    const fire = () => {
      timer = null;
      last = Date.now();
      listener();
    };
    const stop = subscribe(() => {
      if (timer) return;
      const wait = last + ms - Date.now();
      if (wait <= 0) fire();
      else timer = setTimeout(fire, wait);
    });
    return () => {
      stop();
      if (timer) clearTimeout(timer);
    };
  };
}

export interface CheckFilterLabels {
  status: string;
  ok: string;
  failed: string;
  none: string;
  country: string;
  city: string;
  usage: string;
  inUse: string;
  unused: string;
}

const byLabel = (a: { label: string }, b: { label: string }) =>
  a.label.localeCompare(b.label);

/**
 * Filters on what the last check found (works, fails, not checked, country,
 * city) and on whether a profile uses the entry. A place filter with no
 * value yet is left out.
 */
export function checkFilters<T extends { id: string }>(
  rows: readonly T[],
  facts: ReadonlyMap<string, CheckFacts>,
  inUse: (row: T) => boolean,
  labels: CheckFilterLabels,
): TableFilter<T>[] {
  const factsOf = (row: T) => facts.get(row.id) ?? UNCHECKED;
  const countries = new Map<string, string>();
  const cities = new Set<string>();
  for (const row of rows) {
    const { country, countryName, city } = factsOf(row);
    if (country) countries.set(country, countryName ?? country);
    if (city) cities.add(city);
  }
  const filters: TableFilter<T>[] = [
    {
      id: "check",
      label: labels.status,
      value: (row) => factsOf(row).outcome,
      options: [
        { value: "ok", label: labels.ok },
        { value: "failed", label: labels.failed },
        { value: "none", label: labels.none },
      ],
    },
  ];
  if (countries.size > 0)
    filters.push({
      id: "country",
      label: labels.country,
      value: (row) => factsOf(row).country ?? "",
      options: [...countries]
        .map(([value, label]) => ({ value, label }))
        .sort(byLabel),
    });
  if (cities.size > 0)
    filters.push({
      id: "city",
      label: labels.city,
      value: (row) => factsOf(row).city ?? "",
      options: [...cities]
        .map((city) => ({ value: city, label: city }))
        .sort(byLabel),
    });
  filters.push({
    id: "usage",
    label: labels.usage,
    value: (row) => (inUse(row) ? "used" : "unused"),
    options: [
      { value: "used", label: labels.inUse },
      { value: "unused", label: labels.unused },
    ],
  });
  return filters;
}

export interface BulkCheckTally {
  done: number;
  passed: number;
  failed: number;
}

/**
 * Checks `items` `concurrency` at a time. `check` resolves true when the item
 * works, false when it fails, and null when it was not checked (a check of it
 * was already running); a throw counts as a failure. Resolves when every item
 * is done, or at once when `signal` aborts: checks already running then end
 * on their own and are not counted.
 */
export function runBulkChecks<T>(
  items: readonly T[],
  check: (item: T) => Promise<boolean | null>,
  {
    concurrency,
    signal,
    onProgress,
  }: {
    concurrency: number;
    signal?: AbortSignal;
    onProgress?: (tally: BulkCheckTally) => void;
  },
): Promise<BulkCheckTally> {
  const tally: BulkCheckTally = { done: 0, passed: 0, failed: 0 };
  let next = 0;
  const worker = async () => {
    while (next < items.length && !signal?.aborted) {
      const item = items[next++];
      let works: boolean | null;
      try {
        works = await check(item);
      } catch {
        works = false;
      }
      if (signal?.aborted) return;
      tally.done += 1;
      if (works === true) tally.passed += 1;
      else if (works === false) tally.failed += 1;
      onProgress?.({ ...tally });
    }
  };
  const finished = Promise.all(
    Array.from({ length: Math.min(concurrency, items.length) }, worker),
  ).then(() => ({ ...tally }));
  if (!signal) return finished;
  const stopped = new Promise<BulkCheckTally>((resolve) => {
    if (signal.aborted) resolve({ ...tally });
    signal.addEventListener("abort", () => resolve({ ...tally }), {
      once: true,
    });
  });
  return Promise.race([finished, stopped]);
}
