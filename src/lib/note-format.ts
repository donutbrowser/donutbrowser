/**
 * Profile notes: the Markdown subset they are written in, the icons and
 * colors they wear, and the edits the editor's toolbar makes.
 *
 * The subset is what a short note needs and what still reads well as plain
 * text in an app that does not draw it: `**bold**`, `_italic_` or `*italic*`,
 * `[label](https://...)` and bare `https://` links, line breaks, and `- `
 * bullet lists. There is no HTML: parsing gives a tree of text that the
 * caller draws with React, which escapes it, and a link is kept only when it
 * goes to http, https or mailto.
 *
 * The icon and color names are in the same order in
 * `src-tauri/src/profile/note.rs`, whose tests read this file. Free of
 * runtime imports, so `note-format.test.mjs` loads it directly.
 */

export const NOTE_ICONS = [
  "star",
  "flag",
  "alert",
  "check",
  "clock",
  "dollar",
  "lock",
  "user",
  "bug",
  "heart",
  "fire",
  "pin",
  "bookmark",
  "key",
  "mail",
  "phone",
  "cart",
  "ban",
  "zap",
  "info",
] as const;

export type NoteIcon = (typeof NOTE_ICONS)[number];

export const NOTE_COLORS = [
  "primary",
  "success",
  "warning",
  "destructive",
  "chart-1",
  "chart-2",
  "chart-3",
  "chart-4",
  "chart-5",
] as const;

export type NoteColor = (typeof NOTE_COLORS)[number];

/** A note as the editor holds it. */
export interface ProfileNoteValue {
  readonly text: string;
  readonly icon: NoteIcon | null;
  readonly color: NoteColor | null;
}

/** The stored name as an icon this app draws, or null (a newer app's name too). */
export function noteIcon(value: string | null | undefined): NoteIcon | null {
  return NOTE_ICONS.find((icon) => icon === value) ?? null;
}

export function noteColor(value: string | null | undefined): NoteColor | null {
  return NOTE_COLORS.find((color) => color === value) ?? null;
}

export function profileNoteValue(profile: {
  note?: string | null;
  note_icon?: string | null;
  note_color?: string | null;
}): ProfileNoteValue {
  return {
    text: profile.note ?? "",
    icon: noteIcon(profile.note_icon),
    color: noteColor(profile.note_color),
  };
}

/** The value as the backend stores it: trimmed, so the two compare equal. */
export function tidyNoteValue(value: ProfileNoteValue): ProfileNoteValue {
  return { ...value, text: value.text.trim() };
}

export function sameNoteValue(a: ProfileNoteValue, b: ProfileNoteValue) {
  return a.text === b.text && a.icon === b.icon && a.color === b.color;
}

export function isEmptyNoteValue(value: ProfileNoteValue): boolean {
  return value.text.trim() === "" && !value.icon && !value.color;
}

export type NoteInline =
  | { readonly kind: "text"; readonly text: string }
  | {
      readonly kind: "bold" | "italic";
      readonly children: readonly NoteInline[];
    }
  | {
      readonly kind: "link";
      readonly href: string;
      readonly children: readonly NoteInline[];
    };

export type NoteBlock =
  | { readonly kind: "line"; readonly content: readonly NoteInline[] }
  | {
      readonly kind: "list";
      readonly items: readonly (readonly NoteInline[])[];
    };

