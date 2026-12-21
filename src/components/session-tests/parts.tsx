import type { ReactNode } from "react";
import { useTranslation } from "react-i18next";
import { DATA_TABLE_CLASSES } from "@/components/table-controls";
import { FadingScrollArea } from "@/components/ui/fading-scroll-area";
import {
  Table,
  TableBody,
  TableHead,
  TableHeader,
  TableRow,
} from "@/components/ui/table";
import {
  type RunStatus,
  runStatusLabel,
  type StepStatus,
  statusTone,
  stepStatusLabel,
  type Tone,
} from "@/lib/session-tests";
import { cn } from "@/lib/utils";

const TONE_CLASSES: Record<Tone, string> = {
  success: "bg-success/10 text-success-text",
  destructive: "bg-destructive/10 text-destructive-text",
  warning: "bg-warning/10 text-warning-text",
  primary: "bg-primary/10 text-primary-text",
  muted: "bg-foreground/5 text-muted-foreground",
};

export function StatusPill({
  status,
  step = false,
}: {
  status: RunStatus | StepStatus;
  step?: boolean;
}) {
  const { t } = useTranslation();
  const label = step
    ? stepStatusLabel(t, status as StepStatus)
    : runStatusLabel(t, status as RunStatus);
  return (
    <span
      data-status={status}
      className={cn(
        "inline-flex h-5 items-center rounded-full px-2 text-xs font-medium whitespace-nowrap",
        TONE_CLASSES[statusTone(status)],
      )}
    >
      {label}
    </span>
  );
}

export function StatTile({
  label,
  value,
  tone = "muted",
}: {
  label: string;
  value: ReactNode;
  tone?: Tone;
}) {
  return (
    <div className="flex min-w-0 flex-col gap-1 rounded-xl bg-foreground/5 px-4 py-3">
      <span className="truncate text-xs text-muted-foreground">{label}</span>
      <span
        className={cn(
          "text-xl font-semibold tabular-nums",
          tone === "success" && "text-success-text",
          tone === "destructive" && "text-destructive-text",
          tone === "warning" && "text-warning-text",
        )}
      >
        {value}
      </span>
    </div>
  );
}

export function EmptyNote({
  title,
  hint,
  action,
}: {
  title: string;
  hint?: string;
  action?: ReactNode;
}) {
  return (
    <div className="flex flex-1 flex-col items-center justify-center gap-2 rounded-xl bg-foreground/5 px-6 py-10 text-center">
      <p className="text-sm font-medium">{title}</p>
      {hint && (
        <p className="max-w-md text-xs text-pretty text-muted-foreground">
          {hint}
        </p>
      )}
      {action}
    </div>
  );
}

/** A data table in the app's style, inside a scrolling area. */
export function DataTable({
  headers,
  children,
  label,
}: {
  headers: { label: string; className?: string }[];
  children: ReactNode;
  label: string;
}) {
  return (
    <FadingScrollArea className="min-h-0 flex-1">
      <Table
        aria-label={label}
        className={cn(DATA_TABLE_CLASSES.table, "w-full")}
      >
        <TableHeader className={DATA_TABLE_CLASSES.header}>
          <TableRow className={DATA_TABLE_CLASSES.headerRow}>
            {headers.map((header) => (
              <TableHead
                key={header.label}
                className={cn(DATA_TABLE_CLASSES.head, header.className)}
              >
                {header.label}
              </TableHead>
            ))}
          </TableRow>
        </TableHeader>
        <TableBody>{children}</TableBody>
      </Table>
    </FadingScrollArea>
  );
}

export const ROW_CLASS = cn("transition-colors", DATA_TABLE_CLASSES.row);
export const CELL_CLASS = cn(DATA_TABLE_CLASSES.cell, "py-2");
