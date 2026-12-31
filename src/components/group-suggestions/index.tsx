import { useEffect, useState } from "react";
import { useTranslation } from "react-i18next";
import { LuX } from "react-icons/lu";
import { ProfilePrint } from "@/components/profile-print";
import { Button } from "@/components/ui/button";
import {
  DropdownMenu,
  DropdownMenuContent,
  DropdownMenuItem,
  DropdownMenuTrigger,
} from "@/components/ui/dropdown-menu";
import { featureUsed } from "@/lib/feature-use";
import { cn } from "@/lib/utils";
import type { BrowserProfile, GroupWithCount } from "@/types";
import { onGroupSuggestionsAsked } from "./request";
import { GroupReview } from "./review";
import { useCalmly } from "./use-calmly";
import { useGroupSuggestions } from "./use-group-suggestions";

export { openGroupSuggestions } from "./request";

/** Prints that stand for the profiles of the line. */
const SHOWN = 4;

interface Line {
  open: boolean;
  count: number;
  /** Names of some of the profiles, for their prints. */
  seeds: string[];
}

/** A closed line has no text to compare. */
const isSameLine = (a: Line, b: Line): boolean =>
  a.open === b.open &&
  (!a.open || (a.count === b.count && a.seeds.join() === b.seeds.join()));

/**
 * One quiet line above the profiles, when some without a group surely belong
 * in one, and the review it opens. Nothing moves before the person says so.
 */
export function GroupSuggestions({
  profiles,
  groups,
  runningProfiles,
}: {
  profiles: BrowserProfile[];
  groups: GroupWithCount[];
  runningProfiles: ReadonlySet<string>;
}) {
  const { t } = useTranslation();
  const { suggestions, count, offered, load, rest } = useGroupSuggestions(
    profiles,
    groups,
    runningProfiles,
  );
  const [open, setOpen] = useState(false);
  useEffect(() => onGroupSuggestionsAsked(() => setOpen(true)), []);
  useEffect(() => {
    if (open) featureUsed("sortGroups");
  }, [open]);

  const names = new Map(profiles.map((one) => [one.id, one.name]));
  const wanted: Line = {
    open: offered,
    count,
    seeds: suggestions
      .flatMap((one) => one.profile_ids.slice(0, 2))
      .slice(0, SHOWN)
      .flatMap((id) => names.get(id) ?? []),
  };
  // It moves the rows below it, so it waits until nobody works with them.
  const [line, showNow] = useCalmly(wanted, isSameLine);
  /** The person's own click is no surprise. The text stays while it closes. */
  const dismiss = (forGood: boolean) => {
    rest(forGood);
    showNow({ ...line, open: false });
  };

  return (
    <>
      <div
        data-slot="group-suggestions"
        data-open={line.open}
        inert={!line.open}
        className={cn(
          "@container grid shrink-0 transition-[grid-template-rows,margin] duration-200 ease-out motion-reduce:transition-none",
          line.open ? "mb-3 grid-rows-[1fr]" : "grid-rows-[0fr]",
        )}
      >
        <div className="min-h-0 overflow-hidden">
          <div className="flex items-center gap-2.5 rounded-lg bg-foreground/5 py-1.5 pr-1.5 pl-3">
            <span
              aria-hidden="true"
              className="hidden shrink-0 gap-1 text-muted-foreground @lg:flex"
            >
              {line.seeds.map((name, place) => (
                <ProfilePrint key={place} seed={name} className="size-4" />
              ))}
            </span>
            <p className="min-w-0 flex-1 text-sm">
              {t("groupSuggestions.line", { count: line.count })}
            </p>
            <Button
              variant="soft"
              size="sm"
              className="h-7"
              onClick={() => setOpen(true)}
            >
              {t("groupSuggestions.review")}
            </Button>
            <DropdownMenu>
              <DropdownMenuTrigger asChild>
                <Button
                  variant="subtle"
                  size="icon"
                  className="size-7"
                  aria-label={t("groupSuggestions.dismiss")}
                >
                  <LuX />
                </Button>
              </DropdownMenuTrigger>
              <DropdownMenuContent align="end">
                <DropdownMenuItem onSelect={() => dismiss(false)}>
                  {t("groupSuggestions.notNow")}
                </DropdownMenuItem>
                <DropdownMenuItem onSelect={() => dismiss(true)}>
                  {t("groupSuggestions.never")}
                </DropdownMenuItem>
              </DropdownMenuContent>
            </DropdownMenu>
          </div>
        </div>
      </div>
      <GroupReview
        open={open}
        onOpenChange={setOpen}
        suggestions={suggestions}
        profiles={profiles}
        groups={groups}
        load={load}
        onMoved={() => showNow({ ...line, open: false })}
      />
    </>
  );
}
