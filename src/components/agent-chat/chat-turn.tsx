import { AnimatePresence, motion } from "motion/react";
import { useId, useState } from "react";
import { useTranslation } from "react-i18next";
import {
  LuCheck,
  LuChevronRight,
  LuLayoutTemplate,
  LuPause,
  LuRepeat,
  LuRotateCcw,
  LuSquare,
  LuX,
} from "react-icons/lu";
import { HostCalls, type HostContext } from "@/components/agent-chat/host-call";
import { ChatMarkdown } from "@/components/agent-chat/markdown";
import { useNumber } from "@/components/agent-tasks/parts";
import { StepRow } from "@/components/agent-tasks/step-stream";
import { PartialMark } from "@/components/agent-work/partial-mark";
import {
  needsBrowserUpdate,
  UpdateBrowser,
} from "@/components/agent-work/update-browser";
import { OutOfCredits } from "@/components/credits/out-of-credits";
import { Button } from "@/components/ui/button";
import { useMotionAllowed } from "@/hooks/use-motion-allowed";
import { type ChatTurn, isTurnActive, turnCredits } from "@/lib/agent-chat";
import { isTaskMoving } from "@/lib/agent-tasks";
import { parseBackendError, translateBackendError } from "@/lib/backend-errors";
import type { CreditBalance } from "@/lib/credits";
import { MOTION_DURATION, MOTION_EASE_OUT } from "@/lib/motion";
import { cn } from "@/lib/utils";

function UserMessage({ text, steer }: { text: string; steer?: boolean }) {
  const { t } = useTranslation();
  return (
    <div
      data-slot={steer ? "chat-steer" : "chat-user"}
      className="flex flex-col items-end gap-0.5"
    >
      <p
        className={cn(
          "max-w-[85%] rounded-2xl px-3.5 py-2 text-sm leading-6 break-words whitespace-pre-wrap",
          steer
            ? "bg-foreground/5 text-foreground"
            : "bg-primary/10 text-foreground",
        )}
      >
        {text}
      </p>
      {steer && (
        <span className="px-1 text-[11px] text-muted-foreground">
          {t("agent.chat.steer")}
        </span>
      )}
    </div>
  );
}

/** The mark at the head of the work line: what the turn is doing now. */
function WorkMark({ turn }: { turn: ChatTurn }) {
  if (isTaskMoving(turn.status)) {
    return (
      <span className="grid size-4 place-items-center" aria-hidden="true">
        <span className="size-2 animate-pulse rounded-full bg-primary motion-reduce:animate-none" />
      </span>
    );
  }
  const icon =
    turn.status === "paused" ? (
      <LuPause className="size-3" />
    ) : turn.status === "needs_approval" ? (
      <span className="size-2 rounded-full bg-primary" />
    ) : turn.status === "done" ? (
      <LuCheck className="size-3.5 text-muted-foreground" />
    ) : turn.status === "stopped" ? (
      <LuSquare className="size-2.5 fill-current" />
    ) : (
      <LuX className="size-3.5 text-destructive" />
    );
  return (
    <span
      className="grid size-4 place-items-center text-muted-foreground"
      aria-hidden="true"
    >
      {icon}
    </span>
  );
}

/** The agent's work on one turn: one line, and every step on demand. */
export function WorkGroup({ turn }: { turn: ChatTurn }) {
  const { t } = useTranslation();
  const format = useNumber();
  const animate = useMotionAllowed();
  const listId = useId();
  const [open, setOpen] = useState(false);
  const active = isTurnActive(turn);
  const moving = isTaskMoving(turn.status);
  const last = turn.steps.at(-1);
  const count = turn.steps.length;

  const headline = active
    ? turn.status === "paused"
      ? t("agent.tasks.status.paused")
      : turn.status === "needs_approval"
        ? t("agent.tasks.needsYou")
        : (last?.text ??
          (turn.status === "launching"
            ? t("agent.tasks.launching")
            : t("agent.tasks.waitingFirstStep")))
    : count > 0
      ? t("agent.chat.worked", { count })
      : t(`agent.tasks.status.${turn.status}`);

  const meta = [
    active && count > 0 ? t("agent.tasks.stepCount", { count }) : null,
    turn.creditsUsed > 0
      ? t("agent.tasks.credits", {
          n: format(turnCredits(turn)),
          count: turnCredits(turn),
        })
      : null,
  ].filter(Boolean);

  return (
    <div
      data-slot="chat-work"
      data-status={turn.status}
      className="flex flex-col"
    >
      <button
        type="button"
        disabled={count === 0}
        aria-expanded={open}
        aria-controls={listId}
        data-slot="chat-work-toggle"
        onClick={() => {
          setOpen((value) => !value);
        }}
        className="group/work -mx-2 flex min-w-0 items-center gap-2 rounded-lg px-2 py-1.5 text-left text-sm transition-colors duration-150 hover:bg-foreground/5 disabled:hover:bg-transparent motion-reduce:transition-none"
      >
        <WorkMark turn={turn} />
        <AnimatePresence initial={false} mode="popLayout">
          <motion.span
            key={active ? (last?.index ?? turn.status) : "settled"}
            data-slot="chat-work-headline"
            initial={animate ? { opacity: 0, y: 4 } : false}
            animate={{ opacity: 1, y: 0 }}
            exit={animate ? { opacity: 0, y: -4 } : { opacity: 0 }}
            transition={{
              duration: animate ? MOTION_DURATION.base : 0,
              ease: MOTION_EASE_OUT,
            }}
            className={cn(
              "min-w-0 flex-1 truncate",
              moving ? "text-foreground" : "text-muted-foreground",
            )}
          >
            {headline}
          </motion.span>
        </AnimatePresence>
        {meta.length > 0 && (
          <span className="shrink-0 text-xs tabular-nums text-muted-foreground">
            {meta.join(" · ")}
          </span>
        )}
        {count > 0 && (
          <LuChevronRight
            aria-hidden="true"
            className={cn(
              "size-3.5 shrink-0 text-muted-foreground transition-transform duration-200 motion-reduce:transition-none",
              open && "rotate-90",
            )}
          />
        )}
      </button>
      <AnimatePresence initial={false}>
        {open && (
          <motion.div
            id={listId}
            key="steps"
            initial={animate ? { height: 0, opacity: 0 } : false}
            animate={{ height: "auto", opacity: 1 }}
            exit={animate ? { height: 0, opacity: 0 } : { opacity: 0 }}
            transition={{
              duration: animate ? MOTION_DURATION.base : 0,
              ease: MOTION_EASE_OUT,
            }}
            className="overflow-hidden"
          >
            <ol
              data-slot="chat-steps"
              aria-label={t("agent.chat.steps")}
              className="ml-0.5 flex flex-col pt-1 pb-1"
            >
              {turn.steps.map((step, index) => (
                <StepRow
                  key={step.index}
                  step={step}
                  current={moving && index === count - 1}
                  animate={animate}
                />
              ))}
            </ol>
          </motion.div>
        )}
      </AnimatePresence>
    </div>
  );
}

