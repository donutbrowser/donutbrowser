/**
 * Templates the person made: kept sealed on this computer, or shared with the
 * team through Donut cloud. In the editor a part that changes is written as
 * "[City]"; the stored prompt names it as `{{city}}` with a field, like the
 * templates of the library.
 *
 * Free of runtime app imports, so `agent-templates-own.test.mjs` loads it.
 */
import type { TemplateColumn, TemplateFieldType } from "./agent-templates.ts";

export interface OwnTemplateField {
  key: string;
  type: TemplateFieldType;
  required: boolean;
  label: string;
}

export interface OwnTemplateDraft {
  name: string;
  description: string;
  prompt: string;
  fields: OwnTemplateField[];
  columns: TemplateColumn[];
  effort: "fast" | "standard" | "thorough" | null;
}

/** Mirrors `OwnTemplate` in `src-tauri/src/agent_tasks/templates.rs`. */
export interface OwnTemplate extends OwnTemplateDraft {
  id: string;
  updatedAt: string | null;
  /** It is in Donut cloud, and the team sees it. */
  shared: boolean;
  editable: boolean;
  /** Who shared it, for a template of someone else. */
  author: string | null;
}

export interface OwnTemplates {
  templates: OwnTemplate[];
  /** The account is in a team whose cloud keeps templates. */
  canShare: boolean;
}

export const MAX_TEMPLATE_NAME = 120;
export const MAX_TEMPLATE_DESCRIPTION = 200;
export const MAX_TEMPLATE_FIELDS = 20;
export const MAX_FIELD_LABEL = 60;

const BLANK = /\[([^[\]\n]+)\]/g;

/** A key for a label: "Target price" is `targetPrice`, "Город" is `field1`. */
function keyFor(label: string, index: number, taken: ReadonlySet<string>) {
  const words = label
    .normalize("NFD")
    .replace(/\p{M}+/gu, "")
    .split(/[^A-Za-z0-9]+/)
    .filter(Boolean);
  const camel = words
    .map((word, at) =>
      at === 0
        ? word.toLowerCase()
        : word[0].toUpperCase() + word.slice(1).toLowerCase(),
    )
    .join("")
    .slice(0, 40);
  const base = /^[a-z]/.test(camel) ? camel : `field${index + 1}`;
  let key = base;
  for (let n = 2; taken.has(key); n += 1) key = `${base}${n}`;
  return key;
}

/** The parts in square brackets, each label once, in their order. */
export function blankLabels(text: string): string[] {
  return [
    ...new Set(
      [...text.matchAll(BLANK)]
        .map((hit) => hit[1].trim().slice(0, MAX_FIELD_LABEL))
        .filter(Boolean),
    ),
  ];
}

/**
 * What the editor holds as a stored prompt and its fields. `known` keeps the
 * type, and the key where it can, of a field that was there before.
 */
export function storedPrompt(
  text: string,
  known: readonly OwnTemplateField[],
): { prompt: string; fields: OwnTemplateField[] } {
  const taken = new Set<string>();
  const fields = blankLabels(text).map((label, index) => {
    const before = known.find((field) => field.label === label);
    const key =
      before && before.key !== "" && !taken.has(before.key)
        ? before.key
        : keyFor(label, index, taken);
    taken.add(key);
    return {
      key,
      type: before?.type ?? "text",
      required: true,
      label,
    } as const;
  });
  const keys = new Map(fields.map((field) => [field.label, field.key]));
  const prompt = text.replace(BLANK, (whole, inner: string) => {
    const key = keys.get(inner.trim().slice(0, MAX_FIELD_LABEL));
    return key ? `{{${key}}}` : whole;
  });
  return { prompt: prompt.trim(), fields };
}

/** A stored prompt as the editor shows it, its fields as "[Label]". */
export function editorPrompt(
  prompt: string,
  fields: readonly OwnTemplateField[],
): string {
  const labels = new Map(fields.map((field) => [field.key, field.label]));
  return prompt.replace(/\{\{([A-Za-z][A-Za-z0-9]*)\}\}/g, (whole, key) =>
    labels.has(key) ? `[${labels.get(key)}]` : whole,
  );
}

/** A template from a chat's task or a routine: its words, without its place. */
export function templateFromTask(task: {
  name: string;
  prompt: string;
  startUrl: string | null;
  effort: OwnTemplateDraft["effort"];
  output: { columns: TemplateColumn[] } | null;
}): OwnTemplateDraft {
  // The task may name no site, because it began on one.
  const prompt =
    task.startUrl && !/https?:\/\//.test(task.prompt)
      ? `${task.startUrl}\n${task.prompt}`
      : task.prompt;
  return {
    name: task.name,
    description: "",
    ...storedPrompt(prompt, []),
    columns: task.output?.columns ?? [],
    effort: task.effort,
  };
}
