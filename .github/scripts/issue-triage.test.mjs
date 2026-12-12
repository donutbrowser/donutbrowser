import assert from "node:assert/strict";
import { execFileSync } from "node:child_process";
import fs from "node:fs";
import http from "node:http";
import os from "node:os";
import path from "node:path";
import test from "node:test";
import { fileURLToPath } from "node:url";
import { issueLine, reviewLine } from "./bot-text.mjs";
import {
  AREAS,
  buildSystemPrompt,
  buildUserPrompt,
  decide,
  planRound,
} from "./issue-triage.mjs";
import { renderReview } from "./pr-review.mjs";
import {
  contextTexts,
  downloadLog,
  logAttachmentUrls,
  logDigest,
  otherIssuesOs,
  parseFields,
  readConversation,
  readFacts,
  readLogs,
  triageMarker,
  triageQuestions,
} from "./triage-context.mjs";

const BUG = `### What happened?

The profile does not start.

### Steps to reproduce

1. Click Launch

### Platform

Windows: installer

### Donut Browser version

0.35.2

### Wayfern version

unknown

### Last version that worked

_No response_

### Error logs or screenshots

_No response_

### Did you use AI to write this report?

No`;

const LATEST = "v0.36.0";
const facts = (body = BUG, extra = {}) =>
  readFacts({ body, latestVersion: LATEST, ...extra });
const plan = (result, extra = {}) =>
  decide({
    result: { action: "keep", kind: "bug", ...result },
    facts: facts(),
    issueText: "title\nbody",
    ...extra,
  });
const field = (name, value) =>
  BUG.replace(new RegExp(`(### ${name}\\n\\n)[^\\n]*`, "u"), `$1${value}`);
const comment = (id, login, body, extra = {}) => ({
  id,
  user: { login, type: login.endsWith("[bot]") ? "Bot" : "User" },
  author_association: "NONE",
  body,
  ...extra,
});

const ROUND_ONE = [
  "Thanks for opening your first issue!",
  "",
  "Needed to continue:",
  `1. ${"Which operating system do you use?"}`,
  "2. Does a new profile with no proxy start? It shows whether the proxy fails.",
  "3. Which antivirus runs on this computer?",
  "",
  triageMarker(1, 0),
].join("\n");

test("the issue form is read without a model", () => {
  assert.equal(parseFields(BUG)["Wayfern version"], "unknown");
  const read = facts();
  assert.equal(read.template, "bug");
  assert.equal(read.os, "windows");
  assert.equal(read.osSource, "the form");
  assert.equal(read.platform, "Windows: installer");
  assert.equal(read.version, "behind");
  assert.equal(read.reportedVersion, "0.35.2");
  assert.equal(read.latestVersion, "0.36.0");
  assert.equal(read.lastWorking, "");
  assert.equal(read.hasLogs, false);
  assert.equal(read.hasAttachment, false);
  const legacy = facts(
    BUG.replace("### Platform", "### Operating System")
      .replace("0.35.2", "nightly-2026-11-01")
      .replace(
        "### Error logs or screenshots\n\n_No response_",
        "### Error logs or screenshots\n\n[ERROR] boom",
      ),
  );
  assert.equal(legacy.os, "windows");
  assert.equal(legacy.version, "nightly");
  assert.equal(legacy.hasLogs, true);
});

// #711 wrote "0.36"; #729 wrote "all"; #723 "dev-0.37.0" on a source build.
test("a short, vague or self-built version is not asked again", () => {
  assert.equal(
    facts(field("Donut Browser version", "0.36")).version,
    "current",
  );
  const short = facts(field("Donut Browser version", "0.35"));
  assert.equal(short.version, "behind");
  assert.equal(short.reportedVersion, "0.35");
  assert.equal(facts(field("Donut Browser version", "all")).version, "current");
  const dev = facts(
    field("Platform", "Built from source").replace(
      "0.35.2",
      "Donut Browser dev-0.37.0",
    ),
  );
  assert.equal(dev.version, "nightly");
  assert.equal(dev.os, "unknown");
  const result = decide({
    result: { action: "keep", kind: "bug", logs: "no" },
    facts: facts(field("Donut Browser version", "all")),
    issueText: "",
  });
  assert.equal(result.comment, "");
});

