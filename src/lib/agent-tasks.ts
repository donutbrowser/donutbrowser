import { invoke } from "@tauri-apps/api/core";
import type { AgentChat } from "@/lib/agent-chat";
import type { CreditBalance } from "@/lib/credits";

/**
 * Agent tasks and routines that the agent runs. Donut is the interface: this
 * is the thin client over `src-tauri/src/agent_tasks/`.
 */

/** Mirrors `TaskStatus` in `src-tauri/src/agent_tasks/model.rs`. */
export const TASK_STATUSES = [
  "queued",
  "launching",
  "running",
  "paused",
  "needs_approval",
  "done",
  "failed",
  "stopped",
  "no_credits",
  "budget",
] as const;

export type AgentTaskStatus = (typeof TASK_STATUSES)[number];

export type AgentAutonomy = "ask" | "auto";
/** Which model the gateway picks: cheaper and quicker, or stronger. */
export type AgentEffort = "fast" | "standard" | "thorough";
/** "human" pauses between steps as a person would. */
export type AgentPace = "human" | "fast";
export const AGENT_EFFORTS: readonly AgentEffort[] = [
  "fast",
  "standard",
  "thorough",
];

/** The most actions a day: in a profile, and in a profile on one site. */
export interface AgentCaps {
  actionsPerDay?: number | null;
  actionsPerSitePerDay?: number | null;
}

/** Mirrors `RunOptions` in `src-tauri/src/agent_tasks/options.rs`. */
export interface AgentRunOptions {
  effort: AgentEffort;
  pace: AgentPace;
  caps: AgentCaps | null;
}

/** The effort when nobody chose one, the same as in `options.rs`. */
export const DEFAULT_EFFORT: AgentEffort = "fast";

export const DEFAULT_RUN_OPTIONS: AgentRunOptions = {
  effort: DEFAULT_EFFORT,
  pace: "human",
  caps: null,
};

export type AgentColumnType = "text" | "number" | "bool" | "url";
export const AGENT_COLUMN_TYPES: readonly AgentColumnType[] = [
  "text",
  "number",
  "bool",
  "url",
];
export const MAX_COLUMNS = 20;

export interface AgentColumn {
  name: string;
  type: AgentColumnType;
  /** The sum over all rows means something. The sentence adds it up. */
  count?: boolean;
}

export interface AgentOutput {
  columns: AgentColumn[];
}

export type AgentData = Record<string, string | number | boolean | null>;
export type AgentStepKind = "think" | "act" | "observe";
export type AgentControl = "pause" | "resume" | "stop" | "steer";

export interface AgentStep {
  index: number;
  kind: AgentStepKind;
  text: string;
  url?: string;
  tool?: string;
  /** Where the pointer ended, from an engine that says so. */
  point?: AgentPoint;
  at: number;
}

/** A point of the page and the size of the view it is in, in CSS pixels. */
export interface AgentPoint {
  x: number;
  y: number;
  width: number;
  height: number;
}

/** Why an answer is not complete; an older engine names no reason. */
export interface AgentPartial {
  /** `steps`, `credits_set`, `no_credits` or `actions`. */
  reason?: string;
  steps?: number;
}

export interface AgentApproval {
  approvalId: string;
  question: string;
  /** Leave to act, or an answer in words; absent from an older engine. */
  kind?: "approval" | "question";
  /** What the action does outside the browser; this and the rest may be absent. */
  effect?: string;
  /** The whole text that goes out. */
  content?: string;
  /** The name of the button, and the site. */
  control?: string;
  host?: string;
}

export interface AgentTask {
  profileId: string;
  taskId: string | null;
  runId: string | null;
  status: AgentTaskStatus;
  lastStep: AgentStep | null;
  /** The last point a step named. */
  pointer?: AgentPoint | null;
  stepCount: number;
  approval: AgentApproval | null;
  result: string | null;
  /** Set when the result is what the agent had as a limit stopped it. */
  partial?: AgentPartial;
  error: string | null;
  /** What the answer found, by the routine's columns. */
  data: AgentFound | null;
  /** The list had more rows than Donut keeps. */
  dataMore?: boolean;
  creditsUsed: number;
  startedAt: number | null;
  finishedAt: number | null;
}

