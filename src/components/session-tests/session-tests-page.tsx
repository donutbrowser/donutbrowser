import { save } from "@tauri-apps/plugin-dialog";
import { writeTextFile } from "@tauri-apps/plugin-fs";
import type { TFunction } from "i18next";
import { useCallback, useEffect, useId, useMemo, useState } from "react";
import { useTranslation } from "react-i18next";
import { GoPlus } from "react-icons/go";
import {
  LuCopy,
  LuEye,
  LuPause,
  LuPencil,
  LuPlay,
  LuSquare,
  LuTrash2,
} from "react-icons/lu";
import { DeleteConfirmationDialog } from "@/components/delete-confirmation-dialog";
import { PageAction, RowAction, RowActions } from "@/components/entity-page";
import {
  CELL_CLASS,
  DataTable,
  EmptyNote,
  ROW_CLASS,
  StatTile,
  StatusPill,
} from "@/components/session-tests/parts";
import { RunDetailsDialog } from "@/components/session-tests/run-details-dialog";
import { ScenarioEditorDialog } from "@/components/session-tests/scenario-editor-dialog";
import { TaskEditorDialog } from "@/components/session-tests/task-editor-dialog";
import {
  SegmentedControl,
  SettingRow,
  SettingsCard,
} from "@/components/settings/settings-primitives";
import { AnimatedSwitch } from "@/components/ui/animated-switch";
import {
  AnimatedTabs,
  AnimatedTabsContent,
  AnimatedTabsList,
  AnimatedTabsTrigger,
} from "@/components/ui/animated-tabs";
import { Checkbox } from "@/components/ui/checkbox";
import {
  Dialog,
  DialogContent,
  DialogDescription,
  DialogHeader,
  DialogTitle,
} from "@/components/ui/dialog";
import { FadingScrollArea } from "@/components/ui/fading-scroll-area";
import { SoftFields } from "@/components/ui/field-variant";
import { Input } from "@/components/ui/input";
import { RippleButton } from "@/components/ui/ripple";
import { TableCell, TableRow } from "@/components/ui/table";
import { useSessionTests } from "@/hooks/use-session-tests";
import { translateBackendError } from "@/lib/backend-errors";
import {
  draftFromTask,
  emptyDraft,
  formatAt,
  formatMs,
  isActive,
  type ReportFormat,
  runChecks,
  runDuration,
  runProgress,
  runViolations,
  type Scenario,
  type SessionRun,
  type SessionSettings,
  type SessionTask,
  scenarioDescription,
  scenarioJson,
  scenarioName,
  scheduleSummary,
  sessionTestsApi,
  type TaskDraft,
  type TestServerInfo,
} from "@/lib/session-tests";
import { showErrorToast, showSuccessToast } from "@/lib/toast-utils";
import type { BrowserProfile, GroupWithCount } from "@/types";

export type SessionTestsTab =
  | "dashboard"
  | "tasks"
  | "scenarios"
  | "schedule"
  | "running"
  | "history"
  | "reports"
  | "settings";

const TABS: SessionTestsTab[] = [
  "dashboard",
  "tasks",
  "scenarios",
  "schedule",
  "running",
  "history",
  "reports",
  "settings",
];

interface SessionTestsPageProps {
  isOpen: boolean;
  onClose: () => void;
  subPage?: boolean;
  initialTab?: SessionTestsTab;
  profiles: BrowserProfile[];
  groups: GroupWithCount[];
}

async function act(t: TFunction, work: () => Promise<unknown>) {
  try {
    await work();
  } catch (error) {
    showErrorToast(translateBackendError(t, error));
  }
}

