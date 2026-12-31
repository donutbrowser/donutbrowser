// Makes the cut pictures of the rings on the account page.
//   node scripts/rings/render.mjs [--connect=<address of a Chrome that runs elsewhere>]
// It needs a Chrome with a graphics card and `cwebp`.
import { execFileSync } from "node:child_process";
import fs from "node:fs";
import os from "node:os";
import path from "node:path";
import { chromium } from "playwright-core";
import {
  GAP,
  HIGHEST,
  pegHeight,
  REST,
  WAIT_GAP,
} from "../../src/components/credits/stack/model.ts";
import * as sheet from "../../src/components/credits/stack/sheet.ts";
import { FRAGMENT, VERTEX } from "./scene.mjs";

const OUT = path.join(
  import.meta.dirname,
  "../../src/components/credits/stack/rings",
);
const connect = process.argv
  .find((one) => one.startsWith("--connect="))
  ?.slice(10);
/** Each picture is drawn so much larger. */
const FINER = 4;

/** All pictures of a sheet: where they go, and what the shader has to know. */
function jobs() {
  const list = [];
  const ring = (cell, more) => {
    for (const front of [false, true]) {
      const set = {
        rod: 0,
        count: 3,
        gap: GAP,
        share: 1,
        turn: 0,
        level: 1,
        ...more,
      };
      list.push({
        cut: sheet.ringCut(cell, front),
        set: {
          what: 1,
          half_: sheet.RING.map((n) => n / 2),
          middle: REST + set.level * set.gap,
          rise: 0,
          front: front ? 1 : 0,
          ...set,
          rod: set.rod || pegHeight(set.count),
        },
      });
    }
  };
  ring(sheet.UNDER_ALL, { count: 5, level: 2 });
  ring(sheet.UNDER_FAR, {
    count: 5,
    level: 2,
    gap: WAIT_GAP,
    rod: pegHeight(5, WAIT_GAP),
  });
  ring(sheet.IN_AIR, { count: 1, level: 0 });
  for (let bite = 1; bite <= sheet.BITES; bite += 1) {
    const share = bite / sheet.BITES;
    const eaten = {
      share: share > 0.99 ? 1 : share,
      turn: 0.55 + share * 2.6,
      count: 4,
    };
    ring(sheet.topOf(bite), { ...eaten, level: 3 });
    ring(sheet.underOf(bite), { ...eaten, level: 2 });
  }
  list.push({
    cut: sheet.ringCut(sheet.FOOT),
    set: {
      what: 2,
      half_: sheet.RING.map((n) => n / 2),
      middle: 0,
      rise: 0,
      front: 0,
      rod: 5,
      count: 0,
      gap: GAP,
      share: 1,
      turn: 0,
      level: 0,
    },
  });
  for (let rings = 0; rings <= HIGHEST; rings += 1)
    list.push({
      cut: sheet.floorCut(rings),
      set: {
        what: 0,
        half_: sheet.FLOOR.map((n) => n / 2),
        middle: 0,
        rise: sheet.FLOOR_DOWN - sheet.FLOOR[1] / 2,
        front: 0,
        rod: pegHeight(rings),
        count: rings,
        gap: GAP,
        share: 1,
        turn: 0,
        level: 0,
      },
    });
  const rod = pegHeight(HIGHEST) + 2;
  list.push({
    cut: sheet.rodCut,
    set: {
      what: 2,
      half_: sheet.ROD.map((n) => n / 2),
      middle: rod,
      rise: sheet.ROD_OVER - sheet.ROD[1] / 2,
      front: 0,
      rod,
      count: 0,
      gap: GAP,
      share: 1,
      turn: 0,
      level: 0,
    },
  });
  return list;
}

const browser = connect
  ? await chromium.connectOverCDP(connect)
  : await chromium.launch({
      channel: "chrome",
      args: ["--password-store=basic"],
    });
