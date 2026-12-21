import { useEffect, useId, useState } from "react";
import { useTranslation } from "react-i18next";
import { SegmentedControl } from "@/components/settings/settings-primitives";
import { AnimatedSwitch } from "@/components/ui/animated-switch";
import { Button } from "@/components/ui/button";
import {
  Dialog,
  DialogContent,
  DialogDescription,
  DialogFooter,
  DialogHeader,
  DialogTitle,
} from "@/components/ui/dialog";
import { FadingScrollArea } from "@/components/ui/fading-scroll-area";
import { SoftFields } from "@/components/ui/field-variant";
import { Input } from "@/components/ui/input";
import { Label } from "@/components/ui/label";
import { RippleButton } from "@/components/ui/ripple";
import {
  Select,
  SelectContent,
  SelectItem,
  SelectTrigger,
  SelectValue,
} from "@/components/ui/select";
import { Textarea } from "@/components/ui/textarea";
import { translateBackendError } from "@/lib/backend-errors";
import {
  pad2,
  type Scenario,
  type Schedule,
  scenarioName,
  sessionTestsApi,
  type TaskDraft,
} from "@/lib/session-tests";
import { showErrorToast, showSuccessToast } from "@/lib/toast-utils";
import type { BrowserProfile, GroupWithCount } from "@/types";

function Field({
  id,
  label,
  hint,
  children,
}: {
  id: string;
  label: string;
  hint?: string;
  children: React.ReactNode;
}) {
  return (
    <div className="flex flex-col gap-1.5">
      <Label htmlFor={id} className="text-xs font-medium">
        {label}
      </Label>
      {children}
      {hint && <p className="text-xs text-muted-foreground">{hint}</p>}
    </div>
  );
}

function numberOr(value: string, fallback: number): number {
  const parsed = Number.parseInt(value, 10);
  return Number.isFinite(parsed) ? parsed : fallback;
}

