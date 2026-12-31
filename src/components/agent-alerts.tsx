import {
  createContext,
  type ReactNode,
  useContext,
  useId,
  useState,
} from "react";
import { useTranslation } from "react-i18next";
import {
  LuAppWindow,
  LuHand,
  LuInbox,
  LuMessageCircleQuestion,
  LuPause,
  LuSend,
  LuUndo2,
} from "react-icons/lu";
import { useNow, useTimeFormat } from "@/components/agent-console-parts";
import { useTilesInView } from "@/components/profile-grid/tiles-in-view";
import { Button } from "@/components/ui/button";
import { Input } from "@/components/ui/input";
import { Label } from "@/components/ui/label";
import type { AgentConsole } from "@/hooks/use-agent-console";
import { useWaitWords } from "@/hooks/use-agent-inbox";
import {
  type AgentAlert,
  type AgentHold,
  type AgentsPause,
  type AgentThreadItem,
  agentAlerts,
  MAX_TEXT_CHARS,
  sessionLabel,
} from "@/lib/agent-console";
import { type AgentFocus, type AgentWait, focusOf } from "@/lib/agent-inbox";
import { cn } from "@/lib/utils";

/** Rows shown before "Show more". */
const FOLDED_ROWS = 2;

type Row = AgentAlert | { kind: "wait"; wait: AgentWait };

function rowKey(row: Row): string {
  switch (row.kind) {
    case "request":
      return `request-${row.item.id}`;
    case "hold":
      return `hold-${row.hold.profile_id}`;
    case "paused":
      return "paused";
    case "wait":
      return `wait-${row.wait.key}`;
  }
}

/** Chat waits go after the console's requests, before what the person holds. */
function rowsOf(alerts: AgentAlert[], waits: readonly AgentWait[]): Row[] {
  const split = alerts.findIndex((alert) => alert.kind === "hold");
  const end = split === -1 ? alerts.length : split;
  return [
    ...alerts.slice(0, end),
    ...waits.map((wait) => ({ kind: "wait" as const, wait })),
    ...alerts.slice(end),
  ];
}

/** One line for each row, where the page below needs the room. */
const Compact = createContext(false);

function AlertRow({
  testId,
  asks,
  icon,
  title,
  at,
  now,
  children,
  actions,
}: {
  testId: string;
  /** The row waits for an answer, not only for the person's hand-back. */
  asks: boolean;
  icon: ReactNode;
  title: string;
  at: number;
  now: number;
  children?: ReactNode;
  actions: ReactNode;
}) {
  const { relative } = useTimeFormat();
  const compact = useContext(Compact);
  return (
    <li
      data-testid={testId}
      data-compact={compact || undefined}
      className={cn(
        "flex flex-wrap items-center gap-x-3 rounded-xl pl-3",
        compact ? "gap-y-1 py-1 pr-1" : "gap-y-2 py-2 pr-2",
        asks ? "bg-warning/10" : "bg-foreground/5",
      )}
    >
      <span
        aria-hidden="true"
        className={cn(
          "shrink-0 [&>svg]:size-4",
          asks ? "text-warning-text" : "text-muted-foreground",
        )}
      >
        {icon}
      </span>
      <div
        className={cn(
          "flex min-w-0 flex-1 basis-64",
          compact ? "items-baseline gap-2" : "flex-col gap-0.5",
        )}
      >
        <p className="flex min-w-0 items-baseline gap-1.5">
          <span className="truncate text-sm font-medium">{title}</span>
          {!compact && (
            <time
              dateTime={new Date(at).toISOString()}
              className="shrink-0 text-xs text-muted-foreground"
            >
              {relative(at, now)}
            </time>
          )}
        </p>
        {children}
      </div>
      <div className="ml-auto flex flex-wrap items-center justify-end gap-1.5">
        {actions}
      </div>
    </li>
  );
}

function Body({ children }: { children: ReactNode }) {
  if (useContext(Compact)) {
    return (
      <p className="min-w-0 flex-1 truncate text-sm text-muted-foreground">
        {children}
      </p>
    );
  }
  return (
    <p className="line-clamp-3 text-sm break-words whitespace-pre-wrap">
      {children}
    </p>
  );
}

function Hint({ children }: { children: ReactNode }) {
  if (useContext(Compact)) return null;
  return <p className="text-xs text-muted-foreground">{children}</p>;
}

function useBusy() {
  const [busy, setBusy] = useState(false);
  const run = async (action: () => Promise<unknown>) => {
    setBusy(true);
    try {
      await action();
    } finally {
      setBusy(false);
    }
  };
  return [busy, run] as const;
}

function ShowWindowButton({
  profileId,
  agentConsole,
}: {
  profileId: string;
  agentConsole: AgentConsole;
}) {
  const { t } = useTranslation();
  return (
    <Button
      type="button"
      variant="soft"
      size="sm"
      className="rounded-lg text-xs"
      data-testid="agent-show-window"
      onClick={() => {
        void agentConsole.showWindow(profileId);
      }}
    >
      <LuAppWindow className="size-3.5" aria-hidden="true" />
      {t("agent.actions.showWindow")}
    </Button>
  );
}

