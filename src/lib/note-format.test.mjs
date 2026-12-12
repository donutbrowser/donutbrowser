import assert from "node:assert/strict";
import test from "node:test";
import {
  continueNoteList,
  insertNoteLink,
  NOTE_COLORS,
  NOTE_ICONS,
  noteHref,
  noteIcon,
  noteMatches,
  notePlainText,
  noteSummary,
  parseNote,
  parseNoteInline,
  profileNoteValue,
  toggleNoteList,
  toggleNoteMark,
} from "./note-format.ts";

const text = (value) => ({ kind: "text", text: value });

test("bold, italic and links nest, and plain text stays text", () => {
  assert.deepEqual(parseNoteInline("plain"), [text("plain")]);
  assert.deepEqual(parseNoteInline("**Paid** till _May_"), [
    { kind: "bold", children: [text("Paid")] },
    text(" till "),
    { kind: "italic", children: [text("May")] },
  ]);
  assert.deepEqual(parseNoteInline("*a **b** c*"), [
    {
      kind: "italic",
      children: [
        text("a "),
        { kind: "bold", children: [text("b")] },
        text(" c"),
      ],
    },
  ]);
  assert.deepEqual(
    parseNoteInline("see [the **shop**](https://shop.example/a)"),
    [
      text("see "),
      {
        kind: "link",
        href: "https://shop.example/a",
        children: [text("the "), { kind: "bold", children: [text("shop")] }],
      },
    ],
  );
});

test("what is not a mark stays as typed", () => {
  for (const raw of [
    "snake_case_name",
    "2*3*4",
    "** not bold **",
    "**unclosed",
    "a * b * c",
    "[label] (https://x.example)",
    "[](https://x.example)",
  ]) {
    assert.equal(notePlainText(raw), raw, raw);
  }
  assert.deepEqual(parseNoteInline("\\*literal\\*"), [text("*literal*")]);
});

test("a link goes only to http, https or mailto", () => {
  assert.equal(noteHref("https://a.example/x?y=1"), "https://a.example/x?y=1");
  assert.equal(noteHref("www.a.example"), "https://www.a.example");
  assert.equal(noteHref("me@a.example"), "mailto:me@a.example");
  for (const bad of [
    "javascript:alert(1)",
    "JaVaScRiPt:alert(1)",
    "data:text/html,<script>",
    "file:///etc/passwd",
    "https://",
    "a b",
    "",
  ]) {
    assert.equal(noteHref(bad), null, bad);
  }
  assert.deepEqual(parseNoteInline("[x](javascript:alert(1))"), [
    text("[x](javascript:alert(1))"),
  ]);
});

test("a bare address is a link without the punctuation after it", () => {
  assert.deepEqual(parseNoteInline("login at https://a.example/x."), [
    text("login at "),
    {
      kind: "link",
      href: "https://a.example/x",
      children: [text("https://a.example/x")],
    },
    text("."),
  ]);
  assert.deepEqual(parseNoteInline("(www.a.example)"), [
    text("("),
    {
      kind: "link",
      href: "https://www.a.example",
      children: [text("www.a.example")],
    },
    text(")"),
  ]);
  assert.deepEqual(parseNoteInline("nothttps://a.example"), [
    text("nothttps://a.example"),
  ]);
});

test("HTML is text, never markup", () => {
  const raw = "<img src=x onerror=alert(1)> **<b>hi</b>**";
  const blocks = parseNote(raw);
  assert.deepEqual(blocks, [
    {
      kind: "line",
      content: [
        text("<img src=x onerror=alert(1)> "),
        { kind: "bold", children: [text("<b>hi</b>")] },
      ],
    },
  ]);
});

test("lines and bullet lists keep their order", () => {
  assert.deepEqual(parseNote("Shop\n- one\n* two\n\nafter"), [
    { kind: "line", content: [text("Shop")] },
    { kind: "list", items: [[text("one")], [text("two")]] },
    { kind: "line", content: [] },
    { kind: "line", content: [text("after")] },
  ]);
  assert.equal(notePlainText("**a**\n- _b_"), "a\nb");
});

