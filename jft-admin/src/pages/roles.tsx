import { Pencil, Plus, Trash2 } from "lucide-react";
import { useMemo, useState } from "react";
import { useTranslation } from "react-i18next";
import { api, call, type Schemas } from "@/api/client";
import { useMe } from "@/auth/auth";
import { useOrg } from "@/auth/org";
import { ConfirmDialog } from "@/components/confirm-dialog";
import { type Columns, columnHelper, DataTable } from "@/components/data-table";
import { Field } from "@/components/field";
import { roleLabel } from "@/components/layout/role-label";
import { PageHeader } from "@/components/page";
import {
  PermissionBadges,
  permissionLabelKey,
} from "@/components/permission-list";
import { ErrorBlock } from "@/components/states";
import { Button } from "@/components/ui/button";
import {
  Card,
  CardContent,
  CardDescription,
  CardHeader,
  CardTitle,
} from "@/components/ui/card";
import { Checkbox } from "@/components/ui/checkbox";
import {
  Dialog,
  DialogContent,
  DialogDescription,
  DialogFooter,
  DialogHeader,
  DialogTitle,
} from "@/components/ui/dialog";
import { Input } from "@/components/ui/input";
import { Textarea } from "@/components/ui/textarea";
import { useZodForm } from "@/hooks/use-form";
import { useApiMutation } from "@/hooks/use-mutation-toast";
import { useBuiltinRoles, useCustomRoles } from "@/hooks/use-org-data";
import { formatDateTime } from "@/lib/format";
import { can, canAssign, grantablePermissions } from "@/lib/permissions";
import { roleSchema } from "@/lib/schemas";

type CustomRole = Schemas["CustomRole"];
type BuiltinRole = Schemas["RoleInfo"];

