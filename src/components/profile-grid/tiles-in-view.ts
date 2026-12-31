import { useSyncExternalStore } from "react";

const NONE: ReadonlySet<string> = new Set();
let inView: ReadonlySet<string> = NONE;
const listeners = new Set<() => void>();

/** Called by the grid with the profiles whose tiles are on the screen. */
export function noteTilesInView(ids: readonly string[]): void {
  if (ids.length === inView.size && ids.every((id) => inView.has(id))) return;
  inView = ids.length > 0 ? new Set(ids) : NONE;
  for (const listener of listeners) listener();
}

/**
 * The profiles whose tiles the person sees now. Empty without the grid. What a
 * tile says already, another part of the page does not have to say again.
 */
export function useTilesInView(): ReadonlySet<string> {
  return useSyncExternalStore(
    (listener) => {
      listeners.add(listener);
      return () => listeners.delete(listener);
    },
    () => inView,
  );
}
