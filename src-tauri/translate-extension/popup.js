const message = document.getElementById("message");
const progress = document.getElementById("progress");
const action = document.getElementById("action");

const config = await (await fetch("config.json", { cache: "no-store" })).json();
document.documentElement.lang = config.ui;

const [tab] = await chrome.tabs.query({ active: true, currentWindow: true });
const key = `tab:${tab.id}`;

const nameOf = (code) => {
  const names = new Intl.DisplayNames([config.ui || "en"], {
    type: "language",
  });
  return names.of(code);
};

const megabytes = (bytes) =>
  new Intl.NumberFormat(config.ui || "en").format(Math.ceil(bytes / 1e6));

const text = (name, state) => {
  const values = {
    from: state.from && nameOf(state.from),
    to: nameOf(state.target ?? config.target),
    done: megabytes(state.received ?? 0),
    total: megabytes(state.total ?? 0),
  };
  return config.strings[name].replace(
    /\{(\w+)\}/g,
    (all, value) => values[value] ?? all,
  );
};

/** The message of each step, and the button under it. */
const STEPS = {
  idle: ["idle", "translate"],
  starting: ["translating"],
  downloading: ["downloading"],
  translating: ["translating", "restore"],
  done: ["done", "restore"],
  same: ["same"],
  unknown: ["unknown"],
  unsupported: ["unsupported"],
  blocked: ["blocked"],
  failed: ["failed", "retry"],
  downloadFailed: ["downloadFailed", "retry"],
};

const show = (state = { step: "idle" }) => {
  const [line, button] = STEPS[state.step];
  message.textContent = text(line, state);
  progress.hidden = !["starting", "downloading", "translating"].includes(
    state.step,
  );
  if (state.step === "downloading" && state.total > 0) {
    progress.max = state.total;
    progress.value = state.received;
  } else {
    progress.removeAttribute("value");
  }
  action.hidden = !button;
  if (button) {
    action.textContent = text(button, state);
    action.onclick = () =>
      chrome.runtime.sendMessage({
        type: button === "restore" ? "restore" : "translate",
        tabId: tab.id,
      });
  }
};

chrome.storage.session.onChanged.addListener((changes) => {
  if (changes[key]) show(changes[key].newValue);
});
show((await chrome.storage.session.get(key))[key]);
