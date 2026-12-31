import { useTranslation } from "react-i18next";
import { TurnNotes } from "@/components/agent-chat/chat-turn";
import { HostCalls, type HostContext } from "@/components/agent-chat/host-call";
import { AnswerPage, Thread } from "@/components/agent-work/answer";
import type { ProfileFacts } from "@/components/agent-work/profile-facts";
import { TellBar } from "@/components/agent-work/tell-bar";
import { WatchPane, WorkHeader } from "@/components/agent-work/watch";
import { FadingScrollArea } from "@/components/ui/fading-scroll-area";
import {
  type AgentChat,
  answerAgentChatApproval,
  type ChatControl,
  isTurnActive,
} from "@/lib/agent-chat";
import { workOfTurn } from "@/lib/agent-work";
import type { CreditBalance } from "@/lib/credits";

/** A task in one profile: its window while it works, then the answer. */
export function ChatTask({
  chat,
  facts,
  balance,
  host,
  onSend,
  onControl,
  onSaveRoutine,
  onSaveTemplate,
  onOpenMemory,
}: {
  chat: AgentChat;
  facts: ProfileFacts | null;
  balance: CreditBalance | null;
  host: HostContext;
  onSend: (text: string) => Promise<boolean>;
  onControl: (action: ChatControl) => void;
  onSaveRoutine: (turnIndex: number) => void;
  onSaveTemplate: (turnIndex: number) => void;
  onOpenMemory: () => void;
}) {
  const { t } = useTranslation();
  const last = chat.turns.at(-1);
  if (!last) return null;
  const work = workOfTurn(chat, last);
  // A chat from another device names a profile this one may not have.
  const who = facts ?? {
    name: chat.profileName ?? t("agent.tasks.unknownProfile"),
    country: null,
    place: null,
    ip: null,
    os: null,
  };

  if (isTurnActive(last)) {
    return (
      <WatchPane
        work={work}
        title={chat.title}
        stepsOf={last.steps}
        factsOf={() => who}
        selected={chat.profileId}
        onSelect={() => undefined}
        onAnswer={async (row, approve, text) => {
          if (!row.approval) return;
          await answerAgentChatApproval(
            chat.id,
            row.approval.approvalId,
            approve,
            text,
          );
        }}
        onPause={() => {
          onControl("pause");
        }}
        onResume={() => {
          onControl("resume");
        }}
        onStop={() => {
          onControl("stop");
        }}
        onTell={onSend}
        before={
          chat.turns.length > 1 && (
            <div className="pb-6">
              <Thread
                chat={chat}
                turns={chat.turns.slice(0, -1)}
                balance={balance}
                host={host}
                onSaveRoutine={onSaveRoutine}
                onSaveTemplate={onSaveTemplate}
              />
            </div>
          )
        }
        extra={
          <div className="flex flex-col gap-2 pt-2">
            <TurnNotes turn={last} />
            <HostCalls chatId={chat.id} turn={last} host={host} />
          </div>
        }
      />
    );
  }
  return (
    <section
      data-slot="chat-conversation"
      data-chat-id={chat.id}
      className="@container flex min-h-0 min-w-0 flex-1 flex-col gap-3"
    >
      <WorkHeader work={work} title={chat.title} />
      <FadingScrollArea className="min-h-0 flex-1">
        <AnswerPage
          chat={chat}
          facts={who}
          balance={balance}
          host={host}
          onSaveRoutine={onSaveRoutine}
          onSaveTemplate={onSaveTemplate}
          onOpenMemory={onOpenMemory}
        />
      </FadingScrollArea>
      <TellBar
        mode="followUp"
        placeholder={t("agent.work.askMore")}
        onSend={onSend}
      />
    </section>
  );
}
