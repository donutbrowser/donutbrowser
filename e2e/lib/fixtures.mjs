import assert from "node:assert/strict";
import { execFileSync } from "node:child_process";
import { randomBytes } from "node:crypto";
import { existsSync, readdirSync, readFileSync, statSync } from "node:fs";
import {
  chmod,
  copyFile,
  cp,
  mkdir,
  rename,
  rm,
  writeFile,
} from "node:fs/promises";
import os from "node:os";
import path from "node:path";
import { DatabaseSync } from "node:sqlite";
import { crc32 } from "node:zlib";
import {
  WAYFERN_DOWNLOAD_CLIENT_TIMEOUT_MS,
  WAYFERN_DOWNLOAD_TIMEOUT_MS,
} from "./limits.mjs";

/** A Wayfern version new enough for the app and its agent, for profiles that never launch. */
export const TEST_BROWSER_VERSION = "160.0.8200.10";
/** One that starts, but not the agent. */
export const NO_AGENT_BROWSER_VERSION = "159.0.8154.64";

/**
 * An identity for profiles that never launch. Creating a Wayfern profile
 * without one starts the browser to make one, which needs a downloaded
 * Wayfern and the network; browser.test.mjs covers that.
 */
export const TEST_IDENTITY_ID = "e2e-identity";

export function defaultWayfernPath(projectRoot) {
  if (process.env.DONUT_E2E_WAYFERN_PATH) {
    return path.resolve(process.env.DONUT_E2E_WAYFERN_PATH);
  }
  const fixtureRoot = path.join(projectRoot, ".cache", "e2e-wayfern-fixture");
  // Linux and Windows builds are a directory, as the portable archives unpack.
  return path.join(
    fixtureRoot,
    process.platform === "darwin" ? "Wayfern.app" : "wayfern",
  );
}

/** Executable names the app looks for in a Linux or Windows build. */
const WAYFERN_EXECUTABLES = ["wayfern", "chromium", "chrome"].map((name) =>
  process.platform === "win32" ? `${name}.exe` : name,
);

function isDirectory(file) {
  return existsSync(file) && statSync(file).isDirectory();
}

/**
 * Where the cache fixture records which PUBLISHED version it was installed for.
 *
 * The bundle's own `CFBundleShortVersionString` cannot answer that question: a
 * published version and the version stamped inside the bundle it serves do not
 * always agree, and the app keys everything (download registry, profile
 * `version`, release types) off the PUBLISHED string. Comparing the bundle's
 * own version against the published one would therefore call an up-to-date
 * fixture stale and re-download 1 GB on every single run.
 */
function fixtureStampPath(projectRoot) {
  return path.join(
    path.dirname(defaultWayfernPath(projectRoot)),
    "published-version.txt",
  );
}

/**
 * The published version the cache fixture stands for, or `null` when there is
 * no fixture.
 *
 * Falls back to the bundle's own version when no stamp is present, which is
 * what a hand-installed fixture looks like: it is only right when the two
 * agree, and when they do not the fixture is replaced, which is the safe way
 * to be wrong.
 */
export function cachedFixtureVersion(projectRoot) {
  const bundle = defaultWayfernPath(projectRoot);
  if (!existsSync(bundle)) return null;
  const stamp = fixtureStampPath(projectRoot);
  if (existsSync(stamp)) {
    const recorded = readFileSync(stamp, "utf8").trim();
    if (recorded) return recorded;
  }
  return inspectWayfern(bundle).version;
}

export function wayfernExecutable(bundlePath) {
  if (process.platform === "darwin") {
    return path.join(bundlePath, "Contents", "MacOS", "Wayfern");
  }
  if (!isDirectory(bundlePath)) return bundlePath;
  // The executable sits at the top of the build or in its one subdirectory.
  const subdirectories = readdirSync(bundlePath)
    .map((name) => path.join(bundlePath, name))
    .filter(isDirectory);
  for (const dir of [bundlePath, ...subdirectories]) {
    for (const name of WAYFERN_EXECUTABLES) {
      const candidate = path.join(dir, name);
      if (existsSync(candidate) && !isDirectory(candidate)) return candidate;
    }
  }
  return path.join(bundlePath, WAYFERN_EXECUTABLES[0]);
}

export function inspectWayfern(bundlePath) {
  const executable = wayfernExecutable(bundlePath);
  assert.ok(
    existsSync(executable),
    `Wayfern executable is missing: ${executable}`,
  );
  const output =
    process.platform === "darwin"
      ? execFileSync(
          "/usr/bin/plutil",
          [
            "-extract",
            "CFBundleShortVersionString",
            "raw",
            "-o",
            "-",
            path.join(bundlePath, "Contents", "Info.plist"),
          ],
          { encoding: "utf8" },
        ).trim()
      : execFileSync(executable, ["--version"], {
          encoding: "utf8",
          timeout: 15_000,
        }).trim();
  const match = output.match(/(\d+\.\d+\.\d+\.\d+)/);
  assert.ok(match, `Could not parse Wayfern version from: ${output}`);
  return { bundlePath, executable, version: match[1], output };
}

async function cloneAppBundle(source, destination) {
  await mkdir(path.dirname(destination), { recursive: true });
  try {
    execFileSync("/bin/cp", ["-cR", source, destination]);
  } catch (_error) {
    await cp(source, destination, {
      recursive: true,
      preserveTimestamps: true,
      errorOnExist: true,
    });
  }
}

/** Where the app itself resolves the current Wayfern build (api_client.rs). */
const WAYFERN_RELEASE_URL = "https://donutbrowser.com/wayfern.json";

/**
 * The newest published Wayfern version, read from the same manifest the app
 * reads.
 *
 * Deliberately NOT asked of a running app session. Seeding a browser into a
 * session's data root only works before that session starts: a running app
 * runs `cleanup_unused_binaries`, which deletes any binary directory no
 * profile references, and a just-seeded fixture is exactly that. Resolving the
 * version over plain HTTP keeps the seed ahead of app startup.
 */
