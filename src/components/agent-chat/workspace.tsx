import { save } from "@tauri-apps/plugin-dialog";
import { useEffect, useMemo, useRef, useState } from "react";
import { useTranslation } from "react-i18next";
import {
  Composer,
  type ComposerFill,
  type ComposerSend,
} from "@/components/agent-chat/composer";
import type { HostContext } from "@/components/agent-chat/host-call";
import { PlaybooksPane } from "@/components/agent-chat/playbooks";
import { ProfileMemoryPane } from "@/components/agent-chat/profile-memory";
import { TemplateGallery } from "@/components/agent-chat/templates";
import type { PickedTemplate } from "@/components/agent-chat/templates-items";
import { useNow } from "@/components/agent-console-parts";
import { AgentShell, SidebarToggle } from "@/components/agent-shell";
import {
  DEFAULT_RUN_SETTINGS,
  PaneHeader,
  positiveInt,
  settingsOptions,
} from "@/components/agent-tasks/parts";
import { scheduleOf } from "@/components/agent-tasks/repeat-picker";
import { RoutineEditor } from "@/components/agent-tasks/routine-editor";
import { RoutineView } from "@/components/agent-tasks/routine-view";
import { AskProfiles } from "@/components/agent-work/ask-profiles";
import { ChatTask } from "@/components/agent-work/chat-task";
import { useProfileFacts } from "@/components/agent-work/profile-facts";
import { RunTask } from "@/components/agent-work/run-task";
import type { PaneSelection } from "@/components/agent-work/selection";
import {
  AgentSettings,
  type SettingsTab,
} from "@/components/agent-work/settings";
import { Suggestions } from "@/components/agent-work/suggestions";
import { TaskList } from "@/components/agent-work/task-list";
import {
  ConnectedAgentsBar,
  ConnectedAgentsPane,
  type ConnectedAgentsState,
  type ConsoleTab,
} from "@/components/connected-agents";
import { FreeCreditsTerms } from "@/components/credits/free-credits";
import { OutOfCredits } from "@/components/credits/out-of-credits";
import { TelegramPane } from "@/components/telegram/telegram-pane";
import { FadingScrollArea } from "@/components/ui/fading-scroll-area";
import { useAgentChat, useAgentChats } from "@/hooks/use-agent-chat";
import type { AgentConsole } from "@/hooks/use-agent-console";
import { useAgentInbox } from "@/hooks/use-agent-inbox";
import {
  useAgentBalance,
  useAgentBatches,
  useAgentRoutines,
} from "@/hooks/use-agent-tasks";
import { useGroupEvents } from "@/hooks/use-group-events";
import {
  type ChatControl,
  controlAgentChat,
  createAgentChat,
  isTurnActive,
  sendAgentChatMessage,
} from "@/lib/agent-chat";
import { type AgentFocus, focusOf, onAgentFocus } from "@/lib/agent-inbox";
import {
  type AgentBatch,
  type AgentRoutine,
  type AgentRoutineDraft,
  createAgentRoutine,
  exportAgentBatch,
  isTaskActive,
  localTimezone,
  MAX_CONCURRENCY,
  promptTitle,
  routineFromBatch,
  routineFromPrompt,
  routineFromTurn,
  startAgentBatch,
} from "@/lib/agent-tasks";
import {
  type OwnTemplateDraft,
  templateFromTask,
} from "@/lib/agent-templates-own";
import { translateBackendError } from "@/lib/backend-errors";
import { showSpendError } from "@/lib/credit-errors";
import { isAgentOutOfCredits, isFreeWeekWaiting } from "@/lib/credits";
import { showErrorToast, showSuccessToast } from "@/lib/toast-utils";
import type { BrowserProfile } from "@/types";

/** What the agent page shows: the chats, or a view of connected agents. */
export type AgentView = "chat" | ConsoleTab;