test("the summary is the first line that says something", () => {
  assert.deepEqual(noteSummary("\n  \n- **first** item\nsecond"), [
    { kind: "bold", children: [text("first")] },
    text(" item"),
  ]);
  assert.deepEqual(noteSummary(""), []);
});

test("a search finds what the note says and what it holds", () => {
  assert.equal(noteMatches("**Paid** till May", "paid till"), true);
  assert.equal(
    noteMatches("[shop](https://shop.example)", "shop.example"),
    true,
  );
  assert.equal(noteMatches("- one\n- two", "one two"), false);
  assert.equal(noteMatches("plain", "other"), false);
});

test("bold and italic toggle on the selection, line by line", () => {
  assert.deepEqual(toggleNoteMark({ text: "say hi", start: 4, end: 6 }, "**"), {
    text: "say **hi**",
    start: 6,
    end: 8,
  });
  assert.deepEqual(
    toggleNoteMark({ text: "say **hi**", start: 6, end: 8 }, "**"),
    { text: "say hi", start: 4, end: 6 },
  );
  assert.deepEqual(toggleNoteMark({ text: "a b \nc", start: 0, end: 6 }, "_"), {
    text: "_a b_ \n_c_",
    start: 0,
    end: 10,
  });
  assert.deepEqual(
    toggleNoteMark({ text: "_a b_ \n_c_", start: 0, end: 10 }, "_"),
    { text: "a b \nc", start: 0, end: 6 },
  );
  assert.deepEqual(toggleNoteMark({ text: "x", start: 1, end: 1 }, "**"), {
    text: "x****",
    start: 3,
    end: 3,
  });
  assert.deepEqual(toggleNoteMark({ text: "x****", start: 3, end: 3 }, "**"), {
    text: "x",
    start: 1,
    end: 1,
  });
});

test("a link uses the selection as its label or its address", () => {
  assert.deepEqual(insertNoteLink({ text: "go shop", start: 3, end: 7 }), {
    text: "go [shop](https://)",
    start: 10,
    end: 18,
  });
  assert.deepEqual(
    insertNoteLink({ text: "https://a.example", start: 0, end: 17 }),
    { text: "[https://a.example](https://a.example)", start: 1, end: 18 },
  );
  assert.deepEqual(insertNoteLink({ text: "go ", start: 3, end: 3 }), {
    text: "go https://",
    start: 3,
    end: 11,
  });
});

test("bullets go on and off the selected lines", () => {
  assert.deepEqual(toggleNoteList({ text: "a\nb", start: 0, end: 3 }), {
    text: "- a\n- b",
    start: 0,
    end: 7,
  });
  assert.deepEqual(toggleNoteList({ text: "- a\n- b", start: 0, end: 7 }), {
    text: "a\nb",
    start: 0,
    end: 3,
  });
  assert.deepEqual(toggleNoteList({ text: "top\nab", start: 5, end: 5 }), {
    text: "top\n- ab",
    start: 7,
    end: 7,
  });
});

test("a new line in a list continues it, and an empty item ends it", () => {
  assert.deepEqual(continueNoteList({ text: "- a", start: 3, end: 3 }), {
    text: "- a\n- ",
    start: 6,
    end: 6,
  });
  assert.deepEqual(continueNoteList({ text: "- a\n- ", start: 6, end: 6 }), {
    text: "- a\n",
    start: 4,
    end: 4,
  });
  assert.equal(continueNoteList({ text: "a", start: 1, end: 1 }), null);
});

test("names this app does not draw read as none", () => {
  assert.equal(noteIcon("star"), "star");
  assert.equal(noteIcon("rocket"), null);
  assert.deepEqual(
    profileNoteValue({ note: "x", note_icon: "bug", note_color: "plaid" }),
    { text: "x", icon: "bug", color: null },
  );
  assert.equal(NOTE_ICONS.length, 20);
  assert.equal(new Set(NOTE_ICONS).size, NOTE_ICONS.length);
  assert.equal(new Set(NOTE_COLORS).size, NOTE_COLORS.length);
});
