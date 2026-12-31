import {
  type KeyboardEvent,
  useId,
  useLayoutEffect,
  useRef,
  useState,
} from "react";
import { useTranslation } from "react-i18next";
import { useCreditFormat } from "@/components/credits/credit-format";
import { useDrawn } from "@/components/credits/use-drawn";
import { FOCUS_RING } from "@/components/ui/focus-ring";
import {
  CREDIT_COLORS,
  CREDIT_KINDS,
  type CreditDay,
  type CreditKind,
  dayTotal,
  ringsByPart,
  ringWorth,
} from "@/lib/credits";
import { cn } from "@/lib/utils";

const HEIGHT = 176;
const MAX_BAR = 26;
/** Air between two rings of a day. */
const GAP = 2;
const TOOLTIP_WIDTH = 176;
const GLIDE =
  "duration-500 ease-[cubic-bezier(0.32,0.72,0,1)] motion-reduce:transition-none";

function useWidth() {
  const ref = useRef<HTMLDivElement>(null);
  const [width, setWidth] = useState(0);
  useLayoutEffect(() => {
    const node = ref.current;
    if (!node) return;
    setWidth(node.clientWidth);
    const observer = new ResizeObserver(() => {
      setWidth(node.clientWidth);
    });
    observer.observe(node);
    return () => {
      observer.disconnect();
    };
  }, []);
  return { ref, width };
}

/** One ring from its side, to repeat up a day. The color is of no use to a mask. */
function ringMask(width: number, thick: number): string {
  const svg = `<svg xmlns="http://www.w3.org/2000/svg" preserveAspectRatio="none" viewBox="0 0 ${width} ${thick + GAP}"><rect y="${GAP}" width="${width}" height="${thick}" rx="${Math.min(thick, width) / 2}"/></svg>`;
  return `url("data:image/svg+xml,${encodeURIComponent(svg)}")`;
}

/**
 * Credits by day as piles of rings, stacked by kind. It holds every loaded day and shows the
 * last `range`: a shorter range slides the older days out and the others
 * grow into the room. Parts of a column only move, so their corners never
 * stretch. The pointer or the arrow keys pick a day.
 */
