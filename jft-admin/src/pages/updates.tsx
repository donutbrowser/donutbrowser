import { useQuery } from "@tanstack/react-query";
import { Plus, Trash2, X } from "lucide-react";
import { useState } from "react";
import { useTranslation } from "react-i18next";
import { api, call, type Schemas } from "@/api/client";
import { ConfirmDialog } from "@/components/confirm-dialog";
import { Field } from "@/components/field";
import { PageHeader } from "@/components/page";
import { EmptyBlock, ErrorBlock, LoadingBlock } from "@/components/states";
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
import { Tabs, TabsContent, TabsList, TabsTrigger } from "@/components/ui/tabs";
import { Textarea } from "@/components/ui/textarea";
import { useZodForm } from "@/hooks/use-form";
import { useApiMutation } from "@/hooks/use-mutation-toast";
import { formatBytes, formatDateTime } from "@/lib/format";
import {
  ARCHES,
  CHANNELS,
  releaseSchema,
  TARGETS,
  toPublishRelease,
} from "@/lib/schemas";

type Channel = (typeof CHANNELS)[number];
type AssetValues = {
  name: string;
  url: string;
  size: string;
  sha256: string;
  target: "" | (typeof TARGETS)[number];
  arch: "" | (typeof ARCHES)[number];
  signature: string;
};

const emptyAsset = (): AssetValues => ({
  name: "",
  url: "",
  size: "",
  sha256: "",
  target: "",
  arch: "",
  signature: "",
});

