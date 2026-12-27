import { useEffect, useMemo, useState } from "react";
import { teamRights } from "@/lib/profile-list-store";
import {
  type MissingRights,
  type TeamRights,
  teamRightsOf,
} from "@/lib/team-rights";

/** What the signed-in member may do, for offering only that. */
export function useTeamRights(): TeamRights {
  const [missing, setMissing] = useState<MissingRights | null>(
    () => teamRights.peek() ?? null,
  );
  useEffect(() => {
    const stop = teamRights.subscribe({ value: setMissing });
    // A failure leaves what is shown; the backend refuses on its own.
    teamRights.load().then(setMissing, () => undefined);
    return stop;
  }, []);
  return useMemo(() => teamRightsOf(missing), [missing]);
}
