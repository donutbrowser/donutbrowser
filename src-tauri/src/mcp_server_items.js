(keys, itemContains, limit) => {
  const SKIP = new Set([
    "SCRIPT",
    "STYLE",
    "NOSCRIPT",
    "TEMPLATE",
    "HEAD",
    "META",
    "LINK",
    "BR",
    "HR",
    "OPTION",
    "OPTGROUP",
    "SOURCE",
    "TRACK",
    "WBR",
    "IFRAME",
    "INPUT",
    "SELECT",
    "TEXTAREA",
    "BUTTON",
    "svg",
    "path",
    "g",
    "use",
    "defs",
    "SVG",
    "PATH",
  ]);
  const MAX_VALUE = 2000;
  const PRICE =
    /(?:[$€£¥₹₽₩₺₫₴]|\b(?:USD|EUR|GBP|JPY|INR|RUB|CAD|AUD|CHF|CNY|TRY|BRL|KRW|VND|PLN|SEK|NOK|DKK|CZK|UAH)\b)\s?\d|\d[\d\s.,]*\s?(?:[$€£¥₹₽₩₺₫₴]|\b(?:USD|EUR|GBP|JPY|INR|RUB|CAD|AUD|CHF|CNY|TRY|BRL|KRW|VND|PLN|SEK|NOK|DKK|CZK|UAH|kr)\b)/i;
  const DATE =
    /\b\d{4}-\d{2}-\d{2}\b|\b\d{1,2}[./]\d{1,2}[./]\d{2,4}\b|\b(?:jan|feb|mar|apr|may|jun|jul|aug|sep|sept|oct|nov|dec)[a-z]*\.?\s+\d{1,2}(?:,?\s+\d{4})?\b|\b\d{1,2}\s+(?:jan|feb|mar|apr|may|jun|jul|aug|sep|sept|oct|nov|dec)[a-z]*\.?(?:\s+\d{4})?\b|\b\d+\s+(?:minute|hour|day|week|month|year)s?\s+ago\b/i;
  const RATING = /\b\d(?:[.,]\d+)?\s*(?:\/\s*5|out of 5|stars?)\b/i;
  const NAV =
    "nav, header, footer, [role=navigation], [role=menu], [role=menubar], [role=tablist], [role=banner], [role=contentinfo]";

  const clean = (s) => (s || "").replace(/\s+/g, " ").trim();
  const cap = (s) => (s.length > MAX_VALUE ? s.slice(0, MAX_VALUE) : s);
  const textOf = (el) =>
    clean(el.innerText !== undefined ? el.innerText : el.textContent);
  const shown = (el) => {
    const r = el.getBoundingClientRect();
    return r.width > 1 && r.height > 1;
  };
  const ownText = (el) => {
    let s = "";
    for (const n of el.childNodes) if (n.nodeType === 3) s += n.nodeValue;
    return clean(s);
  };
  const first = (item, selector) => {
    if (item.matches(selector) && shown(item)) return item;
    for (const el of item.querySelectorAll(selector)) if (shown(el)) return el;
    return null;
  };
  const valueOf = (el) => {
    if (el.tagName === "A" && el.href && !textOf(el)) return el.href;
    if (el.tagName === "IMG") return el.currentSrc || el.src || el.alt || "";
    if (el.tagName === "TIME") return el.getAttribute("datetime") || textOf(el);
    const text = textOf(el);
    if (text) return text;
    for (const name of ["content", "aria-label", "title", "alt", "value"]) {
      const v = el.getAttribute(name);
      if (v) return clean(v);
    }
    return "";
  };
  const backgroundImage = (el) => {
    const m = /url\(["']?([^"')]+)["']?\)/.exec(el.style.backgroundImage || "");
    return m ? new URL(m[1], document.baseURI).href : "";
  };

  const byItemprop = (item, props) => {
    if (!props.length) return null;
    for (const el of item.querySelectorAll("[itemprop]")) {
      const names = (el.getAttribute("itemprop") || "")
        .toLowerCase()
        .split(/\s+/);
      if (!names.some((n) => props.includes(n))) continue;
      if (el.tagName === "META") {
        const v = el.getAttribute("content");
        if (v) return [clean(v), "itemprop"];
        continue;
      }
      if (el.tagName === "A" && props.includes("url"))
        return [el.href, "itemprop"];
      if (el.tagName === "IMG" || el.tagName === "LINK") {
        const v = el.currentSrc || el.src || el.href;
        if (v) return [v, "itemprop"];
        continue;
      }
      const v = el.getAttribute("content") || valueOf(el);
      if (v) return [v, "itemprop"];
    }
    return null;
  };
  const byWords = (item, words) => {
    for (const word of words) {
      for (const el of item.querySelectorAll(
        "[class], [data-testid], [data-test], [data-qa]",
      )) {
        if (SKIP.has(el.tagName)) continue;
        const names = [
          el.getAttribute("class"),
          el.getAttribute("data-testid"),
          el.getAttribute("data-test"),
          el.getAttribute("data-qa"),
        ]
          .join(" ")
          .toLowerCase();
        if (!names.includes(word) || !shown(el)) continue;
        const v = valueOf(el);
        if (v) return [v, "class"];
      }
    }
    return null;
  };
  const READ = {
    link: (item) => {
      const a = first(item, "a[href]");
      return a && a.href ? [a.href, "link"] : null;
    },
    image: (item) => {
      const img = first(item, "img");
      if (img && (img.currentSrc || img.src))
        return [img.currentSrc || img.src, "image"];
      const styled = first(item, "[style*=background-image]");
      const url = styled ? backgroundImage(styled) : "";
      return url ? [url, "image"] : null;
    },
    price: (item) => {
      for (const el of item.querySelectorAll("*")) {
        if (SKIP.has(el.tagName)) continue;
        const own = ownText(el);
        if (own && own.length < 40 && PRICE.test(own) && shown(el))
          return [textOf(el), "pattern"];
      }
      for (const el of item.querySelectorAll("*")) {
        if (SKIP.has(el.tagName)) continue;
        const t = clean(el.textContent);
        if (t && t.length < 40 && PRICE.test(t) && shown(el))
          return [textOf(el), "pattern"];
      }
      return null;
    },
    date: (item) => {
      const time = first(item, "time");
      if (time) return [time.getAttribute("datetime") || textOf(time), "time"];
      for (const el of item.querySelectorAll("*")) {
        if (SKIP.has(el.tagName)) continue;
        const own = ownText(el);
        if (own && own.length < 60 && DATE.test(own) && shown(el))
          return [own, "pattern"];
      }
      return null;
    },
    rating: (item) => {
      for (const el of item.querySelectorAll("[aria-label], [title]")) {
        const label =
          el.getAttribute("aria-label") || el.getAttribute("title") || "";
        if (/\d/.test(label) && /star|rating|out of/i.test(label) && shown(el))
          return [clean(label), "label"];
      }
      for (const el of item.querySelectorAll("*")) {
        if (SKIP.has(el.tagName)) continue;
        const own = ownText(el);
        if (own && own.length < 40 && RATING.test(own) && shown(el))
          return [own, "pattern"];
      }
      return null;
    },
    title: (item) => {
      const heading = first(item, "h1, h2, h3, h4, h5, h6, [role=heading]");
      if (heading && textOf(heading)) return [textOf(heading), "heading"];
      for (const a of item.querySelectorAll("a[href]")) {
        const t = textOf(a);
        if (t.length >= 3 && shown(a)) return [t, "link-text"];
      }
      const line = textOf(item).split("\n")[0];
      return line ? [line, "first-line"] : null;
    },
    description: (item) => {
      for (const p of item.querySelectorAll("p")) {
        const t = textOf(p);
        if (t.length > 20 && shown(p)) return [t, "paragraph"];
      }
      let best = null;
      let longest = 29;
      for (const el of item.querySelectorAll("*")) {
        if (SKIP.has(el.tagName) || el.closest("a, h1, h2, h3, h4, h5, h6"))
          continue;
        const own = ownText(el).length;
        if (own > longest && shown(el)) {
          best = el;
          longest = own;
        }
      }
      return best ? [textOf(best), "longest-text"] : null;
    },
    text: (item) => {
      const t = textOf(item);
      return t ? [t, "text"] : null;
    },
    other: () => null,
  };
  const STRUCTURAL = new Set(["link", "image", "date", "rating"]);
  const PLAIN = new Set(["title", "description", "text", "other"]);
  // A table row's cells, by the header above each column.
  const columns = new Map();
  const headersOf = (row) => {
    const table = row.closest("table");
    if (!table) return null;
    if (columns.has(table)) return columns.get(table);
    let header = table.tHead && table.tHead.rows[0];
    if (!header) {
      for (const r of table.rows) {
        if (r.querySelector("th") && !r.querySelector("td")) {
          header = r;
          break;
        }
      }
    }
    const names = header
      ? Array.from(header.cells, (c) => textOf(c).toLowerCase())
      : null;
    columns.set(table, names);
    return names;
  };
  const byColumn = (item, key) => {
    if (item.tagName !== "TR") return null;
    const names = headersOf(item);
    if (!names) return null;
    const name = key.name.toLowerCase();
    let index = names.indexOf(name);
    if (index < 0)
      index = names.findIndex((h) => key.words.some((w) => h.includes(w)));
    const cell = index >= 0 ? item.cells[index] : null;
    if (!cell) return null;
    const found = PLAIN.has(key.kind) ? null : READ[key.kind](cell);
    if (found) return found;
    const v = valueOf(cell);
    return v ? [v, "column"] : null;
  };
  const read = (item, key) => {
    const found =
      byItemprop(item, key.props) ||
      byColumn(item, key) ||
      (STRUCTURAL.has(key.kind)
        ? READ[key.kind](item) || byWords(item, key.words)
        : byWords(item, key.words) || READ[key.kind](item));
    if (!found || !found[0]) return null;
    return [cap(found[0]), found[1]];
  };

  const root = document.body || document.documentElement;
  if (!root) return { container: null, rows: [], total: 0, fields: {} };
  const byParent = new Map();
  const all = root.getElementsByTagName("*");
  const scan = Math.min(all.length, 60000);
  for (let i = 0; i < scan; i++) {
    const el = all[i];
    if (SKIP.has(el.tagName)) continue;
    const parent = el.parentElement;
    if (!parent) continue;
    let groups = byParent.get(parent);
    if (!groups) byParent.set(parent, (groups = new Map()));
    const firstClass =
      (el.getAttribute("class") || "").trim().split(/\s+/)[0] || "";
    const signature = el.tagName + "\u0001" + firstClass;
    let list = groups.get(signature);
    if (!list) groups.set(signature, (list = []));
    list.push(el);
  }

  const wanted = itemContains ? itemContains.toLowerCase() : "";
  const minCount = wanted ? 1 : 3;
  let candidates = [];
  for (const [parent, groups] of byParent) {
    for (const list of groups.values()) {
      if (list.length < minCount) continue;
      let length = 0;
      for (const el of list) length += (el.textContent || "").length;
      const average = length / list.length;
      if (average < 3) continue;
      if (
        wanted &&
        !list.some((el) =>
          (el.textContent || "").toLowerCase().includes(wanted),
        )
      )
        continue;
      candidates.push({
        parent,
        list,
        rough: list.length * Math.min(average, 300),
      });
    }
  }
  candidates.sort((a, b) => b.rough - a.rough);
  candidates = candidates.slice(0, 60);

  const scored = [];
  for (const candidate of candidates) {
    const members = candidate.list.filter(
      (el) => shown(el) && (el.tagName !== "TR" || el.querySelector("td")),
    );
    if (members.length < minCount) continue;
    const sample = members.slice(0, 6);
    let fit = 0;
    for (const key of keys) {
      let hits = 0;
      for (const item of sample) if (read(item, key)) hits++;
      fit += hits / sample.length;
    }
    fit = keys.length ? fit / keys.length : 0;
    let length = 0;
    for (const item of sample) length += textOf(item).length;
    const average = length / sample.length;
    const score =
      fit * 100 +
      Math.log2(members.length) * 6 +
      Math.min(average, 400) / 40 -
      (candidate.parent.closest(NAV) ? 30 : 0);
    scored.push({ parent: candidate.parent, members, fit, score });
  }
  if (!scored.length)
    return { container: null, rows: [], total: 0, fields: {} };
  scored.sort((a, b) => b.score - a.score);

  // An item that holds a repeated group of its own that reads as well is a
  // section of items, not an item.
  let chosen = scored[0];
  for (let moved = true; moved; ) {
    moved = false;
    for (const inner of scored) {
      if (
        inner === chosen ||
        inner.members.length < 3 ||
        inner.fit < chosen.fit - 0.01
      )
        continue;
      if (
        chosen.members.some(
          (m) => m !== inner.parent && m.contains(inner.parent),
        )
      ) {
        chosen = inner;
        moved = true;
        break;
      }
    }
  }

  const rows = [];
  const methods = {};
  for (const key of keys) methods[key.name] = {};
  for (const item of chosen.members.slice(0, limit)) {
    const values = {};
    for (const key of keys) {
      const found = read(item, key);
      if (!found) continue;
      values[key.name] = found[0];
      methods[key.name][found[1]] = (methods[key.name][found[1]] || 0) + 1;
    }
    rows.push(values);
  }
  const fields = {};
  for (const key of keys) {
    const counts = Object.entries(methods[key.name]).sort(
      (a, b) => b[1] - a[1],
    );
    fields[key.name] = counts.length ? counts[0][0] : null;
  }
  const head = chosen.members[0];
  const classes = chosen.members.map((m) => m.getAttribute("class") || "");
  const shared = classes.every((c) => c === classes[0])
    ? classes[0].trim()
    : "";
  return {
    container: {
      tag: head.tagName.toLowerCase(),
      class: shared || null,
      count: chosen.members.length,
    },
    rows,
    total: chosen.members.length,
    fields,
  };
};