export interface AgentTally {
  queued: number;
  active: number;
  done: number;
  failed: number;
  stopped: number;
  creditsUsed: number;
}

export interface AgentBatch {
  id: string;
  routineId: string | null;
  prompt: string;
  startUrl: string | null;
  autonomy: AgentAutonomy;
  maxCredits: number | null;
  headless: boolean;
  concurrency: number;
  createdAt: number;
  stopping: boolean;
  finished: boolean;
  tasks: AgentTask[];
  tally: AgentTally;
  options: AgentRunOptions;
  /** What a webhook or an event sent with the routine's fire. */
  input: string | null;
  columns: AgentColumn[];
  /** The agent outside the app that gave the run. */
  givenBy: { name: string | null; via: "mcp" | "api" } | null;
  /** The most credits for all profiles together. */
  budget: number | null;
  /** Written on the account page, not at this window. */
  fromAccount?: boolean;
  /** Another computer of the person runs it, so nothing can be done here. */
  elsewhere?: boolean;
  /** The names of profiles that this computer may not have. */
  names?: Record<string, string>;
}

export interface AgentCredits {
  allowance: number;
  used: number;
  extra: number;
  balance: number;
  periodEnd: string | null;
  plan: string | null;
  unlimited: boolean;
}

export interface AgentRoutineSchedule {
  cron: string;
  timezone: string;
}

export interface AgentRoutineDraft {
  name: string;
  prompt: string;
  startUrl: string | null;
  profileIds: string[];
  schedule: AgentRoutineSchedule | null;
  maxCreditsPerRun: number | null;
  concurrency: number | null;
  enabled: boolean;
  /** Null is the default: `DEFAULT_EFFORT`, a human's pace, no caps. */
  effort: AgentEffort | null;
  pace: AgentPace | null;
  caps: AgentCaps | null;
  /** Null when nobody chose yet: the routine is older than the choice. */
  autonomy: AgentAutonomy | null;
  output: AgentOutput | null;
  playbookIds: string[];
}

export interface AgentRoutineHook {
  url: string;
}

export interface AgentRoutine extends AgentRoutineDraft {
  id: string;
  /** The webhook that fires it, with the integrations flag. */
  hook: AgentRoutineHook | null;
  /** The next fire, as the cloud keeps it; null when none is planned. */
  nextRunAt: string | null;
  createdAt: string | null;
  updatedAt: string | null;
}

export interface AgentRoutineRun {
  runId: string;
  batchId: string | null;
  profileId: string | null;
  status: string;
  summary: string | null;
  creditsUsed: number | null;
  error: string | null;
  createdAt: string | null;
  finishedAt: string | null;
  data?: AgentFound | null;
}

export interface AgentTaskRequest {
  profileIds: string[];
  prompt: string;
  startUrl: string | null;
  autonomy: AgentAutonomy;
  maxCredits: number | null;
  concurrency: number | null;
  effort: AgentEffort;
  pace: AgentPace;
  caps: AgentCaps | null;
  /** The columns each profile's answer ends with. */
  columns: AgentColumn[];
}

/** A batch's rows, by the routine's columns. */
export interface AgentTableRow {
  runId: string;
  profileId: string | null;
  status: string;
  finishedAt: string | null;
  data: AgentFound;
  dataMore?: boolean;
}

export interface AgentTable {
  /** The batch the rows are of; null when the routine has not run. */
  batchId: string | null;
  columns: AgentColumn[];
  rows: AgentTableRow[];
}

export const MAX_PROMPT_CHARS = 8000;
export const MAX_CONCURRENCY = 20;

export const getAgentCredits = () => invoke<AgentCredits>("get_agent_credits");
export const startAgentBatch = (request: AgentTaskRequest) =>
  invoke<AgentBatch>("start_agent_batch", { request });
