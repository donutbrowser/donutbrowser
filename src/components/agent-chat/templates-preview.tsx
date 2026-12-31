import {
  type ReactNode,
  useEffect,
  useEffectEvent,
  useMemo,
  useRef,
  useState,
} from "react";
import { useTranslation } from "react-i18next";
import {
  LuArrowLeft,
  LuCheck,
  LuHand,
  LuMinus,
  LuPencil,
  LuRepeat,
  LuTrash2,
  LuUser,
  LuUsers,
} from "react-icons/lu";
import { TemplateFields } from "@/components/agent-chat/templates-fields";
import {
  type GalleryColumn,
  type GalleryTemplate,
} from "@/components/agent-chat/templates-items";
import { SidebarToggle } from "@/components/agent-shell";
import {
  PaneHeader,
  useNumber,
  useScheduleWords,
} from "@/components/agent-tasks/parts";
import { DeleteConfirmationDialog } from "@/components/delete-confirmation-dialog";
import { AnimatedSwitch } from "@/components/ui/animated-switch";
import { Button } from "@/components/ui/button";
import { FadingScrollArea } from "@/components/ui/fading-scroll-area";
import { Label } from "@/components/ui/label";
import { RippleButton } from "@/components/ui/ripple";
import { localTimezone } from "@/lib/agent-tasks";
import { listItems } from "@/lib/agent-templates";
import {
  deleteOwnTemplate,
  shareOwnTemplate,
} from "@/lib/agent-templates-store";
import { translateBackendError } from "@/lib/backend-errors";
import { showErrorToast, showSuccessToast } from "@/lib/toast-utils";
import { cn } from "@/lib/utils";

/**
 * The prompt as it will be sent: a value stands out, a field without one is
 * the blank it leaves.
 */
function PromptPreview({
  item,
  values,
}: {
  item: GalleryTemplate;
  values: Readonly<Record<string, string>>;
}) {
  const parts = useMemo(() => {
    const byKey = new Map(item.fields.map((field) => [field.key, field]));
    const out: { text: string; kind: "text" | "value" | "blank" }[] = [];
    let from = 0;
    for (const hit of item.prompt.matchAll(/\{\{([A-Za-z][A-Za-z0-9]*)\}\}/g)) {
      const field = byKey.get(hit[1]);
      if (!field) continue;
      out.push({ text: item.prompt.slice(from, hit.index), kind: "text" });
      const raw = (values[field.key] ?? "").trim();
      const value = field.type === "list" ? listItems(raw).join(", ") : raw;
      out.push(
        value
          ? { text: value, kind: "value" }
          : { text: `[${field.label}]`, kind: "blank" },
      );
      from = hit.index + hit[0].length;
    }
    out.push({ text: item.prompt.slice(from), kind: "text" });
    return out;
  }, [item, values]);
  return (
    <p
      data-slot="agent-template-prompt"
      className="max-w-prose text-sm leading-6 break-words whitespace-pre-wrap"
    >
      {parts.map((part, index) =>
        part.kind === "text" ? (
          part.text
        ) : (
          // The parts of one prompt keep their places.
          <mark
            key={index}
            data-kind={part.kind}
            className={cn(
              "rounded bg-transparent font-medium",
              part.kind === "value"
                ? "text-primary-text"
                : "text-muted-foreground",
            )}
          >
            {part.text}
          </mark>
        ),
      )}
    </p>
  );
}

