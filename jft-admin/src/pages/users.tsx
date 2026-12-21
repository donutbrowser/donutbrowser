import { keepPreviousData, useQuery } from "@tanstack/react-query";
import {
  LogOut,
  Pencil,
  Plus,
  ShieldOff,
  Trash2,
  UsersRound,
} from "lucide-react";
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
import { roleLabel } from "@/components/layout/role-label";
import { PageHeader } from "@/components/page";
import { ErrorBlock } from "@/components/states";
import { Badge } from "@/components/ui/badge";
import { Button } from "@/components/ui/button";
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
import { Label } from "@/components/ui/label";
import { NativeSelect } from "@/components/ui/native-select";
import { Switch } from "@/components/ui/switch";
import { useDebounced } from "@/hooks/use-debounced";
import { useZodForm } from "@/hooks/use-form";
import { useApiMutation } from "@/hooks/use-mutation-toast";
import {
  useBuiltinRoles,
  useCustomRoles,
  useGroups,
} from "@/hooks/use-org-data";
import { formatDateTime } from "@/lib/format";
import { can, canAssign, canManageUser } from "@/lib/permissions";
import {
  createUserSchema,
  editUserSchema,
  roleFields,
  toCreateUser,
} from "@/lib/schemas";

type User = Schemas["User"];

interface RoleOption {
  value: string;
  label: string;
  permissions: string[];
}

/** Roles the signed-in user may hand out: built-in (except Super Administrator) and custom. */
function useRoleOptions(orgId: string) {
  const { t } = useTranslation();
  const me = useMe();
  const builtin = useBuiltinRoles();
  const custom = useCustomRoles(orgId);
  return useMemo(() => {
    const all: RoleOption[] = [
      ...(builtin.data ?? [])
        .filter((r) => !r.server_wide)
        .map((r) => ({
          value: `builtin:${r.key}`,
          label: roleLabel(t, r.key),
          permissions: r.permissions,
        })),
      ...(custom.data ?? []).map((r) => ({
        value: `custom:${r.id}`,
        label: `${r.name} (${t("roles.custom")})`,
        permissions: r.permissions,
      })),
    ];
    const permissionsOf = (user: User): string[] =>
      all.find((o) => o.value === userRoleValue(user))?.permissions ?? [];
    return {
      all,
      assignable: all.filter((o) => canAssign(me, o.permissions)),
      permissionsOf,
      labelOf: (user: User) =>
        user.custom_role_id
          ? (custom.data?.find((r) => r.id === user.custom_role_id)?.name ??
            t("roles.custom"))
          : roleLabel(t, user.builtin_role),
    };
  }, [builtin.data, custom.data, me, t]);
}

function userRoleValue(user: User): string {
  return user.custom_role_id
    ? `custom:${user.custom_role_id}`
    : `builtin:${user.builtin_role}`;
}

function RoleSelect({
  id,
  value,
  onChange,
  options,
}: {
  id: string;
  value: string;
  onChange: (v: string) => void;
  options: RoleOption[];
}) {
  const { t } = useTranslation();
  return (
    <NativeSelect
      id={id}
      value={value}
      onChange={(e) => onChange(e.target.value)}
    >
      <option value="">{t("users.chooseRole")}</option>
      {options.map((o) => (
        <option key={o.value} value={o.value}>
          {o.label}
        </option>
      ))}
    </NativeSelect>
  );
}

