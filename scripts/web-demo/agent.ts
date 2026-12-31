import type { RunSettings } from "@/components/agent-tasks/parts";
import i18n from "@/i18n";
import type { AgentChat, ChatTurn } from "@/lib/agent-chat";
import type {
  AgentBatch,
  AgentColumn,
  AgentData,
  AgentPoint,
  AgentRoutine,
  AgentRoutineDraft,
  AgentRoutineRun,
  AgentStep,
  AgentTask,
  AgentTaskRequest,
} from "@/lib/agent-tasks";
import { emit, type Handler } from "./bridge";
import {
  inboxPage,
  MESSAGES,
  newId,
  profiles,
  routeOf,
  type Shop,
  shopOf,
  shopPage,
} from "./business";
import type { Step } from "./stage/inbox";
import { words } from "./words";

/**
 * The agent of the demo. It plays a prepared task in the profiles the visitor
 * chose: eight shops with their orders, the route of each profile, or one
 * sample answer for a task in the visitor's own words.
 */
const say = words.agent;
const fill = (text: string, value: string | number) =>
  text.replace(/\{\w+\}/, String(value));

/** One moment of the work in one profile, in seconds from its start. */
interface Moment {
  at: number;
  text: string;
  page: string | null;
  point: [x: number, y: number] | null;
}
interface Script {
  host: string;
  moments: Moment[];
  end: number;
  result: string;
  /** The values of the columns, in their order. */
  values: (string | number | boolean)[];
  credits: number;
}

function shopScript(shop: Shop, order: number): Script {
  const { key, side, fresh, late, warning } = shop;
  const home = shopPage(key, "home");
  const orders = (row?: number) => shopPage(key, "orders", row);
  const row = (n: number): [number, number] => [
    side ? 0.4 : 0.28,
    (side ? 0.225 : 0.36) + n * 0.117,
  ];
  const start = 0.4 + order * 0.13;
  const moments: Moment[] = [
    { at: start, text: say.openSeller, page: home, point: null },
    {
      at: start + 0.9,
      text: say.today,
      page: shopPage(key, "home", 0),
      point: side ? [0.3, 0.3] : [0.12, 0.43],
    },
    {
      at: start + 1.8,
      text: say.openOrders,
      page: orders(),
      point: side ? [0.09, 0.26] : [0.41, 0.07],
    },
  ];
  let at = start + 2.6;
  for (let n = 0; n < Math.max(1, Math.min(fresh, 5)); n += 1) {
    moments.push({
      at,
      text: fresh ? fill(say.count, n + 1) : say.noOrders,
      page: orders(n),
      point: row(n),
    });
    at += 0.75;
  }
  if (late) {
    moments.push(
      { at, text: fill(say.late, late), page: orders(6), point: row(6) },
      {
        at: at + 1.1,
        text: fill(say.readOrder, late),
        page: shopPage(key, "order"),
        point: [0.46, 0.38],
      },
    );
    at += 2.3;
  }
  if (warning) {
    const health = shopPage(key, "health");
    moments.push(
      {
        at,
        text: say.openAccount,
        page: health,
        point: side ? [0.1, 0.43] : [0.69, 0.07],
      },
      {
        at: at + 1.1,
        text: say.readWarning,
        page: health,
        point: [0.62, 0.38],
      },
    );
    at += 2.3;
  }
  const problem = late
    ? fill(say.late, late)
    : warning
      ? say.warning
      : say.none;
  return {
    host: shop.host,
    moments,
    end: at + 0.3,
    result: `${fresh}. ${problem}`,
    values: [fresh, problem],
    credits: 1.5 + (order % 4) * 0.36,
  };
}

/** What a task finds that is not about orders, by its number of columns. */
function scriptOf(profileId: string, order: number, columns: number): Script {
  const shop = shopOf(profileId);
  if (shop && columns === 2) return shopScript(shop, order);
  const profile = profiles.find((one) => one.id === profileId);
  const place = routeOf(profile?.proxy_id);
  const page = shop ? shopPage(shop.key, "home") : null;
  const start = 0.4 + order * 0.13;
  // The app's own suggestions: signed in (account, yes, notices) and the
  // match of the proxy (IP, country, yes).
  const found =
    columns === 3 && !shop && place
      ? [place.ip, place.country, true]
      : columns === 3
        ? [profile?.name ?? "", true, shop?.warning ? say.warning : say.none]
        : Array.from({ length: columns }, () => say.none);
  return {
    host: shop?.host ?? "page.example",
    moments: [
      { at: start, text: say.openPage, page, point: null },
      { at: start + 1.4, text: say.readPage, page, point: [0.4, 0.45] },
    ],
    end: start + 2.8,
    result: columns ? found.join(", ") : say.sample,
    values: found,
    credits: 1.4,
  };
}