function PublishForm() {
  const { t } = useTranslation();
  const initial = {
    channel: "stable" as Channel,
    version: "",
    tagName: "",
    name: "",
    notes: "",
    publishedAt: "",
    assets: [emptyAsset()],
  };
  const form = useZodForm(releaseSchema, initial);
  const publish = useApiMutation({
    mutationFn: (body: Schemas["PublishRelease"]) =>
      call(api.POST("/api/v1/updates/releases", { body })),
    success: (r) =>
      t("updates.published", { tag: r.tag_name, channel: r.channel }),
    invalidate: [["feed"]],
    onSuccess: () => form.reset(initial),
  });
  const assets = form.values.assets as AssetValues[];
  const setAsset = (index: number, patch: Partial<AssetValues>) =>
    form.set(
      "assets",
      assets.map((a, i) => (i === index ? { ...a, ...patch } : a)),
    );
  const err = (path: string) => form.errors[path];
  return (
    <Card>
      <CardHeader>
        <CardTitle>{t("updates.publishTitle")}</CardTitle>
        <CardDescription>{t("updates.publishHint")}</CardDescription>
      </CardHeader>
      <CardContent>
        <form
          className="grid gap-4"
          noValidate
          onSubmit={form.handleSubmit((v) =>
            publish.mutate(toPublishRelease(v)),
          )}
        >
          <div className="grid gap-4 md:grid-cols-3">
            <Field
              label={t("updates.channel")}
              htmlFor="rel-channel"
              error={err("channel")}
            >
              <NativeSelect
                id="rel-channel"
                value={form.values.channel}
                onChange={(e) => form.set("channel", e.target.value as Channel)}
              >
                {CHANNELS.map((c) => (
                  <option key={c} value={c}>
                    {t(`updates.channels.${c}`)}
                  </option>
                ))}
              </NativeSelect>
            </Field>
            <Field
              label={t("updates.version")}
              htmlFor="rel-version"
              error={err("version")}
              hint={t("updates.versionHint")}
            >
              <Input
                id="rel-version"
                value={form.values.version}
                onChange={(e) => form.set("version", e.target.value)}
              />
            </Field>
            <Field
              label={t("updates.tag")}
              htmlFor="rel-tag"
              error={err("tagName")}
              hint={t("updates.tagHint")}
            >
              <Input
                id="rel-tag"
                value={form.values.tagName}
                onChange={(e) => form.set("tagName", e.target.value)}
              />
            </Field>
          </div>
          <div className="grid gap-4 md:grid-cols-2">
            <Field
              label={t("common.name")}
              htmlFor="rel-name"
              error={err("name")}
            >
              <Input
                id="rel-name"
                value={form.values.name}
                onChange={(e) => form.set("name", e.target.value)}
              />
            </Field>
            <Field
              label={t("updates.publishedAt")}
              htmlFor="rel-date"
              error={err("publishedAt")}
              hint={t("updates.publishedAtHint")}
            >
              <Input
                id="rel-date"
                type="datetime-local"
                value={form.values.publishedAt}
                onChange={(e) => form.set("publishedAt", e.target.value)}
              />
            </Field>
          </div>
          <Field
            label={t("updates.notes")}
            htmlFor="rel-notes"
            error={err("notes")}
          >
            <Textarea
              id="rel-notes"
              rows={4}
              value={form.values.notes}
              onChange={(e) => form.set("notes", e.target.value)}
            />
          </Field>
          <fieldset className="grid gap-3">
            <legend className="mb-1 text-sm font-medium">
              {t("updates.assets")}
            </legend>
            {err("assets") ? (
              <p className="text-destructive text-xs" role="alert">
                {t(`validation.${err("assets")}`)}
              </p>
            ) : null}
            {assets.map((asset, i) => (
              <div
                key={i}
                className="grid gap-3 rounded-md border p-3"
                data-testid={`asset-${i}`}
              >
                <div className="flex items-center justify-between">
                  <span className="text-muted-foreground text-xs">
                    {t("updates.assetN", { n: i + 1 })}
                  </span>
                  {assets.length > 1 ? (
                    <Button
                      type="button"
                      size="icon"
                      variant="ghost"
                      aria-label={t("common.remove")}
                      onClick={() =>
                        form.set(
                          "assets",
                          assets.filter((_, j) => j !== i),
                        )
                      }
                    >
                      <X />
                    </Button>
                  ) : null}
                </div>
                <div className="grid gap-3 md:grid-cols-2">
                  <Field
                    label={t("updates.fileName")}
                    htmlFor={`asset-${i}-name`}
                    error={err(`assets.${i}.name`)}
                  >
                    <Input
                      id={`asset-${i}-name`}
                      value={asset.name}
                      onChange={(e) => setAsset(i, { name: e.target.value })}
                    />
                  </Field>
                  <Field
                    label={t("updates.url")}
                    htmlFor={`asset-${i}-url`}
                    error={err(`assets.${i}.url`)}
                  >
                    <Input
                      id={`asset-${i}-url`}
                      value={asset.url}
                      onChange={(e) => setAsset(i, { url: e.target.value })}
                    />
                  </Field>
                  <Field
                    label={t("updates.size")}
                    htmlFor={`asset-${i}-size`}
                    error={err(`assets.${i}.size`)}
                  >
                    <Input
                      id={`asset-${i}-size`}
                      inputMode="numeric"
                      value={asset.size}
                      onChange={(e) => setAsset(i, { size: e.target.value })}
                    />
                  </Field>
                  <Field
                    label="SHA-256"
                    htmlFor={`asset-${i}-sha`}
                    error={err(`assets.${i}.sha256`)}
                  >
                    <Input
                      id={`asset-${i}-sha`}
                      className="font-mono"
                      value={asset.sha256}
                      onChange={(e) => setAsset(i, { sha256: e.target.value })}
                    />
                  </Field>
                  <Field
                    label={t("updates.target")}
                    htmlFor={`asset-${i}-target`}
                    error={err(`assets.${i}.target`)}
                  >
                    <NativeSelect
                      id={`asset-${i}-target`}
                      value={asset.target}
                      onChange={(e) =>
                        setAsset(i, {
                          target: e.target.value as AssetValues["target"],
                        })
                      }
                    >
                      <option value="">{t("updates.noTarget")}</option>
                      {TARGETS.map((x) => (
                        <option key={x} value={x}>
                          {x}
                        </option>
                      ))}
                    </NativeSelect>
                  </Field>
                  <Field
                    label={t("updates.arch")}
                    htmlFor={`asset-${i}-arch`}
                    error={err(`assets.${i}.arch`)}
                  >
                    <NativeSelect
                      id={`asset-${i}-arch`}
                      value={asset.arch}
                      onChange={(e) =>
                        setAsset(i, {
                          arch: e.target.value as AssetValues["arch"],
                        })
                      }
                    >
                      <option value="">{t("updates.noTarget")}</option>
                      {ARCHES.map((x) => (
                        <option key={x} value={x}>
                          {x}
                        </option>
                      ))}
                    </NativeSelect>
                  </Field>
                </div>
                <Field
                  label={t("updates.signature")}
                  htmlFor={`asset-${i}-sig`}
                  error={err(`assets.${i}.signature`)}
                  hint={t("updates.signatureHint")}
                >
                  <Textarea
                    id={`asset-${i}-sig`}
                    className="font-mono text-xs"
                    value={asset.signature}
                    onChange={(e) => setAsset(i, { signature: e.target.value })}
                  />
                </Field>
              </div>
            ))}
            <div>
              <Button
                type="button"
                variant="outline"
                onClick={() => form.set("assets", [...assets, emptyAsset()])}
              >
                <Plus /> {t("updates.addAsset")}
              </Button>
            </div>
          </fieldset>
          <div className="flex justify-end">
            <Button type="submit" disabled={publish.isPending}>
              {t("updates.publish")}
            </Button>
          </div>
        </form>
      </CardContent>
    </Card>
  );
}

