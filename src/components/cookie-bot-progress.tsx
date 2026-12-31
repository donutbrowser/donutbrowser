import { type ReactNode, useEffect, useId, useState } from "react";
import { useTranslation } from "react-i18next";
import { SECTION_LABEL_CLASS } from "@/components/ui/settings-panel";
import {
  type CookieBotBrought,
  type CookieBotRun,
  type CookieBotWeek,
  getCookieBotProgress,
} from "@/lib/cookie-bot";
import { cn } from "@/lib/utils";

const WEEKS = 12;
/** The drawing's own units. The line stretches to the width it has. */
const WIDTH = 100;
const HEIGHT = 32;

/** What one visit added, in words. Nothing for a value nobody measured. */
export function useBrought(): (
  brought: CookieBotBrought | null | undefined,
) => string | null {
  const { t, i18n } = useTranslation();
  const number = new Intl.NumberFormat(i18n.language);
  return (brought) => {
    const words = [
      ["cookies", brought?.cookies_gained],
      ["pages", brought?.pages_read],
      ["newSites", brought?.sites_new],
    ] as const;
    const said = words.flatMap(([key, count]) =>
      typeof count === "number" && count > 0
        ? t(`cookieBot.brought.${key}`, { count, n: number.format(count) })
        : [],
    );
    return said.length > 0 ? said.join(", ") : null;
  };
}

/** Until when a visit takes its break, while that is ahead. */
export function restingUntil(run: CookieBotRun, language: string) {
  const until = run.resting_until ? new Date(run.resting_until) : null;
  return until && until.getTime() > Date.now()
    ? new Intl.DateTimeFormat(language, {
        hour: "numeric",
        minute: "2-digit",
      }).format(until)
    : null;
}

/** The line of a week without a count stays where the week before left it. */
function heldCounts(weeks: readonly CookieBotWeek[]): number[] {
  let last = 0;
  return weeks.map((week) => {
    last = week.cookies ?? last;
    return last;
  });
}

function points(values: readonly number[]): [x: number, y: number][] {
  const most = Math.max(1, ...values);
  return values.map((value, index) => [
    values.length > 1 ? (index / (values.length - 1)) * WIDTH : WIDTH / 2,
    HEIGHT - 2 - (Math.max(0, value) / most) * (HEIGHT - 4),
  ]);
}

/**
 * Week by week, the cookies that one profile has, or the cookies that the
 * visits brought to all profiles the person sees. Nothing until there was a visit to draw.
 */
export function CookieBotProgress({
  profileId = null,
  stamp,
  className,
  fallback = null,
}: {
  profileId?: string | null;
  /** Read again when it changes. */
  stamp?: string | number;
  className?: string;
  /** In its place, when the cloud has nothing to draw. */
  fallback?: ReactNode;
}) {
  const { t, i18n } = useTranslation();
  const titleId = useId();
  const [weeks, setWeeks] = useState<CookieBotWeek[] | null>(null);
  const [picked, setPicked] = useState<number | null>(null);

  // biome-ignore lint/correctness/useExhaustiveDependencies: a visit that ended adds to the week
  useEffect(() => {
    let live = true;
    getCookieBotProgress(profileId, WEEKS).then(
      (progress) => {
        if (live) setWeeks(progress?.weeks ?? []);
      },
      (error: unknown) => {
        console.warn("Failed to read the Cookie Bot progress:", error);
        if (live) setWeeks((known) => known ?? []);
      },
    );
    return () => {
      live = false;
    };
  }, [profileId, stamp]);

  if (weeks === null) return null;
  if (!weeks.some((week) => week.visits > 0)) return fallback;
  const number = new Intl.NumberFormat(i18n.language);
  const day = new Intl.DateTimeFormat(i18n.language, {
    day: "numeric",
    month: "short",
    timeZone: "UTC",
  });
  const dayOf = (week: CookieBotWeek) =>
    day.format(new Date(`${week.week}T00:00:00Z`));
  const counted = weeks.some((week) => week.cookies != null);
  const line = points(
    counted ? heldCounts(weeks) : weeks.map((week) => week.cookies_gained),
  );
  const title = t(
    counted ? "cookieBot.progress.held" : "cookieBot.progress.title",
  );
  const shown = weeks[picked ?? weeks.length - 1];
  const total = weeks.reduce((sum, week) => sum + week.cookies_gained, 0);
  const wordsOf = (week: CookieBotWeek) =>
    [
      t("cookieBot.brought.cookies", {
        count: week.cookies_gained,
        n: number.format(week.cookies_gained),
      }),
      t("cookieBot.brought.pages", {
        count: week.pages_read,
        n: number.format(week.pages_read),
      }),
      t("cookieBot.progress.visits", { count: week.visits }),
    ].join(", ");

  return (
    <section
      data-slot="cookie-bot-progress"
      aria-labelledby={titleId}
      className={cn(
        "flex shrink-0 flex-col gap-2 rounded-xl bg-foreground/5 px-4 pt-3 pb-2.5",
        className,
      )}
    >
      <header className="flex flex-wrap items-baseline justify-between gap-x-3 gap-y-0.5">
        <h3 id={titleId} className={SECTION_LABEL_CLASS}>
          {title}
        </h3>
        <p className="text-xs text-muted-foreground tabular-nums">
          {counted
            ? number.format(heldCounts(weeks).at(-1) ?? 0)
            : t("cookieBot.progress.total", {
                count: weeks.length,
                n: number.format(total),
              })}
        </p>
      </header>
      {/* The table under it says the same to a screen reader. */}
      <div className="relative h-16" aria-hidden="true">
        <svg
          viewBox={`0 0 ${WIDTH} ${HEIGHT}`}
          preserveAspectRatio="none"
          className="absolute inset-0 size-full overflow-visible"
        >
          <title>{title}</title>
          <polyline
            points={line.map((point) => point.join(",")).join(" ")}
            fill="none"
            stroke="var(--foreground)"
            strokeWidth={2}
            strokeLinejoin="round"
            strokeLinecap="round"
            vectorEffect="non-scaling-stroke"
          />
        </svg>
        <span
          className="absolute size-2 -translate-x-1/2 -translate-y-1/2 rounded-full bg-foreground"
          style={{
            left: `${line[picked ?? line.length - 1][0]}%`,
            top: `${(line[picked ?? line.length - 1][1] / HEIGHT) * 100}%`,
          }}
        />
        <div
          className="absolute inset-0 flex"
          onPointerLeave={() => {
            setPicked(null);
          }}
        >
          {weeks.map((week, index) => (
            <span
              key={week.week}
              className="h-full flex-1"
              onPointerEnter={() => {
                setPicked(index);
              }}
            />
          ))}
        </div>
      </div>
      <p
        data-slot="cookie-bot-progress-week"
        className="flex flex-wrap justify-between gap-x-3 text-xs text-muted-foreground tabular-nums"
      >
        <span>{t("cookieBot.progress.weekOf", { date: dayOf(shown) })}</span>
        <span className="text-foreground">{wordsOf(shown)}</span>
      </p>
      <table className="sr-only">
        <caption>{title}</caption>
        <tbody>
          {weeks.map((week) => (
            <tr key={week.week}>
              <th scope="row">{dayOf(week)}</th>
              <td>{wordsOf(week)}</td>
            </tr>
          ))}
        </tbody>
      </table>
    </section>
  );
}
