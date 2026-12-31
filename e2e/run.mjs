#!/usr/bin/env node

import { spawn, spawnSync } from "node:child_process";
import {
  copyFileSync,
  createReadStream,
  createWriteStream,
  existsSync,
  readFileSync,
  rmSync,
  statSync,
} from "node:fs";
import {
  mkdir,
  mkdtemp,
  readdir,
  readFile,
  rename,
  rm,
  statfs,
  writeFile,
} from "node:fs/promises";
import http from "node:http";
import https from "node:https";
import net from "node:net";
import os from "node:os";
import path from "node:path";
import { pipeline } from "node:stream/promises";
import { fileURLToPath } from "node:url";
import { ensureRclone, serveS3Args } from "../scripts/rclone.mjs";
import { createSafeDiagnostics } from "./lib/diagnostics.mjs";
import {
  extensionCrx3,
  mcpDialogsPage,
  mcpFormsPage,
  mcpFrameControlPage,
  mcpFramesPage,
  mcpItemsPage,
} from "./lib/fixtures.mjs";
import { DRIVER_COMMAND_TIMEOUT_SECONDS } from "./lib/limits.mjs";

const dirname = path.dirname(fileURLToPath(import.meta.url));
const projectRoot = path.resolve(dirname, "..");
const isWindows = process.platform === "win32";
const executableSuffix = isWindows ? ".exe" : "";
const appManifestDir = path.join(projectRoot, "e2e", "app");
const appBinary = path.join(
  appManifestDir,
  "target",
  "debug",
  `donutbrowser-e2e${executableSuffix}`,
);
const driverRoot = path.join(projectRoot, "e2e", ".driver");
const driverBinary = path.join(
  driverRoot,
  "bin",
  `tauri-wd${executableSuffix}`,
);
const appManifest = path.join(appManifestDir, "Cargo.toml");
const appLockfile = path.join(appManifestDir, "Cargo.lock");
const donutLockfile = path.join(projectRoot, "src-tauri", "Cargo.lock");

const suiteFiles = {
  smoke: ["diagnostics.test.mjs", "smoke.test.mjs", "coverage.test.mjs"],
  ui: [
    "ui.test.mjs",
    "motion.test.mjs",
    "grid.test.mjs",
    "team-rules.test.mjs",
  ],
  entities: ["entities.test.mjs"],
  network: ["network.test.mjs"],
  integrations: [
    "integrations.test.mjs",
    "team-rules.test.mjs",
    "web-tasks.test.mjs",
  ],
  "web-tasks": ["web-tasks.test.mjs"],
  sync: ["sync.test.mjs"],
  browser: ["browser.test.mjs"],
  full: [
    "diagnostics.test.mjs",
    "coverage.test.mjs",
    "smoke.test.mjs",
    "ui.test.mjs",
    "motion.test.mjs",
    "grid.test.mjs",
    "entities.test.mjs",
    "network.test.mjs",
    "integrations.test.mjs",
    "team-rules.test.mjs",
    "web-tasks.test.mjs",
    "sync.test.mjs",
    "browser.test.mjs",
  ],
};

function parseArgs(argv) {
  const options = {
    suite: "full",
    build: true,
    keep: process.env.DONUT_E2E_KEEP_ARTIFACTS === "1",
    verbose: process.env.DONUT_E2E_VERBOSE === "1",
  };
  for (const arg of argv) {
    if (arg.startsWith("--suite=")) {
      options.suite = arg.slice("--suite=".length);
    } else if (arg === "--no-build") {
      options.build = false;
    } else if (arg === "--keep") {
      options.keep = true;
    } else if (arg === "--verbose") {
      options.verbose = true;
    } else {
      throw new Error(`Unknown E2E option: ${arg}`);
    }
  }
  if (!suiteFiles[options.suite]) {
    throw new Error(
      `Unknown suite ${options.suite}; expected ${Object.keys(suiteFiles).join(", ")}`,
    );
  }
  return options;
}

function log(message) {
  process.stdout.write(`[donut-e2e] ${message}\n`);
}

function run(command, args, cwd, env = process.env) {
  log(`${command} ${args.join(" ")}`);
  // pnpm is a .cmd shim on Windows, and Node starts those only through a
  // shell. The arguments here are fixed words, so joining them is safe.
  const result =
    isWindows && command === "pnpm"
      ? spawnSync([command, ...args].join(" "), {
          cwd,
          env,
          stdio: "inherit",
          shell: true,
        })
      : spawnSync(command, args, { cwd, env, stdio: "inherit" });
  if (result.error) {
    throw result.error;
  }
  if (result.status !== 0) {
    throw new Error(`${command} exited with status ${result.status}`);
  }
}

async function freePort() {
  return new Promise((resolve, reject) => {
    const server = net.createServer();
    server.unref();
    server.once("error", reject);
    server.listen(0, "127.0.0.1", () => {
      const address = server.address();
      server.close(() => resolve(address.port));
    });
  });
}

async function waitForUrl(url, timeoutMs, processRecord) {
  const started = Date.now();
  let lastError;
  while (Date.now() - started < timeoutMs) {
    if (processRecord?.process.exitCode !== null) {
      throw new Error(
        `${processRecord.name} exited early with ${processRecord.process.exitCode}; see ${processRecord.logPath}`,
      );
    }
    try {
      const response = await fetch(url, { signal: AbortSignal.timeout(1_000) });
      if (response.ok) {
        return;
      }
      lastError = new Error(`HTTP ${response.status}`);
    } catch (error) {
      lastError = error;
    }
    await new Promise((resolve) => setTimeout(resolve, 100));
  }
  throw new Error(`Timed out waiting for ${url}: ${lastError}`);
}

