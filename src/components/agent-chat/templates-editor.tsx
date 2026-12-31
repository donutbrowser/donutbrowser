import { useId, useState } from "react";
import { useTranslation } from "react-i18next";
import { SidebarToggle } from "@/components/agent-shell";
import {
  columnsInvalid,
  OutputColumns,
} from "@/components/agent-tasks/output-columns";
import { PaneHeader } from "@/components/agent-tasks/parts";
import { Button } from "@/components/ui/button";
import { FadingScrollArea } from "@/components/ui/fading-scroll-area";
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
import { MAX_PROMPT_CHARS } from "@/lib/agent-tasks";
import {
  TEMPLATE_FIELD_TYPES,
  type TemplateFieldType,
} from "@/lib/agent-templates";
import {
  editorPrompt,
  MAX_TEMPLATE_DESCRIPTION,
  MAX_TEMPLATE_FIELDS,
  MAX_TEMPLATE_NAME,
  type OwnTemplate,
  type OwnTemplateDraft,
  storedPrompt,
} from "@/lib/agent-templates-own";
import {
  createOwnTemplate,
  updateOwnTemplate,
} from "@/lib/agent-templates-store";
import { translateBackendError } from "@/lib/backend-errors";
import { showErrorToast, showSuccessToast } from "@/lib/toast-utils";

const EMPTY: OwnTemplateDraft = {
  name: "",
  description: "",
  prompt: "",
  fields: [],
  columns: [],
  effort: null,
};

const LABEL = "text-xs font-medium text-muted-foreground";

