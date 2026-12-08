import {
  flexRender,
  type RowData,
  type RowSelectionState,
} from "@tanstack/react-table";
import type {
  LegacyColumn as Column,
  LegacyColumnDef as ColumnDef,
  LegacyRow as Row,
  LegacyTable as Table,
} from "@tanstack/react-table/legacy";
import { useVirtualizer } from "@tanstack/react-virtual";
import { AnimatePresence, motion } from "motion/react";
import {
  type Dispatch,
  memo,
  type ReactNode,
  type RefObject,
  type SetStateAction,
  useCallback,
  useEffect,
  useLayoutEffect,
  useMemo,
  useRef,
  useState,
} from "react";
import { useTranslation } from "react-i18next";
import { tableSelectionCounts } from "@/components/data-table-action-bar";
import { RowNameProvider } from "@/components/entity-page";
import {
  type FitColumn,
  fitColumns,
} from "@/components/profile-table/column-fit";
import {
  DATA_TABLE_CLASSES,
  TableColumnResizer,
  TableFilterControls,
  TableRowCheckbox,
  TableSelectHeader,
  TableViewControls,
} from "@/components/table-controls";
import { Button } from "@/components/ui/button";
import { FadingScrollArea } from "@/components/ui/fading-scroll-area";
import { Skeleton } from "@/components/ui/skeleton";
import {
  TableBody,
  TableCell,
  Table as TableElement,
  TableHead,
  TableHeader,
  TableRow,
} from "@/components/ui/table";
import { useMotionAllowed } from "@/hooks/use-motion-allowed";
import { useTablePreferences } from "@/hooks/use-table-preferences";
import { useTableFilters, useTableKeyboard } from "@/hooks/use-table-tools";
import { MOTION_DURATION, MOTION_EASE_OUT, MOTION_SPRING } from "@/lib/motion";
import { proxyProtocolToken } from "@/lib/proxy-string";
import { canonicalProxyType } from "@/lib/proxy-type";
import {
  resolveTableVisibility,
  type TableFilter,
  type TableId,
} from "@/lib/table-tools";
import { cn } from "@/lib/utils";
import type {
  Extension,
  ExtensionGroup,
  GroupWithCount,
  StoredProxy,
  VpnConfig,
} from "@/types";

type Entity =
  | Extension
  | ExtensionGroup
  | GroupWithCount
  | StoredProxy
  | VpnConfig;
type EntityTableId = Exclude<TableId, "profiles" | "trash">;
const LABELS: Record<EntityTableId, Record<string, string>> = {
  proxies: {
    name: "common.labels.name",
    protocol: "proxies.management.protocolCol",
    hostPort: "proxies.management.hostPort",
    check: "common.labels.status",
    udp: "proxies.management.udpCol",
    usage: "proxies.management.usage",
    sync: "proxies.management.syncCol",
  },
  vpns: {
    name: "common.labels.name",
    type: "common.labels.type",
    check: "common.labels.status",
    usage: "proxies.management.usage",
    sync: "proxies.management.syncCol",
  },
  extensions: {
    name: "common.labels.name",
    compat: "extensions.compatibility.label",
    source: "appFeedback.source",
    usage: "profiles.title",
    sync: "proxies.management.syncCol",
  },
  extensionGroups: {
    name: "common.labels.name",
    extensions: "extensions.extensionsTab",
    usage: "profiles.title",
    sync: "proxies.management.syncCol",
  },
  groups: {
    name: "common.labels.name",
    count: "groupManagement.profilesCol",
    bookmarks: "groupManagement.bookmarksCol",
    sync: "proxies.management.syncCol",
  },
};

/** The name column keeps at least this much; other columns leave first. */
const NAME_MIN_WIDTH = 160;

/**
 * Columns that may leave the table, most expendable first. Any column not
 * listed (select, icon, actions) always shows.
 */
const DROP_ORDER: Record<EntityTableId | "trash", string[]> = {
  proxies: ["usage", "udp", "protocol", "sync", "hostPort", "check"],
  vpns: ["usage", "type", "sync", "check"],
  extensions: ["compat", "usage", "source", "sync"],
  extensionGroups: ["usage", "extensions", "sync"],
  groups: ["bookmarks", "sync", "count"],
  trash: ["detail", "size", "deleted", "kind", "expires"],
};

/**
 * Which optional columns show at `width`: they leave in DROP_ORDER until the
 * name keeps NAME_MIN_WIDTH. A column the person chose to show stays; one
 * they hid stays hidden.
 */
