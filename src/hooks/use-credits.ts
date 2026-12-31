import { listen } from "@tauri-apps/api/event";
import { openUrl } from "@tauri-apps/plugin-opener";
import { useEffect, useId, useSyncExternalStore } from "react";
import i18n from "@/i18n";
import {
  BUY_CREDITS_URL,
  boughtCredits,
  CREDITS_CHANGED,
  type CreditBalance,
  getCredits,
  roundCredits,
} from "@/lib/credits";
import { isSessionOver, onRemoteSessionState } from "@/lib/remote-sessions";
import { showSuccessToast } from "@/lib/toast-utils";

/**
 * One shared read of the account's credits: the agent page, Cookie Bot and
 * the account page show the same balance. It is read again when a task or a
 * cloud session ends, when the window comes back, and for a while after the
 * person went to buy credits.
 */
export interface CreditsState {
  balance: CreditBalance | null;
  /** False for a cloud without credit routes, null before the first answer. */
  supported: boolean | null;
  error: unknown;
  /** Counts up when bought credits arrive while the app looks. */
  purchases: number;
}

const EMPTY: CreditsState = {
  balance: null,
  supported: null,
  error: null,
  purchases: 0,
};

/** Several tasks that end together cause one read. */
const SETTLE_MS = 600;
/** A window that comes back reads at most this often. */
const FOCUS_EVERY_MS = 30_000;
/** After "Buy credits": how long a return to the app still looks for them. */
const PURCHASE_WINDOW_MS = 30 * 60_000;
const PURCHASE_POLL_MS = 4_000;
const PURCHASE_POLLS = 15;

const listeners = new Set<() => void>();
const wishes = new Map<string, boolean>();
let state = EMPTY;
let enabled = false;
let token = 0;
let readAt = 0;
let settle = 0;
let poll = 0;
let buyingUntil = 0;
let detach: (() => void) | null = null;

function emit(next: Partial<CreditsState>) {
  state = { ...state, ...next };
  for (const listener of listeners) listener();
}

function purchased(before: CreditBalance | null, after: CreditBalance) {
  if (!before) return;
  const more = boughtCredits(after) - boughtCredits(before);
  if (more <= 0) return;
  // Bought credits only grow by a purchase or a refund; both are good news.
  buyingUntil = 0;
  window.clearTimeout(poll);
  emit({ purchases: state.purchases + 1 });
  const count = roundCredits(more);
  const n = new Intl.NumberFormat(i18n.language).format(count);
  showSuccessToast(i18n.t("credits.added", { n, count }));
}

async function load() {
  const mine = ++token;
  readAt = Date.now();
  try {
    const balance = await getCredits();
    if (mine !== token || !enabled) return;
    const before = state.balance;
    emit({ balance, supported: balance !== null, error: null });
    if (balance) purchased(before, balance);
  } catch (error) {
    if (mine !== token || !enabled) return;
    console.warn("Failed to read the credits:", error);
    emit({ error });
  }
}

export function refreshCredits() {
  if (!enabled) return;
  window.clearTimeout(settle);
  settle = window.setTimeout(() => void load(), SETTLE_MS);
}

function pollForPurchase(left: number) {
  window.clearTimeout(poll);
  if (left <= 0 || Date.now() > buyingUntil || document.hidden) return;
  void load();
  poll = window.setTimeout(() => {
    pollForPurchase(left - 1);
  }, PURCHASE_POLL_MS);
}

function onReturn() {
  if (!enabled || document.hidden) return;
  if (Date.now() < buyingUntil) pollForPurchase(PURCHASE_POLLS);
  else if (Date.now() - readAt > FOCUS_EVERY_MS) refreshCredits();
}

/** Opens the website at the purchase and looks for the credits on return. */
export function buyCredits() {
  buyingUntil = Date.now() + PURCHASE_WINDOW_MS;
  openUrl(BUY_CREDITS_URL).catch((error: unknown) => {
    console.error("Failed to open the purchase page:", error);
  });
}

function attach(): () => void {
  let live = true;
  const offs: (() => void)[] = [];
  const keep = (promise: Promise<() => void>) => {
    void promise.then((off) => {
      if (live) offs.push(off);
      else off();
    });
  };
  keep(listen(CREDITS_CHANGED, refreshCredits));
  keep(listen("cloud-auth-changed", refreshCredits));
  keep(
    onRemoteSessionState((session) => {
      if (isSessionOver(session)) refreshCredits();
    }),
  );
  window.addEventListener("focus", onReturn);
  document.addEventListener("visibilitychange", onReturn);
  return () => {
    live = false;
    for (const off of offs) off();
    window.removeEventListener("focus", onReturn);
    document.removeEventListener("visibilitychange", onReturn);
  };
}

let applying = false;
/** A consumer that registers again is not a moment without consumers. */
function applyWishes() {
  if (applying) return;
  applying = true;
  queueMicrotask(() => {
    applying = false;
    const next = [...wishes.values()].some(Boolean);
    if (next === enabled) return;
    enabled = next;
    if (enabled) {
      detach = attach();
      void load();
      return;
    }
    token += 1;
    window.clearTimeout(settle);
    window.clearTimeout(poll);
    detach?.();
    detach = null;
    emit(EMPTY);
  });
}

function subscribe(listener: () => void) {
  listeners.add(listener);
  return () => {
    listeners.delete(listener);
  };
}

const getSnapshot = () => state;

/** `signedIn` false asks nothing of the cloud. */
export function useCredits(signedIn: boolean): CreditsState {
  const id = useId();
  useEffect(() => {
    wishes.set(id, signedIn);
    applyWishes();
    return () => {
      wishes.delete(id);
      applyWishes();
    };
  }, [id, signedIn]);
  return useSyncExternalStore(subscribe, getSnapshot, getSnapshot);
}