export function SessionTestsPage({
  isOpen,
  onClose,
  subPage,
  initialTab = "dashboard",
  profiles,
  groups,
}: SessionTestsPageProps) {
  const { t, i18n } = useTranslation();
  const data = useSessionTests(isOpen);
  const { tasks, scenarios, runs, stats, settings, reload } = data;
  const [tab, setTab] = useState<SessionTestsTab>(initialTab);
  const [editingTask, setEditingTask] = useState<TaskDraft | null>(null);
  const [editingScenario, setEditingScenario] = useState<{
    json: string;
    readOnly: boolean;
  } | null>(null);
  const [deletingTask, setDeletingTask] = useState<SessionTask | null>(null);
  const [deletingScenario, setDeletingScenario] = useState<Scenario | null>(
    null,
  );
  const [clearingHistory, setClearingHistory] = useState(false);
  const [detailsRun, setDetailsRun] = useState<SessionRun | null>(null);

  useEffect(() => {
    setTab(initialTab);
  }, [initialTab]);

  const profileName = useCallback(
    (id: string) =>
      profiles.find((p) => p.id === id)?.name ??
      t("common.labels.unknownProfile"),
    [profiles, t],
  );
  const targetName = useCallback(
    (task: SessionTask) =>
      task.target.kind === "profile"
        ? profileName(task.target.id)
        : (groups.find((g) => g.id === task.target.id)?.name ??
          t("common.labels.unknownProfile")),
    [groups, profileName, t],
  );
  const scenarioOf = useCallback(
    (id: string) => scenarios.find((s) => s.id === id),
    [scenarios],
  );
  const live = useMemo(() => runs.filter((r) => isActive(r.status)), [runs]);
  const finished = useMemo(
    () => runs.filter((r) => !isActive(r.status)),
    [runs],
  );

  const newTask = () => {
    const first = scenarios[0]?.id ?? "builtin:cookie_creation";
    setEditingTask(emptyDraft(first));
  };

  const body = (
    <div className="@container flex min-h-0 w-full flex-1 flex-col">
      <AnimatedTabs
        value={tab}
        onValueChange={(value) => setTab(value as SessionTestsTab)}
        className="flex min-h-0 flex-1 flex-col"
      >
        <div className="flex shrink-0 flex-wrap items-center justify-between gap-2">
          <AnimatedTabsList>
            {TABS.map((id) => (
              <AnimatedTabsTrigger key={id} value={id}>
                <span>{t(`sessionTests.tabs.${id}`)}</span>
                {id === "running" && live.length > 0 && (
                  <span className="size-1.5 rounded-full bg-success" />
                )}
              </AnimatedTabsTrigger>
            ))}
          </AnimatedTabsList>
          <PageAction
            primary
            icon={<GoPlus className="size-4" />}
            label={t("sessionTests.tasks.new")}
            onClick={newTask}
          />
        </div>

        {data.error !== null && (
          <p className="mt-4 rounded-xl bg-destructive/10 px-4 py-2.5 text-sm text-destructive-text">
            {translateBackendError(t, data.error)}
          </p>
        )}

        <AnimatedTabsContent
          value="dashboard"
          className="mt-4 min-h-0 flex-1 flex-col data-[state=active]:flex"
        >
          <FadingScrollArea className="min-h-0 flex-1">
            <div className="flex flex-col gap-5">
              <p className="text-xs text-pretty text-muted-foreground">
                {t("sessionTests.dashboard.scope")}
              </p>
              <div className="grid grid-cols-2 gap-3 @2xl:grid-cols-4">
                <StatTile
                  label={t("sessionTests.dashboard.totalTasks")}
                  value={stats?.total_tasks ?? 0}
                />
                <StatTile
                  label={t("sessionTests.dashboard.activeTasks")}
                  value={stats?.active_tasks ?? 0}
                />
                <StatTile
                  label={t("sessionTests.dashboard.runningJobs")}
                  value={(stats?.running_jobs ?? 0) + (stats?.queued_jobs ?? 0)}
                  tone={stats?.running_jobs ? "warning" : "muted"}
                />
                <StatTile
                  label={t("sessionTests.dashboard.completedRuns")}
                  value={stats?.completed_runs ?? 0}
                />
                <StatTile
                  label={t("sessionTests.dashboard.errorRuns")}
                  value={(stats?.error_runs ?? 0) + (stats?.failed_runs ?? 0)}
                  tone={
                    (stats?.error_runs ?? 0) + (stats?.failed_runs ?? 0) > 0
                      ? "destructive"
                      : "muted"
                  }
                />
                <StatTile
                  label={t("sessionTests.dashboard.averageDuration")}
                  value={formatMs(stats?.average_duration_ms)}
                />
                <StatTile
                  label={t("sessionTests.dashboard.passedChecks")}
                  value={stats?.passed_checks ?? 0}
                  tone="success"
                />
                <StatTile
                  label={t("sessionTests.dashboard.failedChecks")}
                  value={stats?.failed_checks ?? 0}
                  tone={stats?.failed_checks ? "destructive" : "muted"}
                />
              </div>
              <div className="flex flex-col gap-2">
                <h3 className="text-sm font-semibold">
                  {t("sessionTests.dashboard.recentRuns")}
                </h3>
                {runs.length === 0 ? (
                  <EmptyNote
                    title={t("sessionTests.dashboard.noRuns")}
                    hint={t("sessionTests.dashboard.noRunsHint")}
                  />
                ) : (
                  <RunTable
                    runs={runs.slice(0, 5)}
                    onOpen={setDetailsRun}
                    language={i18n.language}
                  />
                )}
              </div>
            </div>
          </FadingScrollArea>
        </AnimatedTabsContent>

        <AnimatedTabsContent
          value="tasks"
          className="mt-4 min-h-0 flex-1 flex-col data-[state=active]:flex"
        >
          {tasks.length === 0 ? (
            <EmptyNote
              title={t("sessionTests.tasks.empty")}
              hint={t("sessionTests.tasks.emptyHint")}
            />
          ) : (
            <DataTable
              label={t("sessionTests.tabs.tasks")}
              headers={[
                { label: t("common.labels.name") },
                { label: t("sessionTests.tasks.target") },
                { label: t("sessionTests.tasks.scenario") },
                { label: t("sessionTests.tasks.lastRun") },
                { label: "", className: "w-32" },
              ]}
            >
              {tasks.map((task) => {
                const busy = live.some((r) => r.task_id === task.id);
                const scenario = scenarioOf(task.scenario_id);
                return (
                  <TableRow key={task.id} className={ROW_CLASS}>
                    <TableCell className={`${CELL_CLASS} max-w-0`}>
                      <div className="flex flex-col">
                        <span className="truncate text-sm font-medium">
                          {task.name}
                        </span>
                        <span className="truncate text-xs text-muted-foreground">
                          {task.allowed_domains.join(", ") ||
                            t("sessionTests.tasks.testServerOnly")}
                        </span>
                      </div>
                    </TableCell>
                    <TableCell className={`${CELL_CLASS} max-w-0 truncate`}>
                      {targetName(task)}
                    </TableCell>
                    <TableCell className={`${CELL_CLASS} max-w-0 truncate`}>
                      {scenario ? scenarioName(t, scenario) : "—"}
                    </TableCell>
                    <TableCell className={CELL_CLASS}>
                      {task.last_status ? (
                        <StatusPill status={task.last_status} />
                      ) : (
                        <span className="text-xs text-muted-foreground">
                          {t("common.labels.never")}
                        </span>
                      )}
                    </TableCell>
                    <TableCell className={CELL_CLASS}>
                      <RowActions>
                        <RowAction
                          name={task.name}
                          label={t("sessionTests.tasks.run")}
                          icon={<LuPlay />}
                          disabled={busy}
                          onClick={() =>
                            void act(t, async () => {
                              await sessionTestsApi.runTask(task.id);
                              showSuccessToast(t("sessionTests.tasks.queued"));
                              setTab("running");
                            })
                          }
                        />
                        <RowAction
                          name={task.name}
                          label={t("common.buttons.edit")}
                          icon={<LuPencil />}
                          onClick={() => setEditingTask(draftFromTask(task))}
                        />
                        <RowAction
                          name={task.name}
                          label={t("common.buttons.delete")}
                          icon={<LuTrash2 />}
                          tone="destructive"
                          onClick={() => setDeletingTask(task)}
                        />
                      </RowActions>
                    </TableCell>
                  </TableRow>
                );
              })}
            </DataTable>
          )}
        </AnimatedTabsContent>

        <AnimatedTabsContent
          value="scenarios"
          className="mt-4 min-h-0 flex-1 flex-col gap-3 data-[state=active]:flex"
        >
          <div className="flex shrink-0 justify-end">
            <PageAction
              icon={<GoPlus className="size-4" />}
              label={t("sessionTests.scenarios.new")}
              onClick={() =>
                setEditingScenario({
                  json: scenarioJson(null, false),
                  readOnly: false,
                })
              }
            />
          </div>
          <DataTable
            label={t("sessionTests.tabs.scenarios")}
            headers={[
              { label: t("common.labels.name") },
              {
                label: t("sessionTests.scenarios.steps"),
                className: "w-20",
              },
              { label: "", className: "w-32" },
            ]}
          >
            {scenarios.map((scenario) => (
              <TableRow key={scenario.id} className={ROW_CLASS}>
                <TableCell className={`${CELL_CLASS} max-w-0`}>
                  <div className="flex flex-col">
                    <span className="flex items-center gap-2 truncate text-sm font-medium">
                      {scenarioName(t, scenario)}
                      {scenario.builtin && (
                        <span className="rounded-md bg-foreground/8 px-1.5 text-xs font-normal text-muted-foreground">
                          {t("sessionTests.scenarios.builtin")}
                        </span>
                      )}
                    </span>
                    <span className="truncate text-xs text-muted-foreground">
                      {scenarioDescription(t, scenario)}
                    </span>
                  </div>
                </TableCell>
                <TableCell className={`${CELL_CLASS} tabular-nums`}>
                  {scenario.steps.length}
                </TableCell>
                <TableCell className={CELL_CLASS}>
                  <RowActions>
                    <RowAction
                      name={scenarioName(t, scenario)}
                      label={
                        scenario.builtin
                          ? t("sessionTests.scenarios.view")
                          : t("common.buttons.edit")
                      }
                      icon={scenario.builtin ? <LuEye /> : <LuPencil />}
                      onClick={() =>
                        setEditingScenario({
                          json: scenarioJson(scenario, false),
                          readOnly: scenario.builtin,
                        })
                      }
                    />
                    <RowAction
                      name={scenarioName(t, scenario)}
                      label={t("sessionTests.scenarios.duplicate")}
                      icon={<LuCopy />}
                      onClick={() =>
                        setEditingScenario({
                          json: scenarioJson(
                            { ...scenario, name: scenarioName(t, scenario) },
                            true,
                          ),
                          readOnly: false,
                        })
                      }
                    />
                    {!scenario.builtin && (
                      <RowAction
                        name={scenario.name}
                        label={t("common.buttons.delete")}
                        icon={<LuTrash2 />}
                        tone="destructive"
                        onClick={() => setDeletingScenario(scenario)}
                      />
                    )}
                  </RowActions>
                </TableCell>
              </TableRow>
            ))}
          </DataTable>
        </AnimatedTabsContent>

        <AnimatedTabsContent
          value="schedule"
          className="mt-4 min-h-0 flex-1 flex-col data-[state=active]:flex"
        >
          {tasks.length === 0 ? (
            <EmptyNote title={t("sessionTests.schedule.empty")} />
          ) : (
            <DataTable
              label={t("sessionTests.tabs.schedule")}
              headers={[
                { label: t("sessionTests.schedule.task") },
                { label: t("sessionTests.schedule.when") },
                { label: t("sessionTests.schedule.nextRun") },
                { label: t("sessionTests.schedule.lastRun") },
                {
                  label: t("sessionTests.schedule.enabled"),
                  className: "w-24",
                },
              ]}
            >
              {tasks.map((task) => (
                <TableRow key={task.id} className={ROW_CLASS}>
                  <TableCell className={`${CELL_CLASS} max-w-0 truncate`}>
                    {task.name}
                  </TableCell>
                  <TableCell className={CELL_CLASS}>
                    {scheduleSummary(t, task.schedule)}
                  </TableCell>
                  <TableCell className={`${CELL_CLASS} tabular-nums`}>
                    {task.paused || task.schedule.kind === "manual"
                      ? "—"
                      : formatAt(task.next_run_at, i18n.language)}
                  </TableCell>
                  <TableCell className={`${CELL_CLASS} tabular-nums`}>
                    {formatAt(task.last_run_at, i18n.language)}
                  </TableCell>
                  <TableCell className={CELL_CLASS}>
                    <AnimatedSwitch
                      aria-label={t("sessionTests.schedule.enabledFor", {
                        name: task.name,
                      })}
                      checked={!task.paused}
                      disabled={task.schedule.kind === "manual"}
                      onCheckedChange={(on) =>
                        void act(t, async () => {
                          await sessionTestsApi.setTaskPaused(task.id, !on);
                          await reload();
                        })
                      }
                    />
                  </TableCell>
                </TableRow>
              ))}
            </DataTable>
          )}
        </AnimatedTabsContent>

        <AnimatedTabsContent
          value="running"
          className="mt-4 min-h-0 flex-1 flex-col data-[state=active]:flex"
        >
          {live.length === 0 ? (
            <EmptyNote title={t("sessionTests.running.empty")} />
          ) : (
            <DataTable
              label={t("sessionTests.tabs.running")}
              headers={[
                { label: t("sessionTests.schedule.task") },
                { label: t("common.labels.status"), className: "w-28" },
                { label: t("sessionTests.running.progress") },
                { label: "", className: "w-28" },
              ]}
            >
              {live.map((run) => {
                const steps = scenarioOf(run.scenario_id)?.steps.length ?? 1;
                const progress = runProgress(run, steps);
                return (
                  <TableRow key={run.id} className={ROW_CLASS}>
                    <TableCell className={`${CELL_CLASS} max-w-0`}>
                      <button
                        type="button"
                        className="flex w-full flex-col text-left"
                        onClick={() => setDetailsRun(run)}
                      >
                        <span className="truncate text-sm font-medium">
                          {run.task_name}
                        </span>
                        <span className="truncate text-xs text-muted-foreground">
                          {scenarioName(t, {
                            id: run.scenario_id,
                            name: run.scenario_name,
                          })}
                        </span>
                      </button>
                    </TableCell>
                    <TableCell className={CELL_CLASS}>
                      <StatusPill status={run.status} />
                    </TableCell>
                    <TableCell className={CELL_CLASS}>
                      <div className="flex items-center gap-2">
                        <div className="h-1.5 w-full max-w-48 overflow-hidden rounded-full bg-foreground/8">
                          <div
                            className="h-full rounded-full bg-primary transition-[width] duration-300"
                            style={{
                              width: `${(progress.done / progress.total) * 100}%`,
                            }}
                          />
                        </div>
                        <span className="text-xs tabular-nums text-muted-foreground">
                          {t("sessionTests.running.steps", {
                            done: progress.done,
                            total: progress.total,
                          })}
                        </span>
                      </div>
                    </TableCell>
                    <TableCell className={CELL_CLASS}>
                      <RowActions>
                        {run.status === "paused" ? (
                          <RowAction
                            name={run.task_name}
                            label={t("sessionTests.running.resume")}
                            icon={<LuPlay />}
                            onClick={() =>
                              void act(t, () =>
                                sessionTestsApi.resumeRun(run.id),
                              )
                            }
                          />
                        ) : (
                          <RowAction
                            name={run.task_name}
                            label={t("sessionTests.running.pause")}
                            icon={<LuPause />}
                            disabled={run.status !== "running"}
                            onClick={() =>
                              void act(t, () =>
                                sessionTestsApi.pauseRun(run.id),
                              )
                            }
                          />
                        )}
                        <RowAction
                          name={run.task_name}
                          label={t("common.buttons.stop")}
                          icon={<LuSquare />}
                          tone="destructive"
                          onClick={() =>
                            void act(t, () => sessionTestsApi.stopRun(run.id))
                          }
                        />
                      </RowActions>
                    </TableCell>
                  </TableRow>
                );
              })}
            </DataTable>
          )}
        </AnimatedTabsContent>

        <AnimatedTabsContent
          value="history"
          className="mt-4 min-h-0 flex-1 flex-col gap-3 data-[state=active]:flex"
        >
          {finished.length === 0 ? (
            <EmptyNote title={t("sessionTests.history.empty")} />
          ) : (
            <>
              <div className="flex shrink-0 justify-end">
                <PageAction
                  icon={<LuTrash2 className="size-4" />}
                  label={t("sessionTests.history.clear")}
                  onClick={() => setClearingHistory(true)}
                />
              </div>
              <RunTable
                runs={finished}
                onOpen={setDetailsRun}
                language={i18n.language}
              />
            </>
          )}
        </AnimatedTabsContent>

        <AnimatedTabsContent
          value="reports"
          className="mt-4 min-h-0 flex-1 flex-col data-[state=active]:flex"
        >
          <ReportsTab runs={finished} language={i18n.language} />
        </AnimatedTabsContent>

        <AnimatedTabsContent
          value="settings"
          className="mt-4 min-h-0 flex-1 flex-col data-[state=active]:flex"
        >
          {settings && (
            <SettingsTab
              key={JSON.stringify(settings)}
              settings={settings}
              onSaved={() => void reload()}
            />
          )}
        </AnimatedTabsContent>
      </AnimatedTabs>
    </div>
  );

  return (
    <>
      <Dialog open={isOpen} onOpenChange={onClose} subPage={subPage}>
        <DialogContent className="flex max-h-[85vh] max-w-[min(80rem,calc(100%-4rem))] flex-col">
          {!subPage && (
            <DialogHeader>
              <DialogTitle>{t("sessionTests.title")}</DialogTitle>
              <DialogDescription>
                {t("sessionTests.description")}
              </DialogDescription>
            </DialogHeader>
          )}
          {body}
        </DialogContent>
      </Dialog>

      <TaskEditorDialog
        draft={editingTask}
        onClose={() => setEditingTask(null)}
        onSaved={() => void reload()}
        profiles={profiles}
        groups={groups}
        scenarios={scenarios}
      />
      <ScenarioEditorDialog
        json={editingScenario?.json ?? null}
        readOnly={editingScenario?.readOnly ?? true}
        onClose={() => setEditingScenario(null)}
        onSaved={() => void reload()}
      />
      <RunDetailsDialog
        run={
          detailsRun
            ? (runs.find((r) => r.id === detailsRun.id) ?? detailsRun)
            : null
        }
        profileName={profileName}
        onClose={() => setDetailsRun(null)}
      />
      <DeleteConfirmationDialog
        isOpen={deletingTask !== null}
        onClose={() => setDeletingTask(null)}
        title={t("sessionTests.tasks.deleteTitle")}
        description={t("sessionTests.tasks.deleteDescription", {
          name: deletingTask?.name ?? "",
        })}
        onConfirm={async () => {
          const task = deletingTask;
          if (!task) return;
          await act(t, () => sessionTestsApi.deleteTask(task.id));
          setDeletingTask(null);
          await reload();
        }}
      />
      <DeleteConfirmationDialog
        isOpen={deletingScenario !== null}
        onClose={() => setDeletingScenario(null)}
        title={t("sessionTests.scenarios.deleteTitle")}
        description={t("sessionTests.scenarios.deleteDescription", {
          name: deletingScenario?.name ?? "",
        })}
        onConfirm={async () => {
          const scenario = deletingScenario;
          if (!scenario) return;
          await act(t, () => sessionTestsApi.deleteScenario(scenario.id));
          setDeletingScenario(null);
          await reload();
        }}
      />
      <DeleteConfirmationDialog
        isOpen={clearingHistory}
        onClose={() => setClearingHistory(false)}
        title={t("sessionTests.history.clearTitle")}
        description={t("sessionTests.history.clearDescription")}
        confirmButtonText={t("common.buttons.clear")}
        onConfirm={async () => {
          await act(t, async () => {
            const removed = await sessionTestsApi.clearRuns();
            showSuccessToast(
              t("sessionTests.history.cleared", { count: removed }),
            );
          });
          setClearingHistory(false);
          await reload();
        }}
      />
    </>
  );
}