const point = (at: Moment["point"]): AgentPoint | null =>
  at && { x: at[0] * 560, y: at[1] * 350, width: 560, height: 350 };
const copy = <T>(value: T): T => structuredClone(value);

/** The agent works faster here than in the app, and its clock shows the time of a real run. */
const PACE = 8;
const shown = new Map<string, { image: string; host: string }>();
const batches: AgentBatch[] = [];
const steps = new Map<string, AgentStep[]>();
const running = new Map<string, { startedAt: number; timers: number[] }>();
const routines: AgentRoutine[] = [];
const routineRuns = new Map<string, AgentRoutineRun[]>();
const chats: AgentChat[] = [];

/**
 * The task of the play. The windows over the app do the work, and each says
 * here what it did, so that the app and its windows never disagree.
 */
const LED_PACE = 13;
/** Such a run takes this long at least, also when a visitor scrolled over the play. */
const LED_LEAST_MS = 96_000;
const LED_CREDITS = [6.2, 4.7, 5.1];
let led: AgentBatch | null = null;
const isLed = (request: AgentTaskRequest) =>
  request.prompt === words.messages.task &&
  leads &&
  request.profileIds.every((id) =>
    MESSAGES.some((_, n) => profiles[n]?.id === id),
  );
let leads = false;
/** What the play asks for: a number for each profile, so that the app can add them up. */
export const columnsOfPlay = (): AgentColumn[] =>
  leads ? [{ name: words.messages.column, type: "number", count: true }] : [];
/** In the play the agent sends the answers without a question. */
export const settingsOfPlay = (): Partial<RunSettings> =>
  leads ? { autonomy: "auto" } : {};
/** Somebody plays the next task of the messages. */
export function takeLead(): void {
  leads = true;
}

export function ledStep(order: number, kind: Step | "start", index: number) {
  const task = led?.tasks[order];
  const messages = MESSAGES[order];
  if (!led || !task || !messages) return;
  const from = messages.from[index] ?? "";
  const moment = kind === "start" ? 0 : index * 2 + (kind === "sent" ? 2 : 1);
  if (kind !== "start") {
    shown.set(task.profileId, {
      image: inboxPage(order, kind, index),
      host: messages.host,
    });
  }
  if (kind !== "type") {
    const { opens, answers, sent } = words.messages;
    const step: AgentStep = {
      index: moment,
      kind: "act",
      text:
        kind === "start" ? opens : fill(kind === "open" ? answers : sent, from),
      url: `https://${kind === "start" ? "whoami.example" : messages.host}`,
      at: Date.now(),
    };
    steps.get(stepKey(led.id, task.profileId))?.push(step);
    Object.assign(task, {
      status: "running",
      startedAt: task.startedAt ?? Date.now(),
      stepCount: moment + 1,
      creditsUsed:
        ((LED_CREDITS[order] ?? 5) * (moment + 1)) /
        (messages.from.length * 2 + 1),
      lastStep: step,
    } satisfies Partial<AgentTask>);
  }
  report(led);
}

function ledEnd(order: number, end: Partial<AgentTask>): void {
  const task = led?.tasks[order];
  if (!led || !task) return;
  Object.assign(task, { finishedAt: Date.now(), ...end });
  report(led);
}
export const ledStopped = (order: number): void =>
  ledEnd(order, { status: "stopped" });
export const ledDone = (order: number): void =>
  ledEnd(order, {
    status: "done",
    result: fill(words.messages.done, MESSAGES[order]?.from.join(", ") ?? ""),
    data: { [words.messages.column]: MESSAGES[order]?.from.length ?? 0 },
    creditsUsed: LED_CREDITS[order] ?? 5,
  });

const SUGGESTIONS = ["orders", "signedIn", "match"] as const;
/** The short name of a task that came from one of the app's suggestions. */
function titleOf(prompt: string): string {
  const known = SUGGESTIONS.find(
    (id) => i18n.t(`agent.work.suggestions.${id}.prompt`) === prompt,
  );
  return known ? i18n.t(`agent.work.suggestions.${known}.title`) : prompt;
}

