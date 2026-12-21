import { keepPreviousData, useQuery } from "@tanstack/react-query";
import { Pencil, Plus, Trash2 } from "lucide-react";
import { useMemo, useState } from "react";
import { useTranslation } from "react-i18next";
import { api, call, type Schemas } from "@/api/client";
import { useMe } from "@/auth/auth";
import { useOrg } from "@/auth/org";
import { ConfirmDialog } from "@/components/confirm-dialog";
import {
  type Columns,
  columnHelper,
  DataTable,
  Pagination,
} from "@/components/data-table";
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
import { useZodForm } from "@/hooks/use-form";
import { useApiMutation } from "@/hooks/use-mutation-toast";
import { formatDateTime } from "@/lib/format";
import {
  canCreateOrganization,
  canDeleteOrganization,
  canRenameOrganization,
} from "@/lib/permissions";
import {
  createOrgSchema,
  renameOrgSchema,
  toCreateOrganization,
} from "@/lib/schemas";

type Org = Schemas["Organization"];

function CreateOrgDialog({
  open,
  onOpenChange,
}: {
  open: boolean;
  onOpenChange: (o: boolean) => void;
}) {
  const { t } = useTranslation();
  const { setOrgId } = useOrg();
  const empty = {
    name: "",
    slug: "",
    ownerEmail: "",
    ownerName: "",
    ownerPassword: "",
  };
  const form = useZodForm(createOrgSchema, empty);
  const create = useApiMutation({
    mutationFn: (body: Schemas["CreateOrganization"]) =>
      call(api.POST("/api/v1/orgs", { body })),
    success: (data) => t("orgs.created", { name: data.organization.name }),
    invalidate: [["orgs"], ["dashboard"]],
    onSuccess: (data) => {
      setOrgId(data.organization.id);
      form.reset(empty);
      onOpenChange(false);
    },
  });
  return (
    <Dialog open={open} onOpenChange={onOpenChange}>
      <DialogContent closeLabel={t("common.close")}>
        <DialogHeader>
          <DialogTitle>{t("orgs.createTitle")}</DialogTitle>
          <DialogDescription>{t("orgs.createHint")}</DialogDescription>
        </DialogHeader>
        <form
          className="grid gap-4"
          noValidate
          onSubmit={form.handleSubmit((v) =>
            create.mutate(toCreateOrganization(v)),
          )}
        >
          <Field
            label={t("common.name")}
            htmlFor="org-name"
            error={form.errors.name}
          >
            <Input
              id="org-name"
              value={form.values.name}
              onChange={(e) => form.set("name", e.target.value)}
            />
          </Field>
          <Field
            label={t("orgs.slug")}
            htmlFor="org-slug"
            error={form.errors.slug}
            hint={t("orgs.slugHint")}
          >
            <Input
              id="org-slug"
              value={form.values.slug}
              onChange={(e) => form.set("slug", e.target.value)}
            />
          </Field>
          <fieldset className="grid gap-3 rounded-md border p-3">
            <legend className="px-1 text-sm font-medium">
              {t("orgs.owner")}
            </legend>
            <Field
              label={t("common.email")}
              htmlFor="owner-email"
              error={form.errors.ownerEmail}
              hint={t("orgs.ownerHint")}
            >
              <Input
                id="owner-email"
                type="email"
                value={form.values.ownerEmail}
                onChange={(e) => form.set("ownerEmail", e.target.value)}
              />
            </Field>
            <Field
              label={t("users.displayName")}
              htmlFor="owner-name"
              error={form.errors.ownerName}
            >
              <Input
                id="owner-name"
                value={form.values.ownerName}
                onChange={(e) => form.set("ownerName", e.target.value)}
              />
            </Field>
            <Field
              label={t("users.password")}
              htmlFor="owner-password"
              error={form.errors.ownerPassword}
              hint={t("users.passwordHint")}
            >
              <Input
                id="owner-password"
                type="password"
                autoComplete="new-password"
                value={form.values.ownerPassword}
                onChange={(e) => form.set("ownerPassword", e.target.value)}
              />
            </Field>
          </fieldset>
          <DialogFooter>
            <Button
              type="button"
              variant="outline"
              onClick={() => onOpenChange(false)}
            >
              {t("common.cancel")}
            </Button>
            <Button type="submit" disabled={create.isPending}>
              {t("common.create")}
            </Button>
          </DialogFooter>
        </form>
      </DialogContent>
    </Dialog>
  );
}

function RenameOrgDialog({ org, onClose }: { org: Org; onClose: () => void }) {
  const { t } = useTranslation();
  const form = useZodForm(renameOrgSchema, { name: org.name });
  const rename = useApiMutation({
    mutationFn: (name: string) =>
      call(
        api.PATCH("/api/v1/orgs/{org_id}", {
          params: { path: { org_id: org.id } },
          body: { name },
        }),
      ),
    success: t("common.saved"),
    invalidate: [["orgs"]],
    onSuccess: onClose,
  });
  return (
    <Dialog open onOpenChange={(open) => !open && onClose()}>
      <DialogContent closeLabel={t("common.close")}>
        <DialogHeader>
          <DialogTitle>{t("orgs.renameTitle")}</DialogTitle>
          <DialogDescription>{org.slug}</DialogDescription>
        </DialogHeader>
        <form
          className="grid gap-4"
          noValidate
          onSubmit={form.handleSubmit((v) => rename.mutate(v.name))}
        >
          <Field
            label={t("common.name")}
            htmlFor="rename-org"
            error={form.errors.name}
          >
            <Input
              id="rename-org"
              value={form.values.name}
              onChange={(e) => form.set("name", e.target.value)}
            />
          </Field>
          <DialogFooter>
            <Button type="button" variant="outline" onClick={onClose}>
              {t("common.cancel")}
            </Button>
            <Button type="submit" disabled={rename.isPending}>
              {t("common.save")}
            </Button>
          </DialogFooter>
        </form>
      </DialogContent>
    </Dialog>
  );
}

