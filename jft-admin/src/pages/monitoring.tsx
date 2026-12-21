import { useQuery } from "@tanstack/react-query";
import { type ReactNode, useMemo } from "react";
import { useTranslation } from "react-i18next";
import { api, call, type Schemas } from "@/api/client";
import { type Columns, columnHelper, DataTable } from "@/components/data-table";
import { PageHeader } from "@/components/page";
import { ErrorBlock, LoadingBlock, NotAvailable } from "@/components/states";
import { StatusBadge } from "@/components/status-badge";
import {
  Card,
  CardContent,
  CardDescription,
  CardHeader,
  CardTitle,
} from "@/components/ui/card";
import { formatDateTime, formatDuration, formatNumber } from "@/lib/format";

type Route = Schemas["RouteStats"];

function Metric({ label, value }: { label: string; value: ReactNode }) {
  return (
    <div className="grid gap-0.5">
      <span className="text-muted-foreground text-xs">{label}</span>
      <span className="text-lg font-semibold tabular-nums">{value}</span>
    </div>
  );
}

function ms(value: number | null | undefined, locale: string) {
  return value == null ? (
    <NotAvailable />
  ) : (
    `${formatNumber(Math.round(value * 10) / 10, locale)} ms`
  );
}

export function MonitoringPage() {
  const { t, i18n } = useTranslation();
  const n = (v: number) => formatNumber(v, i18n.language);
  const status = useQuery({
    queryKey: ["system", "status"],
    queryFn: () => call(api.GET("/api/v1/system/status")),
    refetchInterval: 15_000,
  });
  const metrics = useQuery({
    queryKey: ["system", "metrics"],
    queryFn: () => call(api.GET("/api/v1/system/metrics")),
    refetchInterval: 15_000,
  });
  const columns = useMemo<Columns<Route>>(() => {
    const n = (v: number) => formatNumber(v, i18n.language);
    const col = columnHelper<Route>();
    return [
      col.accessor("method", {
        header: () => t("monitoring.method"),
        cell: (info) => <code className="text-xs">{info.getValue()}</code>,
      }),
      col.accessor("route", {
        header: () => t("monitoring.route"),
        cell: (info) => <code className="text-xs">{info.getValue()}</code>,
      }),
      col.accessor("requests", {
        header: () => t("monitoring.requests"),
        cell: (info) => n(info.getValue()),
      }),
      col.accessor("client_errors", {
        header: () => "4xx",
        cell: (info) => n(info.getValue()),
      }),
      col.accessor("server_errors", {
        header: () => "5xx",
        cell: (info) => (
          <span
            className={info.getValue() > 0 ? "text-destructive" : undefined}
          >
            {n(info.getValue())}
          </span>
        ),
      }),
      col.accessor("mean_ms", {
        header: () => t("monitoring.mean"),
        cell: (info) => ms(info.getValue(), i18n.language),
      }),
    ];
  }, [t, i18n.language]);

  return (
    <>
      <PageHeader
        title={t("nav.monitoring")}
        description={t("monitoring.description")}
      />
      <div className="grid gap-6">
        <Card>
          <CardHeader>
            <CardTitle className="flex items-center gap-3">
              {t("monitoring.components")}
              {status.data ? (
                <StatusBadge status={status.data.overall} />
              ) : null}
            </CardTitle>
            <CardDescription>
              {status.data
                ? t("monitoring.version", {
                    version: status.data.version,
                    started: formatDateTime(
                      status.data.started_at,
                      i18n.language,
                    ),
                    uptime: formatDuration(
                      status.data.uptime_secs,
                      i18n.language,
                    ),
                  })
                : null}
            </CardDescription>
          </CardHeader>
          <CardContent>
            {status.isPending ? (
              <LoadingBlock />
            ) : status.error ? (
              <ErrorBlock
                error={status.error}
                onRetry={() => void status.refetch()}
              />
            ) : (
              <ul className="divide-y text-sm" data-testid="components">
                {status.data.components.map((c) => (
                  <li
                    key={c.name}
                    className="flex flex-wrap items-center gap-3 py-2"
                  >
                    <span className="w-48 font-medium">
                      {t(`components.${c.name}`)}
                    </span>
                    <StatusBadge status={c.status} />
                    {c.latency_ms != null ? (
                      <span className="text-muted-foreground text-xs tabular-nums">
                        {c.latency_ms} ms
                      </span>
                    ) : null}
                    {c.detail ? (
                      <span className="text-muted-foreground truncate text-xs">
                        {c.detail}
                      </span>
                    ) : null}
                  </li>
                ))}
              </ul>
            )}
          </CardContent>
        </Card>
        <Card>
          <CardHeader>
            <CardTitle>{t("monitoring.metrics")}</CardTitle>
            <CardDescription>{t("monitoring.metricsHint")}</CardDescription>
          </CardHeader>
          <CardContent>
            {metrics.isPending ? (
              <LoadingBlock />
            ) : metrics.error ? (
              <ErrorBlock
                error={metrics.error}
                onRetry={() => void metrics.refetch()}
              />
            ) : (
              <div className="grid gap-6">
                <div className="grid grid-cols-2 gap-4 md:grid-cols-4 xl:grid-cols-6">
                  <Metric
                    label={t("monitoring.requests")}
                    value={n(metrics.data.requests_total)}
                  />
                  <Metric
                    label={t("monitoring.clientErrors")}
                    value={n(metrics.data.client_errors_total)}
                  />
                  <Metric
                    label={t("monitoring.serverErrors")}
                    value={n(metrics.data.server_errors_total)}
                  />
                  <Metric
                    label={t("monitoring.rateLimited")}
                    value={n(metrics.data.rate_limited_total)}
                  />
                  <Metric
                    label={t("monitoring.auditFailures")}
                    value={n(metrics.data.audit_write_failures_total)}
                  />
                  <Metric
                    label={t("monitoring.sessions")}
                    value={n(metrics.data.active_sessions)}
                  />
                  <Metric
                    label={t("monitoring.runningProfiles")}
                    value={n(metrics.data.running_profiles)}
                  />
                  <Metric
                    label={t("monitoring.runningTasks")}
                    value={n(metrics.data.running_tasks)}
                  />
                  <Metric
                    label={t("monitoring.pool")}
                    value={`${metrics.data.db_pool.size - metrics.data.db_pool.idle}/${metrics.data.db_pool.max}`}
                  />
                  <Metric
                    label={t("monitoring.logins")}
                    value={t("monitoring.loginsValue", {
                      success: metrics.data.logins.success,
                      failure: metrics.data.logins.failure,
                      locked: metrics.data.logins.locked,
                    })}
                  />
                  <Metric
                    label={t("monitoring.meanLatency")}
                    value={ms(metrics.data.latency.mean_ms, i18n.language)}
                  />
                  <Metric
                    label="p95 ≤"
                    value={ms(metrics.data.latency.p95_upper_ms, i18n.language)}
                  />
                  <Metric
                    label="p99 ≤"
                    value={ms(metrics.data.latency.p99_upper_ms, i18n.language)}
                  />
                </div>
                <DataTable
                  label={t("monitoring.routes")}
                  columns={columns}
                  data={metrics.data.routes}
                  emptyText={t("common.none")}
                  getRowId={(r) => `${r.method} ${r.route}`}
                />
              </div>
            )}
          </CardContent>
        </Card>
      </div>
    </>
  );
}
