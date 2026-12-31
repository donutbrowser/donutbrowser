import { flexRender } from "@tanstack/react-table";
import type { LegacyRow as Row } from "@tanstack/react-table/legacy";
import { AnimatePresence, motion } from "motion/react";
import * as React from "react";
import {
  hasLocalWindow,
  showRowWindow,
  toggleRowRun,
} from "@/components/profile-list/row-runtime";
import type { ProfileListMeta } from "@/components/profile-list/types";
import {
  RowPresence,
  useRowEntrance,
} from "@/components/profile-table/row-presence";
import { DATA_TABLE_CLASSES } from "@/components/table-controls";
import { TableCell } from "@/components/ui/table";
import { MOTION_EASE_OUT, MOTION_SPRING_POSITION } from "@/lib/motion";
import { cn } from "@/lib/utils";
import type { BrowserProfile } from "@/types";

type CellProps = (
  rowId: string,
  columnId: string,
) => {
  "data-table-column": string;
  tabIndex: number;
  onFocus: () => void;
};

interface ProfileRowProps {
  row: Row<BrowserProfile>;
  meta: ProfileListMeta;
  rowIndex: number;
  rowHeight: number;
  selected: boolean;
  inspected: boolean;
  moving: boolean;
  crossOsTitle: string | undefined;
  /**
   * The column of the table's one tab stop, when it is in this row. Read by
   * the memo only: the cells take their tab stop from `cellPropsRef`.
   */
  activeColumn: string | null;
  cellPropsRef: React.RefObject<CellProps>;
  /** The visible column ids, read by the memo: a change redraws the cells. */
  columnsKey: string;
  columnWidth: (id: string, sizePx: number) => string;
  sizing: Record<string, number>;
  layoutDependency: string;
  /** Set only in the moment rows enter after a load or an order change. */
  riseKind: "load" | "change" | null;
  riseIndex: number;
  /** Set while a new profile's row flashes once. */
  flashAt: number | null;
  fades: (id: string) => boolean;
}

/**
 * One table row. Memoized: it re-renders when its profile, the table meta,
 * its selection, focus, motion or the column layout change, and never for
 * a parent render that changed none of them. A row that left the data stays
 * while it fades (`present` false, kept by `RowExits`).
 */
export const ProfileTableRow = React.memo(function ProfileTableRow({
  present = true,
  onExited,
  ...row
}: ProfileRowProps & {
  present?: boolean;
  onExited?: () => void;
}) {
  // Rows that move get a new layoutDependency, so no row needs a fresh
  // presence context per render.
  return (
    <AnimatePresence
      mode="popLayout"
      initial={useRowEntrance()}
      presenceAffectsLayout={false}
      onExitComplete={onExited}
    >
      {present && <ProfileRowBody {...row} />}
    </AnimatePresence>
  );
});

function ProfileRowBody({
  ref,
  row,
  meta,
  rowIndex,
  rowHeight,
  selected,
  inspected,
  moving,
  crossOsTitle,
  cellPropsRef,
  columnWidth,
  sizing,
  layoutDependency,
  riseKind,
  riseIndex,
  flashAt,
  fades,
}: ProfileRowProps & { ref?: React.Ref<HTMLTableRowElement> }) {
  const rise =
    riseKind === "load"
      ? riseIndex < 8
        ? {
            initial: { opacity: 0.6, y: 4 },
            duration: 0.2,
            delay: riseIndex * 0.02,
          }
        : null
      : riseKind === "change"
        ? {
            initial: { opacity: 0.5, y: 4 },
            duration: 0.14,
            delay: Math.min(riseIndex * 0.015, 0.15),
          }
        : null;
  const flashing = flashAt !== null;
  return (
    <RowPresence ref={ref} fades={() => fades(row.id)}>
      {(rowRef) => (
        <motion.tr
          ref={rowRef}
          data-slot="table-row"
          role="row"
          aria-rowindex={rowIndex + 2}
          aria-selected={selected}
          data-table-row={row.id}
          data-profile-id={row.id}
          data-inspected={inspected ? "true" : undefined}
          data-moving={moving ? "true" : undefined}
          data-state={selected ? "selected" : undefined}
          title={crossOsTitle}
          style={{ height: `${rowHeight}px` }}
          className={cn(
            "transition-colors data-[motion-pop-id]:table data-[motion-pop-id]:table-fixed",
            DATA_TABLE_CLASSES.row,
            "overflow-visible",
            crossOsTitle !== undefined && "opacity-60",
          )}
          layout="position"
          layoutDependency={layoutDependency}
          initial={rise ? rise.initial : false}
          animate={{ opacity: 1, y: 0 }}
          transition={{
            duration: rise?.duration ?? 0,
            delay: rise?.delay ?? 0,
            ease: MOTION_EASE_OUT,
            layout: MOTION_SPRING_POSITION,
          }}
          onDoubleClick={(event) => {
            const target = event.target as HTMLElement;
            const control = target.closest(
              'button, a, input, textarea, [role="checkbox"], [role="combobox"], [role="button"]',
            );
            if (control && !control.hasAttribute("data-row-name")) return;
            window.getSelection()?.removeAllRanges();
            if (hasLocalWindow(row.original, meta)) {
              showRowWindow(row.original, meta);
            } else {
              toggleRowRun(row.original, meta);
            }
          }}
        >
          {row.getVisibleCells().map((cell, columnIndex) => (
            <TableCell
              key={cell.id}
              role="gridcell"
              aria-colindex={columnIndex + 1}
              {...cellPropsRef.current(row.id, cell.column.id)}
              className={cn(
                DATA_TABLE_CLASSES.cell,
                "overflow-visible",
                flashing && "relative",
              )}
              style={{
                width:
                  cell.column.columnDef.meta?.flexWidth &&
                  !sizing[cell.column.id]
                    ? undefined
                    : columnWidth(cell.column.id, cell.column.getSize()),
              }}
            >
              {flashing && (
                <motion.span
                  key={flashAt}
                  aria-hidden="true"
                  data-slot="profile-row-flash"
                  className="pointer-events-none absolute inset-0 rounded-[inherit] bg-primary/12"
                  initial={{ opacity: 1 }}
                  animate={{ opacity: 0 }}
                  transition={{ duration: 0.9, ease: MOTION_EASE_OUT }}
                />
              )}
              {flexRender(cell.column.columnDef.cell, cell.getContext())}
            </TableCell>
          ))}
        </motion.tr>
      )}
    </RowPresence>
  );
}
