#!/usr/bin/env node
/** The `donut` command. It never asks a question: a missing value is an error that names the option. */

import { mkdirSync, readFileSync, writeFileSync } from "node:fs";
import { homedir } from "node:os";
import { dirname, join } from "node:path";
import { type ParseArgsConfig, parseArgs } from "node:util";
import { CliError, call } from "./api.mts";
import { check } from "./check.mts";
import { saveKey } from "./key.mts";

const HELP = `donut: drive Donut Browser from a terminal

For agents: run "donut instructions" first. It has the setup, the first calls and the rules.

  donut instructions                    the guide for coding agents
  donut check [--json]                  what the setup still needs, and who does it
  donut key -                           save the API token from stdin, for this user only
  donut init [--global] [--force]       write the skill into .claude/skills and .agents/skills
  donut mcp                             the address and the command of the MCP server

  donut profiles [--tag T] [--query Q] [--json]
  donut create NAME [--proxy ID] [--vpn ID] [--group ID] [--tag T]... [--os OS] [--temporary]
  donut run PROFILE [--url URL] [--window]      start a browser (Pro), headless without --window
  donut read PROFILE                            the text and the elements of the open page (Pro)
  donut stop PROFILE
  donut proxies                                 the proxies with their IDs
  donut proxy NAME --host HOST --port PORT [--type http|https|socks4|socks5] [--user USER --password -]

  donut task give TEXT (--profile ID... | --tag T | --group ID) [--column NAME[:TYPE]]...
                       [--start-url URL] [--effort fast|standard|thorough] [--most-credits N] [--wait]
  donut task get TASK [--wait]
  donut task answer TASK PROFILE QUESTION (--text TEXT | --refuse)
  donut task stop TASK
  donut task list

  donut api METHOD PATH [--body JSON|-]         any other call, for example: donut api GET /v1/proxies

Answers are JSON. "check" and "profiles" print text, and JSON with --json. Environment: DONUT_API_KEY, DONUT_API_PORT (10108 when it is not set).
Exit codes: 0 done, 1 failed, 2 wrong use, 3 the task waits for an answer or a person.
`;

const NEEDS_ANSWER = 3;
const WRONG_USE = 2;
const PACKAGE = join(import.meta.dirname, "..", "..");

const print = (value: unknown): void => {
  process.stdout.write(
    typeof value === "string" ? value : `${JSON.stringify(value, null, 2)}\n`,
  );
};
const wrongUse = (message: string): CliError =>
  new CliError(message, "Run: donut --help", WRONG_USE);

function parse<T extends NonNullable<ParseArgsConfig["options"]>>(
  args: string[],
  options: T,
) {
  try {
    return parseArgs({ args, options, allowPositionals: true });
  } catch (error) {
    throw wrongUse(error instanceof Error ? error.message : String(error));
  }
}

function need(value: string | undefined, name: string): string {
  if (!value) throw wrongUse(`${name} is missing.`);
  return value;
}

const id = (value: string | undefined, name: string): string =>
  encodeURIComponent(need(value, name));

/** The value, or all of stdin for "-". */
const orStdin = (value: string): string =>
  value === "-" ? readFileSync(0, "utf8") : value;

interface Profile {
  id: string;
  name: string;
  tags: string[];
  is_running: boolean;
}

async function profiles(args: string[]): Promise<void> {
  const { values } = parse(args, {
    tag: { type: "string" },
    query: { type: "string" },
    json: { type: "boolean" },
  });
  const all = await call<{ profiles: Profile[] }>("GET", "/v1/profiles");
  const query = values.query?.toLowerCase();
  const found = all.profiles.filter(
    (profile) =>
      (!values.tag || profile.tags.includes(values.tag)) &&
      (!query || profile.name.toLowerCase().includes(query)),
  );
  if (values.json) return print({ profiles: found });
  for (const { id, name, tags, is_running } of found) {
    print(
      `${id}  ${is_running ? "running" : "stopped"}  ${name}${tags.length > 0 ? `  [${tags.join(", ")}]` : ""}\n`,
    );
  }
  if (found.length === 0) print("No profile matches.\n");
}

async function create(args: string[]): Promise<void> {
  const { values, positionals } = parse(args, {
    proxy: { type: "string" },
    vpn: { type: "string" },
    group: { type: "string" },
    tag: { type: "string", multiple: true },
    os: { type: "string" },
    temporary: { type: "boolean" },
  });
  print(
    await call("POST", "/v1/profiles", {
      name: need(positionals[0], "NAME"),
      browser: "wayfern",
      version: "latest",
      proxy_id: values.proxy,
      vpn_id: values.vpn,
      group_id: values.group,
      tags: values.tag,
      temporary: values.temporary,
      wayfern_config: values.os ? { os: values.os } : undefined,
    }),
  );
}