async function publishedWayfernVersion() {
  const response = await fetch(WAYFERN_RELEASE_URL, {
    signal: AbortSignal.timeout(30_000),
  });
  assert.ok(
    response.ok,
    `Could not read ${WAYFERN_RELEASE_URL}: HTTP ${response.status}`,
  );
  const manifest = await response.json();
  // It names files and folders, so nothing but four numbers may come through.
  const numbers = String(manifest.version).split(".").map(Number);
  assert.ok(
    numbers.length === 4 && numbers.every(Number.isSafeInteger),
    `No Wayfern version published at ${WAYFERN_RELEASE_URL}`,
  );
  return numbers.join(".");
}

async function downloadWayfern(app, version) {
  await app.session.setTimeouts({ script: WAYFERN_DOWNLOAD_TIMEOUT_MS });
  try {
    await app.invoke(
      "download_browser",
      { browserStr: "wayfern", version },
      WAYFERN_DOWNLOAD_CLIENT_TIMEOUT_MS,
    );
  } finally {
    await app.session.setTimeouts();
  }
}

/**
 * Put the build this session just downloaded into the cache fixture, in place
 * of whatever build the cache held before. The swap goes through a staging
 * copy and renames, so a suite that dies mid-copy leaves the old fixture or
 * the new one on disk, never a half-written bundle.
 */
async function cacheDownloadedWayfern(app, projectRoot, version) {
  if (process.env.DONUT_E2E_WAYFERN_PATH) return;
  const destination = defaultWayfernPath(projectRoot);

  const installDir = path.join(
    app.dataRoot,
    "data",
    "binaries",
    "wayfern",
    version,
  );
  const source =
    process.platform === "darwin"
      ? path.join(installDir, "Wayfern.app")
      : installDir;
  const staging = `${destination}.tmp-${process.pid}`;
  const retired = `${destination}.stale-${process.pid}`;
  await rm(staging, { recursive: true, force: true });
  await rm(retired, { recursive: true, force: true });
  try {
    if (process.platform === "darwin") {
      await cloneAppBundle(source, staging);
    } else {
      await mkdir(path.dirname(staging), { recursive: true });
      await cp(source, staging, { recursive: true, preserveTimestamps: true });
    }
    if (existsSync(destination)) await rename(destination, retired);
    await rename(staging, destination);
    // Stamped only after the bundle is in place, so an interrupted swap can
    // never leave a stamp claiming a version the fixture does not hold.
    await writeFile(fixtureStampPath(projectRoot), `${version}\n`);
  } catch (error) {
    await rm(staging, { recursive: true, force: true });
    if (!existsSync(destination) && existsSync(retired)) {
      await rename(retired, destination);
    }
    if (!existsSync(destination)) throw error;
    // The session itself runs the build it downloaded; only the cache is
    // behind, and the next run resolves the published version again and
    // replaces it then.
    console.warn(
      `[donut-e2e] Could not refresh the Wayfern fixture cache: ${error}`,
    );
  } finally {
    await rm(retired, { recursive: true, force: true });
  }
}

/**
 * The script of a stand-in Wayfern that answers Donut's terms questions and
 * nothing else: the terms are accepted when Wayfern's terms file is in the
 * session's home, and accepting them writes it. A status query passes its
 * document as the identity file, and the answer goes to the document's
 * `resultFile`.
 */
const WAYFERN_STATUS_STUB = `#!/bin/sh
if [ "$(uname)" = Darwin ]; then
  terms_file="$HOME/Library/Application Support/Wayfern/license-accepted"
else
  terms_file="\${XDG_CONFIG_HOME:-$HOME/.config}/Wayfern/license-accepted"
fi
doc=
for arg in "$@"; do
  case "$arg" in
    --accept-terms-and-conditions)
      mkdir -p "$(dirname "$terms_file")" && date +%s > "$terms_file"
      exit $? ;;
    --wayfern-identity-file=*) doc="\${arg#--wayfern-identity-file=}" ;;
  esac
done
[ -n "$doc" ] || exit 1
result=$(sed -n 's/.*"resultFile":"\\([^"]*\\)".*/\\1/p' "$doc")
terms=required
[ -f "$terms_file" ] && terms=accepted
printf '{"terms":"%s"}' "$terms" > "$result"
`;

/**
 * A stand-in browser: it answers CDP like one page of a running Wayfern and
 * closes when asked. For suites that need a profile to run, not a browser.
 */
