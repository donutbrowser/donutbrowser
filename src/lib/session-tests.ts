/**
 * Cookie Bot: functional tests of browser sessions (src-tauri/src/session_tests).
 * Types mirror the Rust serde shapes; cookie values never reach the frontend.
 */
import { invoke } from "@tauri-apps/api/core";
import type { TFunction } from "i18next";

export type SameSite = "strict" | "lax" | "none" | "unspecified";
export type RunStatus =
  | "queued"
  | "running"
  | "paused"
  | "passed"
  | "failed"
  | "error"
  | "stopped"
  | "timed_out";
export type StepStatus = "passed" | "failed" | "error" | "skipped";

export interface ObservedCookie {
  name: string;
  domain: string;
  path: string;
  secure: boolean;
  http_only: boolean;
  same_site: SameSite;
  session: boolean;
  host_only: boolean;
  expires_in_secs: number | null;
  js_visible: boolean | null;
}

export interface StepResult {
  index: number;
  kind: string;
  label: string;
  status: StepStatus;
  duration_ms: number;
  reason: string | null;
  observed: ObservedCookie[];
}

export interface Violation {
  host: string;
  scheme: string;
  port: number | null;
  reason: "host_not_allowed" | "scheme_not_allowed" | "unparsable";
  redirect: boolean;
  resource_type: string;
  step: number | null;
  at: number;
}

export interface ProfileRun {
  profile_id: string;
  status: RunStatus;
  attempts: number;
  started_at: number | null;
  finished_at: number | null;
  steps: StepResult[];
  violations: Violation[];
  error: string | null;
}

export interface SessionRun {
  id: string;
  task_id: string;
  task_name: string;
  scenario_id: string;
  scenario_name: string;
  trigger: "manual" | "schedule";
  status: RunStatus;
  queued_at: number;
  started_at: number | null;
  finished_at: number | null;
  profiles: ProfileRun[];
}

export type Schedule =
  | { kind: "manual" }
  | { kind: "interval"; minutes: number }
  | { kind: "daily"; hour: number; minute: number };

export type Target = { kind: "profile" | "group"; id: string };

export interface SessionTask {
  id: string;
  name: string;
  target: Target;
  allowed_domains: string[];
  scenario_id: string;
  schedule: Schedule;
  concurrency: number;
  retries: number;
  time_limit_secs: number;
  headless: boolean;
  paused: boolean;
  created_at: number;
  updated_at: number;
  next_run_at: number | null;
  last_run_at: number | null;
  last_status: RunStatus | null;
}

export interface TaskDraft {
  id?: string;
  name: string;
  target: Target;
  allowed_domains: string[];
  scenario_id: string;
  schedule: Schedule;
  concurrency: number;
  retries: number;
  time_limit_secs: number;
  headless: boolean;
}

export type ScenarioStep = { type: string } & Record<string, unknown>;

export interface Scenario {
  id: string;
  name: string;
  description: string;
  builtin: boolean;
  steps: ScenarioStep[];
  updated_at: number;
}

export interface SessionStats {
  total_tasks: number;
  active_tasks: number;
  running_jobs: number;
  queued_jobs: number;
  completed_runs: number;
  passed_runs: number;
  failed_runs: number;
  error_runs: number;
  average_duration_ms: number | null;
  passed_checks: number;
  failed_checks: number;
  violations: number;
}

export interface SessionSettings {
  max_parallel_jobs: number;
  history_limit: number;
  scheduler_enabled: boolean;
}

export interface TestServerInfo {
  base_url: string;
  alt_url: string;
  test_user: string;
}

export type ReportFormat = "json" | "csv" | "html";

