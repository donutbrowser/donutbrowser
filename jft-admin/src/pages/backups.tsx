import { useQuery } from "@tanstack/react-query";
import { DatabaseBackup, RotateCcw } from "lucide-react";
import { useMemo, useState } from "react";
import { useTranslation } from "react-i18next";
import { api, call, type Schemas } from "@/api/client";
import { useMe } from "@/auth/auth";
import { type Columns, columnHelper, DataTable } from "@/components/data-table";
import { Field } from "@/components/field";
import { PageHeader } from "@/components/page";
import { ErrorBlock } from "@/components/states";
import { Alert, AlertDescription, AlertTitle } from "@/components/ui/alert";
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
import { useZodForm } from "@/hooks/use-form";
import { useApiMutation } from "@/hooks/use-mutation-toast";
import { formatBytes, formatDateTime } from "@/lib/format";
import { can } from "@/lib/permissions";
import { restoreSchema } from "@/lib/schemas";

type Backup = Schemas["BackupManifest"];

function RestoreDialog({
  backup,
  onClose,
}: {
  backup: Backup;
  onClose: () => void;
}) {
  const { t, i18n } = useTranslation();
  const form = useZodForm(restoreSchema(backup.id), { confirm: "" });
  const restore = useApiMutation({
    mutationFn: (_: void) =>
      call(
        api.POST("/api/v1/backups/{backup_id}/restore", {
          params: { path: { backup_id: backup.id } },
          body: { confirm: backup.id },
        }),
      ),
    success: t("backups.restored"),
    invalidate: [["backups"]],
    onSuccess: onClose,
  });
  return (
    <Dialog open onOpenChange={(open) => !open && onClose()}>
      <DialogContent closeLabel={t("common.close")}>
        <DialogHeader>
          <DialogTitle>{t("backups.restoreTitle")}</DialogTitle>
          <DialogDescription>
            {t("backups.restoreHint", {
              when: formatDateTime(backup.created_at, i18n.language),
            })}
          </DialogDescription>
        </DialogHeader>
        <Alert variant="destructive">
          <RotateCcw />
          <AlertTitle>{t("backups.restoreWarningTitle")}</AlertTitle>
          <AlertDescription>{t("backups.restoreWarning")}</AlertDescription>
        </Alert>
        <form
          className="grid gap-4"
          noValidate
          onSubmit={form.handleSubmit(() => restore.mutate())}
        >
          <Field
            label={t("backups.typeId", { id: backup.id })}
            htmlFor="restore-confirm"
            error={form.errors.confirm}
          >
            <Input
              id="restore-confirm"
              autoComplete="off"
              value={form.values.confirm}
              onChange={(e) => form.set("confirm", e.target.value)}
            />
          </Field>
          <DialogFooter>
            <Button type="button" variant="outline" onClick={onClose}>
              {t("common.cancel")}
            </Button>
            <Button
              type="submit"
              variant="destructive"
              disabled={restore.isPending}
            >
              {t("backups.restore")}
            </Button>
          </DialogFooter>
        </form>
      </DialogContent>
    </Dialog>
  );
}

export function BackupsPage() {
  const { t, i18n } = useTranslation();
  const me = useMe();
  const [restoring, setRestoring] = useState<Backup | null>(null);
  const backups = useQuery({
    queryKey: ["backups"],
    queryFn: () => call(api.GET("/api/v1/backups")),
  });
  const create = useApiMutation({
    mutationFn: (_: void) => call(api.POST("/api/v1/backups")),
    success: (b) =>
      t("backups.created", { size: formatBytes(b.size_bytes, i18n.language) }),
    invalidate: [["backups"], ["dashboard"]],
  });
  const columns = useMemo<Columns<Backup>>(() => {
    const col = columnHelper<Backup>();
    return [
      col.accessor("created_at", {
        header: () => t("common.createdAt"),
        cell: (info) => formatDateTime(info.getValue(), i18n.language),
      }),
      col.accessor("size_bytes", {
        header: () => t("backups.size"),
        cell: (info) => formatBytes(info.getValue(), i18n.language),
      }),
      col.accessor("created_by", {
        header: () => t("backups.createdBy"),
        cell: (info) => info.getValue() ?? "—",
      }),
      col.accessor("sha256", {
        header: () => "SHA-256",
        cell: (info) => (
          <code className="text-xs" title={info.getValue()}>
            {info.getValue().slice(0, 16)}…
          </code>
        ),
      }),
      col.accessor("pg_dump_version", {
        header: () => t("backups.tool"),
        cell: (info) => <span className="text-xs">{info.getValue()}</span>,
      }),
      col.display({
        id: "actions",
        header: () => <span className="sr-only">{t("common.actions")}</span>,
        cell: (info) =>
          can(me, "backups.restore") ? (
            <div className="flex justify-end">
              <Button
                size="sm"
                variant="outline"
                onClick={() => setRestoring(info.row.original)}
              >
                <RotateCcw /> {t("backups.restore")}
              </Button>
            </div>
          ) : null,
      }),
    ];
  }, [t, i18n.language, me]);
  return (
    <>
      <PageHeader
        title={t("nav.backups")}
        description={t("backups.description")}
        actions={
          <Button onClick={() => create.mutate()} disabled={create.isPending}>
            <DatabaseBackup />{" "}
            {create.isPending ? t("backups.creating") : t("backups.create")}
          </Button>
        }
      />
      {backups.error ? (
        <ErrorBlock
          error={backups.error}
          onRetry={() => void backups.refetch()}
        />
      ) : (
        <DataTable
          label={t("nav.backups")}
          columns={columns}
          data={backups.data ?? []}
          isLoading={backups.isPending}
          emptyText={t("backups.empty")}
          getRowId={(b) => b.id}
        />
      )}
      {restoring ? (
        <RestoreDialog backup={restoring} onClose={() => setRestoring(null)} />
      ) : null}
    </>
  );
}