const WAYFERN_BROWSER_STUB = `
import { createHash } from "node:crypto";
import { readFileSync } from "node:fs";
import http from "node:http";
const value = (name) =>
  process.argv.find((arg) => arg.startsWith(name + "="))?.slice(name.length + 1);
const port = Number(value("--remote-debugging-port"));
const file = value("--wayfern-identity-file");
const identityId = file ? JSON.parse(readFileSync(file, "utf8")).identityId : null;
const page = () => [{
  id: "page", type: "page", title: "", url: "about:blank",
  webSocketDebuggerUrl: "ws://127.0.0.1:" + port + "/devtools/page/page",
}];
const server = http.createServer((request, response) => {
  response.setHeader("content-type", "application/json");
  response.end(JSON.stringify(request.url.startsWith("/json/version")
    ? { Browser: "Wayfern", webSocketDebuggerUrl: "ws://127.0.0.1:" + port + "/devtools/browser/b" }
    : page()));
});
server.on("upgrade", (request, socket) => {
  const accept = createHash("sha1")
    .update(request.headers["sec-websocket-key"] + "258EAFA5-E914-47DA-95CA-C5AB0DC85B11")
    .digest("base64");
  socket.write("HTTP/1.1 101 Switching Protocols\\r\\nUpgrade: websocket\\r\\n" +
    "Connection: Upgrade\\r\\nSec-WebSocket-Accept: " + accept + "\\r\\n\\r\\n");
  socket.on("error", () => {});
  let buffer = Buffer.alloc(0);
  socket.on("data", (chunk) => {
    buffer = Buffer.concat([buffer, chunk]);
    while (buffer.length >= 6) {
      let length = buffer[1] & 127;
      let at = 2;
      if (length === 126) { length = buffer.readUInt16BE(2); at = 4; }
      else if (length === 127) { length = Number(buffer.readBigUInt64BE(2)); at = 10; }
      if (buffer.length < at + 4 + length) return;
      const mask = buffer.subarray(at, at + 4);
      const data = Buffer.from(buffer.subarray(at + 4, at + 4 + length)).map((b, i) => b ^ mask[i % 4]);
      const opcode = buffer[0] & 15;
      buffer = buffer.subarray(at + 4 + length);
      if (opcode === 8) { socket.end(); return; }
      if (opcode !== 1) continue;
      const { id, method } = JSON.parse(data.toString());
      const reply = Buffer.from(JSON.stringify({ id, result: method === "Wayfern.getIdentity" ? { identityId, identity: {} } : {} }));
      const head = reply.length < 126
        ? Buffer.from([129, reply.length])
        : Buffer.from([129, 126, reply.length >> 8, reply.length & 255]);
      socket.write(Buffer.concat([head, reply]));
      if (method === "Browser.close") setTimeout(() => process.exit(0), 50);
    }
  });
});
server.listen(port, "127.0.0.1");
process.on("SIGTERM", () => process.exit(0));
// A failed test can leave it behind.
setTimeout(() => process.exit(0), 600_000);
`;

/**
 * Puts the stand-in Wayfern into `installDir`, for suites that never launch a
 * browser but meet the terms gate, which asks the browser. Windows runs a real
 * executable only, so there it is a program built with the e2e app.
 * With `runs` it also stays open as a stand-in browser when a profile launches.
 */
export async function installWayfernStatusStub(
  installDir,
  projectRoot,
  { runs = false } = {},
) {
  if (process.platform === "win32") {
    await copyFile(
      path.join(projectRoot, "e2e/app/target/debug/wayfern-stub.exe"),
      path.join(installDir, "wayfern.exe"),
    );
    // The app takes an executable without a library beside it for a broken
    // install.
    await writeFile(path.join(installDir, "stub.dll"), "");
    if (runs) {
      await writeFile(
        path.join(installDir, "stand-in-browser.mjs"),
        WAYFERN_BROWSER_STUB,
      );
    }
    await mkdir(path.join(installDir, "wayfern_fonts"), { recursive: true });
    await writeFile(path.join(installDir, "wayfern_fonts", "stub"), "");
    return;
  }
  const executable =
    process.platform === "darwin"
      ? path.join(installDir, "Wayfern.app", "Contents", "MacOS", "Wayfern")
      : path.join(installDir, "wayfern");
  await mkdir(path.dirname(executable), { recursive: true });
  if (runs) {
    const browser = path.join(installDir, "stand-in-browser.mjs");
    await writeFile(browser, WAYFERN_BROWSER_STUB);
    await writeFile(
      executable,
      WAYFERN_STATUS_STUB.replace(
        "doc=\n",
        `case "$*" in *--remote-debugging-port=*) exec "${process.execPath}" "${browser}" "$@" ;; esac\ndoc=\n`,
      ),
      { mode: 0o755 },
    );
  } else {
    await writeFile(executable, WAYFERN_STATUS_STUB, { mode: 0o755 });
  }
  // The app counts a build as installed only with its font packs.
  const fonts =
    process.platform === "darwin"
      ? path.join(
          installDir,
          "Wayfern.app",
          "Contents",
          "Frameworks",
          "Wayfern Framework.framework",
          "Versions",
          "1",
          "Resources",
          "wayfern_fonts",
        )
      : path.join(installDir, "wayfern_fonts");
  await mkdir(fonts, { recursive: true });
  await writeFile(path.join(fonts, "stub"), "");
}

export async function seedWayfern(dataRoot, wayfern) {
  const installDir = path.join(
    dataRoot,
    "data",
    "binaries",
    "wayfern",
    wayfern.version,
  );
  await mkdir(installDir, { recursive: true });
  if (process.platform === "darwin") {
    await cloneAppBundle(
      wayfern.bundlePath,
      path.join(installDir, "Wayfern.app"),
    );
  } else if (isDirectory(wayfern.bundlePath)) {
    await cp(wayfern.bundlePath, installDir, {
      recursive: true,
      preserveTimestamps: true,
    });
  } else {
    const name = process.platform === "win32" ? "wayfern.exe" : "wayfern";
    const destination = path.join(installDir, name);
    await copyFile(wayfern.executable, destination);
    if (process.platform !== "win32") {
      await chmod(destination, 0o755);
    }
  }
  const registry = {
    browsers: {
      wayfern: {
        [wayfern.version]: {
          browser: "wayfern",
          version: wayfern.version,
          file_path: installDir,
        },
      },
    },
  };
  const registryPath = path.join(
    dataRoot,
    "data",
    "data",
    "downloaded_browsers.json",
  );
  await mkdir(path.dirname(registryPath), { recursive: true });
  await writeFile(registryPath, `${JSON.stringify(registry, null, 2)}\n`);
  return installDir;
}

/**
 * Make the newest published Wayfern available to `app` and report the version
 * it will run.
 *
 * `DONUT_E2E_WAYFERN_PATH` pins an explicit bundle and is used as given: that
 * is how a locally built browser gets under test. Without it the suite runs
 * the build the product would offer today, always. The ignored cache fixture
 * only ever saves the download: it is used when it holds exactly that build
 * and replaced when it holds any other, so a cache filled months ago can never
 * quietly keep an old browser under test.
 */