function startProcess(name, command, args, { cwd, env, runRoot, verbose }) {
  const logPath = path.join(runRoot, "logs", `${name}.log`);
  const stream = createWriteStream(logPath, { flags: "a" });
  const child = spawn(command, args, {
    cwd,
    env,
    detached: !isWindows,
    stdio: ["ignore", "pipe", "pipe"],
  });
  child.stdout.pipe(stream, { end: false });
  child.stderr.pipe(stream, { end: false });
  if (verbose) {
    child.stdout.on("data", (chunk) =>
      process.stdout.write(`[${name}] ${chunk}`),
    );
    child.stderr.on("data", (chunk) =>
      process.stderr.write(`[${name}] ${chunk}`),
    );
  }
  child.on("error", (error) => {
    process.stderr.write(`[donut-e2e] ${name} process error: ${error}\n`);
  });
  return { name, process: child, stream, logPath };
}

async function stopProcess(record) {
  if (!record || record.process.exitCode !== null) {
    record?.stream.end();
    return;
  }
  if (isWindows) {
    spawnSync("taskkill", ["/PID", String(record.process.pid), "/T", "/F"], {
      stdio: "ignore",
    });
  } else {
    try {
      process.kill(-record.process.pid, "SIGTERM");
    } catch {
      // The process group may already be gone.
    }
  }
  await Promise.race([
    new Promise((resolve) => record.process.once("exit", resolve)),
    new Promise((resolve) => setTimeout(resolve, 5_000)),
  ]);
  if (record.process.exitCode === null && !isWindows) {
    try {
      process.kill(-record.process.pid, "SIGKILL");
    } catch {
      // The process group may already be gone.
    }
  }
  record.stream.end();
}

// GTK never gives a hidden window a size, so a hidden Donut window on Linux
// lays its page out in a 0x0 viewport: no element has a box, nothing can be
// clicked, and every check of what a person sees fails. Linux runs show the
// window on a private Xvfb screen instead, where nobody sees it and the page
// has its real size. Returns the display name.
async function startPrivateDisplay(runRoot, records) {
  const logPath = path.join(runRoot, "logs", "xvfb.log");
  const stream = createWriteStream(logPath, { flags: "a" });
  // -displayfd takes the first free display and writes its number to fd 3.
  const child = spawn(
    "Xvfb",
    ["-displayfd", "3", "-screen", "0", "1920x1080x24", "-nolisten", "tcp"],
    { detached: true, stdio: ["ignore", "pipe", "pipe", "pipe"] },
  );
  child.stdout.pipe(stream, { end: false });
  child.stderr.pipe(stream, { end: false });
  records.push({ name: "xvfb", process: child, stream, logPath });
  return new Promise((resolve, reject) => {
    const timer = setTimeout(
      () => reject(new Error(`Xvfb named no display; see ${logPath}`)),
      15_000,
    );
    child.once("error", (error) => {
      clearTimeout(timer);
      reject(
        error.code === "ENOENT"
          ? new Error(
              "Linux runs need Xvfb (package xvfb); DONUT_E2E_HEADED=1 uses the current display instead",
            )
          : error,
      );
    });
    child.once("exit", (code, signal) => {
      clearTimeout(timer);
      reject(new Error(`Xvfb exited with ${code ?? signal}; see ${logPath}`));
    });
    let written = "";
    child.stdio[3].on("data", (chunk) => {
      written += chunk;
      if (written.includes("\n")) {
        clearTimeout(timer);
        resolve(`:${written.trim()}`);
      }
    });
  });
}

// The import tests open the secret service, and a locked keyring on the
// person's own session asks for its password. Linux runs get a session bus of
// their own. It names no folder of services, so nothing starts on it either:
// no keyring, no prompt. Returns the bus address.
async function startPrivateBus(runRoot, records) {
  const configPath = path.join(runRoot, "session-bus.conf");
  await writeFile(
    configPath,
    `<!DOCTYPE busconfig PUBLIC "-//freedesktop//DTD D-Bus Bus Configuration 1.0//EN"
  "http://www.freedesktop.org/standards/dbus/1.0/busconfig.dtd">
<busconfig>
  <type>session</type>
  <listen>unix:tmpdir=/tmp</listen>
  <auth>EXTERNAL</auth>
  <policy context="default">
    <allow send_destination="*" eavesdrop="true"/>
    <allow eavesdrop="true"/>
    <allow own="*"/>
  </policy>
</busconfig>
`,
  );
  const logPath = path.join(runRoot, "logs", "session-bus.log");
  const stream = createWriteStream(logPath, { flags: "a" });
  // The bus lives as long as the command it runs.
  const child = spawn(
    "dbus-run-session",
    [
      `--config-file=${configPath}`,
      "--",
      "sh",
      "-c",
      'echo "$DBUS_SESSION_BUS_ADDRESS"; exec sleep infinity',
    ],
    { detached: true, stdio: ["ignore", "pipe", "pipe"] },
  );
  child.stderr.pipe(stream, { end: false });
  records.push({ name: "session-bus", process: child, stream, logPath });
  return new Promise((resolve, reject) => {
    const timer = setTimeout(
      () =>
        reject(new Error(`The session bus gave no address; see ${logPath}`)),
      15_000,
    );
    child.once("error", (error) => {
      clearTimeout(timer);
      reject(
        error.code === "ENOENT"
          ? new Error(
              "Linux runs need dbus-run-session (package dbus-daemon or dbus), so that no test asks for the keyring of this desktop",
            )
          : error,
      );
    });
    child.once("exit", (code, signal) => {
      clearTimeout(timer);
      reject(
        new Error(
          `The session bus ended with ${code ?? signal}; see ${logPath}`,
        ),
      );
    });
    let written = "";
    child.stdout.on("data", (chunk) => {
      written += chunk;
      if (written.includes("\n")) {
        clearTimeout(timer);
        resolve(written.trim());
      }
    });
  });
}

