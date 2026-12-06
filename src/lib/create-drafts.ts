import {
  type Dispatch,
  type SetStateAction,
  useCallback,
  useRef,
  useState,
  useSyncExternalStore,
} from "react";

/** What the New surface creates, one tab each. */
export const CREATE_KINDS = ["profile", "group", "proxy", "vpn"] as const;
export type CreateKind = (typeof CREATE_KINDS)[number];

/**
 * What was typed into each create form, kept for the session: closing the
 * New surface with Escape or a click outside keeps it, so does a create that
 * fails. A successful create and Cancel clear it.
 */
const drafts = new Map<CreateKind, unknown>();
const listeners = new Set<() => void>();

function notify() {
  for (const listener of listeners) listener();
}

function subscribe(listener: () => void) {
  listeners.add(listener);
  return () => {
    listeners.delete(listener);
  };
}

export function setCreateDraft<T>(kind: CreateKind, value: T) {
  drafts.set(kind, value);
  notify();
}

export function clearCreateDraft(kind: CreateKind) {
  if (drafts.delete(kind)) notify();
}

export function clearCreateDrafts() {
  if (drafts.size === 0) return;
  drafts.clear();
  notify();
}

/**
 * `useState` for a create form. With a kind, the value is that kind's
 * session draft and outlives the form; with `null` (an edit form) it is
 * plain local state.
 */
export function useCreateDraft<T>(
  kind: CreateKind | null,
  initial: T | (() => T),
): [T, Dispatch<SetStateAction<T>>] {
  const initialRef = useRef<T | null>(null);
  if (initialRef.current === null) {
    initialRef.current =
      typeof initial === "function" ? (initial as () => T)() : initial;
  }
  const [local, setLocal] = useState<T>(initialRef.current);
  const stored = useSyncExternalStore(subscribe, () =>
    kind && drafts.has(kind) ? (drafts.get(kind) as T) : initialRef.current,
  ) as T;
  const setStored = useCallback<Dispatch<SetStateAction<T>>>(
    (next) => {
      if (!kind) return;
      const previous = drafts.has(kind)
        ? (drafts.get(kind) as T)
        : (initialRef.current as T);
      setCreateDraft(
        kind,
        typeof next === "function" ? (next as (value: T) => T)(previous) : next,
      );
    },
    [kind],
  );
  return kind ? [stored, setStored] : [local, setLocal];
}