export async function prepareWayfern(app, projectRoot) {
  const localBundle = defaultWayfernPath(projectRoot);
  if (process.env.DONUT_E2E_WAYFERN_PATH) {
    const wayfern = inspectWayfern(localBundle);
    await seedWayfern(app.dataRoot, wayfern);
    return { version: wayfern.version, source: "pinned fixture" };
  }

  const version = await publishedWayfernVersion();
  const cachedVersion = cachedFixtureVersion(projectRoot);
  if (cachedVersion === version) {
    // Seeded under the PUBLISHED version, not the bundle's own, because that
    // is the string the app itself would have registered had it downloaded
    // this build, and what every later `version` assertion compares against.
    // Seeded BEFORE the app starts, or its unused-binary cleanup deletes it.
    await seedWayfern(app.dataRoot, {
      ...inspectWayfern(localBundle),
      version,
    });
    return { version, source: "cached fixture" };
  }
  if (cachedVersion) {
    console.log(
      `[donut-e2e] Cached Wayfern fixture ${cachedVersion} is not the published ${version}; replacing it`,
    );
    // The session's version list was to name the stale fixture; it names the
    // version the app downloads now. Seeded when the app starts.
    if (!app.session && app.seedVersionCache) app.seedVersionCache = version;
  }

  if (!app.session) await app.start();
  await downloadWayfern(app, version);
  await cacheDownloadedWayfern(app, projectRoot, version);
  return { version, source: "published download" };
}

export function wireGuardFixture() {
  return [
    "[Interface]",
    "PrivateKey = AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA=",
    "Address = 10.88.0.2/32",
    "DNS = 1.1.1.1",
    "",
    "[Peer]",
    "PublicKey = AQEBAQEBAQEBAQEBAQEBAQEBAQEBAQEBAQEBAQEBAQE=",
    "Endpoint = 127.0.0.1:51820",
    "AllowedIPs = 0.0.0.0/0",
    "PersistentKeepalive = 25",
    "",
  ].join("\n");
}

export function extensionZipBase64() {
  // A deterministic Manifest V3 ZIP containing only manifest.json. Generated
  // once and kept inline so the suite has no archiver dependency.
  return "UEsDBBQAAAAAAE8K9Fxo1IfNawAAAGsAAAANAAAAbWFuaWZlc3QuanNvbnsibWFuaWZlc3RfdmVyc2lvbiI6MywibmFtZSI6IkRvbnV0IEUyRSBGaXh0dXJlIiwidmVyc2lvbiI6IjEuMC4wIiwiZGVzY3JpcHRpb24iOiJJc29sYXRlZCB0ZXN0IGV4dGVuc2lvbiJ9UEsBAhQDFAAAAAAATwr0XGjUh81rAAAAawAAAA0AAAAAAAAAAAAAAIABAAAAAG1hbmlmZXN0Lmpzb25QSwUGAAAAAAEAAQA7AAAAlgAAAAAA";
}

// 1980-01-01 00:00, the earliest timestamp the ZIP format can carry. Fixed so
// two calls with the same entries produce byte-identical archives.
const DOS_TIME = 0;
const DOS_DATE = 0x0021;

/**
 * Build a ZIP archive from `entries` (`{ name, data }`) with every member
 * stored, not deflated.
 *
 * Stored is what the inline fixture above already is, and it is load-bearing
 * for the oversized fixture below: the assertion is about a request body that
 * has to stay over the limit under test, so nothing in the archive may shrink
 * the padding back under it.
 */
export function buildStoredZip(entries) {
  const locals = [];
  const central = [];
  let offset = 0;

  for (const { name, data } of entries) {
    const nameBytes = Buffer.from(name, "utf8");
    const body = Buffer.isBuffer(data) ? data : Buffer.from(data);
    const checksum = crc32(body);

    const local = Buffer.alloc(30);
    local.writeUInt32LE(0x04034b50, 0);
    local.writeUInt16LE(20, 4);
    local.writeUInt16LE(DOS_TIME, 10);
    local.writeUInt16LE(DOS_DATE, 12);
    local.writeUInt32LE(checksum, 14);
    local.writeUInt32LE(body.length, 18);
    local.writeUInt32LE(body.length, 22);
    local.writeUInt16LE(nameBytes.length, 26);
    locals.push(local, nameBytes, body);

    const entry = Buffer.alloc(46);
    entry.writeUInt32LE(0x02014b50, 0);
    entry.writeUInt16LE(20, 4);
    entry.writeUInt16LE(20, 6);
    entry.writeUInt16LE(DOS_TIME, 12);
    entry.writeUInt16LE(DOS_DATE, 14);
    entry.writeUInt32LE(checksum, 16);
    entry.writeUInt32LE(body.length, 20);
    entry.writeUInt32LE(body.length, 24);
    entry.writeUInt16LE(nameBytes.length, 28);
    entry.writeUInt32LE(offset, 42);
    central.push(entry, nameBytes);

    offset += local.length + nameBytes.length + body.length;
  }

  const directory = Buffer.concat(central);
  const end = Buffer.alloc(22);
  end.writeUInt32LE(0x06054b50, 0);
  end.writeUInt16LE(entries.length, 8);
  end.writeUInt16LE(entries.length, 10);
  end.writeUInt32LE(directory.length, 12);
  end.writeUInt32LE(offset, 16);

  return Buffer.concat([...locals, directory, end]);
}

export const OVERSIZED_EXTENSION_NAME = "Donut E2E Oversized Fixture";

/**
 * A valid Manifest V3 ZIP padded past the 2 MiB body limit axum applies by
 * default, so the raised limit on the extension routes is the only reason a
 * request carrying it can succeed.
 *
 * The padding is random bytes, and the archive stores rather than deflates
 * them, so neither the fixture nor the transport can quietly shrink the body
 * back under the limit and turn the assertion into a tautology.
 */
