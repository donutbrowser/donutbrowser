import { type ReactNode, useEffect, useRef } from "react";
import { useTranslation } from "react-i18next";
import { LuX } from "react-icons/lu";
import { ChatMarkdown } from "@/components/agent-chat/markdown";
import { TaskStatusLabel } from "@/components/agent-tasks/parts";
import { StepRow } from "@/components/agent-tasks/step-stream";
import { PartialMark } from "@/components/agent-work/partial-mark";
import {
  PlaceText,
  type ProfileFacts,
} from "@/components/agent-work/profile-facts";
import { Button } from "@/components/ui/button";
import { FadingScrollArea } from "@/components/ui/fading-scroll-area";
import { useMotionAllowed } from "@/hooks/use-motion-allowed";
import { type AgentStep, isTaskMoving } from "@/lib/agent-tasks";
import type { WorkRow } from "@/lib/agent-work";
import { cn } from "@/lib/utils";

/** What the agent did in one profile, step by step, and its answer. */
export function StepsPanel({
  row,
  steps,
  facts,
  onClose,
  before,
  children,
  className,
}: {
  row: WorkRow;
  steps: readonly AgentStep[];
  facts: ProfileFacts | null;
  /** Absent beside the one window, which has no other view. */
  onClose?: () => void;
  /** Above the steps: what was asked before in the same task. */
  before?: ReactNode;
  /** Under the steps, such as a change the agent asks for. */
  children?: ReactNode;
  className?: string;
}) {
  const { t } = useTranslation();
  const animate = useMotionAllowed();
  const listRef = useRef<HTMLDivElement>(null);
  const count = steps.length;
  const moving = isTaskMoving(row.status);
  const name = facts?.name ?? t("agent.tasks.unknownProfile");

  useEffect(() => {
    const box = listRef.current;
    if (count === 0 || !box) return;
    box.scrollTo({
      top: box.scrollHeight,
      behavior: animate ? "smooth" : "auto",
    });
  }, [count, animate]);

  return (
    <section
      data-slot="agent-step-stream"
      data-profile-id={row.profileId}
      aria-label={t("agent.tasks.streamLabel", { name })}
      className={cn("flex min-h-0 flex-col gap-2", className)}
    >
      <header className="flex min-h-10 shrink-0 items-center gap-2">
        <div className="flex min-w-0 flex-1 flex-col">
          <span className="truncate text-sm font-medium">{name}</span>
          <span className="flex min-w-0 items-center gap-2 text-xs text-muted-foreground">
            <PlaceText facts={facts} />
          </span>
        </div>
        <TaskStatusLabel
          status={row.status}
          className="shrink-0 text-xs text-muted-foreground"
        />
        {onClose && (
          <Button
            type="button"
            variant="subtle"
            size="sm"
            data-slot="agent-steps-close"
            aria-label={t("common.buttons.close")}
            title={t("common.buttons.close")}
            className="size-7 shrink-0 rounded-lg p-0"
            onClick={onClose}
          >
            <LuX className="size-3.5" aria-hidden="true" />
          </Button>
        )}
      </header>
      <FadingScrollArea ref={listRef} className="min-h-0 flex-1">
        {before}
        <ol className="flex flex-col" aria-live="polite">
          {count === 0 && (
            <li className="py-1.5 text-sm text-muted-foreground">
              {t(
                row.status === "queued"
                  ? "agent.tasks.status.queued"
                  : row.status === "launching"
                    ? "agent.tasks.launching"
                    : "agent.tasks.waitingFirstStep",
              )}
            </li>
          )}
          {steps.map((step, index) => (
            <StepRow
              key={step.index}
              step={step}
              current={moving && index === count - 1}
              animate={animate}
            />
          ))}
        </ol>
        {(row.status === "done" || row.partial) && row.result && (
          <div data-slot="agent-result" className="py-3 text-sm">
            {row.partial && <PartialMark ended={row} className="mb-2" />}
            <ChatMarkdown text={row.result} />
          </div>
        )}
        {children}
      </FadingScrollArea>
    </section>
  );
}
