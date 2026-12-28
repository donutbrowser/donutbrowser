// The hidden page that owns the engine workers: one for each set of models.
// A loaded engine takes 250 to 550 MB, so an idle one does not stay.

const IDLE_MS = 120_000;
const MAX_ENGINES = 2;

const engines = new Map();
let nextId = 0;
let idle = null;

const stop = (key) => {
  const engine = engines.get(key);
  if (!engine) return;
  engines.delete(key);
  engine.worker.terminate();
  for (const { reject } of engine.waiting.values()) {
    reject(new Error("engine stopped"));
  }
};

const engineFor = (models) => {
  const key = models.map((model) => model.dir).join("+");
  let engine = engines.get(key);
  if (engine) {
    // Most recently used last.
    engines.delete(key);
    engines.set(key, engine);
    return engine;
  }
  for (const [oldKey, old] of engines) {
    if (engines.size < MAX_ENGINES) break;
    if (old.waiting.size === 0) stop(oldKey);
  }
  engine = { worker: new Worker("engine-worker.js"), waiting: new Map() };
  engine.worker.onmessage = ({ data: { id, error, texts } }) => {
    const request = engine.waiting.get(id);
    engine.waiting.delete(id);
    if (error) {
      request?.reject(new Error(error));
      // An engine that failed once does not recover. The next request starts
      // a new one.
      stop(key);
    } else {
      request?.resolve({ texts });
    }
  };
  engine.worker.onerror = () => stop(key);
  engines.set(key, engine);
  engine.worker.postMessage({ id: nextId++, models });
  return engine;
};

const run = (models, items) => {
  const engine = engineFor(models);
  const id = nextId++;
  return new Promise((resolve, reject) => {
    engine.waiting.set(id, { resolve, reject });
    engine.worker.postMessage({ id, items });
  });
};

const restartIdleTimer = () => {
  clearTimeout(idle);
  idle = setTimeout(() => {
    const busy = [...engines.values()].some(({ waiting }) => waiting.size > 0);
    if (busy) restartIdleTimer();
    else window.close();
  }, IDLE_MS);
};

chrome.runtime.onMessage.addListener((message, _sender, respond) => {
  if (message.to !== "engine") return false;
  restartIdleTimer();
  run(message.models, message.type === "text" ? message.items : [])
    .then(respond, (error) => respond({ error: error.message }))
    .finally(restartIdleTimer);
  return true;
});

restartIdleTimer();
