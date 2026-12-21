import { useQuery, useQueryClient } from "@tanstack/react-query";
import { LogOut } from "lucide-react";
import { type ReactNode, useState } from "react";
import { useTranslation } from "react-i18next";
import { api, call, type Schemas } from "@/api/client";
import { useMe } from "@/auth/auth";
import { useOrg } from "@/auth/org";
import { Field } from "@/components/field";
import { roleLabel } from "@/components/layout/role-label";
import { PageHeader } from "@/components/page";
import { ErrorBlock, LoadingBlock } from "@/components/states";
import { Badge } from "@/components/ui/badge";
import { Button } from "@/components/ui/button";
import {
  Card,
  CardContent,
  CardDescription,
  CardHeader,
  CardTitle,
} from "@/components/ui/card";
import { Input } from "@/components/ui/input";
import { NativeSelect } from "@/components/ui/native-select";
import { useZodForm } from "@/hooks/use-form";
import { useApiMutation } from "@/hooks/use-mutation-toast";
import { LANGUAGES, type Language, setLanguage } from "@/i18n";
import { formatDateTime, formatDuration, formatRelative } from "@/lib/format";
import { can, isSuperAdmin } from "@/lib/permissions";
import { changePasswordSchema, totpSchema } from "@/lib/schemas";
import { type ThemePreference, useTheme } from "@/lib/theme";

function Rows({ rows }: { rows: [string, ReactNode][] }) {
  return (
    <dl className="grid grid-cols-[minmax(10rem,max-content)_1fr] gap-x-6 gap-y-2 text-sm">
      {rows.map(([label, value]) => (
        <div key={label} className="contents">
          <dt className="text-muted-foreground">{label}</dt>
          <dd className="min-w-0 break-words">{value}</dd>
        </div>
      ))}
    </dl>
  );
}

function PasswordCard() {
  const { t } = useTranslation();
  const form = useZodForm(changePasswordSchema, {
    current: "",
    next: "",
    repeat: "",
  });
  const change = useApiMutation({
    mutationFn: (body: Schemas["ChangePasswordRequest"]) =>
      call(api.POST("/api/v1/auth/password", { body })),
    success: t("settings.passwordChanged"),
    invalidate: [["my-sessions"]],
    onSuccess: () => form.reset({ current: "", next: "", repeat: "" }),
  });
  return (
    <Card>
      <CardHeader>
        <CardTitle>{t("settings.password")}</CardTitle>
        <CardDescription>{t("settings.passwordHint")}</CardDescription>
      </CardHeader>
      <CardContent>
        <form
          className="grid max-w-sm gap-3"
          noValidate
          onSubmit={form.handleSubmit((v) =>
            change.mutate({
              current_password: v.current,
              new_password: v.next,
            }),
          )}
        >
          <Field
            label={t("settings.currentPassword")}
            htmlFor="pw-current"
            error={form.errors.current}
          >
            <Input
              id="pw-current"
              type="password"
              autoComplete="current-password"
              value={form.values.current}
              onChange={(e) => form.set("current", e.target.value)}
            />
          </Field>
          <Field
            label={t("users.newPassword")}
            htmlFor="pw-next"
            error={form.errors.next}
          >
            <Input
              id="pw-next"
              type="password"
              autoComplete="new-password"
              value={form.values.next}
              onChange={(e) => form.set("next", e.target.value)}
            />
          </Field>
          <Field
            label={t("settings.repeatPassword")}
            htmlFor="pw-repeat"
            error={form.errors.repeat}
          >
            <Input
              id="pw-repeat"
              type="password"
              autoComplete="new-password"
              value={form.values.repeat}
              onChange={(e) => form.set("repeat", e.target.value)}
            />
          </Field>
          <div>
            <Button type="submit" disabled={change.isPending}>
              {t("settings.changePassword")}
            </Button>
          </div>
        </form>
      </CardContent>
    </Card>
  );
}

