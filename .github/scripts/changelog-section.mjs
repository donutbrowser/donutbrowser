// Prints the CHANGELOG.md section of one JFT Browser version, for the notes
// of its draft release.
//
//   node .github/scripts/changelog-section.mjs v1.2.0 [CHANGELOG.md]
//
// The section is the `## ` heading that names the version (with or without
// the leading "v", e.g. "## JFT Browser v1.2.0 (2027-01-15)") and everything
// up to the next `## ` heading. Only the JFT part of the file is searched:
// the upstream Donut Browser history below "## Donut Browser" reuses version
// numbers. Exits with 3 when there is no such section.

import { readFileSync } from "node:fs";
import { pathToFileURL } from "node:url";

const UPSTREAM_HISTORY = /^## Donut Browser\b/;

function escapeRegExp(text) {
  return text.replace(/[.*+?^${}()|[\]\\]/g, "\\$&");
}

/** The section body for `version` ("v1.2.0" or "1.2.0"), or null. */
export function changelogSection(text, version) {
  const bare = version.replace(/^v/, "");
  if (!/^\d+\.\d+\.\d+(?:-[0-9A-Za-z.-]+)?$/.test(bare)) {
    throw new Error(`Not a release version: "${version}"`);
  }
  // A whole version token: "1.2.0" never matches "1.2.0-beta.1" or "11.2.0".
  const token = new RegExp(
    `(?:^|[^0-9A-Za-z.])v?${escapeRegExp(bare)}(?:$|[^0-9A-Za-z.-])`,
  );

  const lines = text.split(/\r?\n/);
  let start = -1;
  for (let i = 0; i < lines.length; i++) {
    const line = lines[i];
    if (UPSTREAM_HISTORY.test(line)) break;
    if (line.startsWith("## ") && token.test(line.slice(3))) {
      start = i + 1;
      break;
    }
  }
  if (start === -1) return null;

  let end = lines.length;
  for (let i = start; i < lines.length; i++) {
    if (lines[i].startsWith("## ")) {
      end = i;
      break;
    }
  }
  const body = lines.slice(start, end).join("\n").trim();
  return body === "" ? null : body;
}

function main(argv) {
  const [version, file = "CHANGELOG.md"] = argv;
  if (!version) {
    console.error("usage: changelog-section.mjs <version> [CHANGELOG.md]");
    process.exit(2);
  }
  const section = changelogSection(readFileSync(file, "utf8"), version);
  if (section === null) {
    console.error(`No "## ... ${version}" section in ${file}`);
    process.exit(3);
  }
  console.log(section);
}

if (
  process.argv[1] &&
  import.meta.url === pathToFileURL(process.argv[1]).href
) {
  try {
    main(process.argv.slice(2));
  } catch (error) {
    console.error(error.message);
    process.exit(1);
  }
}