export function TaskEditorDialog({
  draft,
  onClose,
  onSaved,
  profiles,
  groups,
  scenarios,
}: {
  draft: TaskDraft | null;
  onClose: () => void;
  onSaved: () => void;
  profiles: BrowserProfile[];
  groups: GroupWithCount[];
  scenarios: Scenario[];
}) {
  const { t } = useTranslation();
  const ids = {
    name: useId(),
    target: useId(),
    scenario: useId(),
    domains: useId(),
    interval: useId(),
    daily: useId(),
    concurrency: useId(),
    retries: useId(),
    limit: useId(),
    headless: useId(),
  };
  const [form, setForm] = useState<TaskDraft | null>(draft);
  const [domains, setDomains] = useState("");
  const [saving, setSaving] = useState(false);

  useEffect(() => {
    setForm(draft);
    setDomains(draft?.allowed_domains.join("\n") ?? "");
  }, [draft]);

  if (!form) return null;
  const update = (patch: Partial<TaskDraft>) =>
    setForm((prev) => (prev ? { ...prev, ...patch } : prev));
  const setSchedule = (schedule: Schedule) => update({ schedule });

  const save = async () => {
    setSaving(true);
    try {
      await sessionTestsApi.saveTask({
        ...form,
        allowed_domains: domains
          .split(/[\n,]/)
          .map((line) => line.trim())
          .filter(Boolean),
      });
      showSuccessToast(t("sessionTests.taskEditor.saved"));
      onSaved();
      onClose();
    } catch (error) {
      showErrorToast(translateBackendError(t, error));
    } finally {
      setSaving(false);
    }
  };

  const targets =
    form.target.kind === "profile"
      ? profiles.map((p) => ({ id: p.id, name: p.name }))
      : groups.map((g) => ({ id: g.id, name: g.name }));
  const time =
    form.schedule.kind === "daily"
      ? `${pad2(form.schedule.hour)}:${pad2(form.schedule.minute)}`
      : "09:00";

  return (
    <Dialog open onOpenChange={(open) => !open && onClose()}>
      <DialogContent className="flex max-h-[85vh] max-w-xl flex-col">
        <DialogHeader>
          <DialogTitle>
            {form.id
              ? t("sessionTests.taskEditor.titleEdit")
              : t("sessionTests.taskEditor.titleNew")}
          </DialogTitle>
          <DialogDescription>
            {t("sessionTests.taskEditor.description")}
          </DialogDescription>
        </DialogHeader>
        <FadingScrollArea className="-mx-1 min-h-0 flex-1 px-1">
          <SoftFields>
            <div className="flex flex-col gap-4 py-1">
              <Field id={ids.name} label={t("common.labels.name")}>
                <Input
                  id={ids.name}
                  value={form.name}
                  placeholder={t("sessionTests.taskEditor.namePlaceholder")}
                  onChange={(e) => update({ name: e.target.value })}
                />
              </Field>
              <div className="flex flex-col gap-1.5">
                <span className="text-xs font-medium">
                  {t("sessionTests.taskEditor.target")}
                </span>
                <SegmentedControl
                  label={t("sessionTests.taskEditor.target")}
                  value={form.target.kind}
                  onValueChange={(kind) => update({ target: { kind, id: "" } })}
                  options={[
                    {
                      value: "profile",
                      label: t("sessionTests.taskEditor.profile"),
                    },
                    {
                      value: "group",
                      label: t("sessionTests.taskEditor.group"),
                    },
                  ]}
                />
                <Select
                  value={form.target.id}
                  onValueChange={(id) =>
                    update({ target: { kind: form.target.kind, id } })
                  }
                >
                  <SelectTrigger
                    id={ids.target}
                    aria-label={t("sessionTests.taskEditor.target")}
                    className="h-9 w-full text-sm"
                  >
                    <SelectValue
                      placeholder={t("sessionTests.taskEditor.chooseTarget")}
                    />
                  </SelectTrigger>
                  <SelectContent>
                    {targets.map((target) => (
                      <SelectItem key={target.id} value={target.id}>
                        {target.name}
                      </SelectItem>
                    ))}
                  </SelectContent>
                </Select>
              </div>
              <Field
                id={ids.scenario}
                label={t("sessionTests.taskEditor.scenario")}
              >
                <Select
                  value={form.scenario_id}
                  onValueChange={(scenario_id) => update({ scenario_id })}
                >
                  <SelectTrigger id={ids.scenario} className="h-9 w-full">
                    <SelectValue />
                  </SelectTrigger>
                  <SelectContent>
                    {scenarios.map((scenario) => (
                      <SelectItem key={scenario.id} value={scenario.id}>
                        {scenarioName(t, scenario)}
                      </SelectItem>
                    ))}
                  </SelectContent>
                </Select>
              </Field>
              <Field
                id={ids.domains}
                label={t("sessionTests.taskEditor.allowedDomains")}
                hint={t("sessionTests.taskEditor.allowedDomainsHint")}
              >
                <Textarea
                  id={ids.domains}
                  rows={4}
                  className="font-mono text-xs"
                  value={domains}
                  placeholder={"example.com\n*.example.com\nexample.org:8443"}
                  onChange={(e) => setDomains(e.target.value)}
                />
              </Field>
              <div className="flex flex-col gap-1.5">
                <span className="text-xs font-medium">
                  {t("sessionTests.taskEditor.schedule")}
                </span>
                <SegmentedControl
                  label={t("sessionTests.taskEditor.schedule")}
                  value={form.schedule.kind}
                  onValueChange={(kind) =>
                    setSchedule(
                      kind === "interval"
                        ? { kind, minutes: 60 }
                        : kind === "daily"
                          ? { kind, hour: 9, minute: 0 }
                          : { kind: "manual" },
                    )
                  }
                  options={[
                    {
                      value: "manual",
                      label: t("sessionTests.schedule.manual"),
                    },
                    {
                      value: "interval",
                      label: t("sessionTests.taskEditor.interval"),
                    },
                    {
                      value: "daily",
                      label: t("sessionTests.taskEditor.daily"),
                    },
                  ]}
                />
                {form.schedule.kind === "interval" && (
                  <div className="flex items-center gap-2">
                    <Label htmlFor={ids.interval} className="text-xs">
                      {t("sessionTests.taskEditor.intervalMinutes")}
                    </Label>
                    <Input
                      id={ids.interval}
                      type="number"
                      min={5}
                      max={10080}
                      className="h-8 w-28"
                      value={form.schedule.minutes}
                      onChange={(e) =>
                        setSchedule({
                          kind: "interval",
                          minutes: numberOr(e.target.value, 60),
                        })
                      }
                    />
                  </div>
                )}
                {form.schedule.kind === "daily" && (
                  <div className="flex items-center gap-2">
                    <Label htmlFor={ids.daily} className="text-xs">
                      {t("sessionTests.taskEditor.dailyTime")}
                    </Label>
                    <Input
                      id={ids.daily}
                      type="time"
                      className="h-8 w-32"
                      value={time}
                      onChange={(e) => {
                        const [hour, minute] = e.target.value
                          .split(":")
                          .map((part) => numberOr(part, 0));
                        setSchedule({ kind: "daily", hour, minute });
                      }}
                    />
                  </div>
                )}
              </div>
              <div className="grid grid-cols-3 gap-3">
                <Field
                  id={ids.concurrency}
                  label={t("sessionTests.taskEditor.concurrency")}
                >
                  <Input
                    id={ids.concurrency}
                    type="number"
                    min={1}
                    max={8}
                    value={form.concurrency}
                    onChange={(e) =>
                      update({ concurrency: numberOr(e.target.value, 1) })
                    }
                  />
                </Field>
                <Field
                  id={ids.retries}
                  label={t("sessionTests.taskEditor.retries")}
                >
                  <Input
                    id={ids.retries}
                    type="number"
                    min={0}
                    max={5}
                    value={form.retries}
                    onChange={(e) =>
                      update({ retries: numberOr(e.target.value, 0) })
                    }
                  />
                </Field>
                <Field
                  id={ids.limit}
                  label={t("sessionTests.taskEditor.timeLimit")}
                >
                  <Input
                    id={ids.limit}
                    type="number"
                    min={10}
                    max={3600}
                    value={form.time_limit_secs}
                    onChange={(e) =>
                      update({
                        time_limit_secs: numberOr(e.target.value, 300),
                      })
                    }
                  />
                </Field>
              </div>
              <p className="-mt-2 text-xs text-muted-foreground">
                {t("sessionTests.taskEditor.limitsHint")}
              </p>
              <div className="flex items-center justify-between gap-4">
                <div className="flex flex-col gap-0.5">
                  <Label htmlFor={ids.headless} className="text-sm">
                    {t("sessionTests.taskEditor.headless")}
                  </Label>
                  <p className="text-xs text-muted-foreground">
                    {t("sessionTests.taskEditor.headlessHint")}
                  </p>
                </div>
                <AnimatedSwitch
                  id={ids.headless}
                  checked={form.headless}
                  onCheckedChange={(headless) => update({ headless })}
                />
              </div>
            </div>
          </SoftFields>
        </FadingScrollArea>
        <DialogFooter>
          <Button variant="outline" size="sm" onClick={onClose}>
            {t("common.buttons.cancel")}
          </Button>
          <RippleButton
            size="sm"
            disabled={saving || !form.name.trim() || !form.target.id}
            onClick={() => void save()}
          >
            {saving ? t("common.buttons.saving") : t("common.buttons.save")}
          </RippleButton>
        </DialogFooter>
      </DialogContent>
    </Dialog>
  );
}
