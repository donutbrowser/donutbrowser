import { useTranslation } from "react-i18next";
import { LuCopy, LuLayoutTemplate, LuRepeat } from "react-icons/lu";
import {
  ChatTurnView,
  TurnNotes,
  WorkGroup,
} from "@/components/agent-chat/chat-turn";
import { HostCalls, type HostContext } from "@/components/agent-chat/host-call";
import { ChatMarkdown } from "@/components/agent-chat/markdown";
import {
  PlaceText,
  type ProfileFacts,
} from "@/components/agent-work/profile-facts";
import { Button } from "@/components/ui/button";
import { FOCUS_RING } from "@/components/ui/focus-ring";
import type { AgentChat, ChatTurn } from "@/lib/agent-chat";
import { translateBackendError } from "@/lib/backend-errors";
import type { CreditBalance } from "@/lib/credits";
import { showErrorToast, showSuccessToast } from "@/lib/toast-utils";
import { cn } from "@/lib/utils";

/** An answer this short is set large; a longer one is set to be read. */
const LARGE_CHARS = 220;

/** What was asked and answered before in the same task. */
export function Thread({
  chat,
  turns,
  balance,
  host,
  onSaveRoutine,
  onSaveTemplate,
}: {
  chat: AgentChat;
  turns: ChatTurn[];
  balance: CreditBalance | null;
  host: HostContext;
  onSaveRoutine: (turnIndex: number) => void;
  onSaveTemplate: (turnIndex: number) => void;
}) {
  return (
    <ol data-slot="chat-thread" className="flex flex-col gap-6">
      {turns.map((turn, index) => (
        <ChatTurnView
          key={turn.id}
          chatId={chat.id}
          turn={turn}
          balance={balance}
          host={host}
          last={index === chat.turns.length - 1}
          onSaveRoutine={() => {
            onSaveRoutine(index);
          }}
          onSaveTemplate={() => {
            onSaveTemplate(index);
          }}
        />
      ))}
    </ol>
  );
}

/**
 * A task in one profile that is over: the answer, large. What was asked
 * before in the same task stays above it.
 */
export function AnswerPage({
  chat,
  facts,
  balance,
  host,
  onSaveRoutine,
  onSaveTemplate,
  onOpenMemory,
}: {
  chat: AgentChat;
  facts: ProfileFacts | null;
  balance: CreditBalance | null;
  host: HostContext;
  onSaveRoutine: (turnIndex: number) => void;
  onSaveTemplate: (turnIndex: number) => void;
  onOpenMemory: () => void;
}) {
  const { t } = useTranslation();
  const lastIndex = chat.turns.length - 1;
  const last = chat.turns[lastIndex];
  const answered = last?.status === "done" && Boolean(last.result);
  const result = last?.result ?? "";
  const large =
    result.length <= LARGE_CHARS && !/^\s*(\||[-*] |#|\d+\. )/m.test(result);
  const earlier = answered ? chat.turns.slice(0, -1) : chat.turns;
  const copy = async () => {
    try {
      await navigator.clipboard.writeText(result);
      showSuccessToast(t("agent.work.copied"));
    } catch (error) {
      showErrorToast(translateBackendError(t, error));
    }
  };
  return (
    <div className="mx-auto flex w-full max-w-3xl flex-col gap-8 py-4">
      {earlier.length > 0 && (
        <Thread
          chat={chat}
          turns={earlier}
          balance={balance}
          host={host}
          onSaveRoutine={onSaveRoutine}
          onSaveTemplate={onSaveTemplate}
        />
      )}
      {answered && last && (
        <article
          data-slot="chat-turn"
          data-turn-id={last.id}
          data-kind={last.kind}
          data-status={last.status}
          className="flex flex-col gap-4"
        >
          <div className="flex flex-wrap items-center gap-x-3 gap-y-1 text-sm">
            <button
              type="button"
              data-slot="chat-profile"
              title={t("agent.memory.title")}
              className={cn(
                "cursor-pointer rounded-sm font-medium hover:underline",
                FOCUS_RING,
              )}
              onClick={onOpenMemory}
            >
              {facts?.name ?? t("agent.tasks.unknownProfile")}
            </button>
            <span className="text-muted-foreground">
              <PlaceText facts={facts} />
            </span>
          </div>
          {chat.turns.length > 1 && (
            <p className="text-sm text-muted-foreground">{last.text}</p>
          )}
          <TurnNotes turn={last} />
          <div data-slot="chat-answer">
            <ChatMarkdown
              text={result}
              className={
                large
                  ? "text-3xl leading-tight font-medium tracking-tight text-pretty"
                  : "text-base leading-7"
              }
            />
          </div>
          <HostCalls chatId={chat.id} turn={last} host={host} />
          <div className="flex flex-wrap items-center gap-1.5">
            <Button
              type="button"
              variant="soft"
              size="sm"
              data-slot="agent-answer-copy"
              className="h-8 gap-1.5 rounded-lg text-xs"
              onClick={() => void copy()}
            >
              <LuCopy className="size-3.5" aria-hidden="true" />
              {t("agent.output.copy")}
            </Button>
            <Button
              type="button"
              variant="soft"
              size="sm"
              data-slot="chat-save-routine"
              className="h-8 gap-1.5 rounded-lg text-xs"
              onClick={() => {
                onSaveRoutine(lastIndex);
              }}
            >
              <LuRepeat className="size-3.5" aria-hidden="true" />
              {t("agent.work.repeatDaily")}
            </Button>
            <Button
              type="button"
              variant="soft"
              size="sm"
              data-slot="chat-save-template"
              className="h-8 gap-1.5 rounded-lg text-xs"
              onClick={() => {
                onSaveTemplate(lastIndex);
              }}
            >
              <LuLayoutTemplate className="size-3.5" aria-hidden="true" />
              {t("agent.templates.saveAs")}
            </Button>
          </div>
          <WorkGroup turn={last} />
        </article>
      )}
    </div>
  );
}
