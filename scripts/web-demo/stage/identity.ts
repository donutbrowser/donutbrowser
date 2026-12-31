import { el } from "./dom";
import { MARKS } from "./who";

export interface Identity {
  flag: string;
  city: string;
  timezone: string;
  os: keyof typeof MARKS;
  system: string;
  gpu: string;
}

const SVG = "http://www.w3.org/2000/svg";
function markOf(os: Identity["os"]): SVGSVGElement {
  const svg = document.createElementNS(SVG, "svg");
  svg.setAttribute("viewBox", MARKS[os].box);
  svg.setAttribute("aria-hidden", "true");
  const path = document.createElementNS(SVG, "path");
  path.setAttribute("d", MARKS[os].path);
  svg.append(path);
  return svg;
}

/** What a website sees in a profile, as large as the window allows. */
export function identityPage(who: Identity, sitesSee: string): HTMLElement {
  const flag = el("img", "id-flag");
  flag.src = who.flag;
  flag.alt = "";
  const time = new Date().toLocaleTimeString("en-GB", {
    timeZone: who.timezone,
    hour: "2-digit",
    minute: "2-digit",
  });
  return el(
    "div",
    "id",
    el("p", "id-sees", sitesSee),
    el("div", "id-place", flag, el("p", "id-city", who.city)),
    el("p", "id-time", time),
    el(
      "div",
      "id-device",
      el("p", "id-system", markOf(who.os), who.system),
      el("p", "id-gpu", who.gpu),
    ),
  );
}
