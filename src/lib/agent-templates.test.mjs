import assert from "node:assert/strict";
import { readdirSync, readFileSync } from "node:fs";
import path from "node:path";
import test from "node:test";
import { fileURLToPath } from "node:url";
import { cronWords, MAX_COLUMNS, MAX_PROMPT_CHARS } from "./agent-tasks.ts";
import {
  AGENT_TEMPLATES,
  emptyFields,
  FEATURED_TEMPLATES,
  fillPrompt,
  listItems,
  nextBlank,
  promptFields,
  TEMPLATE_CATEGORIES,
  TEMPLATE_FIELD_TYPES,
  templateBlanks,
  templateBySlug,
} from "./agent-templates.ts";

const HERE = path.dirname(fileURLToPath(import.meta.url));
const LIBRARY = path.join(HERE, "..", "..", "templates");
const LOCALES = path.join(HERE, "..", "i18n", "locales");

const read = (...parts) =>
  JSON.parse(readFileSync(path.join(...parts), "utf8"));
const LANGUAGES = readdirSync(LOCALES)
  .filter((file) => file.endsWith(".json"))
  .map((file) => file.slice(0, -5));
const en = read(LIBRARY, "text", "en.json");

test("ids and slugs are unique, and the slugs are plain", () => {
  for (const key of ["id", "slug"]) {
    const all = AGENT_TEMPLATES.map((template) => template[key]);
    assert.equal(new Set(all).size, all.length, key);
  }
  for (const { id, slug } of AGENT_TEMPLATES) {
    assert.match(slug, /^[a-z0-9]+(-[a-z0-9]+)*$/);
    assert.match(id, /^[a-z][A-Za-z0-9]*$/);
    assert.ok(slug.length <= 60, slug);
    assert.equal(templateBySlug(slug)?.id, id);
  }
  assert.equal(templateBySlug("no-such-template"), null);
});

test("the library has 200 templates, and each category enough to browse", () => {
  assert.ok(AGENT_TEMPLATES.length >= 200, String(AGENT_TEMPLATES.length));
  for (const template of AGENT_TEMPLATES) {
    assert.ok(TEMPLATE_CATEGORIES.includes(template.category), template.id);
  }
  for (const category of TEMPLATE_CATEGORIES) {
    const count = AGENT_TEMPLATES.filter(
      (template) => template.category === category,
    ).length;
    assert.ok(count >= 4, `${category} has ${count} templates`);
  }
  assert.equal(
    AGENT_TEMPLATES.filter((template) => template.featured).length,
    4,
    "the new-chat page shows four",
  );
});

test("each template has the marks of its sites or one line icon of its own", () => {
  const marks = read(LIBRARY, "marks.json");
  const lines = read(LIBRARY, "lines.json");
  const own = [];
  for (const { id, marks: named, icon } of AGENT_TEMPLATES) {
    assert.ok(named.length <= 3, id);
    assert.equal(new Set(named).size, named.length, id);
    for (const mark of named) assert.ok(marks[mark], `${id}: ${mark}`);
    assert.equal(named.length === 0, icon !== null, id);
    if (icon) {
      assert.ok(lines[icon], `${id}: ${icon}`);
      own.push(icon);
    }
  }
  assert.equal(new Set(own).size, own.length, "no line icon comes twice");
  const used = new Set(AGENT_TEMPLATES.flatMap((template) => template.marks));
  assert.deepEqual(Object.keys(marks).sort(), [...used].sort());
  for (const [name, { box, shapes }] of Object.entries(marks)) {
    assert.match(box, /^(-?[\d.]+ ){3}[\d.]+$/, name);
    assert.ok(shapes.length > 0, name);
  }
});