export function oversizedExtensionZipBase64(paddingBytes = 3 * 1024 * 1024) {
  return buildStoredZip([
    {
      name: "manifest.json",
      data: `${JSON.stringify(
        {
          manifest_version: 3,
          name: OVERSIZED_EXTENSION_NAME,
          version: "1.0.0",
          description: "Isolated oversized test extension",
        },
        null,
        2,
      )}\n`,
    },
    { name: "payload.bin", data: randomBytes(paddingBytes) },
  ]).toString("base64");
}

// What `_locales/<default_locale>/messages.json` resolves the manifest's
// placeholders to. Deliberately free of the `__MSG_` marker so a test can
// assert the stored record carries no placeholder anywhere.
export const LOCALIZED_EXTENSION_MESSAGES = {
  extName: "Donut E2E Localized Blocker",
  extDescription: "Resolved from the default locale, not the manifest",
  extAuthor: "Donut E2E Localization",
};

/**
 * A Manifest V3 ZIP shaped the way Chrome Web Store extensions actually ship:
 * `name`, `description` and `author` are `__MSG_key__` placeholders and the
 * real strings live in `_locales/<default_locale>/messages.json`. uBlock Origin
 * Lite is exactly this, which is why an importer that stores the manifest
 * verbatim shows users `__MSG_extName__`.
 *
 * Pass `messages: {}` for a locale file that resolves none of the placeholders,
 * or `messages: null` to omit the locale file entirely.
 */
export function localizedExtensionZipBase64({
  defaultLocale = "en",
  messages = LOCALIZED_EXTENSION_MESSAGES,
} = {}) {
  const entries = [
    {
      name: "manifest.json",
      data: `${JSON.stringify(
        {
          manifest_version: 3,
          name: "__MSG_extName__",
          version: "2.4.0",
          description: "__MSG_extDescription__",
          author: "__MSG_extAuthor__",
          default_locale: defaultLocale,
        },
        null,
        2,
      )}\n`,
    },
  ];
  if (messages) {
    entries.push({
      name: `_locales/${defaultLocale}/messages.json`,
      data: `${JSON.stringify(
        Object.fromEntries(
          Object.entries(messages).map(([key, message]) => [key, { message }]),
        ),
        null,
        2,
      )}\n`,
    });
  }
  return buildStoredZip(entries).toString("base64");
}

// A 1x1 PNG, inline for the same reason the ZIP above is: no encoder
// dependency, and the exact bytes are what the icon assertions compare.
const EXTENSION_ICON_PNG_BASE64 =
  "iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mNk+M9QDwADhgGAWjR9awAAAABJRU5ErkJggg==";

export function extensionIconPngBase64() {
  return EXTENSION_ICON_PNG_BASE64;
}

/**
 * Write a real unpacked Manifest V3 extension at `directory` and return its
 * absolute path.
 *
 * Unlike the ZIP fixture this one declares `icons` and ships the file they
 * point at, so importing the folder exercises icon extraction for both import
 * modes: linking reads the icon straight out of the folder, copying reads it
 * back out of the ZIP the importer builds. The background service worker is
 * what makes a loaded copy observable over CDP, which registers a
 * `chrome-extension://<id>/background.js` target.
 */
export async function writeUnpackedExtension(
  directory,
  { name = "Donut E2E Unpacked", version = "1.0.0" } = {},
) {
  const absolute = path.resolve(directory);
  await mkdir(path.join(absolute, "icons"), { recursive: true });
  await writeFile(
    path.join(absolute, "manifest.json"),
    `${JSON.stringify(
      {
        manifest_version: 3,
        name,
        version,
        description: "Isolated unpacked test extension",
        icons: { 16: "icons/icon-16.png", 48: "icons/icon-48.png" },
        background: { service_worker: "background.js" },
      },
      null,
      2,
    )}\n`,
  );
  await writeFile(
    path.join(absolute, "background.js"),
    [
      "globalThis.__donutE2eExtension = chrome.runtime.id;",
      "chrome.runtime.onInstalled.addListener(() => {",
      "  console.log('donut e2e extension installed');",
      "});",
      "",
    ].join("\n"),
  );
  const icon = Buffer.from(EXTENSION_ICON_PNG_BASE64, "base64");
  for (const size of [16, 48]) {
    await writeFile(path.join(absolute, "icons", `icon-${size}.png`), icon);
  }
  return absolute;
}

export function currentHostOs() {
  return os.platform() === "darwin"
    ? "macos"
    : os.platform() === "win32"
      ? "windows"
      : "linux";
}

/**
 * Write a Chromium cookie store at schema version 24 with plaintext values.
 *
 * Plaintext is deliberate: it is what a store looks like when the source
 * browser could not reach its keyring, and it lets the suite assert that
 * import seals every row with the target profile's key. Chromium reads a row
 * whose `encrypted_value` is empty, and drops any row where both columns are
 * set, so "value cleared and encrypted_value populated" is the only shape that
 * actually loads.
 */
