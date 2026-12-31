import { useEffect, useMemo, useState } from "react";
import { useTranslation } from "react-i18next";
import { useCreditFormat } from "@/components/credits/credit-format";
import { RankedBars } from "@/components/credits/ranked-bars";
import { RollingNumber } from "@/components/credits/rolling-number";
import { UsageColumns } from "@/components/credits/usage-columns";
import { SegmentedControl } from "@/components/settings/settings-primitives";
import { translateBackendError } from "@/lib/backend-errors";
import {
  CREDIT_COLORS,
  CREDIT_KINDS,
  type CreditKind,
  dayTotal,
  getCreditUsage,
  sumDays,
  type CreditUsage as Usage,
} from "@/lib/credits";

/** All of it is read once, so a change of range is a move, not a wait. */
const LOADED_DAYS = 90;
const NONE_HIDDEN: ReadonlySet<CreditKind> = new Set();
export const CREDIT_RANGES = [7, 30, 90] as const;
export type CreditRange = (typeof CREDIT_RANGES)[number];

export function RangeControl({
  value,
  onChange,
}: {
  value: CreditRange;
  onChange: (range: CreditRange) => void;
}) {
  const { t } = useTranslation();
  return (
    <SegmentedControl
      slot="credit-range"
      label={t("credits.usage.range")}
      value={value}
      onValueChange={onChange}
      options={CREDIT_RANGES.map((days) => ({
        value: days,
        label: t("credits.usage.days", { count: days }),
      }))}
    />
  );
}

/** Where the credits went: by day, and by kind with the largest first. */
export function CreditUsage({
  stamp,
}: {
  /** Reads again when it changes. */ stamp: string;
}) {
  const { t } = useTranslation();
  const format = useCreditFormat();
  const [usage, setUsage] = useState<Usage | null>(null);
  const [error, setError] = useState<unknown>(null);
  const [range, setRange] = useState<CreditRange>(30);
  const [hidden, setHidden] = useState<ReadonlySet<CreditKind>>(new Set());
  const [emphasis, setEmphasis] = useState<CreditKind | null>(null);

  // biome-ignore lint/correctness/useExhaustiveDependencies: the balance moved, so the days did too
  useEffect(() => {
    let live = true;
    getCreditUsage(LOADED_DAYS)
      .then((next) => {
        if (!live) return;
        setUsage(next);
        setError(null);
      })
      .catch((reason: unknown) => {
        if (live) setError(reason);
      });
    return () => {
      live = false;
    };
  }, [stamp]);

  const shown = useMemo(() => usage?.days.slice(-range) ?? [], [usage, range]);
  const totals = useMemo(() => sumDays(shown), [shown]);

  if (!usage) {
    return error ? (
      <p role="alert" className="text-sm text-destructive-text">
        {translateBackendError(t, error)}
      </p>
    ) : (
      // The space of the chart, so nothing below it moves when it comes.
      <div className="h-72" aria-busy="true" />
    );
  }

  // An account that never spent has nothing to draw.
  if (usage.days.every((day) => dayTotal(day, NONE_HIDDEN) === 0)) return null;

  const toggle = (id: string) => {
    const kind = id as CreditKind;
    setHidden((current) => {
      const next = new Set(current);
      if (!next.delete(kind)) next.add(kind);
      // Nothing left to show is never what was meant.
      return next.size === CREDIT_KINDS.length ? new Set() : next;
    });
  };

  return (
    <section
      data-slot="credit-usage"
      aria-labelledby="credit-usage-title"
      className="flex flex-col gap-4"
    >
      <div className="flex flex-wrap items-center justify-between gap-3">
        <h2 id="credit-usage-title" className="text-base font-medium">
          {t("credits.usage.title")}
        </h2>
        <RangeControl value={range} onChange={setRange} />
      </div>
      <p className="-mt-3 text-sm text-muted-foreground">
        <RollingNumber
          value={dayTotal(totals, hidden)}
          format={(n) =>
            t("credits.usage.total", {
              credits: t("agent.tasks.credits", format.amount(n)),
              count: range,
            })
          }
        />
      </p>
      <div className="grid gap-x-10 gap-y-6 @3xl:grid-cols-[minmax(0,1fr)_15rem]">
        <UsageColumns
          days={usage.days}
          range={range}
          hidden={hidden}
          emphasis={emphasis}
        />
        <RankedBars
          aria-label={t("credits.usage.byKind")}
          items={CREDIT_KINDS.map((kind) => ({
            id: kind,
            label: format.kind(kind),
            parts: [
              { key: kind, value: totals[kind], color: CREDIT_COLORS[kind] },
            ],
            off: hidden.has(kind),
          }))}
          format={format.credits}
          onToggle={toggle}
          onHover={(id) => {
            const kind = id as CreditKind | null;
            setEmphasis(kind && !hidden.has(kind) ? kind : null);
          }}
        />
      </div>
      <table className="sr-only">
        <caption>{t("credits.usage.title")}</caption>
        <thead>
          <tr>
            <th scope="col">{t("credits.usage.day")}</th>
            {CREDIT_KINDS.map((kind) => (
              <th key={kind} scope="col">
                {format.kind(kind)}
              </th>
            ))}
          </tr>
        </thead>
        <tbody>
          {shown.map((day) => (
            <tr key={day.date}>
              <th scope="row">{format.day(day.date)}</th>
              {CREDIT_KINDS.map((kind) => (
                <td key={kind}>{format.credits(day[kind])}</td>
              ))}
            </tr>
          ))}
        </tbody>
      </table>
    </section>
  );
}
