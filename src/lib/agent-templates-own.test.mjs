import assert from "node:assert/strict";
import test from "node:test";
import {
  blankLabels,
  editorPrompt,
  storedPrompt,
} from "./agent-templates-own.ts";

test("a part in square brackets becomes a field, and comes back", () => {
  const text = "Search [City] for [Max. price], then [City] again.";
  const { prompt, fields } = storedPrompt(text, []);
  assert.equal(
    prompt,
    "Search {{city}} for {{maxPrice}}, then {{city}} again.",
  );
  assert.deepEqual(
    fields.map((field) => [field.key, field.label, field.type]),
    [
      ["city", "City", "text"],
      ["maxPrice", "Max. price", "text"],
    ],
  );
  assert.equal(editorPrompt(prompt, fields), text);
});

test("keys are plain and never collide", () => {
  const { prompt, fields } = storedPrompt(
    "[Город] [город 2] [Preis] [preis]",
    [],
  );
  assert.deepEqual(
    fields.map((field) => field.key),
    ["field1", "field2", "preis", "preis2"],
  );
  assert.equal(prompt, "{{field1}} {{field2}} {{preis}} {{preis2}}");
});

test("a field keeps its type and key while its label stays", () => {
  const known = [
    { key: "links", type: "list", required: true, label: "Links" },
  ];
  assert.deepEqual(storedPrompt("Open [Links]", known).fields, known);
  assert.equal(storedPrompt("Open [Pages]", known).fields[0].type, "text");
});

test("empty and open brackets are only text", () => {
  assert.deepEqual(blankLabels("a [] b [ ] c ] d [x"), []);
  assert.equal(storedPrompt("a [] {{b}}", []).prompt, "a [] {{b}}");
  assert.equal(editorPrompt("{{b}}", []), "{{b}}");
});