export function UsageColumns({
  days,
  range,
  hidden,
  emphasis,
}: {
  days: readonly CreditDay[];
  range: number;
  hidden: ReadonlySet<CreditKind>;
  /** The kind the pointer is on in the legend; the others step back. */
  emphasis: CreditKind | null;
}) {
  const { t } = useTranslation();
  const format = useCreditFormat();
  const drawn = useDrawn();
  const helpId = useId();
  const { ref, width } = useWidth();
  const [active, setActive] = useState<number | null>(null);

  const first = Math.max(0, days.length - range);
  const shown = days.slice(first);
  const slot = shown.length > 0 ? width / shown.length : width;
  const bar = Math.max(2, Math.min(MAX_BAR, slot * 0.74));
  // A ring seen from its side, thinner when the days are many.
  const thick = Math.max(3, Math.min(9, Math.round(bar * 0.42)));
  const pitch = thick + GAP;
  const worth = ringWorth(
    Math.max(0, ...shown.map((day) => dayTotal(day, hidden))),
    Math.floor(HEIGHT / pitch),
  );
  const picked =
    active !== null && active >= first && active < days.length ? active : null;
  const day = picked === null ? null : days[picked];
  const tickEvery = Math.max(
    1,
    Math.ceil(shown.length / Math.max(1, width / 76)),
  );

  const pickAt = (clientX: number, box: DOMRect) => {
    const index = Math.floor((clientX - box.left) / slot);
    setActive(index >= 0 && index < shown.length ? first + index : null);
  };
  const onKeyDown = (event: KeyboardEvent) => {
    const last = days.length - 1;
    const moves: Record<string, (from: number) => number> = {
      ArrowLeft: (from) => Math.max(first, from - 1),
      ArrowRight: (from) => Math.min(last, from + 1),
      Home: () => first,
      End: () => last,
    };
    const move = moves[event.key];
    if (move) {
      event.preventDefault();
      // From the state, not from this render: a held key is faster than one.
      setActive((current) =>
        move(current === null || current < first ? last + 1 : current),
      );
    } else if (event.key === "Escape" && picked !== null) {
      event.stopPropagation();
      setActive(null);
    }
  };

  const words = (item: CreditDay) =>
    [
      format.day(item.date),
      ...CREDIT_KINDS.filter((kind) => !hidden.has(kind) && item[kind] > 0).map(
        (kind) => `${format.kind(kind)} ${format.credits(item[kind])}`,
      ),
    ].join(", ");

  return (
    <div className="flex flex-col gap-1.5">
      <div
        ref={ref}
        role="slider"
        tabIndex={0}
        data-slot="credit-columns"
        aria-label={t("credits.usage.chart")}
        aria-describedby={helpId}
        aria-valuemin={0}
        aria-valuemax={Math.max(0, shown.length - 1)}
        aria-valuenow={(picked ?? days.length - 1) - first}
        aria-valuetext={
          shown.length > 0 ? words(day ?? days[days.length - 1]) : undefined
        }
        onKeyDown={onKeyDown}
        onBlur={() => {
          setActive(null);
        }}
        onPointerMove={(event) => {
          pickAt(event.clientX, event.currentTarget.getBoundingClientRect());
        }}
        onPointerLeave={() => {
          setActive(null);
        }}
        className={cn("relative rounded-sm", FOCUS_RING)}
        style={{ height: HEIGHT }}
      >
        <div aria-hidden="true" className="absolute inset-0 overflow-clip">
          {picked !== null && (
            <span
              className="absolute inset-y-0 left-0 rounded-lg bg-foreground/6"
              style={{
                width: slot,
                transform: `translateX(${(picked - first) * slot}px)`,
              }}
            />
          )}
          {width > 0 &&
            days.map((item, index) => {
              const rings = ringsByPart(
                CREDIT_KINDS.map((kind) =>
                  drawn && !hidden.has(kind) ? item[kind] : 0,
                ),
                worth,
              );
              // A day out of the range waits left of the plot at its own size.
              const x = (index - first) * slot + (slot - bar) / 2;
              let below = 0;
              return (
                <span
                  key={item.date}
                  data-slot="credit-column"
                  data-date={item.date}
                  data-total={dayTotal(item, hidden)}
                  className={cn(
                    "absolute top-0 left-0 overflow-hidden transition-[transform,width]",
                    GLIDE,
                  )}
                  style={{
                    width: bar,
                    height: HEIGHT,
                    transform: `translateX(${x}px)`,
                    maskImage: ringMask(bar, thick),
                    maskSize: `100% ${pitch}px`,
                    maskPosition: "bottom",
                    maskRepeat: "repeat-y",
                  }}
                >
                  <span
                    className="absolute inset-x-0 bottom-0 bg-foreground/10"
                    style={{ height: pitch }}
                  />
                  {CREDIT_KINDS.map((kind, place) => {
                    below += rings[place];
                    return (
                      <span
                        key={kind}
                        className={cn(
                          "absolute inset-0 transition-[transform,background-color]",
                          GLIDE,
                        )}
                        style={{
                          // The lower kinds lie over the higher ones.
                          zIndex: CREDIT_KINDS.length - place,
                          // Mixed, not see-through: the parts lie over each other.
                          backgroundColor:
                            emphasis === null || emphasis === kind
                              ? CREDIT_COLORS[kind]
                              : `color-mix(in oklab, ${CREDIT_COLORS[kind]} 25%, var(--background))`,
                          transform: `translateY(${HEIGHT - below * pitch}px)`,
                          transitionDelay: `${Math.max(0, index - first) * (240 / Math.max(1, shown.length))}ms`,
                        }}
                      />
                    );
                  })}
                </span>
              );
            })}
        </div>
        {day && picked !== null && (
          <div
            data-slot="credit-day"
            aria-hidden="true"
            className="pointer-events-none absolute top-0 z-10 flex flex-col gap-1 rounded-lg bg-popover px-3 py-2 text-xs text-popover-foreground shadow-md ring-1 ring-foreground/10"
            style={{
              width: TOOLTIP_WIDTH,
              left: Math.min(
                Math.max(
                  0,
                  (picked - first) * slot +
                    (picked - first > shown.length / 2
                      ? -TOOLTIP_WIDTH - 8
                      : slot + 8),
                ),
                Math.max(0, width - TOOLTIP_WIDTH),
              ),
            }}
          >
            <span className="flex justify-between gap-3 font-medium">
              <span>{format.day(day.date)}</span>
              <span className="tabular-nums">
                {format.credits(dayTotal(day, hidden))}
              </span>
            </span>
            {[...CREDIT_KINDS]
              .reverse()
              .filter((kind) => !hidden.has(kind) && day[kind] > 0)
              .map((kind) => (
                <span key={kind} className="flex items-center gap-2">
                  <span
                    className="size-2 shrink-0 rounded-full"
                    style={{ background: CREDIT_COLORS[kind] }}
                  />
                  <span className="min-w-0 truncate text-muted-foreground">
                    {format.kind(kind)}
                  </span>
                  <span className="ml-auto tabular-nums">
                    {format.credits(day[kind])}
                  </span>
                </span>
              ))}
          </div>
        )}
      </div>
      <p id={helpId} className="sr-only">
        {t("credits.usage.keys")}
      </p>
      <div
        aria-hidden="true"
        className="relative h-4 overflow-hidden text-[11px] text-muted-foreground"
      >
        {shown.map((item, index) => {
          const fromEnd = shown.length - 1 - index;
          if (fromEnd % tickEvery !== 0) return null;
          const x = (index + 0.5) * slot;
          return (
            <span
              key={item.date}
              className="absolute top-0 whitespace-nowrap tabular-nums"
              style={{
                left: x,
                // The outer labels stay inside the chart.
                transform: `translateX(${
                  fromEnd === 0 && slot < 60 ? "calc(-100% + 0.5rem)" : "-50%"
                })`,
              }}
            >
              {format.dayTick(item.date)}
            </span>
          );
        })}
      </div>
      <p className="flex items-center gap-2 text-xs text-muted-foreground">
        <span
          aria-hidden="true"
          className="h-[9px] w-5 shrink-0 rounded-full bg-foreground"
        />
        {t("credits.usage.ring", format.amount(worth))}
      </p>
    </div>
  );
}
