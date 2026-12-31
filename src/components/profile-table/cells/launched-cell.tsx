import * as React from "react";
import { useTranslation } from "react-i18next";
import { formatDuration, formatTimeAgo } from "@/lib/relative-time";
import type { BrowserProfile } from "@/types";

/** Unix seconds now, again each minute while mounted. */
function useMinuteClock() {
  const [now, setNow] = React.useState(() => Math.floor(Date.now() / 1000));
  React.useEffect(() => {
    const id = window.setInterval(() => {
      setNow(Math.floor(Date.now() / 1000));
    }, 60_000);
    return () => {
      window.clearInterval(id);
    };
  }, []);
  return now;
}

export function LaunchedCell({ profile }: { profile: BrowserProfile }) {
  const { t, i18n } = useTranslation();
  const now = useMinuteClock();
  return (
    <span className="block truncate text-xs text-muted-foreground">
      {profile.last_launch
        ? formatTimeAgo(profile.last_launch, now, i18n.language)
        : t("profileInfo.values.never")}
    </span>
  );
}

/** How long the browser has run, read when its tooltip opens. */
export function RunningFor({ since }: { since: number }) {
  const { t, i18n } = useTranslation();
  const [now] = React.useState(() => Math.floor(Date.now() / 1000));
  return (
    <span className="block">
      {t("profiles.table.runningFor", {
        duration: formatDuration(now - since, i18n.language),
      })}
    </span>
  );
}
