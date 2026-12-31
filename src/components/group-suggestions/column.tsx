import { type PointerEvent, useState } from "react";
import { useTranslation } from "react-i18next";
import { ProfilePrint } from "@/components/profile-print";
import { Badge } from "@/components/ui/badge";
import { Button } from "@/components/ui/button";
import { FOCUS_RING } from "@/components/ui/focus-ring";
import { Input } from "@/components/ui/input";
import { cn } from "@/lib/utils";
import { ownParts, type PlanColumn, shownOf } from "./plan";
import { reasonOf } from "./texts";

/** One group of the review with the profiles that would go into it. */
export function Column({
  column,
  left,
  over,
  dragged,
  disabled,
  onRename,
  onToggle,
  onStep,
  onGrab,
}: {
  column: PlanColumn;
  left: ReadonlySet<string>;
  /** A profile is held over it. */
  over: boolean;
  dragged: string | null;
  disabled: boolean;
  onRename: (name: string) => void;
  onToggle: (id: string) => void;
  onStep: (id: string, by: -1 | 1) => void;
  onGrab: (event: PointerEvent<HTMLElement>, id: string) => void;
}) {
  const { t, i18n } = useTranslation();
  const isNew = column.groupId === null;
  const [open, setOpen] = useState(false);
  const count = column.profiles.length;
  const shown = shownOf(count, open);
  const own = ownParts(column.profiles.map((one) => one.name));
  const reason = count > 0 ? column.reason : null;
  return (
    <section
      data-sort-column={column.key}
      aria-label={column.name}
      className={cn(
        "min-w-0 rounded-lg bg-foreground/5 p-3 transition-colors",
        over && "bg-primary/10",
      )}
    >
      <div className="flex h-7 items-center gap-1.5">
        {isNew ? (
          <>
            <Input
              variant="soft"
              className="-ml-1.5 h-7 min-w-0 flex-1 px-1.5 text-sm font-medium"
              value={column.name}
              disabled={disabled}
              aria-label={t("groupSuggestions.nameOfNew")}
              aria-invalid={column.name.trim() === ""}
              onChange={(event) => onRename(event.target.value)}
            />
            <Badge variant="soft">{t("groupSuggestions.new")}</Badge>
          </>
        ) : (
          <h3 className="truncate text-sm font-medium">{column.name}</h3>
        )}
      </div>
      <p className="mt-1 mb-2.5 min-h-4 text-xs text-pretty text-muted-foreground">
        {reason && reasonOf(reason, t, i18n.language)}
      </p>
      <ul className="grid grid-cols-3 gap-1.5">
        {column.profiles.slice(0, shown).map(({ id, name }, place) => (
          <li key={id} className="min-w-0">
            <button
              id={`sort-${id}`}
              type="button"
              disabled={disabled}
              aria-pressed={!left.has(id)}
              aria-keyshortcuts="ArrowLeft ArrowRight"
              aria-label={name}
              title={name}
              className={cn(
                "block w-full touch-none rounded-md text-left select-none",
                FOCUS_RING,
                dragged === id && "opacity-30",
              )}
              onClick={() => onToggle(id)}
              onPointerDown={(event) => onGrab(event, id)}
              onKeyDown={(event) => {
                if (event.key !== "ArrowLeft" && event.key !== "ArrowRight") {
                  return;
                }
                event.preventDefault();
                onStep(id, event.key === "ArrowLeft" ? -1 : 1);
              }}
            >
              <span
                className={cn(
                  "grid aspect-16/10 place-items-center rounded-md transition-colors",
                  left.has(id)
                    ? "text-foreground/20 ring-1 ring-foreground/10 ring-inset"
                    : "bg-foreground/10 text-foreground/70",
                )}
              >
                <ProfilePrint seed={name} className="h-3/5" />
              </span>
              <span
                className={cn(
                  "mt-1 block truncate text-xs",
                  left.has(id) && "text-muted-foreground line-through",
                )}
              >
                {own[place]}
              </span>
            </button>
          </li>
        ))}
      </ul>
      {shown < count && (
        <Button
          variant="soft"
          size="sm"
          className="mt-2.5 h-7 w-full"
          onClick={() => setOpen(true)}
        >
          {t("groupSuggestions.more", { count: count - shown })}
        </Button>
      )}
    </section>
  );
}