const stepKey = (batchId: string, profileId: string) =>
  `${batchId}/${profileId}`;

function report(batch: AgentBatch): void {
  const count = (...states: AgentTask["status"][]) =>
    batch.tasks.filter((task) => states.includes(task.status)).length;
  const run = running.get(batch.id);
  if (run) {
    batch.createdAt = Math.round(
      Date.now() -
        (Date.now() - run.startedAt) * (batch === led ? LED_PACE : PACE),
    );
  }
  batch.tally = {
    queued: count("queued"),
    active: count("launching", "running", "paused"),
    done: count("done"),
    failed: count("failed"),
    stopped: count("stopped"),
    creditsUsed: Math.round(
      batch.tasks.reduce((sum, task) => sum + task.creditsUsed, 0),
    ),
  };
  batch.finished = batch.tally.queued + batch.tally.active === 0;
  if (batch.finished && batch === led) {
    batch.createdAt = Math.min(batch.createdAt, Date.now() - LED_LEAST_MS);
  }
  if (batch.finished) running.delete(batch.id);
  emit("agent-batch", copy(batch));
}

function play(batch: AgentBatch): void {
  const timers: number[] = [];
  running.set(batch.id, { startedAt: Date.now(), timers });
  for (const [order, task] of batch.tasks.entries()) {
    const script = scriptOf(task.profileId, order, batch.columns.length);
    const log: AgentStep[] = [];
    steps.set(stepKey(batch.id, task.profileId), log);
    const later = (seconds: number, run: () => void) => {
      timers.push(window.setTimeout(run, seconds * 1000));
    };
    for (const [index, moment] of script.moments.entries()) {
      later(moment.at, () => {
        const step: AgentStep = {
          index,
          kind: "act",
          text: moment.text,
          url: `https://${script.host}/`,
          at: Date.now(),
        };
        log.push(step);
        if (moment.page) {
          shown.set(task.profileId, { image: moment.page, host: script.host });
        }
        Object.assign(task, {
          status: "running",
          startedAt: task.startedAt ?? Date.now(),
          stepCount: index + 1,
          creditsUsed: (script.credits * (index + 1)) / script.moments.length,
          lastStep: step,
          pointer: point(moment.point),
        } satisfies Partial<AgentTask>);
        report(batch);
      });
    }
    later(script.end, () => {
      const data: AgentData = Object.fromEntries(
        batch.columns.map((column, n) => [
          column.name,
          script.values[n] ?? null,
        ]),
      );
      Object.assign(task, {
        status: "done",
        finishedAt: Date.now(),
        result: script.result,
        data: batch.columns.length ? data : null,
      } satisfies Partial<AgentTask>);
      report(batch);
    });
  }
}

function begin(request: AgentTaskRequest, routineId: string | null = null) {
  const batch: AgentBatch = {
    id: newId(),
    routineId,
    prompt: titleOf(request.prompt),
    startUrl: request.startUrl,
    autonomy: request.autonomy,
    maxCredits: request.maxCredits,
    headless: false,
    concurrency: request.profileIds.length,
    createdAt: Date.now(),
    stopping: false,
    finished: false,
    input: null,
    columns: request.columns,
    options: { effort: request.effort, pace: request.pace, caps: request.caps },
    givenBy: null,
    budget: null,
    tasks: request.profileIds.map((profileId) => ({
      profileId,
      taskId: newId(),
      runId: null,
      status: "launching",
      lastStep: null,
      pointer: null,
      stepCount: 0,
      approval: null,
      result: null,
      error: null,
      data: null,
      creditsUsed: 0,
      startedAt: Date.now(),
      finishedAt: null,
    })),
    tally: {
      queued: 0,
      active: request.profileIds.length,
      done: 0,
      failed: 0,
      stopped: 0,
      creditsUsed: 0,
    },
  };
  batches.unshift(batch);
  if (isLed(request)) {
    leads = false;
    led = batch;
    running.set(batch.id, { startedAt: Date.now(), timers: [] });
    for (const task of batch.tasks) {
      steps.set(stepKey(batch.id, task.profileId), []);
    }
    report(batch);
  } else play(batch);
  return copy(batch);
}