function unquoteEnvValue(value) {
  const trimmed = value.trim();
  const quote = trimmed[0];
  if ((quote === '"' || quote === "'") && trimmed.at(-1) === quote) {
    return trimmed.slice(1, -1);
  }
  return trimmed;
}

async function loadLocalValues(names) {
  const values = Object.fromEntries(
    names
      .filter((name) => process.env[name])
      .map((name) => [name, process.env[name]]),
  );
  for (const file of [path.join(projectRoot, ".env")]) {
    try {
      const content = await readFile(file, "utf8");
      for (const name of names) {
        if (values[name]) continue;
        const escapedName = name.replace(/[.*+?^${}()|[\]\\]/g, "\\$&");
        const match = content.match(
          new RegExp(
            `^\\s*(?:export\\s+)?${escapedName}\\s*=\\s*(.+?)\\s*$`,
            "m",
          ),
        );
        if (match) {
          values[name] = unquoteEnvValue(match[1]);
        }
      }
    } catch {
      // Individual suites validate the secrets they require.
    }
  }
  return values;
}

/** The driver the app links: a published version, or a commit of its repository. */
function pinnedDriver() {
  const manifest = readFileSync(appManifest, "utf8");
  const version = manifest.match(/^tauri-wd\s*=\s*"=([^"]+)"$/m)?.[1];
  if (version) return { version };
  const [, git, rev] =
    manifest.match(
      /^tauri-wd\s*=\s*\{\s*git\s*=\s*"([^"]+)",\s*rev\s*=\s*"([0-9a-f]{40})"\s*\}$/m,
    ) ?? [];
  if (git) return { git, rev };
  throw new Error(
    'e2e/app/Cargo.toml must pin tauri-wd to an exact version or commit, e.g. tauri-wd = "=0.2.0"',
  );
}

function installedDriverVersion() {
  if (!existsSync(driverBinary)) {
    return null;
  }
  const result = spawnSync(driverBinary, ["--version"], { encoding: "utf8" });
  if (result.status !== 0) {
    return null;
  }
  return result.stdout.trim().split(/\s+/).pop() ?? null;
}

/** Whether the installed driver was built from commit `rev`. */
function driverBuiltFrom(rev) {
  const installed = path.join(driverRoot, ".crates.toml");
  return (
    existsSync(driverBinary) &&
    existsSync(installed) &&
    readFileSync(installed, "utf8").includes(rev)
  );
}

function ensureDriver() {
  const { version, git, rev } = pinnedDriver();
  if (rev ? driverBuiltFrom(rev) : installedDriverVersion() === version) {
    log(`tauri-wd ${version ?? rev} already installed at ${driverBinary}`);
    return;
  }
  run(
    "cargo",
    [
      "install",
      "tauri-wd",
      ...(rev ? ["--git", git, "--rev", rev] : ["--version", version]),
      "--locked",
      "--debug",
      "--force",
      "--root",
      driverRoot,
    ],
    projectRoot,
  );
}

// The harness links the Donut crate, so it has to resolve the same versions
// Donut itself ships. Seeding the harness lockfile from src-tauri/Cargo.lock
// keeps the two in step whenever a dependency or the app version moves; cargo
// fills in the harness-only packages on top. It is generated, never hand-edited.
function syncHarnessLockfile() {
  if (
    existsSync(appLockfile) &&
    statSync(appLockfile).mtimeMs >= statSync(donutLockfile).mtimeMs
  ) {
    return;
  }
  copyFileSync(donutLockfile, appLockfile);
  log("seeded e2e/app/Cargo.lock from src-tauri/Cargo.lock");
}

// Tauri starts a sidecar from next to the running executable only. Copy the
// sidecars this build made there, so a copy left by an older harness never
// fails every launch on its version check. The old file is removed first:
// macOS kills an executable that was overwritten in place.
function installSidecars() {
  const target = hostRustTarget();
  for (const name of ["donut-proxy", "xray"]) {
    const destination = path.join(
      path.dirname(appBinary),
      `${name}${executableSuffix}`,
    );
    rmSync(destination, { force: true });
    copyFileSync(
      path.join(
        projectRoot,
        "src-tauri",
        "binaries",
        `${name}-${target}${executableSuffix}`,
      ),
      destination,
    );
  }
}

function buildAll() {
  run("pnpm", ["build"], projectRoot);
  run("pnpm", ["copy-proxy-binary"], projectRoot);
  run(process.execPath, ["src-tauri/download-xray.mjs"], projectRoot);
  syncHarnessLockfile();
  run("cargo", ["build", "--manifest-path", "e2e/app/Cargo.toml"], projectRoot);
  ensureDriver();
}