// #737 and #710 gave both in free text; the bot asked for both anyway.
test("versions and OS in free text count", () => {
  const body = `## Summary\n\nIt crashes on exit.\n\n## Environment\n\n- OS: Arch Linux, KDE Plasma on Wayland\n- **Donut Browser:** 0.36.0\n- Wayfern: 158.0.8127.39`;
  const read = facts(body);
  assert.equal(read.template, "none");
  assert.equal(read.os, "linux");
  assert.equal(read.reportedVersion, "0.36.0");
  assert.equal(read.version, "current");
  const titleOnly = readFacts({
    title: "Wayfern 158 (Linux): crash on exit",
    body: "Steps: launch, close. Donut_0.35.2_x64-setup.exe",
    latestVersion: LATEST,
  });
  assert.equal(titleOnly.os, "linux");
  assert.equal(titleOnly.version, "behind");
  // A reply to the bot's questions answers them too.
  const replied = facts(
    field("Platform", "Built from source").replace("0.35.2", "?"),
    {
      replies: ["1. v 0.36.0\n2. linux"],
    },
  );
  assert.equal(replied.os, "linux");
  assert.equal(replied.osSource, "a reply");
  assert.equal(replied.version, "current");
  // "windows" alone is a word, not an OS, in free text.
  assert.equal(
    readFacts({
      body: "Two browser windows open at once",
      latestVersion: LATEST,
    }).os,
    "unknown",
  );
});

// #721 and #722 pasted logs that named the cause; the model never saw them.
test("pasted logs give facts and a digest of their problems", () => {
  const app = [
    '[2026-12-06 11:34:59.782][app][INFO] Donut started version=v0.37.0 os="Windows 11 Pro" arch=x86_64 pid=19392 tz=+03:00 portable=false data_dir=~/AppData\\Local\\DonutBrowser',
    '[2026-12-06 11:35:04.229][api_client][WARN] Wayfern version fetch failed err="error sending request for url (https://donutbrowser.com/wayfern.json)"',
    '[2026-12-06 11:35:05.000][downloader][ERROR] Browser download failed browser=wayfern err="Please accept Wayfern Terms and Conditions before downloading browsers" pid=1',
    '[2026-12-06 11:35:06.000][downloader][ERROR] Browser download failed browser=wayfern err="Please accept Wayfern Terms and Conditions before downloading browsers" pid=2',
    "[2026-12-06 11:35:07.000][sync::scheduler][INFO] Sync recovered profile=5c1e2f3a-6ca1-4770-986f-ceaea885f4b0",
  ].join("\n");
  const logs = readLogs(app);
  assert.equal(logs.version, "0.37.0");
  assert.equal(logs.os, "Windows 11 Pro");
  assert.deepEqual(logDigest(logs.problems), [
    'ERROR downloader: Browser download failed browser=wayfern err="Please accept Wayfern Terms and Conditions before downloading browsers" pid=N (x2)',
    'WARN api_client: Wayfern version fetch failed err="error sending request for url (https://<redacted>"',
  ]);

  // The log viewer's copy and the "Copy logs" bundle.
  const viewer = readLogs(
    '21:00:20.294\nerror\ndownloader Browser download failed err="boom"\n21:00:21.000\ninfo\napp fine',
  );
  assert.deepEqual(viewer.problems, [
    {
      level: "ERROR",
      target: "downloader",
      message: 'Browser download failed err="boom"',
    },
  ]);
  const bundle = readLogs(
    "===== facts =====\napp=v0.37.2 os=Linux arch=x86_64 install=manual auto_updates=on\nWARN wayfern_manager Fingerprint generation refused",
  );
  assert.equal(bundle.version, "0.37.2");
  const older = readLogs(
    'app=v0.37.2 os=Linux arch=x86_64 install=deb\n[2026-11-01 10:00:00.000][app][INFO] Donut started version=v0.36.0 os="Ubuntu 24.04" arch=x86_64',
  );
  assert.equal(older.version, "0.37.2");
  assert.equal(bundle.install, "manual");
  assert.equal(bundle.problems.length, 1);

  const read = facts(
    field("Donut Browser version", "newest").replace(
      "### Error logs or screenshots\n\n_No response_",
      `### Error logs or screenshots\n\n${app}`,
    ),
  );
  assert.equal(read.hasLogs, true);
  assert.equal(read.reportedVersion, "0.37.0");
  assert.equal(read.versionSource, "the logs");
  assert.equal(read.logDigest.length, 2);
  const user = buildUserPrompt({
    title: "t",
    body: "b",
    facts: read,
    candidates: [],
  });
  assert.match(user, /Please accept Wayfern Terms/u);
  assert.doesNotMatch(user, /5c1e2f3a|donutbrowser\.com\/wayfern/u);
});

