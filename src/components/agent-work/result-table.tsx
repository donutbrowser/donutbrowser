import type { TFunction } from "i18next";
import { useDeferredValue, useState } from "react";
import { useTranslation } from "react-i18next";
import { LuArrowDown, LuArrowUp, LuCheck, LuSearch, LuX } from "react-icons/lu";
import { statusLabelKey } from "@/components/agent-tasks/parts";
import {
  type ProfileFacts,
  ProfileFlag,
} from "@/components/agent-work/profile-facts";
import { usePartialText } from "@/components/agent-work/use-partial-text";
import { BittenDonut } from "@/components/bitten-donut";
import { DATA_TABLE_CLASSES } from "@/components/table-controls";
import { Button } from "@/components/ui/button";
import { Input } from "@/components/ui/input";
import {
  Table,
  TableBody,
  TableCell,
  TableHead,
  TableHeader,
  TableRow,
} from "@/components/ui/table";
import {
  type AgentColumn,
  type AgentData,
  cellText,
  linesOf,
  taskState,
} from "@/lib/agent-tasks";
import {
  isProblem,
  type LineOrder,
  problemColumn,
  resultLines,
  resultRows,
  type Work,
  type WorkRow,
} from "@/lib/agent-work";
import { translateBackendError } from "@/lib/backend-errors";
import { cn } from "@/lib/utils";

/** A cell's value in words; an answer of zero is an answer. */
export function valueText(
  t: TFunction,
  column: AgentColumn,
  data: AgentData | null,
): string {
  const value = data?.[column.name];
  return typeof value === "boolean"
    ? t(value ? "agent.output.yes" : "agent.output.no")
    : cellText(value);
}

function endedText(t: TFunction, row: WorkRow): string {
  switch (row.status) {
    case "budget":
      return t("agent.tasks.endedBudget");
    default:
      return row.error
        ? translateBackendError(t, row.error)
        : t(statusLabelKey(row.status));
  }
}

const FILLS =
  "animate-[agent-cell-in_320ms_cubic-bezier(0.23,1,0.32,1)] motion-reduce:animate-none";

/** Lines at first and with each "Show more". */
const LINES = 100;
/** With fewer, the eye is faster than a search. */
const SEARCH_FROM = 12;

/** A head that sorts: up, down, then as the agent gave it. */
function SortHead({
  label,
  column,
  order,
  onOrder,
}: {
  label: string;
  column: string | null;
  order: LineOrder | null;
  onOrder: (order: LineOrder | null) => void;
}) {
  const active = order?.column === column ? order : null;
  return (
    <Button
      type="button"
      variant="subtle"
      data-slot="agent-sort"
      className="-ml-1.5 h-6 max-w-full justify-start gap-1 rounded-md px-1.5 text-left text-xs font-medium"
      onClick={() => {
        onOrder(
          !active
            ? { column, descending: false }
            : active.descending
              ? null
              : { column, descending: true },
        );
      }}
    >
      <span className="truncate">{label}</span>
      {active &&
        (active.descending ? (
          <LuArrowDown className="size-3" aria-hidden="true" />
        ) : (
          <LuArrowUp className="size-3" aria-hidden="true" />
        ))}
    </Button>
  );
}

/**
 * One row for each profile, there from the start. A list has a row for each
 * thing the profile found, with the name at the first. A row says what happens
 * until its profile is done; then its cells fill in.
 */
