import type {
  AgentApproval,
  AgentBatch,
  AgentColumn,
  AgentData,
  AgentPartial,
  AgentPoint,
  AgentStep,
  AgentTaskStatus,
} from "@/lib/agent-tasks";
import {
  type AgentChat,
  type ChatTurn,
  isTurnActive,
  turnCredits,
} from "./agent-chat";
import { rowsOf } from "./agent-tasks";

/**
 * One task as the Agent page shows it, whether it runs in one profile (a
 * chat turn) or in many (a batch): who works, what happens now, what came
 * out. Pure, so the windows, the table and the sentence agree.
 */
export interface WorkRow {
  profileId: string;
  /** The engine's task; null while the profile waits for its turn. */
  taskId: string | null;
  status: AgentTaskStatus;
  step: AgentStep | null;
  /** Where the agent's pointer is on the page. */
  pointer: AgentPoint | null;
  approval: AgentApproval | null;
  result: string | null;
  /** Set when the result is not complete: a limit stopped the task. */
  partial: AgentPartial | null;
  error: string | null;
  /** The rows it found: one, or as many as its list has. Null without data. */
  data: AgentData[] | null;
  /** The list had more rows than Donut keeps. */
  more?: boolean;
  finishedAt: number | null;
}

export interface Work {
  kind: "chat" | "run";
  id: string;
  prompt: string;
  columns: AgentColumn[];
  /** An answer is a list, with a row for each thing it found. */
  list?: boolean;
  rows: WorkRow[];
  startedAt: number;
  /** Null while it works. */
  finishedAt: number | null;
  credits: number;
  /** The outside agent or program that gave it; null for the person's own. */
  givenBy: AgentBatch["givenBy"];
  fromAccount: boolean;
  /** Another computer runs it. */
  elsewhere: boolean;
}

export function workOfBatch(batch: AgentBatch): Work {
  const ends = batch.tasks.map((task) => task.finishedAt ?? 0);
  return {
    kind: "run",
    id: batch.id,
    prompt: batch.prompt,
    columns: batch.columns ?? [],
    list: batch.tasks.some((task) => Array.isArray(task.data)),
    rows: batch.tasks.map((task) => ({
      profileId: task.profileId,
      taskId: task.taskId,
      status: task.status,
      step: task.lastStep,
      pointer: task.pointer ?? null,
      approval: task.approval,
      result: task.result,
      partial: task.partial ?? null,
      error: task.error,
      data: task.data ? rowsOf(task.data) : null,
      more: task.dataMore ?? false,
      finishedAt: task.finishedAt,
    })),
    startedAt: batch.createdAt,
    finishedAt: batch.finished ? Math.max(batch.createdAt, ...ends) : null,
    credits: batch.tally.creditsUsed,
    givenBy: batch.givenBy ?? null,
    fromAccount: batch.fromAccount ?? false,
    elsewhere: batch.elsewhere ?? false,
  };
}

export function workOfTurn(chat: AgentChat, turn: ChatTurn): Work {
  return {
    kind: "chat",
    id: chat.id,
    prompt: turn.text,
    columns: [],
    rows: [
      {
        profileId: chat.profileId,
        taskId: turn.taskId,
        status: turn.status,
        step: turn.steps.at(-1) ?? null,
        pointer: turn.steps.findLast((step) => step.point)?.point ?? null,
        approval: turn.approval,
        result: turn.result,
        partial: turn.partial ?? null,
        error: turn.error,
        data: null,
        finishedAt: turn.finishedAt,
      },
    ],
    startedAt: turn.startedAt ?? chat.createdAt,
    finishedAt: isTurnActive(turn) ? null : (turn.finishedAt ?? chat.updatedAt),
    credits: turnCredits(turn),
    givenBy: null,
    fromAccount: chat.fromAccount ?? false,
    elsewhere: false,
  };
}

const WINDOW: ReadonlySet<AgentTaskStatus> = new Set([
  "launching",
  "running",
  "paused",
  "needs_approval",
]);

/**
 * The profiles with a window: who needs the person first, then who works, in
 * the task's own order. The finished ones live in the table only.
 */
export function windowRows(rows: readonly WorkRow[]): WorkRow[] {
  const open = rows.filter((row) => WINDOW.has(row.status));
  return [
    ...open.filter((row) => row.status === "needs_approval"),
    ...open.filter((row) => row.status !== "needs_approval"),
  ];
}

/**
 * Windows side by side. Few profiles go two by two, more go three by three;
 * when only some windows are left, they share the width and grow.
 */