export const sessionTestsApi = {
  listTasks: () => invoke<SessionTask[]>("list_session_tasks"),
  saveTask: (task: TaskDraft) =>
    invoke<SessionTask>("save_session_task", { task }),
  deleteTask: (taskId: string) =>
    invoke<void>("delete_session_task", { taskId }),
  setTaskPaused: (taskId: string, paused: boolean) =>
    invoke<SessionTask>("set_session_task_paused", { taskId, paused }),
  listScenarios: () => invoke<Scenario[]>("list_session_scenarios"),
  saveScenario: (json: string) =>
    invoke<Scenario>("save_session_scenario", { json }),
  deleteScenario: (scenarioId: string) =>
    invoke<void>("delete_session_scenario", { scenarioId }),
  runTask: (taskId: string) =>
    invoke<SessionRun>("run_session_task", { taskId }),
  pauseRun: (runId: string) =>
    invoke<SessionRun>("pause_session_run", { runId }),
  resumeRun: (runId: string) =>
    invoke<SessionRun>("resume_session_run", { runId }),
  stopRun: (runId: string) => invoke<SessionRun>("stop_session_run", { runId }),
  listRuns: () => invoke<SessionRun[]>("list_session_runs"),
  clearRuns: () => invoke<number>("clear_session_runs"),
  stats: () => invoke<SessionStats>("get_session_test_stats"),
  exportReport: (runIds: string[], format: ReportFormat, title: string) =>
    invoke<string>("export_session_report", { runIds, format, title }),
  settings: () => invoke<SessionSettings>("get_session_test_settings"),
  saveSettings: (settings: SessionSettings) =>
    invoke<SessionSettings>("save_session_test_settings", { settings }),
  testServer: () => invoke<TestServerInfo>("get_session_test_server"),
};

export const SESSION_TESTS_CHANGED = "session-tests-changed";

export const BUILTIN_PREFIX = "builtin:";

/** The ids of the built-in scenarios, for their translated names. */
export const BUILTIN_SCENARIOS = [
  "cookie_creation",
  "persistence_restart",
  "expiry",
  "secure",
  "http_only",
  "same_site",
  "domain",
  "path",
  "consent",
  "clear_cookies",
  "auth_persistence",
  "session_end",
  "isolation",
  "allowlist_redirect",
] as const;

type BuiltinId = (typeof BUILTIN_SCENARIOS)[number];

function builtinId(scenarioId: string): BuiltinId | null {
  if (!scenarioId.startsWith(BUILTIN_PREFIX)) return null;
  const id = scenarioId.slice(BUILTIN_PREFIX.length);
  return (BUILTIN_SCENARIOS as readonly string[]).includes(id)
    ? (id as BuiltinId)
    : null;
}

export function scenarioName(
  t: TFunction,
  scenario: Pick<Scenario, "id" | "name">,
): string {
  const id = builtinId(scenario.id);
  return id ? t(`sessionTests.builtin.${id}.name`) : scenario.name;
}

export function scenarioDescription(
  t: TFunction,
  scenario: Pick<Scenario, "id" | "description">,
): string {
  const id = builtinId(scenario.id);
  return id
    ? t(`sessionTests.builtin.${id}.description`)
    : scenario.description;
}

export function isActive(status: RunStatus): boolean {
  return status === "queued" || status === "running" || status === "paused";
}

export type Tone = "success" | "destructive" | "warning" | "muted" | "primary";

export function statusTone(status: RunStatus | StepStatus): Tone {
  switch (status) {
    case "passed":
      return "success";
    case "failed":
    case "error":
    case "timed_out":
      return "destructive";
    case "paused":
      return "warning";
    case "running":
      return "primary";
    default:
      return "muted";
  }
}

const RUN_STATUS_KEYS: Record<RunStatus, string> = {
  queued: "sessionTests.status.queued",
  running: "sessionTests.status.running",
  paused: "sessionTests.status.paused",
  passed: "sessionTests.status.passed",
  failed: "sessionTests.status.failed",
  error: "sessionTests.status.error",
  stopped: "sessionTests.status.stopped",
  timed_out: "sessionTests.status.timedOut",
};

export function runStatusLabel(t: TFunction, status: RunStatus): string {
  return t(RUN_STATUS_KEYS[status]);
}

const STEP_STATUS_KEYS: Record<StepStatus, string> = {
  passed: "sessionTests.status.passed",
  failed: "sessionTests.status.failed",
  error: "sessionTests.status.error",
  skipped: "sessionTests.status.skipped",
};

export function stepStatusLabel(t: TFunction, status: StepStatus): string {
  return t(STEP_STATUS_KEYS[status]);
}

/** Why a step failed: a reason code from the backend, translated. */
const FAILURE_KEYS: Record<string, string> = {
  cookie_missing: "sessionTests.failures.cookieMissing",
  cookie_present: "sessionTests.failures.cookiePresent",
  element_missing: "sessionTests.failures.elementMissing",
  element_present: "sessionTests.failures.elementPresent",
  invalid_selector: "sessionTests.failures.invalidSelector",
  script_error: "sessionTests.failures.scriptError",
  timeout: "sessionTests.failures.timeout",
  blocked_by_allowlist: "sessionTests.failures.blockedByAllowlist",
  navigation_failed: "sessionTests.failures.navigationFailed",
  not_blocked: "sessionTests.failures.notBlocked",
  not_logged_in: "sessionTests.failures.notLoggedIn",
  still_logged_in: "sessionTests.failures.stillLoggedIn",
  visible_in_other_profile: "sessionTests.failures.visibleInOtherProfile",
  technical_error: "sessionTests.failures.technicalError",
};

