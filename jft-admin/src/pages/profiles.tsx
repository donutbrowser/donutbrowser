import { keepPreviousData, useQuery } from "@tanstack/react-query";
import type { SortingState } from "@tanstack/react-table";
import { Download, Pencil, Square, Trash2 } from "lucide-react";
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
import { NativeSelect } from "@/components/ui/native-select";
import { Textarea } from "@/components/ui/textarea";
import { useDebounced } from "@/hooks/use-debounced";
import { useApiMutation } from "@/hooks/use-mutation-toast";
import { useAllUsers, useGroups } from "@/hooks/use-org-data";
import { formatBytes, formatDateTime } from "@/lib/format";
import { can, canAny } from "@/lib/permissions";
import { splitList } from "@/lib/schemas";

type Profile = Schemas["Profile"];
const SORTABLE = new Set(["name", "created_at", "updated_at", "storage_bytes"]);

function EditProfileDialog({
  orgId,
  profile,
  onClose,
}: {
  orgId: string;
  profile: Profile;
  onClose: () => void;
}) {
  const { t } = useTranslation();
  const groups = useGroups(orgId);
  const [name, setName] = useState(profile.name);
  const [browser, setBrowser] = useState(profile.browser);
  const [group, setGroup] = useState(profile.group_id ?? "");
  const [notes, setNotes] = useState(profile.notes);
  const [tags, setTags] = useState(profile.tags.join(", "));
  const save = useApiMutation({
    mutationFn: (body: Schemas["UpdateProfile"]) =>
      call(
        api.PATCH("/api/v1/orgs/{org_id}/profiles/{profile_id}", {
          params: { path: { org_id: orgId, profile_id: profile.id } },
          body,
        }),
      ),
    success: t("common.saved"),
    invalidate: [["profiles", orgId], ["dashboard"]],
    onSuccess: onClose,
  });
  const nameError = name.trim() === "" ? "required" : undefined;
  return (
    <Dialog open onOpenChange={(open) => !open && onClose()}>
      <DialogContent closeLabel={t("common.close")}>
        <DialogHeader>
          <DialogTitle>{t("profiles.editTitle")}</DialogTitle>
          <DialogDescription>
            {profile.external_id ?? profile.id}
          </DialogDescription>
        </DialogHeader>
        <form
          className="grid gap-4"
          noValidate
          onSubmit={(e) => {
            e.preventDefault();
            if (nameError) return;
            save.mutate({
              name: name.trim(),
              browser: browser.trim(),
              group_id: group || null,
              notes,
              tags: splitList(tags),
            });
          }}
        >
          <Field
            label={t("common.name")}
            htmlFor="profile-name"
            error={nameError}
          >
            <Input
              id="profile-name"
              value={name}
              onChange={(e) => setName(e.target.value)}
            />
          </Field>
          <Field
            label={t("profiles.browser")}
            htmlFor="profile-browser"
            hint={t("profiles.browserHint")}
          >
            <Input
              id="profile-browser"
              value={browser}
              onChange={(e) => setBrowser(e.target.value)}
            />
          </Field>
          <Field label={t("profiles.group")} htmlFor="profile-group">
            <NativeSelect
              id="profile-group"
              value={group}
              onChange={(e) => setGroup(e.target.value)}
            >
              <option value="">{t("profiles.noGroup")}</option>
              {(groups.data ?? []).map((g) => (
                <option key={g.id} value={g.id}>
                  {g.name}
                </option>
              ))}
            </NativeSelect>
          </Field>
          <Field
            label={t("profiles.tags")}
            htmlFor="profile-tags"
            hint={t("profiles.tagsHint")}
          >
            <Input
              id="profile-tags"
              value={tags}
              onChange={(e) => setTags(e.target.value)}
            />
          </Field>
          <Field label={t("profiles.notes")} htmlFor="profile-notes">
            <Textarea
              id="profile-notes"
              value={notes}
              onChange={(e) => setNotes(e.target.value)}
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

function download(name: string, data: unknown) {
  const blob = new Blob([JSON.stringify(data, null, 2)], {
    type: "application/json",
  });
  const url = URL.createObjectURL(blob);
  const link = document.createElement("a");
  link.href = url;
  link.download = name;
  link.click();
  URL.revokeObjectURL(url);
}

export function ProfilesPage() {
  const { t, i18n } = useTranslation();
  const me = useMe();
  const { orgId: maybeOrg } = useOrg();
  const orgId = maybeOrg ?? "";
  const [page, setPage] = useState(1);
  const [perPage, setPerPage] = useState(50);
  const [search, setSearch] = useState("");
  const [browser, setBrowser] = useState("");
  const [group, setGroup] = useState("");
  const [running, setRunning] = useState<"" | "true" | "false">("");
  const [sorting, setSorting] = useState<SortingState>([
    { id: "created_at", desc: true },
  ]);
  const [editing, setEditing] = useState<Profile | null>(null);
  const [deleting, setDeleting] = useState<Profile | null>(null);
  const [stopping, setStopping] = useState<Profile | null>(null);
  const q = useDebounced(search.trim());
  const browserFilter = useDebounced(browser.trim());
  const groups = useGroups(orgId);
  const users = useAllUsers(orgId, canAny(me, ["users.manage", "audit.view"]));
  const sort = sorting[0];

  const profiles = useQuery({
    queryKey: [
      "profiles",
      orgId,
      page,
      perPage,
      q,
      browserFilter,
      group,
      running,
      sort?.id,
      sort?.desc,
    ],
    queryFn: () =>
      call(
        api.GET("/api/v1/orgs/{org_id}/profiles", {
          params: {
            path: { org_id: orgId },
            query: {
              page,
              per_page: perPage,
              q: q || undefined,
              browser: browserFilter || undefined,
              group_id: group && group !== "none" ? group : undefined,
              ungrouped: group === "none" ? true : undefined,
              running: running === "" ? undefined : running === "true",
              sort: sort?.id ?? "created_at",
              order: sort?.desc === false ? "asc" : "desc",
            },
          },
        }),
      ),
    placeholderData: keepPreviousData,
  });

  const groupName = useMemo(
    () => new Map((groups.data ?? []).map((g) => [g.id, g.name])),
    [groups.data],
  );
  const emailOf = useMemo(
    () => new Map((users.data?.items ?? []).map((u) => [u.id, u.email])),
    [users.data],
  );

  const invalidate = [["profiles", orgId], ["dashboard"]];
  const remove = useApiMutation({
    mutationFn: (p: Profile) =>
      call(
        api.DELETE("/api/v1/orgs/{org_id}/profiles/{profile_id}", {
          params: { path: { org_id: orgId, profile_id: p.id } },
        }),
      ),
    success: t("profiles.deleted"),
    invalidate,
    onSuccess: () => setDeleting(null),
  });
  const stop = useApiMutation({
    mutationFn: (p: Profile) =>
      call(
        api.POST("/api/v1/orgs/{org_id}/profiles/{profile_id}/stop", {
          params: { path: { org_id: orgId, profile_id: p.id } },
          body: { launch_id: null },
        }),
      ),
    success: t("profiles.stopped"),
    invalidate: [...invalidate, ["launches", orgId]],
    onSuccess: () => setStopping(null),
  });
  const exportProfile = useApiMutation({
    mutationFn: (p: Profile) =>
      call(
        api.GET("/api/v1/orgs/{org_id}/profiles/{profile_id}/export", {
          params: { path: { org_id: orgId, profile_id: p.id } },
        }),
      ),
    onSuccess: (data, p) => download(`profile-${p.id}.json`, data),
  });

  const columns = useMemo<Columns<Profile>>(() => {
    const col = columnHelper<Profile>();
    return [
      col.accessor("name", {
        header: () => t("common.name"),
        cell: (info) => (
          <div className="grid">
            <span className="font-medium">{info.getValue()}</span>
            {info.row.original.external_id ? (
              <code className="text-muted-foreground text-xs">
                {info.row.original.external_id}
              </code>
            ) : null}
          </div>
        ),
      }),
      col.accessor("browser", {
        header: () => t("profiles.browser"),
        enableSorting: false,
        cell: (info) => info.getValue() || "—",
      }),
      col.accessor("group_id", {
        header: () => t("profiles.group"),
        enableSorting: false,
        cell: (info) =>
          info.getValue() ? (groupName.get(info.getValue() ?? "") ?? "…") : "—",
      }),
      col.accessor("owner_id", {
        header: () => t("profiles.owner"),
        enableSorting: false,
        cell: (info) => {
          const id = info.getValue();
          return id
            ? (emailOf.get(id) ?? (id === me.id ? me.email : id.slice(0, 8)))
            : "—";
        },
      }),
      col.accessor("tags", {
        header: () => t("profiles.tags"),
        enableSorting: false,
        cell: (info) => (
          <div className="flex flex-wrap gap-1">
            {info.getValue().map((tag: string) => (
              <Badge key={tag} variant="outline">
                {tag}
              </Badge>
            ))}
          </div>
        ),
      }),
      col.accessor("storage_bytes", {
        header: () => t("profiles.storage"),
        cell: (info) => formatBytes(info.getValue(), i18n.language),
      }),
      col.accessor("running", {
        header: () => t("common.status"),
        enableSorting: false,
        cell: (info) =>
          info.getValue() ? (
            <Badge variant="success">{t("profiles.running")}</Badge>
          ) : (
            <Badge variant="secondary">{t("profiles.idle")}</Badge>
          ),
      }),
      col.accessor("updated_at", {
        header: () => t("common.updatedAt"),
        cell: (info) => formatDateTime(info.getValue(), i18n.language),
      }),
      col.accessor("created_at", {
        header: () => t("common.createdAt"),
        cell: (info) => formatDateTime(info.getValue(), i18n.language),
      }),
      col.display({
        id: "actions",
        header: () => <span className="sr-only">{t("common.actions")}</span>,
        cell: (info) => {
          const p = info.row.original;
          return (
            <div className="flex justify-end gap-1">
              {p.running && can(me, "profiles.stop") ? (
                <Button
                  size="icon"
                  variant="ghost"
                  aria-label={t("profiles.stop")}
                  onClick={() => setStopping(p)}
                >
                  <Square />
                </Button>
              ) : null}
              {can(me, "profiles.export") ? (
                <Button
                  size="icon"
                  variant="ghost"
                  aria-label={t("common.export")}
                  onClick={() => exportProfile.mutate(p)}
                >
                  <Download />
                </Button>
              ) : null}
              {can(me, "profiles.edit") ? (
                <Button
                  size="icon"
                  variant="ghost"
                  aria-label={t("common.edit")}
                  onClick={() => setEditing(p)}
                >
                  <Pencil />
                </Button>
              ) : null}
              {can(me, "profiles.delete") ? (
                <Button
                  size="icon"
                  variant="ghost"
                  aria-label={t("common.delete")}
                  onClick={() => setDeleting(p)}
                >
                  <Trash2 className="text-destructive" />
                </Button>
              ) : null}
            </div>
          );
        },
      }),
    ];
  }, [t, i18n.language, groupName, emailOf, me, exportProfile]);

  const resetPage = () => setPage(1);
  return (
    <>
      <PageHeader
        title={t("nav.profiles")}
        description={t("profiles.description")}
      />
      <div className="mb-3 flex flex-wrap gap-2">
        <Input
          className="max-w-xs"
          placeholder={t("profiles.search")}
          aria-label={t("profiles.search")}
          value={search}
          onChange={(e) => {
            setSearch(e.target.value);
            resetPage();
          }}
        />
        <Input
          className="max-w-40"
          placeholder={t("profiles.browser")}
          aria-label={t("profiles.browser")}
          value={browser}
          onChange={(e) => {
            setBrowser(e.target.value);
            resetPage();
          }}
        />
        <div className="w-48">
          <NativeSelect
            aria-label={t("profiles.group")}
            value={group}
            onChange={(e) => {
              setGroup(e.target.value);
              resetPage();
            }}
          >
            <option value="">{t("profiles.allGroups")}</option>
            <option value="none">{t("profiles.noGroup")}</option>
            {(groups.data ?? []).map((g) => (
              <option key={g.id} value={g.id}>
                {g.name}
              </option>
            ))}
          </NativeSelect>
        </div>
        <div className="w-44">
          <NativeSelect
            aria-label={t("common.status")}
            value={running}
            onChange={(e) => {
              setRunning(e.target.value as "" | "true" | "false");
              resetPage();
            }}
          >
            <option value="">{t("profiles.allStatuses")}</option>
            <option value="true">{t("profiles.running")}</option>
            <option value="false">{t("profiles.idle")}</option>
          </NativeSelect>
        </div>
      </div>
      {profiles.error ? (
        <ErrorBlock
          error={profiles.error}
          onRetry={() => void profiles.refetch()}
        />
      ) : (
        <>
          <DataTable
            label={t("nav.profiles")}
            columns={columns}
            data={profiles.data?.items ?? []}
            isLoading={profiles.isPending}
            emptyText={t("profiles.empty")}
            getRowId={(p) => p.id}
            sorting={sorting}
            onSortingChange={(next) => {
              setSorting(next.filter((s) => SORTABLE.has(s.id)).slice(0, 1));
              resetPage();
            }}
          />
          {profiles.data ? (
            <Pagination
              page={page}
              perPage={perPage}
              total={profiles.data.total}
              onPage={setPage}
              onPerPage={(n) => {
                setPerPage(n);
                resetPage();
              }}
            />
          ) : null}
        </>
      )}
      {editing ? (
        <EditProfileDialog
          orgId={orgId}
          profile={editing}
          onClose={() => setEditing(null)}
        />
      ) : null}
      <ConfirmDialog
        open={deleting !== null}
        onOpenChange={(open) => !open && setDeleting(null)}
        title={t("profiles.deleteTitle")}
        description={t("profiles.deleteHint", { name: deleting?.name ?? "" })}
        confirmLabel={t("common.delete")}
        pending={remove.isPending}
        onConfirm={() => deleting && remove.mutate(deleting)}
      />
      <ConfirmDialog
        open={stopping !== null}
        onOpenChange={(open) => !open && setStopping(null)}
        title={t("profiles.stopTitle")}
        description={t("profiles.stopHint", { name: stopping?.name ?? "" })}
        confirmLabel={t("profiles.stop")}
        pending={stop.isPending}
        onConfirm={() => stopping && stop.mutate(stopping)}
      />
    </>
  );
}
