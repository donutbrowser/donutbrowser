import type { Repeat } from "@/components/agent-tasks/repeat-picker";
import { localTimezone } from "@/lib/agent-tasks";
import type { TemplateLibraryText } from "@/lib/agent-template-texts";
import {
  AGENT_TEMPLATES,
  type AgentTemplate,
  emptyFields,
  fillPrompt,
  type TemplateCategory,
  type TemplateColumn,
  type TemplateField,
  type TemplateScope,
} from "@/lib/agent-templates";
import type { OwnTemplate } from "@/lib/agent-templates-own";

export interface GalleryField extends TemplateField {
  label: string;
  example: string;
}

export interface GalleryColumn extends TemplateColumn {
  label: string;
  /** Invented values for the example table; none for an own template. */
  samples: readonly string[] | null;
}

/** One template as the gallery shows it, from the library or the person. */
export interface GalleryTemplate {
  key: string;
  title: string;
  description: string;
  prompt: string;
  fields: GalleryField[];
  columns: GalleryColumn[];
  sites: readonly string[];
  marks: string[];
  icon: string | null;
  category: TemplateCategory | null;
  scope: TemplateScope | null;
  schedule: string | null;
  asksFirst: boolean;
  credits: readonly [number, number] | null;
  slug: string | null;
  own: OwnTemplate | null;
}

/** A column's words: the template's own, else the ones many templates share. */
function columnText(library: TemplateLibraryText, id: string, name: string) {
  return library.columns[`${id}.${name}`] ?? library.columns[name];
}

export function libraryItem(
  template: AgentTemplate,
  library: TemplateLibraryText,
): GalleryTemplate {
  const text = library.texts[template.id];
  return {
    ...template,
    key: template.id,
    title: text.title,
    description: text.description,
    prompt: text.prompt,
    fields: template.fields.map((field) => ({
      ...field,
      ...text.fields[field.key],
    })),
    columns: template.columns.map((column) => ({
      ...column,
      ...columnText(library, template.id, column.name),
    })),
    own: null,
  };
}

export function libraryItems(library: TemplateLibraryText): GalleryTemplate[] {
  return AGENT_TEMPLATES.map((template) => libraryItem(template, library));
}

export function ownItem(own: OwnTemplate): GalleryTemplate {
  return {
    key: `own:${own.id}`,
    title: own.name,
    description: own.description,
    prompt: own.prompt,
    fields: own.fields.map((field) => ({ ...field, example: "" })),
    columns: own.columns.map((column) => ({
      ...column,
      label: column.name,
      samples: null,
    })),
    sites: [],
    marks: [],
    icon: null,
    category: null,
    scope: null,
    schedule: null,
    asksFirst: false,
    credits: null,
    slug: null,
    own,
  };
}

/** What a chosen template puts in the box of a new chat. */
export interface PickedTemplate {
  text: string;
  /** The fields without a value, as the text shows them. */
  blanks: string[];
  name: string;
  repeat: Repeat;
  effort: OwnTemplate["effort"];
  columns: TemplateColumn[];
}

export function pickedTemplate(
  item: GalleryTemplate,
  values: Readonly<Record<string, string>>,
  canSchedule: boolean,
): PickedTemplate {
  const text = fillPrompt(item.prompt, item.fields, values);
  return {
    text,
    blanks: emptyFields(item.fields, values).filter((blank) =>
      text.includes(blank),
    ),
    name: item.title,
    // A plan without schedules starts the task once.
    repeat:
      item.schedule && canSchedule
        ? {
            kind: "schedule",
            schedule: { cron: item.schedule, timezone: localTimezone() },
          }
        : { kind: "once" },
    effort: item.own?.effort ?? null,
    // The labels, because the prompt names the columns by them.
    columns: item.columns.map(({ label, type, count }) => ({
      name: label,
      type,
      ...(count && { count }),
    })),
  };
}