export function failureLabel(t: TFunction, reason: string | null): string {
  if (!reason) return "";
  if (reason.startsWith("attribute:")) {
    return t("sessionTests.failures.attribute", {
      name: reason.slice("attribute:".length),
    });
  }
  const key = FAILURE_KEYS[reason];
  return key ? t(key) : reason;
}

export function pad2(value: number): string {
  return String(value).padStart(2, "0");
}

export function scheduleSummary(t: TFunction, schedule: Schedule): string {
  switch (schedule.kind) {
    case "interval":
      return t("sessionTests.schedule.everyMinutes", {
        minutes: schedule.minutes,
      });
    case "daily":
      return t("sessionTests.schedule.dailyAt", {
        time: `${pad2(schedule.hour)}:${pad2(schedule.minute)}`,
      });
    default:
      return t("sessionTests.schedule.manual");
  }
}

/** "1.2 s", "850 ms", "3 min 4 s". */
export function formatMs(ms: number | null | undefined): string {
  if (ms === null || ms === undefined) return "—";
  if (ms < 1000) return `${Math.round(ms)} ms`;
  const seconds = ms / 1000;
  if (seconds < 60) return `${seconds.toFixed(1)} s`;
  const minutes = Math.floor(seconds / 60);
  return `${minutes} min ${Math.round(seconds % 60)} s`;
}

export function formatAt(ms: number | null | undefined, language: string) {
  if (!ms) return "—";
  return new Date(ms).toLocaleString(language, {
    dateStyle: "short",
    timeStyle: "short",
  });
}

export function runDuration(run: SessionRun): number | null {
  return run.started_at && run.finished_at
    ? run.finished_at - run.started_at
    : null;
}

export function runChecks(run: SessionRun): { passed: number; failed: number } {
  let passed = 0;
  let failed = 0;
  for (const profile of run.profiles) {
    for (const step of profile.steps) {
      if (step.status === "passed") passed += 1;
      else if (step.status === "failed" || step.status === "error") failed += 1;
    }
  }
  return { passed, failed };
}

export function runViolations(run: SessionRun): number {
  return run.profiles.reduce((sum, p) => sum + p.violations.length, 0);
}

/** Steps settled out of all steps of a run, for a progress bar. */
export function runProgress(run: SessionRun, stepsPerProfile: number) {
  const total = Math.max(1, run.profiles.length * stepsPerProfile);
  const done = run.profiles.reduce(
    (sum, p) =>
      sum +
      (p.status === "running" || p.status === "queued"
        ? p.steps.length
        : stepsPerProfile),
    0,
  );
  return { done: Math.min(done, total), total };
}

export function emptyDraft(scenarioId: string): TaskDraft {
  return {
    name: "",
    target: { kind: "profile", id: "" },
    allowed_domains: [],
    scenario_id: scenarioId,
    schedule: { kind: "manual" },
    concurrency: 1,
    retries: 1,
    time_limit_secs: 300,
    headless: true,
  };
}

export function draftFromTask(task: SessionTask): TaskDraft {
  return {
    id: task.id,
    name: task.name,
    target: task.target,
    allowed_domains: task.allowed_domains,
    scenario_id: task.scenario_id,
    schedule: task.schedule,
    concurrency: task.concurrency,
    retries: task.retries,
    time_limit_secs: task.time_limit_secs,
    headless: task.headless,
  };
}

/** Editor JSON for a scenario; a copy of a built-in one drops its id. */
export function scenarioJson(scenario: Scenario | null, copy: boolean) {
  if (!scenario) {
    return JSON.stringify(
      {
        name: "",
        description: "",
        steps: [
          { type: "navigate", url: "https://example.com/" },
          { type: "expect_cookie", name: "session", secure: true },
        ],
      },
      null,
      2,
    );
  }
  return JSON.stringify(
    {
      ...(copy ? {} : { id: scenario.id }),
      name: scenario.name,
      description: scenario.description,
      steps: scenario.steps,
    },
    null,
    2,
  );
}
