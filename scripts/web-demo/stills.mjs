// Pictures of the web demo for the website, in every language of the website:
// its first view, the play over it, and the panels that connect the account.
//   node scripts/web-demo/stills.mjs <built demo> <folder for the pictures> [languages] [views]
// `--connect=<address> --port=<port>` uses a Chrome that runs elsewhere and
// reaches this computer at that port. The view `inbox` makes the pictures in
// `shops/`: give that folder and one language.
import { execFileSync } from "node:child_process";
import fs from "node:fs";
import os from "node:os";
import path from "node:path";
import {
  browser,
  close,
  names,
  openAround,
  openPhone,
  url,
} from "./around.mjs";

const [, out, only, views] = names;
const LANGUAGES = only?.split(",") ?? [
  "en",
  "es",
  "fr",
  "ja",
  "ko",
  "pt",
  "ru",
  "vi",
  "zh",
];

const go = (page, anchor) =>
  page.locator(`[data-tip-anchor="${anchor}"]`).click();
/** `run` brings the app to the view, and answers the part to take. */
const VIEWS = {
  start: { wide: [1216, 760], run: async () => {} },
  // Where a person turns on remote control, and where the code of the account
  // page goes. The chats page of the website shows them.
  remote: {
    wide: [640, 520],
    async run(page) {
      const panel = await remotePanel(page, "[role=tabpanel] section");
      return panel.boundingBox();
    },
  },
  code: {
    wide: [640, 620],
    async run(page) {
      const panel = await remotePanel(page, "[data-slot=access]");
      await panel.locator("[data-slot=access-enter]").click();
      await panel.locator("[data-slot=access-code]").waitFor();
      await page.waitForTimeout(700);
      return panel.boundingBox();
    },
  },
};

/** A panel on the tab of remote control. */
async function remotePanel(page, selector) {
  await go(page, "rail-integrations");
  await page.getByText(/MCP/).first().click();
  const panel = page.locator(selector).first();
  await panel.waitFor();
  await panel.evaluate((node) => {
    node.scrollIntoView({ block: "start" });
  });
  return panel;
}

/** The size of the app on the website, and how far the picture goes over it. */
const APP = { width: 1216, height: 760 };
const OVER = { x: 84, top: 46, bottom: 24 };
/**
 * Waits until the agent has written so many letters in each window in front, and
 * holds the play there. So the picture is the same moment in each language.
 * Zero: that window may do anything.
 */
async function holdAtWork(page, letters) {
  await page.waitForFunction(
    (least) => {
      const hosts = [...document.querySelectorAll("#area > div, #phone > div")];
      const fields = hosts.flatMap((host) => [
        ...(host.shadowRoot?.querySelectorAll(
          ".wf:not([data-depth]) .sh-field, [data-depth='0'] .sh-field",
        ) ?? []),
      ]);
      const writes =
        fields.length === least.length &&
        fields.every(
          (field, n) =>
            least[n] === 0 ||
            ("typing" in field.dataset &&
              [...(field.textContent ?? "")].length >= least[n]),
        );
      if (writes) window.held.hold();
      return writes;
    },
    letters,
    { polling: "raf", timeout: 30_000 },
  );
  await page.waitForTimeout(500);
}

const SHARE = `#area{left:48px;top:196px;width:1104px;height:690px}
h1{position:absolute;left:48px;top:40px;margin:0;color:#fff;font:500 66px/1.08 Geist;letter-spacing:-.03em}
body::after{content:"";position:absolute;right:48px;top:46px;width:84px;height:84px;background:center/contain no-repeat url(LOGO)}`;

/** The app in its frame, before the play. */
async function takeApp(page, language) {
  await openAround(page, language);
  await page.waitForTimeout(1500);
}

/** The windows at work over the app. */
async function takeWork(page, language, style = "") {
  await openAround(page, language, { style });
  await page.evaluate(() => {
    void window.held.play(
      document.querySelector("iframe").contentWindow.donutDemo,
    );
  });
  await holdAtWork(page, [0, 24, 3]);
}

async function takePhone(page, language, works) {
  await openPhone(page, language);
  if (!works) {
    await page.waitForTimeout(400);
    return;
  }
  await page.evaluate(() => {
    void window.held.play();
  });
  await holdAtWork(page, [26]);
}

