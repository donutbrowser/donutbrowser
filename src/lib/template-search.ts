/**
 * Search in the templates, by words and by meaning. Nothing leaves the device.
 *
 * Words: every word of the query is looked up in the title, the sites, the
 * columns, the topic and the other texts of a template, also in another form or
 * with a typing error. Meaning: a table of static word vectors
 * (`templates/search/table.bin`), where a text is the mean of its pieces. The two
 * lists are joined, each measured by its best hit, and a template that has the
 * exact words comes first.
 *
 * Free of imports: the website has a copy, and Node loads it in the tests.
 */

/** The words of one template in one language, from `templates/search/<language>.json`. */
export interface SearchDoc {
  id: string;
  title: string;
  description: string;
  /** Names of sites, with commas. */
  sites: string;
  columns: string;
  topic: string;
  /** What people type for it, with semicolons. */
  intents: string;
  /** Other words of the task. */
  task: string;
}

export interface SearchIndex {
  /** Fingerprint of what the index was built from. */
  source: string;
  docs: SearchDoc[];
}

export interface SearchResult {
  /** Best first. */
  ids: string[];
  /** Nothing fits well. `ids` are only the nearest ones. */
  nearest: boolean;
}

const CJK = /[\p{Script=Han}\p{Script=Hiragana}\p{Script=Katakana}ー]/u;
const HANGUL = /\p{Script=Hangul}/u;

/** Lower case without accents, so "seguidores" finds "Seguidores". */
export const fold = (text: string): string =>
  text
    .toLowerCase()
    .replaceAll("đ", "d")
    .replaceAll("ı", "i")
    .replaceAll("ß", "ss")
    .normalize("NFKD")
    .replace(/[\u0300-\u036f]/g, "")
    .normalize("NFC");

/** Words. Text without spaces becomes pairs of signs. */
export function words(text: string): string[] {
  const out: string[] = [];
  for (const [part] of fold(text).matchAll(/[\p{L}\p{N}]+/gu)) {
    for (const [run] of part.matchAll(
      /[\p{Script=Han}\p{Script=Hiragana}\p{Script=Katakana}ー]+|[^\p{Script=Han}\p{Script=Hiragana}\p{Script=Katakana}ー]+/gu,
    )) {
      if (!CJK.test(run) || run.length < 3) out.push(run);
      else
        for (let i = 0; i < run.length - 1; i++) out.push(run.slice(i, i + 2));
    }
  }
  return out;
}

/** Whether two words differ by at most `max` typing errors. A swap is one error. */
export function nearWord(a: string, b: string, max: number): boolean {
  if (Math.abs(a.length - b.length) > max) return false;
  let before: number[] = [];
  let row = Array.from({ length: b.length + 1 }, (_, i) => i);
  for (let i = 1; i <= a.length; i++) {
    const next = [i];
    let least = i;
    for (let j = 1; j <= b.length; j++) {
      const same = a[i - 1] === b[j - 1];
      let cost = Math.min(
        row[j] + 1,
        next[j - 1] + 1,
        row[j - 1] + (same ? 0 : 1),
      );
      if (i > 1 && j > 1 && a[i - 1] === b[j - 2] && a[i - 2] === b[j - 1]) {
        cost = Math.min(cost, before[j - 2] + 1);
      }
      next.push(cost);
      if (cost < least) least = cost;
    }
    if (least > max) return false;
    before = row;
    row = next;
  }
  return row[b.length] <= max;
}

/** How well a word of the query fits a word of a template, from 0 to 1. */
export function wordFit(query: string, word: string): number {
  if (query === word) return 1;
  const short = Math.min(query.length, word.length);
  if (CJK.test(query)) return 0;
  // Korean adds its endings to the word.
  if (HANGUL.test(query)) {
    return short >= 2 && (word.startsWith(query) || query.startsWith(word))
      ? 0.8
      : 0;
  }
  if (short < 3) return 0;
  if (word.startsWith(query))
    return word.length - query.length < 4 ? 0.85 : 0.6;
  if (short < 4) return 0;
  let shared = 0;
  while (shared < short && query[shared] === word[shared]) shared++;
  const long = Math.max(query.length, word.length);
  if (shared >= 4 && long - shared <= 3 && shared / long >= 0.6) return 0.7;
  // A typing error seldom changes the first letter.
  if (
    shared > 0 &&
    /\p{L}/u.test(query) &&
    nearWord(query, word, short >= 8 ? 2 : 1)
  ) {
    return short >= 5 ? 0.6 : 0.4;
  }
  return 0;
}

const FIELDS = [
  ["title", 5],
  ["sites", 5],
  ["intents", 3],
  ["description", 2.5],
  ["columns", 2],
  ["topic", 2],
  ["task", 0.6],
] as const;
/** An exact word in a place of this weight puts a template first. */
const EXACT = 4;
/** A word in a place of this weight says what a template is for. */
const NAMED = 2;

