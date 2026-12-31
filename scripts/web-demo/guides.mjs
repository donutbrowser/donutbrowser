// Pictures of the app for the guides on the website. Each guide shows a task
// that was recorded: its profiles, its pages, its steps and its rows go into
// the app in place of the sample data, and the app draws them.
//   node scripts/web-demo/guides.mjs <built demo> <website's app folder> <folder for the pictures> [guides] [windows]
// CHROMIUM is a browser on this computer, or the DevTools address of one that
// runs on another and can open PORT of this one.
import { spawn } from "node:child_process";
import fs from "node:fs";
import http from "node:http";
import path from "node:path";
import { chromium } from "playwright-core";
import { fillPrompt } from "../../src/lib/agent-templates.ts";
import { GUIDES } from "./guides-data.mjs";
import { SCREEN_PROFILES, SCREENS } from "./guides-screens.mjs";
import { uid } from "./guides-uid.mjs";

const [demo, site, out, only, one] = process.argv.slice(2);
const TYPES = {
  html: "text/html",
  js: "text/javascript",
  css: "text/css",
  svg: "image/svg+xml",
  webp: "image/webp",
  woff2: "font/woff2",
};
/** Where the demo sites listen. The browser sees only the port of `server`. */
const SITES = 4580;
const server = http.createServer((request, answer) => {
  if (/\.localhost(:|$)/.test(request.headers.host ?? "")) {
    const { method, url: address, headers } = request;
    request.pipe(
      http
        .request(
          { host: "127.0.0.1", port: SITES, method, path: address, headers },
          (from) => {
            answer.writeHead(from.statusCode, from.headers);
            from.pipe(answer);
          },
        )
        .on("error", () => answer.writeHead(502).end()),
    );
    return;
  }
  const { pathname } = new URL(request.url, "http://x");
  const root = pathname.startsWith("/template-runs/")
    ? path.join(site, "public")
    : demo;
  const file = path.join(root, pathname);
  if (!fs.existsSync(file) || !fs.statSync(file).isFile()) {
    answer.writeHead(404).end();
    return;
  }
  answer.writeHead(200, {
    "Content-Type": TYPES[path.extname(file).slice(1)] ?? "text/plain",
  });
  fs.createReadStream(file).pipe(answer);
});
await new Promise((resolve) => {
  server.listen(Number(process.env.PORT ?? 0), "127.0.0.1", resolve);
});
const { port } = server.address();
const url = `http://127.0.0.1:${port}/index.html?lang=en`;

/**
 * The invented sites of the recordings, on the day of the recordings: their
 * dates must be the dates in the rows.
 */
const DAY = Date.parse("2026-12-29T13:00:00Z");
const clock = `const Now=Date,off=${DAY}-Now.now();globalThis.Date=class extends Now{constructor(...a){a.length?super(...a):super(Now.now()+off)}static now(){return Now.now()+off}}`;
const sites = spawn(
  process.execPath,
  [
    "--import",
    `data:text/javascript,${encodeURIComponent(clock)}`,
    path.join(site, "scripts/template-runs/sites/server.mjs"),
  ],
  { stdio: ["ignore", "pipe", "inherit"] },
);
await new Promise((resolve, reject) => {
  sites.stdout.once("data", resolve);
  sites.once("exit", () => {
    reject(new Error("The demo sites did not start"));
  });
});

/** The words of a guide's task: its own, or a template with its fields filled in. */
const library = (name) =>
  JSON.parse(
    fs.readFileSync(path.join(site, "src/data/template-library", name), "utf8"),
  );
const texts = library("text/en.json");
const catalog = library("catalog.json");
const textOf = (guide) => {
  if (guide.text) return guide.text;
  const { prompt, fields: labels } = texts[guide.template];
  const { fields } = catalog.find(({ id }) => id === guide.template);
  const named = fields.map((field) => ({ ...field, ...labels[field.key] }));
  return fillPrompt(prompt, named, guide.fields ?? {});
};

