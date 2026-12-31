/**
 * Dates of credits in a sentence. A month of credits starts on a day that the
 * cloud counts in UTC. The week of the free credits, a stop of them and a
 * gift end at a moment, so they are told in the person's own time.
 */

function format(
  iso: string | null | undefined,
  language: string,
  options: Intl.DateTimeFormatOptions,
): string {
  const date = iso ? new Date(iso) : null;
  return date && !Number.isNaN(date.getTime())
    ? new Intl.DateTimeFormat(language, options).format(date)
    : "";
}

/** "January 4". Empty for no date. */
export function creditDay(
  iso: string | null | undefined,
  language: string,
): string {
  return format(iso, language, {
    month: "long",
    day: "numeric",
    timeZone: "UTC",
  });
}

/** "January 4" in the time zone of the computer. Empty for no date. */
export function freeCreditDay(
  iso: string | null | undefined,
  language: string,
): string {
  return format(iso, language, { month: "long", day: "numeric" });
}

/** "January 4, 2028" in the time zone of the computer. Empty for no date. */
export function giftEndDay(
  iso: string | null | undefined,
  language: string,
): string {
  return format(iso, language, {
    month: "long",
    day: "numeric",
    year: "numeric",
  });
}

/** "Dec 30, 5:00 AM" in the time zone of the computer. Empty for no date. */
export function creditMoment(
  iso: string | null | undefined,
  language: string,
): string {
  return format(iso, language, {
    month: "short",
    day: "numeric",
    hour: "numeric",
    minute: "2-digit",
  });
}