export function writeChromiumCookies(dbPath, cookies) {
  const db = new DatabaseSync(dbPath);
  db.exec(`
    CREATE TABLE cookies(
      creation_utc INTEGER NOT NULL,
      host_key TEXT NOT NULL,
      top_frame_site_key TEXT NOT NULL,
      name TEXT NOT NULL,
      value TEXT NOT NULL,
      encrypted_value BLOB NOT NULL DEFAULT '',
      path TEXT NOT NULL,
      expires_utc INTEGER NOT NULL,
      is_secure INTEGER NOT NULL,
      is_httponly INTEGER NOT NULL,
      last_access_utc INTEGER NOT NULL,
      has_expires INTEGER NOT NULL DEFAULT 1,
      is_persistent INTEGER NOT NULL DEFAULT 1,
      priority INTEGER NOT NULL DEFAULT 1,
      samesite INTEGER NOT NULL DEFAULT -1,
      source_scheme INTEGER NOT NULL DEFAULT 0,
      source_port INTEGER NOT NULL DEFAULT -1,
      last_update_utc INTEGER NOT NULL DEFAULT 0,
      source_type INTEGER NOT NULL DEFAULT 0,
      has_cross_site_ancestor INTEGER NOT NULL DEFAULT 0
    );
    CREATE UNIQUE INDEX cookies_unique_index
      ON cookies(host_key, top_frame_site_key, name, path);
    CREATE TABLE meta(key LONGVARCHAR NOT NULL UNIQUE PRIMARY KEY, value LONGVARCHAR);
    INSERT INTO meta VALUES('version', '24');
    INSERT INTO meta VALUES('last_compatible_version', '24');
  `);
  const insert = db.prepare(
    `INSERT INTO cookies(creation_utc, host_key, top_frame_site_key, name, value,
       encrypted_value, path, expires_utc, is_secure, is_httponly, last_access_utc)
     VALUES(?, ?, '', ?, ?, ?, '/', 0, 0, 0, 0)`,
  );
  // `encrypted` cookies are written the way Chromium's v23->v24 migration
  // does: BindString into a BLOB column, which leaves the storage class as
  // TEXT. Reading that as a strict blob returns empty and silently blanks the
  // cookie, so the suite has to reproduce it rather than only binding blobs.
  const insertAsText = db.prepare(
    `INSERT INTO cookies(creation_utc, host_key, top_frame_site_key, name, value,
       encrypted_value, path, expires_utc, is_secure, is_httponly, last_access_utc)
     VALUES(?, ?, '', ?, '', CAST(? AS TEXT), '/', 0, 0, 0, 0)`,
  );
  let creation = 13000000000000000;
  for (const cookie of cookies) {
    if (cookie.encryptedValueText === undefined) {
      insert.run(creation++, cookie.host, cookie.name, cookie.value, "");
    } else {
      insertAsText.run(
        creation++,
        cookie.host,
        cookie.name,
        cookie.encryptedValueText,
      );
    }
  }
  db.close();
}

/** Write a Chromium History database holding the given URLs. */
export function writeChromiumHistory(dbPath, urls) {
  const db = new DatabaseSync(dbPath);
  db.exec(`
    CREATE TABLE urls(
      id INTEGER PRIMARY KEY AUTOINCREMENT,
      url LONGVARCHAR,
      title LONGVARCHAR,
      visit_count INTEGER DEFAULT 0 NOT NULL,
      typed_count INTEGER DEFAULT 0 NOT NULL,
      last_visit_time INTEGER NOT NULL,
      hidden INTEGER DEFAULT 0 NOT NULL
    );
    CREATE TABLE meta(key LONGVARCHAR NOT NULL UNIQUE PRIMARY KEY, value LONGVARCHAR);
    INSERT INTO meta VALUES('version', '69');
    INSERT INTO meta VALUES('last_compatible_version', '16');
  `);
  const insert = db.prepare(
    "INSERT INTO urls(url, title, visit_count, typed_count, last_visit_time, hidden) VALUES(?, ?, 1, 0, ?, 0)",
  );
  let visit = 13000000000000000;
  for (const url of urls) {
    insert.run(url, url, visit++);
  }
  db.close();
}

/** The name and version the CRX fixture's own manifest declares. */
export const CRX_EXTENSION_NAME = "Donut E2E Web Extension";
export const CRX_EXTENSION_VERSION = "3.2.1";

/**
 * Wrap `zip` in a CRX3 container, the shape the Chrome Web Store actually
 * serves: `Cr24`, a little-endian format version of 3, a little-endian header
 * length, that many bytes of signature header, and only then the ZIP.
 *
 * The header bytes are filler — nothing in Donut verifies the signature, and a
 * real one would need a packing key. What a test built on this proves is that
 * the importer reads the ZIP at the offset the header declares instead of
 * scanning the file for a `PK` marker, which is the bug the format invites.
 */
export function buildCrx3(zip, headerBytes = 137) {
  const prefix = Buffer.alloc(12);
  prefix.write("Cr24", 0, "ascii");
  prefix.writeUInt32LE(3, 4);
  prefix.writeUInt32LE(headerBytes, 8);
  return Buffer.concat([prefix, Buffer.alloc(headerBytes, 0x42), zip]);
}

/** A CRX3 whose payload is a real Manifest V3 archive. */
export function extensionCrx3({
  name = CRX_EXTENSION_NAME,
  version = CRX_EXTENSION_VERSION,
} = {}) {
  return buildCrx3(
    buildStoredZip([
      {
        name: "manifest.json",
        data: `${JSON.stringify(
          {
            manifest_version: 3,
            name,
            version,
            description: "Isolated test extension served over a link",
          },
          null,
          2,
        )}\n`,
      },
    ]),
  );
}

/**
 * The form page the MCP locator and typing checks run against. Each part
 * stands for a kind of field agents reported trouble with: a search input and
 * a search textarea named by id, a controlled input that keeps only what real
 * input events gave it, an autocomplete whose input is transparent and one
 * pixel wide, two fields whose names differ by a suffix, radios drawn by their
 * labels, a grid of day cells, a field the page empties after every key, and
 * a textarea far down the page beside a fixed banner that covers the bottom of
 * the window.
 */