/** The pieces of a text and their vectors. */
export class Vectors {
  readonly #pieces = new Map<string, number>();
  readonly #scores: Float32Array;
  readonly #codes: Uint8Array;
  readonly #book: Int8Array;
  readonly #parts: number;
  readonly #size: number;
  readonly #least: number;
  #longest = 0;

  constructor(file: ArrayBuffer) {
    const view = new DataView(file);
    if (view.getUint32(0, true) !== 0x31565354) {
      throw new Error("Not a table of word vectors");
    }
    const count = view.getUint32(4, true);
    this.#parts = view.getUint32(8, true);
    const letters = view.getUint32(12, true);
    const low = view.getFloat32(16, true);
    const high = view.getFloat32(20, true);
    this.#size = 256 / this.#parts;
    this.#least = low - 10;
    let at = 28;
    const bytes = new Uint8Array(file);
    const decoder = new TextDecoder();
    const word = new Uint8Array(512);
    for (let i = 0; i < count; i++) {
      const kept = bytes[at];
      const added = bytes[at + 1];
      word.set(bytes.subarray(at + 2, at + 2 + added), kept);
      at += 2 + added;
      const piece = decoder.decode(word.subarray(0, kept + added));
      this.#pieces.set(piece, i);
      if (piece.length > this.#longest) this.#longest = piece.length;
    }
    at = 28 + letters;
    this.#scores = Float32Array.from(
      bytes.subarray(at, at + count),
      (score) => low + (score / 255) * (high - low),
    );
    at += count;
    this.#book = new Int8Array(file.slice(at, at + 256 * 256));
    this.#codes = bytes.subarray(at + 256 * 256);
  }

