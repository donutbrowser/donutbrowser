import { useVirtualizer } from "@tanstack/react-virtual";
import type { TFunction } from "i18next";
import { useMemo, useRef } from "react";
import { useTranslation } from "react-i18next";
import { DATA_TABLE_CLASSES } from "@/components/table-controls";
import { ConfirmationMark } from "@/components/ui/confirmation-mark";
import { FadingScrollArea } from "@/components/ui/fading-scroll-area";
import {
  TableBody,
  TableCell,
  Table as TableElement,
  TableHead,
  TableHeader,
  TableRow,
} from "@/components/ui/table";
import { translateBackendError } from "@/lib/backend-errors";
import { cn } from "@/lib/utils";
import type { TableRowPreview, TableRowResult } from "./use-table-import";

const ROW_HEIGHT = 52;

/** What the profile of a row gets, without its secrets. */
function contents(t: TFunction, row: TableRowPreview): string {
  const parts: string[] = [];
  if (row.externalId) {
    parts.push(t("importTable.externalId", { id: row.externalId }));
  }
  if (row.proxy) {
    parts.push(
      row.proxy.isNew
        ? t("importTable.newProxy", { proxy: row.proxy.label })
        : row.proxy.label,
    );
  }
  if (row.group) {
    parts.push(
      row.group.isNew
        ? t("importTable.newGroup", { group: row.group.label })
        : row.group.label,
    );
  }
  if (row.cookies) {
    parts.push(
      row.cookies.leftOut > 0
        ? t("importTable.cookieCountLeftOut", {
            count: row.cookies.count,
            leftOut: row.cookies.leftOut,
          })
        : t("importTable.cookieCount", { count: row.cookies.count }),
    );
  }
  if (row.hasTotp) parts.push(t("importTable.fields.totp"));
  if (row.tags.length > 0) parts.push(row.tags.join(", "));
  if (row.note) parts.push(row.note);
  return parts.join(" · ");
}

const STATUS = {
  create: { label: "importTable.outcomeCreate", tone: "" },
  skip: { label: "importTable.outcomeSkip", tone: "text-muted-foreground" },
  fail: { label: "importTable.outcomeFail", tone: "text-destructive-text" },
  created: {
    label: "importProfile.statusImported",
    tone: "text-success-text",
  },
  skipped: {
    label: "importProfile.statusSkipped",
    tone: "text-muted-foreground",
  },
  failed: {
    label: "importProfile.statusFailed",
    tone: "text-destructive-text",
  },
  cancelled: {
    label: "importProfile.statusCancelled",
    tone: "text-muted-foreground",
  },
} as const;

/** The rows of the table with what becomes, or became, of each. */
export function TableRows({
  rows,
  results,
  className,
}: {
  rows: TableRowPreview[];
  results: Map<number, TableRowResult>;
  className?: string;
}) {
  const { t } = useTranslation();
  const scrollRef = useRef<HTMLDivElement>(null);
  const virtualizer = useVirtualizer({
    count: rows.length,
    getScrollElement: () => scrollRef.current,
    estimateSize: () => ROW_HEIGHT,
    getItemKey: (index) => rows[index].row,
    overscan: 10,
  });
  const items = virtualizer.getVirtualItems();
  const before = items[0]?.start ?? 0;
  const after =
    virtualizer.getTotalSize() - (items[items.length - 1]?.end ?? 0);
  const numberWidth = useMemo(
    () => `${Math.max(3, String(rows.at(-1)?.row ?? 0).length + 2)}ch`,
    [rows],
  );

  return (
    <FadingScrollArea
      ref={scrollRef}
      className={className}
      style={{ "--scroll-fade-top-offset": "32px" } as React.CSSProperties}
    >
      <TableElement
        data-slot="table-import-rows"
        aria-label={t("importTable.tab")}
        aria-rowcount={rows.length + 1}
        className={DATA_TABLE_CLASSES.table}
        containerClassName="overflow-visible"
      >
        <TableHeader className={DATA_TABLE_CLASSES.header}>
          <TableRow className={DATA_TABLE_CLASSES.headerRow}>
            <TableHead
              className={cn(DATA_TABLE_CLASSES.head, "box-content text-right")}
              style={{ width: numberWidth }}
            >
              #
            </TableHead>
            <TableHead className={DATA_TABLE_CLASSES.head}>
              {t("importTable.profileColumn")}
            </TableHead>
            <TableHead className={cn(DATA_TABLE_CLASSES.head, "w-28")}>
              {t("importTable.resultColumn")}
            </TableHead>
          </TableRow>
        </TableHeader>
        <TableBody>
          {before > 0 && (
            <tr aria-hidden="true" tabIndex={-1}>
              <td colSpan={3} style={{ height: before }} />
            </tr>
          )}
          {items.map((item) => {
            const row = rows[item.index];
            const result = results.get(row.row);
            const status = result?.status ?? row.outcome;
            const error = result ? result.error : row.error;
            const isSkipped = status === "skip" || status === "skipped";
            const detail = isSkipped
              ? t("importTable.skipReason", { id: row.externalId ?? "" })
              : contents(t, row);
            return (
              <TableRow
                key={item.key}
                ref={virtualizer.measureElement}
                data-index={item.index}
                data-table-row=""
                data-status={status}
                aria-rowindex={item.index + 2}
                className={DATA_TABLE_CLASSES.row}
              >
                <TableCell className="py-2 text-right align-top text-xs leading-5 text-muted-foreground tabular-nums">
                  {row.row}
                </TableCell>
                <TableCell className="py-2 align-top whitespace-normal">
                  <p className="truncate leading-5 font-medium">
                    {result?.name || row.name || "–"}
                  </p>
                  {error ? (
                    <p className="text-xs text-pretty text-destructive-text">
                      {translateBackendError(t, new Error(error))}
                    </p>
                  ) : (
                    detail && (
                      <p
                        title={detail}
                        className="truncate text-xs text-muted-foreground"
                      >
                        {detail}
                      </p>
                    )
                  )}
                </TableCell>
                <TableCell
                  className={cn(
                    "py-2 align-top text-xs leading-5",
                    STATUS[status].tone,
                  )}
                >
                  <span className="inline-flex items-center gap-1">
                    {status === "created" && <ConfirmationMark />}
                    {t(STATUS[status].label)}
                  </span>
                </TableCell>
              </TableRow>
            );
          })}
          {after > 0 && (
            <tr aria-hidden="true" tabIndex={-1}>
              <td colSpan={3} style={{ height: after }} />
            </tr>
          )}
        </TableBody>
      </TableElement>
    </FadingScrollArea>
  );
}
