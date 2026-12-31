/**
 * Stands in for the Tauri backend in a web page: the app calls `invoke` and
 * listens to events as always, and the handlers of the demo answer.
 */
export type Args = Record<string, unknown>;
export type Handler = (args: Args) => unknown;

declare global {
  interface Window {
    /** The handlers of `scripts/clips/demo-data.js`, with those of the demo on top. */
    __HANDLERS__: Record<string, unknown>;
    __CLIP_DEMO__: Record<string, unknown>;
    __clipEmit: (event: string, payload: unknown) => void;
  }
}

const callbacks = new Map<number, (data: unknown) => unknown>();
const listeners = new Map<string, Set<number>>();
let nextId = 1;

export function emit(event: string, payload: unknown): void {
  for (const id of listeners.get(event) ?? []) {
    callbacks.get(id)?.({ event, id, payload });
  }
}

/** Reads answer with nothing when the demo has no data for them. */
const READS =
  /^(get|list|check|is|has|fetch|read|take|observe|note|mark|describe|validate|preview|analyze|parse|plan|plugin:)/;
/** Notes from the app to its backend that a page does not need. */
const NOTES = new Set([
  "audio_output_answers",
  "main_window_ready",
  "set_translation_texts",
  "set_telegram_texts",
  "set_app_icon_state",
  "clear_system_notification",
  "show_system_notification",
  "dismiss_window_resize_warning",
  "watch_agent_chats",
  "ack_launch_gate",
]);

let onUnavailable = () => {};
/** Called when a visitor asks for something that only the app can do. */
export function whenUnavailable(show: () => void): void {
  onUnavailable = show;
}

async function invoke(command: string, args: Args = {}): Promise<unknown> {
  const event = String(args.event);
  if (command === "plugin:event|listen") {
    const ids = listeners.get(event) ?? new Set();
    ids.add(Number(args.handler));
    listeners.set(event, ids);
    return args.handler;
  }
  if (command === "plugin:event|unlisten") {
    listeners.get(event)?.delete(Number(args.eventId));
    return null;
  }
  if (command === "plugin:event|emit") {
    emit(event, args.payload);
    return null;
  }
  const handler = window.__HANDLERS__[command];
  if (handler !== undefined) {
    const answer =
      typeof handler === "function"
        ? await (handler as Handler)(args)
        : handler;
    if (answer instanceof Error) throw answer.message;
    return answer ?? null;
  }
  if (NOTES.has(command)) return null;
  if (READS.test(command)) return command.startsWith("list_") ? [] : null;
  onUnavailable();
  throw JSON.stringify({ code: "DEMO" });
}

let starts = true;
let line: Promise<void> = Promise.resolve();
/**
 * While the app starts, one answer comes with each frame. All of them at once
 * would let the app build everything in one piece, and the website would stand.
 */
async function invokeInTurn(command: string, args?: Args): Promise<unknown> {
  const answer = invoke(command, args);
  if (!starts || command.startsWith("plugin:event|")) return answer;
  // It may fail before its turn. The app hears of it then.
  answer.catch(() => undefined);
  line = line.then(
    () =>
      new Promise((resolve) => {
        requestAnimationFrame(() => {
          resolve();
        });
      }),
  );
  await line;
  return answer;
}
/** The app stands. From now on it gets each answer at once. */
export function endStart(): void {
  starts = false;
}

/** The page around the demo has its own storage. The demo must not write there. */
function ownStorage(): Storage {
  const items = new Map<string, string>();
  return {
    get length() {
      return items.size;
    },
    clear: () => {
      items.clear();
    },
    getItem: (key) => items.get(key) ?? null,
    key: (index) => [...items.keys()][index] ?? null,
    removeItem: (key) => {
      items.delete(key);
    },
    setItem: (key, value) => {
      items.set(key, value);
    },
  };
}

export function installBridge(): void {
  for (const name of ["localStorage", "sessionStorage"]) {
    Object.defineProperty(window, name, { value: ownStorage() });
  }
  // The demo is a window of a Mac for each visitor, also on Windows and Linux.
  for (const [name, value] of [
    ["platform", "MacIntel"],
    [
      "userAgent",
      "Mozilla/5.0 (Macintosh; Intel Mac OS X 10_15_7) AppleWebKit/605.1.15 (KHTML, like Gecko)",
    ],
    ["userAgentData", undefined],
  ] as const) {
    Object.defineProperty(navigator, name, { value, configurable: true });
  }
  window.__clipEmit = emit;
  Object.assign(window, {
    __TAURI_INTERNALS__: {
      invoke: invokeInTurn,
      transformCallback: (callback?: (data: unknown) => void, once = false) => {
        const id = nextId++;
        callbacks.set(id, (data) => {
          if (once) callbacks.delete(id);
          return callback?.(data);
        });
        return id;
      },
      unregisterCallback: (id: number) => callbacks.delete(id),
      runCallback: (id: number, data: unknown) => callbacks.get(id)?.(data),
      callbacks,
      convertFileSrc: (path: string) => path,
      metadata: {
        currentWindow: { label: "main" },
        currentWebview: { windowLabel: "main", label: "main" },
      },
      plugins: {},
    },
    __TAURI_EVENT_PLUGIN_INTERNALS__: { unregisterListener: () => {} },
    __TAURI_OS_PLUGIN_INTERNALS__: {
      platform: "macos",
      os_type: "macos",
      version: "26.0",
      family: "unix",
      arch: "aarch64",
      eol: "\n",
      exe_extension: "",
    },
  });
}
