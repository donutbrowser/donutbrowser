import * as React from "react";
import type { BrowserProfile } from "@/types";

/**
 * A profile that appears after the first load (created, imported, back from
 * the Trash) is scrolled to and flashes once.
 */
export function useNewProfile({
  allProfiles,
  shown,
  isLoading,
  scrollToIndex,
}: {
  allProfiles: readonly BrowserProfile[];
  /** The profiles on the page, in their order. */
  shown: readonly { id: string }[];
  isLoading: boolean;
  scrollToIndex: React.RefObject<((index: number) => void) | null>;
}) {
  const knownIdsRef = React.useRef<Set<string> | null>(null);
  const [flash, setFlash] = React.useState<{ id: string; at: number } | null>(
    null,
  );
  React.useEffect(() => {
    if (isLoading) return;
    const known = knownIdsRef.current;
    if (!known) {
      knownIdsRef.current = new Set(allProfiles.map((profile) => profile.id));
      return;
    }
    const fresh = allProfiles.filter((profile) => !known.has(profile.id));
    for (const profile of fresh) known.add(profile.id);
    if (fresh.length > 0) {
      setFlash({ id: fresh[fresh.length - 1].id, at: Date.now() });
    }
  }, [allProfiles, isLoading]);
  // biome-ignore lint/correctness/useExhaustiveDependencies: runs once per new profile
  React.useEffect(() => {
    if (!flash) return;
    const index = shown.findIndex((row) => row.id === flash.id);
    if (index >= 0) scrollToIndex.current?.(index);
    const timer = window.setTimeout(() => setFlash(null), 1000);
    return () => window.clearTimeout(timer);
  }, [flash]);
  return flash;
}
