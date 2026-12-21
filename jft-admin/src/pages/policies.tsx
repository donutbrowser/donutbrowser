import { useQuery } from "@tanstack/react-query";
import { useEffect } from "react";
import { useTranslation } from "react-i18next";
import { api, call, type Schemas } from "@/api/client";
import { useMe } from "@/auth/auth";
import { useOrg } from "@/auth/org";
import { Field } from "@/components/field";
import { PageHeader } from "@/components/page";
import { ErrorBlock, LoadingBlock } from "@/components/states";
import { Button } from "@/components/ui/button";
import {
  Card,
  CardContent,
  CardDescription,
  CardHeader,
  CardTitle,
} from "@/components/ui/card";
import { Input } from "@/components/ui/input";
import { Label } from "@/components/ui/label";
import { Switch } from "@/components/ui/switch";
import { Textarea } from "@/components/ui/textarea";
import { useZodForm } from "@/hooks/use-form";
import { useApiMutation } from "@/hooks/use-mutation-toast";
import { formatDateTime } from "@/lib/format";
import { can } from "@/lib/permissions";
import { policiesSchema, toPoliciesInput } from "@/lib/schemas";

type Policies = Schemas["OrgPolicies"];

function formValues(p: Policies) {
  return {
    allowProfileExport: p.allow_profile_export,
    allowApiKeys: p.allow_api_keys,
    allowSync: p.allow_sync,
    restrictBrowsers: p.allowed_browsers != null,
    browsers: (p.allowed_browsers ?? []).join(", "),
    maxSessionHours:
      p.max_session_hours != null ? String(p.max_session_hours) : "",
  };
}

function Toggle({
  id,
  label,
  hint,
  checked,
  disabled,
  onChange,
}: {
  id: string;
  label: string;
  hint: string;
  checked: boolean;
  disabled: boolean;
  onChange: (checked: boolean) => void;
}) {
  return (
    <div className="flex items-start justify-between gap-6 py-2">
      <div className="grid gap-1">
        <Label htmlFor={id}>{label}</Label>
        <p className="text-muted-foreground text-xs">{hint}</p>
      </div>
      <Switch
        id={id}
        checked={checked}
        disabled={disabled}
        onCheckedChange={onChange}
      />
    </div>
  );
}

export function PoliciesPage() {
  const { t, i18n } = useTranslation();
  const me = useMe();
  const { orgId: maybeOrg } = useOrg();
  const orgId = maybeOrg ?? "";
  const manage = can(me, "policies.manage");
  const policies = useQuery({
    queryKey: ["policies", orgId],
    queryFn: () =>
      call(
        api.GET("/api/v1/orgs/{org_id}/policies", {
          params: { path: { org_id: orgId } },
        }),
      ),
  });
  const form = useZodForm(policiesSchema, {
    allowProfileExport: true,
    allowApiKeys: true,
    allowSync: true,
    restrictBrowsers: false,
    browsers: "",
    maxSessionHours: "",
  });
  const { reset } = form;
  useEffect(() => {
    if (policies.data) reset(formValues(policies.data));
  }, [policies.data, reset]);
  const save = useApiMutation({
    mutationFn: (body: Schemas["PoliciesInput"]) =>
      call(
        api.PUT("/api/v1/orgs/{org_id}/policies", {
          params: { path: { org_id: orgId } },
          body,
        }),
      ),
    success: t("common.saved"),
    invalidate: [["policies", orgId]],
  });

  return (
    <>
      <PageHeader
        title={t("nav.policies")}
        description={t("policies.description")}
      />
      {policies.isPending ? (
        <LoadingBlock />
      ) : policies.error ? (
        <ErrorBlock
          error={policies.error}
          onRetry={() => void policies.refetch()}
        />
      ) : (
        <form
          noValidate
          onSubmit={form.handleSubmit((v) => save.mutate(toPoliciesInput(v)))}
        >
          <Card className="max-w-3xl">
            <CardHeader>
              <CardTitle>{t("policies.rules")}</CardTitle>
              <CardDescription>
                {policies.data.updated_at
                  ? t("policies.updated", {
                      when: formatDateTime(
                        policies.data.updated_at,
                        i18n.language,
                      ),
                    })
                  : t("policies.defaults")}
                {!manage ? ` ${t("policies.readOnly")}` : ""}
              </CardDescription>
            </CardHeader>
            <CardContent className="grid gap-2">
              <Toggle
                id="pol-export"
                label={t("policies.allowExport")}
                hint={t("policies.allowExportHint")}
                checked={form.values.allowProfileExport}
                disabled={!manage}
                onChange={(c) => form.set("allowProfileExport", c)}
              />
              <Toggle
                id="pol-keys"
                label={t("policies.allowApiKeys")}
                hint={t("policies.allowApiKeysHint")}
                checked={form.values.allowApiKeys}
                disabled={!manage}
                onChange={(c) => form.set("allowApiKeys", c)}
              />
              <Toggle
                id="pol-sync"
                label={t("policies.allowSync")}
                hint={t("policies.allowSyncHint")}
                checked={form.values.allowSync}
                disabled={!manage}
                onChange={(c) => form.set("allowSync", c)}
              />
              <Toggle
                id="pol-browsers"
                label={t("policies.restrictBrowsers")}
                hint={t("policies.restrictBrowsersHint")}
                checked={form.values.restrictBrowsers}
                disabled={!manage}
                onChange={(c) => form.set("restrictBrowsers", c)}
              />
              {form.values.restrictBrowsers ? (
                <Field
                  label={t("policies.browsers")}
                  htmlFor="pol-browser-list"
                  error={form.errors.browsers}
                  hint={t("policies.browsersHint")}
                >
                  <Textarea
                    id="pol-browser-list"
                    disabled={!manage}
                    value={form.values.browsers}
                    onChange={(e) => form.set("browsers", e.target.value)}
                  />
                </Field>
              ) : null}
              <Field
                label={t("policies.maxSession")}
                htmlFor="pol-session"
                error={form.errors.maxSessionHours}
                hint={t("policies.maxSessionHint")}
              >
                <Input
                  id="pol-session"
                  inputMode="numeric"
                  className="max-w-40"
                  disabled={!manage}
                  value={form.values.maxSessionHours}
                  onChange={(e) => form.set("maxSessionHours", e.target.value)}
                />
              </Field>
              {manage ? (
                <div className="flex justify-end pt-2">
                  <Button type="submit" disabled={save.isPending}>
                    {t("common.save")}
                  </Button>
                </div>
              ) : null}
            </CardContent>
          </Card>
        </form>
      )}
    </>
  );
}
