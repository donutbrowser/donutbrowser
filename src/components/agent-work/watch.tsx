import { AnimatePresence, motion } from "motion/react";
import { type ReactNode, useEffect, useMemo, useState } from "react";
import { useTranslation } from "react-i18next";
import { LuPause, LuPlay, LuSquare } from "react-icons/lu";
import { SidebarToggle } from "@/components/agent-shell";
import { useNumber } from "@/components/agent-tasks/parts";
import {
  AgentWindow,
  type AnswerWork,
} from "@/components/agent-work/agent-window";
import {
  type ProfileFacts,
  ProfileFlag,
  useGivenByText,
} from "@/components/agent-work/profile-facts";
import { ResultTable } from "@/components/agent-work/result-table";
import { StepsPanel } from "@/components/agent-work/steps-panel";
import { TellBar } from "@/components/agent-work/tell-bar";
import { Button } from "@/components/ui/button";
import { FadingScrollArea } from "@/components/ui/fading-scroll-area";
import { useMotionAllowed } from "@/hooks/use-motion-allowed";
import { useProfilePreviews } from "@/hooks/use-profile-previews";
import { type AgentStep, promptTitle } from "@/lib/agent-tasks";
import {
  clock,
  endedCount,
  type Work,
  type WorkRow,
  waitingRows,
  windowColumns,
  windowRows,
} from "@/lib/agent-work";
import { MOTION_EASE_OUT, MOTION_SPRING } from "@/lib/motion";
import { cn } from "@/lib/utils";

/** A picture costs a capture each: at most this many windows are live. */
const MAX_WINDOWS = 12;

const GRID = {
  1: "grid-cols-1 max-w-3xl",
  2: "grid-cols-1 @[34rem]:grid-cols-2",
  3: "grid-cols-1 @[34rem]:grid-cols-2 @[56rem]:grid-cols-3",
} as const;

/** The time a task has worked, by the second while somebody looks. */
function useElapsed(work: Work): string {
  const [now, setNow] = useState(() => Date.now());
  const running = work.finishedAt === null;
  useEffect(() => {
    if (!running) return;
    const tick = () => {
      if (!document.hidden) setNow(Date.now());
    };
    tick();
    const id = window.setInterval(tick, 1000);
    return () => {
      window.clearInterval(id);
    };
  }, [running]);
  return clock((work.finishedAt ?? now) - work.startedAt);
}

/** The task, its time and credits, and what can be done with it. */
export function WorkHeader({
  work,
  title,
  children,
}: {
  work: Work;
  title?: string;
  children?: ReactNode;
}) {
  const { t } = useTranslation();
  const format = useNumber();
  const elapsed = useElapsed(work);
  const givenBy = useGivenByText();
  const total = work.rows.length;
  const ended = endedCount(work);
  const watched = total > 1 && work.finishedAt === null;
  return (
    <header className="relative flex min-h-9 shrink-0 items-center gap-2 @[34rem]:gap-3">
      <SidebarToggle />
      <h2
        data-slot="work-title"
        title={work.prompt}
        className="min-w-0 truncate text-base font-medium"
      >
        {title ?? promptTitle(work.prompt)}
      </h2>
      <span
        data-slot="work-given-by"
        className="min-w-0 flex-1 truncate text-sm text-muted-foreground"
      >
        {[
          givenBy(work.givenBy, work.fromAccount),
          work.elsewhere && t("agent.work.elsewhere"),
        ]
          .filter(Boolean)
          .join(" · ")}
      </span>
      <span
        data-slot="work-meta"
        className="flex shrink-0 items-center gap-2 text-sm text-muted-foreground tabular-nums @[34rem]:gap-3"
      >
        {watched && (
          <span data-slot="work-progress" className="text-foreground">
            {t("agent.work.progress", { done: ended, count: total })}
          </span>
        )}
        <span>{elapsed}</span>
        {work.credits > 0 && (
          <span className={cn(watched && "hidden @[30rem]:inline")}>
            {t("agent.tasks.credits", {
              n: format(work.credits),
              count: work.credits,
            })}
          </span>
        )}
      </span>
      {children && (
        <div className="flex shrink-0 items-center gap-1.5">{children}</div>
      )}
      {watched && (
        <span
          aria-hidden="true"
          className="absolute inset-x-0 -bottom-1.5 h-0.5 overflow-hidden rounded-full bg-foreground/10"
        >
          <span
            className="block size-full bg-primary transition-transform duration-500 ease-out motion-reduce:transition-none"
            style={{ transform: `translateX(${(ended / total) * 100 - 100}%)` }}
          />
        </span>
      )}
    </header>
  );
}