export const listAgentBatches = () =>
  invoke<AgentBatch[]>("list_agent_batches");
export const getAgentTaskSteps = (batchId: string, profileId: string) =>
  invoke<AgentStep[]>("get_agent_task_steps", { batchId, profileId });
export const controlAgentTask = (
  batchId: string,
  profileId: string,
  action: AgentControl,
  message?: string,
) =>
  invoke<void>("control_agent_task", {
    batchId,
    profileId,
    action,
    message: message ?? null,
  });
export const answerAgentApproval = (
  batchId: string,
  profileId: string,
  approvalId: string,
  approve: boolean,
  text?: string,
) =>
  invoke<void>("answer_agent_approval", {
    batchId,
    profileId,
    approvalId,
    approve,
    text: text ?? null,
  });
export const stopAgentBatch = (batchId: string) =>
  invoke<void>("stop_agent_batch", { batchId });
export const exportAgentBatch = (batchId: string, path: string) =>
  invoke<number>("export_agent_batch", { batchId, path });
export const retryAgentBatch = (batchId: string) =>
  invoke<number>("retry_agent_batch", { batchId });
export const dismissAgentBatch = (batchId: string) =>
  invoke<void>("dismiss_agent_batch", { batchId });
export const listAgentRoutines = () =>
  invoke<AgentRoutine[]>("list_agent_routines");
export const createAgentRoutine = (routine: AgentRoutineDraft) =>
  invoke<AgentRoutine>("create_agent_routine", { routine });
export const updateAgentRoutine = (id: string, routine: AgentRoutineDraft) =>
  invoke<AgentRoutine>("update_agent_routine", { id, routine });
export const deleteAgentRoutine = (id: string) =>
  invoke<void>("delete_agent_routine", { id });
export const listAgentRoutineRuns = (id: string) =>
  invoke<AgentRoutineRun[]>("list_agent_routine_runs", { id });
export const runAgentRoutine = (id: string, profileIds?: string[]) =>
  invoke<AgentBatch>("run_agent_routine", {
    id,
    profileIds: profileIds ?? null,
  });
export const getAgentRoutineTable = (id: string, batchId: string | null) =>
  invoke<AgentTable>("get_agent_routine_table", { id, batchId });
export const exportAgentRoutineTable = (
  id: string,
  batchId: string | null,
  path: string,
) => invoke<number>("export_agent_routine_table", { id, batchId, path });

/** What an answer found: one object, or the rows of a list. */
export type AgentFound = AgentData | AgentData[];

/** Rows of a list that Donut keeps for each profile. */
export const MAX_LIST_ROWS = 500;

/** The rows, whether the answer was one object or a list. */
export function rowsOf(found: AgentFound | null | undefined): AgentData[] {
  if (!found) return [];
  return Array.isArray(found) ? found : [found];
}

/** The lines of a run: one for each row, and one for a run that found none. */
export function linesOf(found: AgentFound | null | undefined): AgentData[] {
  const rows = rowsOf(found);
  return rows.length > 0 ? rows : [{}];
}

/** One cell as text, for the table and a copy. */
export function cellText(value: AgentData[string] | undefined): string {
  if (value === null || value === undefined) return "";
  return String(value);
}

/** A table as tab-separated lines, as a spreadsheet takes a paste. */
export function tableTsv(
  table: AgentTable,
  profileName: (profileId: string | null) => string,
): string {
  const clean = (text: string) => text.replace(/[\t\r\n]+/g, " ");
  const head = ["", ...table.columns.map((column) => clean(column.name))];
  const rows = table.rows.flatMap((row) =>
    linesOf(row.data).map((data) => [
      clean(profileName(row.profileId)),
      ...table.columns.map((column) => clean(cellText(data[column.name]))),
    ]),
  );
  return [head, ...rows].map((cells) => cells.join("\t")).join("\n");
}

/** Whether the options differ from the defaults, for a quiet hint. */
export function optionsTuned(options: AgentRunOptions): boolean {
  return (
    options.effort !== DEFAULT_EFFORT ||
    options.pace !== "human" ||
    Boolean(options.caps?.actionsPerDay) ||
    Boolean(options.caps?.actionsPerSitePerDay)
  );
}