function RunTable({
  runs,
  onOpen,
  language,
}: {
  runs: SessionRun[];
  onOpen: (run: SessionRun) => void;
  language: string;
}) {
  const { t } = useTranslation();
  return (
    <DataTable
      label={t("sessionTests.tabs.history")}
      headers={[
        { label: t("sessionTests.history.started"), className: "w-36" },
        { label: t("sessionTests.schedule.task") },
        { label: t("common.labels.status"), className: "w-28" },
        { label: t("sessionTests.history.duration"), className: "w-24" },
        { label: t("sessionTests.history.checks"), className: "w-24" },
        { label: t("sessionTests.history.blocked"), className: "w-24" },
      ]}
    >
      {runs.map((run) => {
        const checks = runChecks(run);
        return (
          <TableRow
            key={run.id}
            className={`${ROW_CLASS} cursor-pointer`}
            onClick={() => onOpen(run)}
          >
            <TableCell className={`${CELL_CLASS} tabular-nums`}>
              <button
                type="button"
                className="text-left"
                onClick={(event) => {
                  event.stopPropagation();
                  onOpen(run);
                }}
              >
                {formatAt(run.started_at ?? run.queued_at, language)}
              </button>
            </TableCell>
            <TableCell className={`${CELL_CLASS} max-w-0`}>
              <div className="flex flex-col">
                <span className="truncate text-sm">{run.task_name}</span>
                <span className="truncate text-xs text-muted-foreground">
                  {scenarioName(t, {
                    id: run.scenario_id,
                    name: run.scenario_name,
                  })}
                  {" · "}
                  {t(`sessionTests.history.trigger.${run.trigger}`)}
                </span>
              </div>
            </TableCell>
            <TableCell className={CELL_CLASS}>
              <StatusPill status={run.status} />
            </TableCell>
            <TableCell className={`${CELL_CLASS} tabular-nums`}>
              {formatMs(runDuration(run))}
            </TableCell>
            <TableCell className={`${CELL_CLASS} tabular-nums`}>
              <span className="text-success-text">{checks.passed}</span>
              {" / "}
              <span
                className={checks.failed > 0 ? "text-destructive-text" : ""}
              >
                {checks.failed}
              </span>
            </TableCell>
            <TableCell className={`${CELL_CLASS} tabular-nums`}>
              {runViolations(run)}
            </TableCell>
          </TableRow>
        );
      })}
    </DataTable>
  );
}