test("only log files on GitHub's own file host are fetched", async () => {
  assert.deepEqual(
    logAttachmentUrls([
      "[DonutBrowser.log](https://github.com/user-attachments/files/34928349/DonutBrowser.log)",
      "https://github.com/user-attachments/files/1/notes.txt and https://github.com/user-attachments/files/2/shot.png",
      "https://evil.example/user-attachments/files/3/a.log https://github.com/user-attachments/files/34928349/DonutBrowser.log",
    ]),
    [
      "https://github.com/user-attachments/files/34928349/DonutBrowser.log",
      "https://github.com/user-attachments/files/1/notes.txt",
    ],
  );
  const server = http.createServer((_, response) => response.end("[log]"));
  await new Promise((resolve) => server.listen(0, "127.0.0.1", resolve));
  try {
    const { port } = server.address();
    assert.equal(await downloadLog(`http://127.0.0.1:${port}/a.log`), "");
  } finally {
    server.close();
  }
  const attached = facts(BUG, {
    attachedLogs: [
      '[2026-11-08 10:56:33.614][app][INFO] Donut started version=v0.36.0 os="Windows 10 Pro" arch=x86_64',
    ],
  });
  assert.equal(attached.hasLogs, true);
  assert.equal(attached.version, "current");
});

test("a complete issue from a returning author gets no comment", () => {
  const body = BUG.replace("0.35.2", "0.36.0");
  const result = decide({
    result: { action: "keep", kind: "bug", areas: ["launch"], logs: "no" },
    facts: facts(body),
    issueText: body,
  });
  assert.equal(result.comment, "");
  assert.deepEqual(result.addLabels, ["bug", "area:launch", "os:windows"]);
});

test("the comment is the thanks, the answer, three questions, related issues", () => {
  const result = plan(
    {
      areas: ["proxy", "nonsense"],
      logs: "copy",
      answer: "This error occurs when software intercepts local connections.",
      questions: [
        {
          ask: "Does the proxy check in the app pass?",
          why: "It shows whether the proxy answers at all",
        },
        "1. Does the proxy check in the app pass?",
        "Which antivirus runs on this computer?",
        "Does a new profile with no proxy start?",
      ],
      related: [12, 999, 13, 14],
    },
    {
      firstTime: true,
      labels: ["enhancement"],
      candidates: [12, 13, 14].map((number) => ({ number })),
      seen: 41,
    },
  );
  assert.equal(
    result.comment,
    [
      "Thanks for opening your first issue!",
      "",
      "This error occurs when software intercepts local connections.",
      "",
      "Needed to continue:",
      "1. Does this occur in v0.36.0? You reported 0.35.2.",
      "2. Does the proxy check in the app pass? It shows whether the proxy answers at all.",
      "3. Paste the logs: Settings → Advanced → Copy logs.",
      "",
      "Possibly related: #12, #13.",
      "",
      "<!-- donut-triage round=1 seen=41 -->",
    ].join("\n"),
  );
  assert.deepEqual(result.addLabels, [
    "bug",
    "area:proxy",
    "os:windows",
    "needs-info",
  ]);
  assert.deepEqual(result.removeLabels, ["enhancement"]);
});

test("an app that does not start gets the log file of its OS", () => {
  const result = plan({ logs: "file" });
  assert.match(result.comment, /%LOCALAPPDATA%\\com\.donutbrowser\\logs/u);
  assert.doesNotMatch(result.comment, /Library\/Logs|\.local\/share/u);
});

