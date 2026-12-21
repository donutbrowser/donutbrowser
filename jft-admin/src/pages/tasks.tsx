import { useQuery } from "@tanstack/react-query";
import { Ban, Square } from "lucide-react";
import { useMemo, useState } from "react";
import { useTranslation } from "react-i18next";
import { api, call, type Schemas } from "@/api/client";
import { useMe } from "@/auth/auth";
import { useOrg } from "@/auth/org";
import { ConfirmDialog } from "@/components/confirm-dialog";
import { type Columns, columnHelper, DataTable } from "@/components/data-table";
import { PageHeader } from "@/components/page";
import { ErrorBlock } from "@/components/states";
import { Badge } from "@/components/ui/badge";
import { Button } from "@/components/ui/button";
import { Label } from "@/components/ui/label";
import { Switch } from "@/components/ui/switch";
import { Tabs, TabsContent, TabsList, TabsTrigger } from "@/components/ui/tabs";
import { useApiMutation } from "@/hooks/use-mutation-toast";
import { useAllUsers, useDevices } from "@/hooks/use-org-data";
import { formatDateTime, formatRelative } from "@/lib/format";
import { can, canAny } from "@/lib/permissions";

type Task = Schemas["TaskRun"];
type Launch = Schemas["Launch"];

const TASK_BADGE = {
  running: "default",
  succeeded: "success",
  failed: "destructive",
  cancelled: "secondary",
  expired: "warning",
} as const;

function useNames(orgId: string) {
  const me = useMe();
  const users = useAllUsers(orgId, canAny(me, ["users.manage", "audit.view"]));
  const devices = useDevices(orgId, true);
  return useMemo(() => {
    const userMap = new Map(
      (users.data?.items ?? []).map((u) => [u.id, u.email]),
    );
    const deviceMap = new Map((devices.data ?? []).map((d) => [d.id, d.name]));
    return {
      user: (id: string | null | undefined) =>
        !id
          ? "—"
          : id === me.id
            ? me.email
            : (userMap.get(id) ?? id.slice(0, 8)),
      device: (id: string | null | undefined) =>
        !id ? "—" : (deviceMap.get(id) ?? id.slice(0, 8)),
    };
  }, [users.data, devices.data, me]);
}

function TaskRuns({ orgId }: { orgId: string }) {
  const { t, i18n } = useTranslation();
  const me = useMe();
  const names = useNames(orgId);
  const [activeOnly, setActiveOnly] = useState(true);
  const [cancelling, setCancelling] = useState<Task | null>(null);
  const tasks = useQuery({
    queryKey: ["tasks", orgId, activeOnly],
    queryFn: () =>
      call(
        api.GET("/api/v1/orgs/{org_id}/tasks", {
          params: { path: { org_id: orgId }, query: { active: activeOnly } },
        }),
      ),
    refetchInterval: 15_000,
  });
  const cancel = useApiMutation({
    mutationFn: (task: Task) =>
      call(
        api.POST("/api/v1/orgs/{org_id}/tasks/{task_id}/finish", {
          params: { path: { org_id: orgId, task_id: task.id } },
          body: { status: "cancelled" },
        }),
      ),
    success: t("tasks.cancelled"),
    invalidate: [["tasks", orgId], ["dashboard"]],
    onSuccess: () => setCancelling(null),
  });
  const columns = useMemo<Columns<Task>>(() => {
    const col = columnHelper<Task>();
    return [
      col.accessor("name", {
        header: () => t("common.name"),
        cell: (info) => <span className="font-medium">{info.getValue()}</span>,
      }),
      col.accessor("status", {
        header: () => t("common.status"),
        cell: (info) => (
          <Badge
            variant={
              TASK_BADGE[info.getValue() as keyof typeof TASK_BADGE] ??
              "outline"
            }
          >
            {t(`tasks.statuses.${info.getValue()}`)}
          </Badge>
        ),
      }),
      col.accessor("user_id", {
        header: () => t("tasks.user"),
        cell: (info) => names.user(info.getValue()),
      }),
      col.accessor("device_id", {
        header: () => t("tasks.device"),
        cell: (info) => names.device(info.getValue()),
      }),
      col.accessor("started_at", {
        header: () => t("tasks.started"),
        cell: (info) => formatDateTime(info.getValue(), i18n.language),
      }),
      col.accessor("heartbeat_at", {
        header: () => t("tasks.heartbeat"),
        cell: (info) => formatRelative(info.getValue(), i18n.language),
      }),
      col.accessor("finished_at", {
        header: () => t("tasks.finished"),
        cell: (info) => formatDateTime(info.getValue(), i18n.language),
      }),
      col.display({
        id: "actions",
        header: () => <span className="sr-only">{t("common.actions")}</span>,
        cell: (info) =>
          can(me, "tasks.manage") && !info.row.original.finished_at ? (
            <div className="flex justify-end">
              <Button
                size="sm"
                variant="outline"
                onClick={() => setCancelling(info.row.original)}
              >
                <Ban /> {t("tasks.cancel")}
              </Button>
            </div>
          ) : null,
      }),
    ];
  }, [t, i18n.language, names, me]);
  return (
    <>
      <div className="mb-3 flex items-center gap-2">
        <Switch
          id="active-only"
          checked={activeOnly}
          onCheckedChange={setActiveOnly}
        />
        <Label htmlFor="active-only">{t("tasks.activeOnly")}</Label>
      </div>
      {tasks.error ? (
        <ErrorBlock error={tasks.error} onRetry={() => void tasks.refetch()} />
      ) : (
        <DataTable
          label={t("tasks.runs")}
          columns={columns}
          data={tasks.data ?? []}
          isLoading={tasks.isPending}
          emptyText={activeOnly ? t("tasks.noneRunning") : t("tasks.empty")}
          getRowId={(task) => task.id}
        />
      )}
      <ConfirmDialog
        open={cancelling !== null}
        onOpenChange={(open) => !open && setCancelling(null)}
        title={t("tasks.cancelTitle")}
        description={t("tasks.cancelHint", { name: cancelling?.name ?? "" })}
        confirmLabel={t("tasks.cancel")}
        pending={cancel.isPending}
        onConfirm={() => cancelling && cancel.mutate(cancelling)}
      />
    </>
  );
}