/** The width of the text column of the docs. The pictures are twice as sharp. */
const WIDTH = 748;
/** The width of a page of the demo sites: its menu needs one line. */
const PAGE = 1000;
/** The app's own bars beside and above a pane. */
const SIDE = 268;
const TOP = 44;
/** The pages of a recording have names that open nowhere. */
const named = (value) =>
  typeof value === "string"
    ? value.replaceAll(/\.localhost(:\d+)?/g, ".example")
    : value;

/** A task in one profile does not name it in its steps. */
const isOf = (label) => (step) => (step.profile ?? label) === label;

/** The recorded task as the app keeps it, at `at` seconds from its start. */
function batchAt(guide, run, at, waits, prompt) {
  const now = Date.now();
  const createdAt = now - Math.min(at, run.seconds) * 1000;
  const columns = guide.columns ?? run.columns;
  /** One recorded row as the app keeps it. */
  const dataOf = (row) =>
    Object.fromEntries(
      columns.map(({ name, type, from = name }) => {
        const c = run.columns.findIndex((column) => column.name === from);
        const value = row[c];
        if (type === "number" && /^\d+(\.\d+)?$/.test(value)) {
          return [name, Number(value)];
        }
        if (type === "bool" && /^(yes|no)$/i.test(value)) {
          return [name, value.toLowerCase() === "yes"];
        }
        return [name, guide.words?.[value] ?? named(value)];
      }),
    );
  // One row for each profile, in their order. A task in one profile has a
  // list, and a guide can say which rows are whose.
  const foundBy = (n) => {
    if (guide.rows) {
      return guide.rows(run.profiles[n].label, run.rows).map(dataOf);
    }
    return run.profiles.length === 1
      ? run.rows.map(dataOf)
      : dataOf(run.rows[n]);
  };
  const tasks = run.profiles.map(({ label, credits }, n) => {
    const mine = run.steps.filter(isOf(label));
    const past = mine.filter((step) => step.t <= at);
    const last = past.at(-1);
    const done = at >= run.seconds || (past.length > 0 && last === mine.at(-1));
    const asks = !done && waits && last?.kind === "ask";
    const status = done
      ? "done"
      : asks
        ? "needs_approval"
        : past.length > 0
          ? "running"
          : "queued";
    return {
      profileId: uid("a", n),
      taskId: past.length > 0 || done ? `task-${n}` : null,
      runId: null,
      status,
      lastStep: last
        ? {
            index: past.length - 1,
            kind: "act",
            text: named(last.text),
            url: `https://${named(last.host ?? "")}`,
            at: createdAt + last.t * 1000,
          }
        : null,
      pointer: null,
      stepCount: past.length,
      approval: asks
        ? {
            approvalId: `ask-${n}`,
            question: last.text,
            kind: "approval",
            effect: guide.asks.effect,
            content: guide.asks.content ?? foundBy(n)[guide.asks.column],
            control: guide.asks.control,
            host: guide.asks.host,
          }
        : null,
      result: done ? "Done." : null,
      error: null,
      data: done ? foundBy(n) : null,
      creditsUsed: done
        ? credits
        : credits * (past.length / Math.max(1, mine.length)),
      startedAt: past.length > 0 ? createdAt + past[0].t * 1000 : null,
      finishedAt: done
        ? createdAt + Math.min(Math.round(mine.at(-1).t), run.seconds) * 1000
        : null,
    };
  });
  const count = (...states) =>
    tasks.filter((task) => states.includes(task.status)).length;
  const finished = tasks.every((task) => task.status === "done");
  return {
    id: "guide",
    routineId: null,
    prompt,
    startUrl: null,
    autonomy: "ask",
    maxCredits: null,
    headless: false,
    concurrency: run.together ?? 1,
    createdAt,
    stopping: false,
    finished,
    input: null,
    columns: columns.map(({ name, type }) => ({ name, type })),
    options: { effort: run.effort, pace: "human", caps: null },
    givenBy: null,
    budget: null,
    tasks,
    tally: {
      queued: count("queued"),
      active: count("running", "needs_approval"),
      done: count("done"),
      failed: 0,
      stopped: 0,
      creditsUsed: Math.round(
        finished
          ? run.credits
          : // What a task still spends comes with its next step.
            Math.floor(tasks.reduce((sum, task) => sum + task.creditsUsed, 0)),
      ),
    },
  };
}

