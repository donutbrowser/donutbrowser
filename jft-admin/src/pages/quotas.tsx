import { useQuery } from "@tanstack/react-query";
import { Pencil, Plus, Trash2, X } from "lucide-react";
import { useMemo, useState } from "react";
import { useTranslation } from "react-i18next";
import { api, call, type Schemas } from "@/api/client";
import { useMe } from "@/auth/auth";
import { useOrg } from "@/auth/org";
import { type Columns, columnHelper, DataTable } from "@/components/data-table";
import { Field } from "@/components/field";
import { PageHeader } from "@/components/page";
import { ErrorBlock, NotAvailable } from "@/components/states";
import { Button } from "@/components/ui/button";
import {
  Card,
  CardContent,
  CardDescription,
  CardHeader,
  CardTitle,
} from "@/components/ui/card";
import {
  Dialog,
  DialogContent,
  DialogDescription,
  DialogFooter,
  DialogHeader,
  DialogTitle,
} from "@/components/ui/dialog";
import { Input } from "@/components/ui/input";
import { NativeSelect } from "@/components/ui/native-select";
import { Progress } from "@/components/ui/progress";
import { useZodForm } from "@/hooks/use-form";
import { useApiMutation } from "@/hooks/use-mutation-toast";
import { useAllUsers, useDevices, useGroups } from "@/hooks/use-org-data";
import { formatBytes, formatDateTime, formatNumber } from "@/lib/format";
import { can, canAny, canSetQuota, type QuotaScope } from "@/lib/permissions";
import {
  QUOTA_KIND_SCOPES,
  QUOTA_KINDS,
  type QuotaKind,
  quotaSchema,
  toSetQuota,
} from "@/lib/schemas";

type Quota = Schemas["Quota"];
type Usage = Schemas["UsageLine"];

/** The rate limiter counts requests in memory; the database has no usage to show. */
const USAGE_NOT_STORED: readonly QuotaKind[] = ["api_requests_per_hour"];

function formatAmount(kind: string, value: number, locale: string) {
  return kind === "storage_bytes"
    ? formatBytes(value, locale)
    : formatNumber(value, locale);
}

function QuotaDialog({
  orgId,
  initial,
  scopes,
  onClose,
}: {
  orgId: string;
  initial: {
    scope: QuotaScope;
    scopeId: string;
    kind: QuotaKind;
    limit: string;
  };
  scopes: QuotaScope[];
  onClose: () => void;
}) {
  const { t } = useTranslation();
  const me = useMe();
  const form = useZodForm(quotaSchema, initial);
  const users = useAllUsers(orgId, form.values.scope === "user");
  const groups = useGroups(
    orgId,
    form.values.scope === "group" && can(me, "profiles.view"),
  );
  const devices = useDevices(orgId);
  const targets =
    form.values.scope === "user"
      ? (users.data?.items ?? []).map((u) => ({ id: u.id, label: u.email }))
      : form.values.scope === "group"
        ? (groups.data ?? []).map((g) => ({ id: g.id, label: g.name }))
        : form.values.scope === "device"
          ? (devices.data ?? []).map((d) => ({ id: d.id, label: d.name }))
          : [];
  const kinds = QUOTA_KINDS.filter((k) =>
    QUOTA_KIND_SCOPES[k].includes(form.values.scope),
  );
  const save = useApiMutation({
    mutationFn: (body: Schemas["SetQuota"]) =>
      call(
        api.PUT("/api/v1/orgs/{org_id}/quotas", {
          params: { path: { org_id: orgId } },
          body,
        }),
      ),
    success: t("quotas.saved"),
    invalidate: [["quotas", orgId], ["usage", orgId], ["dashboard"]],
    onSuccess: onClose,
  });
  return (
    <Dialog open onOpenChange={(open) => !open && onClose()}>
      <DialogContent closeLabel={t("common.close")}>
        <DialogHeader>
          <DialogTitle>{t("quotas.setTitle")}</DialogTitle>
          <DialogDescription>{t("quotas.setHint")}</DialogDescription>
        </DialogHeader>
        <form
          className="grid gap-4"
          noValidate
          onSubmit={form.handleSubmit((v) => save.mutate(toSetQuota(v)))}
        >
          {scopes.length > 1 ? (
            <Field
              label={t("quotas.scope")}
              htmlFor="quota-scope"
              error={form.errors.scope}
            >
              <NativeSelect
                id="quota-scope"
                value={form.values.scope}
                onChange={(e) => {
                  const scope = e.target.value as QuotaScope;
                  form.setValues((v) => ({
                    ...v,
                    scope,
                    scopeId: "",
                    kind: QUOTA_KIND_SCOPES[v.kind as QuotaKind].includes(scope)
                      ? v.kind
                      : (QUOTA_KINDS.find((k) =>
                          QUOTA_KIND_SCOPES[k].includes(scope),
                        ) ?? v.kind),
                  }));
                }}
              >
                {scopes.map((s) => (
                  <option key={s} value={s}>
                    {t(`quotaScopes.${s}`)}
                  </option>
                ))}
              </NativeSelect>
            </Field>
          ) : null}
          {form.values.scope !== "org" ? (
            <Field
              label={t(`quotaScopes.${form.values.scope}`)}
              htmlFor="quota-target"
              error={form.errors.scopeId}
            >
              <NativeSelect
                id="quota-target"
                value={form.values.scopeId}
                onChange={(e) => form.set("scopeId", e.target.value)}
              >
                <option value="">{t("quotas.chooseTarget")}</option>
                {targets.map((target) => (
                  <option key={target.id} value={target.id}>
                    {target.label}
                  </option>
                ))}
              </NativeSelect>
            </Field>
          ) : null}
          <Field
            label={t("quotas.kind")}
            htmlFor="quota-kind"
            error={form.errors.kind}
          >
            <NativeSelect
              id="quota-kind"
              value={form.values.kind}
              disabled={scopes.length === 1 && form.values.scope === "org"}
              onChange={(e) => form.set("kind", e.target.value as QuotaKind)}
            >
              {kinds.map((k) => (
                <option key={k} value={k}>
                  {t(`quotaKinds.${k}`)}
                </option>
              ))}
            </NativeSelect>
          </Field>
          <Field
            label={t("quotas.limit")}
            htmlFor="quota-limit"
            error={form.errors.limit}
            hint={
              form.values.kind === "storage_bytes"
                ? t("quotas.bytesHint")
                : undefined
            }
          >
            <Input
              id="quota-limit"
              inputMode="numeric"
              value={form.values.limit}
              onChange={(e) => form.set("limit", e.target.value)}
            />
          </Field>
          <DialogFooter>
            <Button type="button" variant="outline" onClick={onClose}>
              {t("common.cancel")}
            </Button>
            <Button type="submit" disabled={save.isPending}>
              {t("common.save")}
            </Button>
          </DialogFooter>
        </form>
      </DialogContent>
    </Dialog>
  );
}