function startFixtureServer(geoIpFixture, geoIpAsnFixture) {
  const server = http.createServer((request, response) => {
    const url = new URL(request.url, "http://127.0.0.1");
    if (url.pathname === "/health") {
      response.writeHead(200, { "content-type": "text/plain" });
      response.end("ok");
      return;
    }
    if (url.pathname === "/api/echo") {
      const chunks = [];
      request.on("data", (chunk) => chunks.push(chunk));
      request.on("end", () => {
        response.writeHead(200, {
          "content-type": "application/json",
          "set-cookie": "donut_e2e=browser-ok; Path=/; SameSite=Lax",
        });
        response.end(
          JSON.stringify({
            method: request.method,
            body: Buffer.concat(chunks).toString("utf8"),
            userAgent: request.headers["user-agent"],
          }),
        );
      });
      return;
    }
    // A file the browser saves instead of showing, for the download tools.
    if (url.pathname.startsWith("/download/")) {
      const body = Buffer.from("Donut download\n");
      response.writeHead(200, {
        "content-type": "application/octet-stream",
        "content-disposition": `attachment; filename="${path.basename(url.pathname)}"`,
        "content-length": String(body.length),
        "cache-control": "no-store",
      });
      response.end(body);
      return;
    }
    if (url.pathname === "/dns/analytics.txt") {
      // The analytics tier reads a tracker list grouped by category.
      response.writeHead(200, {
        "content-type": "application/json",
        "cache-control": "no-store",
      });
      response.end(
        JSON.stringify({
          categories: {
            Analytics: [
              {
                Stats: {
                  "https://stats.e2e.invalid/": [
                    "stats.e2e.invalid",
                    "metrics.e2e.invalid",
                  ],
                },
              },
            ],
          },
        }),
      );
      return;
    }
    if (url.pathname.startsWith("/dns/")) {
      response.writeHead(200, {
        "content-type": "text/plain; charset=utf-8",
        "cache-control": "no-store",
      });
      response.end("ads.e2e.invalid\ntracker.e2e.invalid\n");
      return;
    }
    // A CRX3 container, the shape the Chrome Web Store serves. The extension
    // importer has to find the ZIP at the offset the header declares rather
    // than scanning the file, so the fixture is a real container and not a
    // renamed archive.
    if (url.pathname === "/extension.crx") {
      const crx = extensionCrx3();
      response.writeHead(200, {
        "content-type": "application/x-chrome-extension",
        "content-length": String(crx.length),
        "cache-control": "no-store",
      });
      response.end(crx);
      return;
    }
    // Named like an archive, but not one. A link import must refuse this
    // rather than storing a broken extension.
    if (url.pathname === "/not-an-extension.zip") {
      const body = Buffer.from("<!doctype html><html>not an archive</html>");
      response.writeHead(200, {
        "content-type": "application/zip",
        "content-length": String(body.length),
        "cache-control": "no-store",
      });
      response.end(body);
      return;
    }
    if (url.pathname === "/mcp-forms") {
      response.writeHead(200, {
        "content-type": "text/html; charset=utf-8",
        "cache-control": "no-store",
      });
      response.end(mcpFormsPage());
      return;
    }
    if (url.pathname === "/mcp-items") {
      response.writeHead(200, {
        "content-type": "text/html; charset=utf-8",
        "cache-control": "no-store",
      });
      response.end(mcpItemsPage());
      return;
    }
    if (
      url.pathname === "/mcp-frames" ||
      url.pathname === "/mcp-frame-control"
    ) {
      response.writeHead(200, {
        "content-type": "text/html; charset=utf-8",
        "cache-control": "no-store",
      });
      response.end(
        url.pathname === "/mcp-frames"
          ? mcpFramesPage()
          : mcpFrameControlPage(),
      );
      return;
    }
    if (url.pathname === "/mcp-dialogs") {
      response.writeHead(200, {
        "content-type": "text/html; charset=utf-8",
        "cache-control": "no-store",
      });
      response.end(mcpDialogsPage());
      return;
    }
    if (url.pathname === "/geoip.mmdb" && geoIpFixture) {
      response.writeHead(200, {
        "content-type": "application/octet-stream",
        "content-length": String(statSync(geoIpFixture).size),
      });
      createReadStream(geoIpFixture).pipe(response);
      return;
    }
    if (url.pathname === "/geoip-asn.mmdb" && geoIpAsnFixture) {
      response.writeHead(200, {
        "content-type": "application/octet-stream",
        "content-length": String(statSync(geoIpAsnFixture).size),
      });
      createReadStream(geoIpAsnFixture).pipe(response);
      return;
    }
    response.writeHead(200, {
      "content-type": "text/html; charset=utf-8",
      "cache-control": "no-store",
    });
    response.end(`<!doctype html>
      <html>
        <head><title>Donut E2E Browser Fixture</title></head>
        <body>
          <h1 id="fixture-title">Donut E2E Browser Fixture</h1>
          <p id="path">${url.pathname}</p>
          <button id="fixture-button" onclick="this.dataset.clicked='yes'; this.textContent='Clicked'">Click fixture</button>
          <a id="fixture-link" href="/linked">Open the linked page</a>
          <input id="fixture-input" onkeydown="if (event.key === 'Enter') this.dataset.entered = 'yes'">
          <div id="fixture-spacer" style="height: 3000px"></div>
          <p id="fixture-end">End of the fixture</p>
          <script>window.__fixtureReady = true;</script>
        </body>
      </html>`);
  });
  return new Promise((resolve, reject) => {
    server.once("error", reject);
    server.listen(0, "127.0.0.1", () => {
      resolve({ server, port: server.address().port });
    });
  });
}

async function ensureGeoIpFixture() {
  return ensureMmdbFixture("GeoLite2-City.mmdb", "-City.mmdb", {
    override: process.env.DONUT_E2E_GEOIP_FIXTURE,
    overrideName: "DONUT_E2E_GEOIP_FIXTURE",
  });
}

/**
 * The autonomous-system database. Separate from the city one because that is
 * how MaxMind publishes them, and because the organisation a proxy check
 * reports as the exit's ISP lives only in this file.
 */
async function ensureGeoIpAsnFixture() {
  return ensureMmdbFixture("GeoLite2-ASN.mmdb", "-ASN.mmdb", {
    override: process.env.DONUT_E2E_GEOIP_ASN_FIXTURE,
    overrideName: "DONUT_E2E_GEOIP_ASN_FIXTURE",
  });
}

