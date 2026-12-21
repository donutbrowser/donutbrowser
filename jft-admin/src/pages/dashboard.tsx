import { useQuery } from "@tanstack/react-query";
import type { ReactNode } from "react";
import { useTranslation } from "react-i18next";
import { Link } from "react-router";
import { api, call, type Schemas } from "@/api/client";
import { useMe } from "@/auth/auth";
import { useOrg } from "@/auth/org";
import { PageHeader } from "@/components/page";
import { ErrorBlock, LoadingBlock, NoAccess } from "@/components/states";
import { StatusBadge } from "@/components/status-badge";
import { Badge } from "@/components/ui/badge";
import {
  Card,
  CardContent,
  CardDescription,
  CardHeader,
  CardTitle,
} from "@/components/ui/card";
import { Progress } from "@/components/ui/progress";
import {
  formatBytes,
  formatDateTime,
  formatNumber,
  formatRelative,
} from "@/lib/format";
import { can, isSuperAdmin } from "@/lib/permissions";

function Stat({
  title,
  value,
  hint,
  testId,
}: {
  title: string;
  value: ReactNode;
  hint?: ReactNode;
  testId: string;
}) {
  return (
    <Card className="gap-2" data-testid={testId}>
      <CardHeader>
        <CardDescription>{title}</CardDescription>
        <CardTitle className="text-2xl tabular-nums">{value}</CardTitle>
      </CardHeader>
      {hint ? (
        <CardContent className="text-muted-foreground text-xs">
          {hint}
        </CardContent>
      ) : null}
    </Card>
  );
}

function NoAccessValue() {
  const { t } = useTranslation();
  return (
    <span
      className="text-muted-foreground text-base font-normal"
      title={t("dashboard.noAccessHint")}
    >
      {t("common.noAccess")}
    </span>
  );
}

function ServiceStatus() {
  const { t } = useTranslation();
  const me = useMe();
  const full = isSuperAdmin(me) && can(me, "server.manage");
  const status = useQuery({
    queryKey: ["system", "status"],
    queryFn: () => call(api.GET("/api/v1/system/status")),
    enabled: full,
    refetchInterval: 30_000,
  });
  const ready = useQuery({
    queryKey: ["ready"],
    queryFn: async () => {
      const { data, response } = await api.GET("/api/v1/ready");
      return { ok: response.ok, migrations: data?.migrations ?? null };
    },
    enabled: !full,
    refetchInterval: 30_000,
  });
  return (
    <Card data-testid="service-status">
      <CardHeader>
        <CardTitle>{t("dashboard.services")}</CardTitle>
        <CardDescription>
          {full ? t("dashboard.servicesFull") : t("dashboard.servicesBasic")}
        </CardDescription>
      </CardHeader>
      <CardContent>
        {full ? (
          status.isPending ? (
            <LoadingBlock rows={3} />
          ) : status.error ? (
            <ErrorBlock
              error={status.error}
              onRetry={() => void status.refetch()}
            />
          ) : (
            <ul className="grid gap-2 text-sm">
              {status.data.components.map((c) => (
                <li
                  key={c.name}
                  className="flex items-center justify-between gap-2"
                >
                  <span>{t(`components.${c.name}`)}</span>
                  <span className="flex items-center gap-2">
                    {c.latency_ms != null ? (
                      <span className="text-muted-foreground text-xs tabular-nums">
                        {c.latency_ms} ms
                      </span>
                    ) : null}
                    <StatusBadge status={c.status} />
                  </span>
                </li>
              ))}
            </ul>
          )
        ) : ready.isPending ? (
          <LoadingBlock rows={2} />
        ) : (
          <ul className="grid gap-2 text-sm">
            <li className="flex items-center justify-between">
              <span>{t("components.api")}</span>
              <StatusBadge status="ok" />
            </li>
            <li className="flex items-center justify-between">
              <span>{t("components.database")}</span>
              <StatusBadge status={ready.data?.ok ? "ok" : "down"} />
            </li>
          </ul>
        )}
      </CardContent>
    </Card>
  );
}