export function ResultTable({
  work,
  factsOf,
  selected,
  onOpen,
  large = false,
}: {
  work: Work;
  factsOf: (profileId: string) => ProfileFacts | null;
  selected: string | null;
  onOpen: (profileId: string) => void;
  /** The table is the page. */
  large?: boolean;
}) {
  const { t } = useTranslation();
  const partialText = usePartialText();
  const { columns } = work;
  const span = Math.max(1, columns.length);
  const height = large && !work.list ? "h-12" : "h-9";
  const problem = problemColumn(columns);
  const [order, setOrder] = useState<LineOrder | null>(null);
  const [query, setQuery] = useState("");
  const wanted = useDeferredValue(query);
  const [limit, setLimit] = useState(LINES);
  const nameOf = (profileId: string) =>
    factsOf(profileId)?.name ?? t("agent.tasks.unknownProfile");
  const all = large
    ? resultLines(resultRows(work), nameOf, order, wanted)
    : work.rows.map((row) => ({
        key: row.profileId,
        row,
        data: row.data?.[0] ?? null,
        first: true,
      }));
  const lines = large ? all.slice(0, limit) : all;
  const searchable =
    large &&
    work.rows.reduce((sum, row) => sum + (row.data?.length || 1), 0) >=
      SEARCH_FROM;
  const head = (label: string, column: string | null) =>
    large ? (
      <SortHead
        label={label}
        column={column}
        order={order}
        onOrder={setOrder}
      />
    ) : (
      label
    );
  const sorted = (column: string | null) =>
    large && order?.column === column
      ? order.descending
        ? "descending"
        : "ascending"
      : undefined;
  const table = (
    <Table
      data-slot="agent-result-table"
      aria-label={t("agent.work.results")}
      className={cn(DATA_TABLE_CLASSES.table, "w-full text-sm")}
      containerClassName="overflow-visible"
    >
      <TableHeader className={DATA_TABLE_CLASSES.header}>
        <TableRow className={DATA_TABLE_CLASSES.headerRow}>
          <TableHead
            aria-sort={sorted(null)}
            className={cn(
              DATA_TABLE_CLASSES.head,
              "w-[37%] @[34rem]:w-[30%]",
              work.list && "@[34rem]:w-[22%]",
            )}
          >
            {head(t("agent.output.profile"), null)}
          </TableHead>
          {columns.length > 0 ? (
            columns.map((column) => (
              <TableHead
                key={column.name}
                aria-sort={sorted(column.name)}
                className={cn(
                  DATA_TABLE_CLASSES.head,
                  // Little room goes to names and words, not to numbers.
                  column.type === "number" && "w-[22%] @[34rem]:w-auto",
                  column.type === "number" && work.list && "@[34rem]:w-[14%]",
                )}
              >
                {head(column.name, column.name)}
              </TableHead>
            ))
          ) : (
            <TableHead className={DATA_TABLE_CLASSES.head}>
              {t("agent.output.result")}
            </TableHead>
          )}
        </TableRow>
      </TableHeader>
      <TableBody>
        {lines.map(({ key, row, data, first }) => {
          const facts = factsOf(row.profileId);
          const name = nameOf(row.profileId);
          const state = taskState(row.status);
          const done = state === "done";
          const failed = state === "failed";
          const { partial } = row;
          const filled = done || partial;
          const troubled = isProblem(data, problem);
          // While others work, a list is a number: its rows come at the end.
          const counted = !large && work.list && row.data !== null;
          return (
            <TableRow
              key={key}
              data-slot="agent-result-row"
              data-table-row={row.profileId}
              data-status={row.status}
              data-problem={troubled || undefined}
              data-inspected={selected === row.profileId}
              className={cn(DATA_TABLE_CLASSES.row, "cursor-pointer")}
              onClick={() => {
                onOpen(row.profileId);
              }}
            >
              <TableCell className={cn(DATA_TABLE_CLASSES.cell, height)}>
                <button
                  type="button"
                  // The name stands once. The others still say whose they are.
                  data-repeated={!first || undefined}
                  tabIndex={first ? undefined : -1}
                  className="flex data-repeated:sr-only max-w-full min-w-0 cursor-pointer items-center gap-2.5 rounded-sm outline-none focus-visible:ring-2 focus-visible:ring-ring"
                  onClick={(event) => {
                    event.stopPropagation();
                    onOpen(row.profileId);
                  }}
                >
                  <span
                    className="grid size-3.5 shrink-0 place-items-center"
                    title={t(statusLabelKey(row.status))}
                  >
                    {done ? (
                      <LuCheck
                        className="size-3.5 text-muted-foreground"
                        aria-hidden="true"
                      />
                    ) : failed ? (
                      <LuX
                        className="size-3.5 text-destructive-text"
                        aria-hidden="true"
                      />
                    ) : (
                      <span
                        aria-hidden="true"
                        className={cn(
                          "size-1.5 rounded-full",
                          state === "idle" ? "bg-foreground/25" : "bg-primary",
                        )}
                      />
                    )}
                    <span className="sr-only">
                      {t(statusLabelKey(row.status))}
                    </span>
                  </span>
                  <ProfileFlag country={facts?.country ?? null} />
                  <span className="flex min-w-0 flex-col items-start">
                    <span className="max-w-full truncate font-medium">
                      {name}
                    </span>
                    {partial && (
                      <span
                        data-slot="agent-partial"
                        title={partialText(row)}
                        className="max-w-full truncate text-xs text-warning-text"
                      >
                        {partialText(row)}
                      </span>
                    )}
                  </span>
                </button>
              </TableCell>
              {filled && columns.length > 0 && data && !counted ? (
                columns.map((column, index) => (
                  <TableCell
                    key={column.name}
                    data-column={column.name}
                    title={valueText(t, column, data)}
                    className={cn(
                      DATA_TABLE_CLASSES.cell,
                      "truncate",
                      // Weight says it, not a color.
                      column === problem &&
                        (troubled ? "font-semibold" : "text-muted-foreground"),
                    )}
                  >
                    <span
                      className={cn(
                        "inline-block max-w-full truncate align-middle",
                        column.type === "number" && "tabular-nums",
                        FILLS,
                      )}
                      style={{ animationDelay: `${index * 50}ms` }}
                    >
                      {valueText(t, column, data)}
                    </span>
                  </TableCell>
                ))
              ) : (
                <TableCell
                  colSpan={span}
                  className={cn(
                    DATA_TABLE_CLASSES.cell,
                    "truncate",
                    failed && !partial
                      ? "text-destructive-text"
                      : filled
                        ? "text-foreground"
                        : "text-muted-foreground",
                  )}
                >
                  <span className={cn(done && "inline-block", done && FILLS)}>
                    {filled && work.list && row.data
                      ? row.data.length > 0
                        ? t("agent.work.rows", { count: row.data.length })
                        : t("agent.work.nothingFound")
                      : filled
                        ? (row.result ?? "").split("\n")[0]
                        : failed || row.status === "stopped"
                          ? endedText(t, row)
                          : row.status === "needs_approval"
                            ? t("agent.work.needsYou")
                            : row.status === "queued"
                              ? t(statusLabelKey("queued"))
                              : (row.step?.text ??
                                t(statusLabelKey(row.status)))}
                  </span>
                </TableCell>
              )}
            </TableRow>
          );
        })}
      </TableBody>
    </Table>
  );
  if (!searchable) return table;
  return (
    <div className="flex flex-col gap-3">
      <div className="relative w-full max-w-64">
        <LuSearch
          aria-hidden="true"
          className="pointer-events-none absolute top-1/2 left-3 size-3.5 -translate-y-1/2 text-muted-foreground"
        />
        <Input
          type="search"
          variant="soft"
          data-slot="agent-result-search"
          aria-label={t("agent.work.searchRows")}
          placeholder={t("agent.work.searchRows")}
          value={query}
          className="h-8 pl-8.5 text-sm"
          onChange={(event) => {
            setQuery(event.target.value);
            setLimit(LINES);
          }}
        />
      </div>
      {all.length > 0 ? (
        table
      ) : (
        <div
          data-slot="agent-result-none"
          className="flex flex-col items-start gap-6 px-3 py-6 text-sm text-muted-foreground"
        >
          <p>{t("agent.work.nothingFound")}</p>
          <BittenDonut />
        </div>
      )}
      {all.length > lines.length && (
        <Button
          type="button"
          variant="ghost"
          size="sm"
          data-slot="agent-result-more"
          className="h-8 self-start rounded-lg px-3 text-xs"
          onClick={() => {
            setLimit((shown) => shown + LINES);
          }}
        >
          {t("agent.alerts.showMore", {
            count: Math.min(LINES, all.length - lines.length),
          })}
        </Button>
      )}
    </div>
  );
}

/** The table as text: `separator` is a tab for a paste, a comma for CSV. */
export function tableText(
  t: TFunction,
  work: Work,
  nameOf: (profileId: string) => string,
  separator: "\t" | ",",
): string {
  const cell = (text: string) =>
    separator === "\t"
      ? text.replace(/[\t\r\n]+/g, " ")
      : /[",\r\n]/.test(text)
        ? `"${text.replaceAll('"', '""')}"`
        : text;
  const heads =
    work.columns.length > 0
      ? work.columns.map((column) => column.name)
      : [t("agent.output.result")];
  const lines = [
    [t("agent.output.profile"), ...heads],
    ...resultRows(work).flatMap((row) =>
      linesOf(row.data).map((data) => [
        nameOf(row.profileId),
        ...(work.columns.length > 0
          ? work.columns.map((column) => valueText(t, column, data))
          : [row.result ?? endedText(t, row)]),
      ]),
    ),
  ];
  return lines.map((line) => line.map(cell).join(separator)).join("\n");
}
