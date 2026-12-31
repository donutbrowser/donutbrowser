import assert from "node:assert/strict";
import test from "node:test";
import { parseSums, scoop, winget } from "./manifests.mjs";

const hash = (digit) => digit.repeat(64);
const BOTH = parseSums(`${hash("a")}  Donut_0.39.0_x64-setup.exe
${hash("b")}  Donut_0.39.0_arm64-setup.exe
${hash("c")}  Donut_0.39.0_x64-portable.zip
${hash("d")} *Donut_0.39.0_arm64-portable.zip
`);

test("winget gets each CPU with its own file and hash", () => {
  const installer = winget("0.39.0", BOTH)[
    "DonutBrowser.DonutBrowser.installer.yaml"
  ];
  assert.match(
    installer,
    new RegExp(`x64\\n  InstallerUrl: \\S+_x64-setup.exe\\n.*${hash("A")}`),
  );
  assert.match(
    installer,
    new RegExp(`arm64\\n  InstallerUrl: \\S+_arm64-setup.exe\\n.*${hash("B")}`),
  );
});

test("Scoop gets each CPU with its own file and hash", () => {
  const { architecture } = scoop("0.39.0", BOTH);
  assert.equal(architecture["64bit"].hash, hash("c"));
  assert.match(architecture.arm64.url, /_arm64-portable\.zip$/);
  assert.equal(architecture.arm64.hash, hash("d"));
});

test("a CPU without a file is left out", () => {
  const x64 = new Map([...BOTH].filter(([name]) => name.includes("x64")));
  assert.doesNotMatch(
    winget("0.39.0", x64)["DonutBrowser.DonutBrowser.installer.yaml"],
    /arm64/,
  );
  assert.deepEqual(Object.keys(scoop("0.39.0", x64).architecture), ["64bit"]);
  assert.throws(() => winget("0.39.0", new Map()), /no Windows installer/);
});
