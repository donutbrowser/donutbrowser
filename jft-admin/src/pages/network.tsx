import { useQuery } from "@tanstack/react-query";
import { Pencil, Plus, Trash2 } from "lucide-react";
import { useMemo, useState } from "react";
import { useTranslation } from "react-i18next";
import { api, call, type Schemas } from "@/api/client";
import { useMe } from "@/auth/auth";
import { useOrg } from "@/auth/org";
import { ConfirmDialog } from "@/components/confirm-dialog";
import { type Columns, columnHelper, DataTable } from "@/components/data-table";
import { Field } from "@/components/field";
import { PageHeader } from "@/components/page";
import { ErrorBlock } from "@/components/states";
import { Badge } from "@/components/ui/badge";
import { Button } from "@/components/ui/button";
import {
  Dialog,
  DialogContent,
  DialogDescription,
  DialogFooter,
  DialogHeader,
  DialogTitle,
} from "@/components/ui/dialog";
import { Input } from "@/components/ui/input";
import { Label } from "@/components/ui/label";
import { NativeSelect } from "@/components/ui/native-select";
import { Switch } from "@/components/ui/switch";
import { Textarea } from "@/components/ui/textarea";
import { useZodForm } from "@/hooks/use-form";
import { useApiMutation } from "@/hooks/use-mutation-toast";
import { formatDateTime } from "@/lib/format";
import { can } from "@/lib/permissions";
import { NETWORK_KINDS, networkSchema, toNetworkInput } from "@/lib/schemas";

type Connection = Schemas["NetworkConnection"];