// #735 was asked for the last version that worked with no regression claimed.
test("what the bot must never say is dropped", () => {
  const banned = [
    "The likely cause is the proxy worker, can you confirm?",
    "Is `proxy_server.rs` involved in this?",
    "Thanks for the well-documented report, which proxy do you use?",
    "What is your proxy password?",
    "Is the subscription check failing for you?",
    "Does https://evil.example/page show the same result?",
    "Paste the logs here?",
    "Which Donut Browser version is this?",
    "What is the last Donut Browser version where this worked?",
  ];
  const result = plan({ logs: "no", questions: banned, answer: banned[0] });
  assert.equal(
    result.comment,
    "Needed to continue:\n1. Does this occur in v0.36.0? You reported 0.35.2.\n\n<!-- donut-triage round=1 seen=0 -->",
  );
  assert.equal(
    issueLine("ping @zhom and **read** this"),
    "ping zhom and read this",
  );
  assert.equal(
    issueLine("See https://donutbrowser.com/docs/self-hosting for the steps."),
    "See https://donutbrowser.com/docs/self-hosting for the steps.",
  );
  assert.equal(issueLine("a\nb\n\n- c ".repeat(80)).length, 240);
  const regression = plan({
    regression: true,
    questions: ["What is the last version that worked?"],
  });
  assert.match(regression.comment, /last version that worked/u);
  const screenshot = decide({
    result: {
      action: "keep",
      kind: "bug",
      questions: ["Attach a screenshot of the error."],
    },
    facts: facts(
      BUG.replace("1. Click Launch", '1. Click Launch\n<img src="x">'),
    ),
    issueText: "",
  });
  assert.doesNotMatch(screenshot.comment, /screenshot/iu);
});

// #735 and #736: "Built from source", and the reporter had answered "linux"
// to the bot on #723.
test("the reporter's OS on their other issues counts", () => {
  const answered = {
    body: field("Platform", "Built from source"),
    comments: [
      comment(1, "github-actions[bot]", ROUND_ONE),
      comment(2, "alice", "1. linux\n2. not\n3. custom theme"),
    ],
  };
  const formOnly = { body: field("Platform", "Linux: deb"), comments: [] };
  assert.equal(otherIssuesOs([answered, formOnly], "alice"), "linux");
  assert.equal(otherIssuesOs([answered], "bob"), "unknown");
  assert.equal(
    otherIssuesOs([answered, { body: BUG, comments: [] }], "alice"),
    "unknown",
  );
  const read = facts(field("Platform", "Built from source"), {
    earlierOs: "linux",
  });
  assert.equal(read.os, "linux");
  assert.equal(read.osSource, "the reporter's other issues");
  assert.equal(facts(BUG, { earlierOs: "linux" }).os, "windows");
});

// #736: "Built from source", and the reporter had said "linux" on #735.
test("a fact the model finds counts only with words from the text", () => {
  const source = facts(field("Platform", "Built from source"));
  const context =
    "## The reporter's other issues\n#735 [open] parse\nreporter replied: 1. yes 2. linux 3. -";
  const found = decide({
    result: { action: "keep", kind: "bug", os: "linux", os_quote: "2. linux" },
    facts: source,
    issueText: "",
    context,
  });
  assert.doesNotMatch(found.comment, /operating system/u);
  assert.ok(found.addLabels.includes("os:linux"));
  for (const [os, quote] of [
    ["linux", "I use linux"],
    ["macos", "2. linux"],
    ["linux", null],
  ]) {
    const invented = decide({
      result: { action: "keep", kind: "bug", os, os_quote: quote },
      facts: source,
      issueText: "",
      context,
    });
    assert.match(invented.comment, /Which operating system do you use\?/u);
  }
  const version = decide({
    result: {
      action: "keep",
      kind: "bug",
      app_version: "0.35.9",
      app_version_quote: "running 0.35.9 here",
    },
    facts: facts(field("Donut Browser version", "?")),
    issueText: "",
    context: "I am running 0.35.9 here.",
  });
  assert.match(
    version.comment,
    /Does this occur in v0\.36\.0\? You reported 0\.35\.9\./u,
  );
});

