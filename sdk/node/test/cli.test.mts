import assert from "node:assert/strict";
import { spawn } from "node:child_process";
import {
  mkdtempSync,
  readFileSync,
  rmSync,
  statSync,
  writeFileSync,
} from "node:fs";
import { createServer, type Server } from "node:http";
import type { AddressInfo } from "node:net";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { after, before, beforeEach, test } from "node:test";

const PACKAGE = join(import.meta.dirname, "..");
const MAIN = join(PACKAGE, "src", "cli", "main.mts");
const KEY = "test-key";
const PROFILE = "ce490dd0-02fe-4be5-b91d-fedec7550b28";
const TASK = "5d0f3c1e-7a42-4f0b-9f57-2c1f0f3f8b11";

interface Request {
  route: string;
  body: unknown;
}

let server: Server;
let home: string;
let requests: Request[] = [];
/** Answers that replace the usual ones, by route. */
let answers: Record<
  string,
  { status: number; body?: unknown; headers?: Record<string, string> }[]
> = {};

const USUAL: Readonly<Record<string, unknown>> = {
  "GET /openapi.json": {},
  "GET /v1/profiles": {
    profiles: [
      { id: PROFILE, name: "Shop DE", tags: ["shop"], is_running: false },
      { id: "p2", name: "Mail", tags: [], is_running: true },
    ],
  },
  "POST /v1/profiles": { profile: { id: PROFILE } },
  [`POST /v1/profiles/${PROFILE}/run`]: {
    profile_id: PROFILE,
    remote_debugging_port: 53127,
  },
  [`POST /v1/profiles/${PROFILE}/agent/perceive`]: {
    text: "Example Domain",
    nodes: [],
  },
  [`POST /v1/profiles/${PROFILE}/kill`]: undefined,
  "GET /v1/credits": { plan: "pro", left: 1200, free: null },
  "POST /v1/agent/tasks": { task_id: TASK, state: "running" },
  [`GET /v1/agent/tasks/${TASK}`]: { task_id: TASK, state: "finished" },
  [`POST /v1/agent/tasks/${TASK}/answer`]: { answered: true },
  "GET /v1/proxies": [],
  "POST /v1/proxies": { id: "proxy-1", name: "us-1" },
  "POST /v1/groups": { id: "g1", name: "Clients" },
};

before(async () => {
  home = mkdtempSync(join(tmpdir(), "donut-cli-"));
  server = createServer((incoming, outgoing) => {
    let text = "";
    incoming.on("data", (chunk) => {
      text += chunk;
    });
    incoming.on("end", () => {
      const route = `${incoming.method} ${incoming.url?.split("?")[0]}`;
      requests.push({ route, body: text ? JSON.parse(text) : undefined });
      const open = route === "GET /openapi.json";
      const queued = answers[route]?.shift();
      if (!open && incoming.headers.authorization !== `Bearer ${KEY}`) {
        outgoing.writeHead(401).end();
      } else if (queued) {
        outgoing.writeHead(queued.status, queued.headers);
        outgoing.end(
          queued.body === undefined ? undefined : JSON.stringify(queued.body),
        );
      } else if (!Object.hasOwn(USUAL, route)) {
        outgoing.writeHead(404).end("no such route");
      } else {
        const body = USUAL[route];
        outgoing.writeHead(body === undefined ? 204 : 200);
        outgoing.end(body === undefined ? undefined : JSON.stringify(body));
      }
    });
  });
  await new Promise<void>((resolve) => server.listen(0, "127.0.0.1", resolve));
});

after(() => {
  server.close();
  rmSync(home, { recursive: true, force: true });
});

beforeEach(() => {
  requests = [];
  answers = {};
});

interface Result {
  code: number | null;
  out: string;
  err: string;
}

function start(
  command: string,
  args: string[],
  stdin = "",
  env: NodeJS.ProcessEnv = {},
): Promise<Result> {
  const child = spawn(command, args, {
    cwd: home,
    env: {
      PATH: process.env.PATH,
      SystemRoot: process.env.SystemRoot,
      HOME: home,
      USERPROFILE: home,
      APPDATA: home,
      XDG_CONFIG_HOME: home,
      DONUT_API_PORT: String((server.address() as AddressInfo).port),
      DONUT_API_KEY: KEY,
      ...env,
    },
  });
  child.stdin.end(stdin);
  const result: Result = { code: null, out: "", err: "" };
  child.stdout.on("data", (chunk) => {
    result.out += chunk;
  });
  child.stderr.on("data", (chunk) => {
    result.err += chunk;
  });
  return new Promise((resolve) => {
    child.on("close", (code) => resolve({ ...result, code }));
  });
}