export function mcpFormsPage() {
  const days = Array.from(
    { length: 31 },
    (_, i) =>
      `<div role="option" aria-label="Choose October ${i + 1}, 2026" data-day="${i + 1}">${i + 1}</div>`,
  ).join("");
  return `<!doctype html>
<html>
  <head>
    <title>Donut E2E MCP Forms</title>
    <style>
      body { font: 14px sans-serif; margin: 0; padding: 16px 16px 160px; }
      .row { margin: 10px 0; }
      .control { position: relative; width: 320px; min-height: 36px; border: 1px solid #888; border-radius: 4px; display: flex; align-items: center; padding: 0 8px; cursor: text; }
      .control .placeholder { position: absolute; left: 8px; color: #777; pointer-events: none; }
      .control input { width: 1px; opacity: 0; border: 0; padding: 0; outline: 0; font: inherit; background: none; }
      .choice { position: relative; display: inline-block; padding-left: 24px; margin-right: 16px; }
      .choice input { position: absolute; z-index: -1; opacity: 0; left: 0; top: 2px; width: 16px; height: 16px; margin: 0; }
      .choice label::before { content: ""; position: absolute; left: 0; top: 2px; width: 14px; height: 14px; border: 1px solid #333; border-radius: 50%; }
      .choice input:checked + label::before { background: #333; }
      .days { display: grid; grid-template-columns: repeat(7, 36px); gap: 2px; }
      .days div { height: 28px; display: flex; align-items: center; justify-content: center; border: 1px solid #ccc; cursor: pointer; }
      .spacer { height: 900px; }
      #fixedban { position: fixed; left: 0; right: 0; bottom: 0; height: 110px; z-index: 10; background: #333; color: #fff; }
    </style>
  </head>
  <body>
    <h1>MCP forms</h1>
    <div class="row"><input id="searchInput" name="search" placeholder="Search Wikipedia"></div>
    <div class="row"><textarea id="sb_form_q" name="q" rows="1" placeholder="Ask me anything"></textarea></div>
    <div class="row"><label for="react-name">Full name</label> <input id="react-name" name="fullName"></div>
    <div class="row">
      <label for="first-name">First Name</label> <input id="first-name" name="firstName">
      <label for="first-name-optional">First Name (optional)</label> <input id="first-name-optional" name="firstNameOptional">
    </div>
    <div class="row">
      <div id="subjects" class="control"><span class="placeholder">Subjects</span><input id="subjectsInput" aria-label="Subjects" autocomplete="off"></div>
      <ul id="subjects-menu"></ul>
    </div>
    <div class="row">
      <div class="choice"><input type="radio" name="gender" id="gender-radio-1" value="Male"><label for="gender-radio-1">Male</label></div>
      <div class="choice"><input type="radio" name="gender" id="gender-radio-2" value="Female"><label for="gender-radio-2">Female</label></div>
    </div>
    <div class="row"><div id="days" class="days" role="listbox" aria-label="October 2026">${days}</div></div>
    <div class="row"><input id="locked" name="locked" aria-label="Locked"></div>
    <div class="spacer"></div>
    <div class="row"><label for="currentAddress">Current Address</label><br><textarea id="currentAddress" name="currentAddress" rows="5" cols="40"></textarea></div>
    <div class="spacer"></div>
    <div id="fixedban">Advertisement</div>
    <script>
      (() => {
        const banner = document.getElementById("fixedban");
        banner.addEventListener("mousedown", () => {
          banner.dataset.clicks = String(Number(banner.dataset.clicks || 0) + 1);
        });

        // A controlled input as React keeps one: a value a script assigns moves
        // the tracker, so the input event after it changes nothing, and every
        // render puts the state back into the field.
        const named = document.getElementById("react-name");
        const native = Object.getOwnPropertyDescriptor(HTMLInputElement.prototype, "value");
        let state = "";
        let tracked = "";
        Object.defineProperty(named, "value", {
          configurable: true,
          get() { return native.get.call(this); },
          set(value) { tracked = String(value); native.set.call(this, value); },
        });
        named.addEventListener("input", () => {
          const now = native.get.call(named);
          if (now !== tracked) {
            tracked = now;
            state = now;
            named.dataset.state = state;
          }
        });
        setInterval(() => {
          if (native.get.call(named) !== state) {
            native.set.call(named, state);
            tracked = state;
          }
        }, 50);

        // An autocomplete: a click anywhere on the control focuses its input,
        // which grows and shows itself only once it holds text.
        const control = document.getElementById("subjects");
        const subject = document.getElementById("subjectsInput");
        const placeholder = control.querySelector(".placeholder");
        const menu = document.getElementById("subjects-menu");
        control.addEventListener("mousedown", (event) => {
          if (event.target !== subject) {
            event.preventDefault();
            subject.focus();
          }
        });
        subject.addEventListener("input", () => {
          const typed = subject.value;
          subject.style.width = typed ? typed.length + 1 + "ch" : "1px";
          subject.style.opacity = typed ? "1" : "0";
          placeholder.style.display = typed ? "none" : "";
          menu.innerHTML = ["Maths", "Physics", "Chemistry"]
            .filter((option) => typed && option.toLowerCase().startsWith(typed.toLowerCase()))
            .map((option) => "<li>" + option + "</li>")
            .join("");
        });

        // A field the page empties after every key.
        const locked = document.getElementById("locked");
        locked.addEventListener("input", () => {
          locked.value = "";
        });

        const daysGrid = document.getElementById("days");
        daysGrid.addEventListener("click", (event) => {
          const day = event.target.closest("[data-day]");
          if (day) daysGrid.dataset.picked = day.dataset.day;
        });
        window.__formsReady = true;
      })();
    </script>
  </body>
</html>`;
}

/**
 * Native dialogs a site opens: an inline Save link that answers with a
 * validation alert, a confirm, a prompt, and a field typed into later from a
 * background tab. An Actions menu closes when the page loses focus, as many
 * sites' menus do. `?alert-on-load` opens an alert while the page loads.
 */