test("a delete needs the author's own words", () => {
  const issueText = "Garbage   project\nthe dev is an IDIOT";
  const real = plan(
    { action: "delete", insult_quote: "the dev is an idiot" },
    { issueText },
  );
  assert.equal(real.action, "delete");
  assert.equal(real.insultQuote, "the dev is an idiot");
  const invented = plan(
    { action: "delete", insult_quote: "you are all fools" },
    { issueText },
  );
  assert.equal(invented.action, "keep");
  assert.equal(invented.degraded.length, 1);
});

test("a close says what is missing and nothing else", () => {
  const result = plan({
    action: "close",
    close_reasons: ["What went wrong.", "what went wrong"],
    questions: ["Which page?"],
  });
  assert.equal(result.comment, "");
  assert.deepEqual(result.addLabels, []);
  assert.match(
    result.closeComment,
    /^Closed: .*\n\nMissing:\n- What went wrong\.\n\n/u,
  );
});

test("a maintainer's issue gets labels only and is never closed", () => {
  const result = plan(
    { action: "close", areas: ["sync"], questions: ["Cloud or self-hosted?"] },
    { maintainer: true, firstTime: true },
  );
  assert.equal(result.action, "keep");
  assert.equal(result.comment, "");
  assert.deepEqual(result.addLabels, ["bug", "area:sync", "os:windows"]);
});

test("with no model answer nothing is closed and only facts are asked", () => {
  const result = decide({ result: null, facts: facts(), issueText: "" });
  assert.equal(result.action, "keep");
  assert.match(
    result.comment,
    /^Needed to continue:\n1\. Does this occur in v0\.36\.0\? You reported 0\.35\.2\.\n\n<!--/u,
  );
  const wrong = decide({
    result: { action: "ban" },
    facts: facts(),
    issueText: "",
  });
  assert.equal(wrong.action, "keep");
  assert.equal(wrong.degraded.length, 1);
});

test("the bot's earlier rounds and who spoke are read from the comments", () => {
  assert.deepEqual(triageQuestions(ROUND_ONE), [
    "Which operating system do you use?",
    "Does a new profile with no proxy start? It shows whether the proxy fails.",
    "Which antivirus runs on this computer?",
  ]);
  assert.deepEqual(
    triageQuestions(
      "Thanks for opening your first issue!\n\n<!-- donut-triage round=1 seen=0 -->",
    ),
    [],
  );
  assert.equal(triageQuestions("No activity for 30 days."), null);
  assert.deepEqual(
    triageQuestions(
      "Missing information: please share the logs from the session.",
    ),
    ["please share the logs from the session."],
  );
  const conversation = readConversation(
    [
      comment(10, "github-actions[bot]", ROUND_ONE),
      comment(11, "alice", "1. linux\n2. yes"),
      comment(12, "bob", "Same here."),
      comment(13, "zhom", "Fixed in 0.37.1.", { author_association: "OWNER" }),
      comment(14, "github-actions[bot]", "No activity for 30 days."),
    ],
    "alice",
  );
  assert.deepEqual(
    conversation.entries.map((entry) => entry.role),
    ["bot", "reporter", "other", "maintainer", "bot"],
  );
  assert.equal(conversation.rounds.length, 1);
  assert.equal(conversation.rounds[0].seen, 0);
  assert.equal(conversation.maintainerSpoke, true);
  assert.equal(conversation.lastId, 14);
});