function TotpCard() {
  const { t } = useTranslation();
  const me = useMe();
  const queryClient = useQueryClient();
  const [enrollment, setEnrollment] = useState<
    Schemas["TotpEnrollment"] | null
  >(null);
  const code = useZodForm(totpSchema, { code: "" });
  const [password, setPassword] = useState("");
  const refreshMe = () => queryClient.invalidateQueries({ queryKey: ["me"] });
  const enroll = useApiMutation({
    mutationFn: (_: void) => call(api.POST("/api/v1/auth/totp/enroll")),
    onSuccess: (data) => setEnrollment(data),
  });
  const verify = useApiMutation({
    mutationFn: (value: string) =>
      call(api.POST("/api/v1/auth/totp/verify", { body: { code: value } })),
    success: t("settings.totpEnabled"),
    onSuccess: () => {
      setEnrollment(null);
      code.reset({ code: "" });
      void refreshMe();
    },
  });
  const disable = useApiMutation({
    mutationFn: (body: Schemas["TotpDisableRequest"]) =>
      call(api.POST("/api/v1/auth/totp/disable", { body })),
    success: t("settings.totpDisabled"),
    onSuccess: () => {
      setPassword("");
      code.reset({ code: "" });
      void refreshMe();
    },
  });
  return (
    <Card>
      <CardHeader>
        <CardTitle className="flex items-center gap-2">
          {t("settings.totp")}
          {me.totp_enabled ? (
            <Badge variant="success">{t("common.enabled")}</Badge>
          ) : (
            <Badge variant="secondary">{t("common.disabled")}</Badge>
          )}
        </CardTitle>
        <CardDescription>{t("settings.totpHint")}</CardDescription>
      </CardHeader>
      <CardContent className="grid max-w-md gap-3">
        {me.totp_enabled ? (
          <form
            className="grid gap-3"
            noValidate
            onSubmit={code.handleSubmit((v) =>
              disable.mutate({ password, code: v.code }),
            )}
          >
            <Field
              label={t("settings.currentPassword")}
              htmlFor="totp-password"
            >
              <Input
                id="totp-password"
                type="password"
                autoComplete="current-password"
                value={password}
                onChange={(e) => setPassword(e.target.value)}
              />
            </Field>
            <Field
              label={t("auth.totpCode")}
              htmlFor="totp-off-code"
              error={code.errors.code}
            >
              <Input
                id="totp-off-code"
                inputMode="numeric"
                maxLength={6}
                value={code.values.code}
                onChange={(e) => code.set("code", e.target.value)}
              />
            </Field>
            <div>
              <Button
                type="submit"
                variant="destructive"
                disabled={disable.isPending || password === ""}
              >
                {t("settings.disableTotp")}
              </Button>
            </div>
          </form>
        ) : enrollment ? (
          <form
            className="grid gap-3"
            noValidate
            onSubmit={code.handleSubmit((v) => verify.mutate(v.code))}
          >
            <p className="text-sm">{t("settings.totpScan")}</p>
            <div className="bg-muted grid gap-1 rounded-md p-3">
              <span className="text-muted-foreground text-xs">
                {t("settings.totpSecret")}
              </span>
              <code
                className="text-sm break-all select-all"
                data-testid="totp-secret"
              >
                {enrollment.secret}
              </code>
              <a
                href={enrollment.otpauth_url}
                className="text-xs underline underline-offset-4"
              >
                {t("settings.totpOpen")}
              </a>
            </div>
            <Field
              label={t("auth.totpCode")}
              htmlFor="totp-on-code"
              error={code.errors.code}
            >
              <Input
                id="totp-on-code"
                inputMode="numeric"
                maxLength={6}
                value={code.values.code}
                onChange={(e) => code.set("code", e.target.value)}
              />
            </Field>
            <div className="flex gap-2">
              <Button type="submit" disabled={verify.isPending}>
                {t("auth.verify")}
              </Button>
              <Button
                type="button"
                variant="ghost"
                onClick={() => setEnrollment(null)}
              >
                {t("common.cancel")}
              </Button>
            </div>
          </form>
        ) : (
          <div>
            <Button onClick={() => enroll.mutate()} disabled={enroll.isPending}>
              {t("settings.enableTotp")}
            </Button>
          </div>
        )}
      </CardContent>
    </Card>
  );
}