export function OrganizationsPage() {
  const { t, i18n } = useTranslation();
  const me = useMe();
  const { orgId, setOrgId, canSwitch } = useOrg();
  const [page, setPage] = useState(1);
  const [perPage, setPerPage] = useState(50);
  const [creating, setCreating] = useState(false);
  const [renaming, setRenaming] = useState<Org | null>(null);
  const [deleting, setDeleting] = useState<Org | null>(null);
  const orgs = useQuery({
    queryKey: ["orgs", "list", page, perPage],
    queryFn: () =>
      call(
        api.GET("/api/v1/orgs", {
          params: { query: { page, per_page: perPage } },
        }),
      ),
    placeholderData: keepPreviousData,
  });
  const remove = useApiMutation({
    mutationFn: (org: Org) =>
      call(
        api.DELETE("/api/v1/orgs/{org_id}", {
          params: { path: { org_id: org.id } },
        }),
      ),
    success: t("orgs.deleted"),
    invalidate: [["orgs"], ["dashboard"]],
    onSuccess: (_, org) => {
      if (org.id === orgId) setOrgId(null);
      setDeleting(null);
    },
  });

  const columns = useMemo<Columns<Org>>(() => {
    const col = columnHelper<Org>();
    return [
      col.accessor("name", {
        header: () => t("common.name"),
        cell: (info) => (
          <span className="flex items-center gap-2 font-medium">
            {info.getValue()}
            {info.row.original.id === orgId ? (
              <Badge variant="secondary">{t("orgs.current")}</Badge>
            ) : null}
          </span>
        ),
      }),
      col.accessor("slug", {
        header: () => t("orgs.slug"),
        cell: (info) => <code>{info.getValue()}</code>,
      }),
      col.accessor("synced_profile_count", {
        header: () => t("orgs.syncedProfiles"),
        cell: (info) =>
          info.getValue() != null ? (
            <span
              title={formatDateTime(
                info.row.original.synced_profile_count_at,
                i18n.language,
              )}
            >
              {info.getValue()}
            </span>
          ) : (
            <span className="text-muted-foreground">
              {t("orgs.notReported")}
            </span>
          ),
      }),
      col.accessor("created_at", {
        header: () => t("common.createdAt"),
        cell: (info) => formatDateTime(info.getValue(), i18n.language),
      }),
      col.display({
        id: "actions",
        header: () => <span className="sr-only">{t("common.actions")}</span>,
        cell: (info) => {
          const org = info.row.original;
          return (
            <div className="flex justify-end gap-1">
              {canSwitch && org.id !== orgId ? (
                <Button
                  size="sm"
                  variant="outline"
                  onClick={() => setOrgId(org.id)}
                >
                  {t("orgs.select")}
                </Button>
              ) : null}
              {canRenameOrganization(me) ? (
                <Button
                  size="icon"
                  variant="ghost"
                  aria-label={t("common.edit")}
                  onClick={() => setRenaming(org)}
                >
                  <Pencil />
                </Button>
              ) : null}
              {canDeleteOrganization(me) ? (
                <Button
                  size="icon"
                  variant="ghost"
                  aria-label={t("common.delete")}
                  onClick={() => setDeleting(org)}
                >
                  <Trash2 className="text-destructive" />
                </Button>
              ) : null}
            </div>
          );
        },
      }),
    ];
  }, [t, i18n.language, orgId, canSwitch, me, setOrgId]);

  return (
    <>
      <PageHeader
        title={t("nav.organizations")}
        description={t("orgs.description")}
        actions={
          canCreateOrganization(me) ? (
            <Button onClick={() => setCreating(true)}>
              <Plus /> {t("orgs.create")}
            </Button>
          ) : null
        }
      />
      {orgs.error ? (
        <ErrorBlock error={orgs.error} onRetry={() => void orgs.refetch()} />
      ) : (
        <>
          <DataTable
            label={t("nav.organizations")}
            columns={columns}
            data={orgs.data?.items ?? []}
            isLoading={orgs.isPending}
            emptyText={t("orgs.empty")}
            getRowId={(o) => o.id}
          />
          {orgs.data ? (
            <Pagination
              page={page}
              perPage={perPage}
              total={orgs.data.total}
              onPage={setPage}
              onPerPage={(n) => {
                setPerPage(n);
                setPage(1);
              }}
            />
          ) : null}
        </>
      )}
      <CreateOrgDialog open={creating} onOpenChange={setCreating} />
      {renaming ? (
        <RenameOrgDialog org={renaming} onClose={() => setRenaming(null)} />
      ) : null}
      <ConfirmDialog
        open={deleting !== null}
        onOpenChange={(open) => !open && setDeleting(null)}
        title={t("orgs.deleteTitle")}
        description={t("orgs.deleteHint", { name: deleting?.name ?? "" })}
        confirmLabel={t("common.delete")}
        confirmText={deleting?.slug}
        pending={remove.isPending}
        onConfirm={() => deleting && remove.mutate(deleting)}
      />
    </>
  );
}