/** Opens a new chat, on the profiles named; several make it a run. */
export interface ChatSeed {
  profileIds: string[];
  nonce: number;
  /** What the pane shows; a new chat when none is named. */
  select?: PaneSelection;
}

function upsertRoutine(list: AgentRoutine[], routine: AgentRoutine) {
  return list.some((item) => item.id === routine.id)
    ? list.map((item) => (item.id === routine.id ? routine : item))
    : [routine, ...list];
}

/**
 * The agent page of an account with the agent: chats in one profile, runs in
 * many and routines, with connected agents one step away.
 */
export function AgentWorkspace({
  enabled,
  view,
  onViewChange,
  profiles,
  agentConsole,
  consoleState,
  canSchedule,
  integrations,
  seed,
  onConnectAgent,
  onOpenAccount,
  onTaskShown,
}: {
  /** The page is open: lists load and stay live. */
  enabled: boolean;
  view: AgentView;
  onViewChange: (view: AgentView) => void;
  profiles: BrowserProfile[];
  agentConsole: AgentConsole;
  consoleState: ConnectedAgentsState;
  canSchedule: boolean;
  /** Routine webhooks and result deliveries. */
  integrations: boolean;
  seed: ChatSeed | null;
  onConnectAgent: () => void;
  onOpenAccount: () => void;
  /** The chat or run in view, or null; its questions are answered there. */
  onTaskShown: (id: string | null) => void;
}) {
  const { t } = useTranslation();
  const agentBatches = useAgentBatches(enabled);
  const agentChats = useAgentChats(enabled);
  const balance = useAgentBalance(
    enabled,
    agentBatches.batches,
    agentChats.ended,
  );
  const { routines, adopt: adoptRoutines } = useAgentRoutines(enabled);
  const inbox = useAgentInbox({ enabled });
  const { groups } = useGroupEvents();
  const { batches } = agentBatches;
  const chats = agentChats.chats;

  const [selection, setSelection] = useState<PaneSelection>({ kind: "new" });
  // Null until the person or a seed chooses; then their choice stays.
  const [draftProfiles, setDraftProfiles] = useState<string[] | null>(null);
  const [focusKey, setFocusKey] = useState("");
  const [fill, setFill] = useState<ComposerFill | null>(null);
  const [askEmpty, setAskEmpty] = useState(true);
  const chatId = selection.kind === "chat" ? selection.id : null;
  const shownTask =
    enabled &&
    view === "chat" &&
    (selection.kind === "chat" || selection.kind === "run")
      ? selection.id
      : null;
  useEffect(() => {
    onTaskShown(shownTask);
    return () => {
      onTaskShown(null);
    };
  }, [shownTask, onTaskShown]);
  const { chat, adopt } = useAgentChat(chatId);

  const usable = useMemo(
    () => profiles.filter((profile) => profile.browser === "wayfern"),
    [profiles],
  );
  // A chat from another device names a profile this one may not have.
  const profileNames = useMemo(
    () =>
      new Map([
        ...chats.flatMap((item) =>
          item.profileName ? [[item.profileId, item.profileName] as const] : [],
        ),
        ...batches.flatMap((batch) => Object.entries(batch.names ?? {})),
        ...profiles.map((profile) => [profile.id, profile.name] as const),
      ]),
    [chats, batches, profiles],
  );
  const nameOf = (profileId: string) =>
    profileNames.get(profileId) ?? t("agent.tasks.unknownProfile");

  const select = (next: PaneSelection) => {
    setSelection(next);
    setFill(null);
    onViewChange("chat");
    if (next.kind === "new" || next.kind === "chat") {
      setFocusKey(`${next.kind}:${Date.now()}`);
    }
  };

  /** The task of the newest wait, or a new task when nothing waits. */
  const waitSelection = (): PaneSelection => {
    const newest = inbox.waits.at(-1);
    const focus = newest ? focusOf(newest) : null;
    if (!focus || focus.kind === "inbox") return { kind: "new" };
    return focus.kind === "run"
      ? { kind: "run", id: focus.id, profileId: focus.profileId }
      : focus;
  };
  // A notification, a toast or the profile table asks to show a wait.
  const showFocus = useRef<(focus: AgentFocus) => void>(() => undefined);
  showFocus.current = (focus: AgentFocus) => {
    select(
      focus.kind === "inbox"
        ? waitSelection()
        : focus.kind === "run"
          ? { kind: "run", id: focus.id, profileId: focus.profileId }
          : focus,
    );
  };
  useEffect(
    () =>
      onAgentFocus((focus) => {
        showFocus.current(focus);
      }),
    [],
  );
  // Opened while something waits, a new task gives way to what waits.
  const landed = useRef(false);
  const landing = useRef(waitSelection);
  landing.current = waitSelection;
  useEffect(() => {
    if (!enabled) {
      landed.current = false;
      return;
    }
    if (landed.current || !inbox.loaded) return;
    landed.current = true;
    setSelection((current) =>
      current.kind === "inbox" || (current.kind === "new" && !seeded.current)
        ? landing.current()
        : current,
    );
  }, [enabled, inbox.loaded]);

  const pickTemplate = (picked: PickedTemplate) => {
    select({ kind: "new" });
    setFill({ ...picked, nonce: Date.now() });
  };
  const saveAsTemplate = (draft: OwnTemplateDraft) => {
    const nonce = Date.now();
    select({ kind: "templates", open: { draft, nonce } });
  };

  // Profiles given with the page keep the new task on it.
  const seeded = useRef(false);
  seeded.current = (seed?.profileIds.length ?? 0) > 0;
  const [seenSeed, setSeenSeed] = useState<number | null>(null);
  if (seed && seed.nonce !== seenSeed) {
    setSeenSeed(seed.nonce);
    setSelection(seed.select ?? { kind: "new" });
    if (seed.profileIds.length > 0) setDraftProfiles(seed.profileIds);
    setFocusKey(`seed:${seed.nonce}`);
  }

  const shown = chatId && chat?.id === chatId ? chat : null;
  // Deleted on another device while open here.
  // Only a loaded list can say a chat is gone; a page that opens on a chat
  // has none yet.
  const gone =
    agentChats.loaded &&
    chatId !== null &&
    chat === null &&
    !chats.some((c) => c.id === chatId);
  useEffect(() => {
    if (gone) setSelection({ kind: "new" });
  }, [gone]);
  const usableIds = new Set(usable.map((profile) => profile.id));
  const fallback =
    chats.find((c) => usableIds.has(c.profileId))?.profileId ??
    usable[0]?.id ??
    null;
  const chosen =
    draftProfiles === null
      ? fallback
        ? [fallback]
        : []
      : draftProfiles.filter((id) => usableIds.has(id));

  const send = async ({
    text,
    target,
    repeat,
    settings,
    name,
    columns,
    profileIds = chosen,
  }: ComposerSend & { profileIds?: string[] }): Promise<boolean> => {
    const startUrl = settings.startUrl.trim() || null;
    const maxCredits = positiveInt(settings.maxCredits);
    const concurrency = positiveInt(settings.concurrency, MAX_CONCURRENCY);
    const options = settingsOptions(settings);
    try {
      if (shown && target === "chat") {
        const next = await sendAgentChatMessage(shown.id, text);
        adopt((current) =>
          current &&
          current.id === next.id &&
          current.updatedAt > next.updatedAt
            ? current
            : next,
        );
      } else if (target === "routine") {
        const routine = await createAgentRoutine({
          ...routineFromPrompt(text, profileIds, name),
          startUrl,
          schedule: scheduleOf(repeat),
          maxCreditsPerRun: maxCredits,
          concurrency,
          ...options,
          autonomy: settings.autonomy,
          output: columns.length > 0 ? { columns } : null,
        });
        adoptRoutines((current) => upsertRoutine(current, routine));
        showSuccessToast(t("agent.routines.created"));
        select({ kind: "routine", id: routine.id });
      } else if (target === "run") {
        const batch = await startAgentBatch({
          profileIds,
          prompt: text,
          startUrl,
          autonomy: settings.autonomy,
          maxCredits,
          concurrency,
          ...options,
          columns,
        });
        agentBatches.adopt((current) =>
          current.some((item) => item.id === batch.id)
            ? current
            : [batch, ...current],
        );
        select({ kind: "run", id: batch.id });
      } else {
        if (profileIds.length === 0) return false;
        const created = await createAgentChat(profileIds[0], text, options);
        setSelection({ kind: "chat", id: created.id });
        adopt(created);
      }
      setFill(null);
      return true;
    } catch (error) {
      showSpendError(t, error);
      return false;
    }
  };

  const control = (action: ChatControl) => {
    if (!shown) return;
    controlAgentChat(shown.id, action).catch((error: unknown) => {
      showErrorToast(translateBackendError(t, error));
    });
  };

  const host: HostContext = {
    profiles: usable,
    groups,
    batches,
    canSchedule,
    onUpgrade: onOpenAccount,
    onOpen: select,
  };

  const ask = (
    <Composer
      chat={null}
      profileCount={chosen.length}
      canSchedule={canSchedule}
      onUpgrade={onOpenAccount}
      disabled={usable.length === 0}
      reason={chosen.length === 0 ? t("agent.work.pickOne") : null}
      focusKey={focusKey}
      onSend={send}
      onControl={control}
      onEmptyChange={setAskEmpty}
      hero
      fill={fill}
      leading={
        <span
          data-slot="ask-count"
          className="truncate px-2.5 text-sm font-medium tabular-nums"
        >
          {chosen.length > 0 &&
            t("agent.work.inProfiles", { count: chosen.length })}
        </span>
      }
    />
  );

  const batch =
    selection.kind === "run"
      ? batches.find((item) => item.id === selection.id)
      : undefined;
  const routine =
    selection.kind === "routine"
      ? routines.find((item) => item.id === selection.id)
      : undefined;
  const finishedRuns = batches.filter((item) => item.finished).length;

  const factsOf = useProfileFacts(profiles);
  const now = useNow(30_000);
  const workingIn = new Set([
    ...batches.flatMap((item) =>
      item.tasks
        .filter((task) => isTaskActive(task.status))
        .map((task) => task.profileId),
    ),
    ...chats
      .filter((item) => item.status && isTurnActive({ status: item.status }))
      .map((item) => item.profileId),
  ]);
  // The newest task of each profile: the newer entry is written last.
  const lastTask = new Map(
    [
      ...chats.map((item) => ({
        at: item.updatedAt,
        title: item.title,
        ids: [item.profileId],
      })),
      ...batches.map((item) => ({
        at: item.createdAt,
        title: promptTitle(item.prompt),
        ids: item.tasks.map((task) => task.profileId),
      })),
    ]
      .sort((a, b) => a.at - b.at)
      .flatMap((item) => item.ids.map((id) => [id, item.title] as const)),
  );
  const repeatDaily = (draft: AgentRoutineDraft) => {
    select({
      kind: "draft",
      draft: {
        ...draft,
        schedule: canSchedule
          ? { cron: "0 9 * * *", timezone: localTimezone() }
          : null,
      },
      nonce: Date.now(),
    });
  };
  const exportWork = async (batch: AgentBatch) => {
    const path = await save({
      defaultPath: `task-${new Date().toISOString().slice(0, 10)}.csv`,
      filters: [{ name: "CSV", extensions: ["csv"] }],
    });
    if (!path) return;
    try {
      const count = await exportAgentBatch(batch.id, path);
      showSuccessToast(t("agent.output.exported", { count }));
    } catch (error) {
      showErrorToast(translateBackendError(t, error));
    }
  };

  const settingsTab: SettingsTab | null =
    view !== "chat"
      ? "console"
      : selection.kind === "playbooks" ||
          selection.kind === "memory" ||
          selection.kind === "telegram"
        ? selection.kind
        : null;
  const settingsPane = (tab: SettingsTab) => {
    switch (tab) {
      case "playbooks":
        return <PlaybooksPane />;
      case "telegram":
        return <TelegramPane />;
      case "memory":
        return (
          <ProfileMemoryPane
            profileId={
              (selection.kind === "memory" ? selection.profileId : null) ??
              fallback
            }
            profiles={usable}
            groups={groups}
            onProfile={(profileId) => {
              setSelection({ kind: "memory", profileId });
            }}
          />
        );
      case "console": {
        const shownTab = view === "chat" ? "conversation" : view;
        return (
          <>
            <ConnectedAgentsBar
              tab={shownTab}
              onTab={onViewChange}
              state={consoleState}
              agentConsole={agentConsole}
              onConnectAgent={onConnectAgent}
            />
            {/* In a low window the pane scrolls and keeps a usable height. */}
            <div className="flex min-h-0 flex-1 flex-col overflow-y-auto">
              <div className="flex min-h-80 flex-1 flex-col">
                <ConnectedAgentsPane
                  tab={shownTab}
                  onTab={onViewChange}
                  state={consoleState}
                  agentConsole={agentConsole}
                  profiles={profiles}
                  onConnectAgent={onConnectAgent}
                  onOpenAccount={onOpenAccount}
                />
              </div>
            </div>
          </>
        );
      }
    }
  };

  const pane = () => {
    if (settingsTab) {
      return (
        <AgentSettings
          tab={settingsTab}
          waiting={agentConsole.openRequests.length}
          onTab={(tab) => {
            if (tab === "console") onViewChange("conversation");
            else if (tab === "memory") select({ kind: tab, profileId: null });
            else select({ kind: tab });
          }}
        >
          {settingsPane(settingsTab)}
        </AgentSettings>
      );
    }
    if (batch) {
      return (
        <RunTask
          key={`${batch.id}:${selection.kind === "run" ? (selection.profileId ?? "") : ""}`}
          batch={batch}
          title={routines.find((item) => item.id === batch.routineId)?.name}
          focusProfileId={
            selection.kind === "run" ? (selection.profileId ?? null) : null
          }
          factsOf={factsOf}
          onExport={() => void exportWork(batch)}
          onRepeat={
            batch.routineId
              ? undefined
              : () => {
                  repeatDaily({
                    ...routineFromBatch(batch),
                    output:
                      batch.columns.length > 0
                        ? { columns: batch.columns }
                        : null,
                  });
                }
          }
          onAskMore={(text) =>
            send({
              text,
              target: "run",
              repeat: { kind: "once" },
              settings: DEFAULT_RUN_SETTINGS,
              name: null,
              columns: batch.columns,
              profileIds: batch.tasks.map((task) => task.profileId),
            })
          }
        />
      );
    }
    if (routine) {
      return (
        <RoutineView
          key={routine.id}
          routine={routine}
          lead={<SidebarToggle />}
          profiles={usable}
          groups={groups}
          canSchedule={canSchedule}
          integrations={integrations}
          onUpgrade={onOpenAccount}
          onSaveTemplate={() => {
            saveAsTemplate(templateFromTask(routine));
          }}
          finishedRuns={finishedRuns}
          onSaved={(saved) => {
            adoptRoutines((current) => upsertRoutine(current, saved));
          }}
          onRan={(started) => {
            agentBatches.adopt((current) =>
              current.some((item) => item.id === started.id)
                ? current
                : [started, ...current],
            );
            select({ kind: "run", id: started.id });
          }}
          onDeleted={() => {
            adoptRoutines((current) =>
              current.filter((item) => item.id !== routine.id),
            );
            select({ kind: "new" });
          }}
        />
      );
    }
    if (selection.kind === "draft") {
      return (
        <section
          data-slot="agent-routine-draft"
          className="flex min-h-0 min-w-0 flex-1 flex-col gap-3"
        >
          <PaneHeader
            lead={<SidebarToggle />}
            title={t("agent.routines.new")}
          />
          <FadingScrollArea className="min-h-0 flex-1">
            <div className="mx-auto w-full max-w-2xl py-1">
              <RoutineEditor
                key={selection.nonce}
                id={null}
                initial={selection.draft}
                profiles={usable}
                groups={groups}
                canSchedule={canSchedule}
                onUpgrade={onOpenAccount}
                onCancel={() => {
                  select({ kind: "new" });
                }}
                onSaved={(saved) => {
                  adoptRoutines((current) => upsertRoutine(current, saved));
                  select({ kind: "routine", id: saved.id });
                }}
              />
            </div>
          </FadingScrollArea>
        </section>
      );
    }
    if (selection.kind === "templates") {
      return (
        <TemplateGallery
          open={selection.open ?? null}
          canSchedule={canSchedule}
          onPick={pickTemplate}
          onWriteOwn={() => {
            select({ kind: "new" });
          }}
        />
      );
    }
    if (shown) {
      return (
        <ChatTask
          chat={shown}
          facts={factsOf(shown.profileId)}
          balance={balance}
          host={host}
          onSend={(text) =>
            send({
              text,
              target: "chat",
              repeat: { kind: "once" },
              settings: DEFAULT_RUN_SETTINGS,
              name: null,
              columns: [],
            })
          }
          onControl={control}
          onSaveRoutine={(index) => {
            repeatDaily(routineFromTurn(shown, index));
          }}
          onSaveTemplate={(index) => {
            saveAsTemplate(templateFromTask(routineFromTurn(shown, index)));
          }}
          onOpenMemory={() => {
            select({ kind: "memory", profileId: shown.profileId });
          }}
        />
      );
    }
    if (selection.kind === "chat") return <div className="flex-1" />;
    return (
      <section
        data-slot="chat-conversation"
        className="@container flex min-h-0 min-w-0 flex-1 flex-col"
      >
        <SidebarToggle />
        <div
          data-slot="chat-empty"
          className="mx-auto flex min-h-0 w-full max-w-4xl flex-1 flex-col gap-5 pt-4 @[46rem]:pt-8"
        >
          <h2 className="shrink-0 px-2 text-2xl font-medium tracking-tight">
            {t("agent.home.title")}
          </h2>
          {usable.length === 0 && (
            <p className="px-2 text-sm text-muted-foreground">
              {t("agent.chat.noProfiles")}
            </p>
          )}
          {balance && isAgentOutOfCredits(balance) && (
            <OutOfCredits balance={balance} />
          )}
          {ask}
          {balance && isFreeWeekWaiting(balance) && (
            <FreeCreditsTerms className="shrink-0 px-2" />
          )}
          {askEmpty && (
            <div className="shrink-0">
              <Suggestions
                onPick={(picked) => {
                  setFill({ ...picked, nonce: Date.now() });
                }}
                onShowAll={() => {
                  select({ kind: "templates", open: { nonce: Date.now() } });
                }}
              />
            </div>
          )}
          {usable.length > 0 && (
            <AskProfiles
              profiles={usable}
              groups={groups}
              factsOf={factsOf}
              selected={chosen}
              onChange={setDraftProfiles}
              working={workingIn}
              lastTask={lastTask}
            />
          )}
        </div>
      </section>
    );
  };

  return (
    <AgentShell
      label={t("agent.shell.sidebar")}
      sidebar={
        <TaskList
          chats={chats}
          batches={batches}
          routines={routines}
          waits={inbox.waits}
          selected={selection}
          settingsOpen={settingsTab !== null}
          nameOf={nameOf}
          balance={balance}
          settingsWaiting={agentConsole.openRequests.length}
          now={now}
          onSelect={select}
        />
      }
    >
      <div data-slot="agent-chat" className="flex min-h-0 flex-1 flex-col">
        {pane()}
      </div>
    </AgentShell>
  );
}
