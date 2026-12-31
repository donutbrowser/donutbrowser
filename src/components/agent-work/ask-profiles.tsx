import { useMemo, useState } from "react";
import { useTranslation } from "react-i18next";
import { SearchField } from "@/components/agent-shell";
import {
  PlaceText,
  type ProfileFacts,
  SystemText,
} from "@/components/agent-work/profile-facts";
import { DATA_TABLE_CLASSES } from "@/components/table-controls";
import { Checkbox } from "@/components/ui/checkbox";
import { FadingScrollArea } from "@/components/ui/fading-scroll-area";
import { FOCUS_RING } from "@/components/ui/focus-ring";
import {
  Table,
  TableBody,
  TableCell,
  TableHead,
  TableHeader,
  TableRow,
} from "@/components/ui/table";
import { cn } from "@/lib/utils";
import type { BrowserProfile, GroupWithCount } from "@/types";

/** More rows come when asked: a team can have thousands of profiles. */
const PAGE = 100;

/**
 * Who does the work: every profile with where it goes out, what it says it
 * is and what it did last. A click on a row picks it.
 */
export function AskProfiles({
  profiles,
  groups,
  factsOf,
  selected,
  onChange,
  working,
  lastTask,
}: {
  profiles: readonly BrowserProfile[];
  groups: readonly GroupWithCount[];
  factsOf: (profileId: string) => ProfileFacts | null;
  selected: readonly string[];
  onChange: (profileIds: string[]) => void;
  /** Profiles the agent works in now. */
  working: ReadonlySet<string>;
  /** The title of each profile's newest task. */
  lastTask: ReadonlyMap<string, string>;
}) {
  const { t } = useTranslation();
  const [group, setGroup] = useState<string | null>(null);
  const [query, setQuery] = useState("");
  const [limit, setLimit] = useState(PAGE);
  const chosen = useMemo(() => new Set(selected), [selected]);
  const q = query.trim().toLocaleLowerCase();
  const shown = profiles.filter(
    (profile) =>
      (group === null || profile.group_id === group) &&
      (!q ||
        profile.name.toLocaleLowerCase().includes(q) ||
        factsOf(profile.id)?.place?.toLocaleLowerCase().includes(q) ||
        profile.tags?.some((tag) => tag.toLocaleLowerCase().includes(q))),
  );
  const filters = [
    { id: null, name: t("agent.work.all"), count: profiles.length },
    ...groups.flatMap((item) => {
      const count = profiles.filter((p) => p.group_id === item.id).length;
      return count > 0 ? [{ id: item.id, name: item.name, count }] : [];
    }),
  ];
  const picked = shown.filter((profile) => chosen.has(profile.id)).length;
  const toggle = (id: string) => {
    onChange(
      chosen.has(id) ? selected.filter((one) => one !== id) : [...selected, id],
    );
  };
  const toggleShown = () => {
    const ids = shown.map((profile) => profile.id);
    const inView = new Set(ids);
    onChange(
      picked === shown.length
        ? selected.filter((id) => !inView.has(id))
        : [...new Set([...selected, ...ids])],
    );
  };

  return (
    <section
      data-slot="ask-profiles"
      aria-label={t("agent.tasks.chooseProfiles")}
      className="flex min-h-0 flex-col gap-2"
    >
      <div className="flex flex-wrap items-center gap-x-1 gap-y-2">
        <div
          role="group"
          aria-label={t("agent.chat.groups")}
          className="flex min-w-0 flex-1 flex-wrap items-center gap-0.5"
        >
          {filters.map((filter) => {
            const on = group === filter.id;
            return (
              <button
                key={filter.id ?? "all"}
                type="button"
                aria-pressed={on}
                data-slot="ask-group"
                onClick={() => {
                  setGroup(filter.id);
                  setLimit(PAGE);
                }}
                className={cn(
                  "flex h-7 cursor-pointer items-center gap-1.5 rounded-lg px-2.5 text-xs",
                  FOCUS_RING,
                  on
                    ? "bg-foreground/10 font-medium"
                    : "text-muted-foreground hover:text-foreground",
                )}
              >
                {filter.name}
                <span className="text-muted-foreground tabular-nums">
                  {filter.count}
                </span>
              </button>
            );
          })}
        </div>
        <SearchField
          value={query}
          onChange={setQuery}
          placeholder={t("agent.tasks.searchProfiles")}
          slot="ask-search"
          className="w-44"
        />
      </div>
      <FadingScrollArea
        className="min-h-44 flex-1"
        style={{ "--scroll-fade-top-offset": "36px" } as React.CSSProperties}
      >
        <Table
          className={cn(DATA_TABLE_CLASSES.table, "w-full text-xs")}
          containerClassName="overflow-visible"
        >
          <TableHeader className={DATA_TABLE_CLASSES.header}>
            <TableRow className={DATA_TABLE_CLASSES.headerRow}>
              <TableHead className={cn(DATA_TABLE_CLASSES.head, "h-8 w-10")}>
                <Checkbox
                  aria-label={t("agent.tasks.allProfiles")}
                  data-slot="ask-all"
                  disabled={shown.length === 0}
                  checked={
                    picked === 0
                      ? false
                      : picked === shown.length
                        ? true
                        : "indeterminate"
                  }
                  onCheckedChange={toggleShown}
                />
              </TableHead>
              <TableHead className={cn(DATA_TABLE_CLASSES.head, "h-8")}>
                {t("agent.output.profile")}
              </TableHead>
              <TableHead className={cn(DATA_TABLE_CLASSES.head, "h-8 w-[28%]")}>
                {t("agent.work.place")}
              </TableHead>
              <TableHead
                className={cn(
                  DATA_TABLE_CLASSES.head,
                  "hidden h-8 w-28 @[40rem]:table-cell",
                )}
              >
                {t("agent.work.system")}
              </TableHead>
              <TableHead className={cn(DATA_TABLE_CLASSES.head, "h-8 w-20")}>
                {t("agent.work.state")}
              </TableHead>
              <TableHead
                className={cn(
                  DATA_TABLE_CLASSES.head,
                  "hidden h-8 w-[24%] @[46rem]:table-cell",
                )}
              >
                {t("agent.work.lastTask")}
              </TableHead>
            </TableRow>
          </TableHeader>
          <TableBody>
            {shown.slice(0, limit).map((profile) => {
              const facts = factsOf(profile.id);
              const on = chosen.has(profile.id);
              const busy = working.has(profile.id);
              const cell = cn(DATA_TABLE_CLASSES.cell, "h-9 truncate");
              return (
                <TableRow
                  key={profile.id}
                  data-slot="ask-profile"
                  data-table-row={profile.id}
                  data-state={on ? "selected" : undefined}
                  className={cn(DATA_TABLE_CLASSES.row, "cursor-pointer")}
                  onClick={() => {
                    toggle(profile.id);
                  }}
                >
                  <TableCell className={cell}>
                    <Checkbox
                      checked={on}
                      aria-label={profile.name}
                      onClick={(event) => {
                        event.stopPropagation();
                      }}
                      onCheckedChange={() => {
                        toggle(profile.id);
                      }}
                    />
                  </TableCell>
                  <TableCell className={cn(cell, "text-sm font-medium")}>
                    {profile.name}
                  </TableCell>
                  <TableCell className={cell}>
                    <PlaceText facts={facts} />
                  </TableCell>
                  <TableCell className={cn(cell, "hidden @[40rem]:table-cell")}>
                    <SystemText os={facts?.os ?? null} />
                  </TableCell>
                  <TableCell className={cell}>
                    <span
                      className={cn(
                        "flex items-center gap-1.5",
                        !busy && !profile.process_id && "text-muted-foreground",
                      )}
                    >
                      <span
                        aria-hidden="true"
                        className={cn(
                          "size-1.5 shrink-0 rounded-full",
                          busy
                            ? "bg-primary"
                            : profile.process_id
                              ? "bg-foreground/70"
                              : "bg-foreground/20",
                        )}
                      />
                      {t(
                        busy
                          ? "agent.tasks.status.running"
                          : profile.process_id
                            ? "agent.work.open"
                            : "agent.work.closed",
                      )}
                    </span>
                  </TableCell>
                  <TableCell
                    className={cn(
                      cell,
                      "hidden text-muted-foreground @[46rem]:table-cell",
                    )}
                    title={lastTask.get(profile.id)}
                  >
                    {lastTask.get(profile.id)}
                  </TableCell>
                </TableRow>
              );
            })}
          </TableBody>
        </Table>
        {shown.length === 0 && (
          <p className="px-3 py-6 text-center text-sm text-muted-foreground">
            {t("agent.tasks.noProfileMatch")}
          </p>
        )}
        {shown.length > limit && (
          <button
            type="button"
            className={cn(
              "h-9 w-full cursor-pointer rounded-lg text-xs text-muted-foreground hover:text-foreground",
              FOCUS_RING,
            )}
            onClick={() => {
              setLimit((n) => n + PAGE);
            }}
          >
            {t("credits.history.more")}
          </button>
        )}
      </FadingScrollArea>
    </section>
  );
}
