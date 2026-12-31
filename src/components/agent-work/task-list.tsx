import { useState } from "react";
import { useTranslation } from "react-i18next";
import { LuPlus, LuSettings2, LuTrash2 } from "react-icons/lu";
import { ChatSyncLock } from "@/components/agent-chat/sync-lock";
import {
  SearchField,
  SidebarSection,
  sidebarRow,
  useAgentShell,
} from "@/components/agent-shell";
import { StateDot, useNextRunWords } from "@/components/agent-tasks/parts";
import { useGivenByText } from "@/components/agent-work/profile-facts";
import type { PaneSelection } from "@/components/agent-work/selection";
import { CreditsMeter } from "@/components/credits/credits-meter";
import { ForeignPlansNotice } from "@/components/foreign-plans";
import { SegmentedControl } from "@/components/settings/settings-primitives";
import { Button } from "@/components/ui/button";
import { FadingScrollArea } from "@/components/ui/fading-scroll-area";
import { useTelegramTrouble } from "@/hooks/use-telegram";
import {
  type AgentChatSummary,
  chatAge,
  deleteAgentChat,
  isTurnActive,
} from "@/lib/agent-chat";
import type { AgentWait } from "@/lib/agent-inbox";
import {
  type AgentBatch,
  type AgentRoutine,
  batchStatus,
  promptTitle,
} from "@/lib/agent-tasks";
import { translateBackendError } from "@/lib/backend-errors";
import type { CreditBalance } from "@/lib/credits";
import { showErrorToast } from "@/lib/toast-utils";
import { cn } from "@/lib/utils";

/** More than this many tasks, and the list gets a search. */
const SEARCH_FROM = 12;

interface Item {
  kind: "chat" | "run";
  id: string;
  title: string;
  status: string;
  /** Who works: a name, or how many. */
  who: string;
  /** Share of the profiles that are done; null for one profile. */
  share: number | null;
  at: number;
  state: "needs" | "working" | "done";
}

function TaskRow({
  item,
  selected,
  now,
  onSelect,
  onDeleted,
}: {
  item: Item;
  selected: boolean;
  now: number;
  onSelect: () => void;
  onDeleted: () => void;
}) {
  const { t, i18n } = useTranslation();
  const [confirming, setConfirming] = useState(false);
  const age = chatAge(item.at, now, i18n.language);
  const remove = async () => {
    if (!confirming) {
      setConfirming(true);
      window.setTimeout(() => {
        setConfirming(false);
      }, 3000);
      return;
    }
    try {
      await deleteAgentChat(item.id);
      onDeleted();
    } catch (error) {
      showErrorToast(translateBackendError(t, error));
    }
  };
  const deleteLabel = t(
    confirming ? "agent.chat.confirmDelete" : "agent.chat.delete",
  );
  const canDelete = item.kind === "chat";
  return (
    <li className="group/task relative">
      <button
        type="button"
        data-slot={item.kind === "chat" ? "chat-list-item" : "agent-run-item"}
        data-chat-id={item.kind === "chat" ? item.id : undefined}
        data-batch-id={item.kind === "run" ? item.id : undefined}
        data-task-state={item.state}
        aria-current={selected ? "true" : undefined}
        onClick={onSelect}
        className={sidebarRow(selected, "items-start py-2")}
      >
        {item.state !== "done" && (
          <span
            aria-hidden="true"
            className={cn(
              "mt-1.5 size-1.5 shrink-0 rounded-full bg-primary",
              item.state === "working" && "opacity-50",
            )}
          />
        )}
        <span className="flex min-w-0 flex-1 flex-col gap-0.5">
          <span
            className={cn(
              "truncate leading-5",
              item.state === "needs" && "font-medium",
            )}
          >
            {item.title}
          </span>
          <span className="flex min-w-0 items-center gap-1 text-[11px] leading-4 text-muted-foreground tabular-nums">
            <span className="truncate">{item.who}</span>
            <span aria-hidden="true">·</span>
            <span className="shrink-0">
              {age.kind === "now" ? t("agent.chat.justNow") : age.text}
            </span>
          </span>
          {item.state === "working" && item.share !== null && (
            <span
              aria-hidden="true"
              className="mt-1 h-0.5 overflow-hidden rounded-full bg-foreground/10"
            >
              <span
                className="block size-full bg-foreground/60 transition-transform duration-300 motion-reduce:transition-none"
                style={{ transform: `translateX(${item.share * 100 - 100}%)` }}
              />
            </span>
          )}
        </span>
      </button>
      {canDelete && (
        <Button
          type="button"
          variant="subtle"
          size="sm"
          data-slot="chat-delete"
          aria-label={deleteLabel}
          title={deleteLabel}
          onClick={() => void remove()}
          className={cn(
            "absolute top-1.5 right-1.5 size-7 rounded-lg bg-background p-0 opacity-0 group-hover/task:opacity-100 focus-visible:opacity-100",
            confirming && "text-destructive-text opacity-100",
          )}
        >
          <LuTrash2 className="size-3.5" aria-hidden="true" />
        </Button>
      )}
    </li>
  );
}