const ACTIVE: ReadonlySet<AgentTaskStatus> = new Set([
  "launching",
  "running",
  "paused",
  "needs_approval",
]);

export function isTaskActive(status: AgentTaskStatus): boolean {
  return ACTIVE.has(status);
}

export function isTaskFinal(status: AgentTaskStatus): boolean {
  return !ACTIVE.has(status) && status !== "queued";
}

/**
 * What a status means to the person. The accent is for what moves or needs
 * them, done and waiting are quiet tints, and only a failure has its own hue.
 */
export const TASK_STATES = ["working", "needs_you", "done", "failed"] as const;
export type TaskState = (typeof TASK_STATES)[number] | "idle";

export function taskState(status: AgentTaskStatus | string): TaskState {
  switch (status) {
    case "launching":
    case "running":
    case "paused":
      return "working";
    case "needs_approval":
      return "needs_you";
    case "done":
      return "done";
    case "failed":
    case "no_credits":
    case "budget":
      return "failed";
    default:
      return "idle";
  }
}

/** The fill of a state's dot or segment. */
export const STATE_FILL: Record<TaskState, string> = {
  working: "bg-primary",
  needs_you: "bg-primary",
  done: "bg-foreground/45",
  failed: "bg-destructive",
  idle: "bg-foreground/12",
};

/** The text color of a line that reports a state. */
export const STATE_TEXT: Record<TaskState, string> = {
  working: "text-muted-foreground",
  needs_you: "font-medium text-foreground",
  done: "text-muted-foreground",
  failed: "text-destructive-text",
  idle: "text-muted-foreground",
};

/** A task the engine is moving right now; only these animate. */
export function isTaskMoving(status: AgentTaskStatus | string): boolean {
  return status === "running" || status === "launching";
}

export function stateCounts(
  tasks: readonly { status: AgentTaskStatus | string }[],
): Record<TaskState, number> {
  const counts: Record<TaskState, number> = {
    working: 0,
    needs_you: 0,
    done: 0,
    failed: 0,
    idle: 0,
  };
  for (const task of tasks) counts[taskState(task.status)] += 1;
  return counts;
}

/**
 * The rows of a run: a task that needs the person comes first, everything
 * else keeps its place, so the list never shuffles while it works.
 */
export function rowsForAttention<T extends { status: AgentTaskStatus }>(
  tasks: readonly T[],
  filter: TaskState | null = null,
): T[] {
  const shown = filter
    ? tasks.filter((task) => taskState(task.status) === filter)
    : tasks.slice();
  const waiting = shown.filter((task) => task.status === "needs_approval");
  if (waiting.length === 0) return shown;
  return [
    ...waiting,
    ...shown.filter((task) => task.status !== "needs_approval"),
  ];
}

/** Finished share of a batch, 0 to 100. */
export function batchProgress(tally: AgentTally, total: number): number {
  if (total === 0) return 0;
  const ended = tally.done + tally.failed + tally.stopped;
  return Math.round((ended / total) * 100);
}

/** The first line of a prompt, for a title. */
export function promptTitle(prompt: string, max = 90): string {
  const line = prompt.trim().split("\n")[0] ?? "";
  return line.length > max ? `${line.slice(0, max - 1).trimEnd()}…` : line;
}

/** Newest first; a batch updated in place keeps its position. */
export function upsertBatch(
  batches: readonly AgentBatch[],
  next: AgentBatch,
): AgentBatch[] {
  const index = batches.findIndex((batch) => batch.id === next.id);
  if (index === -1) return [next, ...batches];
  const copy = batches.slice();
  copy[index] = next;
  return copy;
}

/**
 * A list of runs that was read while runs changed. `heard` holds what the
 * events brought since the read began: that is as new as the list, or newer.
 */
