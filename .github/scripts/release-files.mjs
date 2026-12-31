#!/usr/bin/env node
// The files a release has for each system, and which of them are missing.
//
//   node .github/scripts/release-files.mjs TAG [--strict] [--notes FILE]
//
// --notes writes a Markdown notice about the missing systems, or an empty
// file. --strict exits with 1 when a system has no complete set of files.
// The Flatpak and the Snap never fail a check: a release goes out without them.
//
// Needs GH_TOKEN and GITHUB_REPOSITORY.
import { execFileSync } from "node:child_process";
import { appendFileSync, writeFileSync } from "node:fs";
import { pathToFileURL } from "node:url";

// Patterns, because a nightly names some files without the version.
export const SYSTEMS = [
  {
    name: "macOS (Apple Silicon)",
    required: {
      DMG: /^Donut_.+_aarch64\.dmg$/,
      "app archive": /^Donut_(.+_)?aarch64\.app\.tar\.gz$/,
    },
  },
  {
    name: "Windows x64",
    required: {
      installer: /^Donut_.+_x64-setup\.exe$/,
      "portable ZIP": /^Donut_(.+_)?x64-portable\.zip$/,
    },
  },
  {
    name: "Windows ARM64",
    required: {
      installer: /^Donut_.+_arm64-setup\.exe$/,
      "portable ZIP": /^Donut_(.+_)?arm64-portable\.zip$/,
    },
  },
  {
    name: "Linux x64",
    required: {
      deb: /^Donut_.+_amd64\.deb$/,
      rpm: /^Donut[-_].+x86_64\.rpm$/,
      AppImage: /^Donut_.+_amd64\.AppImage$/,
    },
    optional: {
      Flatpak: /^Donut_.+_x86_64\.flatpak$/,
      Snap: /^Donut_.+_amd64\.snap$/,
    },
  },
  {
    name: "Linux ARM64",
    required: {
      deb: /^Donut_.+_arm64\.deb$/,
      rpm: /^Donut[-_].+aarch64\.rpm$/,
      AppImage: /^Donut_.+_aarch64\.AppImage$/,
    },
    optional: {
      Flatpak: /^Donut_.+_aarch64\.flatpak$/,
      Snap: /^Donut_.+_arm64\.snap$/,
    },
  },
];

/** Each system with the kinds of file that `names` does not have. */
export function missingFiles(names) {
  const absent = (kinds = {}) =>
    Object.entries(kinds)
      .filter(([, pattern]) => !names.some((name) => pattern.test(name)))
      .map(([kind]) => kind);
  return SYSTEMS.map(({ name, required, optional }) => ({
    name,
    required: absent(required),
    optional: absent(optional),
  }));
}

/** The notice for the release page: empty when each system is complete. */
export function missingNotice(names) {
  const systems = missingFiles(names).filter(
    ({ required }) => required.length > 0,
  );
  if (systems.length === 0) return "";
  const list = systems
    .map(({ name, required }) => `- ${name}: ${required.join(", ")}`)
    .join("\n");
  return `> [!WARNING]\n> These files are missing. They are added here when their build is done.\n\n${list}\n\n`;
}

function main() {
  const args = process.argv.slice(2);
  const tag = args[0];
  if (!tag || tag.startsWith("--")) {
    console.error("usage: release-files.mjs TAG [--strict] [--notes FILE]");
    process.exit(2);
  }
  const names = JSON.parse(
    execFileSync(
      "gh",
      [
        "release",
        "view",
        tag,
        "--repo",
        process.env.GITHUB_REPOSITORY,
        "--json",
        "assets",
      ],
      { encoding: "utf8" },
    ),
  ).assets.map((asset) => asset.name);

  const systems = missingFiles(names);
  for (const { name, required, optional } of systems) {
    if (required.length > 0)
      console.log(`::error::${tag} has no ${name} ${required.join(", ")}`);
    if (optional.length > 0)
      console.log(`::warning::${tag} has no ${name} ${optional.join(", ")}`);
    if (required.length + optional.length === 0)
      console.log(`${name}: complete`);
  }

  const notice = missingNotice(names);
  const notesFlag = args.indexOf("--notes");
  if (notesFlag !== -1) writeFileSync(args[notesFlag + 1], notice);
  if (process.env.GITHUB_STEP_SUMMARY && notice)
    appendFileSync(process.env.GITHUB_STEP_SUMMARY, notice);
  if (args.includes("--strict") && notice) process.exit(1);
}

if (import.meta.url === pathToFileURL(process.argv[1] ?? "").href) main();