/** What the app asks for, by profile, at that moment. */
function sceneOf(guide, run, at, waits, prompt, pages) {
  const others = guide.others.map(([name, route, system, group], n) => ({
    id: uid("b", n),
    name,
    route,
    system,
    group,
  }));
  const profiles = [
    ...run.profiles.map(({ label }, n) => ({
      id: uid("a", n),
      name: label,
      route: guide.routes[n % guide.routes.length],
      system: ["macos", "windows", "windows", "macos", "linux"][n % 5],
      group: guide.group,
    })),
    ...others,
  ];
  const until = at ?? 0;
  const steps = Object.fromEntries(
    run.profiles.map(({ label }, n) => [
      uid("a", n),
      run.steps
        .filter((step) => isOf(label)(step) && step.t <= until)
        .map((step, index) => ({
          index,
          kind: "act",
          text: named(step.text),
          url: `https://${named(step.host ?? "")}`,
          at: Date.now() - (until - step.t) * 1000,
        })),
    ]),
  );
  return {
    profiles,
    // Countries that the sample data of the demo does not have.
    proxies: [
      ["ie", "IE", "Dublin"],
      ["no", "NO", "Oslo"],
    ],
    groups: [...new Set(profiles.map((profile) => profile.group))],
    batches: at === undefined ? [] : [batchAt(guide, run, at, waits, prompt)],
    pages,
    // A window shows its page while its browser runs.
    open: Object.keys(pages),
    steps,
  };
}

/** Runs in the page before the app: the answers of the scene come first. */
function install(scene) {
  let given = {};
  const profile = ({ id, name, route, system, group, facts }, n) => ({
    id,
    name,
    browser: "wayfern",
    version: "146.0.7680.31",
    release_type: "stable",
    host_os: "macos",
    tags: [],
    proxy_id: `px-${route}`,
    group_id: group ? `g-${group}` : undefined,
    wayfern_config: { os: system },
    created_at: 1_790_000_000 - n * 86_400,
    last_launch: Math.floor(Date.now() / 1000) - 3600 * (n + 2),
    ...facts,
    ...(scene.open?.includes(id) ? { process_id: 41_000 + n } : {}),
  });
  // The pictures of open windows, in the bytes of `live-picture-message.ts`.
  let live = null;
  const sent = new Set();
  const send = async (id) => {
    const page = scene.pages[id];
    if (!live || !page || sent.has(id)) return;
    sent.add(id);
    const picture = new Uint8Array(
      await (await fetch(page.image)).arrayBuffer(),
    );
    const host = new TextEncoder().encode(page.host);
    const message = new Uint8Array(28 + host.length + picture.length);
    const view = new DataView(message.buffer);
    view.setUint8(0, 1);
    const hex = id.replaceAll("-", "");
    for (let n = 0; n < 16; n += 1) {
      message[n + 1] = Number.parseInt(hex.slice(n * 2, n * 2 + 2), 16);
    }
    view.setUint16(17, 1280, true);
    view.setUint16(19, scene.pageHeight ?? 922, true);
    view.setUint8(25, 1);
    view.setUint16(26, host.length, true);
    message.set(host, 28);
    message.set(picture, 28 + host.length);
    live.onmessage(message.buffer);
  };
  const groups = () =>
    scene.groups.map((name) => ({
      id: `g-${name}`,
      name,
      sync_enabled: false,
      count: scene.profiles.filter((one) => one.group === name).length,
    }));
  const mine = {
    // A plan that has schedules, for the pictures of a routine.
    cloud_get_user: async (args) => {
      const state = await given.cloud_get_user(args);
      state.user.entitlements.scheduledAutomation = true;
      return state;
    },
    list_browser_profiles: () => scene.profiles.map(profile),
    get_stored_proxies: (args) => [
      ...given.get_stored_proxies(args),
      ...scene.proxies.map(([key, country, city]) => ({
        id: `px-${key}`,
        name: city,
        proxy_settings: {
          proxy_type: "socks5",
          host: `${key}.proxy.example`,
          port: 1080,
        },
        geo_country: country,
        geo_city: city,
      })),
    ],
    get_profile_groups: groups,
    get_groups_with_profile_counts: groups,
    list_agent_batches: () => scene.batches,
    get_profile_pre_launch_checks: async (args) => {
      const checks = await given.get_profile_pre_launch_checks(args);
      const { name } = scene.profiles.find(({ id }) => id === args.profileId);
      if (name !== scene.mismatch) return checks;
      return {
        ...checks,
        consistency: {
          consistent: false,
          checked: true,
          exit_ip: "203.0.113.140",
          exit_country_code: "JP",
          exit_timezone: "Asia/Tokyo",
          fingerprint_timezone: "America/New_York",
          fingerprint_language: "en-US",
          mismatches: ["timezone", "language"],
          unverified: [],
        },
      };
    },
    list_agent_routines: () => [],
    list_agent_chats: () => [],
    get_agent_task_steps: ({ profileId }) => scene.steps[profileId] ?? [],
    capture_profile_preview: ({ profileId }) => scene.pages[profileId] ?? null,
    check_browser_status: ({ profile: one }) =>
      scene.open?.includes(one.id) ?? false,
    open_live_pictures: ({ channel }) => {
      live = channel;
    },
    watch_live_pictures: ({ tiles }) => {
      const wanted = new Set(tiles.map((tile) => tile.profileId));
      // A picture that comes back into view has an empty canvas.
      for (const id of sent) if (!wanted.has(id)) sent.delete(id);
      for (const id of wanted) void send(id);
    },
  };
  for (const [name, value] of Object.entries(scene.mocks ?? {})) {
    mine[name] = () => value;
  }
  const all = new Proxy(mine, {
    get: (own, name) => own[name] ?? given[name],
    set: (_, name, value) => {
      given[name] = value;
      return true;
    },
  });
  Object.defineProperty(window, "__HANDLERS__", {
    get: () => all,
    set: (value) => {
      given = value;
    },
  });
}