async function ensureMmdbFixture(
  fileName,
  assetSuffix,
  { override, overrideName },
) {
  if (override) {
    const fixture = path.resolve(override);
    if (!existsSync(fixture)) {
      throw new Error(`${overrideName} does not exist: ${fixture}`);
    }
    return fixture;
  }
  const toolsDir = path.join(os.tmpdir(), "donut-e2e-tools");
  const fixture = path.join(toolsDir, fileName);
  await mkdir(toolsDir, { recursive: true });
  if (existsSync(fixture)) return fixture;

  log(`Downloading ${fileName} E2E dependency`);
  const releases = await fetch(
    "https://api.github.com/repos/P3TERX/GeoLite.mmdb/releases",
    {
      headers: { "user-agent": "donut-browser-e2e" },
      signal: AbortSignal.timeout(30_000),
    },
  ).then((response) => {
    if (!response.ok) {
      throw new Error(
        `GeoLite release lookup failed with HTTP ${response.status}`,
      );
    }
    return response.json();
  });
  const url = releases
    .flatMap((release) => release.assets ?? [])
    .find((asset) => asset.name.endsWith(assetSuffix))?.browser_download_url;
  if (!url) throw new Error(`No GeoLite ${assetSuffix} asset was found`);
  const temporary = `${fixture}.${process.pid}.tmp`;
  await download(url, temporary);
  await rename(temporary, fixture);
  return fixture;
}

async function download(url, destination) {
  const transport = url.startsWith("https:") ? https : http;
  await new Promise((resolve, reject) => {
    transport
      .get(url, (response) => {
        if ([301, 302, 307, 308].includes(response.statusCode)) {
          response.resume();
          download(
            new URL(response.headers.location, url).href,
            destination,
          ).then(resolve, reject);
          return;
        }
        if (response.statusCode !== 200) {
          response.resume();
          reject(
            new Error(`Failed to download ${url}: HTTP ${response.statusCode}`),
          );
          return;
        }
        const output = createWriteStream(destination, { mode: 0o755 });
        pipeline(response, output).then(resolve, reject);
      })
      .on("error", reject);
  });
}

async function ensureS3Server() {
  if (process.env.DONUT_E2E_RCLONE_BIN) {
    return path.resolve(process.env.DONUT_E2E_RCLONE_BIN);
  }
  // The same cache as scripts/sync-test-harness.mjs, so one download serves both.
  return ensureRclone(
    path.join(projectRoot, ".cache", "sync-test"),
    download,
    log,
  );
}

async function startSyncInfrastructure(runRoot, options, records) {
  const s3Binary = await ensureS3Server();
  const s3Port = await freePort();
  const syncPort = await freePort();
  const syncToken = "donut-e2e-sync-token-0123456789abcdef";
  const s3DataDir = path.join(runRoot, "s3-data");
  await mkdir(s3DataDir, { recursive: true });
  const s3 = startProcess(
    "s3",
    s3Binary,
    serveS3Args({
      dataDir: s3DataDir,
      address: `127.0.0.1:${s3Port}`,
      accessKey: "minioadmin",
      secretKey: "minioadmin",
    }),
    {
      cwd: projectRoot,
      runRoot,
      verbose: options.verbose,
      env: { ...process.env },
    },
  );
  records.push(s3);
  await waitForPort(s3Port, 30_000, s3);

  const syncRoot = path.join(projectRoot, "donut-sync");
  run("cargo", ["build", "--locked"], syncRoot);
  const syncBinary = path.join(
    syncRoot,
    "target",
    "debug",
    `donut-sync${executableSuffix}`,
  );
  // Started outside the project, so no developer .env reaches it.
  const sync = startProcess("donut-sync", syncBinary, [], {
    cwd: runRoot,
    runRoot,
    verbose: options.verbose,
    env: {
      ...process.env,
      PORT: String(syncPort),
      SYNC_TOKEN: syncToken,
      S3_ENDPOINT: `http://127.0.0.1:${s3Port}`,
      S3_REGION: "us-east-1",
      S3_ACCESS_KEY_ID: "minioadmin",
      S3_SECRET_ACCESS_KEY: "minioadmin",
      S3_BUCKET: `donut-e2e-${process.pid}`,
      S3_FORCE_PATH_STYLE: "true",
    },
  });
  records.push(sync);
  await waitForUrl(`http://127.0.0.1:${syncPort}/health`, 30_000, sync);
  return {
    s3Url: `http://127.0.0.1:${s3Port}`,
    syncUrl: `http://127.0.0.1:${syncPort}`,
    syncToken,
  };
}

function runDocker(args, { allowFailure = false } = {}) {
  const result = spawnSync("docker", args, {
    encoding: "utf8",
    timeout: 120_000,
    maxBuffer: 10 * 1024 * 1024,
  });
  if (!allowFailure && (result.error || result.status !== 0)) {
    throw new Error(
      `docker ${args[0]} failed: ${result.error?.message ?? result.stderr?.trim() ?? `exit ${result.status}`}`,
    );
  }
  return result;
}

function dockerAvailable() {
  const result = runDocker(["version"], { allowFailure: true });
  return !result.error && result.status === 0;
}

function hostRustTarget() {
  const result = spawnSync("rustc", ["-vV"], {
    encoding: "utf8",
    timeout: 10_000,
  });
  if (result.error || result.status !== 0) {
    throw new Error(
      `Could not determine the host Rust target: ${result.error?.message ?? result.stderr?.trim() ?? `exit ${result.status}`}`,
    );
  }
  const target = result.stdout.match(/^host:\s*(.+)$/m)?.[1]?.trim();
  if (!target) {
    throw new Error("rustc -vV did not report a host target");
  }
  return target;
}

function xrayBinaryPath() {
  const target = hostRustTarget();
  return path.join(
    projectRoot,
    "src-tauri",
    "binaries",
    `xray-${target}${target.includes("windows") ? ".exe" : ""}`,
  );
}

