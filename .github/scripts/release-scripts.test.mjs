import assert from "node:assert/strict";
import {
  mkdirSync,
  mkdtempSync,
  readdirSync,
  rmSync,
  writeFileSync,
} from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import test from "node:test";
import { changelogSection } from "./changelog-section.mjs";
import { assetName, collect, parseSpec } from "./collect-bundles.mjs";

const CHANGELOG = `# Changelog

## JFT Browser — Unreleased (develop)

### Added
- Something new.

## JFT Browser v1.1.0-beta.1 (2027-01-10)

- Beta notes.

## JFT Browser v1.1.0 (2027-01-15)

### Fixed
- A fix.

## JFT Browser 1.0.0

- First release.

## Donut Browser (upstream history)

## v0.38.0 (2026-12-12)

- upstream entry
`;

test("finds the section of a version with or without the v", () => {
  assert.equal(changelogSection(CHANGELOG, "v1.1.0"), "### Fixed\n- A fix.");
  assert.equal(changelogSection(CHANGELOG, "1.0.0"), "- First release.");
});

test("tells a pre-release from its final version", () => {
  assert.equal(changelogSection(CHANGELOG, "v1.1.0-beta.1"), "- Beta notes.");
  assert.equal(changelogSection(CHANGELOG, "v1.1.0-beta"), null);
});

test("never reads the upstream history", () => {
  assert.equal(changelogSection(CHANGELOG, "v0.38.0"), null);
});

test("does not match a longer version", () => {
  assert.equal(changelogSection(CHANGELOG, "v0.0.0"), null);
  assert.equal(
    changelogSection("## JFT Browser v11.1.0\n- x\n", "v1.1.0"),
    null,
  );
});

test("rejects tags that are not versions", () => {
  assert.throws(
    () => changelogSection(CHANGELOG, "nightly"),
    /Not a release version/,
  );
  assert.throws(
    () => changelogSection(CHANGELOG, "v1.*"),
    /Not a release version/,
  );
});

test("names assets the way GitHub stores them", () => {
  assert.equal(
    assetName("JFT Browser_0.38.0_x64-setup.exe"),
    "JFT.Browser_0.38.0_x64-setup.exe",
  );
  assert.equal(
    assetName("JFT Browser_0.38.0_x64_en-US.msi"),
    "JFT.Browser_0.38.0_x64_en-US.msi",
  );
});

test("accepts only folder names as bundle kinds", () => {
  assert.deepEqual(parseSpec("nsis:-setup.exe"), {
    kind: "nsis",
    suffix: "-setup.exe",
  });
  for (const bad of ["nsis", ":x", "nsis:", "../x:.exe", "a/b:.exe"]) {
    assert.throws(() => parseSpec(bad), undefined, bad);
  }
});

test("copies every matching bundle and fails on a missing kind", () => {
  const root = mkdtempSync(join(tmpdir(), "jft-collect-"));
  try {
    const bundle = join(root, "bundle");
    mkdirSync(join(bundle, "nsis"), { recursive: true });
    mkdirSync(join(bundle, "msi"), { recursive: true });
    writeFileSync(
      join(bundle, "nsis", "JFT Browser_1.0.0_x64-setup.exe"),
      "exe",
    );
    writeFileSync(join(bundle, "nsis", "unrelated.nsi"), "script");
    writeFileSync(
      join(bundle, "msi", "JFT Browser_1.0.0_x64_en-US.msi"),
      "msi",
    );

    const out = join(root, "out");
    collect(bundle, out, ["nsis:-setup.exe", "msi:.msi"]);
    assert.deepEqual(readdirSync(out).sort(), [
      "JFT.Browser_1.0.0_x64-setup.exe",
      "JFT.Browser_1.0.0_x64_en-US.msi",
    ]);

    assert.throws(() => collect(bundle, out, ["dmg:.dmg"]), /No dmg bundle/);
  } finally {
    rmSync(root, { recursive: true, force: true });
  }
});