test("the facts of each template hold together", () => {
  for (const template of AGENT_TEMPLATES) {
    const { id } = template;
    assert.ok(["one", "each"].includes(template.scope), id);
    assert.equal(typeof template.asksFirst, "boolean", id);
    assert.ok(
      template.sites.every((site) => site === site.toLowerCase()),
      id,
    );
    const keys = template.fields.map((field) => field.key);
    assert.equal(new Set(keys).size, keys.length, id);
    for (const field of template.fields) {
      assert.match(field.key, /^[a-z][A-Za-z0-9]*$/, id);
      assert.ok(
        TEMPLATE_FIELD_TYPES.includes(field.type),
        `${id} ${field.key}`,
      );
      assert.equal(typeof field.required, "boolean", id);
    }
    const names = template.columns.map((column) => column.name.toLowerCase());
    assert.ok(names.length > 0 && names.length <= MAX_COLUMNS, id);
    assert.equal(new Set(names).size, names.length, id);
    for (const column of template.columns) {
      assert.ok(
        ["text", "number", "bool", "url"].includes(column.type),
        `${id} ${column.name}`,
      );
      assert.ok(column.name.length <= 60, column.name);
    }
    if (template.schedule !== null) {
      assert.notEqual(cronWords(template.schedule).kind, "custom", id);
    }
    if (template.credits !== null) {
      const [low, high] = template.credits;
      assert.ok(low > 0 && low <= high, id);
    }
  }
});

test("the library speaks every language of the app and no other", () => {
  for (const folder of ["text", "columns"]) {
    assert.deepEqual(
      readdirSync(path.join(LIBRARY, folder)).sort(),
      LANGUAGES.map((language) => `${language}.json`).sort(),
      folder,
    );
  }
});

test("every language has the words of every template, field and column", () => {
  const ids = AGENT_TEMPLATES.map((template) => template.id).sort();
  // A column has words of its own template, or shares them with others.
  const columnKey = (labels, template, column) =>
    labels[`${template.id}.${column.name}`]
      ? `${template.id}.${column.name}`
      : column.name;
  for (const language of LANGUAGES) {
    const texts = read(LIBRARY, "text", `${language}.json`);
    const labels = read(LIBRARY, "columns", `${language}.json`);
    const missing = ids.filter((id) => !texts[id]);
    assert.deepEqual(missing, [], `${language} misses templates`);
    assert.deepEqual(Object.keys(texts).sort(), ids, language);
    const columns = new Set(
      AGENT_TEMPLATES.flatMap((template) =>
        template.columns.map((column) => columnKey(labels, template, column)),
      ),
    );
    assert.deepEqual(Object.keys(labels).sort(), [...columns].sort(), language);
    for (const [name, column] of Object.entries(labels)) {
      assert.ok(column.label.trim(), `${language} ${name}`);
      assert.equal(column.samples.length, 2, `${language} ${name}`);
      assert.ok(column.samples.every(Boolean), `${language} ${name}`);
    }
    for (const template of AGENT_TEMPLATES) {
      const where = `${language} ${template.id}`;
      const text = texts[template.id];
      for (const part of ["title", "description", "prompt"]) {
        assert.ok(text[part]?.trim(), `${where}.${part}`);
      }
      assert.ok(!/[—;]/.test(text.title + text.description), where);
      // Room for the values and for a note of the person.
      assert.ok(text.prompt.length <= MAX_PROMPT_CHARS / 4, where);
      assert.doesNotMatch(text.prompt, /@[a-z]+\b|\{cols\}/, where);
      const keys = template.fields.map((field) => field.key).sort();
      assert.deepEqual(promptFields(text.prompt).sort(), keys, where);
      assert.deepEqual(Object.keys(text.fields).sort(), keys, where);
      for (const [key, field] of Object.entries(text.fields)) {
        assert.ok(
          field.label.trim() && field.example.trim(),
          `${where} ${key}`,
        );
      }
      const shown = template.columns.map(
        (column) => labels[columnKey(labels, template, column)].label,
      );
      assert.equal(new Set(shown).size, shown.length, `${where} columns`);
      for (const column of template.columns) {
        const shared = labels[column.name];
        if (!shared || columnKey(labels, template, column) !== column.name) {
          continue;
        }
        assert.ok(
          text.prompt.includes(shared.label),
          `${where} names the column ${column.name}`,
        );
      }
    }
    const titles = Object.values(texts).map((text) => text.title);
    assert.equal(new Set(titles).size, titles.length, `${language} titles`);
  }
});

