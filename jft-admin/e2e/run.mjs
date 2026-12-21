#!/usr/bin/env node
// End-to-end run of the admin panel against a real jft-server:
//
//   1. a throwaway PostgreSQL cluster in /tmp on a free port (Unix socket only),
//   2. jft-server: `migrate`, `create-admin`, `serve` on 127.0.0.1,
//   3. the production build served by `vite preview` (proxying /api),
//   4. Playwright (Chromium) with e2e/*.spec.ts,
//   5. everything stopped and the cluster deleted, also on failure.
//
// Needs PostgreSQL 17 binaries (JFT_PG_BIN, default the Homebrew path), Rust
// and openssl. `node e2e/run.mjs --no-build` reuses dist/ and the server binary.

import { execFileSync, spawn } from "node:child_process";
import { randomBytes } from "node:crypto";
import { existsSync, mkdirSync, rmSync, writeFileSync } from "node:fs";
import { createServer } from "node:net";
import path from "node:path";
import { fileURLToPath } from "node:url";

const here = path.dirname(fileURLToPath(import.meta.url));
const adminDir = path.resolve(here, "..");
const serverDir = path.resolve(adminDir, "../jft-server");
const pgBin = process.env.JFT_PG_BIN ?? "/opt/homebrew/opt/postgresql@17/bin";
const noBuild = process.argv.includes("--no-build");
const extraArgs = process.argv.slice(2).filter((a) => a !== "--no-build");

const work = `/tmp/jfta-${randomBytes(3).toString("hex")}`;
const children = [];
let pgStarted = false;

function log(message) {
  console.log(`[e2e] ${message}`);
}

function freePort() {
  return new Promise((resolve, reject) => {
    const server = createServer();
    server.unref();
    server.on("error", reject);
    server.listen(0, "127.0.0.1", () => {
      const { port } = server.address();
      server.close(() => resolve(port));
    });
  });
}

function run(cmd, args, options = {}) {
  execFileSync(cmd, args, { stdio: "inherit", ...options });
}

function start(name, cmd, args, options = {}) {
  const child = spawn(cmd, args, {
    stdio: ["ignore", "pipe", "pipe"],
    ...options,
  });
  const prefix = `[${name}] `;
  const forward = (stream) => (chunk) => {
    for (const line of chunk.toString().split("\n"))
      if (line) stream.write(`${prefix + line}\n`);
  };
  child.stdout.on("data", forward(process.stdout));
  child.stderr.on("data", forward(process.stderr));
  children.push(child);
  return child;
}

async function waitFor(url, what, timeoutMs = 60_000) {
  const deadline = Date.now() + timeoutMs;
  while (Date.now() < deadline) {
    try {
      const response = await fetch(url);
      if (response.ok) return;
    } catch {
      // not up yet
    }
    await new Promise((r) => setTimeout(r, 300));
  }
  throw new Error(`${what} did not come up at ${url}`);
}

function cleanup() {
  for (const child of children.reverse()) {
    if (child.exitCode === null) child.kill("SIGTERM");
  }
  if (pgStarted) {
    try {
      execFileSync(
        path.join(pgBin, "pg_ctl"),
        ["-D", `${work}/data`, "-m", "fast", "-w", "stop"],
        {
          stdio: "ignore",
        },
      );
      log("PostgreSQL stopped");
    } catch {
      log("PostgreSQL did not stop cleanly");
    }
  }
  rmSync(work, { recursive: true, force: true });
  log(`removed ${work}`);
}

process.on("SIGINT", () => {
  cleanup();
  process.exit(130);
});

