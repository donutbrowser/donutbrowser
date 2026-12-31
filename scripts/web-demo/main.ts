/**
 * The app itself in a web page, with sample data in place of its backend. The
 * website shows it in a frame. Build it with `pnpm web-demo`.
 */

import type { RunSettings } from "@/components/agent-tasks/parts";
import type { AgentColumn } from "@/lib/agent-tasks";
import { endStart, installBridge, whenUnavailable } from "./bridge";
import { installRest, rest } from "./rest";
import "./demo.css";
import type { DemoApp, Stage } from "./stage/stage";

installBridge();
installRest();
window.donutRest = rest;
window.__CLIP_DEMO__ = {
  agentPlan: true,
  theme: new URLSearchParams(location.search).get("theme") ?? "dark",
};

declare global {
  interface Window {
    /** What the windows over the app need from it. */
    donutDemo?: DemoApp;
    /** The columns with which the task box starts. */
    donutColumns?: () => AgentColumn[];
    /** What of its settings is not the default. */
    donutSettings?: () => Partial<RunSettings>;
    /** Stops everything in the app while nobody sees it. */
    donutRest?: (on: boolean) => void;
    /** The windows over the app. The page around it sets this. */
    donutStage?: Stage;
  }
}

const say = (type: "ready" | "download") => {
  parent.postMessage({ donutDemo: type }, location.origin);
};

const pause = (ms: number) =>
  new Promise<void>((resolve) => {
    window.setTimeout(resolve, ms);
  });

/** The flags are backgrounds, which no event tells about. */
async function flagsLoaded(): Promise<void> {
  const flags = [...document.querySelectorAll(".fi")].map(
    (flag) =>
      /url\("([^"]+)"\)/.exec(getComputedStyle(flag).backgroundImage)?.[1],
  );
  await Promise.all(
    [...new Set(flags)].map(async (url) => {
      if (!url) return;
      const image = new Image();
      image.src = url;
      await image.decode().catch(() => undefined);
    }),
  );
}

async function start(): Promise<void> {
  // The sample data asks for the bridge, and the app asks for both.
  // @ts-expect-error a script without exports
  await import("../clips/demo-data.js");
  const [
    { appHandlers, running },
    { agentHandlers, agentPage, addRoutines },
    { liveHandlers, watchProfiles, firstPictures },
    { words, language },
    i18n,
  ] = await Promise.all([
    import("./handlers"),
    import("./agent"),
    import("./live-pictures"),
    import("./words"),
    import("@/i18n"),
  ]);
  Object.assign(window.__HANDLERS__, appHandlers, agentHandlers, liveHandlers);
  watchProfiles((id) => running.has(id), agentPage);
  await i18n.default.changeLanguage(language);
  addRoutines();
  window.__HANDLERS__.list_profile_statuses = () =>
    (
      [
        ["st-active", "active", "#22c55e"],
        ["st-warm", "warming", "#f59e0b"],
        ["st-review", "review", "#3b82f6"],
      ] as const
    ).map(([id, key, color], order) => ({
      id,
      name: i18n.default.t(`profileStatuses.starter.${key}`),
      color,
      order,
      created_at: 0,
      updated_at: 0,
    }));
  const settings = window.__HANDLERS__.get_app_settings as () => object;
  window.__HANDLERS__.get_app_settings = () => ({ ...settings(), language });

  let notice: HTMLElement | null = null;
  whenUnavailable(() => {
    notice?.remove();
    notice = document.createElement("div");
    notice.className = "demo-notice";
    notice.setAttribute("role", "status");
    const get = document.createElement("button");
    get.type = "button";
    get.textContent = i18n.default.t("common.buttons.download");
    get.addEventListener("click", () => {
      say("download");
    });
    notice.append(words.unavailable, get);
    document.body.append(notice);
    const shown = notice;
    window.setTimeout(() => {
      shown.remove();
    }, 5000);
  });

  // The app takes a new picture of each window every 3 s. The demo shows
  // minutes of work in seconds, so its pictures come faster.
  const { setTimeout: later } = window;
  window.setTimeout = ((run: TimerHandler, ms?: number, ...rest: unknown[]) =>
    later(run, ms === 3000 ? 400 : ms, ...rest)) as typeof window.setTimeout;

  if (parent === window) {
    const { Stage } = await import("./stage/stage");
    window.donutStage = new Stage(document.body);
  }
  addEventListener(
    "pointerdown",
    (event) => {
      if (event.isTrusted) window.donutStage?.takeOver();
    },
    true,
  );

  await import("@/main");
  const lights = document.createElement("div");
  lights.className = "demo-lights";
  lights.innerHTML = "<i></i><i></i><i></i>";
  document.body.append(lights);
  passWheel();
  while (!document.querySelector("[data-slot=profile-tile]")) {
    await pause(50);
  }
  // The still picture of the website goes when nothing is missing behind it:
  // the live pictures are drawn and the flags are loaded.
  await Promise.race([firstPictures, pause(2500)]);
  await flagsLoaded();
  await pause(150);
  const [
    { giveTask },
    { columnsOfPlay, settingsOfPlay, takeLead, ledStep, ledDone, ledStopped },
  ] = await Promise.all([import("./tour"), import("./agent")]);
  window.donutColumns = columnsOfPlay;
  window.donutSettings = settingsOfPlay;
  window.donutDemo = {
    giveTask: (clock) => {
      takeLead();
      return giveTask(clock);
    },
    sitesSee: words.sitesSee,
    closeLabel: i18n.default.t("common.buttons.close"),
    step: ledStep,
    done: ledDone,
    stopped: ledStopped,
  };
  endStart();
  say("ready");
}

/**
 * The page around the demo scrolls on until the visitor presses in the demo.
 * From then on its lists scroll, until the pointer leaves.
 */
function passWheel(): void {
  let live = false;
  addEventListener("pointerdown", () => {
    live = true;
  });
  document.documentElement.addEventListener("pointerleave", () => {
    live = false;
  });
  addEventListener(
    "wheel",
    (event) => {
      if (live || parent === window || event.ctrlKey) return;
      event.preventDefault();
      event.stopImmediatePropagation();
      const goesOn = parent.dispatchEvent(
        new WheelEvent("wheel", {
          deltaX: event.deltaX,
          deltaY: event.deltaY,
          deltaMode: event.deltaMode,
          bubbles: true,
          cancelable: true,
        }),
      );
      if (goesOn) {
        parent.scrollBy({ top: event.deltaY, behavior: "instant" });
      }
    },
    { capture: true, passive: false },
  );
}

void start();
