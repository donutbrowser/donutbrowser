import { type ReactNode, useState } from "react";
import { CreditStack } from "@/components/credits/stack/credit-stack";
import type { Heap } from "@/components/credits/stack/model";
import { cn } from "@/lib/utils";

export const HERO_NUMBER =
  "text-5xl leading-none font-medium tracking-tight tabular-nums @3xl:text-6xl";

/** A title in place of the number. It breaks between words, also in languages without spaces, whose texts mark the places. */
export const HERO_TITLE =
  "max-w-[16ch] text-3xl leading-tight font-medium tracking-tight text-balance break-keep wrap-anywhere @3xl:text-4xl";

const ROOM = {
  some: "@2xl:h-96",
  most: "@2xl:h-[clamp(24rem,calc(100vh-26rem),40rem)]",
  all: "@2xl:h-[clamp(24rem,calc(100vh-14rem),44rem)]",
} as const;

/** What one heap of the picture is, in words. */
export interface HeapLine {
  heap: string;
  slot: string;
  label: string;
  value: ReactNode;
  note: string | null;
}

/**
 * The first view of the account page: a number, what it is made of, and the
 * same thing as a picture beside it. A line and its heap light up together.
 */
export function AccountHero({
  id,
  slot,
  label,
  number,
  unit,
  worth,
  heaps,
  lines = [],
  caption,
  room = "some",
  children,
}: {
  /** Names the picture, which moves in once for each name. */
  id: string;
  slot: string;
  /** The name of the part for a screen reader. */
  label: string;
  number: ReactNode;
  unit?: ReactNode;
  /** What the number is worth, in one short sentence. */
  worth?: ReactNode;
  heaps: readonly Heap[];
  lines?: readonly HeapLine[];
  /** Under each heap in the picture. */
  caption: (heap: Heap) => ReactNode;
  /**
   * How much of the window the picture takes: some of it with much below, most
   * of it with the plan below, all of it alone.
   */
  room?: keyof typeof ROOM;
  /** What to do next. `point` brings a heap forward from there. */
  children?: ReactNode | ((point: (heap: string | null) => void) => ReactNode);
}) {
  const [pointed, setPointed] = useState<string | null>(null);
  return (
    <section
      data-slot={slot}
      aria-label={label}
      className="grid items-center gap-x-6 gap-y-6 @2xl:grid-cols-[minmax(0,5fr)_minmax(0,6fr)]"
    >
      <div className="order-last flex min-w-0 flex-col gap-6 @2xl:order-none">
        <div className="flex flex-col gap-2">
          <div className="flex flex-wrap items-baseline gap-x-3 gap-y-1">
            {number}
            {unit && (
              <span className="text-base text-muted-foreground">{unit}</span>
            )}
          </div>
          {worth && (
            <p className="max-w-[44ch] text-sm text-pretty text-muted-foreground">
              {worth}
            </p>
          )}
        </div>
        {lines.length > 0 && (
          <dl className="-mx-3 flex flex-col">
            {lines.map((line) => {
              const heap = heaps.find((one) => one.id === line.heap);
              return (
                <div
                  key={line.heap}
                  data-slot={line.slot}
                  className={cn(
                    "grid grid-cols-[0.75rem_minmax(0,1fr)_auto] items-center gap-x-3 rounded-lg px-3 py-2 transition-colors duration-150",
                    pointed === line.heap && "bg-foreground/5",
                  )}
                  onPointerEnter={() => {
                    setPointed(line.heap);
                  }}
                  onPointerLeave={() => {
                    setPointed(null);
                  }}
                >
                  <span
                    aria-hidden="true"
                    className={cn(
                      "size-3 rounded-full border-[3.5px]",
                      heap?.deep ? "border-foreground/40" : "border-foreground",
                    )}
                  />
                  <dt className="truncate text-sm">{line.label}</dt>
                  <dd className="text-sm font-medium">{line.value}</dd>
                  {line.note && (
                    <dd className="col-start-2 col-end-4 text-xs text-muted-foreground">
                      {line.note}
                    </dd>
                  )}
                </div>
              );
            })}
          </dl>
        )}
        {typeof children === "function" ? children(setPointed) : children}
      </div>
      <CreditStack
        id={id}
        heaps={heaps}
        pointed={pointed}
        onPoint={setPointed}
        label={caption}
        className={cn("h-64", ROOM[room])}
      />
    </section>
  );
}
