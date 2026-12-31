import { flexRender } from "@tanstack/react-table";
import type { LegacyRow as Row } from "@tanstack/react-table/legacy";
import * as React from "react";
import { useTranslation } from "react-i18next";
import { tableSelectionCounts } from "@/components/data-table-action-bar";
import { VirtualRows, type VisibleRows } from "@/components/managed-data-table";
import { useProfileGroupDrag } from "@/components/profile-group-drag";
import { ListEmptyState } from "@/components/profile-list/list-empty-state";
import { RowMenu } from "@/components/profile-list/row-menu";
import { getRowRuntime } from "@/components/profile-list/row-runtime";
import { useNewProfile } from "@/components/profile-list/use-new-profile";
import type { ProfileList } from "@/components/profile-list/use-profile-list";
import type { ProfileRows } from "@/components/profile-list/use-profile-rows";
import {
  profileIdAt,
  useRowKeys,
} from "@/components/profile-list/use-row-keys";
import type { ProfileTableMeta } from "@/components/profile-table/columns";
import { RowExits } from "@/components/profile-table/row-presence";
import { ProfileTableRow } from "@/components/profile-table/table-row";
import {
  NAME_MIN_WIDTH,
  useColumnFit,
} from "@/components/profile-table/use-column-fit";
import {
  DATA_TABLE_CLASSES,
  TableColumnResizer,
} from "@/components/table-controls";
import { Skeleton } from "@/components/ui/skeleton";
import {
  Table,
  TableBody,
  TableCell,
  TableHead,
  TableHeader,
  TableRow,
} from "@/components/ui/table";
import { useScrollFade } from "@/hooks/use-scroll-fade";
import { useTableKeyboard } from "@/hooks/use-table-tools";
import { getOSDisplayName, isCrossOsProfile } from "@/lib/browser-utils";
import { type CoachAnchorId, tipAnchor } from "@/lib/coach-mark";
import { cn } from "@/lib/utils";
import type { BrowserProfile } from "@/types";

/** The column headers a feature tip can point at. */
const COLUMN_ANCHORS: Partial<Record<string, CoachAnchorId>> = {
  state: "column-state",
  proxy: "column-proxy",
  ext: "column-ext",
  dns: "column-dns",
  agent: "column-agent",
};

function columnAnchor(columnId: string) {
  const anchor = COLUMN_ANCHORS[columnId];
  return anchor ? tipAnchor(anchor) : {};
}

/** Rows animate on sort, filter and group changes only while in view. */
const MAX_ANIMATED_ROWS = 30;