export function useFittedVisibility<T extends object>(
  id: EntityTableId | "trash",
  width: number,
  columns: ColumnDef<T>[],
  preferences: {
    visibility: Record<string, boolean>;
    sizing: Record<string, number>;
  },
) {
  const { visibility: choices, sizing } = preferences;
  return useMemo(() => {
    const order = DROP_ORDER[id];
    const size = (column: ColumnDef<T>) => {
      const columnId =
        column.id ??
        ("accessorKey" in column ? String(column.accessorKey) : "");
      return { columnId, width: sizing[columnId] ?? column.size ?? 0 };
    };
    let fixed = 0;
    const optional = new Map<string, number>();
    for (const column of columns) {
      const { columnId, width: columnWidth } = size(column);
      if (columnId === "name") continue;
      if (order.includes(columnId)) optional.set(columnId, columnWidth);
      else fixed += columnWidth;
    }
    const candidates: FitColumn[] = order
      .filter(
        (columnId) => optional.has(columnId) && choices[columnId] !== false,
      )
      .map((columnId) => ({
        id: columnId,
        floor: optional.get(columnId) ?? 0,
        pct: 0,
        pinned: choices[columnId] === true,
      }));
    return resolveTableVisibility(
      fitColumns(width, fixed, candidates, NAME_MIN_WIDTH).visible,
      choices,
      ["name", "select", "actions", "icon"],
    );
  }, [id, width, columns, choices, sizing]);
}

function entitySearch(row: Entity) {
  const parts = [row.name];
  if ("proxy_settings" in row)
    parts.push(row.proxy_settings.host, row.proxy_settings.proxy_type);
  if ("file_name" in row) parts.push(row.file_name, row.manifest_name ?? "");
  return parts.join(" ");
}

function extraValue(row: Entity, id: string): string | number {
  if (id === "sync") return row.sync_enabled ? 1 : 0;
  if (id === "count" && "count" in row) return row.count;
  if (id === "bookmarks" && "bookmark_count" in row)
    return row.bookmark_count ?? 0;
  if (id === "extensions" && "extension_ids" in row)
    return row.extension_ids.length;
  if (id === "type" && "vpn_type" in row) return row.vpn_type;
  if (id === "source" && "source_kind" in row)
    return row.linked_path ? "linked" : row.source_kind;
  if (id === "compat" && "browser_compatibility" in row)
    return row.browser_compatibility.join(", ");
  if ("proxy_settings" in row) {
    if (id === "protocol")
      return canonicalProxyType(row.proxy_settings.proxy_type);
    if (id === "hostPort")
      return `${row.proxy_settings.host}:${row.proxy_settings.port}`;
  }
  return "";
}

export function configureEntityColumns<T extends Entity>(
  columns: ColumnDef<T>[],
): ColumnDef<T>[] {
  return columns.map<ColumnDef<T>>((column) => {
    const id =
      column.id ?? ("accessorKey" in column ? String(column.accessorKey) : "");
    if (id === "select")
      return {
        ...column,
        id,
        enableHiding: false,
        enableResizing: false,
        header: ({ table }) => <TableSelectHeader table={table} />,
        cell: ({ row, table }) => <TableRowCheckbox row={row} table={table} />,
      };
    if (id === "actions" || id === "icon")
      return { ...column, enableHiding: false, enableResizing: false };
    const sortable = [
      "sync",
      "count",
      "bookmarks",
      "extensions",
      "type",
      "source",
      "compat",
      "protocol",
      "hostPort",
    ].includes(id);
    return {
      ...column,
      minSize: 48,
      maxSize: 1600,
      enableResizing: true,
      enableHiding: id !== "name",
      ...(sortable
        ? { accessorFn: (row: T) => extraValue(row, id), enableSorting: true }
        : {}),
    };
  });
}

const NO_FILTERS: never[] = [];

