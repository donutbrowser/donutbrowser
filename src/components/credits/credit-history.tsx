import { useCallback, useEffect, useState } from "react";
import { useTranslation } from "react-i18next";
import { useCreditFormat } from "@/components/credits/credit-format";
import { LoadingButton } from "@/components/loading-button";
import { AGENT_EFFORTS } from "@/lib/agent-tasks";
import { translateBackendError } from "@/lib/backend-errors";
import { getOSDisplayName } from "@/lib/browser-utils";
import {
  CREDIT_COLORS,
  type CreditEntry,
  getCreditHistory,
  kindOf,
} from "@/lib/credits";
import { showErrorToast } from "@/lib/toast-utils";
import { cn } from "@/lib/utils";

/** Rows at first; the rest comes when asked for. */
const FIRST_ROWS = 6;

function colorOf(kind: string): string {
  const spent = kindOf(kind);
  if (spent) return CREDIT_COLORS[spent];
  return kind === "purchase" ? CREDIT_COLORS.purchase : "var(--foreground)";
}

/** What moved the balance, newest first. */
export function CreditHistory({ stamp }: { stamp: string }) {
  const { t } = useTranslation();
  const format = useCreditFormat();
  const [items, setItems] = useState<CreditEntry[]>([]);
  const [next, setNext] = useState<string | null>(null);
  const [open, setOpen] = useState(false);
  const [loading, setLoading] = useState(false);

  // biome-ignore lint/correctness/useExhaustiveDependencies: the balance moved, so there is a new entry
  useEffect(() => {
    let live = true;
    getCreditHistory()
      .then((page) => {
        if (!live || !page) return;
        setItems(page.items);
        setNext(page.next);
      })
      .catch((error: unknown) => {
        console.warn("Failed to read the credit history:", error);
      });
    return () => {
      live = false;
    };
  }, [stamp]);

  const more = useCallback(async () => {
    if (!open) {
      setOpen(true);
      return;
    }
    if (!next) return;
    setLoading(true);
    try {
      const page = await getCreditHistory(next);
      const older = page?.items ?? [];
      setItems((current) => {
        const known = new Set(current.map((item) => item.id));
        return [...current, ...older.filter((item) => !known.has(item.id))];
      });
      setNext(page?.next ?? null);
    } catch (error) {
      showErrorToast(translateBackendError(t, error));
    } finally {
      setLoading(false);
    }
  }, [open, next, t]);

  if (items.length === 0) return null;
  const shown = open ? items : items.slice(0, FIRST_ROWS);
  const names: Record<string, string> = {
    purchase: t("credits.history.purchase"),
    grant: t("credits.history.grant"),
    refund: t("credits.history.refund"),
    free: t("credits.history.free"),
  };
  const nameOf = (entry: string) => {
    const kind = kindOf(entry);
    return kind
      ? format.kind(kind)
      : (names[entry] ?? t("credits.history.other"));
  };

  /** The cloud's label is a raw value; one this app does not know says nothing. */
  const detailOf = ({ kind, label }: CreditEntry): string | null => {
    if (!label) return null;
    if (kind === "purchase")
      return label === "auto" ? t("credits.topUp.name") : null;
    if (kind === "grant")
      return label === "plan" ? t("credits.history.earlierPlan") : null;
    if (kind === "free") return null;
    if (kind === "profileStarts")
      return Number(label) > 0
        ? t("cloudProfiles.count", { count: Number(label) })
        : null;
    if (kind === "storage")
      return Number(label) > 0 ? format.size(Number(label) * 1e9) : null;
    if (kind === "agent")
      return AGENT_EFFORTS.some((effort) => effort === label)
        ? t(`agent.options.efforts.${label}`)
        : null;
    return getOSDisplayName(label);
  };

  return (
    <section
      data-slot="credit-history"
      aria-labelledby="credit-history-title"
      className="flex flex-col gap-2"
    >
      <h2 id="credit-history-title" className="text-base font-medium">
        {t("credits.history.title")}
      </h2>
      <ul className="flex flex-col">
        {shown.map((item) => (
          <li key={item.id} className="flex min-h-9 items-center gap-3 text-sm">
            <span
              aria-hidden="true"
              className="size-2 shrink-0 rounded-full"
              style={{ background: colorOf(item.kind) }}
            />
            <span className="shrink-0">{nameOf(item.kind)}</span>
            <span className="min-w-0 flex-1 truncate text-muted-foreground">
              {detailOf(item)}
            </span>
            <span className="shrink-0 text-xs text-muted-foreground tabular-nums">
              {format.moment(item.at)}
            </span>
            <span
              className={cn(
                "w-20 shrink-0 text-right tabular-nums",
                item.credits > 0 ? "font-semibold" : "text-foreground",
              )}
            >
              {item.credits > 0 ? "+" : ""}
              {format.credits(item.credits)}
            </span>
          </li>
        ))}
      </ul>
      {(next !== null || (!open && items.length > FIRST_ROWS)) && (
        <LoadingButton
          type="button"
          variant="ghost"
          size="sm"
          isLoading={loading}
          onClick={() => void more()}
          className="-ml-2 h-8 self-start rounded-lg px-2 text-xs"
        >
          {t("credits.history.more")}
        </LoadingButton>
      )}
    </section>
  );
}
