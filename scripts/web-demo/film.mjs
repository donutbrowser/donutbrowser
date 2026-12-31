// Films of the play: for the website, for the README and for posts.
//   node scripts/web-demo/film.mjs <built demo> <folder> [films]
// `--connect=<address> --port=<port>` as in stills.mjs. The page runs ten times
// slower than its clock says, so that each frame of the film is a sharp picture.
import { execFileSync } from "node:child_process";
import fs from "node:fs";
import os from "node:os";
import path from "node:path";
import { browser, close, names, openAround, openPhone } from "./around.mjs";

const [, out, only] = names;
const SLOW = 10;
const FPS = 30;

/** Runs in each frame of the page before its scripts: `__slow(n)` makes its time n times slower. */
function slowClock() {
  const real = performance.now.bind(performance);
  const start = Date.now() - real();
  const RealDate = Date;
  let rate = 1;
  let from = real();
  let base = from;
  const now = () => base + (real() - from) / rate;
  performance.now = now;
  window.Date = class extends RealDate {
    constructor(...given) {
      super(...(given.length ? given : [start + now()]));
    }
    static now() {
      return Math.round(start + now());
    }
  };
  const { requestAnimationFrame: frame, setTimeout: later } = window;
  const { setInterval: every } = window;
  window.requestAnimationFrame = (run) => frame(() => run(now()));
  window.setTimeout = (run, ms = 0, ...rest) => later(run, ms * rate, ...rest);
  window.setInterval = (run, ms = 0, ...rest) => every(run, ms * rate, ...rest);
  window.__slow = (next) => {
    base = now();
    from = real();
    rate = next;
  };
}

const play = (page) =>
  page.evaluate(() => {
    const app = document.querySelector("iframe")?.contentWindow.donutDemo;
    window.held.play(app).then(() => {
      window.over = performance.now();
    });
  });

/** The last words of a film for posts. They come over the darkened play. */
const END = `#end{position:absolute;inset:0;z-index:9;display:grid;place-content:center;justify-items:center;gap:36px;background:#070707;color:#fff;
font:500 var(--words)/1.08 Geist;letter-spacing:-.03em;text-align:center;opacity:0;transition:opacity 420ms ease}
#end.on{opacity:1}#end i{width:var(--mark);height:var(--mark);background:center/contain no-repeat url(LOGO)}
#end small{color:#a0a0a0;font:400 calc(var(--words)*.36)/1.2 Geist;letter-spacing:-.01em}`;
const addEnd = (page) =>
  page.evaluate(() => {
    const end = document.body.appendChild(document.createElement("div"));
    end.id = "end";
    end.innerHTML =
      "<i></i>The most private agentic<br>anti-detect browser<small>donutbrowser.com</small>";
  });
const showEnd = (page) =>
  page.evaluate(() => document.querySelector("#end").classList.add("on"));

const phoneAt = (left, top) =>
  `#phone{left:${left}px;top:${top}px}body{height:100vh}`;
const appAt = (left, top) =>
  `#area{left:${left}px;top:${top}px}body{height:100vh}`;
const LIGHT =
  "body{background:#fff!important}#area{box-shadow:0 0 0 1px #e4e4e4,0 0 0 8px #f4f4f4,0 0 0 9px #e4e4e4!important}";

const LIGHT_STAGE = `.dim{border-radius:14px}.dim[data-on]{opacity:.2}
.wf-shade{box-shadow:0 2px 6px rgb(0 0 0/.2),0 16px 32px rgb(0 0 0/.18),0 40px 80px -10px rgb(0 0 0/.3)}`;

/**
 * The takes. `after` is how long the last picture stands when the play is over,
 * `end` shows the last words so long after it.
 */
const TAKES = {
  wide: {
    size: [1440, 900],
    scale: 10 / 9,
    open: (page) => openAround(page, "en", { style: appAt(112, 58) }),
    after: 1400,
  },
  light: {
    size: [1440, 900],
    scale: 10 / 9,
    open: async (page) => {
      await openAround(page, "en", {
        style: appAt(112, 58) + LIGHT,
        theme: "light",
      });
      // The stage is made for a dark page.
      await page.evaluate((css) => {
        const root = document.querySelector("#area > div").shadowRoot;
        root.appendChild(document.createElement("style")).textContent = css;
      }, LIGHT_STAGE);
    },
    after: 1400,
  },
  tall: {
    size: [374, 467.5],
    scale: 1080 / 374,
    open: (page) => openPhone(page, "en", phoneAt(16, 4)),
    after: 1200,
  },
  "post-wide": {
    size: [1536, 864],
    scale: 1.25,
    open: async (page) => {
      await openAround(page, "en", {
        style: `${appAt(160, 52)}:root{--words:92px;--mark:112px}${END}`,
      });
      await addEnd(page);
    },
    after: 3900,
    end: 1900,
  },
  "post-tall": {
    size: [374, 665],
    scale: 1080 / 374,
    open: async (page) => {
      await openPhone(
        page,
        "en",
        `${phoneAt(16, 102)}:root{--words:28px;--mark:60px}${END}`,
      );
      await addEnd(page);
    },
    after: 3400,
    end: 1400,
  },
};