/**
 * The agent page's sidebar: a new task, then every task by what it needs
 * from the person, or the routines. The agent's settings are one row, and
 * the credits are at the foot.
 */
export function TaskList({
  chats,
  batches,
  routines,
  waits,
  selected,
  settingsOpen: settings,
  nameOf,
  balance,
  settingsWaiting,
  now,
  onSelect,
}: {
  chats: AgentChatSummary[];
  batches: AgentBatch[];
  routines: AgentRoutine[];
  /** Questions and changes that wait for the person. */
  waits: readonly AgentWait[];
  selected: PaneSelection;
  settingsOpen: boolean;
  nameOf: (profileId: string) => string;
  balance: CreditBalance | null;
  /** Requests of connected agents, which live in the settings. */
  settingsWaiting: number;
  now: number;
  onSelect: (selection: PaneSelection) => void;
}) {
  const { t } = useTranslation();
  const { closeSidebar } = useAgentShell();
  const nextRun = useNextRunWords();
  const givenBy = useGivenByText();
  const telegramTrouble = useTelegramTrouble();
  const [list, setList] = useState<"tasks" | "routines">(
    selected.kind === "routine" ? "routines" : "tasks",
  );
  // The list goes where the pane goes; the switch still moves it freely.
  const [shownKind, setShownKind] = useState(selected.kind);
  if (shownKind !== selected.kind) {
    setShownKind(selected.kind);
    if (selected.kind === "routine") setList("routines");
    if (selected.kind === "run" || selected.kind === "chat") setList("tasks");
  }
  const [query, setQuery] = useState("");
  const q = query.trim().toLocaleLowerCase();
  const waiting = new Set(waits.flatMap((w) => [w.chatId, w.batchId]));
  const routineNames = new Map(routines.map((item) => [item.id, item.name]));

  const choose = (next: PaneSelection) => {
    onSelect(next);
    closeSidebar();
  };

  const items: Item[] = [
    ...batches.map((batch): Item => {
      const total = batch.tasks.length;
      const ended = batch.tally.done + batch.tally.failed + batch.tally.stopped;
      const status = batchStatus(batch);
      return {
        kind: "run",
        id: batch.id,
        title:
          (batch.routineId && routineNames.get(batch.routineId)) ||
          promptTitle(batch.prompt),
        status,
        who: [
          givenBy(batch.givenBy, batch.fromAccount),
          total === 1
            ? nameOf(batch.tasks[0].profileId)
            : batch.finished
              ? t("agent.tasks.profileCount", { count: total })
              : t("agent.work.progress", { done: ended, count: total }),
        ]
          .filter(Boolean)
          .join(" · "),
        share: total > 1 ? ended / total : null,
        at: batch.createdAt,
        state:
          status === "needs_approval" || waiting.has(batch.id)
            ? "needs"
            : batch.finished
              ? "done"
              : "working",
      };
    }),
    ...chats.map((chat): Item => {
      const active =
        chat.status !== null && isTurnActive({ status: chat.status });
      return {
        kind: "chat",
        id: chat.id,
        title: chat.title,
        status: chat.status ?? "done",
        who: [
          givenBy(null, chat.fromAccount),
          chat.profileName ?? nameOf(chat.profileId),
        ]
          .filter(Boolean)
          .join(" · "),
        share: null,
        at: chat.updatedAt,
        state:
          chat.status === "needs_approval" || waiting.has(chat.id)
            ? "needs"
            : active
              ? "working"
              : "done",
      };
    }),
  ]
    .filter(
      (item) =>
        !q ||
        item.title.toLocaleLowerCase().includes(q) ||
        item.who.toLocaleLowerCase().includes(q),
    )
    .sort((a, b) => b.at - a.at);
  const shownRoutines = routines.filter(
    (routine) =>
      !q ||
      routine.name.toLocaleLowerCase().includes(q) ||
      routine.prompt.toLocaleLowerCase().includes(q),
  );
  const total =
    list === "tasks" ? chats.length + batches.length : routines.length;
  const sections = [
    { state: "needs", label: t("agent.tasks.status.needs_approval") },
    { state: "working", label: t("agent.tasks.status.running") },
    { state: "done", label: t("agent.tasks.status.done") },
  ] as const;

  return (
    <div className="flex min-h-0 flex-1 flex-col gap-3">
      <div className="flex shrink-0 flex-col gap-3">
        <Button
          type="button"
          size="sm"
          variant="soft"
          data-slot="chat-new"
          className="h-9 justify-start gap-2 rounded-xl px-3"
          onClick={() => {
            choose({ kind: "new" });
          }}
        >
          <LuPlus className="size-4" aria-hidden="true" />
          {t("agent.work.newTask")}
        </Button>
        <SegmentedControl
          slot="agent-list-switch"
          label={t("agent.work.listLabel")}
          value={list}
          onValueChange={(next) => {
            setList(next);
            setQuery("");
          }}
          options={[
            { value: "tasks", label: t("agent.work.tasks") },
            { value: "routines", label: t("agent.chat.routines") },
          ]}
        />
        {total > SEARCH_FROM && (
          <SearchField
            value={query}
            onChange={setQuery}
            placeholder={t("common.buttons.search")}
            slot="agent-sidebar-search"
          />
        )}
      </div>
      <ChatSyncLock />
      <ForeignPlansNotice className="mb-1.5" />
      <FadingScrollArea className="-mx-1 min-h-0 flex-1 px-1">
        <div data-slot="chat-list" className="flex flex-col gap-3 pb-2">
          {list === "tasks" ? (
            <>
              {sections.map(({ state, label }) => {
                const rows = items.filter((item) => item.state === state);
                if (rows.length === 0) return null;
                return (
                  <SidebarSection key={state} label={label}>
                    {rows.map((item) => (
                      <TaskRow
                        key={`${item.kind}:${item.id}`}
                        item={item}
                        selected={
                          !settings &&
                          selected.kind === item.kind &&
                          "id" in selected &&
                          selected.id === item.id
                        }
                        now={now}
                        onSelect={() => {
                          choose({ kind: item.kind, id: item.id });
                        }}
                        onDeleted={() => {
                          if ("id" in selected && selected.id === item.id)
                            onSelect({ kind: "new" });
                        }}
                      />
                    ))}
                  </SidebarSection>
                );
              })}
              {items.length === 0 && (
                <p className="px-2.5 py-2 text-xs text-muted-foreground">
                  {t(q ? "agent.sidebar.noMatch" : "agent.work.emptyList")}
                </p>
              )}
            </>
          ) : (
            <SidebarSection>
              {shownRoutines.map((routine) => {
                const on =
                  selected.kind === "routine" && selected.id === routine.id;
                return (
                  <li key={routine.id}>
                    <button
                      type="button"
                      data-slot="agent-routine-item"
                      data-routine-id={routine.id}
                      data-enabled={routine.enabled ? "true" : "false"}
                      aria-current={on ? "true" : undefined}
                      className={sidebarRow(on, "py-2")}
                      onClick={() => {
                        choose({ kind: "routine", id: routine.id });
                      }}
                    >
                      <span className="flex min-w-0 flex-1 flex-col gap-0.5">
                        <span
                          className={cn(
                            "truncate leading-5",
                            !routine.enabled && "text-muted-foreground",
                          )}
                        >
                          {routine.name}
                        </span>
                        <span className="truncate text-[11px] leading-4 text-muted-foreground">
                          {nextRun(routine, now)}
                        </span>
                      </span>
                    </button>
                  </li>
                );
              })}
            </SidebarSection>
          )}
        </div>
      </FadingScrollArea>
      <div className="flex shrink-0 flex-col gap-2">
        <button
          type="button"
          data-slot="agent-settings-open"
          data-trouble={telegramTrouble ? "true" : undefined}
          aria-current={settings ? "true" : undefined}
          className={sidebarRow(settings, "h-9 text-muted-foreground")}
          onClick={() => {
            choose({ kind: "playbooks" });
          }}
        >
          <LuSettings2 className="size-3.5 shrink-0" aria-hidden="true" />
          <span className="min-w-0 flex-1 truncate">
            {t("agent.work.settings")}
          </span>
          {telegramTrouble && (
            <span
              role="img"
              aria-label={t("telegram.needsLook")}
              className="size-1.5 shrink-0 rounded-full bg-warning"
            />
          )}
          {settingsWaiting > 0 && (
            <span className="flex items-center gap-1.5 tabular-nums">
              <StateDot status="running" className="size-1.5" />
              {settingsWaiting}
            </span>
          )}
        </button>
        {balance && (
          <CreditsMeter
            balance={balance}
            layout="spread"
            // A new task has its own way to buy.
            buy={selected.kind !== "new"}
            className="px-2.5 pb-1"
          />
        )}
      </div>
    </div>
  );
}
