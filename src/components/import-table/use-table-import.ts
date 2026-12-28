import { invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import { open, save } from "@tauri-apps/plugin-dialog";
import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import { useTranslation } from "react-i18next";
import { toast } from "sonner";
import { translateBackendError } from "@/lib/backend-errors";
import { notifySystem } from "@/lib/system-notify";

/** What a column can hold, in the order the sample table has them. */
export const TABLE_FIELDS = [
  "name",
  "proxy",
  "cookies",
  "totp",
  "group",
  "tags",
  "note",
  "externalId",
] as const;
export type TableField = (typeof TABLE_FIELDS)[number];
export type TableColumns = Record<TableField, number | null>;

interface Linked {
  label: string;
  isNew: boolean;
}

export interface TableRowPreview {
  row: number;
  name: string;
  outcome: "create" | "skip" | "fail";
  error: string | null;
  proxy: Linked | null;
  group: Linked | null;
  cookies: { count: number; leftOut: number } | null;
  hasTotp: boolean;
  tags: string[];
  note: string | null;
  externalId: string | null;
}

export interface TablePreview {
  tableId: string;
  hasHeader: boolean;
  columns: TableColumns;
  titles: (string | null)[];
  rows: TableRowPreview[];
}

export interface TableRowResult {
  row: number;
  name: string;
  status: "created" | "skipped" | "failed" | "cancelled";
  error: string | null;
}

interface TableSettings {
  hasHeader: boolean | null;
  columns: TableColumns | null;
  cookieSite: string;
}

type TableSource =
  { kind: "file"; path: string } | { kind: "text"; text: string };

type Step = "source" | "review" | "import";

const FIRST_LOOK: TableSettings = {
  hasHeader: null,
  columns: null,
  cookieSite: "",
};
/** How long the site field waits for the next letter. */
const SITE_DELAY_MS = 350;

export function countStatus(
  results: Iterable<TableRowResult>,
  status: TableRowResult["status"],
) {
  let count = 0;
  for (const result of results) if (result.status === status) count += 1;
  return count;
}

/**
 * The import of a table, from the pasted cells or file to the result of each
 * row. The rows and their secrets stay in the backend; this holds what it
 * says about them.
 */
export function useTableImport() {
  const { t } = useTranslation();
  const [step, setStep] = useState<Step>("source");
  const [text, setText] = useState("");
  const [preview, setPreview] = useState<TablePreview | null>(null);
  const [cookieSite, setCookieSite] = useState("");
  const [isReading, setIsReading] = useState(false);
  const [isImporting, setIsImporting] = useState(false);
  const [isCancelling, setIsCancelling] = useState(false);
  const [progress, setProgress] = useState({ done: 0, total: 0 });
  const [results, setResults] = useState<Map<number, TableRowResult>>(
    new Map(),
  );
  const tableId = useRef<string | null>(null);
  // Only the answer to the last question about the table counts.
  const question = useRef(0);
  const siteTimer = useRef<ReturnType<typeof setTimeout>>(undefined);

  const forBackend = useCallback(
    (settings: TableSettings) => ({
      hasHeader: settings.hasHeader,
      columns: settings.columns,
      cookieSite: settings.cookieSite.trim() || null,
      defaultName: t("createProfile.defaultName", { n: "{n}" }),
    }),
    [t],
  );

  const ask = useCallback(
    async (load: () => Promise<TablePreview>) => {
      question.current += 1;
      const asked = question.current;
      setIsReading(true);
      try {
        const answer = await load();
        if (asked !== question.current) {
          if (answer.tableId !== tableId.current) {
            void invoke("close_profile_table", { tableId: answer.tableId });
          }
          return false;
        }
        tableId.current = answer.tableId;
        setPreview(answer);
        return true;
      } catch (error) {
        if (asked === question.current) {
          toast.error(translateBackendError(t, error));
        }
        return false;
      } finally {
        if (asked === question.current) setIsReading(false);
      }
    },
    [t],
  );

  const openSource = useCallback(
    async (source: TableSource) => {
      const opened = await ask(() =>
        invoke<TablePreview>("open_profile_table", {
          source,
          settings: forBackend(FIRST_LOOK),
        }),
      );
      if (!opened) return;
      setText("");
      setCookieSite("");
      setResults(new Map());
      setStep("review");
    },
    [ask, forBackend],
  );

  const chooseFile = useCallback(async () => {
    const path = await open({
      multiple: false,
      title: t("importTable.chooseFile"),
      filters: [
        {
          name: t("importTable.tab"),
          extensions: ["csv", "tsv", "txt", "xlsx"],
        },
      ],
    });
    if (typeof path === "string") await openSource({ kind: "file", path });
  }, [openSource, t]);

  const saveTo = useCallback(
    async (write: (path: string) => Promise<unknown>, message: string) => {
      const path = await save({
        defaultPath: `${t("importTable.tab")}.csv`,
        filters: [{ name: "CSV", extensions: ["csv"] }],
      });
      if (!path) return false;
      try {
        await write(path);
        toast.success(message);
        return true;
      } catch (error) {
        toast.error(translateBackendError(t, error));
        return false;
      }
    },
    [t],
  );

  const saveSample = useCallback(
    () =>
      saveTo(
        (path) =>
          invoke("save_sample_profile_table", {
            path,
            headers: TABLE_FIELDS.map((field) =>
              t(`importTable.fields.${field}`),
            ),
          }),
        t("importTable.sampleSaved"),
      ),
    [saveTo, t],
  );

  const settingsNow = useCallback(
    (): TableSettings => ({
      hasHeader: preview?.hasHeader ?? null,
      columns: preview?.columns ?? null,
      cookieSite,
    }),
    [preview, cookieSite],
  );

  const look = useCallback(
    (change: Partial<TableSettings>) =>
      ask(() =>
        invoke<TablePreview>("preview_profile_table", {
          tableId: tableId.current,
          settings: forBackend({ ...settingsNow(), ...change }),
        }),
      ),
    [ask, forBackend, settingsNow],
  );

  const setHasHeader = useCallback(
    (hasHeader: boolean) => look({ hasHeader, columns: null }),
    [look],
  );

  const setColumn = useCallback(
    (field: TableField, column: number | null) => {
      if (!preview) return;
      const columns = { ...preview.columns, [field]: column };
      setPreview({ ...preview, columns });
      void look({ columns });
    },
    [look, preview],
  );

  const changeCookieSite = useCallback(
    (site: string) => {
      setCookieSite(site);
      // The table is read again after a pause. Until then it is not current.
      setIsReading(true);
      clearTimeout(siteTimer.current);
      siteTimer.current = setTimeout(() => {
        void look({ cookieSite: site });
      }, SITE_DELAY_MS);
    },
    [look],
  );

  const runImport = useCallback(async () => {
    const imported = tableId.current;
    if (!imported) return;
    // The page can move on to another table while this one is imported.
    const isShown = () => tableId.current === imported;
    setStep("import");
    setIsImporting(true);
    setIsCancelling(false);
    setProgress({ done: 0, total: 0 });
    const before = results;
    try {
      const run = await invoke<TableRowResult[]>("import_profile_table", {
        tableId: imported,
        settings: forBackend(settingsNow()),
      });
      // A second run covers only the rows that are not profiles yet.
      const all = new Map(before);
      for (const result of run) all.set(result.row, result);
      if (isShown()) setResults(all);
      const failed = countStatus(all.values(), "failed");
      const cancelled = countStatus(all.values(), "cancelled");
      const summary = tableSummary(t, all);
      const notify =
        cancelled > 0
          ? toast.info
          : failed === 0
            ? toast.success
            : countStatus(all.values(), "created") > 0
              ? toast.warning
              : toast.error;
      // The page itself shows the summary, and a message would cover "Done".
      if (!isShown()) notify(summary);
      void notifySystem({
        title: t("importProfile.notifyTitle"),
        body: summary,
      });
    } catch (error) {
      toast.error(translateBackendError(t, error));
      if (before.size === 0 && isShown()) setStep("review");
    } finally {
      if (isShown()) {
        setIsImporting(false);
        setIsCancelling(false);
      }
    }
  }, [forBackend, results, settingsNow, t]);

  const cancel = useCallback(async () => {
    setIsCancelling(true);
    try {
      await invoke("cancel_profile_table_import", { tableId: tableId.current });
    } catch (error) {
      setIsCancelling(false);
      toast.error(translateBackendError(t, error));
    }
  }, [t]);

  const saveRest = useCallback(async () => {
    const saved = await saveTo(
      (path) =>
        invoke("save_profile_table_rest", {
          tableId: tableId.current,
          path,
          settings: forBackend(settingsNow()),
        }),
      t("importTable.restSaved"),
    );
    if (saved) toast.info(t("importTable.restSavedHint"));
  }, [forBackend, saveTo, settingsNow, t]);

  /** Makes the backend forget the table and the secrets in it. */
  const forget = useCallback(() => {
    question.current += 1;
    clearTimeout(siteTimer.current);
    if (tableId.current) {
      void invoke("close_profile_table", { tableId: tableId.current });
      tableId.current = null;
    }
  }, []);

  const reset = useCallback(() => {
    forget();
    setStep("source");
    setText("");
    setPreview(null);
    setCookieSite("");
    setIsReading(false);
    setIsImporting(false);
    setIsCancelling(false);
    setResults(new Map());
  }, [forget]);

  useEffect(() => forget, [forget]);

  useEffect(() => {
    const unlisten = listen<{ tableId: string; done: number; total: number }>(
      "profile-table-progress",
      ({ payload }) => {
        if (payload.tableId === tableId.current) {
          setProgress({ done: payload.done, total: payload.total });
        }
      },
    );
    return () => {
      void unlisten.then((stop) => stop());
    };
  }, []);

  const counts = useMemo(() => {
    const rows = preview?.rows ?? [];
    const of = (is: (row: TableRowPreview) => boolean) =>
      rows.filter(is).length;
    return {
      create: of((row) => row.outcome === "create"),
      skip: of((row) => row.outcome === "skip"),
      fail: of((row) => row.outcome === "fail"),
      newProxies: of((row) => row.outcome === "create" && !!row.proxy?.isNew),
      newGroups: of((row) => row.outcome === "create" && !!row.group?.isNew),
    };
  }, [preview]);

  return {
    step,
    text,
    setText,
    preview,
    counts,
    cookieSite,
    changeCookieSite,
    isReading,
    isImporting,
    isCancelling,
    progress,
    results,
    openSource,
    chooseFile,
    saveSample,
    setHasHeader,
    setColumn,
    runImport,
    cancel,
    saveRest,
    reset,
  };
}

export type TableImport = ReturnType<typeof useTableImport>;

/** One line for what became of the rows. */
export function tableSummary(
  t: ReturnType<typeof useTranslation>["t"],
  results: Map<number, TableRowResult>,
) {
  const all = [...results.values()];
  if (countStatus(all, "cancelled") > 0) {
    return t("importProfile.cancelledSummary", {
      imported: countStatus(all, "created"),
      total: all.length,
    });
  }
  return t("importProfile.resultsSummary", {
    imported: countStatus(all, "created"),
    skipped: countStatus(all, "skipped"),
    failed: countStatus(all, "failed"),
  });
}