/** What is cut from which take: seconds from the start, a part of the picture, a size. */
const CUTS = {
  "ai-agent-wide": { take: "wide", size: "1600:1000", video: true },
  "ai-agent-tall": { take: "tall", size: "1080:1350", video: true },
  "ai-agent-card": { take: "wide", size: "800:500", video: true, work: true },
  "play-dark": { take: "wide", size: "864:540" },
  "play-light": { take: "light", size: "864:540" },
  "donut-browser-play-1920x1080": {
    take: "post-wide",
    video: true,
    post: true,
  },
  "donut-browser-play-1080x1920": {
    take: "post-tall",
    video: true,
    post: true,
  },
};

const work = fs.mkdtempSync(path.join(os.tmpdir(), "web-demo-film-"));
fs.mkdirSync(out, { recursive: true });

/** Records a take: pictures with the time of the page, and from them one for each frame. */
async function record(name) {
  const { size, scale, open, after, end } = TAKES[name];
  const [width, height] = size;
  const context = await browser.newContext({
    viewport: { width: Math.ceil(width), height: Math.ceil(height) },
    reducedMotion: "no-preference",
  });
  await context.addInitScript(slowClock);
  const page = await context.newPage();
  await open(page);
  await page.waitForTimeout(1800);
  const cdp = await context.newCDPSession(page);
  await cdp.send("Animation.enable");
  await cdp.send("Animation.setPlaybackRate", { playbackRate: 1 / SLOW });
  await page.evaluate((slow) => {
    window.__slow(slow);
    document.querySelector("iframe")?.contentWindow.__slow(slow);
  }, SLOW);
  const folder = path.join(work, name);
  fs.mkdirSync(folder);
  const shots = [];
  const start = await page.evaluate(() => performance.now());
  await play(page);
  let over = null;
  let ended = false;
  for (;;) {
    const at = await page.evaluate(() => [performance.now(), window.over]);
    over = at[1] ?? null;
    if (over !== null && end && !ended && at[0] > over + end) {
      ended = true;
      await showEnd(page);
    }
    if (over !== null && at[0] > over + after) break;
    const { data } = await cdp.send("Page.captureScreenshot", {
      format: "jpeg",
      quality: 96,
      optimizeForSpeed: true,
      clip: { x: 0, y: 0, width, height, scale },
    });
    const file = path.join(folder, `${shots.length}.jpg`);
    fs.writeFileSync(file, Buffer.from(data, "base64"));
    shots.push({ at: at[0] - start, file });
  }
  await context.close();
  const seconds = shots.at(-1).at / 1000;
  const frames = Array.from({ length: Math.floor(seconds * FPS) }, (_, n) => {
    const wanted = (n * 1000) / FPS;
    return shots.reduce((best, one) =>
      Math.abs(one.at - wanted) < Math.abs(best.at - wanted) ? one : best,
    ).file;
  });
  console.log(name, `${seconds.toFixed(1)} s, ${shots.length} pictures`);
  return frames;
}

const ffmpeg = (args) =>
  execFileSync("ffmpeg", ["-v", "error", "-y", ...args], { stdio: "inherit" });

function cut(name, frames) {
  const { size, video, work: card, post } = CUTS[name];
  // The card starts as the windows come out of the app and ends while they write.
  const part = card ? frames.slice(2.75 * FPS, 7.6 * FPS) : frames;
  const folder = path.join(work, name);
  fs.mkdirSync(folder);
  for (const [n, file] of part.entries())
    fs.linkSync(file, path.join(folder, `${String(n).padStart(4, "0")}.jpg`));
  const input = ["-framerate", `${FPS}`, "-i", path.join(folder, "%04d.jpg")];
  const fit = size ? `scale=${size}:flags=lanczos,` : "";
  // By way of RGB: the pictures and the film have other color tables, and black
  // must stay the black of the page around the film.
  const color =
    "format=gbrp,scale=out_color_matrix=bt709:out_range=tv:flags=accurate_rnd+full_chroma_int,format=yuv420p,setparams=color_primaries=bt709:color_trc=bt709:colorspace=bt709";
  const file = (end) => path.join(out, `${name}${end}`);
  if (!video) {
    ffmpeg([
      ...input,
      "-vf",
      `${fit}fps=15`,
      // With less quality the encoder leaves traces of the pictures before.
      ..."-c:v libwebp_anim -q:v 88 -g 30 -compression_level 6 -loop 0".split(
        " ",
      ),
      file(".webp"),
    ]);
    return;
  }
  ffmpeg([
    ...input,
    "-vf",
    fit + color,
    ..."-c:v libx264 -preset veryslow -tune animation -movflags +faststart -an".split(
      " ",
    ),
    "-crf",
    post ? "16" : "26",
    file(".mp4"),
  ]);
  if (post) return;
  ffmpeg([
    ...input,
    "-vf",
    fit + color,
    ..."-c:v libsvtav1 -preset 4 -crf 38 -movflags +faststart -an".split(" "),
    file(".av1.mp4"),
  ]);
  // The first frame stands until the film plays.
  ffmpeg([
    "-i",
    part[0],
    "-vf",
    fit.slice(0, -1),
    ..."-c:v libwebp -q:v 86".split(" "),
    file(".webp"),
  ]);
}

const wanted = only?.split(",") ?? Object.keys(CUTS);
for (const take of new Set(wanted.map((name) => CUTS[name].take))) {
  const frames = await record(take);
  for (const name of wanted) if (CUTS[name].take === take) cut(name, frames);
}
await close();
fs.rmSync(work, { recursive: true });
