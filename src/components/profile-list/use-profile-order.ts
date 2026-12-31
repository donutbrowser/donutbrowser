import * as React from "react";
import { useTablePreferences } from "@/hooks/use-table-preferences";
import { togglePins } from "@/lib/table-tools";
import { moveRows, orderRows } from "@/lib/table-views";
import type { BrowserProfile } from "@/types";

/**
 * The order of the profiles that no column sort decides: the dragged order,
 * and the pinned ones above the rest. Both live on this device only.
 */
export function useProfileOrder(
  profiles: BrowserProfile[],
  allProfiles: BrowserProfile[],
) {
  const view = useTablePreferences("profiles");
  const pinned = React.useMemo(() => new Set(view.pinned), [view.pinned]);
  const togglePinned = React.useCallback(
    (ids: string[]) => {
      if (ids.length > 0) view.setPinned(togglePins(view.pinned, ids));
    },
    [view.pinned, view.setPinned],
  );
  const rowOrder = view.rowOrder;
  const orderedProfiles = React.useMemo(
    () => orderRows(profiles, rowOrder),
    [profiles, rowOrder],
  );
  // The rows in the table's own order (a column sort, else the dragged
  // order) before pins lift theirs: the order a move rewrites.
  const shownIdsRef = React.useRef<string[]>([]);
  const reorderRef = React.useRef({ rowOrder, allProfiles });
  reorderRef.current = { rowOrder, allProfiles };
  const setRowOrder = view.setRowOrder;
  const reorderProfiles = React.useCallback(
    (profileIds: string[], targetId: string, after: boolean) => {
      const { rowOrder: order, allProfiles: all } = reorderRef.current;
      setRowOrder(
        moveRows({
          order,
          all: all.map((profile) => profile.id),
          shown: shownIdsRef.current,
          moving: profileIds,
          target: targetId,
          after,
        }),
      );
    },
    [setRowOrder],
  );

  return {
    view,
    pinned,
    togglePinned,
    orderedProfiles,
    shownIdsRef,
    reorderProfiles,
  };
}