export function mcpItemsPage() {
  return `<!doctype html>
<html>
  <head><title>MCP items</title></head>
  <body>
    <nav><ul class="menu">
      <li><a href="/">Home</a></li><li><a href="/deals">Deals</a></li>
      <li><a href="/new">New arrivals</a></li><li><a href="/help">Help</a></li>
    </ul></nav>
    <main>
      <h1>Results</h1>
      <div class="grid" id="grid"></div>
      <button id="next" type="button">Next</button>
    </main>
    <script>
      (() => {
        const pages = [
          [["1", "Blue Mug", "$12.99"], ["2", "Red Cup", "€8,50"], ["3", "Green Plate", "1,299.00 USD"]],
          [["4", "White Bowl", "£5"], ["5", "Steel Pan", "$20"], ["6", "Black Pot", "$3.10"]],
        ];
        const grid = document.getElementById("grid");
        const show = (index) => {
          grid.replaceChildren(
            ...pages[index].map(([id, title, price]) => {
              const card = document.createElement("article");
              card.className = "card";
              card.innerHTML =
                '<a href="/p/' + id + '"><h3>' + title + '</h3></a><div class="price">' + price + "</div>";
              return card;
            }),
          );
        };
        show(0);
        document.getElementById("next").addEventListener("click", () => {
          setTimeout(() => show(1), 150);
        });
        window.__itemsReady = true;
      })();
    </script>
  </body>
</html>`;
}

export function mcpDialogsPage() {
  return `<!doctype html>
<html>
  <head>
    <title>Donut E2E MCP Dialogs</title>
    <style>
      body { font: 14px sans-serif; margin: 0; padding: 16px; }
      .row { margin: 12px 0; }
      input { width: 260px; height: 24px; }
    </style>
  </head>
  <body>
    <h1>MCP dialogs</h1>
    <div class="row"><a href="#" id="save">Save</a></div>
    <div class="row"><button id="delete" type="button">Delete</button></div>
    <div class="row"><button id="rename" type="button">Rename</button></div>
    <div class="row"><label for="later">Later</label> <input id="later" name="later"></div>
    <div class="row">
      <button id="actions" type="button" aria-haspopup="menu" aria-expanded="false">Actions</button>
      <div id="actions-menu" role="menu" hidden><button id="edit" type="button" role="menuitem">Edit</button></div>
    </div>
    <script>
      (() => {
        document.getElementById("save").addEventListener("click", (event) => {
          event.preventDefault();
          alert("Validation error: name is required");
          document.body.dataset.saved = "after-alert";
        });
        document.getElementById("delete").addEventListener("click", () => {
          document.body.dataset.deleted = String(confirm("Delete it?"));
        });
        document.getElementById("rename").addEventListener("click", () => {
          document.body.dataset.renamed = String(prompt("New name?", "Ann"));
        });
        const actions = document.getElementById("actions");
        const menu = document.getElementById("actions-menu");
        const setOpen = (open) => {
          actions.setAttribute("aria-expanded", String(open));
          menu.hidden = !open;
        };
        actions.addEventListener("click", () => {
          setOpen(actions.getAttribute("aria-expanded") !== "true");
        });
        window.addEventListener("blur", () => setOpen(false));
        document.getElementById("edit").addEventListener("click", () => {
          document.body.dataset.menu = "edit";
          setOpen(false);
        });
        const later = document.getElementById("later");
        later.addEventListener("keydown", () => {
          later.dataset.keys = String(Number(later.dataset.keys || 0) + 1);
        });
        window.__dialogsReady = true;
        if (location.search.includes("alert-on-load")) alert("Hello on load");
      })();
    </script>
  </body>
</html>`;
}

// A control in a cross-origin frame that sits in a closed shadow root, the
// way a captcha widget draws its checkbox: no script in the page can see it.
export function mcpFramesPage() {
  return `<!doctype html>
<html>
  <head>
    <title>Donut E2E MCP Frames</title>
    <style>body { font: 14px sans-serif; margin: 0; padding: 16px; }</style>
  </head>
  <body>
    <h1>MCP frames</h1>
    <div id="widget"></div>
    <script>
      (() => {
        const root = document.getElementById("widget").attachShadow({ mode: "closed" });
        const frame = document.createElement("iframe");
        frame.title = "Widget containing a challenge";
        frame.style.cssText = "width: 300px; height: 180px; border: 0";
        frame.src = "http://localhost:" + location.port + "/mcp-frame-control";
        root.append(frame);
        window.addEventListener("message", (event) => {
          if (event.data === "ready") window.__framesReady = true;
          if (event.data === "checked") document.body.dataset.checked = "yes";
          if (String(event.data).startsWith("held:")) document.body.dataset.held = event.data.slice(5);
          if (String(event.data).startsWith("slid:")) document.body.dataset.slid = event.data.slice(5);
        });
      })();
    </script>
  </body>
</html>`;
}

export function mcpFrameControlPage() {
  return `<!doctype html>
<html>
  <body style="margin: 0; padding: 20px; font: 14px sans-serif">
    <label><input type="checkbox" id="human"> Verify you are human</label>
    <p><button id="hold" type="button">Press and hold</button></p>
    <div style="width: 240px; height: 36px; background: #ddd">
      <div id="slide" role="slider" aria-label="Slide to verify" tabindex="0" style="position: relative; width: 36px; height: 36px; background: #36c; touch-action: none"></div>
    </div>
    <script>
      document.getElementById("human").addEventListener("change", () => parent.postMessage("checked", "*"));
      const hold = document.getElementById("hold");
      let down = 0;
      hold.addEventListener("pointerdown", () => { down = performance.now(); });
      hold.addEventListener("pointerup", () => {
        if (down) parent.postMessage("held:" + Math.round(performance.now() - down), "*");
        down = 0;
      });
      const slide = document.getElementById("slide");
      let grabbed = null;
      slide.addEventListener("pointerdown", (event) => { grabbed = event.clientX; slide.setPointerCapture(event.pointerId); });
      slide.addEventListener("pointermove", (event) => { if (grabbed !== null) slide.style.left = event.clientX - grabbed + "px"; });
      slide.addEventListener("pointerup", (event) => {
        if (grabbed !== null) parent.postMessage("slid:" + Math.round(event.clientX - grabbed), "*");
        grabbed = null;
      });
      parent.postMessage("ready", "*");
    </script>
  </body>
</html>`;
}
