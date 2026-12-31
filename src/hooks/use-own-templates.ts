import { listen } from "@tauri-apps/api/event";
import { useCallback, useEffect, useState } from "react";
import type { OwnTemplates } from "@/lib/agent-templates-own";
import {
  listOwnTemplates,
  OWN_TEMPLATES_CHANGED,
} from "@/lib/agent-templates-store";

const NONE: OwnTemplates = { templates: [], canShare: false };

/** The person's own templates and the team's, read again when one changes. */
export function useOwnTemplates() {
  const [own, setOwn] = useState<OwnTemplates>(NONE);
  const [error, setError] = useState<unknown>(null);

  const reload = useCallback(() => {
    listOwnTemplates()
      .then((next) => {
        setOwn(next);
        setError(null);
      })
      .catch((loadError: unknown) => {
        setError(loadError);
      });
  }, []);

  useEffect(() => {
    reload();
    const unlisten = listen(OWN_TEMPLATES_CHANGED, reload);
    return () => {
      void unlisten.then((off) => {
        off();
      });
    };
  }, [reload]);

  return { ...own, error, reload };
}