function RoleDialog({
  orgId,
  role,
  onClose,
}: {
  orgId: string;
  role: CustomRole | null;
  onClose: () => void;
}) {
  const { t } = useTranslation();
  const me = useMe();
  const grantable = grantablePermissions(me);
  const form = useZodForm(roleSchema, {
    name: role?.name ?? "",
    description: role?.description ?? "",
    permissions: role?.permissions ?? [],
  });
  const save = useApiMutation({
    mutationFn: (body: Schemas["RoleInput"]) =>
      role
        ? call(
            api.PATCH("/api/v1/orgs/{org_id}/roles/{role_id}", {
              params: { path: { org_id: orgId, role_id: role.id } },
              body,
            }),
          )
        : call(
            api.POST("/api/v1/orgs/{org_id}/roles", {
              params: { path: { org_id: orgId } },
              body,
            }),
          ),
    success: t("common.saved"),
    invalidate: [["roles", "custom", orgId]],
    onSuccess: onClose,
  });
  const toggle = (p: string, on: boolean) =>
    form.set(
      "permissions",
      on
        ? [...form.values.permissions, p]
        : form.values.permissions.filter((x) => x !== p),
    );
  return (
    <Dialog open onOpenChange={(open) => !open && onClose()}>
      <DialogContent closeLabel={t("common.close")} className="sm:max-w-2xl">
        <DialogHeader>
          <DialogTitle>
            {role ? t("rolesPage.editTitle") : t("rolesPage.createTitle")}
          </DialogTitle>
          <DialogDescription>{t("rolesPage.grantHint")}</DialogDescription>
        </DialogHeader>
        <form
          className="grid gap-4"
          noValidate
          onSubmit={form.handleSubmit((v) =>
            save.mutate({
              name: v.name,
              description: v.description,
              permissions: v.permissions,
            }),
          )}
        >
          <Field
            label={t("common.name")}
            htmlFor="role-name"
            error={form.errors.name}
          >
            <Input
              id="role-name"
              value={form.values.name}
              onChange={(e) => form.set("name", e.target.value)}
            />
          </Field>
          <Field
            label={t("common.description")}
            htmlFor="role-description"
            error={form.errors.description}
          >
            <Textarea
              id="role-description"
              value={form.values.description}
              onChange={(e) => form.set("description", e.target.value)}
            />
          </Field>
          <fieldset className="grid gap-2 sm:grid-cols-2">
            <legend className="mb-2 text-sm font-medium">
              {t("rolesPage.permissions")}
            </legend>
            {grantable.map((p) => {
              const key = permissionLabelKey(p);
              return (
                <div key={p} className="flex items-center gap-2 text-sm">
                  <Checkbox
                    id={`perm-${p}`}
                    checked={form.values.permissions.includes(p)}
                    onChange={(e) => toggle(p, e.target.checked)}
                  />
                  <label htmlFor={`perm-${p}`}>{key ? t(key) : p}</label>
                  <code className="text-muted-foreground text-xs">{p}</code>
                </div>
              );
            })}
          </fieldset>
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

export function RolesPage() {
  const { t, i18n } = useTranslation();
  const me = useMe();
  const { orgId: maybeOrg } = useOrg();
  const orgId = maybeOrg ?? "";
  const manage = can(me, "roles.manage");
  const builtin = useBuiltinRoles();
  const custom = useCustomRoles(orgId);
  const [editing, setEditing] = useState<CustomRole | "new" | null>(null);
  const [deleting, setDeleting] = useState<CustomRole | null>(null);
  const remove = useApiMutation({
    mutationFn: (role: CustomRole) =>
      call(
        api.DELETE("/api/v1/orgs/{org_id}/roles/{role_id}", {
          params: { path: { org_id: orgId, role_id: role.id } },
        }),
      ),
    success: t("rolesPage.deleted"),
    invalidate: [["roles", "custom", orgId]],
    onSuccess: () => setDeleting(null),
  });

  const builtinColumns = useMemo<Columns<BuiltinRole>>(() => {
    const col = columnHelper<BuiltinRole>();
    return [
      col.accessor("key", {
        header: () => t("common.name"),
        cell: (info) => (
          <div className="grid">
            <span className="font-medium">{roleLabel(t, info.getValue())}</span>
            <code className="text-muted-foreground text-xs">
              {info.getValue()}
            </code>
          </div>
        ),
      }),
      col.accessor("permissions", {
        header: () => t("rolesPage.permissions"),
        cell: (info) => <PermissionBadges permissions={info.getValue()} />,
      }),
    ];
  }, [t]);

  const customColumns = useMemo<Columns<CustomRole>>(() => {
    const col = columnHelper<CustomRole>();
    return [
      col.accessor("name", {
        header: () => t("common.name"),
        cell: (info) => (
          <div className="grid">
            <span className="font-medium">{info.getValue()}</span>
            {info.row.original.description ? (
              <span className="text-muted-foreground text-xs">
                {info.row.original.description}
              </span>
            ) : null}
          </div>
        ),
      }),
      col.accessor("permissions", {
        header: () => t("rolesPage.permissions"),
        cell: (info) => <PermissionBadges permissions={info.getValue()} />,
      }),
      col.accessor("updated_at", {
        header: () => t("common.updatedAt"),
        cell: (info) => formatDateTime(info.getValue(), i18n.language),
      }),
      col.display({
        id: "actions",
        header: () => <span className="sr-only">{t("common.actions")}</span>,
        cell: (info) =>
          manage && canAssign(me, info.row.original.permissions) ? (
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
  }, [t, i18n.language, manage, me]);

  return (
    <>
      <PageHeader
        title={t("nav.roles")}
        description={t("rolesPage.description")}
        actions={
          manage ? (
            <Button onClick={() => setEditing("new")}>
              <Plus /> {t("rolesPage.create")}
            </Button>
          ) : null
        }
      />
      <div className="grid gap-6">
        <Card>
          <CardHeader>
            <CardTitle>{t("rolesPage.custom")}</CardTitle>
            <CardDescription>{t("rolesPage.customHint")}</CardDescription>
          </CardHeader>
          <CardContent>
            {custom.error ? (
              <ErrorBlock error={custom.error} />
            ) : (
              <DataTable
                label={t("rolesPage.custom")}
                columns={customColumns}
                data={custom.data ?? []}
                isLoading={custom.isPending}
                emptyText={t("rolesPage.noCustom")}
                getRowId={(r) => r.id}
              />
            )}
          </CardContent>
        </Card>
        <Card>
          <CardHeader>
            <CardTitle>{t("rolesPage.builtin")}</CardTitle>
            <CardDescription>{t("rolesPage.builtinHint")}</CardDescription>
          </CardHeader>
          <CardContent>
            {builtin.error ? (
              <ErrorBlock error={builtin.error} />
            ) : (
              <DataTable
                label={t("rolesPage.builtin")}
                columns={builtinColumns}
                data={builtin.data ?? []}
                isLoading={builtin.isPending}
                emptyText={t("common.none")}
                getRowId={(r) => r.key}
              />
            )}
          </CardContent>
        </Card>
      </div>
      {editing ? (
        <RoleDialog
          orgId={orgId}
          role={editing === "new" ? null : editing}
          onClose={() => setEditing(null)}
        />
      ) : null}
      <ConfirmDialog
        open={deleting !== null}
        onOpenChange={(open) => !open && setDeleting(null)}
        title={t("rolesPage.deleteTitle")}
        description={t("rolesPage.deleteHint", { name: deleting?.name ?? "" })}
        confirmLabel={t("common.delete")}
        pending={remove.isPending}
        onConfirm={() => deleting && remove.mutate(deleting)}
      />
    </>
  );
}
