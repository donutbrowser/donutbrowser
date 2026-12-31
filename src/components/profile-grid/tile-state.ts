/**
 * What a tile says about its profile right now. One state wins, and it
 * decides the picture, the label and what a press does. Kept free of runtime
 * imports so `tile-state.test.mjs` loads it directly.
 */
export type TileState =
  /** The browser starts. The print forms. */
  | "starting"
  | "stopping"
  /** An agent waits for the person. */
  | "asks"
  /** The browser runs here. */
  | "running"
  /** It runs in Donut cloud. */
  | "cloud"
  /** The changes of a cloud session come back. */
  | "returning"
  /** A member of the team has it. */
  | "taken"
  /** Another device of this account has it. */
  | "elsewhere"
  /** Made on another system, so it cannot run here. */
  | "foreign"
  /** The last launch failed. */
  | "failed"
  | "stopped";

interface TileFactsNow {
  isLaunching: boolean;
  isStopping: boolean;
  isRunning: boolean;
  isRunningRemotely: boolean;
  isPendingRemotePull: boolean;
  isLockedByAnother: boolean;
  /** This account holds it, and the browser does not run here. */
  isOnOtherDevice: boolean;
  isCrossOs: boolean;
  asks: boolean;
  failed: boolean;
}

export function tileState(now: TileFactsNow): TileState {
  if (now.isLaunching) return "starting";
  if (now.isStopping) return "stopping";
  if (now.isRunning) {
    if (now.asks) return "asks";
    return now.isRunningRemotely ? "cloud" : "running";
  }
  if (now.isPendingRemotePull) return "returning";
  if (now.isLockedByAnother) return "taken";
  if (now.isCrossOs) return "foreign";
  if (now.isOnOtherDevice) return "elsewhere";
  return now.failed ? "failed" : "stopped";
}

/** The states with a window to show. The last picture stays while it closes. */
export function hasPicture(state: TileState): boolean {
  return (
    state === "running" ||
    state === "asks" ||
    state === "cloud" ||
    state === "stopping"
  );
}

/** The states in which a press on the picture opens the window large. */
export function canOpen(state: TileState): boolean {
  return state !== "stopping" && hasPicture(state);
}