export function withHeard(
  list: readonly AgentBatch[],
  heard: ReadonlyMap<string, AgentBatch>,
): AgentBatch[] {
  const known = new Set(list.map((batch) => batch.id));
  return [
    ...[...heard.values()].filter((batch) => !known.has(batch.id)).reverse(),
    ...list.map((batch) => heard.get(batch.id) ?? batch),
  ];
}

/** Add a streamed step to a list, once, in order. */
export function appendStep(
  steps: readonly AgentStep[],
  step: AgentStep,
): AgentStep[] {
  if (steps.some((known) => known.index === step.index)) {
    return steps as AgentStep[];
  }
  const next = [...steps, step];
  next.sort((a, b) => a.index - b.index);
  return next;
}

export function hostOf(url: string | undefined | null): string | null {
  if (!url) return null;
  try {
    return new URL(url).host || null;
  } catch {
    return null;
  }
}

export function isWebUrl(url: string): boolean {
  try {
    const parsed = new URL(url);
    return (
      (parsed.protocol === "http:" || parsed.protocol === "https:") &&
      parsed.host.length > 0
    );
  } catch {
    return false;
  }
}

/**
 * The balance as the agent's own route tells it, for a cloud without the
 * credit routes.
 */
export function agentBalance(credits: AgentCredits): CreditBalance {
  const extra = Math.max(0, credits.extra);
  return {
    plan: credits.plan ?? "",
    unlimited: credits.unlimited,
    monthly: {
      granted: credits.allowance,
      used: credits.used,
      left: Math.max(0, credits.balance - extra),
      resetsAt: credits.periodEnd,
    },
    extra,
    left: Math.max(0, credits.balance),
    rates: null,
    canBuy: true,
  };
}

/** Five fields: minute, hour, day, month, weekday. The cloud takes no other. */
export function isCron(value: string): boolean {
  return value.trim().split(/\s+/).length === 5;
}

/** One routine batch, from the runs the cloud lists per profile. */
export interface AgentRoutineBatch {
  batchId: string;
  at: number | null;
  runs: AgentRoutineRun[];
  creditsUsed: number;
}

/** Runs grouped by the batch that started them, newest first. */
export function groupRoutineRuns(
  runs: readonly AgentRoutineRun[],
): AgentRoutineBatch[] {
  const groups = new Map<string, AgentRoutineBatch>();
  for (const run of runs) {
    const batchId = run.batchId ?? run.runId;
    const at = Date.parse(run.createdAt ?? run.finishedAt ?? "");
    let group = groups.get(batchId);
    if (!group) {
      group = { batchId, at: null, runs: [], creditsUsed: 0 };
      groups.set(batchId, group);
    }
    group.runs.push(run);
    group.creditsUsed += run.creditsUsed ?? 0;
    if (Number.isFinite(at) && (group.at === null || at < group.at)) {
      group.at = at;
    }
  }
  return [...groups.values()].sort((a, b) => (b.at ?? 0) - (a.at ?? 0));
}

export type CronWords =
  | { kind: "daily" | "weekdays" | "weekends"; minute: number; hour: number }
  | { kind: "weekly"; minute: number; hour: number; weekday: number }
  | { kind: "hourly"; minute: number }
  | { kind: "minutes"; every: number }
  | { kind: "custom" };

function cronNumber(field: string, max: number): number | null {
  if (!/^\d+$/.test(field)) return null;
  const value = Number(field);
  return value <= max ? value : null;
}

/** The common cron shapes, so a schedule reads as words. */
export function cronWords(cron: string): CronWords {
  const fields = cron.trim().split(/\s+/);
  if (fields.length !== 5) return { kind: "custom" };
  const [minuteField, hourField, day, month, weekdayField] = fields;
  if (day !== "*" || month !== "*") return { kind: "custom" };
  const every = /^\*\/(\d+)$/.exec(minuteField);
  if (every && hourField === "*" && weekdayField === "*") {
    const n = Number(every[1]);
    return n > 0 && n < 60 ? { kind: "minutes", every: n } : { kind: "custom" };
  }
  const minute = cronNumber(minuteField, 59);
  if (minute === null) return { kind: "custom" };
  if (hourField === "*") {
    return weekdayField === "*"
      ? { kind: "hourly", minute }
      : { kind: "custom" };
  }
  const hour = cronNumber(hourField, 23);
  if (hour === null) return { kind: "custom" };
  switch (weekdayField) {
    case "*":
      return { kind: "daily", minute, hour };
    case "1-5":
      return { kind: "weekdays", minute, hour };
    case "0,6":
    case "6,0":
      return { kind: "weekends", minute, hour };
  }
  const weekday = cronNumber(weekdayField, 7);
  if (weekday === null) return { kind: "custom" };
  return { kind: "weekly", minute, hour, weekday: weekday % 7 };
}

