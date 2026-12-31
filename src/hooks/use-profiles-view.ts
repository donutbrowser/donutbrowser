import { invoke } from "@tauri-apps/api/core";
import { useSyncExternalStore } from "react";
import {
  clampTile,
  stepTile,
  TILE_DEFAULT,
} from "@/components/profile-grid/grid-layout";
import { featureUsed } from "@/lib/feature-use";

export type ProfilesView = "grid" | "table";

export interface ProfilesViewState {
  view: ProfilesView;
  /** The width of a tile in pixels, before the columns stretch it. */
  tileSize: number;
  /** An install from before the grid that was not asked yet. */
  undecided: boolean;
  loaded: boolean;
}

/** A slider moves many times a second. The last size is the one to keep. */
const SAVE_MS = 300;

let state: ProfilesViewState = {
  view: "grid",
  tileSize: TILE_DEFAULT,
  undecided: false,
  loaded: false,
};
const listeners = new Set<() => void>();
let asked = false;
let timer = 0;

function keep(change: Partial<ProfilesViewState>): void {
  state = { ...state, ...change };
  for (const listener of listeners) listener();
}

function subscribe(listener: () => void): () => void {
  listeners.add(listener);
  if (!asked) {
    asked = true;
    invoke<Omit<ProfilesViewState, "loaded"> | null>("get_profiles_view").then(
      (stored) => keep({ ...stored, loaded: true }),
      (error: unknown) => {
        console.warn("The view of the profiles was not read", error);
        keep({ loaded: true });
      },
    );
  }
  return () => listeners.delete(listener);
}

/**
 * One part of how the Profiles page shows the profiles on this device. Who
 * asks for the view is not drawn again while the tiles change their size.
 */
export function useProfilesView<Part extends keyof ProfilesViewState>(
  part: Part,
): ProfilesViewState[Part] {
  return useSyncExternalStore(subscribe, () => state[part]);
}

/** Changes the view at once, and saves it. */
export function setProfilesView(view: ProfilesView): Promise<void> {
  keep({ view, undecided: false });
  return invoke("set_profiles_view", { view });
}

/** The width of the grid on screen, which decides how far one step goes. */
let gridWidth = 1024;
export function noteGridWidth(width: number): void {
  gridWidth = width;
}

/** One column less (1), one more (-1), or the standard size (0). */
export function stepTileSize(step: -1 | 0 | 1): void {
  setTileSize(
    step === 0 ? TILE_DEFAULT : stepTile(gridWidth, state.tileSize, step),
  );
}

export function setTileSize(size: number): void {
  const tileSize = clampTile(size);
  if (tileSize === state.tileSize) return;
  keep({ tileSize });
  featureUsed("tileSize");
  window.clearTimeout(timer);
  timer = window.setTimeout(() => {
    invoke("set_profiles_tile_size", { size: tileSize }).catch(
      (error: unknown) => console.warn("The tile size was not saved", error),
    );
  }, SAVE_MS);
}
