import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { join } from "node:path";
import test from "node:test";
import { oldIndexes } from "../../scripts/build-template-search.mjs";
import { AGENT_TEMPLATES } from "./agent-templates.ts";
import { nearWord, TemplateSearch, Vectors, words } from "./template-search.ts";

const FOLDER = join(import.meta.dirname, "../../templates/search");
const file = readFileSync(join(FOLDER, "table.bin"));
const table = new Vectors(
  file.buffer.slice(file.byteOffset, file.byteOffset + file.length),
);
const docs = (language) =>
  JSON.parse(readFileSync(join(FOLDER, `${language}.json`), "utf8")).docs;
const slugs = new Map(AGENT_TEMPLATES.map(({ id, slug }) => [id, slug]));
const searches = new Map();
/** What the gallery searches in: its own language, then English. */
const inLanguage = (language) => {
  if (!searches.has(language)) {
    const search = new TemplateSearch(
      language === "en" ? docs("en") : [...docs(language), ...docs("en")],
    );
    search.addVectors(table);
    searches.set(language, search);
  }
  return searches.get(language);
};
const find = (query, language = "en") => {
  const { ids, nearest } = inLanguage(language).search(query);
  return { slugs: ids.map((id) => slugs.get(id)), nearest };
};

test("the search index is what the library says now", () => {
  assert.deepEqual(
    oldIndexes(),
    [],
    "run node scripts/build-template-search.mjs",
  );
});

test("the right template is in the first five for 95 % of real questions", () => {
  const questions = readFileSync(join(FOLDER, "questions.txt"), "utf8")
    .trim()
    .split("\n")
    .map((line) => line.split("|"));
  assert.equal(questions.length, 200);
  const missed = questions.filter(([language, query, right]) => {
    const wanted = right.split(",");
    assert.ok(
      wanted.every((slug) => [...slugs.values()].includes(slug)),
      right,
    );
    return !find(query, language)
      .slugs.slice(0, 5)
      .some((slug) => wanted.includes(slug));
  });
  assert.ok(
    missed.length <= 10,
    missed.map(([language, query]) => `${language} ${query}`).join("\n"),
  );
});

test("the exact words win: a title finds its template first", () => {
  for (const language of ["en", "de", "ja", "ru"]) {
    for (const { id, title } of docs(language)) {
      assert.equal(
        find(title, language).slugs[0],
        slugs.get(id),
        `${language} ${title}`,
      );
    }
  }
});

test("the name of a site finds the templates of that site first", () => {
  for (const site of ["amazon", "gmail", "instagram", "shopify", "slack"]) {
    const of = AGENT_TEMPLATES.filter(({ sites }) => sites.includes(site));
    const first = find(site).slugs.slice(0, Math.min(of.length, 5));
    for (const slug of first) {
      const { sites } = AGENT_TEMPLATES.find((one) => one.slug === slug);
      assert.ok(sites.includes(site), `${site}: ${slug}`);
    }
  }
});

test("a typing error and another form of a word still find it", () => {
  assert.ok(nearWord("invoize", "invoice", 1));
  assert.ok(nearWord("instagarm", "instagram", 1));
  assert.ok(!nearWord("price", "prize day", 1));
  assert.match(find("invoize").slugs[0], /invoice/);
  assert.ok(
    find("instagarm comments")
      .slugs.slice(0, 5)
      .includes("instagram-comments-to-excel"),
  );
  assert.ok(
    find("Rechnung", "de")
      .slugs.slice(0, 5)
      .some((slug) => /invoice/.test(slug)),
  );
});

test("text without spaces is cut into pairs", () => {
  assert.deepEqual(words("Excel請求書"), ["excel", "請求", "求書"]);
});

test("without a fit, the nearest ones come and say so", () => {
  const { slugs: ids, nearest } = find("zzqx");
  assert.ok(nearest);
  assert.ok(ids.length > 0);
  assert.equal(find("price").nearest, false);
  assert.deepEqual(find("  "), { slugs: [], nearest: false });
});

test("a search stays in its topic", () => {
  const within = new Set(
    AGENT_TEMPLATES.filter(({ category }) => category === "ads").map(
      ({ id }) => id,
    ),
  );
  const { ids } = inLanguage("en").search("price", (id) => within.has(id));
  assert.ok(ids.length > 0);
  assert.ok(ids.every((id) => within.has(id)));
});