function RecentActions({ orgId }: { orgId: string | null }) {
  const { t, i18n } = useTranslation();
  const me = useMe();
  const serverWide = isSuperAdmin(me) && !orgId;
  const allowed = can(me, "audit.view");
  const recent = useQuery({
    queryKey: ["audit", "recent", orgId],
    queryFn: () =>
      serverWide
        ? call(
            api.GET("/api/v1/audit", { params: { query: { per_page: 10 } } }),
          )
        : call(
            api.GET("/api/v1/orgs/{org_id}/audit", {
              params: {
                path: { org_id: orgId ?? "" },
                query: { per_page: 10 },
              },
            }),
          ),
    enabled: allowed && (serverWide || Boolean(orgId)),
  });
  return (
    <Card className="lg:col-span-2" data-testid="recent-actions">
      <CardHeader>
        <CardTitle>{t("dashboard.recentActions")}</CardTitle>
        {allowed ? (
          <CardDescription>
            <Link to="/audit" className="underline underline-offset-4">
              {t("dashboard.openAudit")}
            </Link>
          </CardDescription>
        ) : null}
      </CardHeader>
      <CardContent>
        {!allowed ? (
          <NoAccess />
        ) : recent.isPending ? (
          <LoadingBlock rows={4} />
        ) : recent.error ? (
          <ErrorBlock error={recent.error} />
        ) : recent.data.items.length === 0 ? (
          <p className="text-muted-foreground text-sm">
            {t("dashboard.noActions")}
          </p>
        ) : (
          <ul className="divide-y text-sm">
            {recent.data.items.map((entry) => (
              <li
                key={entry.id}
                className="flex flex-wrap items-center gap-x-3 gap-y-1 py-2"
              >
                <span
                  className="text-muted-foreground w-36 shrink-0 text-xs"
                  title={formatDateTime(entry.at, i18n.language)}
                >
                  {formatRelative(entry.at, i18n.language)}
                </span>
                <code className="text-xs">{entry.action}</code>
                <span className="text-muted-foreground min-w-0 truncate">
                  {entry.actor_label}
                </span>
                <Badge
                  className="ml-auto"
                  variant={
                    entry.result === "success"
                      ? "success"
                      : entry.result === "denied"
                        ? "warning"
                        : "destructive"
                  }
                >
                  {t(`audit.results.${entry.result}`)}
                </Badge>
              </li>
            ))}
          </ul>
        )}
      </CardContent>
    </Card>
  );
}