async function run(args: string[]): Promise<void> {
  const { values, positionals } = parse(args, {
    url: { type: "string" },
    window: { type: "boolean" },
  });
  print(
    await call("POST", `/v1/profiles/${id(positionals[0], "PROFILE")}/run`, {
      url: values.url,
      headless: !values.window,
    }),
  );
}

async function proxy(args: string[]): Promise<void> {
  const { values, positionals } = parse(args, {
    type: { type: "string", default: "http" },
    host: { type: "string" },
    port: { type: "string" },
    user: { type: "string" },
    password: { type: "string" },
  });
  const port = Number(values.port);
  if (!Number.isInteger(port) || port < 1 || port > 65_535) {
    throw wrongUse("--port must be a number from 1 to 65535.");
  }
  if (values.password !== undefined && values.password !== "-") {
    throw wrongUse(
      "The password comes from stdin, so that it is not in the shell history: --password -",
    );
  }
  print(
    await call("POST", "/v1/proxies", {
      name: need(positionals[0], "NAME"),
      proxy_settings: {
        proxy_type: values.type,
        host: need(values.host, "--host"),
        port,
        username: values.user,
        password: values.password && orStdin(values.password).trim(),
      },
    }),
  );
}

interface TaskState {
  state: string;
  waiting?: unknown[];
}

/** Prints the task. With `wait`, only after its end or when it needs a person or an answer. */
async function showTask(task: string, wait: boolean): Promise<void> {
  const path = `/v1/agent/tasks/${encodeURIComponent(task)}`;
  for (;;) {
    const answer = await call<TaskState>(
      "GET",
      wait ? `${path}?wait_seconds=25` : path,
    );
    const works = ["queued", "running"].includes(answer.state);
    const asks = (answer.waiting?.length ?? 0) > 0;
    if (wait && works && !asks) continue;
    print(answer);
    if (asks || (!works && answer.state !== "finished"))
      process.exitCode = NEEDS_ANSWER;
    return;
  }
}

function column(text: string): { name: string; type?: string } {
  const [, name = text, type] =
    /^(.*):(text|number|bool|url)$/.exec(text) ?? [];
  return type ? { name, type } : { name };
}

async function giveTask(args: string[]): Promise<void> {
  const { values, positionals } = parse(args, {
    profile: { type: "string", multiple: true },
    tag: { type: "string" },
    group: { type: "string" },
    column: { type: "string", multiple: true },
    "start-url": { type: "string" },
    effort: { type: "string" },
    "most-credits": { type: "string" },
    wait: { type: "boolean" },
  });
  const targets = [values.profile, values.tag, values.group].filter(Boolean);
  if (targets.length !== 1)
    throw wrongUse("Use one of --profile, --tag and --group.");
  const most = values["most-credits"];
  if (most !== undefined && !/^[1-9]\d*$/.test(most)) {
    throw wrongUse("--most-credits must be a whole number above 0.");
  }
  const started = await call<{ task_id: string }>("POST", "/v1/agent/tasks", {
    task: orStdin(need(positionals[0], "TEXT")),
    profile_ids: values.profile,
    tag: values.tag,
    group: values.group,
    columns: values.column?.map(column),
    start_url: values["start-url"],
    effort: values.effort,
    most_credits: most === undefined ? undefined : Number(most),
  });
  if (!values.wait) return print(started);
  process.stderr.write(`Task ${started.task_id} runs.\n`);
  await showTask(started.task_id, true);
}

async function answerTask(args: string[]): Promise<void> {
  const { values, positionals } = parse(args, {
    text: { type: "string" },
    refuse: { type: "boolean" },
  });
  if ((values.text === undefined) === !values.refuse) {
    throw wrongUse(
      "Use --text TEXT or --refuse. Only a person can approve, in Donut.",
    );
  }
  const [task, profile, question] = positionals;
  print(
    await call("POST", `/v1/agent/tasks/${id(task, "TASK")}/answer`, {
      profile_id: need(profile, "PROFILE"),
      question_id: need(question, "QUESTION"),
      ...(values.refuse ? { approve: false } : { text: values.text }),
    }),
  );
}

async function task([action, ...args]: string[]): Promise<void> {
  switch (action) {
    case "give":
      return giveTask(args);
    case "get": {
      const { values, positionals } = parse(args, {
        wait: { type: "boolean" },
      });
      return showTask(need(positionals[0], "TASK"), values.wait ?? false);
    }
    case "answer":
      return answerTask(args);
    case "stop":
      return print(
        await call("POST", `/v1/agent/tasks/${id(args[0], "TASK")}/stop`),
      );
    case "list":
      return print(await call("GET", "/v1/agent/tasks"));
    default:
      throw wrongUse("Use one of: donut task give, get, answer, stop, list.");
  }
}