const donut = (args: string[], stdin?: string, env?: NodeJS.ProcessEnv) =>
  start(process.execPath, [MAIN, ...args], stdin, env);
const routes = () => requests.map(({ route }) => route);

test("instructions print the guide", async () => {
  const { code, out } = await donut(["instructions"]);
  assert.equal(code, 0);
  assert.equal(out, readFileSync(join(PACKAGE, "GUIDE.md"), "utf8"));
});

test("each command of the guide works as it is written", {
  skip: process.platform === "win32",
}, async (t) => {
  const guide = readFileSync(join(PACKAGE, "GUIDE.md"), "utf8");
  const blocks = [...guide.matchAll(/```bash\n([\s\S]*?)```/g)].map(
    ([, code]) => code,
  );
  assert.ok(blocks.length >= 5);
  const script = [
    "set -euo pipefail",
    `donut() { "${process.execPath}" "${MAIN}" "$@"; }`,
    `TASK=${TASK} QUESTION=q-1`,
    ...blocks,
  ].join("\n");
  if ((await start("bash", ["-c", "command -v jq"])).code !== 0)
    return t.skip("jq is not installed");
  const { code, err } = await start("bash", ["-c", script]);
  assert.equal(code, 0, err);
  assert.equal(err, `Task ${TASK} runs.\n`);
  assert.deepEqual(
    routes().filter((route) => route.startsWith("POST")),
    [
      "POST /v1/profiles",
      `POST /v1/profiles/${PROFILE}/run`,
      `POST /v1/profiles/${PROFILE}/agent/perceive`,
      `POST /v1/profiles/${PROFILE}/kill`,
      "POST /v1/proxies",
      "POST /v1/profiles",
      "POST /v1/agent/tasks",
      `POST /v1/agent/tasks/${TASK}/answer`,
      "POST /v1/groups",
    ],
  );
  assert.deepEqual(
    requests.find(({ route }) => route === "POST /v1/agent/tasks")?.body,
    {
      task: "Read the open orders.",
      tag: "shop",
      columns: [{ name: "Orders", type: "number" }],
      most_credits: 100,
    },
  );
});

test("a proxy password comes from stdin only", async () => {
  const proxy = [
    "proxy",
    "us-1",
    "--host",
    "h.example",
    "--port",
    "8080",
    "--user",
    "u",
  ];
  assert.equal((await donut([...proxy, "--password", "secret"])).code, 2);
  assert.deepEqual(requests, []);
  assert.equal(
    (await donut([...proxy, "--password", "-"], "secret\n")).code,
    0,
  );
  assert.deepEqual(requests[0]?.body, {
    name: "us-1",
    proxy_settings: {
      proxy_type: "http",
      host: "h.example",
      port: 8080,
      username: "u",
      password: "secret",
    },
  });
});

test("help for one command has its own lines only", async () => {
  const { code, out } = await donut(["task", "--help"]);
  assert.equal(code, 0);
  assert.match(
    out,
    /donut task give TEXT[\s\S]*--most-credits[\s\S]*donut task list/,
  );
  assert.doesNotMatch(out, /donut profiles/);
});

test("check names the missing token and who has it", async () => {
  const { code, out } = await donut(["check", "--json"], "", {
    DONUT_API_KEY: "wrong",
  });
  const { ready, items } = JSON.parse(out);
  assert.equal(code, 1);
  assert.equal(ready, false);
  assert.match(items[1].detail, /Ask the person/);
});

test("check says that the app is not reachable", async () => {
  const { code, out } = await donut(["check"], "", { DONUT_API_PORT: "1" });
  assert.equal(code, 1);
  assert.match(out, /missing {2}Local API: No answer from Donut/);
});