async function waitForPort(port, timeoutMs, processRecord) {
  const started = Date.now();
  let lastError;
  while (Date.now() - started < timeoutMs) {
    if (processRecord?.process.exitCode !== null) {
      throw new Error(
        `${processRecord.name} exited early with ${processRecord.process.exitCode}; see ${processRecord.logPath}`,
      );
    }
    try {
      await new Promise((resolve, reject) => {
        const socket = net.createConnection({ host: "127.0.0.1", port });
        socket.setTimeout(1_000);
        socket.once("connect", () => {
          socket.destroy();
          resolve();
        });
        socket.once("timeout", () => {
          socket.destroy();
          reject(new Error("connection timed out"));
        });
        socket.once("error", reject);
      });
      return;
    } catch (error) {
      lastError = error;
    }
    await new Promise((resolve) => setTimeout(resolve, 100));
  }
  throw new Error(
    `Timed out waiting for 127.0.0.1:${port}: ${lastError?.message ?? lastError}`,
  );
}

async function startXrayInfrastructure(runRoot, options, records) {
  const executable = xrayBinaryPath();
  if (!existsSync(executable)) {
    throw new Error(
      `The Xray-core E2E binary is missing: ${executable}. Run node src-tauri/download-xray.mjs first.`,
    );
  }

  const keyResult = spawnSync(executable, ["x25519"], {
    encoding: "utf8",
    timeout: 10_000,
  });
  if (keyResult.error || keyResult.status !== 0) {
    throw new Error(
      `Xray-core key generation failed: ${keyResult.error?.message ?? keyResult.stderr?.trim() ?? `exit ${keyResult.status}`}`,
    );
  }
  const privateKey = keyResult.stdout.match(/^PrivateKey:\s*(\S+)\s*$/m)?.[1];
  const publicKey = keyResult.stdout.match(
    /^(?:Password \(PublicKey\)|PublicKey):\s*(\S+)\s*$/m,
  )?.[1];
  if (!privateKey || !publicKey) {
    throw new Error("Xray-core key generation returned an unknown format");
  }

  const port = await freePort();
  const id = "6d6e21a1-4829-4d2b-bc7f-1b25707b61e4";
  const shortId = "0123456789abcdef";
  const serverName = "www.cloudflare.com";
  const accessLog = path.join(runRoot, "logs", "xray-access.log");
  const configPath = path.join(runRoot, "xray-server.json");
  const config = {
    log: {
      access: accessLog,
      loglevel: "warning",
    },
    inbounds: [
      {
        tag: "vless-reality",
        listen: "127.0.0.1",
        port,
        protocol: "vless",
        settings: {
          clients: [{ id, flow: "xtls-rprx-vision" }],
          decryption: "none",
        },
        streamSettings: {
          network: "raw",
          security: "reality",
          realitySettings: {
            show: false,
            target: `${serverName}:443`,
            xver: 0,
            serverNames: [serverName],
            privateKey,
            shortIds: [shortId],
          },
        },
      },
    ],
    // An Xray server refuses private addresses by default, and the fixtures are on loopback.
    outbounds: [
      {
        tag: "direct",
        protocol: "freedom",
        settings: { finalRules: [{ action: "allow" }] },
      },
    ],
  };
  await writeFile(configPath, `${JSON.stringify(config, null, 2)}\n`, {
    mode: 0o600,
  });

  const validation = spawnSync(executable, ["run", "-test", "-c", configPath], {
    encoding: "utf8",
    timeout: 15_000,
  });
  if (validation.error || validation.status !== 0) {
    throw new Error(
      `Xray-core server configuration is invalid: ${validation.error?.message ?? validation.stderr?.trim() ?? `exit ${validation.status}`}`,
    );
  }

  const server = startProcess(
    "xray-server",
    executable,
    ["run", "-c", configPath],
    {
      cwd: projectRoot,
      env: process.env,
      runRoot,
      verbose: options.verbose,
    },
  );
  records.push(server);
  await waitForPort(port, 15_000, server);

  const uri = new URL(`vless://${id}@127.0.0.1:${port}`);
  uri.searchParams.set("encryption", "none");
  uri.searchParams.set("flow", "xtls-rprx-vision");
  uri.searchParams.set("security", "reality");
  uri.searchParams.set("sni", serverName);
  uri.searchParams.set("fp", "chrome");
  uri.searchParams.set("pbk", publicKey);
  uri.searchParams.set("sid", shortId);
  uri.searchParams.set("spx", "/");
  uri.searchParams.set("type", "tcp");
  uri.searchParams.set("headerType", "none");
  uri.hash = "Local Xray E2E";

  return {
    accessLog,
    configPath,
    privateKey,
    uri: uri.href,
  };
}

async function startWireGuardInfrastructure() {
  if (!dockerAvailable()) {
    throw new Error(
      "The network E2E suite requires a running Docker daemon for its local WireGuard peer",
    );
  }

  const port = await freePort();
  const name = `donut-wg-e2e-${process.pid}-${Date.now()}`;
  const image =
    process.env.DONUT_E2E_WIREGUARD_IMAGE ??
    "lscr.io/linuxserver/wireguard:latest";
  log("Starting isolated local WireGuard peer");
  runDocker([
    "run",
    "-d",
    "--name",
    name,
    "--cap-add=NET_ADMIN",
    "-p",
    `${port}:51820/udp`,
    "-e",
    "PEERS=1",
    "-e",
    "SERVERURL=127.0.0.1",
    "-e",
    "SERVERPORT=51820",
    "-e",
    "PEERDNS=auto",
    "-e",
    "INTERNAL_SUBNET=10.64.0.0",
    image,
  ]);

  try {
    const deadline = Date.now() + 45_000;
    let config = "";
    while (Date.now() < deadline) {
      await new Promise((resolve) => setTimeout(resolve, 1_000));
      const configResult = runDocker(
        ["exec", name, "cat", "/config/peer1/peer1.conf"],
        { allowFailure: true },
      );
      const statusResult = runDocker(["exec", name, "wg", "show"], {
        allowFailure: true,
      });
      if (
        configResult.status === 0 &&
        statusResult.status === 0 &&
        statusResult.stdout.includes("listening port")
      ) {
        config = configResult.stdout;
        break;
      }
    }
    if (!config) {
      throw new Error("Local WireGuard peer did not become ready within 45s");
    }

    const server = runDocker([
      "exec",
      "-d",
      name,
      "sh",
      "-c",
      'while true; do printf "HTTP/1.1 200 OK\\r\\nContent-Length: 13\\r\\nConnection: close\\r\\n\\r\\nWG-TUNNEL-OK\\n" | nc -l -p 8080 >> /tmp/donut-e2e-target-requests 2>/dev/null; done',
    ]);
    if (server.status !== 0) {
      throw new Error("Failed to start the WireGuard tunnel target server");
    }
    config = config.replace(
      /^Endpoint\s*=.*$/m,
      `Endpoint = 127.0.0.1:${port}`,
    );
    return {
      name,
      config,
      targetUrl: "http://10.64.0.1:8080/donut-e2e-wireguard",
    };
  } catch (error) {
    runDocker(["rm", "-f", name], { allowFailure: true });
    throw error;
  }
}