const page = await browser.newPage();
const work = fs.mkdtempSync(path.join(os.tmpdir(), "rings-"));
fs.mkdirSync(OUT, { recursive: true });
for (const [tone, deep] of [
  ["bright", 0],
  ["deep", 1],
])
  for (const [light, night] of [
    ["day", 0],
    ["night", 1],
  ]) {
    const url = await page.evaluate(
      ({ jobs: list, size, finer, vertex, fragment, same }) => {
        const canvas = document.createElement("canvas");
        const gl = canvas.getContext("webgl", {
          alpha: true,
          premultipliedAlpha: false,
          antialias: false,
          preserveDrawingBuffer: true,
        });
        const program = gl.createProgram();
        for (const [type, source] of [
          [gl.VERTEX_SHADER, vertex],
          [gl.FRAGMENT_SHADER, fragment],
        ]) {
          const shader = gl.createShader(type);
          gl.shaderSource(shader, source);
          gl.compileShader(shader);
          if (!gl.getShaderParameter(shader, gl.COMPILE_STATUS))
            throw new Error(gl.getShaderInfoLog(shader));
          gl.attachShader(program, shader);
        }
        gl.linkProgram(program);
        gl.useProgram(program);
        gl.bindBuffer(gl.ARRAY_BUFFER, gl.createBuffer());
        gl.bufferData(
          gl.ARRAY_BUFFER,
          new Float32Array([-1, -1, 3, -1, -1, 3]),
          gl.STATIC_DRAW,
        );
        const at = gl.getAttribLocation(program, "at");
        gl.enableVertexAttribArray(at);
        gl.vertexAttribPointer(at, 2, gl.FLOAT, false, 0, 0);
        const out = document.createElement("canvas");
        out.width = size.width;
        out.height = size.height;
        const pen = out.getContext("2d");
        for (const {
          cut: [x, y, w, h],
          set,
        } of list) {
          const [W, H] = [w * finer, h * finer];
          canvas.width = W;
          canvas.height = H;
          gl.viewport(0, 0, W, H);
          for (const [name, value] of Object.entries({ ...set, ...same })) {
            const place = gl.getUniformLocation(program, name);
            if (Array.isArray(value))
              gl[`uniform${value.length}fv`](place, value);
            else gl.uniform1f(place, value);
          }
          gl.drawArrays(gl.TRIANGLES, 0, 3);
          const raw = new Uint8Array(W * H * 4);
          gl.readPixels(0, 0, W, H, gl.RGBA, gl.UNSIGNED_BYTE, raw);
          const made = pen.createImageData(w, h);
          for (let j = 0; j < h; j += 1)
            for (let i = 0; i < w; i += 1) {
              let [ink, cover] = [0, 0];
              for (let k = 0; k < finer * finer; k += 1) {
                const from =
                  ((H - 1 - (j * finer + Math.floor(k / finer))) * W +
                    i * finer +
                    (k % finer)) *
                  4;
                ink += raw[from] * raw[from + 3];
                cover += raw[from + 3];
              }
              const to = (j * w + i) * 4;
              made.data[to] =
                made.data[to + 1] =
                made.data[to + 2] =
                  cover ? ink / cover : 0;
              made.data[to + 3] = cover / (finer * finer);
            }
          pen.putImageData(made, x, y);
        }
        return out.toDataURL("image/png");
      },
      {
        jobs: jobs(),
        size: sheet.SHEET,
        finer: FINER,
        vertex: VERTEX,
        fragment: FRAGMENT,
        same: { lamp: [-4.6, 8.6, 5.8], down: sheet.DOWN, tone: deep, night },
      },
    );
    const png = path.join(work, `${tone}-${light}.png`);
    fs.writeFileSync(png, Buffer.from(url.split(",")[1], "base64"));
    const webp = path.join(OUT, `${tone}-${light}.webp`);
    execFileSync("cwebp", [
      "-quiet",
      "-q",
      "88",
      "-alpha_q",
      "90",
      "-m",
      "6",
      "-exact",
      png,
      "-o",
      webp,
    ]);
    console.log(
      path.basename(webp),
      sheet.SHEET.width,
      sheet.SHEET.height,
      fs.statSync(webp).size,
    );
  }
fs.rmSync(work, { recursive: true });
await page.close();
if (!connect) await browser.close();
process.exit(0);