export function useEntityTableTools<T extends Entity>(
  id: EntityTableId,
  data: T[],
  setSelection: Dispatch<SetStateAction<RowSelectionState>>,
  columns: ColumnDef<T>[],
  /** Filters of this table's own, offered before the shared ones. */
  ownFilters: TableFilter<T>[] = NO_FILTERS,
) {
  const { t } = useTranslation();
  const view = useTablePreferences(id);
  const [width, setWidth] = useState(1024);
  const labels = useMemo(
    () =>
      Object.entries(LABELS[id]).map(([columnId, key]) => ({
        id: columnId,
        label: t(key),
        hideable: columnId !== "name",
      })),
    [id, t],
  );
  const definitions = useMemo<TableFilter<T>[]>(() => {
    const result: TableFilter<T>[] = [
      ...ownFilters,
      {
        id: "sync",
        label: t("proxies.management.syncCol"),
        value: (row) => (row.sync_enabled ? "enabled" : "disabled"),
        options: [
          { value: "enabled", label: t("tables.enabled") },
          { value: "disabled", label: t("tables.disabled") },
        ],
      },
    ];
    const extra =
      id === "proxies"
        ? "protocol"
        : id === "vpns"
          ? "type"
          : id === "extensions"
            ? "source"
            : null;
    if (extra) {
      const values = [
        ...new Set(data.map((row) => String(extraValue(row, extra)))),
      ].sort();
      result.push({
        id: extra,
        label: t(LABELS[id][extra]),
        value: (row) => String(extraValue(row, extra)),
        options: values.map((value) => ({
          value,
          label:
            extra === "source"
              ? t(
                  value === "linked"
                    ? "extensions.source.linked"
                    : value === "unpacked"
                      ? "extensions.source.unpacked"
                      : "extensions.source.archive",
                )
              : extra === "protocol"
                ? proxyProtocolToken(value).toUpperCase()
                : value.toUpperCase(),
        })),
      });
    }
    return result;
  }, [id, data, t, ownFilters]);
  const filters = useTableFilters(data, entitySearch, definitions, id);
  // Rows a filter hides stay selected; rows that no longer exist do not.
  useLayoutEffect(() => {
    const existing = new Set(data.map((row) => row.id));
    setSelection((prev) => {
      const ids = Object.keys(prev).filter((id) => prev[id]);
      return ids.every((id) => existing.has(id))
        ? prev
        : Object.fromEntries(
            ids.filter((id) => existing.has(id)).map((id) => [id, true]),
          );
    });
  }, [data, setSelection]);
  const visibility = useFittedVisibility(id, width, columns, view.preferences);
  return { view, labels, filters, visibility, setWidth };
}

/**
 * Above this many rows, rows enter, leave and move without animating, and
 * only the rows near the view are in the page.
 */
const ANIMATED_ROW_LIMIT = 60;

interface EntityRowProps<T extends Entity> {
  row: Row<T>;
  index: number;
  rowHeight: number;
  selected: boolean;
  /** The column of the table's one tab stop, when it is in this row. */
  activeColumn: string | null;
  /** The visible columns: new definitions or a new set draw the cells again. */
  columns: Column<T>[];
  sizing: Record<string, number>;
  cellProps: RefObject<ReturnType<typeof useTableKeyboard>["cellProps"]>;
  /**
   * `animated` rows enter, leave and move; `instant` rows do it at once
   * (reduced motion); `plain` rows are a long table's, with no presence.
   */
  motion: "animated" | "instant" | "plain";
}

/**
 * One row. It draws again only when one of its own props changes, so a
 * scroll or a keystroke in the filter redraws the rows that changed, not
 * every row.
 */
const EntityRow = memo(function EntityRow<T extends Entity>({
  row,
  index,
  rowHeight,
  selected,
  sizing,
  cellProps,
  motion: rowMotion,
}: EntityRowProps<T>) {
  const cells = (
    <RowNameProvider name={row.original.name}>
      {row.getVisibleCells().map((cell, columnIndex) => (
        <TableCell
          key={cell.id}
          role="gridcell"
          aria-colindex={columnIndex + 1}
          {...cellProps.current(row.id, cell.column.id)}
          className={cn(DATA_TABLE_CLASSES.cell, "relative max-w-0")}
          style={{
            width:
              cell.column.id === "name" && !sizing.name
                ? undefined
                : cell.column.getSize(),
          }}
        >
          {flexRender(cell.column.columnDef.cell, cell.getContext())}
        </TableCell>
      ))}
    </RowNameProvider>
  );
  const shared = {
    "data-slot": "table-row",
    role: "row",
    "aria-rowindex": index + 2,
    "aria-selected": selected,
    "data-table-row": row.id,
    "data-state": selected ? "selected" : undefined,
    className: DATA_TABLE_CLASSES.row,
    style: { height: rowHeight },
  };
  if (rowMotion === "plain") return <tr {...shared}>{cells}</tr>;
  const animated = rowMotion === "animated";
  return (
    <motion.tr
      {...shared}
      layout={animated ? "position" : false}
      initial={animated ? { opacity: 0.5 } : false}
      animate={{ opacity: 1 }}
      exit={{
        opacity: 0,
        transition: {
          duration: animated ? MOTION_DURATION.fast : 0,
        },
      }}
      transition={{
        opacity: {
          duration: MOTION_DURATION.base,
          ease: MOTION_EASE_OUT,
        },
        layout: MOTION_SPRING.position,
      }}
    >
      {cells}
    </motion.tr>
  );
}) as <T extends Entity>(props: EntityRowProps<T>) => ReactNode;

