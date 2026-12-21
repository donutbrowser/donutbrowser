import { Ban } from "lucide-react";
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
import { useApiMutation } from "@/hooks/use-mutation-toast";
import { useAllUsers, useDevices } from "@/hooks/use-org-data";
import { formatDateTime, formatRelative } from "@/lib/format";
import { can, canAny } from "@/lib/permissions";

type Device = Schemas["Device"];

/** The server counts a device as connected when it was seen this recently (dashboard). */
const CONNECTED_WINDOW_MS = 15 * 60 * 1000;

export function DevicesPage() {
  const { t, i18n } = useTranslation();
  const me = useMe();
  const { orgId: maybeOrg } = useOrg();
  const orgId = maybeOrg ?? "";
  const manage = can(me, "users.manage");
  const [includeRevoked, setIncludeRevoked] = useState(false);
  const [revoking, setRevoking] = useState<Device | null>(null);
  const devices = useDevices(orgId, includeRevoked);
  const users = useAllUsers(orgId, canAny(me, ["users.manage", "audit.view"]));
  const emailOf = useMemo(() => {
    const map = new Map((users.data?.items ?? []).map((u) => [u.id, u.email]));
    return (id: string) =>
      id === me.id ? me.email : (map.get(id) ?? id.slice(0, 8));
  }, [users.data, me]);
  const revoke = useApiMutation({
    mutationFn: (device: Device) =>
      call(
        api.DELETE("/api/v1/orgs/{org_id}/devices/{device_id}", {
          params: { path: { org_id: orgId, device_id: device.id } },
        }),
      ),
    success: t("devices.revoked"),
    invalidate: [["devices", orgId], ["dashboard"]],
    onSuccess: () => setRevoking(null),
  });

  const columns = useMemo<Columns<Device>>(() => {
    const col = columnHelper<Device>();
    return [
      col.accessor("name", {
        header: () => t("common.name"),
        cell: (info) => <span className="font-medium">{info.getValue()}</span>,
      }),
      col.accessor("user_id", {
        header: () => t("devices.owner"),
        cell: (info) => emailOf(info.getValue()),
      }),
      col.accessor("platform", {
        header: () => t("devices.platform"),
        cell: (info) => info.getValue() || "—",
      }),
      col.accessor("app_version", {
        header: () => t("devices.appVersion"),
        cell: (info) => info.getValue() || "—",
      }),
      col.accessor("last_seen_at", {
        header: () => t("devices.lastSeen"),
        cell: (info) => {
          const d = info.row.original;
          if (d.revoked_at)
            return (
              <Badge variant="secondary">{t("devices.revokedBadge")}</Badge>
            );
          const seen = d.last_seen_at ? new Date(d.last_seen_at).getTime() : 0;
          const connected = Date.now() - seen < CONNECTED_WINDOW_MS;
          return (
            <span
              className="flex items-center gap-2"
              title={formatDateTime(d.last_seen_at, i18n.language)}
            >
              {connected ? (
                <Badge variant="success">{t("devices.connected")}</Badge>
              ) : null}
              {d.last_seen_at
                ? formatRelative(d.last_seen_at, i18n.language)
                : t("common.never")}
            </span>
          );
        },
      }),
      col.accessor("last_ip", {
        header: () => t("devices.lastIp"),
        cell: (info) => info.getValue() ?? "—",
      }),
      col.accessor("created_at", {
        header: () => t("common.createdAt"),
        cell: (info) => formatDateTime(info.getValue(), i18n.language),
      }),
      col.display({
        id: "actions",
        header: () => <span className="sr-only">{t("common.actions")}</span>,
        cell: (info) => {
          const d = info.row.original;
          if (d.revoked_at || !(manage || d.user_id === me.id)) return null;
          return (
            <div className="flex justify-end">
              <Button
                size="sm"
                variant="outline"
                onClick={() => setRevoking(d)}
              >
                <Ban /> {t("devices.revoke")}
              </Button>
            </div>
          );
        },
      }),
    ];
  }, [t, i18n.language, emailOf, manage, me.id]);

  return (
    <>
      <PageHeader
        title={t("nav.devices")}
        description={manage ? t("devices.description") : t("devices.own")}
      />
      <div className="mb-3 flex items-center gap-2">
        <Switch
          id="include-revoked"
          checked={includeRevoked}
          onCheckedChange={setIncludeRevoked}
        />
        <Label htmlFor="include-revoked">{t("devices.includeRevoked")}</Label>
      </div>
      {devices.error ? (
        <ErrorBlock
          error={devices.error}
          onRetry={() => void devices.refetch()}
        />
      ) : (
        <DataTable
          label={t("nav.devices")}
          columns={columns}
          data={devices.data ?? []}
          isLoading={devices.isPending}
          emptyText={t("devices.empty")}
          getRowId={(d) => d.id}
        />
      )}
      <ConfirmDialog
        open={revoking !== null}
        onOpenChange={(open) => !open && setRevoking(null)}
        title={t("devices.revokeTitle")}
        description={t("devices.revokeHint", { name: revoking?.name ?? "" })}
        confirmLabel={t("devices.revoke")}
        pending={revoke.isPending}
        onConfirm={() => revoking && revoke.mutate(revoking)}
      />
    </>
  );
}