test("a plan that cannot start browsers does not fail the check", async () => {
  answers = {
    "GET /v1/credits": [
      { status: 200, body: { plan: "free", left: 0, free: { left: 60 } } },
    ],
  };
  const { code, out } = await donut(["check"]);
  assert.equal(code, 0);
  assert.match(out, /missing {2}Start and drive browsers: Needs Pro/);
  assert.match(out, /missing {2}Tasks for Donut's agent: Needs Solo/);
});

test("a saved key is private and used when the environment has none", async () => {
  const saved = await donut(["key", "-"], `${KEY}\n`, { DONUT_API_KEY: "" });
  const file: string = JSON.parse(saved.out).saved;
  assert.ok(!saved.out.includes(KEY));
  if (process.platform !== "win32")
    assert.equal(statSync(file).mode & 0o777, 0o600);
  assert.equal((await donut(["profiles"], "", { DONUT_API_KEY: "" })).code, 0);
  rmSync(file);
});

test("profiles filter by tag and name", async () => {
  const { out } = await donut([
    "profiles",
    "--tag",
    "shop",
    "--query",
    "de",
    "--json",
  ]);
  assert.deepEqual(
    JSON.parse(out).profiles.map(({ id }: { id: string }) => id),
    [PROFILE],
  );
});

test("a task that asks a question ends the wait with exit code 3", async () => {
  answers = {
    [`GET /v1/agent/tasks/${TASK}`]: [
      { status: 200, body: { state: "running" } },
      {
        status: 200,
        body: { state: "running", waiting: [{ question_id: "q-1" }] },
      },
    ],
  };
  const { code, out } = await donut(["task", "get", TASK, "--wait"]);
  assert.equal(code, 3);
  assert.equal(JSON.parse(out).waiting[0].question_id, "q-1");
});

for (const [status, fix] of [
  [402, /Do not repeat this/],
  [409, /Choose another one or wait/],
  [429, /Wait 30 seconds/],
] as const) {
  test(`status ${status} says what to do next`, async () => {
    answers = {
      [`POST /v1/profiles/${PROFILE}/run`]: [
        {
          status,
          body: { code: "X" },
          headers: status === 429 ? { "Retry-After": "30" } : {},
        },
      ],
    };
    const { code, out, err } = await donut(["run", PROFILE]);
    assert.equal(code, 1);
    assert.equal(out, "");
    assert.match(err, fix);
    assert.ok(!err.includes(KEY));
  });
}

for (const args of [
  ["nope"],
  ["constructor"],
  ["create"],
  ["profiles", "--colour", "red"],
  ["task", "give", "x"],
  ["task", "give", "x", "--tag", "a", "--group", "b"],
  ["task", "answer", TASK, PROFILE, "q-1"],
  ["proxy", "us-1", "--host", "h.example", "--port", "x"],
  ["key", KEY],
  ["api", "POST", "/v1/groups", "--body", "{name:1}"],
]) {
  test(`wrong use ends with 2 and sends nothing: ${args.join(" ")}`, async () => {
    const { code, err } = await donut(args);
    assert.equal(code, 2);
    assert.match(err, /^donut: /);
    assert.deepEqual(requests, []);
  });
}

test("init writes the skill and keeps a file that a person changed", async () => {
  assert.equal((await donut(["init"])).code, 0);
  assert.equal((await donut(["init"])).code, 0);
  const file = join(home, ".claude", "skills", "donut-browser", "SKILL.md");
  writeFileSync(file, "mine");
  const { code, err } = await donut(["init"]);
  assert.equal(code, 1);
  assert.match(err, /--force/);
  assert.equal(readFileSync(file, "utf8"), "mine");
  assert.equal((await donut(["init", "--force"])).code, 0);
  assert.notEqual(readFileSync(file, "utf8"), "mine");
});

test("the key never goes to another host through the port", async () => {
  const { code, err } = await donut(["profiles"], "", {
    DONUT_API_PORT: "80@example.com",
  });
  assert.equal(code, 1);
  assert.match(err, /DONUT_API_PORT is not a port number/);
});

test("a reader that stops early is no error", {
  skip: process.platform === "win32",
}, async () => {
  const { code, err } = await start("bash", [
    "-c",
    `set -o pipefail; "${process.execPath}" "${MAIN}" --help | head -1`,
  ]);
  assert.equal(code, 0, err);
});
