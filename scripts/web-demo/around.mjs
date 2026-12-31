/** What the pictures and the films share: the built demo on an address, a browser, and a page like that of the website. */
import fs from "node:fs";
import http from "node:http";
import path from "node:path";
import { chromium } from "playwright-core";

const args = process.argv.slice(2);
export const flag = (name) =>
  args.find((one) => one.startsWith(`--${name}=`))?.slice(name.length + 3);
/** The arguments without a flag. The first one is the folder with the built demo. */
export const names = args.filter((one) => !one.startsWith("--"));
const [demo] = names;
/** A page like that of the website: the app in a frame, and the windows over it. */
const AROUND = `<!doctype html><meta charset="utf8"><style>
@font-face{font-family:Geist;font-weight:100 900;src:url(around.woff2)}
html{overflow:hidden}body{margin:0;background:#070707;height:1500px}
#area{position:absolute;left:112px;top:200px;width:1216px;height:760px;border-radius:14px;
box-shadow:0 0 0 1px #1f1f1f,0 0 0 8px #0d0d0d,0 0 0 9px #1c1c1c,0 40px 112px 16px rgb(255 255 255/.055)}
#area iframe{border:0;width:100%;height:100%;border-radius:14px}
#phone{position:absolute;left:24px;top:60px;width:342px;height:460px}</style>`;

/** The app's own font, whose built name has a hash in it. */
const fontFile = () =>
  path.join(
    demo,
    "assets",
    fs
      .readdirSync(path.join(demo, "assets"))
      .find((name) => /^Geist-Variable.*woff2$/.test(name)),
  );

const TYPES = {
  html: "text/html",
  js: "text/javascript",
  css: "text/css",
  svg: "image/svg+xml",
  webp: "image/webp",
  woff2: "font/woff2",
};
const server = http.createServer((request, answer) => {
  if (request.url.startsWith("/around.html")) {
    answer.writeHead(200, { "Content-Type": "text/html" });
    answer.end(AROUND);
    return;
  }
  const { pathname } = new URL(request.url, "http://x");
  const file =
    pathname === "/around.woff2" ? fontFile() : path.join(demo, pathname);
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
  server.listen(Number(flag("port") ?? 0), "localhost", resolve);
});
export const url = `http://localhost:${server.address().port}/index.html`;
/** The mark of the app. */
const LOGO = `data:image/png;base64,${fs
  .readFileSync(path.join(import.meta.dirname, "../../assets/logo.png"))
  .toString("base64")}`;
async function dress(page, style) {
  if (!style) return;
  await page.addStyleTag({ content: style.replaceAll("LOGO", LOGO) });
}

/** The app in a frame with the stage over it. It waits for `window.held.play(app)`. */
export async function openAround(
  page,
  language,
  { style = "", theme = "dark" } = {},
) {
  await page.goto(`${url.replace("index.html", "around.html")}?${language}`);
  await dress(page, style);
  await page.evaluate(
    async ([lang, look]) => {
      const area = document.body.appendChild(document.createElement("div"));
      area.id = "area";
      const frame = area.appendChild(document.createElement("iframe"));
      const ready = new Promise((resolve) => {
        addEventListener("message", ({ data, origin }) => {
          if (origin === location.origin && data?.donutDemo === "ready")
            resolve();
        });
      });
      frame.src = `index.html?lang=${lang}&theme=${look}`;
      await ready;
      const { Stage } = await import(new URL("stage.js", location.href).href);
      const stage = new Stage(area);
      frame.contentWindow.donutStage = stage;
      window.held = stage;
    },
    [language, theme],
  );
}

/** The play of a phone. It waits for `window.held.play()`. */
export async function openPhone(page, language, style = "") {
  await page.goto(`${url.replace("index.html", "around.html")}?${language}`);
  await dress(page, style);
  await page.evaluate(async (lang) => {
    const area = document.body.appendChild(document.createElement("div"));
    area.id = "phone";
    const { phonePlay } = await import(new URL("stage.js", location.href).href);
    window.held = phonePlay(area, lang);
  }, language);
}
const connect = flag("connect");
export const browser = connect
  ? await chromium.connectOverCDP(connect)
  : await chromium.launch({
      channel: "chrome",
      headless: true,
      // Never the keyring or the Keychain of this desktop.
      args: ["--password-store=basic", "--use-mock-keychain"],
    });

export async function close() {
  await browser.close();
  server.close();
}