const openAgent = (page) =>
  page.locator('[data-tip-anchor="rail-agent"]').click();
const openTask = async (page) => {
  await openAgent(page);
  await page.locator('[data-slot="agent-run-item"]').first().click();
};

/** `run` brings the app to the view. */
const VIEWS = {
  /** The template with its fields filled in. */
  async template(page, guide) {
    await openAgent(page);
    await page.locator('[data-slot="agent-templates-all"]').click();
    await page
      .locator(
        `[data-slot="agent-template"][data-template="${guide.template}"]`,
      )
      .first()
      .click();
    for (const [key, value] of Object.entries(guide.fields ?? {})) {
      const field = page.locator(`[data-field="${key}"]`);
      const choice = field.locator("[role=combobox]");
      if (await choice.count()) {
        await choice.click();
        await page.keyboard.type(value);
        await page.keyboard.press("Enter");
      } else {
        await field.locator("input, textarea").fill(value);
      }
    }
  },
  /** The task in its box, and the profiles it goes to. */
  async ask(page, guide, run) {
    if (guide.template) {
      await VIEWS.template(page, guide);
      await page.locator('[data-slot="agent-template-use"]').click();
    } else {
      await openAgent(page);
      if (guide.suggestion) {
        await page.locator(`[data-suggestion="${guide.suggestion}"]`).click();
      } else {
        await page.locator('[data-slot="chat-input"]').first().fill(guide.text);
        for (const column of guide.columns ?? run.columns) {
          await page.locator('[data-slot="agent-column-add"]').click();
          await page
            .locator('[data-slot="agent-column-name"]')
            .fill(column.name);
          await page.keyboard.press("Enter");
        }
      }
    }
    // A template brings its schedule. The first time, the task runs once.
    const repeat = page.locator('[data-slot="agent-repeat"]');
    if ((await repeat.getAttribute("data-repeat")) !== "once") {
      await repeat.click();
      await page.locator('[data-repeat="once"][role=radio]').click();
    }
    const rows = page.locator('[data-slot="ask-profile"]');
    await rows.first().waitFor();
    for (let n = 0; n < run.profiles.length; n += 1) {
      const row = rows
        .filter({ has: page.getByText(run.profiles[n].label, { exact: true }) })
        .first();
      const box = row.locator("[role=checkbox]");
      if ((await box.getAttribute("aria-checked")) !== "true")
        await box.click();
    }
    await page.evaluate(() => {
      document.activeElement?.blur();
      for (const box of document.querySelectorAll("*")) {
        if (box.scrollTop > 0) box.scrollTop = 0;
      }
    });
  },
  /** The profiles of the task, chosen in the grid. */
  async select(page, guide, run) {
    await page
      .getByRole("button", { name: new RegExp(`^${guide.group}`) })
      .or(page.getByRole("tab", { name: new RegExp(`^${guide.group}`) }))
      .first()
      .click();
    const tiles = page.locator("[data-slot=profile-tile]");
    for (const { label } of run.profiles) {
      await tiles
        .filter({ has: page.getByText(label, { exact: true }) })
        .first()
        .locator("[data-slot=tile-check]")
        .dispatchEvent("click");
    }
  },
  watch: openTask,
  result: openTask,
  /** The result as a routine, before it is saved. */
  async repeat(page, guide) {
    await openTask(page);
    await page.locator('[data-slot="agent-run-save-routine"]').click();
    await page.locator('[data-slot="agent-routine-name"]').fill(guide.title);
    if (!guide.repeat) return;
    await page
      .locator('[data-slot="agent-routine-prompt"]')
      .fill(guide.repeat.text);
    await page.locator('[data-slot="agent-repeat"]').click();
    await page.locator('[data-repeat="custom"][role=radio]').click();
    await page
      .locator('[data-slot="agent-repeat-cron"]')
      .fill(guide.repeat.cron);
  },
};