/** An own template: its name, its task with "[blanks]", and its columns. */
export function TemplateEditor({
  template,
  draft,
  onDone,
}: {
  /** None for a new template. */
  template: OwnTemplate | null;
  /** A new one from a chat or a routine. */
  draft: OwnTemplateDraft | null;
  onDone: (saved: boolean) => void;
}) {
  const { t } = useTranslation();
  const formId = useId();
  const initial = template ?? draft ?? EMPTY;
  const [name, setName] = useState(initial.name);
  const [description, setDescription] = useState(initial.description);
  const [text, setText] = useState(() =>
    editorPrompt(initial.prompt, initial.fields),
  );
  // The types stay with their labels while the words around them change.
  const [known, setKnown] = useState(initial.fields);
  const [columns, setColumns] = useState(initial.columns);
  const [saving, setSaving] = useState(false);
  const { prompt, fields } = storedPrompt(text, known);
  const canSave =
    !saving &&
    name.trim().length > 0 &&
    prompt.length > 0 &&
    fields.length <= MAX_TEMPLATE_FIELDS &&
    !columnsInvalid(columns);

  const save = async () => {
    if (!canSave) return;
    setSaving(true);
    const next: OwnTemplateDraft = {
      name: name.trim(),
      description: description.trim(),
      prompt,
      fields,
      columns: columns.map((column) => ({
        ...column,
        name: column.name.trim(),
      })),
      effort: initial.effort,
    };
    try {
      if (template) await updateOwnTemplate(template.id, next);
      else await createOwnTemplate(next);
      showSuccessToast(t("agent.templates.saved"));
      onDone(true);
    } catch (error) {
      showErrorToast(translateBackendError(t, error));
      setSaving(false);
    }
  };

  return (
    <section
      data-slot="agent-template-editor"
      className="flex min-h-0 min-w-0 flex-1 flex-col gap-3"
    >
      <PaneHeader
        lead={<SidebarToggle />}
        title={template ? template.name : t("agent.templates.new")}
      />
      <FadingScrollArea className="-mx-1 min-h-0 flex-1 px-1">
        <form
          className="mx-auto flex w-full max-w-2xl flex-col gap-4 py-1"
          onSubmit={(event) => {
            event.preventDefault();
            void save();
          }}
        >
          <div className="flex flex-col gap-1.5">
            <Label htmlFor={`${formId}-name`} className={LABEL}>
              {t("agent.templates.name")}
            </Label>
            <Input
              id={`${formId}-name`}
              autoFocus
              value={name}
              maxLength={MAX_TEMPLATE_NAME}
              data-slot="agent-template-name"
              onChange={(event) => {
                setName(event.target.value);
              }}
            />
          </div>
          <div className="flex flex-col gap-1.5">
            <Label htmlFor={`${formId}-description`} className={LABEL}>
              {t("agent.templates.description")}
            </Label>
            <Input
              id={`${formId}-description`}
              value={description}
              maxLength={MAX_TEMPLATE_DESCRIPTION}
              data-slot="agent-template-description"
              onChange={(event) => {
                setDescription(event.target.value);
              }}
            />
          </div>
          <div className="flex flex-col gap-1.5">
            <Label htmlFor={`${formId}-prompt`} className={LABEL}>
              {t("agent.templates.prompt")}
            </Label>
            <Textarea
              id={`${formId}-prompt`}
              rows={6}
              value={text}
              maxLength={MAX_PROMPT_CHARS}
              aria-describedby={`${formId}-prompt-hint`}
              data-slot="agent-template-text"
              className="max-h-96 min-h-36 resize-none px-3.5 py-3 leading-6 field-sizing-content"
              onChange={(event) => {
                setText(event.target.value);
              }}
            />
            <p
              id={`${formId}-prompt-hint`}
              className="text-xs text-muted-foreground"
            >
              {t("agent.templates.promptHint")}
            </p>
          </div>
          {fields.length > 0 && (
            <div className="flex flex-col gap-1.5">
              <span className={LABEL}>{t("agent.templates.fields")}</span>
              <ul className="flex flex-col gap-1.5">
                {fields.map((field) => (
                  <li
                    key={field.key}
                    data-field={field.key}
                    className="flex items-center gap-2"
                  >
                    <span className="min-w-0 flex-1 truncate text-sm">
                      {field.label}
                    </span>
                    <Select
                      value={field.type}
                      onValueChange={(type) => {
                        setKnown([
                          ...known.filter((item) => item.label !== field.label),
                          { ...field, type: type as TemplateFieldType },
                        ]);
                      }}
                    >
                      <SelectTrigger
                        size="sm"
                        aria-label={t("agent.templates.fieldType", {
                          name: field.label,
                        })}
                        data-slot="agent-template-field-type"
                        className="h-8 w-32 text-xs"
                      >
                        <SelectValue />
                      </SelectTrigger>
                      <SelectContent>
                        {TEMPLATE_FIELD_TYPES.map((type) => (
                          <SelectItem
                            key={type}
                            value={type}
                            className="text-xs"
                          >
                            {t(`agent.templates.fieldTypes.${type}`)}
                          </SelectItem>
                        ))}
                      </SelectContent>
                    </Select>
                  </li>
                ))}
              </ul>
              {fields.length > MAX_TEMPLATE_FIELDS && (
                <p className="text-xs text-destructive-text">
                  {t("agent.templates.tooManyFields", {
                    max: MAX_TEMPLATE_FIELDS,
                  })}
                </p>
              )}
            </div>
          )}
          <div className="flex flex-col gap-1.5">
            <span className={LABEL}>{t("agent.templates.columns")}</span>
            <OutputColumns columns={columns} onChange={setColumns} />
          </div>
          <div className="flex flex-wrap items-center gap-2">
            <p className="min-w-0 flex-1 text-xs text-muted-foreground">
              {template?.shared
                ? t("agent.templates.savedShared")
                : t("agent.templates.savedLocal")}
            </p>
            <Button
              type="button"
              variant="subtle"
              size="sm"
              data-slot="agent-template-cancel"
              className="h-8 rounded-lg text-xs"
              onClick={() => {
                onDone(false);
              }}
            >
              {t("common.buttons.cancel")}
            </Button>
            <RippleButton
              type="submit"
              size="sm"
              disabled={!canSave}
              data-slot="agent-template-save"
              className="h-8 rounded-lg text-xs"
            >
              {saving ? t("common.buttons.saving") : t("common.buttons.save")}
            </RippleButton>
          </div>
        </form>
      </FadingScrollArea>
    </section>
  );
}
