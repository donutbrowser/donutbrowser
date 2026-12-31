/**
 * Builds the search index of the template library, one file for each language:
 *
 *   node scripts/build-template-search.mjs          writes templates/search/<language>.json
 *   node scripts/build-template-search.mjs --check  fails when a file is old
 *
 * The words come from the library, the names of the topics from the app, and
 * `templates/search/intents/` holds what people type for each template.
 * `templates/search/table.bin` is not built here: it is
 * minishlab/potion-multilingual-128M (MIT), cut to the 45,000 pieces that our
 * languages use most, with each vector in 16 bytes.
 */
import { createHash } from "node:crypto";
import { existsSync, readdirSync, readFileSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { fileURLToPath } from "node:url";
import { words } from "../src/lib/template-search.ts";

const ROOT = join(import.meta.dirname, "..");
const LIBRARY = join(ROOT, "templates");
const SEARCH = join(LIBRARY, "search");
const read = (...path) => JSON.parse(readFileSync(join(...path), "utf8"));

/** A word in more templates than this says nothing about one of them. */
const COMMON = 0.2;

export const languages = () =>
  readdirSync(join(LIBRARY, "text")).map((file) => file.replace(".json", ""));

/** The file of one language, as text. */
export function buildIndex(language) {
  const catalog = read(LIBRARY, "catalog.json");
  const marks = read(LIBRARY, "marks.json");
  const texts = read(LIBRARY, "text", `${language}.json`);
  const columns = read(LIBRARY, "columns", `${language}.json`);
  const intents = read(SEARCH, "intents", `${language}.json`);
  const topics = read(ROOT, "src/i18n/locales", `${language}.json`).agent
    .templates.categories;
  const tasks = catalog.map(({ id }) => new Set(words(texts[id].prompt)));
  const count = new Map();
  for (const task of tasks) {
    for (const word of task) count.set(word, (count.get(word) ?? 0) + 1);
  }
  const docs = catalog.map((template, i) => {
    const { id, slug, sites } = template;
    const { title, description } = texts[id];
    const doc = {
      id,
      title,
      description,
      sites: [
        ...new Set([
          ...sites,
          ...template.marks.map((mark) => marks[mark].name),
        ]),
      ].join(", "),
      columns: template.columns
        .map(({ name }) => (columns[`${id}.${name}`] ?? columns[name]).label)
        .join(", "),
      topic: topics[template.category],
      intents: [
        ...(language === "en" ? [slug.replaceAll("-", " ")] : []),
        ...(intents[slug] ?? []),
      ].join("; "),
      task: "",
    };
    const named = new Set(words(Object.values(doc).join(" ")));
    doc.task = [...tasks[i]]
      .filter(
        (word) =>
          word.length > 1 &&
          !named.has(word) &&
          count.get(word) <= catalog.length * COMMON,
      )
      .join(" ");
    return doc;
  });
  const source = createHash("sha256")
    .update(JSON.stringify(docs))
    .digest("hex")
    .slice(0, 12);
  return `${JSON.stringify({ source, docs })}\n`;
}

/** The languages whose file is not what the library says now. */
export const oldIndexes = () =>
  languages().filter((language) => {
    const file = join(SEARCH, `${language}.json`);
    return (
      !existsSync(file) || readFileSync(file, "utf8") !== buildIndex(language)
    );
  });

if (process.argv[1] === fileURLToPath(import.meta.url)) {
  if (process.argv.includes("--check")) {
    const old = oldIndexes();
    if (old.length > 0) {
      console.error(
        `Old search index: ${old.join(", ")}. Run node scripts/build-template-search.mjs`,
      );
      process.exit(1);
    }
  } else {
    for (const language of languages()) {
      writeFileSync(join(SEARCH, `${language}.json`), buildIndex(language));
    }
  }
}
