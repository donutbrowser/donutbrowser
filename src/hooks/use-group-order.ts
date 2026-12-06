import { useCallback, useMemo, useRef } from "react";
import { useTablePreferences } from "@/hooks/use-table-preferences";
import { moveRows, orderRows } from "@/lib/table-views";

/**
 * The order of the groups: one order for the tabs on the Profiles page and
 * the rows of the Groups page, kept on this device with the Groups table's
 * preferences. `ready` turns true once it is read, so the tabs do not jump.
 */
export function useGroupOrder<T extends { id: string }>(groups: T[]) {
  const view = useTablePreferences("groups");
  const { rowOrder, setRowOrder } = view;
  const ordered = useMemo(
    () => orderRows(groups, rowOrder),
    [groups, rowOrder],
  );
  const latest = useRef({ groups, rowOrder });
  latest.current = { groups, rowOrder };

  /** Puts `moving` before or after `target`, as `shown` lists the groups. */
  const move = useCallback(
    (
      shown: readonly string[],
      moving: readonly string[],
      target: string,
      after: boolean,
    ) => {
      const { groups: all, rowOrder: order } = latest.current;
      setRowOrder(
        moveRows({
          order,
          all: all.map((group) => group.id),
          shown,
          moving,
          target,
          after,
        }),
      );
    },
    [setRowOrder],
  );

  return {
    groups: ordered,
    ready: view.loaded || view.error !== null,
    setOrder: setRowOrder,
    move,
  };
}