/** The profiles as a table: one row each, with the columns that fit. */
export function ProfileTable({
  list,
  rows,
  layout,
  meta: tableMeta,
  onWidthChange,
}: {
  list: ProfileList;
  rows: ProfileRows;
  layout: ReturnType<typeof useColumnFit>;
  meta: ProfileTableMeta;
  /** Told the width of the list, which decides the columns. */
  onWidthChange: (width: number) => void;
}) {
  const { t } = useTranslation();
  const { isLoading = false } = list.props;
  const { allProfiles, profilesById, motionAllowed, rights, startRename } =
    list;
  const { view } = list.order;
  const { table, sortedRows } = rows;
  const { columnWidth, columnLabels } = layout;
  const profileDrag = useProfileGroupDrag();
  const scrollParentRef = React.useRef<HTMLDivElement | null>(null);
  useScrollFade(scrollParentRef);

  React.useEffect(() => {
    const el = scrollParentRef.current;
    if (!el) return;
    const update = () => {
      onWidthChange(Math.round(el.clientWidth / 8) * 8);
    };
    update();
    const ro = new ResizeObserver(update);
    ro.observe(el);
    return () => {
      ro.disconnect();
    };
  }, [onWidthChange]);

  // The virtual row estimate must match the selected row height.
  const ROW_HEIGHT = view.preferences.density === "comfortable" ? 48 : 36;
  const scrollToIndex = React.useRef<((index: number) => void) | null>(null);

  const keyboard = useTableKeyboard(table, {
    scrollToIndex: (index) => scrollToIndex.current?.(index),
    edit: (rowId, columnId) => {
      if (columnId !== "name") return false;
      const profile = profilesById.get(rowId);
      if (
        !profile ||
        isCrossOsProfile(profile) ||
        !rights.may("edit", profile) ||
        getRowRuntime(profile, tableMeta).isRuntimeLocked
      )
        return true;
      startRename(profile);
      return true;
    },
  });

  const menuOpenedByKeyboard = React.useRef(false);
  const takeRowKey = useRowKeys(list, rows, {
    axis: "y",
    onMenuKey: () => {
      menuOpenedByKeyboard.current = true;
    },
  });

  // Row keys on top of the cell navigation of useTableKeyboard. Enter on the
  // name opens the details.
  const handleTableKeyDown = (event: React.KeyboardEvent<HTMLTableElement>) => {
    const target = event.target as HTMLElement;
    const editable = target.matches(
      'input, textarea, select, [contenteditable="true"]',
    );
    const rowId = profileIdAt(target);
    const profile = rowId ? profilesById.get(rowId) : undefined;
    const cell = target.closest<HTMLElement>("[data-table-column]");
    const onCell = cell !== null && cell === target;
    if (!editable) {
      if (takeRowKey(event, profile, onCell)) return;
      if (
        profile &&
        onCell &&
        event.key === "Enter" &&
        cell.dataset.tableColumn === "name" &&
        !(event.metaKey || event.ctrlKey || event.shiftKey || event.altKey)
      ) {
        event.preventDefault();
        list.openDetails(profile, "keyboard");
        return;
      }
    }
    keyboard.onKeyDown(event);
  };

  // Row motion. Rows slide to their new place when the order changes (sort,
  // filter, group, a row added or removed), never on scroll; rows that come
  // into view with the change rise in. The first rows after the skeletons
  // grow out of them.
  const rowOrderKey = React.useMemo(
    () => sortedRows.map((row) => row.id).join(","),
    [sortedRows],
  );
  const sawSkeletonRef = React.useRef(false);
  const hadRowsRef = React.useRef(false);
  if (isLoading && sortedRows.length === 0) sawSkeletonRef.current = true;
  const entrance = React.useMemo(() => {
    const kind: "load" | "change" | null = !rowOrderKey
      ? null
      : hadRowsRef.current
        ? "change"
        : sawSkeletonRef.current
          ? "load"
          : null;
    return { kind, at: performance.now() };
  }, [rowOrderKey]);
  React.useEffect(() => {
    if (rowOrderKey) hadRowsRef.current = true;
  }, [rowOrderKey]);
  const allIdsRef = React.useRef(profilesById);
  allIdsRef.current = profilesById;
  const motionAllowedRef = React.useRef(motionAllowed);
  motionAllowedRef.current = motionAllowed;

  const flash = useNewProfile({
    allProfiles,
    shown: sortedRows,
    isLoading,
    scrollToIndex,
  });

  const minimumWidth =
    Object.keys(view.preferences.sizing).length ||
    Object.values(view.preferences.visibility).some(Boolean)
      ? table
          .getVisibleLeafColumns()
          .reduce(
            (total, column) =>
              total +
              (column.id === "name" && !view.preferences.sizing.name
                ? NAME_MIN_WIDTH
                : parseFloat(columnWidth(column.id, column.getSize()))),
            0,
          )
      : undefined;

  // What the memoized rows read. A row re-renders only when one of its own
  // props changes: a parent render with the same data leaves it alone.
  const cellPropsRef = React.useRef(keyboard.cellProps);
  cellPropsRef.current = keyboard.cellProps;
  const visibleColumnIds = table
    .getVisibleLeafColumns()
    .map((column) => column.id);
  const visibleColumnsKey = visibleColumnIds.join(",");
  const rowFades = React.useCallback(
    (id: string) => motionAllowedRef.current && !allIdsRef.current.has(id),
    [],
  );

  const wrapRows = (drawn: React.ReactNode[]) => (
    <RowExits fades={rowFades}>{drawn}</RowExits>
  );
  // Called again on each scroll, not only when this table renders: the
  // entrance is read at that moment.
  const renderRow = (
    row: Row<BrowserProfile>,
    index: number,
    visible: VisibleRows,
  ) => {
    const crossOsTitle = isCrossOsProfile(row.original)
      ? t("crossOs.viewOnly", {
          os: getOSDisplayName(
            row.original.host_os || row.original.wayfern_config?.os || "",
          ),
        })
      : undefined;
    const viewIndex = index - (visible?.startIndex ?? 0);
    const animated =
      motionAllowed &&
      visible !== null &&
      index >= visible.startIndex &&
      index <= visible.endIndex &&
      viewIndex < MAX_ANIMATED_ROWS;
    const riseKind =
      animated &&
      entrance.kind !== null &&
      performance.now() - entrance.at < 300
        ? entrance.kind
        : null;
    return (
      <ProfileTableRow
        key={row.id}
        row={row}
        meta={tableMeta}
        rowIndex={index}
        rowHeight={ROW_HEIGHT}
        selected={row.getIsSelected()}
        inspected={list.info.profile?.id === row.id}
        moving={profileDrag?.movingIds.has(row.id) ?? false}
        crossOsTitle={crossOsTitle}
        activeColumn={
          keyboard.activeCell?.rowId === row.id
            ? keyboard.activeCell.columnId
            : null
        }
        cellPropsRef={cellPropsRef}
        columnsKey={visibleColumnsKey}
        columnWidth={columnWidth}
        sizing={view.preferences.sizing}
        layoutDependency={animated ? rowOrderKey : "still"}
        riseKind={riseKind}
        riseIndex={riseKind ? viewIndex : 0}
        flashAt={motionAllowed && flash?.id === row.id ? flash.at : null}
        fades={rowFades}
      />
    );
  };

  return (
    <div
      ref={scrollParentRef}
      className={cn(
        "scroll-fade relative min-h-0 min-w-0 flex-1 overflow-auto",
        tableSelectionCounts(table).selected > 0 &&
          "pb-[calc(var(--table-action-bar-height,56px)+32px)]",
      )}
      style={
        {
          // Sticky table header is 32px tall (h-8); shift the top
          // fade band below it so the header stays fully opaque and
          // only body rows fade as they scroll past.
          "--scroll-fade-top-offset": "32px",
        } as React.CSSProperties
      }
    >
      <Table
        ref={keyboard.tableRef}
        role="grid"
        aria-label={t("profiles.title")}
        aria-rowcount={sortedRows.length + 1}
        aria-colcount={table.getVisibleLeafColumns().length}
        onKeyDown={handleTableKeyDown}
        onKeyDownCapture={keyboard.onKeyDownCapture}
        className={DATA_TABLE_CLASSES.table}
        style={{ minWidth: minimumWidth, width: minimumWidth }}
        containerClassName="overflow-visible"
      >
        <TableHeader
          className={cn(DATA_TABLE_CLASSES.header, "overflow-visible")}
        >
          {table.getHeaderGroups().map((headerGroup) => (
            <TableRow
              key={headerGroup.id}
              className={cn(DATA_TABLE_CLASSES.headerRow, "overflow-visible")}
            >
              {headerGroup.headers.map((header) => {
                return (
                  <TableHead
                    key={header.id}
                    role="columnheader"
                    {...columnAnchor(header.column.id)}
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
                        header.column.columnDef.meta?.flexWidth &&
                        !view.preferences.sizing[header.column.id]
                          ? undefined
                          : columnWidth(
                              header.column.id,
                              header.column.getSize(),
                            ),
                    }}
                  >
                    {header.isPlaceholder
                      ? null
                      : flexRender(
                          header.column.columnDef.header,
                          header.getContext(),
                        )}
                    <TableColumnResizer
                      header={header}
                      label={
                        columnLabels.find(
                          (column) => column.id === header.column.id,
                        )?.label ?? ""
                      }
                      disabled={!view.loaded}
                    />
                  </TableHead>
                );
              })}
            </TableRow>
          ))}
        </TableHeader>
        <RowMenu list={list} openedByKeyboard={menuOpenedByKeyboard}>
          <TableBody className="overflow-visible">
            {sortedRows.length === 0 ? (
              isLoading ? (
                Array.from({ length: 8 }, (_, i) => (
                  <TableRow
                    key={`skeleton-${i}`}
                    className={DATA_TABLE_CLASSES.row}
                    style={{ height: `${ROW_HEIGHT}px` }}
                  >
                    <TableCell
                      colSpan={table.getVisibleLeafColumns().length}
                      className="py-0"
                    >
                      <div className="flex items-center gap-3">
                        <Skeleton className="size-7 shrink-0 rounded-md" />
                        <Skeleton
                          className="h-3"
                          style={{ width: `${30 + ((i * 17) % 40)}%` }}
                        />
                        <div className="flex-1" />
                        <Skeleton className="h-3 w-16" />
                        <Skeleton className="h-3 w-10" />
                      </div>
                    </TableCell>
                  </TableRow>
                ))
              ) : list.isEmpty ? null : (
                <TableRow className={DATA_TABLE_CLASSES.row}>
                  <TableCell
                    colSpan={table.getVisibleLeafColumns().length}
                    className="py-16"
                  >
                    <ListEmptyState list={list} />
                  </TableCell>
                </TableRow>
              )
            ) : (
              <VirtualRows
                rows={sortedRows}
                rowHeight={ROW_HEIGHT}
                colSpan={table.getVisibleLeafColumns().length}
                scrollRef={scrollParentRef}
                scrollToIndex={scrollToIndex}
                renderRow={renderRow}
                wrapRows={wrapRows}
              />
            )}
          </TableBody>
        </RowMenu>
      </Table>
    </div>
  );
}
