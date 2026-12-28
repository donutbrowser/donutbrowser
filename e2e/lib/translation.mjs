import { createHash } from "node:crypto";
import { mkdir, readFile, rename, writeFile } from "node:fs/promises";
import http from "node:http";
import path from "node:path";

const RECORDS_URL =
  "https://firefox.settings.services.mozilla.com/v1/buckets/main/collections/translations-models/records";
const FILES_URL = "https://firefox-settings-attachments.cdn.mozilla.net/";
const ENGINE = {
  location:
    "main-workspace/translations-wasm/05082c31-aee8-4249-9e01-c1865afd7520.wasm",
  hash: "a3a89d9ad0a4ed8f27bf3e403701b23f5709816f6376438503f2fa5b0182c2dc",
};

async function download(url) {
  const response = await fetch(url);
  if (!response.ok) throw new Error(`${url}: HTTP ${response.status}`);
  return Buffer.from(await response.arrayBuffer());
}

/** A model file from the cache, or from Mozilla the first time. */
async function cachedFile(cache, { location, hash }) {
  const file = path.join(cache, hash);
  const cached = await readFile(file).catch(() => null);
  if (cached) return cached;
  const bytes = await download(`${FILES_URL}${location}`);
  const actual = createHash("sha256").update(bytes).digest("hex");
  if (actual !== hash) throw new Error(`${location} does not match its hash`);
  await writeFile(`${file}.${process.pid}`, bytes);
  await rename(`${file}.${process.pid}`, file);
  return bytes;
}

/**
 * The model server with German to English, which works, and English to French,
 * whose files are missing.
 */
export async function startModelServer(projectRoot) {
  const cache = path.join(projectRoot, ".cache", "e2e-translation");
  await mkdir(cache, { recursive: true });
  const listFile = path.join(cache, "records.json");
  let list = await readFile(listFile).catch(() => null);
  if (!list) {
    list = await download(RECORDS_URL);
    await writeFile(listFile, list);
  }
  const all = JSON.parse(list).data;
  const german = all.filter(
    (record) =>
      record.fromLang === "de" &&
      record.toLang === "en" &&
      record.version === "2.0" &&
      !record.filter_expression?.includes("=="),
  );
  const files = new Map(
    await Promise.all(
      [ENGINE, ...german.map((record) => record.attachment)].map(
        async (file) => [`/${file.location}`, await cachedFile(cache, file)],
      ),
    ),
  );
  const french = german.map((record) => ({
    ...record,
    fromLang: "en",
    toLang: "fr",
    attachment: { ...record.attachment, location: "missing" },
  }));
  const records = JSON.stringify({ data: [...german, ...french] });
  const requests = [];
  const server = http.createServer((request, response) => {
    requests.push(request.url);
    const body = request.url === "/records" ? records : files.get(request.url);
    response.writeHead(body ? 200 : 404);
    response.end(body);
  });
  await new Promise((resolve) => server.listen(0, "127.0.0.1", resolve));
  return {
    url: `http://127.0.0.1:${server.address().port}`,
    requests,
    close: () => {
      server.closeAllConnections();
      return new Promise((resolve) => server.close(resolve));
    },
  };
}