function SessionsCard() {
  const { t, i18n } = useTranslation();
  const sessions = useQuery({
    queryKey: ["my-sessions"],
    queryFn: () => call(api.GET("/api/v1/auth/sessions")),
  });
  const revoke = useApiMutation({
    mutationFn: (id: string) =>
      call(
        api.DELETE("/api/v1/auth/sessions/{session_id}", {
          params: { path: { session_id: id } },
        }),
      ),
    success: t("settings.sessionRevoked"),
    invalidate: [["my-sessions"]],
  });
  return (
    <Card>
      <CardHeader>
        <CardTitle>{t("settings.sessions")}</CardTitle>
        <CardDescription>{t("settings.sessionsHint")}</CardDescription>
      </CardHeader>
      <CardContent>
        {sessions.isPending ? (
          <LoadingBlock rows={2} />
        ) : sessions.error ? (
          <ErrorBlock error={sessions.error} />
        ) : (
          <ul className="divide-y text-sm">
            {sessions.data.map((s) => (
              <li
                key={s.id}
                className="flex flex-wrap items-center gap-x-4 gap-y-1 py-2"
              >
                <span
                  className="min-w-0 flex-1 truncate"
                  title={s.user_agent ?? ""}
                >
                  {s.user_agent ?? s.auth_method}
                </span>
                <span className="text-muted-foreground text-xs">
                  {s.ip ?? "—"}
                </span>
                <span
                  className="text-muted-foreground text-xs"
                  title={formatDateTime(s.last_used_at, i18n.language)}
                >
                  {formatRelative(s.last_used_at, i18n.language)}
                </span>
                {s.current ? (
                  <Badge variant="success">{t("settings.thisSession")}</Badge>
                ) : (
                  <Button
                    size="sm"
                    variant="outline"
                    onClick={() => revoke.mutate(s.id)}
                  >
                    <LogOut /> {t("common.revoke")}
                  </Button>
                )}
              </li>
            ))}
          </ul>
        )}
      </CardContent>
    </Card>
  );
}