function ReportsTab({
  runs,
  language,
}: {
  runs: SessionRun[];
  language: string;
}) {
  const { t } = useTranslation();
  const [format, setFormat] = useState<ReportFormat>("html");
  const [selected, setSelected] = useState<Set<string>>(new Set());
  const [exporting, setExporting] = useState(false);
  const ids = runs.filter((r) => selected.has(r.id)).map((r) => r.id);

  const exportReport = async () => {
    setExporting(true);
    try {
      const content = await sessionTestsApi.exportReport(
        ids,
        format,
        t("sessionTests.reports.reportTitle"),
      );
      const stamp = new Date().toISOString().slice(0, 10);
      const path = await save({
        defaultPath: `cookie-bot-report-${stamp}.${format}`,
        filters: [{ name: format.toUpperCase(), extensions: [format] }],
      });
      if (!path) return;
      await writeTextFile(path, content);
      showSuccessToast(t("sessionTests.reports.exported"));
    } catch (error) {
      showErrorToast(translateBackendError(t, error));
    } finally {
      setExporting(false);
    }
  };

  return (
    <div className="flex min-h-0 flex-1 flex-col gap-4">
      <p className="text-xs text-pretty text-muted-foreground">
        {t("sessionTests.reports.description")}
      </p>
      <div className="flex flex-wrap items-center gap-3">
        <SegmentedControl
          label={t("sessionTests.reports.format")}
          value={format}
          onValueChange={setFormat}
          options={[
            { value: "html", label: "HTML" },
            { value: "csv", label: "CSV" },
            { value: "json", label: "JSON" },
          ]}
        />
        <span className="text-xs text-muted-foreground">
          {ids.length === 0
            ? t("sessionTests.reports.allRuns", { count: runs.length })
            : t("sessionTests.reports.selectedRuns", { count: ids.length })}
        </span>
        <RippleButton
          size="sm"
          disabled={exporting || runs.length === 0}
          onClick={() => void exportReport()}
        >
          {t("common.buttons.export")}
        </RippleButton>
      </div>
      {runs.length === 0 ? (
        <EmptyNote title={t("sessionTests.history.empty")} />
      ) : (
        <FadingScrollArea className="min-h-0 flex-1">
          <ul className="flex flex-col gap-1">
            {runs.map((run) => (
              <li
                key={run.id}
                className="flex items-center gap-3 rounded-lg px-2 py-1.5 hover:bg-foreground/5"
              >
                <Checkbox
                  id={`report-run-${run.id}`}
                  checked={selected.has(run.id)}
                  onCheckedChange={(on) =>
                    setSelected((prev) => {
                      const next = new Set(prev);
                      if (on) next.add(run.id);
                      else next.delete(run.id);
                      return next;
                    })
                  }
                />
                <label
                  htmlFor={`report-run-${run.id}`}
                  className="flex min-w-0 flex-1 cursor-pointer items-center gap-3"
                >
                  <span className="w-36 shrink-0 text-xs tabular-nums text-muted-foreground">
                    {formatAt(run.started_at ?? run.queued_at, language)}
                  </span>
                  <span className="min-w-0 flex-1 truncate text-sm">
                    {run.task_name}
                  </span>
                </label>
                <StatusPill status={run.status} />
              </li>
            ))}
          </ul>
        </FadingScrollArea>
      )}
    </div>
  );
}

