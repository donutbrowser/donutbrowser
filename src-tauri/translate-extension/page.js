// Runs in the extension's isolated world of a page. The page sees its text
// change and nothing else: no request, no global, no added attribute, except
// `dir` when the writing direction changes.

(() => {
  if (globalThis.donutTranslate) return;

  // The engine is faster with more text at once. The first batches are small,
  // so the page starts to change at once.
  const BATCH_ITEMS = 60;
  const BATCH_CHARS = { first: 800, most: 2000 };
  const SAMPLE_CHARS = 4000;
  const NEAR_SCREEN = "100% 0px";
  const RTL = new Set(["ar", "fa", "he", "ug", "ur"]);
  // Written without spaces between words.
  const SPACELESS = new Set(["ja", "th", "zh-Hans", "zh-Hant"]);
  // Not `title`: some pages have one on each link, and it repeats the link.
  const ATTRIBUTES = ["placeholder", "alt", "aria-label"];
  const ATTRIBUTE_SELECTOR = ATTRIBUTES.map((name) => `[${name}]`).join();
  // Content that is not prose, or that the person types.
  const SKIP = new Set(
    (
      "script style noscript template textarea code pre kbd samp var " +
      "svg math canvas iframe object embed audio video select datalist"
    ).split(" "),
  );
  const ATOMIC = new Set(
    "img input button br wbr picture meter progress".split(" "),
  );
  const HAS_LETTER = /\p{L}/u;
  const ENTITIES = { amp: "&", lt: "<", gt: ">", quot: '"', nbsp: "\u00a0" };

  const escape = (text) =>
    text.replace(/&/g, "&amp;").replace(/</g, "&lt;").replace(/>/g, "&gt;");
  const unescape = (text) =>
    text.replace(/&(?:#(\d+)|#x([\da-f]+)|(\w+));/gi, (all, dec, hex, name) => {
      if (name) return ENTITIES[name] ?? all;
      return String.fromCodePoint(dec ? Number(dec) : Number.parseInt(hex, 16));
    });

  const NOT_TRANSLATED = ".notranslate,[translate=no]";
  const SKIPPED = `${[...SKIP].join()},${NOT_TRANSLATED}`;

  const isSkipped = (element) =>
    SKIP.has(element.localName) ||
    element.translate === false ||
    element.classList.contains("notranslate") ||
    element.isContentEditable ||
    isOtherLanguage(element.getAttribute("lang"));

  /**
   * A part marked as a third language, such as a list of languages. A mark
   * the whole page has says nothing: many pages carry a wrong one.
   */
  const isOtherLanguage = (lang) =>
    Boolean(lang) &&
    normalize(lang) !== session?.from &&
    lang !== document.documentElement.lang;

  const shadowOf = (element) => {
    try {
      return chrome.dom.openOrClosedShadowRoot(element);
    } catch {
      return null;
    }
  };

  const isInline = (element) =>
    ["inline", "contents"].includes(getComputedStyle(element).display);

  /** Whether an element belongs inside a sentence. */
  const isInlineTree = (element) =>
    ATOMIC.has(element.localName) ||
    (isInline(element) &&
      !shadowOf(element) &&
      [...element.children].every(isInlineTree));

  // Units: a run of neighbouring inline nodes, or one attribute.

  let session = null;

  const newSession = (from, target) => ({
    from,
    target,
    // Text this script wrote, by node. A node with other text is the page's.
    written: new WeakMap(),
    writtenAttributes: new WeakMap(),
    undo: [],
    waiting: new Map(),
    // Elements near the screen whose text waits. The nearest is last.
    near: new Set(),
    queue: [],
    // Attributes, most of them for screen readers. Text goes first.
    later: [],
    pumping: false,
    changed: new Set(),
    settled: null,
    screen: null,
    mutations: null,
  });

  const textsIn = (node, into = []) => {
    if (node.nodeType === Node.TEXT_NODE) into.push(node);
    else if (node.nodeType === Node.ELEMENT_NODE && !isAtomic(node)) {
      for (const child of node.childNodes) textsIn(child, into);
    }
    return into;
  };

  const isAtomic = (element) =>
    ATOMIC.has(element.localName) || isSkipped(element);

  const boxOf = (node) => {
    let element = node.nodeType === Node.ELEMENT_NODE ? node : node.host;
    while (element && getComputedStyle(element).display === "contents") {
      element = element.parentElement ?? element.getRootNode().host;
    }
    return element ?? document.documentElement;
  };

  const add = (element, unit) => {
    const units = session.waiting.get(element);
    if (units) units.push(unit);
    else {
      session.waiting.set(element, [unit]);
      session.screen.observe(element);
    }
  };

  const addRun = (nodes) => {
    const texts = nodes.flatMap((node) => textsIn(node));
    const fresh = texts.filter(
      (text) =>
        HAS_LETTER.test(text.data) && session.written.get(text) !== text.data,
    );
    if (fresh.length === 0) return;
    const parent = nodes[0].parentNode;
    const box = boxOf(parent);
    if (fresh.length < texts.filter((t) => HAS_LETTER.test(t.data)).length) {
      // The page added text to a sentence that is translated already.
      for (const text of fresh) add(box, { nodes: [text] });
      return;
    }
    const hasOwnText = nodes.some(
      (node) => node.nodeType === Node.TEXT_NODE && HAS_LETTER.test(node.data),
    );
    const elements = nodes.filter((node) => node.nodeType !== Node.TEXT_NODE);
    if (!hasOwnText && elements.length > 1) {
      // Neighbours such as menu links are not one sentence.
      for (const element of elements) {
        if (textsIn(element).some((text) => HAS_LETTER.test(text.data))) {
          add(box, { nodes: [element] });
        }
      }
      return;
    }
    add(box, { nodes });
  };

  const addAttributes = (root) => {
    const elements = root.matches?.(ATTRIBUTE_SELECTOR) ? [root] : [];
    elements.push(...root.querySelectorAll(ATTRIBUTE_SELECTOR));
    for (const element of elements) {
      if (element.closest(NOT_TRANSLATED)) continue;
      for (const name of ATTRIBUTES) {
        const value = element.getAttribute(name);
        const mine = session.writtenAttributes.get(element)?.[name];
        if (value && value !== mine && HAS_LETTER.test(value)) {
          add(boxOf(element), { element, name, value });
        }
      }
    }
  };

  const walk = (container) => {
    if (container.nodeType === Node.ELEMENT_NODE) {
      if (isSkipped(container)) return;
      const shadow = shadowOf(container);
      if (shadow) watch(shadow);
    }
    let run = [];
    const flush = () => {
      if (run.length > 0) addRun(run);
      run = [];
    };
    for (const node of container.childNodes) {
      if (node.nodeType === Node.TEXT_NODE) run.push(node);
      else if (node.nodeType !== Node.ELEMENT_NODE) continue;
      else if (node.localName === "br") flush();
      else if (isInlineTree(node)) {
        run.push(node);
        // A button inside a sentence is one piece of it, with its own text.
        if (node.localName === "button") walk(node);
      } else {
        flush();
        walk(node);
      }
    }
    flush();
  };

  const watch = (root) => {
    addAttributes(root);
    walk(root);
    session.mutations.observe(root, {
      childList: true,
      characterData: true,
      subtree: true,
    });
  };

  // Text to the engine and back.

  const encode = (unit) => {
    if (unit.name) return { text: unit.value.trim(), html: false };
    if (unit.title) return { text: unit.title.trim(), html: false };
    const [only] = unit.nodes;
    if (unit.nodes.length === 1 && only.nodeType === Node.TEXT_NODE) {
      return { text: only.data.replace(/\s+/g, " ").trim(), html: false };
    }
    unit.elements = [];
    const write = (node) => {
      if (node.nodeType === Node.TEXT_NODE) {
        return escape(node.data.replace(/\s+/g, " "));
      }
      if (node.nodeType !== Node.ELEMENT_NODE) return "";
      const id = unit.elements.push(node) - 1;
      if (isAtomic(node)) return `<img id="${id}">`;
      const inner = [...node.childNodes].map(write).join("");
      return `<b id="${id}">${inner}</b>`;
    };
    return { text: unit.nodes.map(write).join("").trim(), html: true };
  };

  /** The engine's markup as a tree. It has only the tags `encode` writes. */
  const decode = (html) => {
    const root = { items: [] };
    const stack = [root];
    for (const [part, id] of html.matchAll(
      /<(?:b|img) id="(\d+)"\s*\/?>|<\/\w+>|[^<]+/g,
    )) {
      const top = stack[stack.length - 1];
      if (id !== undefined) {
        const item = { id: Number(id), items: [] };
        top.items.push(item);
        if (part.startsWith("<b")) stack.push(item);
      } else if (part.startsWith("</")) {
        if (stack.length > 1) stack.pop();
      } else {
        top.items.push(unescape(part));
      }
    }
    return root.items;
  };

  /**
   * The engine drops the space beside a piece it does not read, such as code.
   */
  const spaceAtoms = (items, elements) => {
    if (SPACELESS.has(session.target)) return items;
    const isAtom = (item) =>
      typeof item === "object" && isAtomic(elements[item.id]);
    return items.map((item, i) => {
      if (typeof item !== "string") return item;
      const before = items[i - 1];
      const after = items[i + 1];
      const start = isAtom(before) && /^[\p{L}\p{N}]/u.test(item) ? " " : "";
      const end = isAtom(after) && /[\p{L}\p{N}]$/u.test(item) ? " " : "";
      return start + item + end;
    });
  };

  const setText = (node, value) => {
    node.data = value;
    session.written.set(node, value);
  };

  const applyRun = (unit, answer) => {
    const { nodes, elements } = unit;
    if (!elements) {
      const [text] = nodes;
      const old = text.data;
      const before = old.slice(0, old.length - old.trimStart().length);
      const after = old.slice(old.trimEnd().length);
      setText(text, before + answer + after);
      const mine = text.data;
      session.undo.push(() => {
        if (text.data === mine) text.data = old;
      });
      return;
    }
    const used = new Set();
    const first = nodes[0];
    const last = nodes[nodes.length - 1];
    const parent = first.parentNode;
    // How it was, for the way back.
    const added = [];
    const siblings = [...parent.childNodes];
    const run = siblings.slice(
      siblings.indexOf(first),
      siblings.indexOf(last) + 1,
    );
    const families = [
      { parent, children: run },
      ...elements
        .filter((element) => !isAtomic(element))
        .map((element) => ({
          parent: element,
          children: [...element.childNodes],
        })),
    ];
    const texts = nodes.flatMap((node) => textsIn(node));
    const old = texts.map((text) => text.data);

    const arrange = (parent, children, items, end) => {
      const spare = children.filter((node) => node.nodeType === Node.TEXT_NODE);
      const order = spaceAtoms(items, elements).map((item) => {
        if (typeof item === "string") {
          let node = spare.shift();
          if (!node) {
            node = document.createTextNode("");
            added.push(node);
          }
          setText(node, item);
          return node;
        }
        let element = elements[item.id];
        if (used.has(item.id)) {
          // The translation splits one element in two.
          element = element.cloneNode(false);
          element.removeAttribute("id");
          added.push(element);
          arrange(element, [], item.items, null);
        } else {
          used.add(item.id);
          if (!isAtomic(element)) {
            arrange(element, [...element.childNodes], item.items, null);
          }
        }
        return element;
      });
      // Nodes stay in the page, so its own code still finds them.
      for (const node of spare) setText(node, "");
      const placed = new Set(order);
      const isElsewhere = (node) =>
        elements.includes(node) && used.has(elements.indexOf(node));
      order.push(
        ...children.filter((node) => !placed.has(node) && !isElsewhere(node)),
      );
      if (
        order.length === children.length &&
        order.every((node, i) => node === children[i])
      ) {
        return;
      }
      for (const node of order) parent.insertBefore(node, end);
    };

    const lead = /^\s/.test(first.data ?? "") ? " " : "";
    const trail = /\s$/.test(last.data ?? "") ? " " : "";
    arrange(parent, nodes, decode(lead + answer + trail), last.nextSibling);
    // An element the translation lost keeps its place, without old text.
    elements.forEach((element, id) => {
      if (used.has(id) || isAtomic(element)) return;
      for (const text of textsIn(element)) setText(text, "");
    });

    const mine = texts.map((text) => text.data);
    session.undo.push(() => {
      for (const { parent, children } of families) {
        const own = new Set(children);
        const now = [...parent.childNodes].filter((node) => own.has(node));
        if (children.every((node, i) => node === now[i])) continue;
        // Beside a node that is still there. In the page's own element,
        // none means that the page has replaced this part.
        const anchor =
          now[0] ?? added.find((node) => node.parentNode === parent) ?? null;
        if (!anchor && children === run) continue;
        const marker = document.createComment("");
        parent.insertBefore(marker, anchor);
        for (const node of children) parent.insertBefore(node, marker);
        marker.remove();
      }
      for (const node of added) node.remove();
      texts.forEach((text, i) => {
        if (text.data === mine[i]) text.data = old[i];
      });
    });
  };

  const apply = (unit, answer) => {
    if (unit.title) {
      if (document.title !== unit.title) return;
      document.title = answer;
      session.undo.push(() => {
        if (document.title === answer) document.title = unit.title;
      });
    } else if (unit.name) {
      const { element, name, value } = unit;
      if (element.getAttribute(name) !== value) return;
      element.setAttribute(name, answer);
      const written = session.writtenAttributes.get(element) ?? {};
      session.writtenAttributes.set(element, { ...written, [name]: answer });
      session.undo.push(() => {
        if (element.getAttribute(name) === answer) {
          element.setAttribute(name, value);
        }
      });
    } else {
      applyRun(unit, answer);
    }
  };

  /** Whether a unit has page text left. A changed page can add one twice. */
  const isOpen = ({ nodes, element, name, value }) => {
    if (name) return element.getAttribute(name) === value;
    if (!nodes) return true;
    return nodes
      .flatMap((node) => textsIn(node))
      .some(
        (text) =>
          HAS_LETTER.test(text.data) && session.written.get(text) !== text.data,
      );
  };

  /** Whether the page left the run as it was when it went to the engine. */
  const isIntact = ({ nodes }) => {
    if (!nodes) return true;
    const parent = nodes[0].parentNode;
    return (
      parent !== null &&
      nodes.every(
        (node, i) =>
          node.parentNode === parent &&
          (i === 0 || follows(nodes[i - 1], node)),
      )
    );
  };
  const follows = (before, node) => {
    let next = before.nextSibling;
    while (next && next !== node && next.nodeType === Node.COMMENT_NODE) {
      next = next.nextSibling;
    }
    return next === node;
  };

  /**
   * The units to take from: text near the screen, then attributes. Text and
   * attributes do not share a batch.
   */
  const nextQueue = (mayStartAttributes) => {
    const { near, waiting, queue, later, screen } = session;
    while (queue.length === 0 && near.size > 0) {
      const element = [...near].pop();
      near.delete(element);
      screen.unobserve(element);
      for (const unit of waiting.get(element) ?? []) {
        (unit.name ? later : queue).push(unit);
      }
      waiting.delete(element);
    }
    if (queue.length > 0) return queue;
    if (!mayStartAttributes) return null;
    // The text on the screen is done.
    if (later.length > 0) session.settled(true);
    return later;
  };

  const pump = async () => {
    const mine = session;
    if (mine.pumping) return;
    mine.pumping = true;
    let ok = true;
    let limit = BATCH_CHARS.first;
    while (session === mine) {
      const batch = [];
      let size = 0;
      while (batch.length < BATCH_ITEMS) {
        const queue = nextQueue(batch.length === 0);
        const unit = queue?.[0];
        if (!unit) break;
        if (!isIntact(unit) || !isOpen(unit)) {
          queue.shift();
          continue;
        }
        const item = encode(unit);
        if (batch.length > 0 && size + item.text.length > limit) break;
        size += item.text.length;
        batch.push({ unit, item });
        queue.shift();
      }
      if (batch.length === 0) break;
      // Text can come near the screen while attributes are in the engine.
      limit = batch[0].unit.name
        ? BATCH_CHARS.first
        : Math.min(limit * 2, BATCH_CHARS.most);
      const answer = await chrome.runtime
        .sendMessage({ type: "text", items: batch.map(({ item }) => item) })
        .catch(() => null);
      if (session !== mine) return;
      if (!answer?.texts) {
        ok = false;
        break;
      }
      note(mine.mutations.takeRecords());
      batch.forEach(({ unit, item }, i) => {
        const same =
          isIntact(unit) && (unit.name || encode(unit).text === item.text);
        if (same) apply(unit, answer.texts[i].trim());
        else if (unit.nodes?.[0].parentNode) {
          mine.changed.add(unit.nodes[0].parentNode);
        }
      });
      // These records are this script's own changes.
      mine.mutations.takeRecords();
      if (mine.changed.size > 0) rescan();
    }
    mine.pumping = false;
    mine.settled(ok);
  };

  // What the page changes while it is translated.

  let rescanTimer = null;
  const rescan = () => {
    clearTimeout(rescanTimer);
    rescanTimer = setTimeout(() => {
      if (!session) return;
      const roots = [...session.changed].filter((node) => node.isConnected);
      session.changed.clear();
      for (const root of roots) {
        if (roots.some((other) => other !== root && other.contains(root))) {
          continue;
        }
        if (root.nodeType === Node.ELEMENT_NODE) {
          if (root.closest(SKIPPED)) continue;
          addAttributes(root);
        }
        walk(root);
      }
    }, 100);
  };

  const note = (records) => {
    for (const { type, target, addedNodes } of records) {
      if (type === "childList" && addedNodes.length === 0) continue;
      if (
        type === "characterData" &&
        session.written.get(target) === target.data
      ) {
        continue;
      }
      let node = type === "characterData" ? target.parentNode : target;
      while (node?.nodeType === Node.ELEMENT_NODE && isInline(node)) {
        node = node.parentNode;
      }
      if (node) session.changed.add(node);
    }
    if (session.changed.size > 0) rescan();
  };

  const onScreen = (entries) => {
    // What a person scrolled past waits until they come back.
    for (const { target, isIntersecting } of entries) {
      if (!isIntersecting) session.near.delete(target);
    }
    const visible = entries
      .filter((entry) => entry.isIntersecting)
      .sort(
        (a, b) =>
          distance(b) - distance(a) ||
          b.boundingClientRect.top - a.boundingClientRect.top,
      );
    for (const { target } of visible) {
      session.near.delete(target);
      session.near.add(target);
    }
    pump();
  };
  /** Zero on the screen, then top to bottom away from it. */
  const distance = ({ boundingClientRect: box }) =>
    Math.max(0, -box.bottom, box.top - innerHeight);

  const stop = () => {
    if (!session) return;
    const { undo, mutations, screen, settled } = session;
    session = null;
    mutations.disconnect();
    screen.disconnect();
    for (const step of undo.reverse()) step();
    settled(false);
  };

  /** The title and the first text a person can see. */
  const sampleText = () => {
    const parts = [document.title];
    let size = 0;
    const walker = document.createTreeWalker(
      document.body ?? document.documentElement,
      NodeFilter.SHOW_TEXT,
    );
    while (size < SAMPLE_CHARS && walker.nextNode()) {
      const { data, parentElement } = walker.currentNode;
      const text = data.trim();
      if (!HAS_LETTER.test(text) || parentElement?.closest(SKIPPED)) continue;
      if (parentElement?.checkVisibility() === false) continue;
      parts.push(text);
      size += text.length;
    }
    return parts.join("\n");
  };

  globalThis.donutTranslate = {
    /** The language of the page's text, or `null`. */
    async language() {
      const { isReliable, languages } = await chrome.i18n.detectLanguage(
        sampleText(),
      );
      const [best] = languages;
      const declared = document.documentElement.lang;
      if (best && best.language !== "und" && (isReliable || !declared)) {
        return normalize(best.language);
      }
      return declared ? normalize(declared) : null;
    },

    /** Resolves when the text on the screen is done: false on a failure. */
    start(from, target) {
      if (session?.from === from && session.target === target) return true;
      stop();
      session = newSession(from, target);
      const mine = session;
      const first = new Promise((resolve) => {
        mine.settled = resolve;
      });
      mine.screen = new IntersectionObserver(onScreen, {
        rootMargin: NEAR_SCREEN,
      });
      mine.mutations = new MutationObserver(note);
      if (window === top && HAS_LETTER.test(document.title)) {
        mine.queue.push({ title: document.title });
      }
      const page = document.documentElement;
      const direction = RTL.has(target) ? "rtl" : "ltr";
      if (getComputedStyle(page).direction !== direction) {
        const old = page.getAttribute("dir");
        page.setAttribute("dir", direction);
        mine.undo.push(() => {
          if (old === null) page.removeAttribute("dir");
          else page.setAttribute("dir", old);
        });
      }
      if (document.body) watch(document.body);
      if (mine.waiting.size === 0) pump();
      return first;
    },

    stop,
  };

  const normalize = (code) => {
    const [language, ...rest] = code.toLowerCase().split(/[-_]/);
    if (language === "zh") {
      return rest.some((part) => ["hant", "tw", "hk", "mo"].includes(part))
        ? "zh-Hant"
        : "zh-Hans";
    }
    return { iw: "he", no: "nb", nn: "nb", fil: "tl" }[language] ?? language;
  };
})();