test("a template that posts, sends or changes something asks first", () => {
  for (const template of AGENT_TEMPLATES) {
    assert.equal(
      /\bask me before\b|\bwait for my (?:yes|answer)\b|\bdrafts and wait\b/i.test(
        en[template.id].prompt,
      ),
      template.asksFirst,
      template.id,
    );
  }
});

test("a value goes in as it is, and a field without one is a blank", () => {
  const fields = [
    { key: "site", type: "text", label: "Site" },
    { key: "links", type: "list", label: "Links" },
  ];
  const prompt = "Open {{site}}. Check these: {{links}}. Then stop.";
  assert.equal(
    fillPrompt(prompt, fields, {}),
    "Open [Site]. Check these: [Links]. Then stop.",
  );
  assert.equal(
    fillPrompt(prompt, fields, { site: " shop.example ", links: "a\n\nb\na" }),
    "Open shop.example. Check these: a, b. Then stop.",
  );
  assert.equal(
    fillPrompt(prompt, fields, { site: "x", links: "a, 1\nb" }),
    "Open x. Check these: \n- a, 1\n- b\nThen stop.",
  );
  assert.deepEqual(listItems(" a \n\nb\na"), ["a", "b"]);
  // A value never opens a second field.
  assert.equal(
    fillPrompt("{{site}} {{links}}", fields, { site: "{{links}}", links: "x" }),
    "{{links}} x",
  );
});

test("only a number column has a sum", () => {
  for (const { slug, columns } of AGENT_TEMPLATES) {
    for (const { name, type, count } of columns) {
      assert.ok(
        count === undefined || (count && type === "number"),
        `${slug} ${name}`,
      );
    }
  }
});

test("the featured templates are in the library, each once", () => {
  const slugs = FEATURED_TEMPLATES.map(({ slug }) => slug);
  assert.equal(slugs.length, 8);
  assert.equal(new Set(slugs).size, 8);
  for (const { slug, result } of FEATURED_TEMPLATES) {
    assert.ok(
      AGENT_TEMPLATES.some((template) => template.slug === slug),
      slug,
    );
    assert.ok(result === null || result.every(Boolean), slug);
  }
});

test("blanks are found once each, and Tab order wraps", () => {
  const text = "Open [site], then [page], then [site] again";
  const blanks = templateBlanks(text);
  assert.deepEqual(blanks, ["[site]", "[page]"]);
  assert.deepEqual(nextBlank(text, blanks), { start: 5, end: 11 });
  assert.deepEqual(nextBlank(text, blanks, 11), { start: 18, end: 24 });
  assert.deepEqual(nextBlank(text, blanks, 25), { start: 31, end: 37 });
  assert.deepEqual(nextBlank(text, blanks, 40), { start: 5, end: 11 });
  assert.equal(nextBlank("Open example.com", blanks), null);
  assert.deepEqual(templateBlanks("No blank here, ] then ["), []);
});

test("only the fields of a template are its blanks", () => {
  const fields = [
    { key: "site", type: "text", label: "Site" },
    { key: "topic", type: "text", label: "Topic [short]" },
  ];
  const values = { site: "shop.example" };
  const blanks = emptyFields(fields, values);
  const text = fillPrompt(
    "On {{site}}, write about {{topic}}. Start with: Hello [name].",
    fields,
    values,
  );
  assert.equal(blanks.length, 1);
  assert.ok(text.includes(blanks[0]), text);
  assert.ok(!blanks.includes("[name]"));
  assert.deepEqual(emptyFields(fields, { site: "a", topic: "b" }), []);
});
