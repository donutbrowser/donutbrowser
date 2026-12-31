/** What a popover over a tile changes. */
export type TileField =
  "route" | "status" | "note" | "extensions" | "tags" | "dns";

/**
 * What the person can do on a tile. One object for the whole grid that never
 * changes, so a tile is drawn again only when its own values change.
 */
export interface TileActions {
  launch: (profileId: string) => void;
  /** Stops a launch before its browser opens. */
  cancel: (profileId: string) => void;
  stop: (profileId: string) => void;
  /** Opens the window large, inside the app. */
  open: (profileId: string) => void;
  /** Brings the real window to the front. */
  showWindow: (profileId: string) => void;
  /** `range` selects from the last one to this one. */
  select: (profileId: string, range: boolean) => void;
  details: (profileId: string, method: "pointer" | "keyboard") => void;
  edit: (profileId: string, field: TileField, anchor: HTMLElement) => void;
  /** Cloud sync, and the Cookie Bot plan, have dialogs of their own. */
  sync: (profileId: string) => void;
  bot: (profileId: string) => void;
  traffic: (profileId: string) => void;
  /** Asks the team member who has the profile for it. */
  askFor: (profileId: string) => void;
  /** Goes to the question an agent asks. */
  answer: (profileId: string) => void;
}
