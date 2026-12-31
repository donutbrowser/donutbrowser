import * as React from "react";
import { toggleRowRun } from "@/components/profile-list/row-runtime";
import type { ProfileList } from "@/components/profile-list/use-profile-list";
import type { ProfileRows } from "@/components/profile-list/use-profile-rows";
import { reorderStep } from "@/components/row-reorder";
import { isMacOS } from "@/lib/platform";
import { isKey } from "@/lib/shortcuts";
import { stepRows } from "@/lib/table-views";
import type { BrowserProfile } from "@/types";

/** The profile whose row or tile holds an element. */
export function profileIdAt(target: EventTarget | null): string | undefined {
  return (target as HTMLElement | null)?.closest<HTMLElement>(
    "[data-profile-id]",
  )?.dataset.profileId;
}

/**
 * The keys that mean the same on a row and on a tile: Space selects, Delete
 * moves to the Trash, Mod+Enter launches or stops, Mod+A selects all,
 * Alt+Shift+Arrow moves the profile in the order, and Shift+F10 or the Menu
 * key opens the menu.
 */
export function useRowKeys(
  list: ProfileList,
  rows: ProfileRows,
  options: {
    /** The way the rows follow each other: down in the table, right in the grid. */
    axis: "x" | "y";
    /** Told before the menu opens, so the menu knows the keyboard opened it. */
    onMenuKey: () => void;
  },
) {
  const { meta, trashProfiles, order } = list;
  const { selectedProfiles, onSelectedProfilesChange } = list.props;
  const { sortedRows } = rows;

  /**
   * Answers whether it took the key. `onItem` is true when the row itself (or
   * its cell) has the focus, not a control in it.
   */
  return (
    event: React.KeyboardEvent<HTMLElement>,
    profile: BrowserProfile | undefined,
    onItem: boolean,
  ): boolean => {
    const target = event.target as HTMLElement;
    const mod = isMacOS() ? event.metaKey : event.ctrlKey;

    const step = reorderStep(event, options.axis);
    if (step) {
      if (!profile) return true;
      event.preventDefault();
      const shown = sortedRows.map((row) => row.id);
      const moving = selectedProfiles.includes(profile.id)
        ? shown.filter((id) => selectedProfiles.includes(id))
        : [profile.id];
      const place = stepRows(shown, moving, step);
      if (!place) return true;
      order.reorderProfiles(moving, place.target, place.after);
      requestAnimationFrame(() => target.scrollIntoView({ block: "nearest" }));
      return true;
    }
    if (event.altKey) return false;

    if (
      profile &&
      (event.key === "ContextMenu" || (event.shiftKey && event.key === "F10"))
    ) {
      event.preventDefault();
      options.onMenuKey();
      const rect = target.getBoundingClientRect();
      target.dispatchEvent(
        new MouseEvent("contextmenu", {
          bubbles: true,
          cancelable: true,
          clientX: rect.left + Math.min(24, rect.width / 2),
          clientY: rect.bottom,
        }),
      );
      return true;
    }
    if (
      mod &&
      !event.shiftKey &&
      isKey(event) &&
      event.key.toLowerCase() === "a"
    ) {
      event.preventDefault();
      onSelectedProfilesChange(sortedRows.map((row) => row.id));
      return true;
    }
    if (mod && event.key === "Enter" && profile) {
      event.preventDefault();
      toggleRowRun(profile, meta);
      return true;
    }
    if (!profile || mod || event.shiftKey) return false;
    if (event.key === "Delete" || event.key === "Backspace") {
      event.preventDefault();
      trashProfiles(profile);
      return true;
    }
    if (onItem && event.key === " ") {
      event.preventDefault();
      onSelectedProfilesChange((prev) =>
        prev.includes(profile.id)
          ? prev.filter((id) => id !== profile.id)
          : [...prev, profile.id],
      );
      return true;
    }
    return false;
  };
}