async function prepareRetainedArtifacts(
  runRoot,
  { suite, failed, sensitiveValues },
) {
  const sessionsRoot = path.join(runRoot, "sessions");
  const sessions = await readdir(sessionsRoot, {
    withFileTypes: true,
  }).catch(() => []);
  await Promise.all(
    sessions
      .filter((entry) => entry.isDirectory())
      .map((entry) =>
        rm(path.join(sessionsRoot, entry.name, "donut", "data", "binaries"), {
          recursive: true,
          force: true,
        }),
      ),
  );
  await createSafeDiagnostics(runRoot, { suite, failed, sensitiveValues });
}

// macOS stops every animation in a window while the display sleeps, and a
// test that waits for one then times out. Wakes the display and keeps it
// awake until this process ends.
function keepDisplayAwake() {
  if (process.platform !== "darwin") return;
  spawnSync("caffeinate", ["-u", "-t", "2"], { stdio: "ignore" });
  spawn("caffeinate", ["-d", "-i", "-w", String(process.pid)], {
    stdio: "ignore",
    detached: true,
  }).unref();
}

/**
 * Where the sessions of a run go. Each browser session holds its own copy of
 * Wayfern, so a run needs many gigabytes, and on Linux the usual temp folder
 * can be in memory. The path stays short: the browser puts a socket under it,
 * and aborts when the socket's path has more than 107 characters.
 */
async function runRootPrefix() {
  const usual = os.tmpdir();
  const TMPFS = 0x01021994;
  return process.platform === "linux" && (await statfs(usual)).type === TMPFS
    ? "/var/tmp/donut-"
    : path.join(usual, "donut-e2e-");
}