function stop(batch: AgentBatch, profileId?: string): void {
  if (!profileId) {
    for (const timer of running.get(batch.id)?.timers ?? []) {
      window.clearTimeout(timer);
    }
  }
  for (const task of batch.tasks) {
    if (profileId && task.profileId !== profileId) continue;
    if (task.status === "done") continue;
    task.status = "stopped";
    task.finishedAt = Date.now();
  }
  report(batch);
}

/** A chat is one task in one profile, with the sample answer. */
function answer(chat: AgentChat, text: string): AgentChat {
  const turn: ChatTurn = {
    id: newId(),
    text,
    kind: chat.turns.length ? "follow_up" : "start",
    steers: [],
    hostCalls: [],
    profileId: chat.profileId,
    taskId: newId(),
    status: "running",
    steps: [],
    approval: null,
    result: null,
    error: null,
    creditsUsed: 0,
    creditUnit: 2,
    startedAt: Date.now(),
    finishedAt: null,
  };
  chat.turns.push(turn);
  const index = chat.turns.length - 1;
  const script = scriptOf(chat.profileId, 0, 0);
  const tell = () => {
    chat.updatedAt = Date.now();
    emit("agent-chat-turn", {
      chatId: chat.id,
      index,
      updatedAt: chat.updatedAt,
      turn: copy(turn),
    });
  };
  for (const [n, moment] of script.moments.entries()) {
    window.setTimeout(() => {
      if (turn.status !== "running") return;
      if (moment.page) {
        shown.set(chat.profileId, { image: moment.page, host: script.host });
      }
      turn.steps.push({
        index: n,
        kind: "act",
        text: moment.text,
        url: `https://${script.host}/`,
        at: Date.now(),
      });
      turn.creditsUsed = n + 1;
      tell();
    }, moment.at * 1000);
  }
  window.setTimeout(() => {
    if (turn.status !== "running") return;
    turn.status = "done";
    turn.result = script.result;
    turn.finishedAt = Date.now();
    tell();
  }, script.end * 1000);
  return copy(chat);
}

function nextMorning(): string {
  const at = new Date();
  at.setDate(at.getDate() + 1);
  at.setHours(9, 0, 0, 0);
  return at.toISOString();
}

/** Two routines that ran on the last days. Call it when the language is there. */
export function addRoutines(): void {
  const timezone = Intl.DateTimeFormat().resolvedOptions().timeZone;
  const HOUR = 3_600_000;
  for (const [id, cron, count] of [
    ["signedIn", "0 9 * * *", 4],
    ["orders", "0 8 * * 1-5", 8],
  ] as const) {
    const routine: AgentRoutine = {
      id: newId(),
      name: i18n.t(`agent.work.suggestions.${id}.title`),
      prompt: i18n.t(`agent.work.suggestions.${id}.prompt`),
      startUrl: null,
      profileIds: profiles.slice(0, count).map((profile) => profile.id),
      schedule: { cron, timezone },
      maxCreditsPerRun: null,
      concurrency: null,
      enabled: true,
      effort: null,
      pace: null,
      caps: null,
      autonomy: "ask",
      output: null,
      playbookIds: [],
      hook: null,
      nextRunAt: nextMorning(),
      createdAt: new Date(Date.now() - 240 * HOUR).toISOString(),
      updatedAt: new Date(Date.now() - 240 * HOUR).toISOString(),
    };
    routines.push(routine);
    routineRuns.set(
      routine.id,
      [0, 1, 2, 3].flatMap((day) => {
        const batchId = newId();
        const at = Date.now() - (6 + day * 24) * HOUR;
        return routine.profileIds.map((profileId, n) => {
          const shop = shopOf(profileId);
          const orders = Math.max(
            0,
            (shop?.fresh ?? 0) + ((day * 3 + n) % 3) - 1,
          );
          return {
            runId: newId(),
            batchId,
            profileId,
            status: "done",
            summary:
              id === "signedIn"
                ? shop?.warning && day === 0
                  ? `${words.signIn}. ${say.warning}.`
                  : `${words.signIn}.`
                : `${i18n.t("agent.work.columns.orders")}: ${orders}`,
            creditsUsed: 2 + ((day + n) % 2),
            error: null,
            createdAt: new Date(at).toISOString(),
            finishedAt: new Date(at + 90_000).toISOString(),
          };
        });
      }),
    );
  }
}

const batchOf = (id: unknown) => batches.find((batch) => batch.id === id);
const chatOf = (id: unknown) => chats.find((chat) => chat.id === id);

/** What the agent has open in a profile now. */
export const agentPage = (profileId: string) => shown.get(profileId) ?? null;

