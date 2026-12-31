const AGO_UNITS: [Intl.RelativeTimeFormatUnit, number][] = [
  ["year", 31_536_000],
  ["month", 2_592_000],
  ["week", 604_800],
  ["day", 86_400],
  ["hour", 3600],
  ["minute", 60],
];

/**
 * One formatter per language and options: a table formats a time in every
 * row, and building an Intl formatter costs far more than using one.
 */
function cached<F>(make: (language: string, key: string) => F) {
  const formatters = new Map<string, F>();
  return (language: string, key = "") => {
    const id = `${language}|${key}`;
    let formatter = formatters.get(id);
    if (!formatter) {
      formatter = make(language, key);
      formatters.set(id, formatter);
    }
    return formatter;
  };
}

/**
 * The shortest form that still says "ago". The narrow one of Russian and
 * French is "-17 h", and the German one writes minutes as metres.
 */
const shortest = (language: string): Intl.RelativeTimeFormatStyle =>
  language.startsWith("en") ? "narrow" : "short";

const relativeFormat = cached(
  (language, style) =>
    new Intl.RelativeTimeFormat(language, {
      // "1d ago" beside "2d ago", where there is room for one shape only.
      numeric: style === "narrow" ? "always" : "auto",
      style: style === "narrow" ? shortest(language) : "long",
    }),
);
const unitFormat = cached(
  (language, unit) =>
    new Intl.NumberFormat(language, {
      style: "unit",
      unit,
      unitDisplay: "short",
    }),
);
const listFormat = cached(
  (language) => new Intl.ListFormat(language, { type: "unit", style: "short" }),
);

/**
 * "3 hours ago" in the given language, or "3h ago" with `narrow`. Both times
 * are Unix seconds.
 */
export function formatTimeAgo(
  at: number,
  now: number,
  language: string,
  style: "long" | "narrow" = "long",
): string {
  const formatter = relativeFormat(language, style);
  const seconds = at - now;
  for (const [unit, size] of AGO_UNITS) {
    if (Math.abs(seconds) >= size) {
      return formatter.format(Math.trunc(seconds / size), unit);
    }
  }
  // "0s ago" says less than "now".
  return relativeFormat(language, "long").format(0, "second");
}

/** "2 hr, 5 min" in the given language, to the minute. */
export function formatDuration(seconds: number, language: string): string {
  const total = Math.max(0, Math.floor(seconds / 60));
  const days = Math.floor(total / 1440);
  const hours = Math.floor((total % 1440) / 60);
  const minutes = total % 60;
  const unit = (value: number, name: "day" | "hour" | "minute") =>
    unitFormat(language, name).format(value);
  const parts =
    days > 0
      ? [unit(days, "day"), ...(hours > 0 ? [unit(hours, "hour")] : [])]
      : hours > 0
        ? [
            unit(hours, "hour"),
            ...(minutes > 0 ? [unit(minutes, "minute")] : []),
          ]
        : [unit(minutes, "minute")];
  return listFormat(language).format(parts);
}
