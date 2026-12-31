#!/usr/bin/env node
// Writes the winget and Scoop manifests of a release from its SHA256SUMS.txt.
//
//   node packaging/windows/manifests.mjs vX.Y.Z OUTPUT_DIR [SHA256SUMS.txt]
//
// OUTPUT_DIR/winget/manifests/... goes into a fork of microsoft/winget-pkgs,
// OUTPUT_DIR/scoop/donutbrowser.json into a Scoop bucket. Without the third
// argument the sums come from the release on GitHub. A CPU without a file in
// the release is left out.
import { mkdirSync, readFileSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { pathToFileURL } from "node:url";

const ID = "DonutBrowser.DonutBrowser";
const SITE = "https://donutbrowser.com";
const REPO = "https://github.com/donutbrowser/donutbrowser";
const SCHEMA = "1.10.0";
const SUMMARY = "The most private anti-detect browser";
const DESCRIPTION =
  "Donut Browser runs many browser profiles on one computer. Each profile has its own fingerprint, cookies and proxy, and an agent can work in any of them. It is open source and sends no telemetry.";
const CPUS = ["x64", "arm64"];

export function parseSums(text) {
  return new Map(
    text
      .split("\n")
      .map((line) => line.trim().split(/\s+\*?/))
      .filter(([hash, name]) => /^[0-9a-f]{64}$/i.test(hash) && name)
      .map(([hash, name]) => [name, hash]),
  );
}

/** The winget manifest files, by name. */
export function winget(version, sums) {
  const base = `${REPO}/releases/download/v${version}`;
  const installers = CPUS.flatMap((cpu) => {
    const file = `Donut_${version}_${cpu}-setup.exe`;
    const hash = sums.get(file);
    return hash
      ? [
          `- Architecture: ${cpu}\n  InstallerUrl: ${base}/${file}\n  InstallerSha256: ${hash.toUpperCase()}`,
        ]
      : [];
  });
  if (installers.length === 0)
    throw new Error(`v${version} has no Windows installer`);
  const file = (type, body) =>
    `# yaml-language-server: $schema=https://aka.ms/winget-manifest.${type}.${SCHEMA}.schema.json\n\nPackageIdentifier: ${ID}\nPackageVersion: ${version}\n${body}ManifestType: ${type}\nManifestVersion: ${SCHEMA}\n`;
  return {
    [`${ID}.yaml`]: file("version", "DefaultLocale: en-US\n"),
    [`${ID}.installer.yaml`]: file(
      "installer",
      `MinimumOSVersion: 10.0.17763.0
InstallerType: nullsoft
Scope: user
InstallModes:
- interactive
- silent
- silentWithProgress
InstallerSwitches:
  Silent: /S
  SilentWithProgress: /P
  InstallLocation: /D=<INSTALLPATH>
UpgradeBehavior: install
ProductCode: Donut
AppsAndFeaturesEntries:
- DisplayName: Donut
  Publisher: donutbrowser
  ProductCode: Donut
Installers:
${installers.join("\n")}
`,
    ),
    [`${ID}.locale.en-US.yaml`]: file(
      "defaultLocale",
      `PackageLocale: en-US
Publisher: Donut Browser
PublisherUrl: ${SITE}
PublisherSupportUrl: ${REPO}/issues
PackageName: Donut Browser
PackageUrl: ${SITE}
License: AGPL-3.0-only
LicenseUrl: ${REPO}/blob/main/LICENSE
ShortDescription: ${SUMMARY}
Description: ${DESCRIPTION}
Moniker: donutbrowser
Tags:
- anti-detect
- antidetect-browser
- browser
- browser-automation
- fingerprint
- open-source
- privacy
- profiles
- proxy
ReleaseNotesUrl: ${REPO}/releases/tag/v${version}
Documentations:
- DocumentLabel: Install guide
  DocumentUrl: ${SITE}/docs/install
`,
    ),
  };
}

/** The Scoop manifest: the portable copy, with its data kept across updates. */
export function scoop(version, sums) {
  const names = { x64: "64bit", arm64: "arm64" };
  const url = (v, cpu) =>
    `${REPO}/releases/download/v${v}/Donut_${v}_${cpu}-portable.zip`;
  const cpus = CPUS.filter((cpu) =>
    sums.has(`Donut_${version}_${cpu}-portable.zip`),
  );
  if (cpus.length === 0)
    throw new Error(`v${version} has no Windows portable ZIP`);
  return {
    version,
    description: `${SUMMARY}. Each profile has its own fingerprint, cookies and proxy.`,
    homepage: SITE,
    license: "AGPL-3.0-only",
    architecture: Object.fromEntries(
      cpus.map((cpu) => [
        names[cpu],
        {
          url: url(version, cpu),
          hash: sums.get(`Donut_${version}_${cpu}-portable.zip`),
        },
      ]),
    ),
    extract_dir: "Donut-Portable",
    shortcuts: [["Donut.exe", "Donut Browser"]],
    persist: ["data", "cache", "logs"],
    checkver: { github: REPO },
    autoupdate: {
      architecture: Object.fromEntries(
        CPUS.map((cpu) => [names[cpu], { url: url("$version", cpu) }]),
      ),
      hash: { url: "$baseurl/SHA256SUMS.txt" },
    },
  };
}

async function main() {
  const [tag, out, sumsFile] = process.argv.slice(2);
  if (!/^v\d+\.\d+\.\d+$/.test(tag ?? "") || !out) {
    console.error("usage: manifests.mjs vX.Y.Z OUTPUT_DIR [SHA256SUMS.txt]");
    process.exit(2);
  }
  const version = tag.slice(1);
  let text;
  if (sumsFile) {
    text = readFileSync(sumsFile, "utf8");
  } else {
    const response = await fetch(
      `${REPO}/releases/download/${tag}/SHA256SUMS.txt`,
    );
    if (!response.ok)
      throw new Error(`${tag} has no SHA256SUMS.txt (${response.status})`);
    text = await response.text();
  }
  const sums = parseSums(text);
  const wingetDir = join(
    out,
    "winget/manifests/d/DonutBrowser/DonutBrowser",
    version,
  );
  mkdirSync(wingetDir, { recursive: true });
  for (const [name, content] of Object.entries(winget(version, sums)))
    writeFileSync(join(wingetDir, name), content);
  mkdirSync(join(out, "scoop"), { recursive: true });
  writeFileSync(
    join(out, "scoop/donutbrowser.json"),
    `${JSON.stringify(scoop(version, sums), null, 4)}\n`,
  );
  console.log(`${wingetDir}\n${join(out, "scoop/donutbrowser.json")}`);
}

if (import.meta.url === pathToFileURL(process.argv[1] ?? "").href) await main();