/**
 * When a schedule fires next after `now`, in this device's time zone; null
 * for a cron the words do not cover or a schedule kept in another zone.
 */
export function nextRunAt(
  schedule: AgentRoutineSchedule | null,
  now: Date,
  localZone = localTimezone(),
): Date | null {
  if (!schedule || (schedule.timezone && schedule.timezone !== localZone)) {
    return null;
  }
  const words = cronWords(schedule.cron);
  const next = new Date(now);
  next.setSeconds(0, 0);
  switch (words.kind) {
    case "minutes": {
      const minute = next.getMinutes();
      next.setMinutes(minute - (minute % words.every) + words.every);
      return next;
    }
    case "hourly":
      next.setMinutes(words.minute);
      if (next <= now) next.setHours(next.getHours() + 1);
      return next;
    case "custom":
      return null;
  }
  const fires = (day: number) => {
    switch (words.kind) {
      case "weekdays":
        return day >= 1 && day <= 5;
      case "weekends":
        return day === 0 || day === 6;
      case "weekly":
        return day === words.weekday;
      default:
        return true;
    }
  };
  next.setHours(words.hour, words.minute);
  for (let days = 0; days < 8; days += 1) {
    if (next > now && fires(next.getDay())) return next;
    next.setDate(next.getDate() + 1);
  }
  return null;
}

/** How a schedule is chosen: a few common shapes, or any cron. */
export type RepeatPreset =
  "hourly" | "daily" | "weekdays" | "weekly" | "custom";

export interface RepeatParts {
  preset: RepeatPreset;
  hour: number;
  minute: number;
  /** 0 is Sunday. */
  weekday: number;
  cron: string;
}

export const REPEAT_PRESETS: readonly RepeatPreset[] = [
  "hourly",
  "daily",
  "weekdays",
  "weekly",
  "custom",
];

/** A cron read back into the shape it was chosen with. */
export function repeatParts(cron: string): RepeatParts {
  const words = cronWords(cron);
  const base = { hour: 9, minute: 0, weekday: 1, cron: cron.trim() };
  switch (words.kind) {
    case "hourly":
      return { ...base, preset: "hourly", minute: words.minute };
    case "daily":
    case "weekdays":
      return {
        ...base,
        preset: words.kind,
        hour: words.hour,
        minute: words.minute,
      };
    case "weekly":
      return {
        ...base,
        preset: "weekly",
        hour: words.hour,
        minute: words.minute,
        weekday: words.weekday,
      };
    default:
      return { ...base, preset: "custom" };
  }
}

/** The cron for a chosen shape. */
export function repeatCron(parts: RepeatParts): string {
  const { minute, hour, weekday } = parts;
  switch (parts.preset) {
    case "hourly":
      return `${minute} * * * *`;
    case "daily":
      return `${minute} ${hour} * * *`;
    case "weekdays":
      return `${minute} ${hour} * * 1-5`;
    case "weekly":
      return `${minute} ${hour} * * ${weekday}`;
    default:
      return parts.cron.trim();
  }
}

const ROUTINE_NAME_CHARS = 60;

/** A new routine's options, output and playbooks before any are chosen. */
const DEFAULT_ROUTINE_EXTRAS = {
  effort: null,
  pace: null,
  caps: null,
  autonomy: "ask",
  output: null,
  playbookIds: [],
} satisfies Partial<AgentRoutineDraft>;