function errorCode(error: string | null): string | null {
  return error ? (parseBackendError(error)?.code ?? null) : null;
}

/** How the turn ended: the answer, or why there is none. */
function Outcome({
  turn,
  balance,
}: {
  turn: ChatTurn;
  balance: CreditBalance | null;
}) {
  const { t } = useTranslation();
  if (isTurnActive(turn)) return null;
  if (turn.status === "done" && turn.result) {
    return (
      <div data-slot="chat-answer">
        <ChatMarkdown text={turn.result} />
      </div>
    );
  }
  if (turn.partial && turn.result) {
    return (
      <div data-slot="chat-answer" data-partial="true">
        <PartialMark ended={turn} className="mb-2" />
        <ChatMarkdown text={turn.result} />
      </div>
    );
  }
  const code = errorCode(turn.error);
  if (
    turn.status === "no_credits" ||
    code === "NO_CREDITS" ||
    code === "AGENT_PLAN_REQUIRED"
  ) {
    return <OutOfCredits balance={balance} />;
  }
  if (needsBrowserUpdate(turn.error)) return <UpdateBrowser />;
  const reason =
    turn.status === "budget" || code === "TASK_BUDGET"
      ? t("agent.tasks.endedBudget")
      : turn.error
        ? translateBackendError(t, turn.error)
        : null;
  if (!reason) return null;
  return (
    <p
      data-slot="chat-failure"
      className={cn(
        "text-sm break-words",
        turn.status === "failed"
          ? "text-destructive-text"
          : "text-warning-text",
      )}
    >
      {reason}
    </p>
  );
}

/** What the person told the agent while it worked, and a start over. */
export function TurnNotes({ turn }: { turn: ChatTurn }) {
  const { t } = useTranslation();
  return (
    <>
      {turn.steers.map((steer) => (
        <UserMessage key={steer.at} text={steer.text} steer />
      ))}
      {turn.kind === "fresh" && (
        <p
          data-slot="chat-fresh"
          className="flex items-center gap-1.5 text-xs text-muted-foreground"
        >
          <LuRotateCcw className="size-3 shrink-0" aria-hidden="true" />
          {t("agent.chat.fresh")}
        </p>
      )}
    </>
  );
}

/** One message, the agent's work on it, and what came of it. */
export function ChatTurnView({
  chatId,
  turn,
  balance,
  host,
  last,
  onSaveRoutine,
  onSaveTemplate,
}: {
  chatId: string;
  turn: ChatTurn;
  balance: CreditBalance | null;
  host: HostContext;
  /** The newest turn shows its actions without a hover. */
  last: boolean;
  onSaveRoutine: () => void;
  onSaveTemplate: () => void;
}) {
  const { t } = useTranslation();
  return (
    <li
      data-slot="chat-turn"
      data-turn-id={turn.id}
      data-kind={turn.kind}
      data-status={turn.status}
      className="group/turn flex flex-col gap-2"
    >
      <UserMessage text={turn.text} />
      <TurnNotes turn={turn} />
      <WorkGroup turn={turn} />
      <HostCalls chatId={chatId} turn={turn} host={host} />
      <Outcome turn={turn} balance={balance} />
      {turn.status === "done" && (
        <div
          className={cn(
            "flex transition-opacity duration-150 group-hover/turn:opacity-100 focus-within:opacity-100 motion-reduce:transition-none",
            !last && "opacity-0",
          )}
        >
          <Button
            type="button"
            variant="subtle"
            size="sm"
            data-slot="chat-save-routine"
            className="-ml-2 h-7 gap-1.5 rounded-lg px-2 text-xs text-muted-foreground"
            onClick={onSaveRoutine}
          >
            <LuRepeat className="size-3.5" aria-hidden="true" />
            {t("agent.chat.saveAsRoutine")}
          </Button>
          <Button
            type="button"
            variant="subtle"
            size="sm"
            data-slot="chat-save-template"
            className="h-7 gap-1.5 rounded-lg px-2 text-xs text-muted-foreground"
            onClick={onSaveTemplate}
          >
            <LuLayoutTemplate className="size-3.5" aria-hidden="true" />
            {t("agent.templates.saveAs")}
          </Button>
        </div>
      )}
    </li>
  );
}
