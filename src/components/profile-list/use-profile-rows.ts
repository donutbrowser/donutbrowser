import type {
  RowSelectionState,
  ColumnVisibilityState as VisibilityState,
} from "@tanstack/react-table";
import {
  type LegacyColumnDef as ColumnDef,
  getCoreRowModel,
  getSortedRowModel,
  useLegacyTable as useReactTable,
} from "@tanstack/react-table/legacy";
import * as React from "react";
import { withSortValues } from "@/components/profile-list/sort-values";
import type { ProfileListMeta } from "@/components/profile-list/types";
import type { ProfileList } from "@/components/profile-list/use-profile-list";
import { pinnedFirst, resolveTableVisibility } from "@/lib/table-tools";
import type { BrowserProfile } from "@/types";

/**
 * The profiles in their order, with the selection: one model for the table,
 * the grid, the sort menu and the selection bar.
 */
export function useProfileRows(
  list: ProfileList,
  layout: {
    columns: ColumnDef<BrowserProfile>[];
    columnVisibility: VisibilityState;
    meta: ProfileListMeta;
  },
) {
  const { order, route, agentEnabled } = list;
  const { view, pinned, shownIdsRef } = order;
  const { extensionGroups, selectedProfiles, onSelectedProfilesChange } =
    list.props;
  const { cookieBotUnlocked } = list.bot;
  const { storedProxies, vpnConfigs } = route;
  const { profileStatuses } = list;
  const columns = React.useMemo(
    () =>
      withSortValues(layout.columns, {
        storedProxies,
        vpnConfigs,
        extensionGroups,
        profileStatuses,
      }),
    [
      layout.columns,
      storedProxies,
      vpnConfigs,
      extensionGroups,
      profileStatuses,
    ],
  );
  const rowSelection = React.useMemo<RowSelectionState>(
    () => Object.fromEntries(selectedProfiles.map((id) => [id, true])),
    [selectedProfiles],
  );
  const handleRowSelectionChange = React.useCallback(
    (updater: React.SetStateAction<RowSelectionState>) => {
      onSelectedProfilesChange((previous) => {
        const selection = Object.fromEntries(
          previous.map((id) => [id, true as const]),
        );
        const next =
          typeof updater === "function" ? updater(selection) : updater;
        return Object.keys(next).filter((id) => next[id]);
      });
    },
    [onSelectedProfilesChange],
  );
  const table = useReactTable({
    data: order.orderedProfiles,
    columns,
    state: {
      sorting: view.preferences.sorting,
      rowSelection,
      columnVisibility: resolveTableVisibility(
        layout.columnVisibility,
        view.preferences.visibility,
        ["select", "actions", "name", "settings"],
        [
          "created_at",
          ...(cookieBotUnlocked ? [] : ["bot"]),
          ...(agentEnabled ? [] : ["agent"]),
        ],
      ),
      columnSizing: view.preferences.sizing,
    },
    onSortingChange: view.setSorting,
    onColumnSizingChange: view.setSizing,
    columnResizeMode: "onChange",
    onRowSelectionChange: handleRowSelectionChange,
    onColumnVisibilityChange: view.setVisibility,
    // Every row is selectable: bulk stop acts on running rows, bulk run on
    // stopped ones, and each action counts the rows it applies to.
    enableRowSelection: true,
    getSortedRowModel: getSortedRowModel(),
    getCoreRowModel: getCoreRowModel(),
    getRowId: (row) => row.id,
    meta: layout.meta,
  });

  const modelRows = table.getRowModel().rows;
  shownIdsRef.current = modelRows.map((row) => row.id);
  const sortedRows = React.useMemo(
    () => pinnedFirst(modelRows, pinned),
    [modelRows, pinned],
  );
  return { table, sortedRows };
}

export type ProfileRows = ReturnType<typeof useProfileRows>;