/** The rows on screen, without the overscan drawn around them. */
export type VisibleRows = { startIndex: number; endIndex: number } | null;

/**
 * The rows of a long table near the view, with spacer rows for the rest.
 * Scrolling draws this list again, not the table around it.
 */
export function VirtualRows<T extends RowData>({
  rows,
  rowHeight,
  colSpan,
  scrollRef,
  scrollToIndex,
  renderRow,
  wrapRows = (drawn) => drawn,
}: {
  rows: Row<T>[];
  rowHeight: number;
  colSpan: number;
  scrollRef: RefObject<HTMLDivElement | null>;
  scrollToIndex: RefObject<((index: number) => void) | null>;
  renderRow: (row: Row<T>, index: number, visible: VisibleRows) => ReactNode;
  /** Wraps the drawn rows, for a presence that animates them. */
  wrapRows?: (drawn: ReactNode[]) => ReactNode;
}) {
  const virtualizer = useVirtualizer({
    count: rows.length,
    getScrollElement: () => scrollRef.current,
    estimateSize: () => rowHeight,
    overscan: 8,
  });
  scrollToIndex.current = (index) =>
    virtualizer.scrollToIndex(index, { align: "auto" });
  useEffect(
    () => () => {
      scrollToIndex.current = null;
    },
    [scrollToIndex],
  );
  const measuredHeight = useRef(rowHeight);
  useEffect(() => {
    if (measuredHeight.current === rowHeight) return;
    measuredHeight.current = rowHeight;
    virtualizer.measure();
  }, [rowHeight, virtualizer]);
  const items = virtualizer.getVirtualItems();
  const visible = virtualizer.range;
  const paddingTop = items.length > 0 ? items[0].start : 0;
  const paddingBottom =
    items.length > 0
      ? virtualizer.getTotalSize() - items[items.length - 1].end
      : 0;
  return (
    <>
      {paddingTop > 0 && (
        <tr aria-hidden="true" tabIndex={-1} style={{ height: paddingTop }}>
          <td colSpan={colSpan} />
        </tr>
      )}
      {wrapRows(
        items.map((item) => renderRow(rows[item.index], item.index, visible)),
      )}
      {paddingBottom > 0 && (
        <tr aria-hidden="true" tabIndex={-1} style={{ height: paddingBottom }}>
          <td colSpan={colSpan} />
        </tr>
      )}
    </>
  );
}

