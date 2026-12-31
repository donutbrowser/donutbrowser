import { listen } from "@tauri-apps/api/event";
import { useCallback, useEffect, useRef, useState } from "react";
import { useTranslation } from "react-i18next";
import {
  type AgentWait,
  INBOX_EVENTS,
  listAgentInbox,
  newWaits,
} from "@/lib/agent-inbox";
import { notifySystem } from "@/lib/system-notify";
import { playUiSound } from "@/lib/ui-sounds";

/** Waits are read again this long after the last change, at most. */
const SETTLE_MS = 150;

/** The words of a wait: the question, or the change a chat asks to make. */
export function useWaitWords() {
  const { t } = useTranslation();
  return useCallback(
    (wait: AgentWait) =>
      wait.kind === "change"
        ? t(`agent.inbox.changes.${wait.text}`, { name: wait.subject ?? "" })
        : wait.text,
    [t],
  );
}

/**
 * Everything that waits for the person, live. With `notify`, each new wait
 * plays a sound and posts one system notification; the page shows it in
 * `AgentAlerts`.
 */
export function useAgentInbox({
  enabled,
  notify = false,
  nameOf,
}: {
  enabled: boolean;
  notify?: boolean;
  nameOf?: (profileId: string) => string;
}) {
  const { t } = useTranslation();
  const words = useWaitWords();
  const [waits, setWaits] = useState<AgentWait[]>([]);
  const [loaded, setLoaded] = useState(false);
  const seen = useRef(new Set<string>());
  const latest = useRef({ t, words, nameOf, notify });
  latest.current = { t, words, nameOf, notify };

  const announce = useCallback((fresh: AgentWait[]) => {
    const { t: translate, words: say, nameOf: name } = latest.current;
    if (fresh.length === 0) return;
    playUiSound("attention");
    for (const wait of fresh) {
      const title = translate(
        wait.kind === "change"
          ? "agent.inbox.notifyChange"
          : "agent.inbox.notifyQuestion",
        { name: name?.(wait.profileId) ?? wait.title },
      );
      void notifySystem({ title, body: say(wait), opens: "attention" });
    }
  }, []);

  useEffect(() => {
    if (!enabled) {
      setWaits([]);
      setLoaded(false);
      return;
    }
    let disposed = false;
    let timer: number | null = null;
    const read = () => {
      timer = null;
      listAgentInbox()
        .then((next) => {
          if (disposed) return;
          const fresh = newWaits(seen.current, next);
          seen.current = new Set(next.map((wait) => wait.key));
          setWaits(next);
          setLoaded(true);
          if (latest.current.notify) announce(fresh);
        })
        .catch((error: unknown) => {
          console.warn("Failed to read the agent inbox:", error);
        });
    };
    const soon = () => {
      if (timer === null) timer = window.setTimeout(read, SETTLE_MS);
    };
    const unlisten = INBOX_EVENTS.map((name) => listen(name, soon));
    void Promise.allSettled(unlisten).then(() => {
      if (!disposed) read();
    });
    return () => {
      disposed = true;
      if (timer !== null) window.clearTimeout(timer);
      for (const off of unlisten) {
        void off.then((stop) => {
          stop();
        });
      }
    };
  }, [enabled, announce]);

  return { waits, loaded };
}
