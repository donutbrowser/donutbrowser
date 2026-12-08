import { animate, usePresence } from "motion/react";
import * as React from "react";
import { MOTION_EASE_OUT } from "@/lib/motion";

/** A little longer than the 100ms fade; ends the exit when the clock stalls. */
const EXIT_FALLBACK_MS = 150;

/**
 * Keeps a leaving table row in the DOM only while it fades, under an
 * `AnimatePresence mode="popLayout"`.
 *
 * A row that left the data fades out over 100ms; a row that only scrolled
 * out of the rendered window goes at once. The ghost loses its row
 * attributes, so table queries never find it, and a timer removes it even
 * when a stalled animation clock never finishes the fade.
 */
export function RowPresence({
  ref,
  fades,
  children,
}: {
  ref?: React.Ref<HTMLTableRowElement>;
  /** Asked when the row leaves: should it fade? */
  fades: () => boolean;
  children: (ref: React.RefCallback<HTMLTableRowElement>) => React.ReactNode;
}) {
  const [isPresent, safeToRemove] = usePresence();
  const element = React.useRef<HTMLTableRowElement | null>(null);
  const fadesRef = React.useRef(fades);
  fadesRef.current = fades;

  const setRef = React.useCallback(
    (node: HTMLTableRowElement | null) => {
      element.current = node;
      if (typeof ref === "function") ref(node);
      else if (ref) ref.current = node;
    },
    [ref],
  );

  React.useEffect(() => {
    if (isPresent) return;
    const node = element.current;
    if (!node || !fadesRef.current()) {
      safeToRemove();
      return;
    }
    let done = false;
    const finish = () => {
      if (done) return;
      done = true;
      safeToRemove();
    };
    const rowId = node.getAttribute("data-table-row");
    const profileId = node.getAttribute("data-profile-id");
    node.removeAttribute("data-table-row");
    node.removeAttribute("data-profile-id");
    node.setAttribute("aria-hidden", "true");
    node.inert = true;
    const controls = animate(
      node,
      { opacity: 0 },
      { duration: 0.1, ease: MOTION_EASE_OUT },
    );
    void controls.then(finish);
    const timer = window.setTimeout(finish, EXIT_FALLBACK_MS);
    return () => {
      window.clearTimeout(timer);
      controls.stop();
      if (done) return;
      // The row came back before it left: undo the ghost.
      if (rowId) node.setAttribute("data-table-row", rowId);
      if (profileId) node.setAttribute("data-profile-id", profileId);
      node.removeAttribute("aria-hidden");
      node.inert = false;
      node.style.opacity = "";
    };
  }, [isPresent, safeToRemove]);

  return children(setRef);
}

/** True while the list draws its first rows, which enter without motion. */
const FirstDraw = React.createContext<React.RefObject<boolean>>({
  current: false,
});

/**
 * Whether a row that mounts now plays its entrance: not in the first draw of
 * its list (the `initial={false}` of an `AnimatePresence` around the list).
 */
export function useRowEntrance(): boolean {
  return !React.useContext(FirstDraw).current;
}

interface ExitProps {
  /** False while the row fades out after it left the data. */
  present?: boolean;
  onExited?: () => void;
}

/**
 * The drawn rows, plus each row that left the data while it fades. A row
 * that only scrolled out of the drawn window goes at once: it never exits,
 * so a scroll measures and animates nothing.
 *
 * A leaving row keeps its place after the row it followed, and gets
 * `present={false}`; its own `AnimatePresence` plays the exit and calls
 * `onExited`, and then it goes.
 */
export function RowExits({
  children,
  fades,
}: {
  children: React.ReactNode[];
  /** Asked when a drawn row leaves: did it leave the data, to fade out? */
  fades: (id: string) => boolean;
}) {
  const firstDraw = React.useRef(true);
  React.useEffect(() => {
    firstDraw.current = false;
  }, []);
  const drawn = children.filter(React.isValidElement<ExitProps>);
  const [state, setState] = React.useState({ drawn, shown: drawn });
  const exited = React.useCallback((key: string) => {
    setState((prev) => ({
      drawn: prev.drawn,
      // A row that came back before its exit ended stays.
      shown: prev.shown.filter(
        (row) => row.key !== key || row.props.present !== false,
      ),
    }));
  }, []);
  let shown = state.shown;
  if (!sameRows(state.drawn, drawn)) {
    const index = new Map(drawn.map((row, i) => [row.key, i]));
    const next = [...drawn];
    let at = 0;
    let added = 0;
    for (const row of state.shown) {
      const i = index.get(row.key);
      if (i !== undefined) {
        at = i + added + 1;
      } else if (row.props.present === false || fades(String(row.key))) {
        const key = String(row.key);
        next.splice(
          at++,
          0,
          row.props.present === false
            ? row
            : React.cloneElement(row, {
                present: false,
                onExited: () => exited(key),
              }),
        );
        added += 1;
      }
    }
    shown = next;
    setState({ drawn, shown });
  }
  return <FirstDraw.Provider value={firstDraw}>{shown}</FirstDraw.Provider>;
}

function sameRows(a: React.ReactElement[], b: React.ReactElement[]) {
  return a.length === b.length && a.every((row, i) => row === b[i]);
}