function RequestRow({
  item,
  agentConsole,
  nameOf,
  now,
}: {
  item: AgentThreadItem;
  agentConsole: AgentConsole;
  nameOf: (profileId: string) => string;
  now: number;
}) {
  const { t } = useTranslation();
  const [answer, setAnswer] = useState("");
  const [busy, run] = useBusy();
  const answerId = useId();
  const session = agentConsole.sessions.find(
    (entry) => entry.session_id === item.session_id,
  );
  const agent = sessionLabel(
    session,
    t("agent.sessions.fallback"),
    t("agent.sessions.website"),
  );
  const profile = item.profile_id ? nameOf(item.profile_id) : null;
  const isHelp = item.kind === "help";
  const title = isHelp
    ? profile
      ? t("agent.alerts.help", { agent, profile })
      : t("agent.request.helpTitle", { agent })
    : profile
      ? t("agent.alerts.question", { agent, profile })
      : t("agent.request.questionTitle", { agent });

  const send = (text: string) =>
    run(async () => {
      if (await agentConsole.answer(item.id, text)) setAnswer("");
    });

  const dismiss = (
    <Button
      type="button"
      variant="subtle"
      size="sm"
      className="rounded-lg text-xs"
      disabled={busy}
      data-testid="agent-dismiss"
      onClick={() => {
        void run(() => agentConsole.dismiss(item.id));
      }}
    >
      {t("agent.actions.dismiss")}
    </Button>
  );

  return (
    <AlertRow
      testId={`agent-request-${item.id}`}
      asks
      icon={isHelp ? <LuHand /> : <LuMessageCircleQuestion />}
      title={title}
      at={item.at}
      now={now}
      actions={
        isHelp ? (
          <>
            {item.profile_id && (
              <ShowWindowButton
                profileId={item.profile_id}
                agentConsole={agentConsole}
              />
            )}
            <Button
              type="button"
              size="sm"
              className="rounded-lg text-xs"
              disabled={busy}
              data-testid="agent-help-hand-back"
              onClick={() => {
                void send("");
              }}
            >
              <LuUndo2 className="size-3.5" aria-hidden="true" />
              {t("agent.actions.handBack")}
            </Button>
            {dismiss}
          </>
        ) : (
          <>
            {item.choices.map((choice) => (
              <Button
                key={choice}
                type="button"
                variant="soft"
                size="sm"
                className="rounded-lg text-xs"
                disabled={busy}
                data-testid="agent-choice"
                onClick={() => {
                  void send(choice);
                }}
              >
                {choice}
              </Button>
            ))}
            <form
              className="flex items-center gap-1.5"
              onSubmit={(event) => {
                event.preventDefault();
                if (answer.trim()) void send(answer.trim());
              }}
            >
              <Label htmlFor={answerId} className="sr-only">
                {t("agent.request.answerLabel")}
              </Label>
              <Input
                id={answerId}
                variant="soft"
                value={answer}
                maxLength={MAX_TEXT_CHARS}
                placeholder={t("agent.request.answerPlaceholder")}
                className="h-8 w-44 text-xs md:text-xs"
                data-testid="agent-answer-input"
                onChange={(event) => {
                  setAnswer(event.target.value);
                }}
              />
              <Button
                type="submit"
                size="icon"
                className="size-8 rounded-lg"
                disabled={busy || answer.trim().length === 0}
                aria-label={t("agent.request.send")}
                data-testid="agent-answer-send"
              >
                <LuSend className="size-3.5" aria-hidden="true" />
              </Button>
            </form>
            {dismiss}
          </>
        )
      }
    >
      <Body>{item.text}</Body>
      {isHelp && item.profile_id && <Hint>{t("agent.alerts.helpHint")}</Hint>}
    </AlertRow>
  );
}

function HoldRow({
  hold,
  agentConsole,
  nameOf,
  now,
}: {
  hold: AgentHold;
  agentConsole: AgentConsole;
  nameOf: (profileId: string) => string;
  now: number;
}) {
  const { t } = useTranslation();
  const [busy, run] = useBusy();
  return (
    <AlertRow
      testId={`agent-hold-${hold.profile_id}`}
      asks={false}
      icon={<LuHand />}
      title={t("agent.alerts.held", { profile: nameOf(hold.profile_id) })}
      at={hold.since}
      now={now}
      actions={
        <>
          <ShowWindowButton
            profileId={hold.profile_id}
            agentConsole={agentConsole}
          />
          <Button
            type="button"
            size="sm"
            className="rounded-lg text-xs"
            disabled={busy}
            data-testid="agent-alert-hand-back"
            onClick={() => {
              void run(() => agentConsole.handBack(hold.profile_id, null));
            }}
          >
            <LuUndo2 className="size-3.5" aria-hidden="true" />
            {t("agent.actions.handBack")}
          </Button>
        </>
      }
    >
      {hold.note && (
        <Hint>{t("agent.pause.bannerNote", { note: hold.note })}</Hint>
      )}
    </AlertRow>
  );
}