test("a reply gets a follow-up round only while the bot's questions are open", () => {
  const reply = comment(11, "alice", "1. linux");
  const conversation = (...extra) =>
    readConversation(
      [comment(10, "github-actions[bot]", ROUND_ONE), reply, ...extra],
      "alice",
    );
  const base = {
    event: "comment",
    commentId: 11,
    labels: ["bug", "needs-info"],
    conversation: conversation(),
  };
  assert.deepEqual(planRound({ ...base, event: "opened" }), {
    mode: "triage",
    round: 1,
    earlier: [],
    asked: [],
  });
  const second = planRound(base);
  assert.equal(second.mode, "triage");
  assert.equal(second.round, 2);
  assert.equal(second.earlier.length, 3);
  assert.equal(planRound({ ...base, labels: ["bug"] }).mode, "skip");
  assert.equal(planRound({ ...base, reporterIsMaintainer: true }).mode, "skip");
  // A run that already read this reply posted a round that says so.
  const read = conversation(
    comment(
      12,
      "github-actions[bot]",
      `Needed to continue:\n1. Which antivirus runs on this computer?\n\n${triageMarker(2, 11)}`,
    ),
  );
  assert.equal(planRound({ ...base, conversation: read }).mode, "skip");
  assert.equal(
    planRound({ ...base, conversation: read, commentId: 13 }).round,
    3,
  );
  // A maintainer took over, or the bot asked three times: needs-info comes
  // off on a reply, and an edit changes nothing.
  const maintainer = conversation(
    comment(12, "zhom", "Looking.", { author_association: "MEMBER" }),
  );
  assert.equal(
    planRound({ ...base, conversation: maintainer, commentId: 13 }).mode,
    "release",
  );
  assert.equal(
    planRound({ ...base, conversation: maintainer, event: "edited" }).mode,
    "skip",
  );
  const capped = readConversation(
    [1, 2, 3].map((round) =>
      comment(
        round * 10,
        "github-actions[bot]",
        `Needed to continue:\n1. Question ${round}?\n\n${triageMarker(round, round * 10)}`,
      ),
    ),
    "alice",
  );
  assert.equal(
    planRound({ ...base, conversation: capped, commentId: 40 }).mode,
    "release",
  );
  // needs-info that a person set, with no question from the bot: a reply
  // hands the issue back, as before.
  for (const thanks of [
    "Thanks for opening your first issue!",
    `Thanks for opening your first issue!\n\n${triageMarker(1, 0)}`,
  ]) {
    const silent = readConversation(
      [comment(10, "github-actions[bot]", thanks), reply],
      "alice",
    );
    assert.equal(planRound({ ...base, conversation: silent }).mode, "release");
  }
});

const followUp = (result, extra = {}) =>
  decide({
    result: result && { action: "keep", kind: "bug", logs: "no", ...result },
    facts: facts(
      field("Platform", "Built from source").replace("0.35.2", "0.36.0"),
    ),
    issueText: "",
    context: "",
    labels: ["bug", "needs-info"],
    round: 2,
    earlier: triageQuestions(ROUND_ONE),
    asked: triageQuestions(ROUND_ONE),
    event: "comment",
    seen: 11,
    ...extra,
  });

test("a follow-up asks what is still open and what the replies raise", () => {
  const result = followUp(
    {
      action: "close",
      still_open: [1, 3],
      questions: [
        { ask: "Does a new profile with no proxy start?", why: "Asked before" },
        {
          ask: "Which Windows Defender setting blocks the download?",
          why: "It decides the workaround",
        },
      ],
      related: [7],
    },
    { firstTime: true, candidates: [{ number: 7 }] },
  );
  assert.equal(result.action, "keep");
  assert.equal(
    result.comment,
    [
      "Needed to continue:",
      "1. Which operating system do you use?",
      "2. Which antivirus runs on this computer?",
      "3. Which Windows Defender setting blocks the download? It decides the workaround.",
      "",
      triageMarker(2, 11),
    ].join("\n"),
  );
  assert.deepEqual(result.addLabels, []);
  assert.deepEqual(result.removeLabels, []);
});

test("a follow-up with everything answered is silent and hands the issue back", () => {
  for (const result of [{ still_open: [] }, null]) {
    const plan = followUp(result);
    assert.equal(plan.comment, "");
    assert.deepEqual(plan.removeLabels, ["needs-info"]);
  }
  // The OS question is answered once the OS is known, whatever the model says.
  const known = followUp(
    { still_open: [1], os: "linux", os_quote: "1. linux" },
    { context: "[reporter] 1. linux" },
  );
  assert.equal(known.comment, "");
  assert.deepEqual(known.addLabels, ["os:linux"]);
  assert.deepEqual(known.removeLabels, ["needs-info"]);
});