/** The size, the scale, the part and the moment of the pictures of the play. */
const PLAY = {
  work: {
    size: [1440, 1300],
    scale: 2,
    clip: {
      x: 112 - OVER.x,
      y: 200 - OVER.top,
      width: APP.width + OVER.x * 2,
      height: APP.height + OVER.top + OVER.bottom,
    },
    take: (page, language) => takeWork(page, language),
  },
  "start-tall": {
    size: [390, 600],
    scale: 3,
    clip: { x: 8, y: 60, width: 374, height: 460 },
    take: (page, language) => takePhone(page, language, false),
  },
  "work-tall": {
    size: [390, 600],
    scale: 3,
    clip: { x: 8, y: 60, width: 374, height: 460 },
    take: (page, language) => takePhone(page, language, true),
  },
  // The image of a link to the website. The headline is that of the home page.
  share: {
    png: true,
    size: [1200, 664],
    scale: 2,
    clip: { x: 0, y: 0, width: 1200, height: 630 },
    take: async (page, language) => {
      await takeWork(page, language, SHARE);
      await page.evaluate(() => {
        const title = document.body.appendChild(document.createElement("h1"));
        title.innerHTML = "The most private agentic<br>anti-detect browser";
      });
    },
  },
  // The two pictures for software centers.
  "store-profiles": {
    png: true,
    size: [1440, 1100],
    scale: 1.6,
    clip: { x: 96, y: 184, width: 1248, height: 792 },
    take: (page, language) => takeApp(page, language),
  },
  "store-agent": {
    png: true,
    size: [1440, 1300],
    scale: 1.6,
    clip: {
      x: 112 - OVER.x,
      y: 200 - OVER.top,
      width: APP.width + OVER.x * 2,
      height: APP.height + OVER.top + OVER.bottom,
    },
    take: (page, language) => takeWork(page, language),
  },
};
const work = fs.mkdtempSync(path.join(os.tmpdir(), "web-demo-"));
fs.mkdirSync(out, { recursive: true });
const wanted = views?.split(",") ?? [
  ...Object.keys(VIEWS),
  ...Object.keys(PLAY),
];
const jobs = LANGUAGES.flatMap((language) =>
  wanted.map((name) => ({ language, name })),
);
function save(png, name) {
  const file = path.join(out, `${name}.webp`);
  execFileSync("cwebp", ["-quiet", "-q", "88", "-m", "6", png, "-o", file]);
}
/** The messages of each shop. */
const INBOX = { tidewear: 3, nordlicht: 2, osaka: 2 };
async function takeInbox() {
  const page = await browser.newPage({
    viewport: { width: 474, height: 354 },
    deviceScaleFactor: 1.35,
  });
  for (const [key, count] of Object.entries(INBOX)) {
    for (let index = 0; index < count; index += 1) {
      for (const step of ["open", "type", "sent"]) {
        await page.goto(url.replace("index.html", "around.html"));
        await page.evaluate(
          async (picture) => {
            const { inboxAfter } = await import(
              new URL("stage.js", location.href).href
            );
            inboxAfter(document.body, ...picture);
          },
          [key, step, index],
        );
        await page.waitForTimeout(400);
        const name = `${key}-inbox-${index}-${step}`;
        const png = path.join(work, `${name}.png`);
        await page.screenshot({ path: png });
        save(png, name);
      }
    }
  }
  await page.close();
}
async function takePlay({ language, name }) {
  const { size, scale, clip, take: run, png: asPng } = PLAY[name];
  const page = await browser.newPage({
    viewport: { width: size[0], height: size[1] },
    deviceScaleFactor: scale,
  });
  await run(page, language);
  const png = path.join(asPng ? out : work, `${name}-${language}.png`);
  await page.screenshot({ path: png, clip });
  await page.close();
  if (!asPng) save(png, `${name}-${language}`);
}
async function take({ language, name }) {
  if (name === "inbox") {
    await takeInbox();
    return;
  }
  if (PLAY[name]) {
    await takePlay({ language, name });
    return;
  }
  const view = VIEWS[name];
  const [width, height] = view.wide;
  const page = await browser.newPage({
    viewport: { width, height },
    deviceScaleFactor: 2,
  });
  await page.goto(`${url}?lang=${language}`);
  await page.locator("[data-slot=profile-tile]").first().waitFor();
  // The open profiles get their first pictures.
  await page.waitForTimeout(1600);
  page.setDefaultTimeout(8000);
  const clip = await view.run(page);
  await page.mouse.move(2, height - 2);
  await page.waitForTimeout(700);
  const file = `${name}-${language}`;
  const png = path.join(work, `${file}.png`);
  await page.screenshot({ path: png, ...(clip ? { clip } : {}) });
  await page.close();
  save(png, file);
}
await Promise.all(
  Array.from({ length: 6 }, async () => {
    for (let job = jobs.shift(); job; job = jobs.shift()) await take(job);
  }),
);
await close();
fs.rmSync(work, { recursive: true });
