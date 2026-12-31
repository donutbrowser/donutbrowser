import assert from "node:assert/strict";
import test from "node:test";
import { missingFiles, missingNotice } from "./release-files.mjs";

const STABLE = [
  "Donut-0.39.0-1.aarch64.rpm",
  "Donut-0.39.0-1.x86_64.rpm",
  "Donut_0.39.0_aarch64.app.tar.gz",
  "Donut_0.39.0_aarch64.AppImage",
  "Donut_0.39.0_aarch64.dmg",
  "Donut_0.39.0_aarch64.flatpak",
  "Donut_0.39.0_amd64.AppImage",
  "Donut_0.39.0_amd64.deb",
  "Donut_0.39.0_amd64.snap",
  "Donut_0.39.0_arm64-portable.zip",
  "Donut_0.39.0_arm64-setup.exe",
  "Donut_0.39.0_arm64.deb",
  "Donut_0.39.0_arm64.snap",
  "Donut_0.39.0_x64-portable.zip",
  "Donut_0.39.0_x64-setup.exe",
  "Donut_0.39.0_x86_64.flatpak",
  "SHA256SUMS.txt",
];
// What the build of 69d89c5 left: GitHub gave its macOS job no runner.
const NO_MAC = [
  "Donut-0.38.0-1.aarch64.rpm",
  "Donut-0.38.0-1.x86_64.rpm",
  "Donut_0.38.0_aarch64.AppImage",
  "Donut_0.38.0_amd64.AppImage",
  "Donut_0.38.0_amd64.deb",
  "Donut_0.38.0_arm64-setup.exe",
  "Donut_0.38.0_arm64.deb",
  "Donut_0.38.0_x64-setup.exe",
  "Donut_arm64-portable.zip",
  "Donut_x64-portable.zip",
];
const gaps = (names) =>
  missingFiles(names)
    .filter(({ required }) => required.length > 0)
    .map(({ name }) => name);

test("a complete release has nothing missing", () => {
  assert.equal(missingNotice(STABLE), "");
  for (const { required, optional } of missingFiles(STABLE))
    assert.deepEqual([...required, ...optional], []);
});

test("a system without a build is named", () => {
  assert.deepEqual(gaps(NO_MAC), ["macOS (Apple Silicon)"]);
  assert.match(missingNotice(NO_MAC), /- macOS \(Apple Silicon\): DMG/);
});

test("a file of one CPU never counts for the other", () => {
  for (const name of STABLE.filter((file) => /exe|zip|deb|rpm|App/.test(file)))
    assert.equal(gaps(STABLE.filter((file) => file !== name)).length, 1, name);
});

test("a missing Flatpak or Snap is no gap", () => {
  const names = STABLE.filter((file) => !/flatpak|snap/.test(file));
  assert.equal(missingNotice(names), "");
  assert.deepEqual(missingFiles(names)[3].optional, ["Flatpak", "Snap"]);
});
