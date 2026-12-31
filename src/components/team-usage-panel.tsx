import * as React from "react";
import { useTranslation } from "react-i18next";
import { formatHours, RemoteHoursMeter } from "@/components/cookie-bot-shared";
import { useCreditFormat } from "@/components/credits/credit-format";
import { RankedBars } from "@/components/credits/ranked-bars";
import {
  Select,
  SelectContent,
  SelectItem,
  SelectTrigger,
  SelectValue,
} from "@/components/ui/select";
import { Skeleton } from "@/components/ui/skeleton";
import { translateBackendError } from "@/lib/backend-errors";
import {
  type CookieBotUsage,
  getCookieBotUsage,
  type RemoteHoursQuota,
} from "@/lib/cookie-bot";
import {
  CREDIT_COLORS,
  type CreditBalance,
  hoursToCredits,
} from "@/lib/credits";
import { cn } from "@/lib/utils";

/** How many past billing periods the selector offers. */
const PERIOD_COUNT = 6;

function periodKey(date: Date): string {
  return `${date.getFullYear()}-${String(date.getMonth() + 1).padStart(2, "0")}`;
}

function recentPeriods(): { value: string; label: string }[] {
  const now = new Date();
  return Array.from({ length: PERIOD_COUNT }, (_, index) => {
    const date = new Date(now.getFullYear(), now.getMonth() - index, 1);
    return {
      value: periodKey(date),
      label: date.toLocaleDateString(undefined, {
        month: "long",
        year: "numeric",
      }),
    };
  });
}

interface TeamUsagePanelProps {
  /**
   * The live pooled hours of a cloud without credits. Only used before the
   * selected period's own figures arrive; once `usage` lands the period's
   * numbers win, because looking at June must show what June allowed rather
   * than what is left today.
   */
  quota?: RemoteHoursQuota | null;
  /** With a balance the time in the cloud is shown in credits. */
  balance?: CreditBalance | null;
  className?: string;
}

/**
 * Who used the team's cloud browsers in a month: Cookie Bot runs and sessions
 * a person opened, the member with the most first. Every figure is served.
 */