  /** The most likely way to cut a text into known pieces. */
  pieces(text: string): number[] {
    const out: number[] = [];
    for (const [part] of text
      .toLowerCase()
      .normalize("NFKC")
      .matchAll(/[\p{L}\p{M}\p{N}ー]+/gu)) {
      const word = `▁${part}`;
      const best = new Float64Array(word.length + 1).fill(-Infinity);
      const from = new Int32Array(word.length + 1);
      const by = new Int32Array(word.length + 1).fill(-1);
      best[0] = 0;
      for (let i = 0; i < word.length; i++) {
        if (best[i] === -Infinity) continue;
        const end = Math.min(word.length, i + this.#longest);
        for (let j = i + 1; j <= end; j++) {
          const piece = this.#pieces.get(word.slice(i, j));
          // One unknown sign is passed over.
          if (piece === undefined && j > i + 1) continue;
          const score =
            best[i] +
            (piece === undefined
              ? word[i] === "▁"
                ? -8
                : this.#least
              : this.#scores[piece]);
          if (score > best[j]) {
            best[j] = score;
            from[j] = i;
            by[j] = piece ?? -1;
          }
        }
      }
      const found: number[] = [];
      for (let at = word.length; at > 0; at = from[at]) {
        if (by[at] >= 0) found.push(by[at]);
      }
      out.push(...found.reverse());
    }
    return out;
  }

  /** The direction of a text, or null when no piece is known. */
  of(text: string): Float32Array | null {
    const sum = new Float32Array(256);
    for (const piece of this.pieces(text)) {
      for (let part = 0; part < this.#parts; part++) {
        const code = this.#codes[piece * this.#parts + part];
        const at = (part * 256 + code) * this.#size;
        for (let i = 0; i < this.#size; i++) {
          sum[part * this.#size + i] += this.#book[at + i];
        }
      }
    }
    let square = 0;
    for (const value of sum) square += value * value;
    if (square === 0) return null;
    const length = Math.sqrt(square);
    return sum.map((value) => value / length);
  }
}

interface Entry {
  id: string;
  /** Each word once, with the weight of its best place. */
  words: Map<string, number>;
  phrases: string[];
  vectors: Float32Array[];
}

const SHOWN = 24;
/** A list has at least this many, so that a neighbor is in sight. */
const FEWEST = 6;
/** Of the best score. Below it, a template does not fit. */
const FITS = 0.55;
/** What the words count, where the meaning counts 1. */
const BY_WORDS = 0.8;
/** The second phrase of a template that is near supports the first one. */
const SECOND = 0.4;
/** With less of the query in its words, and a meaning farther away, a hit is a guess. */
const COVERS = 0.59;
const CLOSE = 0.6;

export class TemplateSearch {
  readonly #entries: Entry[] = [];
  /** How many templates have a word. */
  readonly #common = new Map<string, number>();
  #table: Vectors | null = null;

  /** Later docs with the same id add their words: English under the own language. */
  constructor(docs: readonly SearchDoc[]) {
    const byId = new Map<string, Entry>();
    for (const doc of docs) {
      let entry = byId.get(doc.id);
      if (!entry) {
        entry = { id: doc.id, words: new Map(), phrases: [], vectors: [] };
        byId.set(doc.id, entry);
        this.#entries.push(entry);
      }
      for (const [field, weight] of FIELDS) {
        for (const word of words(doc[field])) {
          if ((entry.words.get(word) ?? 0) < weight) {
            entry.words.set(word, weight);
          }
        }
      }
      entry.phrases.push(
        ...[
          doc.title,
          `${doc.title}. ${doc.description}`,
          ...doc.intents.split(";"),
        ]
          .map((phrase) => phrase.trim())
          .filter(Boolean),
      );
    }
    for (const { words: own } of this.#entries) {
      for (const word of own.keys()) {
        this.#common.set(word, (this.#common.get(word) ?? 0) + 1);
      }
    }
  }

  /** From now on also by meaning. */
  addVectors(table: Vectors): void {
    this.#table = table;
    for (const entry of this.#entries) {
      entry.vectors = entry.phrases
        .map((phrase) => table.of(phrase))
        .filter((vector) => vector !== null);
    }
  }

  get byMeaning(): boolean {
    return this.#table !== null;
  }

  #byWords(query: readonly string[]) {
    const total = this.#entries.length;
    const scores = new Float64Array(total);
    const exact = new Float64Array(total);
    const covered = new Float64Array(total);
    let known = 0;
    let asked = 0;
    query.forEach((word, place) => {
      const rare = (count = 1) => Math.log(1 + total / count);
      const weight = rare(this.#common.get(word));
      asked += weight;
      // Each word of the index that fits, once for all templates.
      const fits: { own: string; fit: number; score: number }[] = [];
      for (const [own, count] of this.#common) {
        // One or two letters are the start of a word that is being typed.
        const fit =
          word.length < 3 && place === query.length - 1 && own.startsWith(word)
            ? Math.max(0.5, wordFit(word, own))
            : wordFit(word, own);
        if (fit > 0) fits.push({ own, fit, score: fit * rare(count) });
      }
      let anywhere = false;
      this.#entries.forEach((entry, i) => {
        let best = 0;
        let bestFit = 0;
        for (const { own, fit, score } of fits) {
          const place = entry.words.get(own);
          if (place === undefined) continue;
          best = Math.max(best, place * score);
          if (place >= NAMED) bestFit = Math.max(bestFit, fit);
        }
        scores[i] += best;
        covered[i] += bestFit * weight;
        if ((entry.words.get(word) ?? 0) >= EXACT) {
          exact[i] += weight;
          anywhere = true;
        }
      });
      if (anywhere) known += weight;
    });
    return { scores, exact, known, covers: Math.max(...covered) / asked };
  }

  /** `within` keeps the search in one topic. */
  search(
    text: string,
    within: (id: string) => boolean = () => true,
  ): SearchResult {
    const query = [...new Set(words(text))];
    if (query.length === 0) return { ids: [], nearest: false };
    const { scores, exact, known, covers } = this.#byWords(query);
    const letters = query.length === 1 && /^[a-z]{1,2}$/.test(query[0]);
    const vector = letters ? null : (this.#table?.of(text) ?? null);
    const closeness = new Float64Array(this.#entries.length);
    const near = this.#entries.map(({ vectors }, entry) => {
      let best = 0;
      let second = 0;
      if (vector) {
        for (const own of vectors) {
          let sum = 0;
          for (let i = 0; i < 256; i++) sum += own[i] * vector[i];
          if (sum > best) {
            second = best;
            best = sum;
          } else if (sum > second) second = sum;
        }
      }
      closeness[entry] = best;
      return best + SECOND * second;
    });
    const highest = Math.max(...scores);
    const closest = Math.max(...closeness);
    const nearBest = Math.max(...near);
    const all = this.#entries
      .map((entry, i) => ({
        id: entry.id,
        // Every word that a title or a site has, is there as it was typed.
        exact: known > 0 && exact[i] >= known - 1e-9 && query.length <= 3,
        score:
          (highest > 0 ? (BY_WORDS * scores[i]) / highest : 0) +
          (nearBest > 0 ? near[i] / nearBest : 0),
        i,
      }))
      .filter(({ id, score }) => score > 0 && within(id))
      .sort(
        (a, b) =>
          Number(b.exact) - Number(a.exact) || b.score - a.score || a.i - b.i,
      );
    const least = (all[0]?.score ?? 0) * FITS;
    const good = all.filter(
      ({ score, exact: is }, place) => is || place < FEWEST || score >= least,
    );
    const nearest = !letters && covers < COVERS && closest < CLOSE;
    return {
      ids: (nearest ? all.slice(0, FEWEST) : good.slice(0, SHOWN)).map(
        ({ id }) => id,
      ),
      nearest,
    };
  }
}
