import { invoke } from "@tauri-apps/api/core";
import { useCallback, useMemo, useRef, useSyncExternalStore } from "react";
import {
  type CheckFacts,
  checkFacts,
  keepSameFacts,
  throttledSubscribe,
} from "@/lib/entity-checks";
import type { ProxyCheckResult, VpnConfig } from "@/types";

/**
 * The last check of each VPN this session, shared by its row and the bulk
 * check, so a row that remounts keeps it.
 */
export interface VpnCheckEntry {
  /** The config the result belongs to; any other config shows no result. */
  routeKey: string;
  checking: boolean;
  result: ProxyCheckResult | null;
}

const IDLE: VpnCheckEntry = { routeKey: "", checking: false, result: null };

const entries = new Map<string, VpnCheckEntry>();
const listeners = new Set<() => void>();
let version = 0;

/** An edit, a synced download or an API update bumps `updated_at`, so a
 * result from before it no longer describes the tunnel. */
function vpnRouteKey(vpn: VpnConfig): string {
  return JSON.stringify([
    vpn.id,
    vpn.vpn_type,
    vpn.updated_at ?? null,
    vpn.config_data,
  ]);
}

function publish(vpnId: string, entry: VpnCheckEntry) {
  entries.set(vpnId, entry);
  version += 1;
  for (const listener of listeners) listener();
}

function subscribe(listener: () => void) {
  listeners.add(listener);
  return () => {
    listeners.delete(listener);
  };
}

function current(vpn: VpnConfig): VpnCheckEntry {
  const routeKey = vpnRouteKey(vpn);
  const entry = entries.get(vpn.id);
  return entry?.routeKey === routeKey ? entry : { ...IDLE, routeKey };
}

export function useVpnCheck(vpn: VpnConfig): VpnCheckEntry {
  const vpnId = vpn.id;
  const routeKey = vpnRouteKey(vpn);
  const getSnapshot = useCallback(() => entries.get(vpnId) ?? IDLE, [vpnId]);
  const raw = useSyncExternalStore(subscribe, getSnapshot, getSnapshot);
  return raw.routeKey === routeKey ? raw : IDLE;
}

/**
 * Check a VPN and publish the outcome. Resolves with the result, with `null`
 * when a check of it is already running, or rejects with the backend error
 * after it saved a failed result.
 */
export async function runVpnCheck(
  vpn: VpnConfig,
): Promise<ProxyCheckResult | null> {
  const before = current(vpn);
  if (before.checking) return null;
  const { routeKey } = before;
  publish(vpn.id, { ...before, checking: true });
  try {
    const result = await invoke<ProxyCheckResult>("check_vpn_validity", {
      vpnId: vpn.id,
    });
    publish(vpn.id, { routeKey, checking: false, result });
    return result;
  } catch (error) {
    publish(vpn.id, {
      routeKey,
      checking: false,
      result: {
        ip: "",
        timestamp: Math.floor(Date.now() / 1000),
        is_valid: false,
      },
    });
    throw error;
  }
}

const subscribeFacts = throttledSubscribe(subscribe, 1000);
const readVersion = () => version;

function vpnFacts(
  vpns: readonly VpnConfig[],
  _version: number,
): Map<string, CheckFacts> {
  const facts = new Map<string, CheckFacts>();
  for (const vpn of vpns) facts.set(vpn.id, checkFacts(current(vpn).result));
  return facts;
}

/** What the last check of each VPN found, for the table's filters. */
export function useVpnCheckFacts(
  vpns: readonly VpnConfig[],
): ReadonlyMap<string, CheckFacts> {
  const seen = useSyncExternalStore(subscribeFacts, readVersion, readVersion);
  const last = useRef<ReadonlyMap<string, CheckFacts>>(new Map());
  return useMemo(() => {
    last.current = keepSameFacts(last.current, vpnFacts(vpns, seen));
    return last.current;
  }, [vpns, seen]);
}
