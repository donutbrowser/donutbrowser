import { useCallback, useEffect, useState } from "react";
import {
  type UnreadableProfile,
  unreadableProfileList,
} from "@/lib/profile-list-store";

const NONE: UnreadableProfile[] = [];

/** The profiles on this computer that Donut cannot read. */
export function useUnreadableProfiles() {
  const [unreadable, setUnreadable] = useState<UnreadableProfile[]>(
    () => unreadableProfileList.peek() ?? NONE,
  );

  const report = useCallback((error: unknown) => {
    console.error("Failed to check for unreadable profiles:", error);
  }, []);

  const checkAgain = useCallback(async () => {
    try {
      setUnreadable(await unreadableProfileList.refresh());
    } catch (error) {
      report(error);
    }
  }, [report]);

  useEffect(() => {
    let disposed = false;
    const stop = unreadableProfileList.subscribe({
      value: setUnreadable,
      error: report,
    });
    unreadableProfileList.load().then((list) => {
      if (!disposed) setUnreadable(list);
    }, report);
    return () => {
      disposed = true;
      stop();
    };
  }, [report]);

  return { unreadable, checkAgain };
}
