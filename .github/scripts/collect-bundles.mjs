// Copies the installers `tauri build` wrote into one folder under the names
// the release publishes, and prints their size and SHA-256.
//
//   node .github/scripts/collect-bundles.mjs <bundle dir> <out dir> <kind>:<suffix>...
//   node .github/scripts/collect-bundles.mjs src-tauri/target/x86_64-pc-windows-msvc/release/bundle \
//     artifacts nsis:-setup.exe msi:.msi
//
// Each <kind>:<suffix> names a subfolder of the bundle dir and the ending of
// the files to take from it; a kind with no such file fails the run, so a
// silently skipped bundle never reaches a release.
//
// Tauri names files after the product, "JFT Browser_0.38.0_x64-setup.exe".
// GitHub turns the space of an uploaded asset name into a dot, while
// SHA256SUMS.txt would keep the space, and the app's updater looks the
// downloaded asset up in SHA256SUMS.txt by name. So the space becomes a dot
// here, before any checksum is taken.

import { createHash } from "node:crypto";
import {
  copyFileSync,
  mkdirSync,
  readdirSync,
  readFileSync,
  statSync,
} from "node:fs";
import { basename, join } from "node:path";
import { pathToFileURL } from "node:url";

/** The release asset name of a bundle file. */
export function assetName(fileName) {
  return fileName.replaceAll(" ", ".");
}

/** Parses `<kind>:<suffix>`. */
export function parseSpec(spec) {
  const colon = spec.indexOf(":");
  if (colon <= 0 || colon === spec.length - 1) {
    throw new Error(`Expected <kind>:<suffix>, got "${spec}"`);
  }
  const kind = spec.slice(0, colon);
  if (kind.includes("/") || kind.includes("\\") || kind === "..") {
    throw new Error(`Bundle kind must be a folder name, got "${kind}"`);
  }
  return { kind, suffix: spec.slice(colon + 1) };
}

/** The files of `bundleDir/kind` whose names end with `suffix`, sorted. */
export function findBundles(bundleDir, { kind, suffix }) {
  const dir = join(bundleDir, kind);
  let names;
  try {
    names = readdirSync(dir);
  } catch {
    names = [];
  }
  return names
    .filter(
      (name) => name.endsWith(suffix) && statSync(join(dir, name)).isFile(),
    )
    .sort()
    .map((name) => join(dir, name));
}

export function collect(bundleDir, outDir, specs) {
  mkdirSync(outDir, { recursive: true });
  const copied = [];
  for (const spec of specs.map(parseSpec)) {
    const files = findBundles(bundleDir, spec);
    if (files.length === 0) {
      throw new Error(
        `No ${spec.kind} bundle ending with "${spec.suffix}" in ${join(bundleDir, spec.kind)}`,
      );
    }
    for (const file of files) {
      const target = join(outDir, assetName(basename(file)));
      copyFileSync(file, target);
      copied.push(target);
    }
  }
  return copied;
}

function main(argv) {
  const [bundleDir, outDir, ...specs] = argv;
  if (!bundleDir || !outDir || specs.length === 0) {
    console.error(
      "usage: collect-bundles.mjs <bundle dir> <out dir> <kind>:<suffix>...",
    );
    process.exit(2);
  }
  for (const file of collect(bundleDir, outDir, specs)) {
    const sha256 = createHash("sha256")
      .update(readFileSync(file))
      .digest("hex");
    console.log(`${sha256}  ${basename(file)}  (${statSync(file).size} bytes)`);
  }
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
