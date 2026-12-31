import { invoke } from "@tauri-apps/api/core";
import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import { useTeamRights } from "@/hooks/use-team-rights";
import type { BrowserProfile } from "@/types";
import { countOf, REST_MS, restsAt, stillTrue } from "./plan";
import type { GroupSuggestion } from "./types";

/** Fewer profiles than this are not worth a line. */
const FEWEST = 5;
/** The page is quiet for this long before the line is worked out. */
const QUIET_MS = 6000;
/** It is worked out again after a change, but not more often than this. */
const AGAIN_MS = 10 * 60 * 1000;
/** Kept on this device only. */
const REST_KEY = "donut.groupSuggestions";

function remembered(): string | null {
  try {
    return window.localStorage.getItem(REST_KEY);
  } catch {
    return null;
  }
}

function remember(value: string): void {
  try {
    window.localStorage.setItem(REST_KEY, value);
  } catch {
    // Without storage the line comes back after a restart.
  }
}

export function useGroupSuggestions(
  profiles: readonly BrowserProfile[],
  groups: readonly { id: string }[],
  runningProfiles: ReadonlySet<string>,
) {
  const rights = useTeamRights();
  const [answer, setAnswer] = useState<GroupSuggestion[] | null>(null);
  const [rests, setRests] = useState(() => restsAt(remembered(), Date.now()));

  // A profile that runs keeps its group until it stops.
  const free = useMemo(
    () =>
      new Set(
        profiles
          .filter(
            (one) =>
              !one.group_id &&
              !runningProfiles.has(one.id) &&
              rights.may("edit", one),
          )
          .map((one) => one.id),
      ),
    [profiles, runningProfiles, rights],
  );
  const groupIds = useMemo(
    () => new Set(groups.map((one) => one.id)),
    [groups],
  );
  const suggestions = useMemo(
    () => stillTrue(answer ?? [], free, groupIds),
    [answer, free, groupIds],
  );

  const asked = useRef(0);
  const load = useCallback(async () => {
    asked.current = Date.now();
    setAnswer(await invoke<GroupSuggestion[]>("suggest_groups"));
  }, []);

  // What a new answer could differ by, without the profiles that run.
  const state = useMemo(
    () =>
      [
        ...profiles
          .filter((one) => !one.group_id)
          .map((one) => `${one.id}${one.name}${(one.tags ?? []).join()}`),
        ...groupIds,
      ].join("\n"),
    [profiles, groupIds],
  );
  const worth = !rests && free.size >= FEWEST;
  // biome-ignore lint/correctness/useExhaustiveDependencies: a change of the profiles or groups asks again
  useEffect(() => {
    if (!worth) return;
    const since = Date.now() - asked.current;
    const timer = window.setTimeout(
      () => {
        load().catch((error: unknown) => {
          console.error("Failed to suggest groups:", error);
        });
      },
      Math.max(QUIET_MS, AGAIN_MS - since),
    );
    return () => window.clearTimeout(timer);
  }, [worth, state, load]);

  const rest = useCallback((forGood: boolean) => {
    remember(forGood ? "never" : String(Date.now() + REST_MS));
    setRests(true);
  }, []);

  const count = countOf(suggestions);
  return {
    suggestions,
    count,
    /** Whether the line shows. */
    offered: worth && count >= FEWEST,
    load,
    rest,
  };
}
