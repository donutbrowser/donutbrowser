import { useMemo } from "react";
import { useTranslation } from "react-i18next";
import { storedSize } from "@/lib/cloud-profiles";
import {
  creditDay,
  creditMoment,
  freeCreditDay,
  giftEndDay,
} from "@/lib/credit-dates";
import { type CreditKind, roundCredits } from "@/lib/credits";

const DAY: Intl.DateTimeFormatOptions = {
  weekday: "short",
  month: "short",
  day: "numeric",
  // The cloud counts days in UTC, and so do the labels.
  timeZone: "UTC",
};

/** Numbers and dates of credits in the app's language. */
export function useCreditFormat() {
  const { t, i18n } = useTranslation();
  const language = i18n.language;
  return useMemo(() => {
    const number = new Intl.NumberFormat(language);
    const compact = new Intl.NumberFormat(language, {
      notation: "compact",
      maximumFractionDigits: 1,
    });
    const hours = new Intl.NumberFormat(language, { maximumFractionDigits: 1 });
    const day = new Intl.DateTimeFormat(language, DAY);
    const tick = new Intl.DateTimeFormat(language, {
      month: "short",
      day: "numeric",
      timeZone: "UTC",
    });
    return {
      size: (bytes: number) => storedSize(bytes, language),
      credits: (n: number) => number.format(roundCredits(n)),
      /** Hours keep their decimal at every size: half an hour is time to use. */
      hours: (n: number) => hours.format(n),
      /** A number of credits for a text: `n` as shown, `count` for its form. */
      amount: (n: number) => ({
        n: number.format(roundCredits(n)),
        count: roundCredits(n),
      }),
      axis: (n: number) => (n >= 10_000 ? compact.format(n) : number.format(n)),
      day: (date: string) => day.format(new Date(`${date}T00:00:00Z`)),
      dayTick: (date: string) => tick.format(new Date(`${date}T00:00:00Z`)),
      reset: (iso: string | null | undefined) => {
        const date = iso ? new Date(iso) : null;
        // A day in the past says nothing: that renewal is not paid yet.
        return date && date.getTime() > Date.now()
          ? creditDay(iso, language)
          : null;
      },
      /** The end of the free week. Null when no week runs. */
      freeDay: (iso: string | null | undefined) =>
        iso && Date.parse(iso) > Date.now()
          ? freeCreditDay(iso, language)
          : null,
      giftEnd: (iso: string) => giftEndDay(iso, language),
      moment: (iso: string | null | undefined) => creditMoment(iso, language),
      kind: (kind: CreditKind) => t(`credits.kinds.${kind}`),
    };
  }, [t, language]);
}
