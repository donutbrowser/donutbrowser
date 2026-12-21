import {
  type ColumnDef,
  createColumnHelper,
  type RowData,
  rowSortingFeature,
  type SortingState,
  tableFeatures,
  useTable,
} from "@tanstack/react-table";
import {
  ArrowDown,
  ArrowUp,
  ArrowUpDown,
  ChevronLeft,
  ChevronRight,
} from "lucide-react";
import { useTranslation } from "react-i18next";
import { LoadingBlock } from "@/components/states";
import { Button } from "@/components/ui/button";
import { NativeSelect } from "@/components/ui/native-select";
import {
  Table,
  TableBody,
  TableCell,
  TableHead,
  TableHeader,
  TableRow,
} from "@/components/ui/table";
import { formatNumber } from "@/lib/format";

/**
 * Every table shares one feature set: sorting state only. Rows arrive already
 * sorted, filtered and paged by the server (`manualSorting`), or, for small
 * lists, in the order the page chose.
 */
export const tableFeatureSet = tableFeatures({ rowSortingFeature });
export type Features = typeof tableFeatureSet;
export type Columns<T extends RowData> = ColumnDef<Features, T, any>[];

export function columnHelper<T extends RowData>() {
  return createColumnHelper<Features, T>();
}

export function DataTable<T extends RowData>({
  columns,
  data,
  isLoading,
  emptyText,
  getRowId,
  sorting,
  onSortingChange,
  label,
}: {
  columns: Columns<T>;
  data: T[];
  isLoading?: boolean;
  emptyText: string;
  getRowId: (row: T) => string;
  sorting?: SortingState;
  onSortingChange?: (sorting: SortingState) => void;
  label: string;
}) {
  const { t } = useTranslation();
  const table = useTable({
    features: tableFeatureSet,
    columns,
    data,
    getRowId: (row) => getRowId(row),
    manualSorting: true,
    enableSorting: Boolean(onSortingChange),
    state: { sorting: sorting ?? [] },
    onSortingChange: (updater) => {
      const next =
        typeof updater === "function" ? updater(sorting ?? []) : updater;
      onSortingChange?.(next);
    },
  });

  if (isLoading) return <LoadingBlock />;

  return (
    <div className="rounded-lg border">
      <Table aria-label={label}>
        <TableHeader>
          {table.getHeaderGroups().map((group) => (
            <TableRow key={group.id}>
              {group.headers.map((header) => {
                const canSort = header.column.getCanSort();
                const sorted = header.column.getIsSorted();
                return (
                  <TableHead
                    key={header.id}
                    aria-sort={
                      sorted === "asc"
                        ? "ascending"
                        : sorted === "desc"
                          ? "descending"
                          : undefined
                    }
                  >
                    {header.isPlaceholder ? null : canSort ? (
                      <button
                        type="button"
                        className="hover:text-foreground inline-flex items-center gap-1"
                        onClick={header.column.getToggleSortingHandler()}
                      >
                        <table.FlexRender header={header} />
                        {sorted === "asc" ? (
                          <ArrowUp className="size-3.5" />
                        ) : sorted === "desc" ? (
                          <ArrowDown className="size-3.5" />
                        ) : (
                          <ArrowUpDown className="size-3.5 opacity-50" />
                        )}
                      </button>
                    ) : (
                      <table.FlexRender header={header} />
                    )}
                  </TableHead>
                );
              })}
            </TableRow>
          ))}
        </TableHeader>
        <TableBody>
          {table.getRowModel().rows.length === 0 ? (
            <TableRow>
              <TableCell
                colSpan={columns.length}
                className="text-muted-foreground h-20 text-center"
              >
                {emptyText}
              </TableCell>
            </TableRow>
          ) : (
            table.getRowModel().rows.map((row) => (
              <TableRow key={row.id} data-row-id={row.id}>
                {row.getAllCells().map((cell) => (
                  <TableCell key={cell.id}>
                    <table.FlexRender cell={cell} />
                  </TableCell>
                ))}
              </TableRow>
            ))
          )}
        </TableBody>
      </Table>
      <span className="sr-only">{t("common.total", { n: data.length })}</span>
    </div>
  );
}

export const PER_PAGE_CHOICES = [25, 50, 100, 200];

export function Pagination({
  page,
  perPage,
  total,
  onPage,
  onPerPage,
}: {
  page: number;
  perPage: number;
  total: number;
  onPage: (page: number) => void;
  onPerPage: (perPage: number) => void;
}) {
  const { t, i18n } = useTranslation();
  const pages = Math.max(1, Math.ceil(total / perPage));
  return (
    <div className="mt-3 flex flex-wrap items-center justify-between gap-3 text-sm">
      <span className="text-muted-foreground">
        {t("common.total", { n: formatNumber(total, i18n.language) })}
      </span>
      <div className="flex items-center gap-2">
        <div className="text-muted-foreground flex items-center gap-2">
          <span aria-hidden="true">{t("common.perPage")}</span>
          <span className="w-20">
            <NativeSelect
              aria-label={t("common.perPage")}
              value={perPage}
              onChange={(e) => onPerPage(Number(e.target.value))}
            >
              {PER_PAGE_CHOICES.map((n) => (
                <option key={n} value={n}>
                  {n}
                </option>
              ))}
            </NativeSelect>
          </span>
        </div>
        <Button
          variant="outline"
          size="icon"
          aria-label={t("common.prev")}
          disabled={page <= 1}
          onClick={() => onPage(page - 1)}
        >
          <ChevronLeft />
        </Button>
        <span className="tabular-nums">
          {t("common.pageOf", { page, pages })}
        </span>
        <Button
          variant="outline"
          size="icon"
          aria-label={t("common.next")}
          disabled={page >= pages}
          onClick={() => onPage(page + 1)}
        >
          <ChevronRight />
        </Button>
      </div>
    </div>
  );
}