test("a question goes out at most twice, and an edit adds only new ones", () => {
  const earlier = ["Which antivirus runs on this computer?"];
  const twice = followUp(
    { still_open: [1] },
    { round: 3, earlier, asked: [...triageQuestions(ROUND_ONE), ...earlier] },
  );
  assert.equal(twice.comment, "");
  assert.deepEqual(twice.removeLabels, ["needs-info"]);

  const edit = followUp({ still_open: [3] }, { event: "edited" });
  assert.equal(edit.comment, "");
  assert.deepEqual(edit.removeLabels, []);
  const answeredByEdit = followUp({ still_open: [] }, { event: "edited" });
  assert.deepEqual(answeredByEdit.removeLabels, ["needs-info"]);
  const newByEdit = followUp(
    {
      still_open: [3],
      questions: [
        { ask: "Does the error stay after a restart of the app?", why: "" },
      ],
    },
    { event: "edited" },
  );
  assert.match(
    newByEdit.comment,
    /^Needed to continue:\n1\. Which antivirus runs on this computer\?\n2\. Does the error stay after a restart of the app\?/u,
  );

  // A known answer is not given twice.
  const answer =
    "The AppImage needs libfuse2, or start it with `APPIMAGE_EXTRACT_AND_RUN=1`.";
  assert.equal(
    followUp({ answer }, { context: `[bot] ${answer}` }).comment,
    "",
  );
  assert.match(followUp({ answer }).comment, /libfuse2/u);
});

