#!/usr/bin/env node
// Writes the download links of a release into README.md, between the
// <!-- downloads-NAME-start --> and <!-- downloads-NAME-end --> markers. Only
// files that the release has get a link, so a build that failed or that a
// release does not have yet never shows a dead link.
//
//   node .github/scripts/readme-downloads.mjs v0.38.0 [README.md]
import { execFileSync } from "node:child_process";
import { readFileSync, writeFileSync } from "node:fs";

const REPO = "donutbrowser/donutbrowser";
const [tag, readme = "README.md"] = process.argv.slice(2);
if (!/^v\d+\.\d+\.\d+$/.test(tag ?? "")) {
  console.error("usage: readme-downloads.mjs vX.Y.Z [README.md]");
  process.exit(2);
}
const version = tag.slice(1);
const base = `https://github.com/${REPO}/releases/download/${tag}`;
const assets = new Set(
  JSON.parse(
    execFileSync(
      "gh",
      ["release", "view", tag, "-R", REPO, "--json", "assets"],
      {
        encoding: "utf8",
      },
    ),
  ).assets.map((asset) => asset.name),
);

// Each table: its packages, and the file of each package for each architecture.
const TABLES = {
  macos: [["DMG", { "Apple Silicon": `Donut_${version}_aarch64.dmg` }]],
  windows: [
    [
      "Installer",
      {
        x64: `Donut_${version}_x64-setup.exe`,
        ARM64: `Donut_${version}_arm64-setup.exe`,
      },
    ],
    [
      "Portable",
      {
        x64: `Donut_${version}_x64-portable.zip`,
        ARM64: `Donut_${version}_arm64-portable.zip`,
      },
    ],
  ],
  linux: [
    [
      "deb",
      {
        x64: `Donut_${version}_amd64.deb`,
        ARM64: `Donut_${version}_arm64.deb`,
      },
    ],
    [
      "rpm",
      {
        x64: `Donut-${version}-1.x86_64.rpm`,
        ARM64: `Donut-${version}-1.aarch64.rpm`,
      },
    ],
    [
      "AppImage",
      {
        x64: `Donut_${version}_amd64.AppImage`,
        ARM64: `Donut_${version}_aarch64.AppImage`,
      },
    ],
    [
      "Flatpak",
      {
        x64: `Donut_${version}_x86_64.flatpak`,
        ARM64: `Donut_${version}_aarch64.flatpak`,
      },
    ],
    [
      "Snap",
      {
        x64: `Donut_${version}_amd64.snap`,
        ARM64: `Donut_${version}_arm64.snap`,
      },
    ],
  ],
};

const linked = new Set();
const link = (file) => {
  if (!assets.has(file)) return "";
  linked.add(file);
  return `[${file}](${base}/${file})`;
};

function table(name, packages) {
  const columns = [
    ...new Set(packages.flatMap(([, files]) => Object.keys(files))),
  ].filter((arch) => packages.some(([, files]) => assets.has(files[arch])));
  const rows = packages.filter(([, files]) =>
    columns.some((arch) => assets.has(files[arch])),
  );
  if (rows.length === 0) throw new Error(`${tag} has no ${name} download`);
  return [
    `| Package | ${columns.join(" | ")} |`,
    `|---|${columns.map(() => "---").join("|")}|`,
    ...rows.map(
      ([pkg, files]) =>
        `| ${pkg} | ${columns.map((arch) => link(files[arch])).join(" | ")} |`,
    ),
  ].join("\n");
}

const blocks = Object.fromEntries(
  Object.entries(TABLES).map(([name, packages]) => [
    name,
    table(name, packages),
  ]),
);
blocks.version = assets.has("SHA256SUMS.txt")
  ? `Version ${version}. Check a download against [SHA256SUMS.txt](${base}/SHA256SUMS.txt).`
  : `Version ${version}.`;

let text = readFileSync(readme, "utf8");
for (const [name, content] of Object.entries(blocks)) {
  const block = new RegExp(
    `(<!-- downloads-${name}-start -->)[\\s\\S]*?(<!-- downloads-${name}-end -->)`,
  );
  if (!block.test(text))
    throw new Error(`${readme} has no downloads-${name} markers`);
  text = text.replace(block, (_, start, end) => `${start}\n${content}\n${end}`);
}
writeFileSync(readme, text);

// A renamed build output would drop out of the tables without a trace.
for (const file of assets) {
  if (!linked.has(file) && !/\.(zsync|tar\.gz|sig|json|txt)$/.test(file)) {
    console.log(`::warning::${file} is in ${tag} but not in ${readme}`);
  }
}