export function TeamUsagePanel({
  quota,
  balance = null,
  className,
}: TeamUsagePanelProps) {
  const { t } = useTranslation();
  const credits = useCreditFormat();
  const periods = React.useMemo(() => recentPeriods(), []);
  const [period, setPeriod] = React.useState(periods[0].value);
  const [usage, setUsage] = React.useState<CookieBotUsage | null>(null);
  const [isLoading, setIsLoading] = React.useState(true);
  const [error, setError] = React.useState<string | null>(null);

  React.useEffect(() => {
    let active = true;
    setIsLoading(true);
    setError(null);
    void getCookieBotUsage(period)
      .then((result) => {
        if (active) setUsage(result);
      })
      .catch((err: unknown) => {
        if (active) {
          setUsage(null);
          setError(translateBackendError(t as never, err));
        }
      })
      .finally(() => {
        if (active) setIsLoading(false);
      });
    return () => {
      active = false;
    };
  }, [period, t]);

  // The meter takes a quota shape; the usage response carries the same numbers
  // for the period being looked at, so it is adapted rather than
  // re-implemented. The live quota is only the stand-in until it arrives.
  const pooled: RemoteHoursQuota | null = React.useMemo(
    () =>
      usage
        ? {
            granted_hours: usage.granted_hours,
            used_hours: usage.used_hours,
            remaining_hours: usage.remaining_hours,
            period_start: usage.period_start,
            period_end: usage.period_end,
            team_id: usage.team_id,
            seats: usage.seats,
            per_seat_hours: 0,
            members: [],
          }
        : (quota ?? null),
    [usage, quota],
  );

  const format = (hours: number) =>
    balance
      ? credits.credits(hoursToCredits(hours, balance))
      : t("cookieBot.team.hours", { hours: formatHours(hours) });
  const members = usage?.members ?? [];
  const legend = [
    { color: CREDIT_COLORS.cookieBot, label: t("cookieBot.team.legendBot") },
    {
      color: CREDIT_COLORS.cloudBrowser,
      label: balance
        ? credits.kind("cloudBrowser")
        : t("cookieBot.team.legendInteractive"),
    },
  ];

  return (
    <section
      data-slot="team-usage"
      aria-labelledby="team-usage-title"
      className={cn("flex flex-col gap-4", className)}
    >
      <div className="flex flex-wrap items-center justify-between gap-3">
        <h2 id="team-usage-title" className="text-base font-medium">
          {balance ? t("credits.team.cloudTitle") : t("cookieBot.team.title")}
        </h2>
        <Select
          value={period}
          onValueChange={(value) => {
            setPeriod(value);
          }}
        >
          <SelectTrigger variant="soft" className="h-8 w-44">
            <SelectValue />
          </SelectTrigger>
          <SelectContent>
            {periods.map((item) => (
              <SelectItem key={item.value} value={item.value}>
                {item.label}
              </SelectItem>
            ))}
          </SelectContent>
        </Select>
      </div>

      {/* Driven by the selected period's own figures, not by the live quota:
          choosing June must show what June was allowed, not what is left
          today. */}
      {!balance && (
        <div className="flex flex-col gap-1.5">
          {pooled ? (
            <p className="text-xs tabular-nums text-muted-foreground">
              {t("cookieBot.team.pooled", {
                used: formatHours(pooled.used_hours),
                total: formatHours(pooled.granted_hours),
                // `count` (not `seats`) so i18next can pluralise: "1 seat" and
                // "across 4 seats" are different sentences in most locales.
                count: pooled.seats,
              })}
            </p>
          ) : (
            <Skeleton className="h-3 w-56" />
          )}
          <RemoteHoursMeter
            quota={pooled}
            isLoading={isLoading && usage === null}
            variant="inline"
          />
        </div>
      )}

      {error ? (
        <p role="alert" className="text-sm text-destructive-text">
          {error}
        </p>
      ) : isLoading && !usage ? (
        <div className="h-44" aria-busy="true" />
      ) : members.length === 0 ? (
        <p className="text-sm text-muted-foreground">
          {t("cookieBot.team.noActivity")}
        </p>
      ) : (
        <>
          <ul className="flex flex-wrap gap-x-5 gap-y-1">
            {legend.map((item) => (
              <li
                key={item.label}
                className="flex items-center gap-2 text-xs text-muted-foreground"
              >
                <span
                  aria-hidden="true"
                  className="size-2 rounded-full"
                  style={{ background: item.color }}
                />
                {item.label}
              </li>
            ))}
          </ul>
          <RankedBars
            aria-label={t("cookieBot.team.title")}
            items={members.map((member) => ({
              id: member.user_id,
              label: member.email,
              // The failures answer what the run count cannot: whether the
              // time bought anything.
              detail:
                member.bot_runs > 0 ? (
                  <>
                    {t("credits.team.runs", { count: member.bot_runs })}
                    {member.bot_runs_failed > 0 && (
                      <span className="ml-1 text-warning-text">
                        {t("cookieBot.team.runsFailed", {
                          n: member.bot_runs_failed,
                        })}
                      </span>
                    )}
                  </>
                ) : undefined,
              parts: [
                {
                  key: "bot",
                  value: member.bot_hours,
                  color: CREDIT_COLORS.cookieBot,
                },
                {
                  key: "interactive",
                  value: member.interactive_hours,
                  color: CREDIT_COLORS.cloudBrowser,
                },
              ],
            }))}
            format={format}
          />
          {members.length === 1 && (
            <p className="text-xs text-muted-foreground">
              {t("cookieBot.team.soloNote")}
            </p>
          )}
        </>
      )}
    </section>
  );
}