/** The demo sites are white. The pages of the website are black, so here they are dark. */
const DARK = `
html{color-scheme:dark}
body{color:#ededed!important;background:#121212!important}
a{color:color-mix(in srgb,var(--c) 40%,white)!important}
header,footer{background:#181818!important;border-color:#262626!important}
header{gap:22px!important}
header a{color:#c9c9c9!important;font-size:14px!important}
header a,header b,header .who{white-space:nowrap}
header b{color:#ededed!important}
header b:before{background:color-mix(in srgb,var(--c) 65%,white)!important}
header .who,.note,footer,.note a{color:#a6a6a6!important}
th{background:#1e1e1e!important;color:#a6a6a6!important}
td{border-color:#262626!important}
.card{border-color:transparent!important;background:#1b1b1b!important;color:#ededed!important}
button,.button{background:#2a2a2a!important;border-color:transparent!important;color:#ededed!important}
.main{background:color-mix(in srgb,var(--c) 40%,white)!important;color:#0d0d0d!important}
.main:disabled{background:#2a2a2a!important;color:#a6a6a6!important}
input,textarea,select{background:#1e1e1e!important;border-color:#3a3a3a!important;color:#ededed!important}
.art{background:#242424!important}
.bad{color:#ff9d94!important}.good{color:#86d9a4!important}
.box,.modal{display:none!important}`;

/** One page of a demo site, signed in as the profile, `size` large. */
async function sitePage([host, enter, address, act], [width, height], scale) {
  const context = await browser.newContext({
    viewport: { width, height },
    deviceScaleFactor: scale,
  });
  const page = await context.newPage();
  const home = `http://${host}.localhost:${port}`;
  if (enter) await page.goto(`${home}/enter?${enter}`);
  await page.goto(home + address);
  // The slowest table of these sites needs 2 s.
  await page.waitForTimeout(2400);
  await page.addStyleTag({ content: DARK });
  if (act) {
    await act(page);
    await page.addStyleTag({ content: DARK });
    await page.waitForTimeout(300);
  }
  await page.evaluate(() => {
    const texts = document.createTreeWalker(document.body, 4);
    while (texts.nextNode()) {
      const { currentNode: text } = texts;
      text.data = text.data.replaceAll(/\.localhost(:\d+)?/g, ".example");
    }
  });
  const png = await page.screenshot();
  await context.close();
  return webp(png);
}