function ConnectionDialog({
  orgId,
  connection,
  onClose,
}: {
  orgId: string;
  connection: Connection | null;
  onClose: () => void;
}) {
  const { t } = useTranslation();
  const form = useZodForm(networkSchema, {
    name: connection?.name ?? "",
    kind: (connection?.kind as (typeof NETWORK_KINDS)[number]) ?? "socks5",
    host: connection?.host ?? "",
    port: connection?.port != null ? String(connection.port) : "",
    username: connection?.username ?? "",
    hasCredentials: connection?.has_credentials ?? false,
    notes: connection?.notes ?? "",
  });
  const save = useApiMutation({
    mutationFn: (body: Schemas["NetworkConnectionInput"]) =>
      connection
        ? call(
            api.PATCH(
              "/api/v1/orgs/{org_id}/network-connections/{connection_id}",
              {
                params: {
                  path: { org_id: orgId, connection_id: connection.id },
                },
                body,
              },
            ),
          )
        : call(
            api.POST("/api/v1/orgs/{org_id}/network-connections", {
              params: { path: { org_id: orgId } },
              body,
            }),
          ),
    success: t("common.saved"),
    invalidate: [["network", orgId]],
    onSuccess: onClose,
  });
  return (
    <Dialog open onOpenChange={(open) => !open && onClose()}>
      <DialogContent closeLabel={t("common.close")}>
        <DialogHeader>
          <DialogTitle>
            {connection ? t("network.editTitle") : t("network.createTitle")}
          </DialogTitle>
          <DialogDescription>{t("network.noSecrets")}</DialogDescription>
        </DialogHeader>
        <form
          className="grid gap-4"
          noValidate
          onSubmit={form.handleSubmit((v) => save.mutate(toNetworkInput(v)))}
        >
          <Field
            label={t("common.name")}
            htmlFor="net-name"
            error={form.errors.name}
          >
            <Input
              id="net-name"
              value={form.values.name}
              onChange={(e) => form.set("name", e.target.value)}
            />
          </Field>
          <div className="grid grid-cols-2 gap-3">
            <Field
              label={t("network.kind")}
              htmlFor="net-kind"
              error={form.errors.kind}
            >
              <NativeSelect
                id="net-kind"
                value={form.values.kind}
                onChange={(e) =>
                  form.set(
                    "kind",
                    e.target.value as (typeof NETWORK_KINDS)[number],
                  )
                }
              >
                {NETWORK_KINDS.map((k) => (
                  <option key={k} value={k}>
                    {k}
                  </option>
                ))}
              </NativeSelect>
            </Field>
            <Field
              label={t("network.port")}
              htmlFor="net-port"
              error={form.errors.port}
            >
              <Input
                id="net-port"
                inputMode="numeric"
                value={form.values.port}
                onChange={(e) => form.set("port", e.target.value)}
              />
            </Field>
          </div>
          <Field
            label={t("network.host")}
            htmlFor="net-host"
            error={form.errors.host}
          >
            <Input
              id="net-host"
              value={form.values.host}
              onChange={(e) => form.set("host", e.target.value)}
            />
          </Field>
          <Field
            label={t("network.username")}
            htmlFor="net-user"
            error={form.errors.username}
          >
            <Input
              id="net-user"
              value={form.values.username}
              onChange={(e) => form.set("username", e.target.value)}
            />
          </Field>
          <div className="flex items-center justify-between gap-4">
            <Label htmlFor="net-creds">{t("network.hasCredentials")}</Label>
            <Switch
              id="net-creds"
              checked={form.values.hasCredentials}
              onCheckedChange={(c) => form.set("hasCredentials", c)}
            />
          </div>
          <Field
            label={t("profiles.notes")}
            htmlFor="net-notes"
            error={form.errors.notes}
          >
            <Textarea
              id="net-notes"
              value={form.values.notes}
              onChange={(e) => form.set("notes", e.target.value)}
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

export function NetworkPage() {
  const { t, i18n } = useTranslation();
  const me = useMe();
  const { orgId: maybeOrg } = useOrg();
  const orgId = maybeOrg ?? "";
  const manage = can(me, "network.manage");
  const [editing, setEditing] = useState<Connection | "new" | null>(null);
  const [deleting, setDeleting] = useState<Connection | null>(null);
  const [kind, setKind] = useState("");
  const connections = useQuery({
    queryKey: ["network", orgId],
    queryFn: () =>
      call(
        api.GET("/api/v1/orgs/{org_id}/network-connections", {
          params: { path: { org_id: orgId } },
        }),
      ),
  });
  const remove = useApiMutation({
    mutationFn: (c: Connection) =>
      call(
        api.DELETE(
          "/api/v1/orgs/{org_id}/network-connections/{connection_id}",
          {
            params: { path: { org_id: orgId, connection_id: c.id } },
          },
        ),
      ),
    success: t("network.deleted"),
    invalidate: [["network", orgId]],
    onSuccess: () => setDeleting(null),
  });
  const rows = useMemo(
    () => (connections.data ?? []).filter((c) => !kind || c.kind === kind),
    [connections.data, kind],
  );
  const columns = useMemo<Columns<Connection>>(() => {
    const col = columnHelper<Connection>();
    return [
      col.accessor("name", {
        header: () => t("common.name"),
        cell: (info) => <span className="font-medium">{info.getValue()}</span>,
      }),
      col.accessor("kind", {
        header: () => t("network.kind"),
        cell: (info) => <Badge variant="outline">{info.getValue()}</Badge>,
      }),
      col.display({
        id: "endpoint",
        header: () => t("network.endpoint"),
        cell: (info) => {
          const c = info.row.original;
          return c.host ? (
            <code>{c.port ? `${c.host}:${c.port}` : c.host}</code>
          ) : (
            "—"
          );
        },
      }),
      col.accessor("username", {
        header: () => t("network.username"),
        cell: (info) => info.getValue() ?? "—",
      }),
      col.accessor("has_credentials", {
        header: () => t("network.credentials"),
        cell: (info) =>
          info.getValue() ? t("network.credentialsOnDevice") : t("common.no"),
      }),
      col.accessor("updated_at", {
        header: () => t("common.updatedAt"),
        cell: (info) => formatDateTime(info.getValue(), i18n.language),
      }),
      col.display({
        id: "actions",
        header: () => <span className="sr-only">{t("common.actions")}</span>,
        cell: (info) =>
          manage ? (
            <div className="flex justify-end gap-1">
              <Button
                size="icon"
                variant="ghost"
                aria-label={t("common.edit")}
                onClick={() => setEditing(info.row.original)}
              >
                <Pencil />
              </Button>
              <Button
                size="icon"
                variant="ghost"
                aria-label={t("common.delete")}
                onClick={() => setDeleting(info.row.original)}
              >
                <Trash2 className="text-destructive" />
              </Button>
            </div>
          ) : null,
      }),
    ];
  }, [t, i18n.language, manage]);

  return (
    <>
      <PageHeader
        title={t("nav.network")}
        description={t("network.description")}
        actions={
          manage ? (
            <Button onClick={() => setEditing("new")}>
              <Plus /> {t("network.create")}
            </Button>
          ) : null
        }
      />
      <div className="mb-3 w-44">
        <NativeSelect
          aria-label={t("network.kind")}
          value={kind}
          onChange={(e) => setKind(e.target.value)}
        >
          <option value="">{t("network.allKinds")}</option>
          {NETWORK_KINDS.map((k) => (
            <option key={k} value={k}>
              {k}
            </option>
          ))}
        </NativeSelect>
      </div>
      {connections.error ? (
        <ErrorBlock
          error={connections.error}
          onRetry={() => void connections.refetch()}
        />
      ) : (
        <DataTable
          label={t("nav.network")}
          columns={columns}
          data={rows}
          isLoading={connections.isPending}
          emptyText={t("network.empty")}
          getRowId={(c) => c.id}
        />
      )}
      {editing ? (
        <ConnectionDialog
          orgId={orgId}
          connection={editing === "new" ? null : editing}
          onClose={() => setEditing(null)}
        />
      ) : null}
      <ConfirmDialog
        open={deleting !== null}
        onOpenChange={(open) => !open && setDeleting(null)}
        title={t("network.deleteTitle")}
        description={t("network.deleteHint", { name: deleting?.name ?? "" })}
        confirmLabel={t("common.delete")}
        pending={remove.isPending}
        onConfirm={() => deleting && remove.mutate(deleting)}
      />
    </>
  );
}