const LIST_ITEM = /^\s*[-*•]\s+(.*)$/;
const ESCAPABLE = new Set(["\\", "*", "_", "[", "]", "(", ")", "-"]);
const SPACE = /\s/;
const WORD = /[\p{L}\p{N}]/u;
const EMAIL = /^[^\s@/:]+@[^\s@/:]+\.[^\s@/:]+$/;
const BARE_URL = /^(?:https?:\/\/|www\.)[^\s<>]+/i;
const TRAILING_PUNCTUATION = /[.,;:!?'"]$/;

/**
 * Where a link may go: an http(s) or mailto address, with `www.` and a bare
 * email address made whole. Anything else, `javascript:` above all, is null.
 */
export function noteHref(raw: string): string | null {
  const value = raw.trim();
  if (value === "" || SPACE.test(value)) return null;
  if (/^www\./i.test(value)) return noteHref(`https://${value}`);
  if (EMAIL.test(value)) return `mailto:${value}`;
  if (!/^(?:https?:\/\/|mailto:)/i.test(value)) return null;
  try {
    const url = new URL(value);
    if (url.protocol === "mailto:") return url.pathname ? value : null;
    return url.hostname ? value : null;
  } catch {
    return null;
  }
}

function closingBold(src: string, from: number): number {
  if (from >= src.length || SPACE.test(src[from])) return -1;
  for (let j = from; j < src.length; j++) {
    if (src[j] === "\\") {
      j++;
      continue;
    }
    if (
      src.startsWith("**", j) &&
      j > from &&
      !SPACE.test(src[j - 1]) &&
      src[j + 2] !== "*"
    ) {
      return j;
    }
  }
  return -1;
}

function opensEmphasis(src: string, at: number, marker: string): boolean {
  const next = src[at + 1];
  if (next === undefined || SPACE.test(next) || next === marker) return false;
  // `snake_case_names` and `2*3*4` stay as they are.
  const before = src[at - 1];
  return before === undefined || !WORD.test(before);
}

function closingEmphasis(src: string, from: number, marker: string): number {
  for (let j = from; j < src.length; j++) {
    if (src[j] === "\\") {
      j++;
      continue;
    }
    if (marker === "*" && src.startsWith("**", j)) {
      const end = closingBold(src, j + 2);
      if (end > 0) {
        j = end + 1;
        continue;
      }
    }
    if (src[j] !== marker || SPACE.test(src[j - 1])) continue;
    const after = src[j + 1];
    if (after === undefined || !WORD.test(after)) return j;
  }
  return -1;
}

function linkAt(
  src: string,
  at: number,
): { label: string; href: string; end: number } | null {
  let close = -1;
  for (let j = at + 1; j < src.length; j++) {
    if (src[j] === "\\") {
      j++;
      continue;
    }
    if (src[j] === "[") return null;
    if (src[j] === "]") {
      close = j;
      break;
    }
  }
  if (close <= at + 1 || src[close + 1] !== "(") return null;
  let depth = 0;
  for (let j = close + 2; j < src.length; j++) {
    if (src[j] === "(") depth++;
    if (src[j] === ")") {
      if (depth === 0) {
        const href = noteHref(src.slice(close + 2, j));
        if (!href) return null;
        return { label: src.slice(at + 1, close), href, end: j + 1 };
      }
      depth--;
    }
  }
  return null;
}

function bareUrlAt(src: string, at: number): string | null {
  const before = src[at - 1];
  if (before !== undefined && !SPACE.test(before) && before !== "(") {
    return null;
  }
  const match = BARE_URL.exec(src.slice(at));
  if (!match) return null;
  let url = match[0];
  for (;;) {
    if (TRAILING_PUNCTUATION.test(url)) {
      url = url.slice(0, -1);
      continue;
    }
    const opens = url.split("(").length;
    const closes = url.split(")").length;
    if (url.endsWith(")") && closes > opens) {
      url = url.slice(0, -1);
      continue;
    }
    break;
  }
  return noteHref(url) ? url : null;
}

/** One line's inline formatting. Total: every input parses. */
export function parseNoteInline(src: string): NoteInline[] {
  const out: NoteInline[] = [];
  let text = "";
  const flush = () => {
    if (text) out.push({ kind: "text", text });
    text = "";
  };
  let i = 0;
  while (i < src.length) {
    const c = src[i];
    if (c === "\\" && ESCAPABLE.has(src[i + 1])) {
      text += src[i + 1];
      i += 2;
      continue;
    }
    if (c === "*" && src[i + 1] === "*") {
      const end = closingBold(src, i + 2);
      if (end < 0) {
        text += "**";
        i += 2;
        continue;
      }
      flush();
      out.push({
        kind: "bold",
        children: parseNoteInline(src.slice(i + 2, end)),
      });
      i = end + 2;
      continue;
    }
    if ((c === "*" || c === "_") && opensEmphasis(src, i, c)) {
      const end = closingEmphasis(src, i + 1, c);
      if (end > i + 1) {
        flush();
        out.push({
          kind: "italic",
          children: parseNoteInline(src.slice(i + 1, end)),
        });
        i = end + 1;
        continue;
      }
    }
    if (c === "[") {
      const link = linkAt(src, i);
      if (link) {
        flush();
        out.push({
          kind: "link",
          href: link.href,
          children: parseNoteInline(link.label),
        });
        i = link.end;
        continue;
      }
    }
    if (c === "h" || c === "H" || c === "w" || c === "W") {
      const url = bareUrlAt(src, i);
      if (url) {
        flush();
        out.push({
          kind: "link",
          href: noteHref(url) ?? url,
          children: [{ kind: "text", text: url }],
        });
        i += url.length;
        continue;
      }
    }
    text += c;
    i++;
  }
  flush();
  return out;
}

/** The note as lines and bullet lists. A blank line stays as an empty line. */
export function parseNote(text: string): NoteBlock[] {
  const blocks: NoteBlock[] = [];
  for (const line of text.split(/\r?\n/)) {
    const item = LIST_ITEM.exec(line);
    const last = blocks[blocks.length - 1];
    if (item) {
      const content = parseNoteInline(item[1]);
      if (last?.kind === "list") {
        blocks[blocks.length - 1] = {
          kind: "list",
          items: [...last.items, content],
        };
      } else {
        blocks.push({ kind: "list", items: [content] });
      }
      continue;
    }
    blocks.push({ kind: "line", content: parseNoteInline(line) });
  }
  return blocks;
}

function inlineText(nodes: readonly NoteInline[]): string {
  return nodes
    .map((node) =>
      node.kind === "text" ? node.text : inlineText(node.children),
    )
    .join("");
}

/** What the note says without its marks, one line per line or item. */
export function notePlainText(text: string): string {
  return parseNote(text)
    .flatMap((block) =>
      block.kind === "line"
        ? [inlineText(block.content)]
        : block.items.map((item) => inlineText(item)),
    )
    .join("\n");
}

/** The first line that says something, as the profile list shows it. */
export function noteSummary(text: string): NoteInline[] {
  for (const line of text.split(/\r?\n/)) {
    if (line.trim() === "") continue;
    const item = LIST_ITEM.exec(line);
    return parseNoteInline(item ? item[1] : line.trim());
  }
  return [];
}

/** Whether a search finds the note: in what it says, or in its raw text. */
export function noteMatches(text: string, lowercaseQuery: string): boolean {
  const lower = text.toLowerCase();
  if (lower.includes(lowercaseQuery)) return true;
  // Only a note with marks reads differently from its raw text.
  if (!/[*_[\\]/.test(text)) return false;
  return notePlainText(text).toLowerCase().includes(lowercaseQuery);
}

/** The textarea's text and selection, which every toolbar edit maps. */
export interface NoteSelection {
  readonly text: string;
  readonly start: number;
  readonly end: number;
}

function replaceRange(
  sel: NoteSelection,
  from: number,
  to: number,
  insert: string,
  select: [number, number],
): NoteSelection {
  return {
    text: sel.text.slice(0, from) + insert + sel.text.slice(to),
    start: from + select[0],
    end: from + select[1],
  };
}

function wrapLine(line: string, marker: string): string {
  const lead = line.length - line.trimStart().length;
  const trail = line.length - line.trimEnd().length;
  const body = line.trim();
  if (body === "") return line;
  return `${line.slice(0, lead)}${marker}${body}${marker}${line.slice(line.length - trail)}`;
}

function isWrapped(line: string, marker: string): boolean {
  const body = line.trim();
  return (
    body.length > marker.length * 2 &&
    body.startsWith(marker) &&
    body.endsWith(marker)
  );
}

function unwrapLine(line: string, marker: string): string {
  const lead = line.length - line.trimStart().length;
  const trail = line.length - line.trimEnd().length;
  const body = line.trim();
  return `${line.slice(0, lead)}${body.slice(marker.length, body.length - marker.length)}${line.slice(line.length - trail)}`;
}

/**
 * Bold (`**`) or italic (`_`) on, or off when the selection already has it.
 * Each selected line is wrapped on its own, since a mark ends at a line
 * break. With nothing selected, the marks go in with the caret between them.
 */
export function toggleNoteMark(
  sel: NoteSelection,
  marker: "**" | "_",
): NoteSelection {
  const { text, start, end } = sel;
  const m = marker.length;
  if (start === end) {
    if (
      text.slice(start - m, start) === marker &&
      text.slice(start, start + m) === marker
    ) {
      return replaceRange(sel, start - m, start + m, "", [0, 0]);
    }
    return replaceRange(sel, start, end, marker + marker, [m, m]);
  }
  if (
    text.slice(start - m, start) === marker &&
    text.slice(end, end + m) === marker &&
    !text.slice(start, end).includes("\n")
  ) {
    const inner = text.slice(start, end);
    return replaceRange(sel, start - m, end + m, inner, [0, inner.length]);
  }
  const lines = text.slice(start, end).split("\n");
  const filled = lines.filter((line) => line.trim() !== "");
  const off = filled.length > 0 && filled.every((l) => isWrapped(l, marker));
  if (lines.length === 1 && !off && filled.length === 1) {
    // The selection stays on the words, so the same button takes it off.
    const lead = lines[0].length - lines[0].trimStart().length;
    const body = lines[0].trim().length;
    const changed = wrapLine(lines[0], marker);
    return replaceRange(sel, start, end, changed, [lead + m, lead + m + body]);
  }
  const changed = lines
    .map((line) => (off ? unwrapLine(line, marker) : wrapLine(line, marker)))
    .join("\n");
  return replaceRange(sel, start, end, changed, [0, changed.length]);
}

/**
 * A link: selected text becomes its label with `https://` selected for the
 * address, a selected address gets a label to type, and with nothing selected
 * `https://` goes in, since a bare address is a link already.
 */
export function insertNoteLink(sel: NoteSelection): NoteSelection {
  const { text, start, end } = sel;
  const chosen = text.slice(start, end);
  const trimmed = chosen.trim();
  if (trimmed === "" || trimmed.includes("\n")) {
    return replaceRange(sel, start, end, "https://", [0, 8]);
  }
  if (noteHref(trimmed)) {
    const insert = `[${trimmed}](${trimmed})`;
    return replaceRange(sel, start, end, insert, [1, 1 + trimmed.length]);
  }
  const insert = `[${trimmed}](https://)`;
  const at = trimmed.length + 3;
  return replaceRange(sel, start, end, insert, [at, at + 8]);
}

function lineBounds(text: string, start: number, end: number) {
  const from = text.lastIndexOf("\n", start - 1) + 1;
  const next = text.indexOf("\n", Math.max(end - (end > start ? 1 : 0), from));
  return { from, to: next < 0 ? text.length : next };
}

/** Bullets on the selected lines, or off when they all have them. */
export function toggleNoteList(sel: NoteSelection): NoteSelection {
  const { from, to } = lineBounds(sel.text, sel.start, sel.end);
  const lines = sel.text.slice(from, to).split("\n");
  const filled = lines.filter((line) => line.trim() !== "");
  const off = filled.length > 0 && filled.every((l) => LIST_ITEM.test(l));
  const changed = lines
    .map((line) => {
      if (off) return line.replace(/^(\s*)[-*•]\s+/, "$1");
      if (line.trim() === "" && lines.length > 1) return line;
      return LIST_ITEM.test(line) ? line : `- ${line}`;
    })
    .join("\n");
  if (lines.length === 1 && sel.start === sel.end) {
    const caret = sel.start + (changed.length - (to - from));
    return {
      text: sel.text.slice(0, from) + changed + sel.text.slice(to),
      start: Math.max(from, caret),
      end: Math.max(from, caret),
    };
  }
  return replaceRange(sel, from, to, changed, [0, changed.length]);
}

/**
 * A new line that keeps a bullet list going, or ends it on an empty item.
 * Null when the caret is not in a list item: a plain line break is right.
 */
export function continueNoteList(sel: NoteSelection): NoteSelection | null {
  if (sel.start !== sel.end) return null;
  const { from, to } = lineBounds(sel.text, sel.start, sel.end);
  const line = sel.text.slice(from, to);
  const marker = /^(\s*[-*•]\s+)/.exec(line);
  if (!marker) return null;
  if (line.trim().length <= 1) {
    return replaceRange(sel, from, to, "", [0, 0]);
  }
  const insert = `\n${marker[1]}`;
  return replaceRange(sel, sel.start, sel.end, insert, [
    insert.length,
    insert.length,
  ]);
}