function Feed({ channel }: { channel: Channel }) {
  const { t, i18n } = useTranslation();
  const [withdrawing, setWithdrawing] = useState<string | null>(null);
  const feed = useQuery({
    queryKey: ["feed", channel],
    queryFn: () =>
      call(
        api.GET("/api/v1/updates/releases", { params: { query: { channel } } }),
      ),
  });
  const withdraw = useApiMutation({
    mutationFn: (tag: string) =>
      call(
        api.DELETE("/api/v1/updates/releases/{tag}", {
          params: { path: { tag } },
        }),
      ),
    success: t("updates.withdrawn"),
    invalidate: [["feed"]],
    onSuccess: () => setWithdrawing(null),
  });
  if (feed.isPending) return <LoadingBlock />;
  if (feed.error)
    return (
      <ErrorBlock error={feed.error} onRetry={() => void feed.refetch()} />
    );
  if (feed.data.length === 0)
    return <EmptyBlock text={t("updates.emptyFeed")} />;
  return (
    <div className="grid gap-3" data-testid={`feed-${channel}`}>
      {feed.data.map((release) => (
        <Card
          key={release.tag_name}
          className="gap-3 py-4"
          data-testid={`release-${release.tag_name}`}
        >
          <CardHeader>
            <CardTitle className="flex flex-wrap items-center gap-2">
              {release.name}
              <code className="text-muted-foreground text-xs font-normal">
                {release.tag_name}
              </code>
              {release.prerelease ? (
                <Badge variant="warning">{t("updates.prerelease")}</Badge>
              ) : null}
            </CardTitle>
            <CardDescription>
              {formatDateTime(release.published_at, i18n.language)}
            </CardDescription>
          </CardHeader>
          <CardContent className="grid gap-2">
            {release.body ? (
              <pre className="bg-muted max-h-40 overflow-auto rounded-md p-2 text-xs whitespace-pre-wrap">
                {release.body}
              </pre>
            ) : null}
            <ul className="grid gap-1 text-xs">
              {release.assets.map((a) => (
                <li key={a.name} className="flex flex-wrap items-center gap-2">
                  <a
                    href={a.browser_download_url}
                    className="underline underline-offset-4"
                    rel="noreferrer noopener"
                    target="_blank"
                  >
                    {a.name}
                  </a>
                  <span className="text-muted-foreground">
                    {formatBytes(a.size, i18n.language)}
                  </span>
                  <code className="text-muted-foreground" title={a.digest}>
                    {a.digest.slice(0, 19)}…
                  </code>
                </li>
              ))}
            </ul>
            <div className="flex justify-end">
              <Button
                size="sm"
                variant="outline"
                onClick={() => setWithdrawing(release.tag_name)}
              >
                <Trash2 /> {t("updates.withdraw")}
              </Button>
            </div>
          </CardContent>
        </Card>
      ))}
      <ConfirmDialog
        open={withdrawing !== null}
        onOpenChange={(open) => !open && setWithdrawing(null)}
        title={t("updates.withdrawTitle")}
        description={t("updates.withdrawHint", { tag: withdrawing ?? "" })}
        confirmLabel={t("updates.withdraw")}
        pending={withdraw.isPending}
        onConfirm={() => withdrawing && withdraw.mutate(withdrawing)}
      />
    </div>
  );
}

export function UpdatesPage() {
  const { t } = useTranslation();
  return (
    <>
      <PageHeader
        title={t("nav.updates")}
        description={t("updates.description")}
      />
      <div className="grid gap-6 xl:grid-cols-2">
        <PublishForm />
        <Card>
          <CardHeader>
            <CardTitle>{t("updates.feed")}</CardTitle>
            <CardDescription>{t("updates.feedHint")}</CardDescription>
          </CardHeader>
          <CardContent>
            <Tabs defaultValue="stable">
              <TabsList>
                {CHANNELS.map((c) => (
                  <TabsTrigger key={c} value={c}>
                    {t(`updates.channels.${c}`)}
                  </TabsTrigger>
                ))}
              </TabsList>
              {CHANNELS.map((c) => (
                <TabsContent key={c} value={c}>
                  <Feed channel={c} />
                </TabsContent>
              ))}
            </Tabs>
          </CardContent>
        </Card>
      </div>
    </>
  );
}
