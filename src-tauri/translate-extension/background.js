// Runs one translation per tab. The state lives in `storage.session`, which
// the browser keeps in memory only: page text is never in it, and nothing here
// writes to disk.

const POLL_MS = 500;
const MENU_ID = "translate";
const stateKey = (tabId) => `tab:${tabId}`;

const readConfig = async () =>
  (
    await fetch(chrome.runtime.getURL("config.json"), { cache: "no-store" })
  ).json();

const getState = async (tabId) => {
  const key = stateKey(tabId);
  return (await chrome.storage.session.get(key))[key];
};

const setState = (tabId, state) =>
  chrome.storage.session.set({ [stateKey(tabId)]: state });

const clearState = (tabId) => chrome.storage.session.remove(stateKey(tabId));

/** Donut's worker answers this name for this extension only. */
const askForModels = async (channel, from, to) => {
  const query = new URLSearchParams({ from, to });
  const answer = await fetch(`http://${channel}.invalid/?${query}`, {
    cache: "no-store",
    credentials: "omit",
  });
  if (!answer.ok) throw new Error(`models: ${answer.status}`);
  return answer.json();
};

const inject = (target) =>
  chrome.scripting.executeScript({
    target,
    files: ["page.js"],
    injectImmediately: true,
  });

const call = async (target, method, args = []) => {
  const [frame] = await chrome.scripting.executeScript({
    target,
    func: (name, values) => globalThis.donutTranslate?.[name](...values),
    args: [method, args],
    injectImmediately: true,
  });
  return frame?.result;
};

let creating = null;
const openEngine = async () => {
  if (await chrome.offscreen.hasDocument()) return;
  creating ??= chrome.offscreen
    .createDocument({
      url: "engine.html",
      reasons: ["WORKERS"],
      justification: "Runs the translation engine",
    })
    .finally(() => {
      creating = null;
    });
  await creating;
};

const runEngine = async (request) => {
  // The engine page closes itself when idle, so it can go away between the
  // check and the message.
  for (let attempt = 0; ; attempt++) {
    await openEngine();
    try {
      const answer = await chrome.runtime.sendMessage({
        ...request,
        to: "engine",
      });
      if (answer) return answer;
    } catch (error) {
      if (attempt > 0) throw error;
    }
    if (attempt > 0) throw new Error("engine: no answer");
  }
};

// The latest run of each tab. An older run stops when it sees a newer one.
const runs = new Map();

const translate = async (tabId, { onlyFrom } = {}) => {
  const run = Symbol(tabId);
  runs.set(tabId, run);
  const current = () => runs.get(tabId) === run;
  const report = async (state) => {
    if (current()) await setState(tabId, state);
  };
  const target = { tabId, frameIds: [0] };
  let from;
  let to;
  try {
    const config = await readConfig();
    to = config.target;
    if (!onlyFrom) await report({ step: "starting", target: to });
    try {
      await inject(target);
      from = await call(target, "language");
    } catch {
      return await report({ step: "blocked", target: to });
    }
    if (onlyFrom && from !== onlyFrom) return await clearState(tabId);
    if (!from) return await report({ step: "unknown", target: to });
    if (from === to) return await report({ step: "same", target: to });

    let answer;
    for (;;) {
      answer = await askForModels(config.channel, from, to);
      if (!current()) return;
      if (answer.state !== "downloading") break;
      await report({
        step: "downloading",
        from,
        target: to,
        received: answer.received,
        total: answer.total,
      });
      await new Promise((resolve) => setTimeout(resolve, POLL_MS));
    }
    if (answer.state !== "ready") {
      return await report({ step: answer.state, from, target: to });
    }
    await report({
      step: "translating",
      from,
      target: to,
      models: answer.models,
    });
    await runEngine({ type: "load", models: answer.models });
    if (!current()) return;
    await inject({ tabId, allFrames: true }).catch(() => inject(target));
    // Resolves when the visible part of the page is done.
    const done = await call(target, "start", [from, to]);
    const frames = { tabId, allFrames: true };
    await call(frames, "start", [from, to]).catch(() => {});
    await report({
      step: done ? "done" : "failed",
      from,
      target: to,
      models: answer.models,
    });
  } catch (error) {
    console.warn("Translation failed", error?.message);
    await report({ step: "failed", from, target: to });
  }
};

const restore = async (tabId) => {
  runs.delete(tabId);
  await clearState(tabId);
  await call({ tabId, allFrames: true }, "stop").catch(() =>
    call({ tabId, frameIds: [0] }, "stop").catch(() => {}),
  );
};

const isActive = (state) =>
  state?.step === "translating" || state?.step === "done";

// A tab the person translated stays translated while they follow links in the
// same language.
chrome.webNavigation.onDOMContentLoaded.addListener(
  async ({ tabId, frameId, documentLifecycle }) => {
    if (documentLifecycle && documentLifecycle !== "active") return;
    const state = await getState(tabId);
    if (!isActive(state)) {
      if (frameId === 0 && state) await clearState(tabId);
      return;
    }
    if (frameId === 0) return translate(tabId, { onlyFrom: state.from });
    const frame = { tabId, frameIds: [frameId] };
    await inject(frame)
      .then(() => call(frame, "start", [state.from, state.target]))
      .catch(() => {});
  },
);

chrome.tabs.onRemoved.addListener((tabId) => {
  runs.delete(tabId);
  clearState(tabId);
});

const buildMenu = async () => {
  const { strings } = await readConfig();
  await chrome.contextMenus.removeAll();
  chrome.contextMenus.create({
    id: MENU_ID,
    title: strings.menu,
    contexts: ["page", "selection", "link", "image", "editable"],
  });
};

chrome.contextMenus.onClicked.addListener(({ menuItemId }, tab) => {
  if (menuItemId !== MENU_ID || !tab?.id) return;
  // The popup is the only sign of progress, and the page cannot see it.
  chrome.action.openPopup().catch(() => {});
  getState(tab.id).then((state) => {
    if (!isActive(state)) translate(tab.id);
  });
});

chrome.runtime.onMessage.addListener((message, sender, respond) => {
  if (message.to === "engine") return false;
  if (message.type === "text") {
    getState(sender.tab?.id)
      .then((state) => {
        if (!isActive(state)) return { stop: true };
        return runEngine({
          type: "text",
          models: state.models,
          items: message.items,
        });
      })
      .then(respond, () => respond({ error: true }));
    return true;
  }
  // The rest is for the popup. A page's script has the page's address.
  if (!sender.url?.startsWith(chrome.runtime.getURL(""))) return false;
  if (message.type === "translate") translate(message.tabId);
  if (message.type === "restore") restore(message.tabId);
  return false;
});

buildMenu();