export function windowColumns(profiles: number, windows: number): 1 | 2 | 3 {
  if (windows <= 1) return 1;
  return profiles <= 4 || windows === 2 ? 2 : 3;
}

/** Profiles that wait for their turn, for the places the windows leave free. */
export function waitingRows(
  rows: readonly WorkRow[],
  windows: number,
  columns: number,
): WorkRow[] {
  const free = (columns - (windows % columns)) % columns;
  return rows.filter((row) => row.status === "queued").slice(0, free);
}

/** "2:07", or "1:02:07" after an hour. */
export function clock(ms: number): string {
  const total = Math.max(0, Math.floor(ms / 1000));
  const pad = (value: number) => String(value).padStart(2, "0");
  const hours = Math.floor(total / 3600);
  const minutes = Math.floor(total / 60) % 60;
  return hours > 0
    ? `${hours}:${pad(minutes)}:${pad(total % 60)}`
    : `${minutes}:${pad(total % 60)}`;
}

const EFFECTS = ["post", "message", "payment", "delete", "account"] as const;
export type ApprovalEffect = (typeof EFFECTS)[number] | "other";

/** What an action does; null from an engine that does not say. */
export function approvalEffect(
  approval: Pick<AgentApproval, "effect" | "content">,
): ApprovalEffect | null {
  const { effect, content } = approval;
  if (!effect && !content) return null;
  return EFFECTS.find((known) => known === effect) ?? "other";
}

type PartialReason = "steps" | "budget" | "credits" | "actions" | "early";

/** The engine's reasons, as the keys of their sentences. */
const REASONS: Record<string, PartialReason> = {
  steps: "steps",
  credits_set: "budget",
  no_credits: "credits",
  actions: "actions",
};

/** Why an answer is not complete, and after how many steps. */
export function partialReason(ended: {
  status: string;
  error: string | null;
  partial?: AgentPartial | null;
}): { reason: PartialReason; steps: number } {
  const { status, error, partial } = ended;
  // An older engine says the number in its own words only.
  const steps =
    partial?.steps ?? Number(/\b(\d+) steps\b/.exec(error ?? "")?.[1] ?? 0);
  const reason =
    REASONS[partial?.reason ?? ""] ??
    (status === "budget"
      ? "budget"
      : status === "no_credits"
        ? "credits"
        : error?.includes("AGENT_ACTION_CAP")
          ? "actions"
          : "steps");
  if (reason === "steps") {
    return { reason: steps > 0 ? "steps" : "early", steps };
  }
  return { reason, steps: 0 };
}

/** Column names about what is wrong, in the languages of the app. */
const PROBLEM_COLUMN =
  /probl|issue|\berr[oe]|fehler|hata|sorun|ошибк|проблем|vấn đề|lỗi|問題|エラー|문제|오류|问题|错误/iu;

/** Words an answer uses for "nothing wrong". */
const NOTHING =
  /^(?:|0|-+|–|—|n\/a|ok|no|none|nothing|no (?:problems?|issues?|errors?)|keine?[rs]?|nichts|aucune?|ninguno?|ninguna|nada|nenhuma?|нет|hayır|yok|không(?: có)?|なし|無し|ない|없음|无|無|没有)[.!]?$/iu;

/** The column that says what is wrong with a profile, when the task has one. */
export function problemColumn(
  columns: readonly AgentColumn[],
): AgentColumn | null {
  return columns.find((column) => PROBLEM_COLUMN.test(column.name)) ?? null;
}

/** Whether one row of an answer names a problem. */
export function isProblem(
  data: AgentData | null | undefined,
  column: AgentColumn | null,
): boolean {
  const value = column && data?.[column.name];
  switch (typeof value) {
    case "string":
      return !NOTHING.test(value.trim());
    case "number":
      return value > 0;
    case "boolean":
      return value;
    default:
      return false;
  }
}

/** Whether the profile's answer names a problem. */
export function hasProblem(row: WorkRow, column: AgentColumn | null): boolean {
  return row.data?.some((data) => isProblem(data, column)) ?? false;
}

/** The rows as the result shows them: what needs a look comes first. */
export function resultRows(work: Work): WorkRow[] {
  const column = problemColumn(work.columns);
  const rank = (row: WorkRow) =>
    hasProblem(row, column) ? 0 : row.status === "done" ? 2 : 1;
  return work.rows.toSorted((a, b) => rank(a) - rank(b));
}

/** One line of the result table: a profile, or one row of its list. */
export interface ResultLine {
  key: string;
  row: WorkRow;
  /** Null while the profile has no data. */
  data: AgentData | null;
  /** The first line of its profile here: the only one with the name. */
  first: boolean;
}

