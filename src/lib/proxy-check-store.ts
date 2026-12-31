import { invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import {
  useCallback,
  useEffect,
  useMemo,
  useRef,
  useSyncExternalStore,
} from "react";
import {
  type CheckFacts,
  checkFacts,
  keepSameFacts,
  throttledSubscribe,
} from "@/lib/entity-checks";
import type { ProxyCheckResult, StoredProxy } from "@/types";

/**
 * One receipt per stored proxy, shared by every button that shows it.
 *
 * The profile table renders a check button per row, so two profiles on the
 * same proxy are two buttons. A check run from one row is a fact about the
 * proxy, not the row, and the other row must show it too. The backend cache
 * is read on mount and again when the backend saves a check it ran itself.
 */
export interface ProxyCheckEntry {
  /** The route the receipt and the in-flight check belong to. */
  routeKey: string;
  result: ProxyCheckResult | null;
  checking: boolean;
  /** Translated failure text from the last check on this route. */
  failure: string | null;
}

const IDLE: ProxyCheckEntry = {
  routeKey: "",
  result: null,
  checking: false,
  failure: null,
};

const entries = new Map<string, ProxyCheckEntry>();
const listeners = new Map<string, Set<() => void>>();
/** Told about every receipt; `version` counts them. */
const anyListeners = new Set<() => void>();
let version = 0;
/** Cache reads in flight, keyed by route, so N rows cost one invoke. */
const cacheReads = new Map<string, Promise<void>>();
/** The route each proxy was last shown with, where a saved check goes. */
const routes = new Map<string, string>();
/** Checks saved per proxy; only the read after the newest one publishes. */
const savedChecks = new Map<string, number>();
let watchingSaves = false;

/**
 * A check the backend saved (the API, an agent, a launch): read its receipt
 * again. A check this store runs publishes its own result.
 */
function onCheckSaved(proxyId: string) {
  const routeKey = routes.get(proxyId);
  if (!routeKey || entries.get(proxyId)?.checking) return;
  const saved = nextSave(proxyId);
  invoke<ProxyCheckResult | null>("get_cached_proxy_check", { proxyId })
    .then((result) => {
      const current = entries.get(proxyId);
      if (savedChecks.get(proxyId) !== saved || current?.checking) return;
      // A failed receipt keeps the words of the failure this store saw.
      const failure =
        !result?.is_valid && current?.routeKey === routeKey
          ? current.failure
          : null;
      publish(proxyId, { routeKey, result, checking: false, failure });
    })
    .catch(() => {});
}

/** Counts a saved check; reads of the receipt from before it are dropped. */
function nextSave(proxyId: string): number {
  const saved = (savedChecks.get(proxyId) ?? 0) + 1;
  savedChecks.set(proxyId, saved);
  return saved;
}

function watchSavedChecks() {
  if (watchingSaves) return;
  watchingSaves = true;
  listen<string>("proxy-check-saved", (event) =>
    onCheckSaved(event.payload),
  ).catch(() => {
    watchingSaves = false;
  });
}

/** Credentials and the endpoint decide whether an old receipt still applies. */
export function proxyRouteKey(proxy: StoredProxy): string {
  return JSON.stringify([proxy.id, proxy.proxy_settings]);
}

function publish(proxyId: string, next: ProxyCheckEntry) {
  entries.set(proxyId, next);
  version += 1;
  for (const listener of listeners.get(proxyId) ?? []) listener();
  for (const listener of anyListeners) listener();
}

function subscribeAny(listener: () => void) {
  watchSavedChecks();
  anyListeners.add(listener);
  return () => {
    anyListeners.delete(listener);
  };
}

const readVersion = () => version;

/** Proxy id to the ISO code of the exit its last good check found. */
function exitCountries(
  proxies: readonly StoredProxy[],
  _version: number,
): ReadonlyMap<string, string> {
  const countries = new Map<string, string>();
  for (const proxy of proxies) {
    const entry = entries.get(proxy.id);
    const checked =
      entry?.routeKey === proxyRouteKey(proxy) && entry.result?.is_valid
        ? entry.result.country_code
        : undefined;
    const code = checked ?? proxy.geo_country;
    if (code) countries.set(proxy.id, code.toUpperCase());
  }
  return countries;
}

/** Each receipt read on load publishes alone; the page hears a few. */
const subscribeCountries = throttledSubscribe(subscribeAny, 1000);

function sameCountries(
  a: ReadonlyMap<string, string>,
  b: ReadonlyMap<string, string>,
) {
  if (a.size !== b.size) return false;
  for (const [id, code] of b) if (a.get(id) !== code) return false;
  return true;
}

/**
 * The exit country of every proxy, from its last check; a cloud location
 * proxy names its own. Reads each proxy's cached receipt once. The page
 * holds it, so a new map comes only when a country changed.
 */
export function useProxyCountries(
  proxies: readonly StoredProxy[],
): ReadonlyMap<string, string> {
  const seen = useSyncExternalStore(
    subscribeCountries,
    readVersion,
    readVersion,
  );
  useEffect(() => {
    for (const proxy of proxies)
      void loadCached(proxy.id, proxyRouteKey(proxy));
  }, [proxies]);
  const last = useRef<ReadonlyMap<string, string>>(new Map());
  return useMemo(() => {
    const next = exitCountries(proxies, seen);
    if (!sameCountries(last.current, next)) last.current = next;
    return last.current;
  }, [proxies, seen]);
}

/** The city and address of a proxy's exit, from its last good check. */
export interface ProxyPlace {
  city: string | null;
  ip: string;
}

function exitPlaces(
  proxies: readonly StoredProxy[],
  _version: number,
): ReadonlyMap<string, ProxyPlace> {
  const places = new Map<string, ProxyPlace>();
  for (const proxy of proxies) {
    const entry = entries.get(proxy.id);
    if (entry?.routeKey !== proxyRouteKey(proxy) || !entry.result?.is_valid)
      continue;
    places.set(proxy.id, {
      city: entry.result.city ?? null,
      ip: entry.result.ip,
    });
  }
  return places;
}

/** Where each proxy goes out. `useProxyCountries` reads the receipts. */
export function useProxyPlaces(
  proxies: readonly StoredProxy[],
): ReadonlyMap<string, ProxyPlace> {
  const seen = useSyncExternalStore(
    subscribeCountries,
    readVersion,
    readVersion,
  );
  return useMemo(() => exitPlaces(proxies, seen), [proxies, seen]);
}

/** The last known exit address of one proxy. */
export function useProxyExitIp(proxyId: string | null): string | null {
  return useSyncExternalStore(
    subscribeAny,
    () => exitIpOf(proxyId),
    () => null,
  );
}

function exitIpOf(proxyId: string | null): string | null {
  const result = proxyId ? entries.get(proxyId)?.result : null;
  return result?.is_valid ? result.ip : null;
}

function proxyFacts(
  proxies: readonly StoredProxy[],
  _version: number,
): Map<string, CheckFacts> {
  const facts = new Map<string, CheckFacts>();
  for (const proxy of proxies) {
    const entry = entries.get(proxy.id);
    facts.set(
      proxy.id,
      checkFacts(
        entry?.routeKey === proxyRouteKey(proxy) ? entry.result : null,
      ),
    );
  }
  return facts;
}

/** A bulk check publishes hundreds of results; the filters hear a few. */
const subscribeFacts = throttledSubscribe(subscribeAny, 1000);

/**
 * What the last check of each proxy found, for the table's filters. Reads
 * the saved receipt of every proxy, shown or not.
 */
export function useProxyCheckFacts(
  proxies: readonly StoredProxy[],
): ReadonlyMap<string, CheckFacts> {
  const seen = useSyncExternalStore(subscribeFacts, readVersion, readVersion);
  useEffect(() => {
    for (const proxy of proxies)
      void loadCached(proxy.id, proxyRouteKey(proxy));
  }, [proxies]);
  const last = useRef<ReadonlyMap<string, CheckFacts>>(new Map());
  return useMemo(() => {
    last.current = keepSameFacts(last.current, proxyFacts(proxies, seen));
    return last.current;
  }, [proxies, seen]);
}

function entryFor(proxyId: string, routeKey: string): ProxyCheckEntry {
  const current = entries.get(proxyId) ?? IDLE;
  return current.routeKey === routeKey ? current : { ...IDLE, routeKey };
}

function subscribe(proxyId: string, listener: () => void) {
  watchSavedChecks();
  const set = listeners.get(proxyId) ?? new Set();
  set.add(listener);
  listeners.set(proxyId, set);
  return () => {
    set.delete(listener);
    if (set.size === 0) listeners.delete(proxyId);
  };
}

async function loadCached(proxyId: string, routeKey: string) {
  routes.set(proxyId, routeKey);
  const known = entries.get(proxyId);
  if (known?.routeKey === routeKey) return;
  const pending = cacheReads.get(routeKey);
  if (pending) return pending;
  // The backend keys its cache by the settings it was checked with, so a
  // receipt for a rotated password or a new host never comes back here.
  const read = invoke<ProxyCheckResult | null>("get_cached_proxy_check", {
    proxyId,
  })
    .then((result) => {
      const current = entries.get(proxyId);
      // A check that started while this read was in flight owns the entry.
      if (current?.routeKey === routeKey) return;
      publish(proxyId, { ...IDLE, routeKey, result });
    })
    .catch(() => {
      if (!entries.has(proxyId)) publish(proxyId, { ...IDLE, routeKey });
    })
    .finally(() => {
      cacheReads.delete(routeKey);
    });
  cacheReads.set(routeKey, read);
  return read;
}

/**
 * Run the real check for a proxy and publish the outcome to every subscriber.
 * Resolves with the result, with `null` when a check for this proxy is
 * already running, or rejects with the raw backend error so the caller can
 * translate and announce it; the store keeps the translated text the caller
 * hands back through `failure`.
 */
export async function runProxyCheck(
  proxy: StoredProxy,
  translateFailure: (error: unknown) => string,
): Promise<ProxyCheckResult | null> {
  const routeKey = proxyRouteKey(proxy);
  const before = entryFor(proxy.id, routeKey);
  if (before.checking) return null;
  publish(proxy.id, { ...before, checking: true, failure: null });
  try {
    const result = await invoke<ProxyCheckResult>("check_proxy_validity", {
      proxyId: proxy.id,
      proxySettings: proxy.proxy_settings,
    });
    nextSave(proxy.id);
    publish(proxy.id, { routeKey, result, checking: false, failure: null });
    return result;
  } catch (error) {
    nextSave(proxy.id);
    publish(proxy.id, {
      routeKey,
      result: {
        ip: "",
        timestamp: Math.floor(Date.now() / 1000),
        is_valid: false,
      },
      checking: false,
      failure: translateFailure(error),
    });
    throw error;
  }
}

export function useProxyCheck(proxy: StoredProxy) {
  const routeKey = proxyRouteKey(proxy);
  const proxyId = proxy.id;
  const subscribeToProxy = useCallback(
    (listener: () => void) => subscribe(proxyId, listener),
    [proxyId],
  );
  const getSnapshot = useCallback(
    () => entries.get(proxyId) ?? IDLE,
    [proxyId],
  );
  const raw = useSyncExternalStore(subscribeToProxy, getSnapshot, getSnapshot);
  // A receipt for a different route (rotated password, new host) is stale
  // and reads as "not checked" until the cache for this route is loaded.
  const entry = raw.routeKey === routeKey ? raw : IDLE;

  useEffect(() => {
    void loadCached(proxyId, routeKey);
  }, [proxyId, routeKey]);

  return entry;
}