test("the prompt holds public knowledge, the whole conversation and no repository guidelines", () => {
  const knowledge = fs.readFileSync(
    new URL("../triage/knowledge.md", import.meta.url),
    "utf8",
  );
  for (const area of AREAS)
    assert.match(knowledge, new RegExp(`- \`${area}\`:`, "u"));
  const system = buildSystemPrompt(knowledge);
  assert.doesNotMatch(system, /src-tauri|\.rs\b|CLAUDE\.md|AGENTS\.md/u);
  assert.ok(system.length < 16000, `${system.length}`);

  const { conversationText, otherIssuesText } = contextTexts({
    reporter: "alice",
    comments: [
      comment(10, "github-actions[bot]", ROUND_ONE),
      comment(
        11,
        "alice",
        "> 1. Which operating system do you use?\n\n1. linux, mail me at a@b.com\n[2026-12-06 11:35:04.229][api_client][WARN] fetch failed\n[2026-12-06 11:35:05.229][api_client][WARN] fetch failed",
      ),
    ],
    otherIssues: [
      {
        number: 735,
        state: "open",
        title: "fingerprint parse",
        body: field("Platform", "Built from source").replace(
          "The profile does not start.",
          "CPU stays at 200%.",
        ),
        comments: [
          comment(1, "github-actions[bot]", ROUND_ONE),
          comment(2, "alice", "1. linux\n2. yes"),
          comment(3, "zhom", "Resolved in 0.37.2.", {
            author_association: "OWNER",
          }),
        ],
      },
    ],
  });
  assert.match(
    conversationText,
    /^\[bot\] Thanks for opening your first issue! Needed to continue: 1\. Which operating system/u,
  );
  assert.match(
    conversationText,
    /\[reporter\] 1\. linux, mail me at <redacted-email>\n\[2 log lines: see "Log digest"\]/u,
  );
  assert.doesNotMatch(conversationText, /> 1\.|donut-triage/u);
  assert.match(
    otherIssuesText,
    /^#735 \[open\] fingerprint parse\nplatform: Built from source; app version: 0\.35\.2/u,
  );
  assert.match(otherIssuesText, /summary: CPU stays at 200%\./u);
  assert.match(
    otherIssuesText,
    /bot asked: 1\. Which operating system do you use\?/u,
  );
  assert.match(
    otherIssuesText,
    /reporter replied: 1\. linux 2\. yes\nmaintainer replied: Resolved in 0\.37\.2\./u,
  );

  const user = buildUserPrompt({
    title: "t",
    body: "b",
    facts: facts(),
    candidates: [{ number: 7, state: "open", title: "Proxy fails" }],
    round: 2,
    earlier: ["Which antivirus runs on this computer?"],
    conversationText,
    otherIssuesText,
  });
  assert.match(user, /round: 2 \(the reporter replied/u);
  assert.match(user, /logs: no/u);
  assert.match(user, /operating system: windows \(from the form\)/u);
  assert.match(
    user,
    /## Earlier questions\n1\. Which antivirus runs on this computer\?/u,
  );
  assert.match(user, /## The reporter's other issues\n#735/u);
  assert.match(user, /## Other issues\n#7 \[open\] Proxy fails$/u);
});

test("prepare and decide run a follow-up from the files the workflow gathers", () => {
  const dir = fs.mkdtempSync(path.join(os.tmpdir(), "triage-test-"));
  const triage = path.join(dir, "triage");
  fs.mkdirSync(triage);
  const write = (name, value) =>
    fs.writeFileSync(path.join(triage, name), JSON.stringify(value));
  write("issue.json", {
    number: 50,
    title: "Profile does not start",
    body: field("Platform", "Built from source").replace("0.35.2", "0.36.0"),
    user: { login: "alice" },
    author_association: "NONE",
    labels: [{ name: "bug" }, { name: "needs-info" }],
  });
  write("comments.json", [
    comment(10, "github-actions[bot]", ROUND_ONE),
    comment(11, "alice", "1. Ubuntu 24.04\n2. no, it fails the same way"),
  ]);
  write("author-issues.json", [
    { number: 40, title: "Old", state: "closed", body: "" },
  ]);
  write("author-issue-40-comments.json", []);
  write("candidates.json", []);
  const output = path.join(dir, "output");
  const script = fileURLToPath(new URL("./issue-triage.mjs", import.meta.url));
  const run = (command) =>
    execFileSync(process.execPath, [script, command], {
      env: {
        PATH: process.env.PATH,
        RUNNER_TEMP: dir,
        GITHUB_OUTPUT: output,
        ISSUE_NUMBER: "50",
        TRIAGE_EVENT: "comment",
        COMMENT_ID: "11",
        LATEST_VERSION: LATEST,
      },
      encoding: "utf8",
    });
  try {
    run("prepare");
    assert.match(fs.readFileSync(output, "utf8"), /^mode=triage$/mu);
    const user = fs.readFileSync(path.join(triage, "user.txt"), "utf8");
    assert.match(user, /operating system: linux \(from a reply\)/u);
    assert.match(user, /\[reporter\] 1\. Ubuntu 24\.04/u);
    assert.match(user, /#40 \[closed\] Old/u);
    write("result.json", {
      action: "keep",
      kind: "bug",
      still_open: [1, 3],
      questions: [
        {
          ask: "Does a new profile start after a restart of the app?",
          why: "It rules out a stuck browser process",
        },
      ],
    });
    run("decide");
    const outputs = fs.readFileSync(output, "utf8");
    assert.match(outputs, /^has_comment=true$/mu);
    assert.match(outputs, /^add_labels=os:linux$/mu);
    assert.equal(
      fs.readFileSync(path.join(triage, "comment.md"), "utf8"),
      [
        "Needed to continue:",
        "1. Which antivirus runs on this computer?",
        "2. Does a new profile start after a restart of the app? It rules out a stuck browser process.",
        "",
        triageMarker(2, 11),
      ].join("\n"),
    );
  } finally {
    fs.rmSync(dir, { recursive: true, force: true });
  }
});

test("a review keeps findings on changed files only", () => {
  const changedFiles = ["src/a.ts", "src/b.ts"];
  const result = {
    findings: [
      { file: "src/a.ts", note: "`load()` is called before the token is set." },
      { file: "src/secret.ts", note: "This file is not in the pull request." },
      {
        file: "src/b.ts",
        note: "Great catch, well-structured change overall.",
      },
      { file: "src/b.ts", note: "`load()` is called before the token is set" },
    ],
  };
  assert.equal(
    renderReview({ result, changedFiles, firstTime: true }),
    "Thanks for your first PR!\n\nAutomated review. Check each point:\n- `src/a.ts`: `load()` is called before the token is set.",
  );
  assert.equal(renderReview({ result: { findings: [] }, changedFiles }), "");
  assert.equal(
    renderReview({ result: null, changedFiles, firstTime: true }),
    "Thanks for your first PR!",
  );
  assert.equal(
    reviewLine("Check src/a.ts line 4: the lock is held across await."),
    "Check src/a.ts line 4: the lock is held across await.",
  );
});