async function main() {
  keepDisplayAwake();
  const options = parseArgs(process.argv.slice(2));
  const runRoot = await mkdtemp(await runRootPrefix());
  await mkdir(path.join(runRoot, "logs"), { recursive: true });
  const records = [];
  let fixture;
  let wireGuard;
  let xray;
  let failed = false;
  const sensitiveValues = [
    "donut-e2e-sync-token-0123456789abcdef",
    "minioadmin",
  ];
  const cleanup = async () => {
    await Promise.all(records.reverse().map(stopProcess));
    if (fixture) {
      await new Promise((resolve) => fixture.server.close(resolve));
    }
    if (wireGuard) {
      runDocker(["rm", "-f", wireGuard.name], { allowFailure: true });
    }
    if (xray) {
      await rm(xray.configPath, { force: true });
    }
    if (!options.keep && !failed) {
      await rm(runRoot, { recursive: true, force: true });
    } else {
      await prepareRetainedArtifacts(runRoot, {
        suite: options.suite,
        failed,
        sensitiveValues,
      });
      log(`Artifacts retained at ${runRoot}`);
    }
  };
  for (const signal of ["SIGINT", "SIGTERM"]) {
    process.once(signal, () => {
      failed = true;
      cleanup().finally(() => process.exit(signal === "SIGINT" ? 130 : 143));
    });
  }

  try {
    log(`Run root: ${runRoot}`);
    if (options.build) {
      buildAll();
    } else if (!existsSync(appBinary) || !existsSync(driverBinary)) {
      throw new Error(
        "--no-build requested but the E2E app or driver binary is missing",
      );
    }
    installSidecars();

    const headed = process.env.DONUT_E2E_HEADED === "1";
    const privateDisplay =
      process.platform === "linux" && !headed
        ? await startPrivateDisplay(runRoot, records)
        : null;
    // The driver passes its environment to the app, and the app to Wayfern.
    const appEnv = { ...process.env };
    if (privateDisplay) {
      appEnv.DISPLAY = privateDisplay;
      appEnv.GDK_BACKEND = "x11";
      delete appEnv.WAYLAND_DISPLAY;
      log(`Private display ${privateDisplay}`);
    }

    if (process.platform === "linux") {
      appEnv.DBUS_SESSION_BUS_ADDRESS = await startPrivateBus(runRoot, records);
      log(`Private session bus ${appEnv.DBUS_SESSION_BUS_ADDRESS}`);
    }

    const driverPort = await freePort();
    const driver = startProcess(
      "tauri-wd",
      driverBinary,
      [
        "--port",
        String(driverPort),
        "--max-sessions",
        "4",
        "--startup-timeout",
        "120",
        // Sized to the longest command the suites issue (a Wayfern download),
        // so the driver never cuts a command shorter than the session asked.
        "--command-timeout",
        String(DRIVER_COMMAND_TIMEOUT_SECONDS),
        "--log",
        options.verbose ? "debug" : "info",
      ],
      {
        cwd: projectRoot,
        env: appEnv,
        runRoot,
        verbose: options.verbose,
      },
    );
    records.push(driver);
    await waitForUrl(`http://127.0.0.1:${driverPort}/status`, 15_000, driver);

    const needsBrowser =
      options.suite === "browser" ||
      options.suite === "network" ||
      options.suite === "full";
    const networkEnabled =
      (options.suite === "network" || options.suite === "full") &&
      process.env.DONUT_E2E_SKIP_NETWORK_TEST !== "1";
    const geoIpFixture = needsBrowser ? await ensureGeoIpFixture() : null;
    const geoIpAsnFixture = needsBrowser ? await ensureGeoIpAsnFixture() : null;
    fixture = await startFixtureServer(geoIpFixture, geoIpAsnFixture);
    let sync = {};
    if (options.suite === "sync" || options.suite === "full") {
      sync = await startSyncInfrastructure(runRoot, options, records);
    }
    if (networkEnabled && process.env.DONUT_E2E_SKIP_VPN_TUNNEL !== "1") {
      wireGuard = await startWireGuardInfrastructure();
    }
    if (networkEnabled) {
      xray = await startXrayInfrastructure(runRoot, options, records);
      sensitiveValues.push(xray.privateKey);
    }

    const localValues = await loadLocalValues([
      "WAYFERN_TEST_TOKEN",
      "RESIDENTIAL_PROXY_URL_ONE_SOCKS",
      "RESIDENTIAL_PROXY_URL_ONE_HTTP",
    ]);
    sensitiveValues.push(...Object.values(localValues));
    const token = localValues.WAYFERN_TEST_TOKEN ?? "";
    if (needsBrowser && !token) {
      throw new Error("WAYFERN_TEST_TOKEN is required by the browser suite");
    }
    if (wireGuard) {
      sensitiveValues.push(
        wireGuard.config,
        Buffer.from(wireGuard.config).toString("base64"),
      );
    }

    const files = suiteFiles[options.suite]
      .filter((file) => networkEnabled || file !== "network.test.mjs")
      .map((file) => path.join(dirname, "tests", file));
    const testArgs = [
      "--test",
      "--test-concurrency=1",
      "--test-reporter=spec",
      // One test out of a suite, for iterating on a failure without paying
      // for the rest of the file. Never set in CI.
      ...(process.env.DONUT_E2E_TEST_NAME_PATTERN
        ? [`--test-name-pattern=${process.env.DONUT_E2E_TEST_NAME_PATTERN}`]
        : []),
      ...files,
    ];
    const child = spawn(process.execPath, testArgs, {
      cwd: projectRoot,
      env: {
        ...appEnv,
        DONUT_E2E_RUN_ROOT: runRoot,
        DONUT_E2E_PROJECT_ROOT: projectRoot,
        DONUT_E2E_APP: appBinary,
        DONUT_E2E_DRIVER_URL: `http://127.0.0.1:${driverPort}`,
        DONUT_E2E_FIXTURE_URL: `http://127.0.0.1:${fixture.port}`,
        DONUT_E2E_GEOIP_FIXTURE_READY: geoIpFixture ? "1" : "0",
        DONUT_E2E_GEOIP_ASN_FIXTURE_READY: geoIpAsnFixture ? "1" : "0",
        // Every suite keeps the Donut window off the user's screen so a local
        // run never pops a window or steals focus. On macOS and Windows it
        // runs headless: the app builds the window hidden and the tauri-wd
        // plugin keeps it off screen (on macOS transparent, click-through and
        // never key, with the app as an accessory; hidden on Windows).
        // AppSession forwards this as the headless capability; only the
        // driver's TAURI_WEBDRIVER_HEADLESS reaches the app. On Linux the
        // window is shown on the private display instead (see
        // startPrivateDisplay), and Wayfern opens there too.
        // DONUT_E2E_HEADED=1 shows the window on the current display when a
        // failure needs watching.
        DONUT_E2E_HEADLESS: headed || privateDisplay ? "0" : "1",
        WAYFERN_TEST_TOKEN: token,
        RESIDENTIAL_PROXY_URL_ONE_SOCKS:
          localValues.RESIDENTIAL_PROXY_URL_ONE_SOCKS ?? "",
        RESIDENTIAL_PROXY_URL_ONE_HTTP:
          localValues.RESIDENTIAL_PROXY_URL_ONE_HTTP ?? "",
        DONUT_E2E_SYNC_URL: sync.syncUrl ?? "",
        DONUT_E2E_SYNC_TOKEN: sync.syncToken ?? "",
        DONUT_E2E_S3_URL: sync.s3Url ?? "",
        DONUT_E2E_WIREGUARD_CONFIG_BASE64: wireGuard
          ? Buffer.from(wireGuard.config).toString("base64")
          : "",
        DONUT_E2E_WIREGUARD_TARGET_URL: wireGuard?.targetUrl ?? "",
        DONUT_E2E_WIREGUARD_CONTAINER: wireGuard?.name ?? "",
        DONUT_E2E_VLESS_URI: xray?.uri ?? "",
        DONUT_E2E_XRAY_ACCESS_LOG: xray?.accessLog ?? "",
      },
      stdio: "inherit",
    });
    const exitCode = await new Promise((resolve, reject) => {
      child.once("error", reject);
      child.once("exit", (code, signal) => {
        resolve(code ?? (signal ? 1 : 0));
      });
    });
    if (exitCode !== 0) {
      throw new Error(
        `E2E suite ${options.suite} failed with status ${exitCode}`,
      );
    }
    log(`Suite ${options.suite} passed`);
  } catch (error) {
    failed = true;
    process.stderr.write(`[donut-e2e] ERROR: ${error.stack ?? error}\n`);
    process.exitCode = 1;
  } finally {
    await cleanup();
  }
}

await main();