/**
 * A task at work: the windows of its profiles, the result table that fills
 * in under them, and one line to the agent. A window or a row opens that
 * profile's steps at the side.
 */
export function WatchPane({
  work,
  title,
  stepsOf,
  factsOf,
  selected,
  onSelect,
  onAnswer,
  onPause,
  onResume,
  onStop,
  stopping = false,
  onTell,
  before,
  extra,
}: {
  work: Work;
  title?: string;
  /** The steps of the profile at the side. */
  stepsOf: readonly AgentStep[];
  factsOf: (profileId: string) => ProfileFacts | null;
  selected: string | null;
  onSelect: (profileId: string | null) => void;
  onAnswer: AnswerWork;
  onPause: () => void;
  onResume: () => void;
  onStop: () => void;
  stopping?: boolean;
  /** To the profile at the side, or to every one at work. */
  onTell: (text: string) => Promise<boolean>;
  /** Above the steps of a task in one profile: what was asked before. */
  before?: ReactNode;
  /** Under the steps of a task in one profile. */
  extra?: ReactNode;
}) {
  const { t } = useTranslation();
  const animate = useMotionAllowed();
  const single = work.rows.length === 1;
  const windows = useMemo(
    () => windowRows(work.rows).slice(0, MAX_WINDOWS),
    [work.rows],
  );
  const columns = windowColumns(work.rows.length, windows.length);
  const waiting = waitingRows(work.rows, windows.length, columns);
  const live = useMemo(
    () => windows.filter((row) => row.taskId).map((row) => row.profileId),
    [windows],
  );
  const previews = useProfilePreviews(live, live.length > 0);
  const active = work.rows.filter((row) =>
    ["running", "launching"].includes(row.status),
  );
  const paused = work.rows.some((row) => row.status === "paused");
  const side = work.rows.find((row) => row.profileId === selected) ?? null;
  const name = (row: WorkRow) =>
    factsOf(row.profileId)?.name ?? t("agent.tasks.unknownProfile");

  const controls = (
    <>
      {active.length === 0 && paused ? (
        <Button
          type="button"
          variant="soft"
          size="sm"
          data-slot="work-resume"
          aria-label={t("agent.tasks.resume")}
          title={t("agent.tasks.resume")}
          className="h-8 gap-1.5 rounded-lg text-xs"
          onClick={onResume}
        >
          <LuPlay className="size-3.5" aria-hidden="true" />
          <span className="hidden @[34rem]:inline">
            {t("agent.tasks.resume")}
          </span>
        </Button>
      ) : (
        <Button
          type="button"
          variant="soft"
          size="sm"
          disabled={active.length === 0}
          data-slot="work-pause"
          aria-label={t("agent.tasks.pause")}
          title={t("agent.tasks.pause")}
          className="h-8 gap-1.5 rounded-lg text-xs"
          onClick={onPause}
        >
          <LuPause className="size-3.5" aria-hidden="true" />
          <span className="hidden @[34rem]:inline">
            {t("agent.tasks.pause")}
          </span>
        </Button>
      )}
      <Button
        type="button"
        variant="soft"
        size="sm"
        disabled={stopping}
        data-slot="work-stop"
        aria-label={t("agent.tasks.stop")}
        title={t("agent.tasks.stop")}
        className="h-8 gap-1.5 rounded-lg text-xs hover:bg-destructive/10 hover:text-destructive-text"
        onClick={onStop}
      >
        <LuSquare className="size-3 fill-current" aria-hidden="true" />
        <span className="hidden @[34rem]:inline">{t("agent.tasks.stop")}</span>
      </Button>
    </>
  );

  return (
    <section
      data-slot="agent-watch"
      data-work-id={work.id}
      data-kind={work.kind}
      className="@container flex min-h-0 min-w-0 flex-1 flex-col gap-3"
    >
      <WorkHeader work={work} title={title}>
        {!work.elsewhere && controls}
      </WorkHeader>
      {single ? (
        <FadingScrollArea className="min-h-0 flex-1">
          <div className="flex min-h-full flex-col gap-5 @[48rem]:h-full @[48rem]:flex-row">
            <div className="min-w-0 @[48rem]:flex-1 @[48rem]:[container-type:size]">
              {work.rows.map((row) => (
                <AgentWindow
                  key={row.profileId}
                  row={row}
                  facts={factsOf(row.profileId)}
                  preview={previews[row.profileId]}
                  shape="tall"
                  onAnswer={onAnswer}
                />
              ))}
            </div>
            <StepsPanel
              row={work.rows[0]}
              steps={stepsOf}
              facts={factsOf(work.rows[0].profileId)}
              before={before}
              className="min-w-0 @[48rem]:w-68 @[48rem]:shrink-0"
            >
              {extra}
            </StepsPanel>
          </div>
        </FadingScrollArea>
      ) : (
        <div className="flex min-h-0 flex-1 gap-5">
          <FadingScrollArea className="-mx-1 min-h-0 min-w-0 flex-1 px-1">
            <div className="@container flex flex-col gap-4 pt-1 pb-2">
              {windows.length > 0 && (
                <ul
                  data-slot="agent-windows"
                  data-columns={columns}
                  className={cn("grid items-start gap-3", GRID[columns])}
                >
                  <AnimatePresence initial={false} mode="popLayout">
                    {windows.map((row) => (
                      <motion.li
                        key={row.profileId}
                        // A window that moves passes over the table.
                        className="relative z-20 rounded-xl bg-background"
                        layout={animate ? "position" : false}
                        initial={animate ? { opacity: 0, scale: 0.97 } : false}
                        animate={{ opacity: 1, scale: 1 }}
                        exit={
                          animate
                            ? {
                                opacity: 0,
                                scale: 0.97,
                                transition: {
                                  duration: 0.18,
                                  ease: MOTION_EASE_OUT,
                                },
                              }
                            : { opacity: 0, transition: { duration: 0 } }
                        }
                        transition={
                          animate ? MOTION_SPRING.gentle : { duration: 0 }
                        }
                      >
                        <AgentWindow
                          row={row}
                          facts={factsOf(row.profileId)}
                          preview={previews[row.profileId]}
                          selected={selected === row.profileId}
                          shape={windows.length < 4 && !side ? "wide" : "short"}
                          onOpen={() => {
                            onSelect(row.profileId);
                          }}
                          onAnswer={onAnswer}
                        />
                      </motion.li>
                    ))}
                  </AnimatePresence>
                  {waiting.map((row) => (
                    <li
                      key={row.profileId}
                      data-slot="agent-window-waiting"
                      className="hidden flex-col items-center justify-center gap-1 self-stretch rounded-xl bg-foreground/3 text-xs text-muted-foreground @[34rem]:flex"
                    >
                      <span className="flex max-w-full items-center gap-2 px-3 font-medium text-foreground">
                        <ProfileFlag
                          country={factsOf(row.profileId)?.country ?? null}
                        />
                        <span className="truncate">{name(row)}</span>
                      </span>
                      {t("agent.work.startsNext")}
                    </li>
                  ))}
                </ul>
              )}
              <ResultTable
                work={work}
                factsOf={factsOf}
                selected={selected}
                onOpen={onSelect}
              />
            </div>
          </FadingScrollArea>
          {side && (
            <StepsPanel
              key={side.profileId}
              row={side}
              steps={stepsOf}
              facts={factsOf(side.profileId)}
              onClose={() => {
                onSelect(null);
              }}
              className="w-[min(20rem,40%)] shrink-0"
            />
          )}
        </div>
      )}
      <TellBar
        mode="steer"
        placeholder={
          side && !single
            ? t("agent.work.tellOne", { name: name(side) })
            : t("agent.work.tell")
        }
        onSend={onTell}
      />
    </section>
  );
}