/** A page of a demo site as an open window has it. */
async function pageIn(place) {
  const [name, , address] = place;
  const image = await sitePage(place, [PAGE, 720], 1.5);
  return {
    image: `data:image/webp;base64,${image.toString("base64")}`,
    host: `${name}.example${address === "/" ? "" : address.split("?")[0]}`,
  };
}

/** A window of the app, at the width of the text column. */
async function screen(id, name, view) {
  const { width = WIDTH, height, open, shows } = view;
  const page = await browser.newPage({
    viewport: { width: view.pane ? SIDE + WIDTH : width, height },
    deviceScaleFactor: 2,
  });
  page.setDefaultTimeout(8_000);
  const file = path.join(out, `${id}-${name}`);
  try {
    // `demo` shows the sample data of the web demo as it is.
    if (!view.demo) {
      const profiles = view.profiles ?? SCREEN_PROFILES;
      const pages = {};
      await Promise.all(
        (view.windows ?? []).map(async (shop, n) => {
          const place = ["market", `shop=${shop}`, "/orders"];
          pages[uid("c", n)] = await pageIn(place);
        }),
      );
      await page.addInitScript(install, {
        profiles: profiles.map(([title, route, system, group], n) => ({
          id: uid("c", n),
          name: title,
          route,
          system,
          group,
          facts: view.facts?.[n],
        })),
        proxies: [],
        groups: [...new Set(profiles.map(([, , , group]) => group))].filter(
          Boolean,
        ),
        batches: [],
        pages,
        open: Object.keys(pages),
        steps: {},
        mismatch: view.mismatch,
        mocks: view.mocks,
      });
    }
    await page.goto(url);
    await page.locator("[data-slot=profile-tile]").first().waitFor();
    await page.addStyleTag({
      content: ".demo-lights,.demo-notice{display:none}",
    });
    await open(page);
    await page.mouse.move(2, height - 2);
    await page.waitForTimeout(1200);
    await page.evaluate(() => document.activeElement?.blur());
    const box = shows && (await shows(page).boundingBox());
    // One pane of a page, beside the list on its left.
    const pane =
      view.pane && (await page.locator(view.pane).first().boundingBox());
    const png = await page.screenshot(
      pane
        ? {
            clip: {
              x: SIDE,
              y: pane.y - 12,
              width: WIDTH,
              height: height - pane.y + 12,
            },
          }
        : box
          ? {
              clip: {
                x: 0,
                width,
                y: Math.max(0, box.y - 20),
                height: Math.min(
                  height - Math.max(0, box.y - 20),
                  box.height + 40,
                ),
              },
            }
          : {},
    );
    fs.writeFileSync(`${file}.webp`, await webp(png));
    console.log(`${id}-${name}.webp`);
  } catch (error) {
    await page.screenshot({ path: path.join(out, `failed-${id}-${name}.png`) });
    failed.push(`${id}-${name}: ${error.message.split("\n")[0]}`);
  }
  await page.close();
}

const { CHROMIUM } = process.env;
const browser = CHROMIUM?.startsWith("http")
  ? await chromium.connectOverCDP(CHROMIUM)
  : await chromium.launch({
      headless: true,
      executablePath: CHROMIUM,
      // Never the keyring or the Keychain of this desktop.
      args: ["--password-store=basic", "--use-mock-keychain"],
    });
