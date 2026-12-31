/** What the website loads beside the frame with the app. */
import { wordsOf } from "../words";
import { Inbox, type Step } from "./inbox";
import { PhonePlay } from "./phone";
import { SHOPS } from "./shops";
import { Stage } from "./stage";
import css from "./stage.css?inline";

export { Stage };

/** The play for a phone, in the language of the page. */
export function phonePlay(area: HTMLElement, language: string): PhonePlay {
  const { sitesSee, messages } = wordsOf(language);
  return new PhonePlay(area, {
    sitesSee,
    task: messages.task,
    result: messages.result,
  });
}

export const replayLabel = (language: string): string =>
  wordsOf(language).replay;

/** A window with an inbox after a step. The pictures in the app's tiles are made of it. */
export function inboxAfter(
  area: HTMLElement,
  key: string,
  step: Step,
  index: number,
): void {
  const shop = SHOPS.find((one) => one.key === key);
  if (!shop) return;
  const host = document.createElement("div");
  const style = document.createElement("style");
  style.textContent = css;
  const inbox = new Inbox(shop);
  inbox.page.style.cssText = "position:absolute;inset:0";
  host.attachShadow({ mode: "open" }).append(style, inbox.page);
  area.append(host);
  inbox.after(step, index);
}

// The website loads this file with a script tag.
Object.assign(window, { donutStages: { Stage, phonePlay, replayLabel } });
