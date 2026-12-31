/**
 * Asks for the review from anywhere: the palette, the Groups page. When the
 * Profiles page is not there yet, it opens the review as soon as it is.
 */
let waiting = false;
const listeners = new Set<() => void>();

export function openGroupSuggestions(): void {
  if (listeners.size === 0) waiting = true;
  for (const listener of listeners) listener();
}

export function onGroupSuggestionsAsked(listener: () => void): () => void {
  listeners.add(listener);
  if (waiting) {
    waiting = false;
    listener();
  }
  return () => {
    listeners.delete(listener);
  };
}
