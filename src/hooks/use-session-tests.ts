import { listen } from "@tauri-apps/api/event";
import { useCallback, useEffect, useRef, useState } from "react";
import {
  isActive,
  type Scenario,
  SESSION_TESTS_CHANGED,
  type SessionRun,
  type SessionSettings,
  type SessionStats,
  type SessionTask,
  sessionTestsApi,
} from "@/lib/session-tests";

/** A change event arrives for every profile a job moves; reads coalesce. */
const RELOAD_DELAY_MS = 250;
/** Running jobs advance between events too (a step's duration ticks). */
const LIVE_POLL_MS = 3000;

export interface SessionTestsState {
  tasks: SessionTask[];
  scenarios: Scenario[];
  runs: SessionRun[];
  stats: SessionStats | null;
  settings: SessionSettings | null;
  loading: boolean;
  error: unknown;
}

const INITIAL: SessionTestsState = {
  tasks: [],
  scenarios: [],
  runs: [],
  stats: null,
  settings: null,
  loading: true,
  error: null,
};

/** Calls `onChange` (coalesced) whenever the backend reports a change. */
function useChangeEvents(enabled: boolean, onChange: () => void) {
  const latest = useRef(onChange);
  latest.current = onChange;
  useEffect(() => {
    if (!enabled) return;
    let timer: ReturnType<typeof setTimeout> | null = null;
    let off: (() => void) | null = null;
    let cancelled = false;
    void listen(SESSION_TESTS_CHANGED, () => {
      if (timer) return;
      timer = setTimeout(() => {
        timer = null;
        latest.current();
      }, RELOAD_DELAY_MS);
    }).then((unlisten) => {
      if (cancelled) unlisten();
      else off = unlisten;
    });
    return () => {
      cancelled = true;
      off?.();
      if (timer) clearTimeout(timer);
    };
  }, [enabled]);
}

export function useSessionTests(enabled: boolean) {
  const [state, setState] = useState<SessionTestsState>(INITIAL);

  const reload = useCallback(async () => {
    try {
      const [tasks, scenarios, runs, stats, settings] = await Promise.all([
        sessionTestsApi.listTasks(),
        sessionTestsApi.listScenarios(),
        sessionTestsApi.listRuns(),
        sessionTestsApi.stats(),
        sessionTestsApi.settings(),
      ]);
      setState({
        tasks,
        scenarios,
        runs,
        stats,
        settings,
        loading: false,
        error: null,
      });
    } catch (error) {
      setState((prev) => ({ ...prev, loading: false, error }));
    }
  }, []);

  useEffect(() => {
    if (enabled) void reload();
  }, [enabled, reload]);
  useChangeEvents(enabled, () => void reload());

  const live = state.runs.some((run) => isActive(run.status));
  useEffect(() => {
    if (!enabled || !live) return;
    const timer = setInterval(() => void reload(), LIVE_POLL_MS);
    return () => clearInterval(timer);
  }, [enabled, live, reload]);

  return { ...state, reload };
}

/** Whether any Cookie Bot job is queued or running, for the rail. */
export function useSessionTestsBusy(): boolean {
  const [busy, setBusy] = useState(false);
  const read = useCallback(async () => {
    try {
      const stats = await sessionTestsApi.stats();
      setBusy(stats.running_jobs + stats.queued_jobs > 0);
    } catch {
      setBusy(false);
    }
  }, []);
  useEffect(() => {
    void read();
  }, [read]);
  useChangeEvents(true, () => void read());
  return busy;
}