function SampleCell({ column, row }: { column: GalleryColumn; row: number }) {
  const { t, i18n } = useTranslation();
  const value = column.samples?.[row] ?? "";
  if (column.type === "bool") {
    // Some columns are a count in one template and a yes or no in another.
    const yes = value === "true" || (value !== "false" && row === 0);
    const Icon = yes ? LuCheck : LuMinus;
    return (
      <>
        <Icon
          className={cn("size-3.5", !yes && "text-muted-foreground")}
          aria-hidden="true"
        />
        <span className="sr-only">
          {yes ? t("agent.output.yes") : t("agent.output.no")}
        </span>
      </>
    );
  }
  if (/^\d{4}-\d{2}-\d{2}$/.test(value)) {
    return new Date(`${value}T12:00:00`).toLocaleDateString(i18n.language, {
      day: "numeric",
      month: "short",
      year: "numeric",
    });
  }
  return value.replace(/^https:\/\//, "");
}

/** Two invented rows, so the person sees what comes out before a run. */
function SampleTable({ columns }: { columns: readonly GalleryColumn[] }) {
  const { t } = useTranslation();
  const rows = columns.some((column) => column.samples) ? [0, 1] : [];
  return (
    <div data-slot="agent-template-sample" className="-mx-3 overflow-x-auto">
      <table className="w-full text-left text-xs">
        <caption className="sr-only">{t("agent.templates.sample")}</caption>
        <thead>
          <tr className="text-muted-foreground">
            {columns.map((column) => (
              <th
                key={column.name}
                scope="col"
                className={cn(
                  "px-3 py-1.5 font-medium whitespace-nowrap",
                  column.type === "number" && "text-right",
                )}
              >
                {column.label}
              </th>
            ))}
          </tr>
        </thead>
        <tbody>
          {rows.map((row) => (
            <tr key={row}>
              {columns.map((column) => (
                <td
                  key={column.name}
                  className={cn(
                    "max-w-56 truncate px-3 py-1.5 whitespace-nowrap",
                    column.type === "number" && "text-right tabular-nums",
                  )}
                >
                  <SampleCell column={column} row={row} />
                </td>
              ))}
            </tr>
          ))}
        </tbody>
      </table>
    </div>
  );
}

function Fact({ icon, children }: { icon: ReactNode; children: ReactNode }) {
  return (
    <li className="flex items-center gap-2 text-xs text-muted-foreground">
      <span className="shrink-0 [&>svg]:size-3.5" aria-hidden="true">
        {icon}
      </span>
      <span>{children}</span>
    </li>
  );
}

function OwnActions({
  item,
  canShare,
  onEdit,
  onDeleted,
}: {
  item: GalleryTemplate;
  canShare: boolean;
  onEdit: () => void;
  onDeleted: () => void;
}) {
  const { t } = useTranslation();
  const [busy, setBusy] = useState(false);
  const [removing, setRemoving] = useState(false);
  const own = item.own;
  if (!own) return null;
  const act = async (work: () => Promise<void>) => {
    setBusy(true);
    try {
      await work();
    } catch (error) {
      showErrorToast(translateBackendError(t, error));
    } finally {
      setBusy(false);
    }
  };
  const switchId = `share-${own.id}`;
  return (
    <div className="flex flex-col gap-3">
      {own.editable && (canShare || own.shared) && (
        <div className="flex flex-col gap-1">
          <div className="flex items-center gap-2">
            <AnimatedSwitch
              id={switchId}
              checked={own.shared}
              disabled={busy}
              data-slot="agent-template-share"
              onCheckedChange={(shared) =>
                void act(async () => {
                  await shareOwnTemplate(own.id, shared);
                  showSuccessToast(
                    shared
                      ? t("agent.templates.sharedToast")
                      : t("agent.templates.unsharedToast"),
                  );
                })
              }
            />
            <Label htmlFor={switchId} className="text-xs">
              {t("agent.templates.share")}
            </Label>
          </div>
          <p className="max-w-prose text-xs text-muted-foreground">
            {t("agent.templates.shareHint")}
          </p>
        </div>
      )}
      {!own.editable && own.author && (
        <p className="text-xs text-muted-foreground">
          {t("agent.templates.by", { author: own.author })}
        </p>
      )}
      {own.editable && (
        <div className="-ml-2 flex items-center gap-1">
          <Button
            type="button"
            variant="subtle"
            size="sm"
            data-slot="agent-template-edit"
            className="h-8 gap-1.5 rounded-lg px-2 text-xs"
            onClick={onEdit}
          >
            <LuPencil className="size-3.5" aria-hidden="true" />
            {t("common.buttons.edit")}
          </Button>
          <Button
            type="button"
            variant="subtle"
            size="sm"
            data-slot="agent-template-delete"
            className="h-8 gap-1.5 rounded-lg px-2 text-xs hover:bg-destructive/10 hover:text-destructive-text"
            onClick={() => {
              setRemoving(true);
            }}
          >
            <LuTrash2 className="size-3.5" aria-hidden="true" />
            {t("common.buttons.delete")}
          </Button>
        </div>
      )}
      <DeleteConfirmationDialog
        isOpen={removing}
        isLoading={busy}
        onClose={() => {
          setRemoving(false);
        }}
        onConfirm={() =>
          act(async () => {
            await deleteOwnTemplate(own.id);
            setRemoving(false);
            onDeleted();
          })
        }
        title={t("agent.templates.deleteTitle", { name: own.name })}
        description={
          own.shared
            ? t("agent.templates.deleteShared")
            : t("agent.templates.deleteLocal")
        }
        confirmButtonText={t("common.buttons.delete")}
      />
    </div>
  );
}

/** One template: its fields, the prompt they fill, and what comes out. */
export function TemplatePreview({
  item,
  canShare,
  onBack,
  onUse,
  onEdit,
}: {
  item: GalleryTemplate;
  canShare: boolean;
  onBack: () => void;
  onUse: (values: Readonly<Record<string, string>>) => void;
  onEdit: () => void;
}) {
  const { t } = useTranslation();
  const _format = useNumber();
  const scheduleWords = useScheduleWords();
  const [values, setValues] = useState<Record<string, string>>({});
  const formRef = useRef<HTMLFormElement>(null);

  // The first field, else the button that goes on: Enter is enough.
  useEffect(() => {
    formRef.current
      ?.querySelector<HTMLElement>(
        '[data-slot="agent-template-field"], [data-slot="agent-template-use"]',
      )
      ?.focus();
  }, []);

  // Escape goes back to the list, unless something open here takes it first.
  const back = useEffectEvent(onBack);
  useEffect(() => {
    const onKey = (event: KeyboardEvent) => {
      if (
        event.key !== "Escape" ||
        event.defaultPrevented ||
        document.querySelector(
          '[role="dialog"], [role="alertdialog"], [role="listbox"], [data-radix-popper-content-wrapper]',
        )
      ) {
        return;
      }
      event.preventDefault();
      back();
    };
    window.addEventListener("keydown", onKey, true);
    return () => {
      window.removeEventListener("keydown", onKey, true);
    };
  }, []);

  const sampled = item.columns.some((column) => column.samples);

  return (
    <section
      data-slot="agent-template-preview"
      data-template={item.key}
      className="@container flex min-h-0 min-w-0 flex-1 flex-col gap-3"
    >
      <PaneHeader
        lead={
          <>
            <SidebarToggle />
            <Button
              type="button"
              variant="subtle"
              size="sm"
              data-slot="agent-template-back"
              aria-label={t("agent.templates.back")}
              title={t("agent.templates.back")}
              className="size-8 shrink-0 rounded-xl p-0"
              onClick={onBack}
            >
              <LuArrowLeft className="size-4" aria-hidden="true" />
            </Button>
          </>
        }
        title={item.title}
      />
      <FadingScrollArea className="-mx-1 min-h-0 flex-1 px-1">
        <div className="mx-auto grid w-full max-w-4xl grid-cols-1 gap-x-10 gap-y-6 pb-4 @[44rem]:grid-cols-[minmax(0,17rem)_minmax(0,1fr)]">
          <form
            ref={formRef}
            className="flex min-w-0 flex-col gap-4"
            onSubmit={(event) => {
              event.preventDefault();
              onUse(values);
            }}
          >
            {item.description && (
              <p className="text-sm text-muted-foreground">
                {item.description}
              </p>
            )}
            {item.fields.length > 0 && (
              <TemplateFields
                fields={item.fields}
                values={values}
                onChange={(key, value) => {
                  setValues((current) => ({ ...current, [key]: value }));
                }}
              />
            )}
            <div className="flex flex-col gap-1.5">
              <RippleButton
                type="submit"
                size="sm"
                data-slot="agent-template-use"
                className="h-9 rounded-xl text-sm"
              >
                {t("agent.templates.use")}
              </RippleButton>
            </div>
            <ul
              data-slot="agent-template-facts"
              className="flex flex-col gap-1.5"
            >
              {item.scope && (
                <Fact icon={item.scope === "each" ? <LuUsers /> : <LuUser />}>
                  {t(`agent.templates.scope.${item.scope}`)}
                </Fact>
              )}
              {item.asksFirst && (
                <Fact icon={<LuHand />}>
                  {t("agent.templates.asksFirstHint")}
                </Fact>
              )}
              {item.schedule && (
                <Fact icon={<LuRepeat />}>
                  <span data-slot="agent-template-schedule">
                    {scheduleWords({
                      cron: item.schedule,
                      timezone: localTimezone(),
                    })}
                  </span>
                </Fact>
              )}
            </ul>
            <OwnActions
              item={item}
              canShare={canShare}
              onEdit={onEdit}
              onDeleted={onBack}
            />
          </form>
          <div className="flex min-w-0 flex-col gap-6">
            <div className="flex flex-col gap-1.5">
              <h4 className="text-xs font-medium text-muted-foreground">
                {t("agent.templates.prompt")}
              </h4>
              <PromptPreview item={item} values={values} />
            </div>
            {item.columns.length > 0 && (
              <div className="flex flex-col gap-1.5">
                <h4 className="flex items-baseline gap-2 text-xs font-medium text-muted-foreground">
                  {sampled
                    ? t("agent.templates.result")
                    : t("agent.templates.columns")}
                  {sampled && (
                    <span className="font-normal">
                      {t("agent.templates.sample")}
                    </span>
                  )}
                </h4>
                <SampleTable columns={item.columns} />
              </div>
            )}
          </div>
        </div>
      </FadingScrollArea>
    </section>
  );
}