function PausedRow({
  pause,
  agentConsole,
  now,
}: {
  pause: AgentsPause;
  agentConsole: AgentConsole;
  now: number;
}) {
  const { t } = useTranslation();
  const [busy, run] = useBusy();
  return (
    <AlertRow
      testId="agent-paused-banner"
      asks={false}
      icon={<LuPause />}
      title={t("agent.alerts.paused")}
      at={pause.since}
      now={now}
      actions={
        <Button
          type="button"
          size="sm"
          className="rounded-lg text-xs"
          disabled={busy}
          data-testid="agent-resume"
          onClick={() => {
            void run(() => agentConsole.setPaused(false, null));
          }}
        >
          {t("agent.pause.resume")}
        </Button>
      }
    >
      {pause.note && (
        <Hint>{t("agent.pause.bannerNote", { note: pause.note })}</Hint>
      )}
    </AlertRow>
  );
}

function WaitRow({
  wait,
  nameOf,
  onOpenWait,
  now,
}: {
  wait: AgentWait;
  nameOf: (profileId: string) => string;
  onOpenWait: (focus: AgentFocus) => void;
  now: number;
}) {
  const { t } = useTranslation();
  const words = useWaitWords();
  return (
    <AlertRow
      testId={`agent-wait-${wait.key}`}
      asks
      icon={<LuInbox />}
      title={t(
        wait.kind === "change"
          ? "agent.inbox.notifyChange"
          : "agent.inbox.notifyQuestion",
        { name: nameOf(wait.profileId) },
      )}
      at={wait.at}
      now={now}
      actions={
        <Button
          type="button"
          size="sm"
          className="rounded-lg text-xs"
          data-testid="agent-wait-open"
          onClick={() => {
            onOpenWait(focusOf(wait));
          }}
        >
          {t("agent.notify.open")}
        </Button>
      }
    >
      <Body>{words(wait)}</Body>
    </AlertRow>
  );
}

/**
 * Everything agents wait for, on every page until it is settled: their
 * questions and help requests, the profiles the person holds, and the pause.
 */
export function AgentAlerts({
  agentConsole,
  waits,
  nameOf,
  onOpenWait,
  compact = false,
}: {
  agentConsole: AgentConsole;
  /** The page below shows the profiles as tiles, and needs the room. */
  compact?: boolean;
  /** What the agent's own chats and runs wait for. */
  waits: readonly AgentWait[];
  nameOf: (profileId: string) => string;
  onOpenWait: (focus: AgentFocus) => void;
}) {
  const { t } = useTranslation();
  const now = useNow();
  const [expanded, setExpanded] = useState(false);
  const inView = useTilesInView();
  const rows = rowsOf(
    agentAlerts(agentConsole.thread, agentConsole.holds, agentConsole.paused),
    // An amber tile on the screen says it, and leads to the same place.
    compact ? waits.filter((wait) => !inView.has(wait.profileId)) : waits,
  );
  if (rows.length === 0) return null;
  // The pause is one short line and never hides a request.
  const limit = FOLDED_ROWS + (rows[0].kind === "paused" ? 1 : 0);
  const folds = rows.length > limit;
  const shown = folds && !expanded ? rows.slice(0, limit) : rows;
  const asking = rows.filter(
    (row) => row.kind === "request" || row.kind === "wait",
  ).length;

  return (
    <Compact.Provider value={compact}>
      <section
        data-testid="agent-alerts"
        aria-label={t("agent.alerts.label")}
        className="flex shrink-0 flex-col gap-1.5 px-3 pt-2.5"
      >
        <p className="sr-only" aria-live="polite">
          {t("agent.request.waitingCount", { count: asking })}
        </p>
        <ul
          className={cn(
            "flex flex-col gap-1.5",
            expanded && "max-h-[45vh] overflow-y-auto",
          )}
        >
          {shown.map((row) => {
            const key = rowKey(row);
            switch (row.kind) {
              case "request":
                return (
                  <RequestRow
                    key={key}
                    item={row.item}
                    agentConsole={agentConsole}
                    nameOf={nameOf}
                    now={now}
                  />
                );
              case "hold":
                return (
                  <HoldRow
                    key={key}
                    hold={row.hold}
                    agentConsole={agentConsole}
                    nameOf={nameOf}
                    now={now}
                  />
                );
              case "paused":
                return (
                  <PausedRow
                    key={key}
                    pause={row.pause}
                    agentConsole={agentConsole}
                    now={now}
                  />
                );
              case "wait":
                return (
                  <WaitRow
                    key={key}
                    wait={row.wait}
                    nameOf={nameOf}
                    onOpenWait={onOpenWait}
                    now={now}
                  />
                );
            }
          })}
        </ul>
        {folds && (
          <Button
            type="button"
            variant="subtle"
            size="sm"
            aria-expanded={expanded}
            className="self-start rounded-lg text-xs"
            data-testid="agent-alerts-more"
            onClick={() => {
              setExpanded((value) => !value);
            }}
          >
            {expanded
              ? t("agent.alerts.showLess")
              : t("agent.alerts.showMore", { count: rows.length - limit })}
          </Button>
        )}
      </section>
    </Compact.Provider>
  );
}