function Launches({ orgId }: { orgId: string }) {
  const { t, i18n } = useTranslation();
  const me = useMe();
  const names = useNames(orgId);
  const [stopping, setStopping] = useState<Launch | null>(null);
  const launches = useQuery({
    queryKey: ["launches", orgId],
    queryFn: () =>
      call(
        api.GET("/api/v1/orgs/{org_id}/launches", {
          params: { path: { org_id: orgId } },
        }),
      ),
    enabled: can(me, "profiles.view"),
    refetchInterval: 15_000,
  });
  const running = useQuery({
    queryKey: ["profiles", orgId, "running-names"],
    queryFn: () =>
      call(
        api.GET("/api/v1/orgs/{org_id}/profiles", {
          params: {
            path: { org_id: orgId },
            query: { running: true, per_page: 200 },
          },
        }),
      ),
    enabled: can(me, "profiles.view"),
    refetchInterval: 15_000,
  });
  const profileName = useMemo(
    () => new Map((running.data?.items ?? []).map((p) => [p.id, p.name])),
    [running.data],
  );
  const stop = useApiMutation({
    mutationFn: (launch: Launch) =>
      call(
        api.POST("/api/v1/orgs/{org_id}/profiles/{profile_id}/stop", {
          params: { path: { org_id: orgId, profile_id: launch.profile_id } },
          body: { launch_id: launch.id },
        }),
      ),
    success: t("profiles.stopped"),
    invalidate: [["launches", orgId], ["profiles", orgId], ["dashboard"]],
    onSuccess: () => setStopping(null),
  });
  const columns = useMemo<Columns<Launch>>(() => {
    const col = columnHelper<Launch>();
    return [
      col.accessor("profile_id", {
        header: () => t("tasks.profile"),
        cell: (info) =>
          profileName.get(info.getValue()) ?? (
            <code className="text-xs">{info.getValue()}</code>
          ),
      }),
      col.accessor("user_id", {
        header: () => t("tasks.user"),
        cell: (info) => names.user(info.getValue()),
      }),
      col.accessor("device_id", {
        header: () => t("tasks.device"),
        cell: (info) => names.device(info.getValue()),
      }),
      col.accessor("started_at", {
        header: () => t("tasks.started"),
        cell: (info) => formatDateTime(info.getValue(), i18n.language),
      }),
      col.accessor("heartbeat_at", {
        header: () => t("tasks.heartbeat"),
        cell: (info) => formatRelative(info.getValue(), i18n.language),
      }),
      col.accessor("expires_at", {
        header: () => t("tasks.leaseUntil"),
        cell: (info) => formatRelative(info.getValue(), i18n.language),
      }),
      col.display({
        id: "actions",
        header: () => <span className="sr-only">{t("common.actions")}</span>,
        cell: (info) =>
          can(me, "profiles.stop") ? (
            <div className="flex justify-end">
              <Button
                size="sm"
                variant="outline"
                onClick={() => setStopping(info.row.original)}
              >
                <Square /> {t("profiles.stop")}
              </Button>
            </div>
          ) : null,
      }),
    ];
  }, [t, i18n.language, names, me, profileName]);
  if (launches.error) return <ErrorBlock error={launches.error} />;
  return (
    <>
      <DataTable
        label={t("tasks.launches")}
        columns={columns}
        data={launches.data ?? []}
        isLoading={launches.isPending}
        emptyText={t("tasks.noLaunches")}
        getRowId={(l) => l.id}
      />
      <ConfirmDialog
        open={stopping !== null}
        onOpenChange={(open) => !open && setStopping(null)}
        title={t("profiles.stopTitle")}
        description={t("tasks.stopLaunchHint")}
        confirmLabel={t("profiles.stop")}
        pending={stop.isPending}
        onConfirm={() => stopping && stop.mutate(stopping)}
      />
    </>
  );
}

export function TasksPage() {
  const { t } = useTranslation();
  const me = useMe();
  const { orgId: maybeOrg } = useOrg();
  const orgId = maybeOrg ?? "";
  return (
    <>
      <PageHeader title={t("nav.tasks")} description={t("tasks.description")} />
      <Tabs defaultValue="runs">
        <TabsList>
          <TabsTrigger value="runs">{t("tasks.runs")}</TabsTrigger>
          {can(me, "profiles.view") ? (
            <TabsTrigger value="launches">{t("tasks.launches")}</TabsTrigger>
          ) : null}
        </TabsList>
        <TabsContent value="runs">
          <TaskRuns orgId={orgId} />
        </TabsContent>
        {can(me, "profiles.view") ? (
          <TabsContent value="launches">
            <Launches orgId={orgId} />
          </TabsContent>
        ) : null}
      </Tabs>
    </>
  );
}
