/** What the person does at the moment, as far as the line above the profiles has to know. */
export interface Doing {
  /** A button of the mouse, a finger or a pen is down: a drag, a drawn area. */
  pressed: boolean;
  /** Milliseconds since the last click or key. */
  since: number;
  /** The pointer is over the profiles, which the line would move. */
  over: boolean;
  /** Something is selected. */
  selected: boolean;
  /** The focus is in a field: a name, a search. */
  typing: boolean;
  /** A menu, a dialog or a list is open. */
  open: boolean;
}

/** After a click or a key, a person often goes on. */
export const PAUSE_MS = 3000;

/** Whether the rows may move now without getting in the way. */
export const isCalm = (doing: Doing): boolean =>
  !doing.pressed &&
  !doing.over &&
  !doing.selected &&
  !doing.typing &&
  !doing.open &&
  doing.since >= PAUSE_MS;