function Stats({ data }: { data: Schemas["Dashboard"] }) {
  const { t, i18n } = useTranslation();
  const n = (value: number) => formatNumber(value, i18n.language);
  const storage = data.storage;
  const backups = data.backups;
  const percent =
    storage?.limit_bytes != null && storage.limit_bytes > 0
      ? (storage.profile_bytes / storage.limit_bytes) * 100
      : null;
  return (
    <div className="grid gap-4 sm:grid-cols-2 xl:grid-cols-4">
      {data.scope === "server" ? (
        <Stat
          testId="stat-organizations"
          title={t("dashboard.organizations")}
          value={
            data.organizations != null ? (
              n(data.organizations)
            ) : (
              <NoAccessValue />
            )
          }
        />
      ) : null}
      <Stat
        testId="stat-users"
        title={t("dashboard.users")}
        value={data.users ? n(data.users.total) : <NoAccessValue />}
        hint={
          data.users
            ? t("dashboard.usersEnabled", { n: data.users.enabled })
            : undefined
        }
      />
      <Stat
        testId="stat-active-users"
        title={t("dashboard.activeUsers")}
        value={data.users ? n(data.users.active_24h) : <NoAccessValue />}
        hint={t("dashboard.activeUsersHint")}
      />
      <Stat
        testId="stat-profiles"
        title={t("dashboard.profiles")}
        value={data.profiles ? n(data.profiles.total) : <NoAccessValue />}
      />
      <Stat
        testId="stat-running"
        title={t("dashboard.runningProfiles")}
        value={data.profiles ? n(data.profiles.running) : <NoAccessValue />}
      />
      <Stat
        testId="stat-devices"
        title={t("dashboard.connectedDevices")}
        value={data.devices ? n(data.devices.connected) : <NoAccessValue />}
        hint={
          data.devices
            ? t("dashboard.devicesHint", {
                registered: data.devices.registered,
                minutes: Math.round(data.devices.connected_window_secs / 60),
              })
            : undefined
        }
      />
      <Stat
        testId="stat-storage"
        title={t("dashboard.storage")}
        value={
          storage ? (
            formatBytes(storage.profile_bytes, i18n.language)
          ) : (
            <NoAccessValue />
          )
        }
        hint={
          storage ? (
            <div className="grid gap-1.5">
              <span>
                {storage.limit_bytes != null
                  ? t("dashboard.storageLimit", {
                      limit: formatBytes(storage.limit_bytes, i18n.language),
                    })
                  : data.scope === "org"
                    ? t("dashboard.storageNoLimit")
                    : t("dashboard.storageServer")}
              </span>
              {percent != null ? (
                <Progress value={percent} label={t("dashboard.storage")} />
              ) : null}
              {backups ? (
                <span>
                  {t("dashboard.backupBytes", {
                    size: formatBytes(backups.total_bytes, i18n.language),
                  })}
                </span>
              ) : null}
            </div>
          ) : undefined
        }
      />
      <Stat
        testId="stat-sync-errors"
        title={t("dashboard.syncErrors")}
        value={data.sync ? n(data.sync.token_errors_24h) : <NoAccessValue />}
        hint={
          data.sync ? (
            <div className="grid gap-0.5">
              {!data.sync.tokens_enabled ? (
                <span>{t("dashboard.syncDisabled")}</span>
              ) : null}
              <span>
                {t("dashboard.syncIssued", { n: data.sync.tokens_issued_24h })}
              </span>
              <span>
                {t("dashboard.syncReport", {
                  when: data.sync.last_usage_report_at
                    ? formatRelative(
                        data.sync.last_usage_report_at,
                        i18n.language,
                      )
                    : t("common.never"),
                })}
              </span>
            </div>
          ) : undefined
        }
      />
      <Stat
        testId="stat-backups"
        title={t("dashboard.backups")}
        value={
          backups ? (
            backups.error ? (
              <StatusBadge status="down" />
            ) : backups.latest_at ? (
              formatRelative(backups.latest_at, i18n.language)
            ) : (
              <span className="text-warning text-base">
                {t("dashboard.noBackups")}
              </span>
            )
          ) : (
            <NoAccessValue />
          )
        }
        hint={
          backups
            ? backups.error
              ? backups.error
              : t("dashboard.backupCount", {
                  n: backups.count,
                  size: formatBytes(
                    backups.latest_size_bytes ?? 0,
                    i18n.language,
                  ),
                })
            : undefined
        }
      />
      <Stat
        testId="stat-tasks"
        title={t("dashboard.tasks")}
        value={data.tasks ? n(data.tasks.running) : <NoAccessValue />}
        hint={
          data.tasks
            ? t("dashboard.tasksHint", {
                failed: data.tasks.failed_24h,
                expired: data.tasks.expired_24h,
              })
            : undefined
        }
      />
    </div>
  );
}

export function DashboardPage() {
  const { t, i18n } = useTranslation();
  const { orgId, org } = useOrg();
  const dashboard = useQuery({
    queryKey: ["dashboard", orgId],
    queryFn: () =>
      call(
        api.GET("/api/v1/dashboard", {
          params: { query: { org_id: orgId ?? undefined } },
        }),
      ),
    refetchInterval: 30_000,
  });
  return (
    <>
      <PageHeader
        title={t("nav.dashboard")}
        description={
          dashboard.data?.scope === "server"
            ? t("dashboard.scopeServer")
            : t("dashboard.scopeOrg", { name: org?.name ?? "" })
        }
        actions={
          dashboard.data ? (
            <span className="text-muted-foreground text-xs">
              {t("dashboard.updated", {
                when: formatDateTime(
                  dashboard.data.generated_at,
                  i18n.language,
                ),
              })}
            </span>
          ) : null
        }
      />
      {dashboard.isPending ? (
        <LoadingBlock rows={6} />
      ) : dashboard.error ? (
        <ErrorBlock
          error={dashboard.error}
          onRetry={() => void dashboard.refetch()}
        />
      ) : (
        <div className="grid gap-6">
          <Stats data={dashboard.data} />
          <div className="grid gap-4 lg:grid-cols-3">
            <ServiceStatus />
            <RecentActions orgId={orgId} />
          </div>
        </div>
      )}
    </>
  );
}