function ServerSettingsCard() {
  const { t, i18n } = useTranslation();
  const settings = useQuery({
    queryKey: ["system", "settings"],
    queryFn: () => call(api.GET("/api/v1/system/settings")),
  });
  const s = settings.data;
  const yes = (v: boolean) => (v ? t("common.yes") : t("common.no"));
  const duration = (secs: number) => formatDuration(secs, i18n.language);
  return (
    <Card className="lg:col-span-2">
      <CardHeader>
        <CardTitle>{t("settings.server")}</CardTitle>
        <CardDescription>{t("settings.serverHint")}</CardDescription>
      </CardHeader>
      <CardContent>
        {settings.isPending ? (
          <LoadingBlock />
        ) : settings.error || !s ? (
          <ErrorBlock error={settings.error} />
        ) : (
          <div className="grid gap-6 lg:grid-cols-2">
            <Rows
              rows={[
                ["JFT_LISTEN_ADDR", <code key="l">{s.listen}</code>],
                ["JFT_PUBLIC_URL", s.public_url ?? "—"],
                ["JFT_SOURCE_URL", s.source_url],
                [
                  "JFT_ACCESS_TOKEN_TTL_SECS",
                  duration(s.access_token_ttl_secs),
                ],
                ["JFT_SESSION_TTL_SECS", duration(s.session_ttl_secs)],
                ["JFT_LEASE_TTL_SECS", `${s.lease_ttl_secs} s`],
                ["JFT_RATE_LIMIT_PER_HOUR", String(s.rate_limit_per_hour)],
                [
                  "JFT_PUBLIC_RATE_LIMIT_PER_MINUTE",
                  String(s.public_rate_limit_per_minute),
                ],
                [
                  "JFT_LOGIN_RATE_LIMIT_PER_15MIN",
                  String(s.login_rate_limit_per_15min),
                ],
                ["JFT_TRUST_PROXY_HEADERS", yes(s.trust_proxy_headers)],
                [
                  "JFT_METRICS_TOKEN",
                  s.metrics_token_set
                    ? t("settings.set")
                    : t("settings.notSet"),
                ],
                ["JFT_AUTO_MIGRATE", yes(s.auto_migrate)],
                [
                  "JFT_DATABASE_MAX_CONNECTIONS",
                  String(s.database_max_connections),
                ],
              ]}
            />
            <Rows
              rows={[
                [t("settings.syncTokens"), yes(s.sync.tokens_enabled)],
                ["JFT_SYNC_PUBLIC_URL", s.sync.public_url ?? "—"],
                [
                  "JFT_SYNC_BACKEND_KEY",
                  s.sync.backend_key_set
                    ? t("settings.set")
                    : t("settings.notSet"),
                ],
                ["JFT_SYNC_NAMESPACE_MODE", s.sync.namespace_mode],
                ["JFT_SYNC_TOKEN_TTL_SECS", duration(s.sync.token_ttl_secs)],
                [
                  "OIDC",
                  s.oidc
                    ? `${s.oidc.issuer} (${s.oidc.client_id})`
                    : t("common.disabled"),
                ],
                ["JFT_BACKUP_DIR", <code key="b">{s.backups.dir}</code>],
                ["JFT_PG_DUMP", <code key="d">{s.backups.pg_dump}</code>],
              ]}
            />
          </div>
        )}
      </CardContent>
    </Card>
  );
}

export function SettingsPage() {
  const { t, i18n } = useTranslation();
  const me = useMe();
  const { org } = useOrg();
  const { preference, setPreference } = useTheme();
  return (
    <>
      <PageHeader
        title={t("nav.settings")}
        description={t("settings.description")}
      />
      <div className="grid gap-6 lg:grid-cols-2">
        <Card>
          <CardHeader>
            <CardTitle>{t("settings.account")}</CardTitle>
          </CardHeader>
          <CardContent>
            <Rows
              rows={[
                [t("common.email"), me.email],
                [t("users.displayName"), me.display_name || "—"],
                [t("users.role"), roleLabel(t, me.role)],
                [
                  t("layout.organization"),
                  isSuperAdmin(me)
                    ? t("settings.serverWide")
                    : (org?.name ?? "—"),
                ],
              ]}
            />
          </CardContent>
        </Card>
        <Card>
          <CardHeader>
            <CardTitle>{t("settings.appearance")}</CardTitle>
          </CardHeader>
          <CardContent className="grid max-w-sm gap-3">
            <Field label={t("layout.theme")} htmlFor="pref-theme">
              <NativeSelect
                id="pref-theme"
                value={preference}
                onChange={(e) =>
                  setPreference(e.target.value as ThemePreference)
                }
              >
                <option value="dark">{t("layout.themeDark")}</option>
                <option value="light">{t("layout.themeLight")}</option>
                <option value="system">{t("layout.themeSystem")}</option>
              </NativeSelect>
            </Field>
            <Field label={t("layout.language")} htmlFor="pref-language">
              <NativeSelect
                id="pref-language"
                value={i18n.language}
                onChange={(e) => setLanguage(e.target.value as Language)}
              >
                {LANGUAGES.map((l) => (
                  <option key={l} value={l}>
                    {t(`layout.languages.${l}`)}
                  </option>
                ))}
              </NativeSelect>
            </Field>
          </CardContent>
        </Card>
        <PasswordCard />
        <TotpCard />
        <SessionsCard />
        {isSuperAdmin(me) && can(me, "server.manage") ? (
          <ServerSettingsCard />
        ) : null}
      </div>
    </>
  );
}