async function api(args: string[]): Promise<void> {
  const { values, positionals } = parse(args, { body: { type: "string" } });
  const method = need(positionals[0], "METHOD").toUpperCase();
  const path = need(positionals[1], "PATH");
  if (!path.startsWith("/"))
    throw wrongUse('PATH starts with "/", as in /v1/proxies.');
  let body: unknown;
  if (values.body !== undefined) {
    try {
      body = JSON.parse(orStdin(values.body));
    } catch {
      throw wrongUse(
        "--body is not JSON. To avoid quotes in the shell, send it on stdin: --body -",
      );
    }
  }
  print((await call(method, path, body)) ?? { done: true });
}

async function runCheck(args: string[]): Promise<void> {
  const { values } = parse(args, { json: { type: "boolean" } });
  const items = await check();
  const ready = items.every(({ ok, required }) => ok || !required);
  if (values.json) print({ ready, items });
  else
    for (const { name, ok, detail } of items)
      print(`${ok ? "ok     " : "missing"}  ${name}: ${detail}\n`);
  if (!ready) process.exitCode = 1;
}

function key(args: string[]): void {
  if (args[0] !== "-") {
    throw wrongUse(
      "The token comes from stdin, so that it is not in the shell history: donut key - < file",
    );
  }
  const value = readFileSync(0, "utf8").trim();
  if (!value || /\s/.test(value)) throw wrongUse("Stdin has no token.");
  print({ saved: saveKey(value) });
}

function init(args: string[]): void {
  const { values } = parse(args, {
    global: { type: "boolean" },
    force: { type: "boolean" },
  });
  const skill = readFileSync(
    join(PACKAGE, "skills", "donut-browser", "SKILL.md"),
    "utf8",
  );
  const base = values.global ? homedir() : process.cwd();
  const written = [".claude", ".agents"].map((folder) => {
    const file = join(base, folder, "skills", "donut-browser", "SKILL.md");
    mkdirSync(dirname(file), { recursive: true });
    try {
      writeFileSync(file, skill, { flag: values.force ? "w" : "wx" });
    } catch (error) {
      if ((error as NodeJS.ErrnoException).code !== "EEXIST") throw error;
      if (readFileSync(file, "utf8") !== skill) {
        throw new CliError(
          `${file} has other content.`,
          "To replace it, run: donut init --force",
        );
      }
    }
    return file;
  });
  print({ written });
}

const MCP = `The MCP server is https://api.donutbrowser.com/api/mcp. It drives the Donut app of the person who signs in.

  claude mcp add --transport http --scope user donut-browser https://api.donutbrowser.com/api/mcp

Before the first call, the person signs in to Donut and turns on Integrations > Remote MCP > Remote control.
At the first call, the person types a code in Donut. Other clients: https://donutbrowser.com/docs/ai-agents.md
`;

const COMMANDS: Readonly<
  Record<string, (args: string[]) => void | Promise<void>>
> = {
  instructions: () => print(readFileSync(join(PACKAGE, "GUIDE.md"), "utf8")),
  check: runCheck,
  key,
  init,
  mcp: () => print(MCP),
  profiles,
  create,
  run,
  read: async ([profile]) =>
    print(
      await call(
        "POST",
        `/v1/profiles/${id(profile, "PROFILE")}/agent/perceive`,
        {},
      ),
    ),
  stop: async ([profile]) => {
    await call("POST", `/v1/profiles/${id(profile, "PROFILE")}/kill`);
    print({ stopped: profile });
  },
  proxies: async () => print(await call("GET", "/v1/proxies")),
  proxy,
  task,
  api,
};

/** The lines of the help about one command, else all of it. */
function helpFor(name: string): string {
  const lines = HELP.split("\n");
  const own = lines.filter(
    (line, i) =>
      line.startsWith(`  donut ${name} `) ||
      (line.startsWith("     ") &&
        lines[i - 1]?.startsWith(`  donut ${name} `)),
  );
  return own.length > 0 ? `${own.join("\n")}\n` : HELP;
}

async function main([name, ...args]: string[]): Promise<void> {
  if (name === undefined || ["help", "--help", "-h"].includes(name))
    return print(HELP);
  if (args.includes("--help")) return print(helpFor(name));
  if (name === "--version") {
    const { version } = JSON.parse(
      readFileSync(join(PACKAGE, "package.json"), "utf8"),
    );
    return print(`${version}\n`);
  }
  if (!Object.hasOwn(COMMANDS, name))
    throw wrongUse(`There is no command "${name}".`);
  await COMMANDS[name]?.(args);
}

// `donut --help | head` closes the pipe before the end.
process.stdout.on("error", (error: NodeJS.ErrnoException) => {
  if (error.code === "EPIPE") process.exit(0);
  throw error;
});

try {
  await main(process.argv.slice(2));
} catch (error) {
  if (!(error instanceof CliError)) throw error;
  process.stderr.write(`donut: ${error.message}\n${error.fix}\n`);
  process.exitCode = error.exitCode;
}