function SettingsTab({
  settings,
  onSaved,
}: {
  settings: SessionSettings;
  onSaved: () => void;
}) {
  const { t } = useTranslation();
  const parallelId = useId();
  const historyId = useId();
  const schedulerId = useId();
  const [form, setForm] = useState(settings);
  const [server, setServer] = useState<TestServerInfo | null>(null);

  useEffect(() => {
    let cancelled = false;
    sessionTestsApi
      .testServer()
      .then((info) => {
        if (!cancelled) setServer(info);
      })
      .catch((error: unknown) => {
        if (!cancelled) showErrorToast(translateBackendError(t, error));
      });
    return () => {
      cancelled = true;
    };
  }, [t]);

  const persist = (next: SessionSettings) => {
    setForm(next);
    void act(t, async () => {
      await sessionTestsApi.saveSettings(next);
      onSaved();
    });
  };

  return (
    <FadingScrollArea className="min-h-0 flex-1">
      <div className="flex max-w-2xl flex-col gap-4">
        <SoftFields>
          <SettingsCard>
            <SettingRow
              label={t("sessionTests.settings.maxParallelJobs")}
              description={t("sessionTests.settings.maxParallelJobsHint")}
              htmlFor={parallelId}
            >
              <Input
                id={parallelId}
                type="number"
                min={1}
                max={8}
                className="h-8 w-20"
                value={form.max_parallel_jobs}
                onChange={(e) =>
                  setForm({
                    ...form,
                    max_parallel_jobs: Number(e.target.value),
                  })
                }
                onBlur={() => persist(form)}
              />
            </SettingRow>
            <SettingRow
              label={t("sessionTests.settings.historyLimit")}
              description={t("sessionTests.settings.historyLimitHint")}
              htmlFor={historyId}
            >
              <Input
                id={historyId}
                type="number"
                min={10}
                max={1000}
                className="h-8 w-24"
                value={form.history_limit}
                onChange={(e) =>
                  setForm({ ...form, history_limit: Number(e.target.value) })
                }
                onBlur={() => persist(form)}
              />
            </SettingRow>
            <SettingRow
              label={t("sessionTests.settings.scheduler")}
              description={t("sessionTests.settings.schedulerHint")}
              htmlFor={schedulerId}
            >
              <AnimatedSwitch
                id={schedulerId}
                checked={form.scheduler_enabled}
                onCheckedChange={(on) =>
                  persist({ ...form, scheduler_enabled: on })
                }
              />
            </SettingRow>
          </SettingsCard>
        </SoftFields>
        <SettingsCard>
          <SettingRow
            label={t("sessionTests.settings.testServer")}
            description={t("sessionTests.settings.testServerHint")}
          >
            <code className="text-xs">{server?.base_url ?? "…"}</code>
          </SettingRow>
          <SettingRow
            label={t("sessionTests.settings.testUser")}
            description={t("sessionTests.settings.testUserHint")}
          >
            <code className="text-xs">{server?.test_user ?? "…"}</code>
          </SettingRow>
        </SettingsCard>
      </div>
    </FadingScrollArea>
  );
}