export interface LineOrder {
  /** A column's name; null for the profile. */
  column: string | null;
  descending: boolean;
}

const VALUES = new Intl.Collator(undefined, {
  numeric: true,
  sensitivity: "base",
});

/** Numbers by size, the rest as words. */
function compareValues(
  a: AgentData[string] | undefined,
  b: AgentData[string] | undefined,
): number {
  if (typeof a === "number" && typeof b === "number") return a - b;
  return VALUES.compare(String(a), String(b));
}

/**
 * The table line by line. A sort by a column goes over all rows, so the rows
 * of a profile part; a sort by the profile keeps them together, as does the
 * order they come in. Cells without a value go last both ways.
 */
export function resultLines(
  rows: readonly WorkRow[],
  nameOf: (profileId: string) => string,
  order: LineOrder | null = null,
  query = "",
): ResultLine[] {
  const lines = rows.flatMap((row) => {
    const found: (AgentData | null)[] = row.data?.length ? row.data : [null];
    return found.map((data, index) => ({
      key: index === 0 ? row.profileId : `${row.profileId}:${index}`,
      row,
      data,
    }));
  });
  const wanted = query.trim().toLocaleLowerCase();
  const matching = !wanted
    ? lines
    : lines.filter(
        ({ row, data }) =>
          nameOf(row.profileId).toLocaleLowerCase().includes(wanted) ||
          Object.values(data ?? {}).some((value) =>
            String(value ?? "")
              .toLocaleLowerCase()
              .includes(wanted),
          ),
      );
  const sorted = !order
    ? matching
    : matching.toSorted((a, b) => {
        const turn = order.descending ? -1 : 1;
        const { column } = order;
        if (column === null)
          return (
            turn *
            VALUES.compare(nameOf(a.row.profileId), nameOf(b.row.profileId))
          );
        const [left, right] = [a.data?.[column], b.data?.[column]];
        const missing = Number(left == null) - Number(right == null);
        return (
          missing || (left == null ? 0 : turn * compareValues(left, right))
        );
      });
  return sorted.map((line, index) => ({
    ...line,
    first: sorted[index - 1]?.row !== line.row,
  }));
}

/** How many rows the lists have, over the profiles. */
export function rowCount(work: Work): number {
  return work.rows.reduce((sum, row) => sum + (row.data?.length ?? 0), 0);
}

/** How many profiles are over, whatever came out. */
export function endedCount(work: Work): number {
  return work.rows.filter((row) => row.finishedAt !== null).length;
}

export interface WorkSummary {
  done: number;
  failed: number;
  total: number;
  /** The rows of the lists; null when the answers are no lists. */
  rows: number | null;
  /** The first column that counts things, added up over all rows. */
  sum: { column: string; value: number } | null;
  /** Problems over the profiles; null when no column asks for them. */
  problems: number | null;
}

/**
 * How it went. `counts` are the names of the app's own columns that count
 * things: a rating or a price in another column has no sum.
 */
export function summaryOf(
  work: Work,
  counts: readonly string[] = [],
): WorkSummary {
  const done = work.rows.filter((row) => row.status === "done");
  const failed = work.rows.filter((row) =>
    ["failed", "no_credits", "budget"].includes(row.status),
  );
  const problem = problemColumn(work.columns);
  const column = work.columns.find(
    (item) =>
      item.type === "number" &&
      item !== problem &&
      (item.count || counts.includes(item.name.trim())),
  );
  const answers = done.flatMap((row) => row.data ?? []);
  const numbers = (of: AgentColumn) =>
    answers
      .map((data) => data[of.name])
      .filter((value): value is number => typeof value === "number");
  const add = (values: number[]) =>
    values.reduce((total, value) => total + value, 0);
  const values = column ? numbers(column) : [];
  return {
    done: done.length,
    failed: failed.length,
    total: work.rows.length,
    rows: work.list ? answers.length : null,
    sum:
      column && values.length > 0
        ? { column: column.name, value: add(values) }
        : null,
    problems: !problem
      ? null
      : problem.type === "number"
        ? add(numbers(problem))
        : answers.filter((data) => isProblem(data, problem)).length,
  };
}

/** A column's name inside a sentence: "New orders" reads "new orders". */
export function columnInSentence(name: string, language: string): string {
  // German nouns and names in capitals stay as they are.
  if (language.startsWith("de") || /^\p{Lu}(?:\p{Lu}|$)/u.test(name))
    return name;
  return name.charAt(0).toLocaleLowerCase(language) + name.slice(1);
}