function CreateUserDialog({
  orgId,
  open,
  onOpenChange,
  roles,
}: {
  orgId: string;
  open: boolean;
  onOpenChange: (open: boolean) => void;
  roles: RoleOption[];
}) {
  const { t } = useTranslation();
  const empty = { email: "", displayName: "", password: "", role: "" };
  const form = useZodForm(createUserSchema, empty);
  const create = useApiMutation({
    mutationFn: (body: Schemas["CreateUser"]) =>
      call(
        api.POST("/api/v1/orgs/{org_id}/users", {
          params: { path: { org_id: orgId } },
          body,
        }),
      ),
    success: (user) => t("users.created", { email: user.email }),
    invalidate: [["users", orgId], ["dashboard"]],
    onSuccess: () => {
      form.reset(empty);
      onOpenChange(false);
    },
  });
  return (
    <Dialog open={open} onOpenChange={onOpenChange}>
      <DialogContent closeLabel={t("common.close")}>
        <DialogHeader>
          <DialogTitle>{t("users.createTitle")}</DialogTitle>
          <DialogDescription>{t("users.createHint")}</DialogDescription>
        </DialogHeader>
        <form
          className="grid gap-4"
          noValidate
          onSubmit={form.handleSubmit((v) => create.mutate(toCreateUser(v)))}
        >
          <Field
            label={t("common.email")}
            htmlFor="user-email"
            error={form.errors.email}
          >
            <Input
              id="user-email"
              type="email"
              value={form.values.email}
              onChange={(e) => form.set("email", e.target.value)}
            />
          </Field>
          <Field
            label={t("users.displayName")}
            htmlFor="user-name"
            error={form.errors.displayName}
          >
            <Input
              id="user-name"
              value={form.values.displayName}
              onChange={(e) => form.set("displayName", e.target.value)}
            />
          </Field>
          <Field
            label={t("users.password")}
            htmlFor="user-password"
            error={form.errors.password}
            hint={t("users.passwordHint")}
          >
            <Input
              id="user-password"
              type="password"
              autoComplete="new-password"
              value={form.values.password}
              onChange={(e) => form.set("password", e.target.value)}
            />
          </Field>
          <Field
            label={t("users.role")}
            htmlFor="user-role"
            error={form.errors.role}
          >
            <RoleSelect
              id="user-role"
              value={form.values.role}
              onChange={(v) => form.set("role", v)}
              options={roles}
            />
          </Field>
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

function EditUserDialog({
  orgId,
  user,
  roles,
  onClose,
}: {
  orgId: string;
  user: User;
  roles: RoleOption[];
  onClose: () => void;
}) {
  const { t } = useTranslation();
  const me = useMe();
  const self = user.id === me.id;
  const initialRole = userRoleValue(user);
  const form = useZodForm(editUserSchema, {
    displayName: user.display_name,
    role: initialRole,
    isActive: user.is_active,
    password: "",
  });
  const options = roles.some((r) => r.value === initialRole)
    ? roles
    : [
        ...roles,
        { value: initialRole, label: t("users.currentRole"), permissions: [] },
      ];
  const save = useApiMutation({
    mutationFn: (body: Schemas["UpdateUser"]) =>
      call(
        api.PATCH("/api/v1/orgs/{org_id}/users/{user_id}", {
          params: { path: { org_id: orgId, user_id: user.id } },
          body,
        }),
      ),
    success: t("common.saved"),
    invalidate: [["users", orgId], ["dashboard"]],
    onSuccess: onClose,
  });
  return (
    <Dialog open onOpenChange={(open) => !open && onClose()}>
      <DialogContent closeLabel={t("common.close")}>
        <DialogHeader>
          <DialogTitle>{t("users.editTitle")}</DialogTitle>
          <DialogDescription>{user.email}</DialogDescription>
        </DialogHeader>
        <form
          className="grid gap-4"
          noValidate
          onSubmit={form.handleSubmit((v) => {
            const body: Schemas["UpdateUser"] = { display_name: v.displayName };
            if (!self && v.role !== initialRole)
              Object.assign(body, roleFields(v.role));
            if (!self && v.isActive !== user.is_active)
              body.is_active = v.isActive;
            if (v.password) body.password = v.password;
            save.mutate(body);
          })}
        >
          <Field
            label={t("users.displayName")}
            htmlFor="edit-name"
            error={form.errors.displayName}
          >
            <Input
              id="edit-name"
              value={form.values.displayName}
              onChange={(e) => form.set("displayName", e.target.value)}
            />
          </Field>
          <Field
            label={t("users.role")}
            htmlFor="edit-role"
            error={form.errors.role}
            hint={self ? t("users.selfRoleHint") : undefined}
          >
            {self ? (
              <Input
                id="edit-role"
                value={
                  options.find((o) => o.value === initialRole)?.label ?? ""
                }
                disabled
              />
            ) : (
              <RoleSelect
                id="edit-role"
                value={form.values.role}
                onChange={(v) => form.set("role", v)}
                options={options}
              />
            )}
          </Field>
          <div className="flex items-center justify-between gap-4">
            <Label htmlFor="edit-active">{t("users.active")}</Label>
            <Switch
              id="edit-active"
              checked={form.values.isActive}
              disabled={self}
              onCheckedChange={(checked) => form.set("isActive", checked)}
            />
          </div>
          <Field
            label={t("users.newPassword")}
            htmlFor="edit-password"
            error={form.errors.password}
            hint={t("users.newPasswordHint")}
          >
            <Input
              id="edit-password"
              type="password"
              autoComplete="new-password"
              value={form.values.password}
              onChange={(e) => form.set("password", e.target.value)}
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

function GroupAccessDialog({
  orgId,
  user,
  onClose,
}: {
  orgId: string;
  user: User;
  onClose: () => void;
}) {
  const { t } = useTranslation();
  const groups = useGroups(orgId);
  const [restricted, setRestricted] = useState(user.group_restricted);
  const [selected, setSelected] = useState<string[]>(
    user.allowed_group_ids ?? [],
  );
  const save = useApiMutation({
    mutationFn: (groupIds: string[] | null) =>
      call(
        api.PUT("/api/v1/orgs/{org_id}/users/{user_id}/groups", {
          params: { path: { org_id: orgId, user_id: user.id } },
          body: { group_ids: groupIds },
        }),
      ),
    success: t("common.saved"),
    invalidate: [["users", orgId]],
    onSuccess: onClose,
  });
  return (
    <Dialog open onOpenChange={(open) => !open && onClose()}>
      <DialogContent closeLabel={t("common.close")}>
        <DialogHeader>
          <DialogTitle>{t("users.groupsTitle")}</DialogTitle>
          <DialogDescription>
            {t("users.groupsHint", { email: user.email })}
          </DialogDescription>
        </DialogHeader>
        <div className="flex items-center justify-between gap-4">
          <Label htmlFor="restrict-groups">{t("users.restrictGroups")}</Label>
          <Switch
            id="restrict-groups"
            checked={restricted}
            onCheckedChange={setRestricted}
          />
        </div>
        {restricted ? (
          groups.error ? (
            <ErrorBlock error={groups.error} />
          ) : (
            <div className="grid max-h-64 gap-2 overflow-y-auto rounded-md border p-3">
              {(groups.data ?? []).length === 0 ? (
                <p className="text-muted-foreground text-sm">
                  {t("users.noGroups")}
                </p>
              ) : (
                (groups.data ?? []).map((g) => (
                  <div key={g.id} className="flex items-center gap-2 text-sm">
                    <Checkbox
                      id={`group-${g.id}`}
                      checked={selected.includes(g.id)}
                      onChange={(e) =>
                        setSelected((s) =>
                          e.target.checked
                            ? [...s, g.id]
                            : s.filter((x) => x !== g.id),
                        )
                      }
                    />
                    <label htmlFor={`group-${g.id}`}>{g.name}</label>
                  </div>
                ))
              )}
            </div>
          )
        ) : null}
        <DialogFooter>
          <Button variant="outline" onClick={onClose}>
            {t("common.cancel")}
          </Button>
          <Button
            disabled={save.isPending}
            onClick={() => save.mutate(restricted ? selected : null)}
          >
            {t("common.save")}
          </Button>
        </DialogFooter>
      </DialogContent>
    </Dialog>
  );
}

type Pending =
  | { kind: "edit" | "groups"; user: User }
  | { kind: "delete" | "revoke" | "totp"; user: User }
  | null;

export function UsersPage() {
  const { t, i18n } = useTranslation();
  const me = useMe();
  const { orgId: maybeOrg } = useOrg();
  const orgId = maybeOrg ?? "";
  const manage = can(me, "users.manage");
  const [page, setPage] = useState(1);
  const [perPage, setPerPage] = useState(50);
  const [search, setSearch] = useState("");
  const [active, setActive] = useState<"" | "true" | "false">("");
  const [creating, setCreating] = useState(false);
  const [pending, setPending] = useState<Pending>(null);
  const q = useDebounced(search.trim());
  const roles = useRoleOptions(orgId);

  const users = useQuery({
    queryKey: ["users", orgId, "page", page, perPage, q, active],
    queryFn: () =>
      call(
        api.GET("/api/v1/orgs/{org_id}/users", {
          params: {
            path: { org_id: orgId },
            query: {
              page,
              per_page: perPage,
              q: q || undefined,
              active: active === "" ? undefined : active === "true",
            },
          },
        }),
      ),
    placeholderData: keepPreviousData,
  });

  const action = useApiMutation({
    mutationFn: async ({
      kind,
      user,
    }: {
      kind: "delete" | "revoke" | "totp";
      user: User;
    }) => {
      const path = { org_id: orgId, user_id: user.id };
      if (kind === "delete") {
        await call(
          api.DELETE("/api/v1/orgs/{org_id}/users/{user_id}", {
            params: { path },
          }),
        );
      } else if (kind === "revoke") {
        await call(
          api.POST("/api/v1/orgs/{org_id}/users/{user_id}/revoke-sessions", {
            params: { path },
          }),
        );
      } else {
        await call(
          api.POST("/api/v1/orgs/{org_id}/users/{user_id}/reset-totp", {
            params: { path },
          }),
        );
      }
      return kind;
    },
    success: (kind) => t(`users.done.${kind}`),
    invalidate: [["users", orgId], ["dashboard"]],
    onSuccess: () => setPending(null),
  });

  const columns = useMemo<Columns<User>>(() => {
    const col = columnHelper<User>();
    return [
      col.accessor("email", {
        header: () => t("common.email"),
        cell: (info) => (
          <div className="grid">
            <span className="font-medium">{info.getValue()}</span>
            {info.row.original.display_name ? (
              <span className="text-muted-foreground text-xs">
                {info.row.original.display_name}
              </span>
            ) : null}
          </div>
        ),
      }),
      col.display({
        id: "role",
        header: () => t("users.role"),
        cell: (info) => roles.labelOf(info.row.original),
      }),
      col.accessor("is_active", {
        header: () => t("common.status"),
        cell: (info) =>
          info.getValue() ? (
            <Badge variant="success">{t("users.active")}</Badge>
          ) : (
            <Badge variant="secondary">{t("users.disabled")}</Badge>
          ),
      }),
      col.display({
        id: "security",
        header: () => t("users.security"),
        cell: (info) => {
          const u = info.row.original;
          return (
            <div className="flex flex-wrap gap-1">
              {u.totp_enabled ? <Badge variant="outline">TOTP</Badge> : null}
              {u.oidc_linked ? <Badge variant="outline">OIDC</Badge> : null}
              {u.group_restricted ? (
                <Badge variant="outline">
                  {t("users.groupsCount", {
                    n: u.allowed_group_ids?.length ?? 0,
                  })}
                </Badge>
              ) : null}
            </div>
          );
        },
      }),
      col.accessor("last_login_at", {
        header: () => t("users.lastLogin"),
        cell: (info) =>
          info.getValue()
            ? formatDateTime(info.getValue(), i18n.language)
            : t("common.never"),
      }),
      col.display({
        id: "actions",
        header: () => <span className="sr-only">{t("common.actions")}</span>,
        cell: (info) => {
          const u = info.row.original;
          if (!manage || !canManageUser(me, roles.permissionsOf(u)))
            return null;
          const self = u.id === me.id;
          return (
            <div className="flex justify-end gap-1">
              <Button
                size="icon"
                variant="ghost"
                aria-label={t("common.edit")}
                onClick={() => setPending({ kind: "edit", user: u })}
              >
                <Pencil />
              </Button>
              <Button
                size="icon"
                variant="ghost"
                aria-label={t("users.groupsTitle")}
                onClick={() => setPending({ kind: "groups", user: u })}
              >
                <UsersRound />
              </Button>
              <Button
                size="icon"
                variant="ghost"
                aria-label={t("users.revokeSessions")}
                onClick={() => setPending({ kind: "revoke", user: u })}
              >
                <LogOut />
              </Button>
              {u.totp_enabled ? (
                <Button
                  size="icon"
                  variant="ghost"
                  aria-label={t("users.resetTotp")}
                  onClick={() => setPending({ kind: "totp", user: u })}
                >
                  <ShieldOff />
                </Button>
              ) : null}
              {!self ? (
                <Button
                  size="icon"
                  variant="ghost"
                  aria-label={t("common.delete")}
                  onClick={() => setPending({ kind: "delete", user: u })}
                >
                  <Trash2 className="text-destructive" />
                </Button>
              ) : null}
            </div>
          );
        },
      }),
    ];
  }, [t, i18n.language, roles, manage, me]);

  const confirm =
    pending &&
    (pending.kind === "delete" ||
      pending.kind === "revoke" ||
      pending.kind === "totp")
      ? pending
      : null;

  return (
    <>
      <PageHeader
        title={t("nav.users")}
        description={manage ? t("users.description") : t("users.readOnly")}
        actions={
          manage ? (
            <Button onClick={() => setCreating(true)}>
              <Plus /> {t("users.create")}
            </Button>
          ) : null
        }
      />
      <div className="mb-3 flex flex-wrap gap-2">
        <Input
          className="max-w-xs"
          placeholder={t("users.search")}
          aria-label={t("users.search")}
          value={search}
          onChange={(e) => {
            setSearch(e.target.value);
            setPage(1);
          }}
        />
        <div className="w-44">
          <NativeSelect
            aria-label={t("common.status")}
            value={active}
            onChange={(e) => {
              setActive(e.target.value as "" | "true" | "false");
              setPage(1);
            }}
          >
            <option value="">{t("users.allStatuses")}</option>
            <option value="true">{t("users.active")}</option>
            <option value="false">{t("users.disabled")}</option>
          </NativeSelect>
        </div>
      </div>
      {users.error ? (
        <ErrorBlock error={users.error} onRetry={() => void users.refetch()} />
      ) : (
        <>
          <DataTable
            label={t("nav.users")}
            columns={columns}
            data={users.data?.items ?? []}
            isLoading={users.isPending}
            emptyText={t("users.empty")}
            getRowId={(u) => u.id}
          />
          {users.data ? (
            <Pagination
              page={page}
              perPage={perPage}
              total={users.data.total}
              onPage={setPage}
              onPerPage={(n) => {
                setPerPage(n);
                setPage(1);
              }}
            />
          ) : null}
        </>
      )}
      {manage ? (
        <CreateUserDialog
          orgId={orgId}
          open={creating}
          onOpenChange={setCreating}
          roles={roles.assignable}
        />
      ) : null}
      {pending?.kind === "edit" ? (
        <EditUserDialog
          orgId={orgId}
          user={pending.user}
          roles={roles.assignable}
          onClose={() => setPending(null)}
        />
      ) : null}
      {pending?.kind === "groups" ? (
        <GroupAccessDialog
          orgId={orgId}
          user={pending.user}
          onClose={() => setPending(null)}
        />
      ) : null}
      <ConfirmDialog
        open={confirm !== null}
        onOpenChange={(open) => !open && setPending(null)}
        title={confirm ? t(`users.confirm.${confirm.kind}.title`) : ""}
        description={
          confirm
            ? t(`users.confirm.${confirm.kind}.body`, {
                email: confirm.user.email,
              })
            : ""
        }
        confirmLabel={confirm ? t(`users.confirm.${confirm.kind}.action`) : ""}
        pending={action.isPending}
        onConfirm={() =>
          confirm && action.mutate({ kind: confirm.kind, user: confirm.user })
        }
      />
    </>
  );
}
