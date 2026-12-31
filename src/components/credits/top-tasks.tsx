import { useMemo } from "react";
import { useTranslation } from "react-i18next";
import { useCreditFormat } from "@/components/credits/credit-format";
import { RingRow } from "@/components/credits/ring-row";
import { ringValue } from "@/components/credits/stack/model";
import { ProfilePrint } from "@/components/profile-print";
import { type AgentBatch, promptTitle } from "@/lib/agent-tasks";

const MOST_TASKS = 5;
/** Fewer than this are no comparison. */
const LEAST_TASKS = 3;
const DAYS = 30;

/** The tasks on this computer that cost the most lately, each with the rings that it ate. */
export function TopTasks({
  batches,
  names,
}: {
  batches: readonly AgentBatch[];
  /** The names of the profiles by their id. */
  names: ReadonlyMap<string, string>;
}) {
  const { t } = useTranslation();
  const format = useCreditFormat();
  const top = useMemo(() => {
    const since = Date.now() / 1000 - DAYS * 86_400;
    return batches
      .filter(
        (one) =>
          one.tasks.length > 0 &&
          one.tally.creditsUsed > 0 &&
          one.createdAt >= since,
      )
      .toSorted((a, b) => b.tally.creditsUsed - a.tally.creditsUsed)
      .slice(0, MOST_TASKS);
  }, [batches]);
  if (top.length < LEAST_TASKS) return null;
  const value = ringValue(
    top.map(({ id, tally }) => ({
      id,
      left: tally.creditsUsed,
      full: tally.creditsUsed,
      deep: false,
    })),
  );
  const nameOf = (batch: AgentBatch, id: string) =>
    names.get(id) ?? batch.names?.[id] ?? t("agent.tasks.unknownProfile");
  return (
    <section
      data-slot="top-tasks"
      aria-labelledby="top-tasks-title"
      className="flex flex-col gap-4"
    >
      <h2 id="top-tasks-title" className="text-base font-medium">
        {t("credits.tasks.title")}
      </h2>
      <ul className="flex flex-col gap-1">
        {top.map((batch) => {
          const count = batch.tasks.length;
          return (
            <li
              key={batch.id}
              className="grid grid-cols-[2rem_minmax(0,1fr)_auto] items-center gap-x-4 gap-y-2 py-2 @2xl:grid-cols-[2rem_minmax(0,1fr)_minmax(0,1fr)_4rem]"
            >
              <ProfilePrint
                seed={nameOf(batch, batch.tasks[0].profileId)}
                className="size-8"
              />
              <span className="min-w-0">
                <span className="block truncate text-sm">
                  {promptTitle(batch.prompt)}
                </span>
                <span className="block truncate text-xs text-muted-foreground">
                  {count === 1
                    ? nameOf(batch, batch.tasks[0].profileId)
                    : t("agent.tasks.profileCount", { count })}
                </span>
              </span>
              <RingRow
                value={batch.tally.creditsUsed / value}
                className="col-span-2 col-start-2 row-start-2 @2xl:col-span-1 @2xl:col-start-3 @2xl:row-start-1"
              />
              <span className="col-start-3 row-start-1 text-right text-sm font-medium tabular-nums @2xl:col-start-4">
                {format.credits(batch.tally.creditsUsed)}
              </span>
            </li>
          );
        })}
      </ul>
    </section>
  );
}