export function ManagedDataTable<T extends Entity>({
  table,
  tools,
  loading,
  emptyText = "",
  empty,
}: {
  table: Table<T>;
  tools: ReturnType<typeof useEntityTableTools<T>>;
  loading: boolean;
  emptyText?: string;
  /** Takes the place of the table, controls included, while nothing exists. */
  empty?: ReactNode;
}) {
  const { t } = useTranslation();
  const { view, labels, filters, setWidth } = tools;
  const scrollRef = useRef<HTMLDivElement | null>(null);
  const scrollToIndex = useRef<((index: number) => void) | null>(null);
  const keyboard = useTableKeyboard(table, {
    scrollToIndex: (index) => scrollToIndex.current?.(index),
  });
  const cellProps = useRef(keyboard.cellProps);
  cellProps.current = keyboard.cellProps;
  const motionAllowed = useMotionAllowed();
  const resizeRef = useCallback(
    (element: HTMLDivElement | null) => {
      if (!element) return;
      const observer = new ResizeObserver(() => setWidth(element.clientWidth));
      setWidth(element.clientWidth);
      observer.observe(element);
      return () => observer.disconnect();
    },
    [setWidth],
  );
  const rows = table.getRowModel().rows;
  const virtual = rows.length > ANIMATED_ROW_LIMIT;
  const visibleColumns = table.getVisibleLeafColumns();
  const rowHeight = view.preferences.density === "comfortable" ? 48 : 36;
  const sized =
    Object.keys(view.preferences.sizing).length > 0 ||
    Object.values(view.preferences.visibility).some(Boolean);
  const minWidth = sized
    ? visibleColumns.reduce(
        (sum, column) =>
          sum +
          (column.id === "name" && !view.preferences.sizing.name
            ? NAME_MIN_WIDTH
            : column.getSize()),
        0,
      )
    : undefined;
  const renderRow = (row: Row<T>, index: number) => (
    <EntityRow
      key={row.id}
      row={row}
      index={index}
      rowHeight={rowHeight}
      selected={row.getIsSelected()}
      activeColumn={
        keyboard.activeCell?.rowId === row.id
          ? keyboard.activeCell.columnId
          : null
      }
      columns={visibleColumns}
      sizing={view.preferences.sizing}
      cellProps={cellProps}
      motion={virtual ? "plain" : motionAllowed ? "animated" : "instant"}
    />
  );
  if (!loading && filters.total === 0 && empty)
    return (
      <div
        ref={resizeRef}
        data-table-id={view.id}
        className="flex min-h-0 flex-1 flex-col"
      >
        {empty}
      </div>
    );
  return (
    <div
      ref={resizeRef}
      data-table-id={view.id}
      className="flex min-h-0 flex-1 flex-col gap-3"
    >
      <div className="flex flex-wrap items-start justify-between gap-2">
        <TableFilterControls
          {...filters}
          count={rows.length}
          onReset={filters.reset}
        />
        <TableViewControls table={table} view={view} labels={labels} />
      </div>
      <FadingScrollArea
        ref={scrollRef}
        className={cn(
          "min-h-0 flex-1",
          tableSelectionCounts(table).selected > 0 &&
            "pb-[calc(var(--table-action-bar-height,56px)+32px)]",
        )}
        style={{ "--scroll-fade-top-offset": "32px" } as React.CSSProperties}
      >
        <TableElement
          ref={keyboard.tableRef}
          role="grid"
          aria-label={t("tables.dataTable")}
          aria-rowcount={rows.length + 1}
          aria-colcount={visibleColumns.length}
          onKeyDown={keyboard.onKeyDown}
          onKeyDownCapture={keyboard.onKeyDownCapture}
          className={cn(DATA_TABLE_CLASSES.table, "w-full")}
          style={{ minWidth, width: minWidth }}
          containerClassName="overflow-visible"
        >
          <TableHeader className={DATA_TABLE_CLASSES.header}>
            {table.getHeaderGroups().map((group) => (
              <TableRow
                key={group.id}
                role="row"
                aria-rowindex={1}
                className={DATA_TABLE_CLASSES.headerRow}
              >
                {group.headers.map((header, index) => (
                  <TableHead
                    key={header.id}
                    role="columnheader"
                    aria-colindex={index + 1}
                    aria-sort={
                      header.column.getIsSorted() === "asc"
                        ? "ascending"
                        : header.column.getIsSorted() === "desc"
                          ? "descending"
                          : undefined
                    }
                    className={DATA_TABLE_CLASSES.head}
                    style={{
                      width:
                        header.column.id === "name" &&
                        !view.preferences.sizing.name
                          ? undefined
                          : header.column.getSize(),
                    }}
                  >
                    {flexRender(
                      header.column.columnDef.header,
                      header.getContext(),
                    )}
                    <TableColumnResizer
                      header={header}
                      label={
                        labels.find((column) => column.id === header.column.id)
                          ?.label ?? ""
                      }
                      disabled={!view.loaded}
                    />
                  </TableHead>
                ))}
              </TableRow>
            ))}
          </TableHeader>
          <TableBody>
            {loading ? (
              Array.from({ length: 5 }, (_, index) => (
                <TableRow
                  key={`loading-${index}`}
                  className={DATA_TABLE_CLASSES.row}
                >
                  <TableCell
                    colSpan={visibleColumns.length}
                    style={{ height: rowHeight }}
                  >
                    <Skeleton
                      className="h-3"
                      style={{ width: `${66 - ((index * 13) % 30)}%` }}
                    />
                  </TableCell>
                </TableRow>
              ))
            ) : virtual ? (
              <VirtualRows
                rows={rows}
                rowHeight={rowHeight}
                colSpan={visibleColumns.length}
                scrollRef={scrollRef}
                scrollToIndex={scrollToIndex}
                renderRow={renderRow}
              />
            ) : (
              <AnimatePresence initial={false}>
                {rows.map(renderRow)}
              </AnimatePresence>
            )}
            {!loading && rows.length === 0 && (
              <TableRow className={DATA_TABLE_CLASSES.row}>
                <TableCell
                  colSpan={visibleColumns.length}
                  className="py-12 text-center text-muted-foreground"
                >
                  <p>{filters.total ? t("tables.noResults") : emptyText}</p>
                  {filters.total > 0 && (
                    <Button
                      variant="soft"
                      size="sm"
                      className="mt-3 rounded-lg"
                      onClick={filters.reset}
                    >
                      {t("tables.clearFilters")}
                    </Button>
                  )}
                </TableCell>
              </TableRow>
            )}
          </TableBody>
        </TableElement>
      </FadingScrollArea>
    </div>
  );
}
