import assert from "node:assert/strict";
import test from "node:test";
import { rebrandLocale, rebrandString } from "./rebrand-locales.mjs";

test("product names become JFT Browser", () => {
  assert.equal(rebrandString("Donut Browser logo"), "JFT Browser logo");
  assert.equal(rebrandString("Open Donut at login"), "Open JFT Browser at login");
  assert.equal(rebrandString("Donut's log lines"), "JFT Browser's log lines");
  assert.equal(rebrandString("Sync to Donut cloud"), "Sync to JFT Server");
});

test("hosts, identifiers and protected phrases are left alone", () => {
  assert.equal(rebrandString("donutbrowser.com"), "donutbrowser.com");
  assert.equal(rebrandString("donut-sync"), "donut-sync");
  assert.equal(rebrandString("Donut-sync"), "Donut-sync");
  assert.equal(
    rebrandString("The Donut vendor cloud is off in Donut Browser."),
    "The Donut vendor cloud is off in JFT Browser.",
  );
});

test("only string values change, keys and nesting stay", () => {
  const { result, changed } = rebrandLocale({
    a: { donutLogo: "Donut Browser logo", n: 3 },
    list: ["Donut", "x"],
  });
  assert.deepEqual(result, {
    a: { donutLogo: "JFT Browser logo", n: 3 },
    list: ["JFT Browser", "x"],
  });
  assert.equal(changed, 2);
});

test("sentence ends and compound words are rebranded, sidecar names are not", () => {
  assert.equal(rebrandString("into Donut. The"), "into JFT Browser. The");
  assert.equal(rebrandString("Donut-managed"), "JFT Browser-managed");
  assert.equal(rebrandString("Donut-sync server"), "Donut-sync server");
  assert.equal(rebrandString("Donut.app"), "Donut.app");
});
