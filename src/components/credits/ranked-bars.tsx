import type { ReactNode } from "react";
import { RollingNumber } from "@/components/credits/rolling-number";
import { useDrawn } from "@/components/credits/use-drawn";
import { FOCUS_RING } from "@/components/ui/focus-ring";
import { rankOf } from "@/lib/credits";
import { cn } from "@/lib/utils";

export interface RankedItem {
  id: string;
  label: string;
  /** Read after the name, for example how many runs failed. */
  detail?: ReactNode;
  parts: { key: string; value: number; color: string }[];
  /** Switched off: the bar is empty and the name is quiet. */
  off?: boolean;
}

const ROW = 44;
const GLIDE =
  "transition-transform duration-500 ease-[cubic-bezier(0.32,0.72,0,1)] motion-reduce:transition-none";

/**
 * Horizontal bars, the longest first. When the values change the bars grow or
 * shrink from the left and each row glides to its new place. A row is a
 * switch when `onToggle` is given.
 */
export function RankedBars({
  items,
  format,
  onToggle,
  onHover,
  className,
  "aria-label": ariaLabel,
}: {
  items: readonly RankedItem[];
  format: (value: number) => string;
  onToggle?: (id: string) => void;
  onHover?: (id: string | null) => void;
  className?: string;
  "aria-label": string;
}) {
  const drawn = useDrawn();
  const totals = items.map((item) =>
    item.off ? 0 : item.parts.reduce((sum, part) => sum + part.value, 0),
  );
  const most = Math.max(...totals, 0);
  const ranks = rankOf(totals);

  return (
    <ul
      aria-label={ariaLabel}
      className={cn("relative", className)}
      style={{ height: items.length * ROW }}
    >
      {items.map((item, index) => {
        const total = totals[index];
        const own = item.parts.reduce((sum, part) => sum + part.value, 0);
        let reach = 0;
        const body = (
          <>
            <span className="flex min-w-0 items-baseline gap-2 text-sm">
              <span
                aria-hidden="true"
                className={cn(
                  "size-2 shrink-0 self-center rounded-full transition-opacity duration-150",
                  item.parts.length !== 1 && "hidden",
                  item.off && "opacity-25",
                )}
                style={{ background: item.parts[0]?.color }}
              />
              <span
                className={cn(
                  "min-w-0 truncate",
                  item.off && "text-muted-foreground line-through",
                )}
                title={item.label}
              >
                {item.label}
              </span>
              {item.detail && (
                <span className="shrink-0 text-xs text-muted-foreground">
                  {item.detail}
                </span>
              )}
              <RollingNumber
                value={own}
                format={format}
                className={cn(
                  "ml-auto shrink-0 font-medium",
                  item.off && "text-muted-foreground",
                )}
              />
            </span>
            <span
              aria-hidden="true"
              className="relative block h-2 overflow-hidden rounded-full bg-foreground/8"
            >
              {item.parts
                .map((part) => {
                  reach += item.off ? 0 : part.value;
                  return { ...part, reach };
                })
                // The longest reach lies lowest, so each part shows its own share.
                .reverse()
                .map((part) => (
                  <span
                    key={part.key}
                    className={cn(
                      "absolute inset-0 rounded-full",
                      item.parts.length > 1 && "border-r-2 border-background",
                      GLIDE,
                    )}
                    style={{
                      background: part.color,
                      transform: `translateX(${
                        drawn && most > 0
                          ? (part.reach / most) * 100 - 100
                          : -101
                      }%)`,
                    }}
                  />
                ))}
            </span>
          </>
        );
        const row = "flex w-full flex-col gap-1.5 text-left";
        return (
          <li
            key={item.id}
            data-slot="ranked-bar"
            data-id={item.id}
            data-rank={ranks[index]}
            data-value={total}
            className={cn("absolute inset-x-0 top-0", GLIDE)}
            style={{ transform: `translateY(${ranks[index] * ROW}px)` }}
          >
            {onToggle ? (
              <button
                type="button"
                aria-pressed={!item.off}
                onClick={() => {
                  onToggle(item.id);
                }}
                onPointerEnter={() => onHover?.(item.id)}
                onPointerLeave={() => onHover?.(null)}
                className={cn(row, "cursor-pointer rounded-sm", FOCUS_RING)}
              >
                {body}
              </button>
            ) : (
              <div className={row}>{body}</div>
            )}
          </li>
        );
      })}
    </ul>
  );
}
