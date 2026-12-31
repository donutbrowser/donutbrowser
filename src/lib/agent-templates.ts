/**
 * The library of agent tasks. The facts are in `templates/catalog.json`, the
 * words in `templates/text/<language>.json` (loaded one language at a time by
 * `agent-template-texts.ts`), and the column labels with sample values in
 * `templates/columns/<language>.json`. The icons are shapes in
 * `templates/marks.json` and `templates/lines.json`; the website has a copy.
 *
 * Free of app imports, so `agent-templates.test.mjs` and the E2E suites load
 * it directly.
 */
import catalog from "../../templates/catalog.json" with { type: "json" };
import featured from "../../templates/featured.json" with { type: "json" };

export const TEMPLATE_CATEGORIES = [
  "social",
  "sellers",
  "prices",
  "research",
  "monitoring",
  "office",
  "ads",
  "search",
  "travel",
  "support",
  "testing",
  "jobs",
  "property",
  "learning",
  "accounts",
  "health",
] as const;

export type TemplateCategory = (typeof TEMPLATE_CATEGORIES)[number];

/** One profile, or the same task in each profile of a group. */
export type TemplateScope = "one" | "each";

export const TEMPLATE_FIELD_TYPES = [
  "text",
  "url",
  "list",
  "country",
  "number",
] as const;

export type TemplateFieldType = (typeof TEMPLATE_FIELD_TYPES)[number];

export interface TemplateField {
  key: string;
  type: TemplateFieldType;
  required: boolean;
}

/** Mirrors `ColumnKind` in `src-tauri/src/agent_tasks/output.rs`. */
export interface TemplateColumn {
  name: string;
  type: "text" | "number" | "bool" | "url";
  /** The sum over all rows means something. The app adds up the first one. */
  count?: boolean;
}

export interface AgentTemplate {
  id: string;
  /** The name in links and on the website. */
  slug: string;
  category: TemplateCategory;
  scope: TemplateScope;
  /** A cron the repeat picker starts from, in the local time zone. */
  schedule: string | null;
  /** The task posts, sends, pays, deletes or changes something; it asks first. */
  asksFirst: boolean;
  /** Shown on the new-chat page. */
  featured: boolean;
  /** Lower-case names of sites it is often used with, for the search. */
  sites: string[];
  /** The sites it works on, at most three, named as in `templates/marks.json`. */
  marks: string[];
  /** A line icon of `templates/lines.json`, for one without marks. */
  icon: string | null;
  fields: TemplateField[];
  columns: TemplateColumn[];
  /** Credits of real runs, lowest and highest; null until one is recorded. */
  credits: [number, number] | null;
}

export interface TemplateText {
  title: string;
  description: string;
  /** Names a field as `{{key}}`. */
  prompt: string;
  fields: Record<string, { label: string; example: string }>;
}

export type TemplateTexts = Record<string, TemplateText>;

/** Every template, in the order the gallery lists them. */
export const AGENT_TEMPLATES = catalog as unknown as readonly AgentTemplate[];

/** The first section of the gallery, with one line of a recorded result. */
export const FEATURED_TEMPLATES: readonly {
  slug: string;
  result: readonly string[] | null;
}[] = featured;

const BY_SLUG = new Map(
  AGENT_TEMPLATES.map((template) => [template.slug, template]),
);

export function templateBySlug(slug: string): AgentTemplate | null {
  return BY_SLUG.get(slug) ?? null;
}

const PLACEHOLDER = /\{\{([A-Za-z][A-Za-z0-9]*)\}\}/g;

/** The fields a prompt names, each once, in their order. */
export function promptFields(prompt: string): string[] {
  return [...new Set([...prompt.matchAll(PLACEHOLDER)].map((hit) => hit[1]))];
}

/** One entry a line, without empty ones and doubles. */
export function listItems(value: string): string[] {
  return [
    ...new Set(
      value
        .split("\n")
        .map((item) => item.trim())
        .filter(Boolean),
    ),
  ];
}

const INLINE_ITEMS = 4;

/**
 * A list as the prompt names it: a few short items in the sentence, more or
 * longer ones as lines of their own.
 */
function listText(value: string): string {
  const items = listItems(value);
  return items.length <= INLINE_ITEMS && !items.some((i) => i.includes(","))
    ? items.join(", ")
    : `\n${items.map((item) => `- ${item}`).join("\n")}\n`;
}

/** A field without a value, as the prompt shows it. */
function blankOf(label: string): string {
  return `[${label.replace(/[[\]\n]/g, " ")}]`;
}

/** The blanks of the fields that have no value yet. */
export function emptyFields(
  fields: readonly { key: string; label: string }[],
  values: Readonly<Record<string, string>>,
): string[] {
  return fields
    .filter((field) => !(values[field.key] ?? "").trim())
    .map((field) => blankOf(field.label));
}

/**
 * The prompt with the values in it. A field without a value becomes a blank,
 * "[Label]", which the composer selects and holds the task for.
 */
export function fillPrompt(
  prompt: string,
  fields: readonly { key: string; type: TemplateFieldType; label: string }[],
  values: Readonly<Record<string, string>>,
): string {
  const known = new Map(fields.map((field) => [field.key, field]));
  return prompt
    .replace(
      /\{\{([A-Za-z][A-Za-z0-9]*)\}\}([.。]?)\s?/g,
      (whole, key: string, _stop: string) => {
        const field = known.get(key);
        if (!field) return whole;
        const value = (values[key] ?? "").trim();
        const text = !value
          ? blankOf(field.label)
          : field.type === "list"
            ? listText(value)
            : value.replace(/\s+/g, " ");
        // A list on lines of its own ends its sentence by itself.
        if (text.endsWith("\n")) return text;
        return `${text}${whole.slice(key.length + 4)}`;
      },
    )
    .trim();
}

/** The blanks of a text a person wrote ("[site]", "[topic]"), each once. */
export function templateBlanks(prompt: string): string[] {
  return [...new Set(prompt.match(/\[[^\]\n]+\]/g) ?? [])];
}

/**
 * Where the next of `blanks` is in `text`, at or after `from`, else the first
 * one before it; null when none is left.
 */
export function nextBlank(
  text: string,
  blanks: readonly string[],
  from = 0,
): { start: number; end: number } | null {
  let after: { start: number; end: number } | null = null;
  let before: { start: number; end: number } | null = null;
  for (const blank of blanks) {
    for (
      let at = text.indexOf(blank);
      at >= 0;
      at = text.indexOf(blank, at + 1)
    ) {
      const hit = { start: at, end: at + blank.length };
      if (at >= from) {
        if (!after || at < after.start) after = hit;
      } else if (!before || at < before.start) {
        before = hit;
      }
    }
  }
  return after ?? before;
}