export function QuotasPage() {
  const { t, i18n } = useTranslation();
  const me = useMe();
  const { orgId: maybeOrg } = useOrg();
  const orgId = maybeOrg ?? "";
  const [dialog, setDialog] = useState<
    | (Parameters<typeof QuotaDialog>[0]["initial"] & { scopes: QuotaScope[] })
    | null
  >(null);
  const usage = useQuery({
    queryKey: ["usage", orgId],
    queryFn: () =>
      call(
        api.GET("/api/v1/orgs/{org_id}/usage", {
          params: { path: { org_id: orgId } },
        }),
      ),
  });
  const quotas = useQuery({
    queryKey: ["quotas", orgId],
    queryFn: () =>
      call(
        api.GET("/api/v1/orgs/{org_id}/quotas", {
          params: { path: { org_id: orgId } },
        }),
      ),
  });
  const users = useAllUsers(orgId, canAny(me, ["users.manage", "audit.view"]));
  const groups = useGroups(orgId, can(me, "profiles.view"));
  const devices = useDevices(orgId);
  const remove = useApiMutation({
    mutationFn: (q: Quota) =>
      call(
        api.DELETE("/api/v1/orgs/{org_id}/quotas/{quota_id}", {
          params: { path: { org_id: orgId, quota_id: q.id } },
        }),
      ),
    success: t("quotas.removed"),
    invalidate: [["quotas", orgId], ["usage", orgId], ["dashboard"]],
  });

  const subQuotas = (quotas.data ?? []).filter((q) => q.scope !== "org");
  const targetName = useMemo(() => {
    const names = new Map<string, string>();
    for (const u of users.data?.items ?? []) names.set(u.id, u.email);
    for (const g of groups.data ?? []) names.set(g.id, g.name);
    for (const d of devices.data ?? []) names.set(d.id, d.name);
    return (id: string) => names.get(id) ?? id.slice(0, 8);
  }, [users.data, groups.data, devices.data]);

  const usageColumns = useMemo<Columns<Usage>>(() => {
    const col = columnHelper<Usage>();
    return [
      col.accessor("kind", {
        header: () => t("quotas.kind"),
        cell: (info) => t(`quotaKinds.${info.getValue()}`),
      }),
      col.accessor("usage", {
        header: () => t("quotas.usage"),
        cell: (info) =>
          USAGE_NOT_STORED.includes(info.row.original.kind as QuotaKind) ? (
            <NotAvailable reason={t("quotas.rateLimiterUsage")} />
          ) : (
            formatAmount(info.row.original.kind, info.getValue(), i18n.language)
          ),
      }),
      col.accessor("limit", {
        header: () => t("quotas.orgLimit"),
        cell: (info) => {
          const line = info.row.original;
          const limit = info.getValue();
          if (limit == null)
            return (
              <span className="text-muted-foreground">
                {t("common.unlimited")}
              </span>
            );
          const measurable = !USAGE_NOT_STORED.includes(line.kind as QuotaKind);
          return (
            <div className="grid min-w-40 gap-1">
              <span data-testid={`limit-${line.kind}`}>
                {formatAmount(line.kind, limit, i18n.language)}
              </span>
              {measurable && limit > 0 ? (
                <Progress
                  value={(line.usage / limit) * 100}
                  label={t(`quotaKinds.${line.kind}`)}
                />
              ) : null}
            </div>
          );
        },
      }),
      col.display({
        id: "actions",
        header: () => <span className="sr-only">{t("common.actions")}</span>,
        cell: (info) => {
          if (!canSetQuota(me, "org")) return null;
          const line = info.row.original;
          const existing = quotas.data?.find(
            (q) => q.scope === "org" && q.kind === line.kind,
          );
          return (
            <div className="flex justify-end gap-1">
              <Button
                size="sm"
                variant="outline"
                aria-label={t("quotas.setOrgLimitFor", {
                  kind: t(`quotaKinds.${line.kind}`),
                })}
                onClick={() =>
                  setDialog({
                    scope: "org",
                    scopeId: "",
                    kind: line.kind as QuotaKind,
                    limit: line.limit != null ? String(line.limit) : "",
                    scopes: ["org"],
                  })
                }
              >
                <Pencil /> {t("quotas.setLimit")}
              </Button>
              {existing ? (
                <Button
                  size="icon"
                  variant="ghost"
                  aria-label={t("quotas.removeLimit")}
                  onClick={() => remove.mutate(existing)}
                >
                  <X />
                </Button>
              ) : null}
            </div>
          );
        },
      }),
    ];
  }, [t, i18n.language, me, quotas.data, remove]);

  const subColumns = useMemo<Columns<Quota>>(() => {
    const col = columnHelper<Quota>();
    return [
      col.accessor("scope", {
        header: () => t("quotas.scope"),
        cell: (info) => t(`quotaScopes.${info.getValue()}`),
      }),
      col.accessor("scope_id", {
        header: () => t("quotas.target"),
        cell: (info) => targetName(info.getValue()),
      }),
      col.accessor("kind", {
        header: () => t("quotas.kind"),
        cell: (info) => t(`quotaKinds.${info.getValue()}`),
      }),
      col.accessor("limit_value", {
        header: () => t("quotas.limit"),
        cell: (info) =>
          formatAmount(info.row.original.kind, info.getValue(), i18n.language),
      }),
      col.accessor("updated_at", {
        header: () => t("common.updatedAt"),
        cell: (info) => formatDateTime(info.getValue(), i18n.language),
      }),
      col.display({
        id: "actions",
        header: () => <span className="sr-only">{t("common.actions")}</span>,
        cell: (info) =>
          canSetQuota(me, "user") ? (
            <div className="flex justify-end">
              <Button
                size="icon"
                variant="ghost"
                aria-label={t("common.delete")}
                onClick={() => remove.mutate(info.row.original)}
              >
                <Trash2 className="text-destructive" />
              </Button>
            </div>
          ) : null,
      }),
    ];
  }, [t, i18n.language, me, targetName, remove]);

  return (
    <>
      <PageHeader
        title={t("nav.quotas")}
        description={t("quotas.description")}
      />
      <div className="grid gap-6">
        <Card>
          <CardHeader>
            <CardTitle>{t("quotas.orgTitle")}</CardTitle>
            <CardDescription>
              {canSetQuota(me, "org")
                ? t("quotas.orgHint")
                : t("quotas.orgReadOnly")}
            </CardDescription>
          </CardHeader>
          <CardContent>
            {usage.error ? (
              <ErrorBlock
                error={usage.error}
                onRetry={() => void usage.refetch()}
              />
            ) : (
              <DataTable
                label={t("quotas.orgTitle")}
                columns={usageColumns}
                data={usage.data ?? []}
                isLoading={usage.isPending || quotas.isPending}
                emptyText={t("common.none")}
                getRowId={(u) => u.kind}
              />
            )}
          </CardContent>
        </Card>
        <Card>
          <CardHeader>
            <CardTitle>{t("quotas.subTitle")}</CardTitle>
            <CardDescription>{t("quotas.subHint")}</CardDescription>
          </CardHeader>
          <CardContent className="grid gap-3">
            {canSetQuota(me, "user") ? (
              <div>
                <Button
                  onClick={() =>
                    setDialog({
                      scope: "user",
                      scopeId: "",
                      kind: "profiles",
                      limit: "",
                      scopes: ["user", "group", "device"],
                    })
                  }
                >
                  <Plus /> {t("quotas.addSub")}
                </Button>
              </div>
            ) : null}
            {quotas.error ? (
              <ErrorBlock error={quotas.error} />
            ) : (
              <DataTable
                label={t("quotas.subTitle")}
                columns={subColumns}
                data={subQuotas}
                isLoading={quotas.isPending}
                emptyText={t("quotas.noSub")}
                getRowId={(q) => q.id}
              />
            )}
          </CardContent>
        </Card>
      </div>
      {dialog ? (
        <QuotaDialog
          orgId={orgId}
          initial={{
            scope: dialog.scope,
            scopeId: dialog.scopeId,
            kind: dialog.kind,
            limit: dialog.limit,
          }}
          scopes={dialog.scopes}
          onClose={() => setDialog(null)}
        />
      ) : null}
    </>
  );
}
