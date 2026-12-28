/* global loadBergamot */
importScripts("bergamot-translator.js");

const ALIGNMENT = {
  model: 256,
  lex: 64,
  vocab: 64,
  srcvocab: 64,
  trgvocab: 64,
};

const OPTIONS = {
  "beam-size": "1",
  normalize: "1.0",
  "word-penalty": "0",
  "max-length-break": "128",
  "mini-batch-words": "1024",
  workspace: "128",
  "max-length-factor": "2.0",
  "skip-cost": "true",
  "cpu-threads": "0",
  quiet: "true",
  "quiet-translation": "true",
  alignment: "soft",
};

const read = async (path) => {
  const file = await fetch(path);
  if (!file.ok) throw new Error(`missing ${path}`);
  return file.arrayBuffer();
};

const loadEngine = async () => {
  const wasmBinary = await read("engine.wasm");
  return new Promise((resolve, reject) => {
    const engine = loadBergamot({
      INITIAL_MEMORY: 41_943_040,
      print: () => {},
      onAbort: () => reject(new Error("engine did not start")),
      // `engine` has its value one microtask later.
      onRuntimeInitialized: () => Promise.resolve().then(() => resolve(engine)),
      wasmBinary,
    });
  });
};

const loadModel = async (engine, { dir, files }) => {
  const memory = {};
  for (const file of files) {
    const bytes = new Uint8Array(await read(`models/${dir}/${file}`));
    memory[file] = new engine.AlignedMemory(bytes.length, ALIGNMENT[file]);
    memory[file].getByteArrayView().set(bytes);
  }
  const vocabularies = new engine.AlignedMemoryList();
  for (const file of ["vocab", "srcvocab", "trgvocab"]) {
    if (memory[file]) vocabularies.push_back(memory[file]);
  }
  const { precision } = await (await fetch(`models/${dir}/meta.json`)).json();
  // The engine's reader of this text needs the indent.
  const options = Object.entries({ ...OPTIONS, "gemm-precision": precision })
    .map(([key, value]) => `            ${key}: ${value}\n`)
    .join("");
  const [from, to] = dir.split("_");
  return new engine.TranslationModel(
    from,
    to,
    `\n${options}            `,
    memory.model,
    memory.lex ?? null,
    vocabularies,
    null,
  );
};

const translate = ({ engine, service, models }, items) => {
  if (items.length === 0) return [];
  const messages = new engine.VectorString();
  const options = new engine.VectorResponseOptions();
  let responses;
  try {
    for (const { text, html } of items) {
      messages.push_back(text);
      options.push_back({ qualityScores: false, alignment: html, html });
    }
    responses =
      models.length === 1
        ? service.translate(models[0], messages, options)
        : service.translateViaPivoting(models[0], models[1], messages, options);
    return items.map((_, index) => responses.get(index).getTranslatedText());
  } finally {
    messages.delete();
    options.delete();
    responses?.delete();
  }
};

let ready;
onmessage = async ({ data: { id, models, items } }) => {
  if (models) {
    ready = (async () => {
      const engine = await loadEngine();
      const loaded = [];
      for (const model of models) loaded.push(await loadModel(engine, model));
      const service = new engine.BlockingService({ cacheSize: 0 });
      return { engine, service, models: loaded };
    })();
    // A failed load answers every request that waits for it.
    ready.catch(() => {});
    return;
  }
  try {
    postMessage({ id, texts: translate(await ready, items) });
  } catch (error) {
    postMessage({ id, error: String(error?.message ?? error) });
  }
};