export const agentHandlers: Record<string, Handler> = {
  list_agent_batches: () => copy(batches),
  start_agent_batch: ({ request }) => begin(request as AgentTaskRequest),
  stop_agent_batch: ({ batchId }) => {
    const batch = batchOf(batchId);
    if (batch) stop(batch);
  },
  control_agent_task: ({ batchId, profileId, action }) => {
    const batch = batchOf(batchId);
    if (batch && action === "stop") stop(batch, String(profileId));
  },
  retry_agent_batch: () => 0,
  dismiss_agent_batch: ({ batchId }) => {
    batches.splice(
      0,
      batches.length,
      ...batches.filter((batch) => batch.id !== batchId),
    );
  },
  get_agent_task_steps: ({ batchId, profileId }) =>
    copy(steps.get(stepKey(String(batchId), String(profileId))) ?? []),
  capture_profile_preview: ({ profileId }) =>
    shown.get(String(profileId)) ?? null,
  list_agent_routines: () => copy(routines),
  create_agent_routine: ({ routine }) => {
    const draft = routine as AgentRoutineDraft;
    const made: AgentRoutine = {
      ...draft,
      id: newId(),
      hook: null,
      nextRunAt: draft.schedule ? nextMorning() : null,
      createdAt: new Date().toISOString(),
      updatedAt: new Date().toISOString(),
    };
    routines.unshift(made);
    emit("agent-routines-changed", null);
    return copy(made);
  },
  update_agent_routine: ({ id, routine }) => {
    const found = routines.find((one) => one.id === id);
    if (found) Object.assign(found, routine);
    emit("agent-routines-changed", null);
    return copy(found);
  },
  delete_agent_routine: ({ id }) => {
    routines.splice(
      0,
      routines.length,
      ...routines.filter((one) => one.id !== id),
    );
    emit("agent-routines-changed", null);
  },
  list_agent_routine_runs: ({ id }) => copy(routineRuns.get(String(id)) ?? []),
  get_agent_routine_table: ({ id }) => ({
    batchId: null,
    columns: routines.find((one) => one.id === id)?.output?.columns ?? [],
    rows: [],
  }),
  run_agent_routine: ({ id, profileIds }) => {
    const routine = routines.find((one) => one.id === id);
    if (!routine) return null;
    return begin(
      {
        profileIds: (profileIds as string[] | null) ?? routine.profileIds,
        prompt: routine.prompt,
        startUrl: routine.startUrl,
        autonomy: routine.autonomy ?? "ask",
        maxCredits: routine.maxCreditsPerRun,
        concurrency: routine.concurrency,
        effort: routine.effort ?? "fast",
        pace: routine.pace ?? "human",
        caps: routine.caps,
        columns: routine.output?.columns ?? [],
      },
      routine.id,
    );
  },
  list_agent_templates: () => ({ templates: [], canShare: false }),
  list_agent_chats: () =>
    chats.map(({ id, title, profileId, createdAt, updatedAt, turns }) => ({
      id,
      title,
      profileId,
      profileName: profiles.find((one) => one.id === profileId)?.name ?? null,
      createdAt,
      updatedAt,
      status: turns.at(-1)?.status ?? null,
      turns: turns.length,
    })),
  get_agent_chat: ({ chatId }) => copy(chatOf(chatId)),
  create_agent_chat: ({ profileId, text }) => {
    const chat: AgentChat = {
      id: newId(),
      title: String(text).slice(0, 80),
      profileId: String(profileId),
      createdAt: Date.now(),
      updatedAt: Date.now(),
      turns: [],
    };
    chats.unshift(chat);
    return answer(chat, String(text));
  },
  send_agent_chat_message: ({ chatId, text }) => {
    const chat = chatOf(chatId);
    return chat ? answer(chat, String(text)) : null;
  },
  control_agent_chat: ({ chatId, action }) => {
    const chat = chatOf(chatId);
    const turn = chat?.turns.at(-1);
    if (!chat || !turn || action !== "stop") return;
    turn.status = "stopped";
    turn.finishedAt = Date.now();
    emit("agent-chat-turn", {
      chatId: chat.id,
      index: chat.turns.length - 1,
      updatedAt: Date.now(),
      turn: copy(turn),
    });
  },
  delete_agent_chat: ({ chatId }) => {
    chats.splice(0, chats.length, ...chats.filter((one) => one.id !== chatId));
  },
};
