import * as React from "react";
import { useTranslation } from "react-i18next";
import {
  describeCadence,
  minutesToClock,
  type PreflightFix,
  preflight,
  preflightFixLabel,
  preflightReason,
  StatusDot,
  scheduleBlockedReason,
  sessionPhaseLabel,
  sessionTone,
} from "@/components/cookie-bot-shared";
import type { ProfileTableMeta } from "@/components/profile-table/columns";
import {
  DropdownMenu,
  DropdownMenuContent,
  DropdownMenuItem,
  DropdownMenuLabel,
  DropdownMenuSeparator,
  DropdownMenuTrigger,
} from "@/components/ui/dropdown-menu";
import type { CookieBotSchedule } from "@/lib/cookie-bot";
import { cn } from "@/lib/utils";
import type { BrowserProfile } from "@/types";

/** `HH:MM` of the server's own next-run instant, in this machine's locale. */
function formatNextRun(schedule: CookieBotSchedule): string | null {
  if (!schedule.next_run_at) return null;
  const date = new Date(schedule.next_run_at);
  if (Number.isNaN(date.getTime())) return null;
  return date.toLocaleTimeString(undefined, {
    hour: "2-digit",
    minute: "2-digit",
  });
}

/**
 * One row's Cookie Bot state, and the row's bot actions.
 *
 * The whole cell is the menu trigger. A dedicated kebab would cost another
 * column of width in a table that is already dense, and the state mark is
 * exactly the thing an operator reaches for when they want to change it. The
 * dot, the tone and the phase wording all come from the shared status
 * vocabulary, so a run cannot read one way here and another on the Cookie Bot
 * page.
 */
export const BotCell = React.memo<{
  profile: BrowserProfile;
  meta: ProfileTableMeta;
}>(({ profile, meta }) => {
  // Own `t` rather than `meta.t`: the shared status helpers take a real
  // `TFunction`, and every other cell in this file resolves it the same way.
  const { t } = useTranslation();
  const { schedule, liveSession } = meta.getProfileBotState(profile.id);
  const check = preflight(profile, meta.syncPasswordSet);
  const isPending = meta.botPendingProfiles.has(profile.id);
  const isLive = liveSession !== null;
  const nextRun = schedule ? formatNextRun(schedule) : null;

  // The server computes "why tonight would be refused" on every read, precisely
  // so a detached proxy is visible in the afternoon rather than announcing
  // itself as a skipped run at 02:00. Dropping it left a broken enrolment
  // showing a healthy dot and a next-run time it could never keep.
  const blockedReason = schedule ? scheduleBlockedReason(t, schedule) : null;

  // `provisioning` is a transfer in progress, the one meaning the app already
  // reserves a pulsing dot for. Nothing else pulses.
  const isPreparing = liveSession?.state === "provisioning" || isPending;
  const tone = liveSession
    ? sessionTone(liveSession)
    : isPending
      ? "warning"
      : schedule
        ? schedule.enabled && !blockedReason
          ? "muted"
          : "warning"
        : null;

  const label = isPending
    ? t("cookieBot.status.provisioning")
    : liveSession
      ? sessionPhaseLabel(t, liveSession)
      : schedule
        ? !schedule.enabled
          ? t("cookieBot.state.paused")
          : (blockedReason ?? nextRun ?? t("cookieBot.state.enrolled"))
        : "—";

  const summary = schedule
    ? blockedReason
      ? t("cookieBot.state.blocked", { reason: blockedReason })
      : t("cookieBot.state.summary", {
          cadence: describeCadence(t, schedule.days_mask),
          time: minutesToClock(schedule.run_at_minute),
        })
    : check.eligible
      ? t("cookieBot.state.notEnrolled")
      : // The repair is its own menu item when this surface can reach it, so
        // the label stays a statement instead of looking like a second button.
        [
          preflightReason(t, check),
          meta.onBotFix ? null : preflightFixLabel(t, check.fix),
        ]
          .filter(Boolean)
          .join(" · ");

  return (
    <DropdownMenu>
      <DropdownMenuTrigger asChild>
        <button
          type="button"
          aria-label={t("cookieBot.state.rowMenu", { name: profile.name })}
          className="flex h-6 w-full min-w-0 cursor-pointer items-center gap-1.5 rounded-md border-none bg-transparent px-2 text-left transition-colors duration-100 hover:bg-foreground/8"
        >
          {tone ? (
            <StatusDot tone={tone} pulse={isPreparing} className="size-1.5" />
          ) : (
            <span aria-hidden="true" className="size-1.5 shrink-0" />
          )}
          {!meta.cookieBotCompact && (
            <span
              className={cn(
                "min-w-0 truncate text-xs tabular-nums",
                isLive || isPending
                  ? "text-foreground"
                  : "text-muted-foreground",
              )}
            >
              {label}
            </span>
          )}
        </button>
      </DropdownMenuTrigger>
      <DropdownMenuContent align="end" className="min-w-56">
        <DropdownMenuLabel className="font-normal text-muted-foreground">
          {summary}
        </DropdownMenuLabel>
        <DropdownMenuSeparator />
        {schedule ? (
          <>
            <DropdownMenuItem
              onClick={() => {
                meta.onBotEdit(profile, schedule);
              }}
            >
              {t("cookieBot.actions.editSchedule")}
            </DropdownMenuItem>
            {liveSession?.run_id ? (
              <DropdownMenuItem
                onClick={() => {
                  if (liveSession.run_id) {
                    meta.onBotStopRun(liveSession.run_id);
                  }
                }}
              >
                {t("cookieBot.running.stop")}
              </DropdownMenuItem>
            ) : (
              <DropdownMenuItem
                disabled={isLive || isPending}
                onClick={() => {
                  meta.onBotRunNow(profile);
                }}
              >
                {t("cookieBot.actions.runNow")}
              </DropdownMenuItem>
            )}
            <DropdownMenuItem
              onClick={() => {
                meta.onBotViewActivity(profile);
              }}
            >
              {t("cookieBot.actions.viewActivity")}
            </DropdownMenuItem>
            <DropdownMenuSeparator />
            <DropdownMenuItem
              variant="destructive"
              onClick={() => {
                meta.onBotUnenrol(profile);
              }}
            >
              {t("cookieBot.schedule.unenrol")}
            </DropdownMenuItem>
          </>
        ) : (
          <>
            {!check.eligible && check.fix && meta.onBotFix && (
              <DropdownMenuItem
                onClick={() => {
                  meta.onBotFix?.(profile, check.fix as PreflightFix);
                }}
              >
                {preflightFixLabel(t, check.fix)}
              </DropdownMenuItem>
            )}
            <DropdownMenuItem
              disabled={!check.eligible}
              onClick={() => {
                meta.onBotEnrol(profile);
              }}
            >
              {t("cookieBot.actions.enrol")}
            </DropdownMenuItem>
          </>
        )}
      </DropdownMenuContent>
    </DropdownMenu>
  );
});

BotCell.displayName = "BotCell";
