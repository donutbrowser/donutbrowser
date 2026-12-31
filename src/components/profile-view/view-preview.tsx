import type { CSSProperties } from "react";
import { ProfilePrint } from "@/components/profile-print";
import type { ProfilesView } from "@/hooks/use-profiles-view";
import { cn } from "@/lib/utils";

/** The parts that open in turn: tile or row, and its place in the loop. */
const OPENS: Record<number, number> = { 1: 0, 3: 1, 5: 2 };
const TURN_S = 1.1;

const turn = (index: number) =>
  ({ "--turn": `${(OPENS[index] ?? 0) * TURN_S}s` }) as CSSProperties;

const Bar = ({ className }: { className?: string }) => (
  <span className={cn("block h-1 rounded-full", className)} />
);

/** A page in a few strokes, as it looks on a small tile. */
function Page({ index }: { index: number }) {
  return (
    <span
      className="view-page view-page-sheet absolute inset-0 flex flex-col gap-[8%] p-[9%]"
      style={turn(index)}
    >
      <Bar className="w-2/5 bg-foreground/70" />
      <span className="flex flex-1 items-end gap-[5%]">
        {[40, 65, 50, 85, 70].map((height) => (
          <span
            key={height}
            className="flex-1 rounded-[1px] bg-foreground/35"
            style={{ height: `${height}%` }}
          />
        ))}
      </span>
    </span>
  );
}

function GridPreview() {
  return (
    <span className="grid size-full grid-cols-3 content-center gap-x-[4%] gap-y-[7%]">
      {["Tide", "Kiln", "Paper", "Olive", "Osaka", "Small"].map(
        (name, index) => (
          <span key={name} className="flex min-w-0 flex-col gap-1">
            <span className="relative block aspect-[16/10] overflow-hidden rounded-[4px] bg-foreground/8">
              <ProfilePrint
                seed={name}
                className="absolute top-1/2 left-1/2 h-3/5 -translate-1/2 text-foreground/45"
              />
              {index in OPENS && <Page index={index} />}
            </span>
            <Bar className="w-3/5 bg-foreground/45" />
          </span>
        ),
      )}
    </span>
  );
}

function TablePreview() {
  return (
    <span className="flex size-full flex-col justify-center gap-[5%]">
      <span className="h-2 rounded-[3px] bg-foreground/8" />
      {[62, 44, 70, 52, 58, 40].map((width, index) => (
        <span key={width} className="flex items-center gap-[5%]">
          <span className="relative size-2.5 shrink-0 overflow-hidden rounded-full bg-foreground/15">
            {index in OPENS && (
              <span
                className="view-page absolute inset-0 bg-foreground/70"
                style={turn(index)}
              />
            )}
          </span>
          <span className="flex-1">
            <span
              className="block h-1 rounded-full bg-foreground/45"
              style={{ width: `${width}%` }}
            />
          </span>
          <Bar className="w-1/6 bg-foreground/20" />
          <Bar className="w-1/5 bg-foreground/20" />
        </span>
      ))}
    </span>
  );
}

/**
 * A view of the profiles in miniature: three of six profiles open one after
 * the other, as they do in the app. Without motion they are open.
 */
export function ViewPreview({ view }: { view: ProfilesView }) {
  return (
    <span
      aria-hidden="true"
      data-slot="view-preview"
      className="block aspect-[16/10] w-full overflow-hidden rounded-lg bg-background p-[6%] [@media(max-height:540px)]:aspect-[16/8] [@media(max-height:540px)]:py-[2%]"
    >
      {view === "grid" ? <GridPreview /> : <TablePreview />}
    </span>
  );
}
