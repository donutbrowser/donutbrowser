/** Gives the cut pictures the colors of the theme. */

import type { Rgb, StackColors } from "./colors";
import brightDay from "./rings/bright-day.webp";
import brightNight from "./rings/bright-night.webp";
import deepDay from "./rings/deep-day.webp";
import deepNight from "./rings/deep-night.webp";

export interface Sheets {
  bright: HTMLCanvasElement;
  deep: HTMLCanvasElement;
}

const luma = ([r, g, b]: Rgb): number => 0.3 * r + 0.59 * g + 0.11 * b;
const chroma = (color: Rgb): number => Math.max(...color) - Math.min(...color);
/** Lamp light has a little less blue where it is bright. A theme with colors has its own light. */
const LAMP = { night: [1, 0.975, 0.93], day: [1, 0.988, 0.965] } as const;

/** The 256 steps from the background of the page to its text. */
function steps({ paper, ink }: StackColors, night: boolean): Uint8ClampedArray {
  const warm = chroma(paper) < 0.03 && chroma(ink) < 0.03;
  const lamp = LAMP[night ? "night" : "day"];
  const table = new Uint8ClampedArray(256 * 3);
  for (let i = 0; i < 256; i += 1) {
    const share = i / 255;
    const light = night ? share : 1 - share;
    for (const c of [0, 1, 2] as const) {
      const color = paper[c] + (ink[c] - paper[c]) * share;
      table[i * 3 + c] = 255 * color * (warm ? 1 + (lamp[c] - 1) * light : 1);
    }
  }
  return table;
}

async function tinted(
  address: string,
  table: Uint8ClampedArray,
): Promise<HTMLCanvasElement> {
  const image = new Image();
  image.src = address;
  await image.decode();
  const canvas = document.createElement("canvas");
  canvas.width = image.naturalWidth;
  canvas.height = image.naturalHeight;
  const pen = canvas.getContext("2d", { willReadFrequently: true });
  if (!pen) throw new Error("The web view has no canvas for the rings");
  pen.drawImage(image, 0, 0);
  const picture = pen.getImageData(0, 0, canvas.width, canvas.height);
  const { data } = picture;
  for (let i = 0; i < data.length; i += 4) {
    const from = (data[i] ?? 0) * 3;
    data[i] = table[from] ?? 0;
    data[i + 1] = table[from + 1] ?? 0;
    data[i + 2] = table[from + 2] ?? 0;
  }
  pen.putImageData(picture, 0, 0);
  return canvas;
}

export async function tintSheets(colors: StackColors): Promise<Sheets> {
  const night = luma(colors.paper) < luma(colors.ink);
  const table = steps(colors, night);
  const [bright, deep] = await Promise.all([
    tinted(night ? brightNight : brightDay, table),
    tinted(night ? deepNight : deepDay, table),
  ]);
  return { bright, deep };
}