let status = 1;
try {
  mkdirSync(work, { recursive: true });
  const pgPort = await freePort();
  const apiPort = await freePort();
  const webPort = await freePort();

  log(`PostgreSQL cluster in ${work} on port ${pgPort}`);
  run(
    path.join(pgBin, "initdb"),
    ["-D", `${work}/data`, "-U", "postgres", "--auth=trust", "-E", "UTF8"],
    {
      stdio: "ignore",
    },
  );
  run(path.join(pgBin, "pg_ctl"), [
    "-D",
    `${work}/data`,
    "-o",
    `-p ${pgPort} -k ${work} -c listen_addresses=''`,
    "-l",
    `${work}/postgres.log`,
    "-w",
    "start",
  ]);
  pgStarted = true;
  run(path.join(pgBin, "createdb"), [
    "-h",
    work,
    "-p",
    String(pgPort),
    "-U",
    "postgres",
    "jft",
  ]);

  if (
    !noBuild ||
    !existsSync(path.join(serverDir, "target/debug/jft-server"))
  ) {
    log("building jft-server");
    run("cargo", [
      "build",
      "--quiet",
      "--manifest-path",
      path.join(serverDir, "Cargo.toml"),
    ]);
  }
  const binary = path.join(serverDir, "target/debug/jft-server");

  run(
    "openssl",
    [
      "genpkey",
      "-algorithm",
      "RSA",
      "-pkeyopt",
      "rsa_keygen_bits:2048",
      "-out",
      `${work}/sync.pem`,
    ],
    {
      stdio: "ignore",
    },
  );
  const adminEmail = "root@e2e.test";
  const adminPassword = `e2e-${randomBytes(12).toString("hex")}`;
  const env = {
    ...process.env,
    DATABASE_URL: `postgres://postgres@localhost:${pgPort}/jft?host=${work}`,
    JFT_TOKEN_SECRET: randomBytes(32).toString("hex"),
    JFT_LISTEN_ADDR: `127.0.0.1:${apiPort}`,
    JFT_PUBLIC_URL: `http://127.0.0.1:${apiPort}`,
    JFT_LOG: "info,sqlx=warn",
    JFT_LOG_FORMAT: "text",
    JFT_BACKUP_DIR: `${work}/backups`,
    JFT_PG_DUMP: path.join(pgBin, "pg_dump"),
    JFT_PG_RESTORE: path.join(pgBin, "pg_restore"),
    JFT_SYNC_JWT_PRIVATE_KEY_FILE: `${work}/sync.pem`,
    JFT_LOGIN_RATE_LIMIT_PER_15MIN: "1000",
  };
  run(binary, ["migrate"], { env });
  run(binary, ["create-admin", "--email", adminEmail], {
    env: { ...env, JFT_ADMIN_PASSWORD: adminPassword },
  });
  start("jft-server", binary, ["serve"], { env });
  await waitFor(`http://127.0.0.1:${apiPort}/api/v1/ready`, "jft-server");
  log(`jft-server on 127.0.0.1:${apiPort}`);

  if (!noBuild) {
    log("building the admin panel");
    run("pnpm", ["build"], { cwd: adminDir });
  }
  start(
    "preview",
    path.join(adminDir, "node_modules/.bin/vite"),
    ["preview", "--port", String(webPort), "--strictPort"],
    {
      cwd: adminDir,
      env: { ...process.env, JFT_API_URL: `http://127.0.0.1:${apiPort}` },
    },
  );
  const baseUrl = `http://127.0.0.1:${webPort}/admin/`;
  await waitFor(baseUrl, "vite preview");
  await waitFor(`http://127.0.0.1:${webPort}/api/v1/health`, "the /api proxy");
  log(`admin panel on ${baseUrl}`);
  writeFileSync(
    `${work}/README`,
    "jft-admin e2e scratch directory; deleted when the run ends\n",
  );

  const playwright = spawn(
    path.join(adminDir, "node_modules/.bin/playwright"),
    ["test", ...extraArgs],
    {
      cwd: adminDir,
      stdio: "inherit",
      env: {
        ...process.env,
        E2E_BASE_URL: baseUrl,
        E2E_API_URL: `http://127.0.0.1:${apiPort}`,
        E2E_ADMIN_EMAIL: adminEmail,
        E2E_ADMIN_PASSWORD: adminPassword,
      },
    },
  );
  status = await new Promise((resolve) =>
    playwright.on("exit", (code) => resolve(code ?? 1)),
  );
} catch (error) {
  console.error(`[e2e] ${error instanceof Error ? error.message : error}`);
  status = 1;
} finally {
  cleanup();
}
process.exit(status);