/** The draft of a saved routine, without what only the cloud sets. */
export function routineDraft(routine: AgentRoutine): AgentRoutineDraft {
  const {
    id: _id,
    createdAt: _created,
    updatedAt: _updated,
    nextRunAt: _next,
    hook: _hook,
    ...draft
  } = routine;
  return draft;
}

/** Whether a routine asks first. One without a choice does. */
export function routineAutonomy(
  routine: Pick<AgentRoutineDraft, "autonomy">,
): AgentAutonomy {
  return routine.autonomy ?? "ask";
}

/** A routine's options, its nulls read as the defaults. */
export function routineOptions(routine: AgentRoutineDraft): AgentRunOptions {
  return {
    effort: routine.effort ?? DEFAULT_EFFORT,
    pace: routine.pace ?? "human",
    caps: routine.caps ?? null,
  };
}

/**
 * A routine that repeats a chat turn: its words since the task began, its
 * profile, and the first page it opened.
 */
export function routineFromTurn(
  chat: AgentChat,
  turnIndex: number,
): AgentRoutineDraft {
  let first = turnIndex;
  while (first > 0 && chat.turns[first].kind === "follow_up") first -= 1;
  const turns = chat.turns.slice(first, turnIndex + 1);
  const startUrl =
    turns
      .flatMap((turn) => turn.steps)
      .map((step) => step.url ?? "")
      .find(isWebUrl) ?? null;
  return {
    name: promptTitle(chat.title, ROUTINE_NAME_CHARS),
    prompt: turns.map((turn) => turn.text.trim()).join("\n\n"),
    startUrl,
    profileIds: [chat.profileId],
    schedule: null,
    maxCreditsPerRun: null,
    concurrency: null,
    enabled: true,
    ...DEFAULT_ROUTINE_EXTRAS,
    ...chat.options,
  };
}

/** A routine that repeats a run on the same profiles. */
export function routineFromBatch(batch: AgentBatch): AgentRoutineDraft {
  return {
    name: promptTitle(batch.prompt, ROUTINE_NAME_CHARS),
    prompt: batch.prompt,
    startUrl: batch.startUrl,
    profileIds: batch.tasks.map((task) => task.profileId),
    schedule: null,
    maxCreditsPerRun: batch.maxCredits,
    concurrency: null,
    enabled: true,
    ...DEFAULT_ROUTINE_EXTRAS,
    ...batch.options,
    // Another agent's task never makes a routine that acts on its own.
    autonomy: batch.givenBy ? "ask" : batch.autonomy,
  };
}

/** A routine named after its template, else its first line. */
export function routineFromPrompt(
  prompt: string,
  profileIds: string[],
  name: string | null = null,
): AgentRoutineDraft {
  return {
    name: name?.trim() || promptTitle(prompt, ROUTINE_NAME_CHARS),
    prompt: prompt.trim(),
    startUrl: null,
    profileIds,
    schedule: null,
    maxCreditsPerRun: null,
    concurrency: null,
    enabled: true,
    ...DEFAULT_ROUTINE_EXTRAS,
  };
}

/**
 * A scheduled routine the cloud stopped firing: its plan lost schedules. It
 * stays on and keeps its schedule, with no next fire.
 */
export function routinePaused(routine: AgentRoutine): boolean {
  return routine.enabled && routine.schedule !== null && !routine.nextRunAt;
}

/** The one state a run shows as a dot: the most urgent of its tasks. */
export function batchStatus(batch: AgentBatch): AgentTaskStatus {
  if (batch.tasks.some((task) => task.status === "needs_approval")) {
    return "needs_approval";
  }
  if (!batch.finished) return "running";
  if (batch.tally.failed > 0) return "failed";
  return batch.tally.done > 0 ? "done" : "stopped";
}

export function localTimezone(): string {
  return Intl.DateTimeFormat().resolvedOptions().timeZone || "UTC";
}

/** Read again when a routine is saved or deleted anywhere. */
export const ROUTINES_CHANGED = "agent-routines-changed";
