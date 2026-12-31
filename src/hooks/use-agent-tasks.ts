import { listen } from "@tauri-apps/api/event";
import { useCallback, useEffect, useRef, useState } from "react";
import { useCredits } from "@/hooks/use-credits";
import {
  type AgentBatch,
  type AgentRoutine,
  type AgentStep,
  agentBalance,
  appendStep,
  getAgentCredits,
  getAgentTaskSteps,
  listAgentBatches,
  listAgentRoutines,
  ROUTINES_CHANGED,
  upsertBatch,
  withHeard,
} from "@/lib/agent-tasks";
import type { CreditBalance } from "@/lib/credits";
import { hasAgentAccess } from "@/lib/entitlements";
import type { CloudUser } from "@/types";

/**
 * Whether the agent can work here: every signed-in account has it, and
 * credits limit it. Signed out, nothing is asked of the cloud.
 */
export interface AgentAvailability {
  entitled: boolean;
}

export function useAgentAvailability(
  cloudUser: CloudUser | null,
): AgentAvailability {
  return { entitled: hasAgentAccess(cloudUser) };
}

/** Every run this session, newest first, live. */
export function useAgentBatches(enabled: boolean) {
  const [batches, setBatches] = useState<AgentBatch[]>([]);
  const [loaded, setLoaded] = useState(false);

  useEffect(() => {
    if (!enabled) return;
    let cancelled = false;
    let heard = new Map<string, AgentBatch>();
    const read = () => {
      const since = new Map<string, AgentBatch>();
      heard = since;
      listAgentBatches()
        .then((list) => {
          // A later read has the newer list.
          if (!cancelled && heard === since) setBatches(withHeard(list, since));
        })
        .catch((error: unknown) => {
          console.warn("Failed to list agent runs:", error);
        })
        .finally(() => {
          if (!cancelled) setLoaded(true);
        });
    };
    const unlisten = listen<AgentBatch>("agent-batch", (event) => {
      heard.set(event.payload.id, event.payload);
      setBatches((current) => upsertBatch(current, event.payload));
    });
    // Another device deleted a run.
    const offList = listen("agent-chats-changed", read);
    // A run that ends before the app listens would look busy for ever.
    void Promise.allSettled([unlisten, offList]).then(() => {
      if (!cancelled) read();
    });
    return () => {
      cancelled = true;
      for (const listening of [unlisten, offList]) {
        void listening.then((off) => {
          off();
        });
      }
    };
  }, [enabled]);

  const forget = useCallback((batchId: string) => {
    setBatches((current) => current.filter((batch) => batch.id !== batchId));
  }, []);

  return { batches, loaded, forget, adopt: setBatches };
}

/** The routine library, read again when a routine changes anywhere. */
export function useAgentRoutines(enabled: boolean) {
  const [routines, setRoutines] = useState<AgentRoutine[]>([]);
  const [loaded, setLoaded] = useState(false);
  const [error, setError] = useState<unknown>(null);

  const reload = useCallback(() => {
    listAgentRoutines()
      .then((list) => {
        setRoutines(list);
        setError(null);
      })
      .catch((loadError: unknown) => {
        setError(loadError);
      })
      .finally(() => {
        setLoaded(true);
      });
  }, []);

  useEffect(() => {
    if (!enabled) return;
    reload();
    const unlisten = listen(ROUTINES_CHANGED, reload);
    return () => {
      void unlisten.then((off) => {
        off();
      });
    };
  }, [enabled, reload]);

  return { routines, loaded, error, adopt: setRoutines };
}

/**
 * The balance the agent spends from. A cloud without the credit routes, or
 * one that does not answer them, is asked over the agent's own route, again
 * each time a run or a chat turn finishes.
 */
export function useAgentBalance(
  enabled: boolean,
  batches: AgentBatch[],
  chatTurnsEnded = 0,
): CreditBalance | null {
  const { balance, supported, error } = useCredits(enabled);
  const [own, setOwn] = useState<CreditBalance | null>(null);
  const finished =
    batches.filter((batch) => batch.finished).length + chatTurnsEnded;
  const ask = enabled && (supported === false || (error !== null && !balance));

  useEffect(() => {
    // Read again each time another run finishes.
    if (!ask || finished < 0) return;
    let cancelled = false;
    getAgentCredits()
      .then((value) => {
        if (!cancelled) setOwn(value ? agentBalance(value) : null);
      })
      .catch((reason: unknown) => {
        console.warn("Failed to read agent credits:", reason);
      });
    return () => {
      cancelled = true;
    };
  }, [ask, finished]);

  return balance ?? own;
}

/** The full step stream of one task, live. */
export function useTaskSteps(
  batchId: string | null,
  profileId: string | null,
  taskId: string | null,
) {
  const [steps, setSteps] = useState<AgentStep[]>([]);
  const key = useRef("");

  useEffect(() => {
    setSteps([]);
    if (!batchId || !profileId || !taskId) return;
    const current = `${batchId}:${profileId}:${taskId}`;
    key.current = current;
    let cancelled = false;
    const unlisten = listen<{
      batchId: string;
      profileId: string;
      taskId: string;
      step: AgentStep;
    }>("agent-step", (event) => {
      const { payload } = event;
      if (payload.taskId !== taskId || payload.profileId !== profileId) {
        return;
      }
      setSteps((known) => appendStep(known, payload.step));
    });
    getAgentTaskSteps(batchId, profileId)
      .then((loaded) => {
        if (cancelled || key.current !== current) return;
        setSteps((streamed) =>
          streamed.reduce((all, step) => appendStep(all, step), loaded),
        );
      })
      .catch((error: unknown) => {
        console.warn("Failed to read agent steps:", error);
      });
    return () => {
      cancelled = true;
      void unlisten.then((off) => {
        off();
      });
    };
  }, [batchId, profileId, taskId]);

  return steps;
}