// The price list of the supplier changes between two visits.
await new Promise((resolve, reject) => {
  http
    .request(
      {
        host: "127.0.0.1",
        port: SITES,
        path: "/__state",
        method: "POST",
        headers: { host: "supplier.localhost" },
      },
      (answer) => {
        answer.resume().on("end", resolve);
      },
    )
    .on("error", reject)
    .end(JSON.stringify({ set: { day: 2 } }));
});
const press = await browser.newPage();
/** A PNG as WebP. The browser does it, so no other program is necessary. */
const webp = async (png) => {
  const data = await press.evaluate(async (source) => {
    const image = new Image();
    image.src = `data:image/png;base64,${source}`;
    await image.decode();
    const canvas = document.createElement("canvas");
    canvas.width = image.naturalWidth;
    canvas.height = image.naturalHeight;
    canvas.getContext("2d").drawImage(image, 0, 0);
    return canvas.toDataURL("image/webp", 0.9).split(",")[1];
  }, png.toString("base64"));
  return Buffer.from(data, "base64");
};
fs.mkdirSync(out, { recursive: true });
const jobs = Object.entries(GUIDES)
  .filter(([id]) => !only || only.split(",").includes(id))
  .flatMap(([id, guide]) => {
    const run =
      guide.sample ??
      JSON.parse(
        fs.readFileSync(
          path.join(site, "src/data/template-runs", `${guide.run}.json`),
          "utf8",
        ),
      );
    if (guide.columns?.every((column) => typeof column === "string")) {
      // The names a reader sees, in the order of the recording.
      guide.columns = guide.columns.map((name, n) => ({
        name,
        type: run.columns[n].type,
        from: run.columns[n].name,
      }));
    }
    return guide.views.map((view) => ({ id, guide, run, view }));
  });
const failed = [];
const screens = Object.entries(SCREENS)
  .filter(([id]) => !only || only.split(",").includes(id))
  .flatMap(([id, views]) =>
    Object.entries(views)
      .filter(([name]) => !one || one.split(",").includes(name))
      .map(([name, view]) => [id, name, view]),
  );
async function take({ id, guide, run, view }) {
  const { name = view.view, at, height, waits = false, skip = 0 } = view;
  const save = (bytes) => {
    fs.writeFileSync(path.join(out, `${id}-${name}.webp`), bytes);
    console.log(`${id}-${name}.webp`);
  };
  if (view.view === "page") {
    const large = PAGE / WIDTH;
    save(
      await sitePage(
        guide.site(view.of, view.at),
        [PAGE, Math.round(height * large)],
        2 / large,
      ),
    );
    return;
  }
  const before = ["ask", "template", "select"].includes(view.view);
  const time = before ? undefined : (at ?? run.seconds);
  const pages = {};
  if (view.view === "watch") {
    await Promise.all(
      run.profiles.map(async ({ label }, n) => {
        const last = run.steps.findLast(
          (step) => isOf(label)(step) && step.t <= at,
        );
        if (!last) return;
        pages[uid("a", n)] = await pageIn(guide.site(label, at));
      }),
    );
  }
  // The grid has the whole window, the pages of the agent only their pane.
  const whole = view.view === "select";
  const prompt = view.view === "repeat" ? textOf(guide) : guide.title;
  const page = await browser.newPage({
    viewport: whole
      ? { width: WIDTH, height }
      : { width: SIDE + WIDTH, height: height + TOP },
    deviceScaleFactor: 2,
  });
  page.setDefaultTimeout(10_000);
  try {
    await page.addInitScript(
      install,
      sceneOf(guide, run, time, waits, prompt, pages),
    );
    await page.goto(url);
    await page.locator("[data-slot=profile-tile]").first().waitFor();
    await page.addStyleTag({
      content: ".demo-lights,.demo-notice{display:none}",
    });
    await VIEWS[view.view](page, guide, run);
    await page.mouse.move(2, height + TOP - 2);
    await page.waitForTimeout(1500);
    const png = await page.screenshot({
      // `skip` leaves out the top of the pane, with the time and the credits.
      ...(whole
        ? {}
        : {
            clip: {
              x: SIDE,
              y: TOP + skip,
              width: WIDTH,
              height: height - skip,
            },
          }),
    });
    save(await webp(png));
  } catch (error) {
    await page.screenshot({ path: path.join(out, `failed-${id}-${name}.png`) });
    failed.push(`${id}-${name}: ${error.message.split("\n")[0]}`);
  }
  await page.close();
}
await Promise.all(
  Array.from({ length: 6 }, async () => {
    for (let job = jobs.shift(); job; job = jobs.shift()) await take(job);
    for (let job = screens.shift(); job; job = screens.shift()) {
      await screen(...job);
    }
  }),
);
await browser.close();
server.close();
sites.removeAllListeners("exit");
sites.kill();
if (failed.length) console.error(failed.join("\n"));
// A browser on another computer keeps its connection.
process.exit(failed.length ? 1 : 0);
