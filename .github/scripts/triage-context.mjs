// What the reporter gave, read without a model: the issue form, free text,
// logs (pasted, or attached as a file), the comments, and the reporter's
// other issues. Text that goes to the model passes redactSensitiveText first.

import { Buffer } from "node:buffer";
import {
  redactIssueBody,
  redactSensitiveText,
} from "../../scripts/redact-sensitive-text.mjs";

// The bot asks in at most this many comments on one issue.
export const MAX_ROUNDS = 3;

const MAINTAINER_ROLES = new Set(["OWNER", "MEMBER", "COLLABORATOR"]);
const MARKER = /<!--\s*donut-triage\s+round=(\d+)\s+seen=(\d+)\s*-->/u;
const TRIAGE_HEADING =
  /^(?:Needed to continue|Missing information):?[ \t]*(.*)$/mu;
const LOGS_HEADING = /^(?:error logs or screenshots|logs|screenshots)$/iu;
const ATTACHMENT =
  /!\[[^\]]*\]\(|<img\s|github\.com\/user-attachments\/|user-images\.githubusercontent\.com/iu;
const LOG_ATTACHMENT =
  /https:\/\/github\.com\/user-attachments\/files\/\d+\/[\w.%-]+\.(?:log|txt)\b/giu;

// The app's log line, its "WARN target message" short form, and the log
// viewer's copy, which puts the time, the level and the message on three lines.
const LOG_LINE =
  /^\[\d{4}-\d\d-\d\d[ T][\d:.]+\]\[([^\]]*)\]\[(ERROR|WARN|INFO|DEBUG|TRACE)\]\s?(.*)$/u;
const SHORT_LOG_LINE = /^(ERROR|WARN(?:ING)?)\s+([\w:]+)\s+(\S.*)$/u;
const VIEWER_TIME = /^\d\d:\d\d:\d\d(?:\.\d+)?$/u;
const VIEWER_LEVEL = /^(?:error|warn|warning|info|debug|trace)$/iu;
const FACTS_APP = /^app=v?(\S+)\s+os=(\S+)\s+arch=\S+\s+install=(\S+)/u;
const STARTED = /\bDonut started version=v?(\S+)\s+os="([^"]*)"/u;
const VERSION_HEADER = /\bDonut Browser v?(\d+\.\d+\.\d+)\s*·\s*(\w+)/u;
// Values that change on each line and would keep equal lines apart.
const NOISY_VALUES =
  /\b(pid|elapsed_ms|for_s|after_s|failures|attempts?|suppressed(?:_\d+s)?|port|bytes|files)=\d+/gu;

// "Donut Browser: 0.37.3", "**Donut Browser version:** v0.36.0",
// "Donut_0.37.0_x64-setup.exe".
const DONUT_VERSION =
  /\bdonut(?:[\s_-]*browser)?(?:[\s_-]*(?:app\s*)?version)?[\s:*=_-]*v?\s?(\d+\.\d+(?:\.\d+)?)(?![.\d])/iu;
// A bare version in a reply. Donut's major version is still 0, which keeps a
// kernel or a library version out.
const REPLY_VERSION = /(?<![\w.])v?\s?(0\.\d{1,3}\.\d{1,3})(?![.\d-])/u;
const LABELED_OS =
  /^[\s>*-]*\**\s*(?:os|operating\s+system|platform|system)\s*\**\s*[:=]\s*\**\s*(.+)$/imu;

// Words that name an OS. The loose list is for a value that is known to be
// an OS (a form field, "OS: ..."); the strict one for free text, where
// "windows" or "arch" can mean other things.
const OS_LOOSE = {
  macos: /\bmac(?:\s?os|book)?\b|\bos\s?x\b|\bdarwin\b|\bapple\s+silicon\b/iu,
  windows: /\bwin(?:10|11)?\b|\bwindows\b/iu,
  linux:
    /\blinux\b|\bubuntu\b|\bdebian\b|\bfedora\b|\bmanjaro\b|\bcachyos\b|\bnixos\b|\bwayland\b|\bx11\b|\bappimage\b|\bflatpak\b/iu,
};
const OS_STRICT = {
  macos: /\bmac\s?os\b|\bos\s?x\b|\bapple\s+silicon\b|\bmacbook\b/iu,
  windows: /\bwindows\s+(?:1[01]|server)\b|\bwin(?:10|11)\b|%localappdata%/iu,
  linux:
    /\blinux\b|\bubuntu\b|\bdebian\b|\bfedora\b|\bmanjaro\b|\bcachyos\b|\bnixos\b|\bwayland\b|\bappimage\b|\bflatpak\b/iu,
};

// GitHub renders an issue form as `### <label>` blocks.
export function parseFields(body) {
  const fields = {};
  for (const section of String(body ?? "")
    .split(/^###\s+/mu)
    .slice(1)) {
    const newline = section.indexOf("\n");
    const heading = (newline < 0 ? section : section.slice(0, newline)).trim();
    const value = newline < 0 ? "" : section.slice(newline + 1).trim();
    fields[heading] = value === "_No response_" ? "" : value;
  }
  return fields;
}

function osIn(text, words) {
  const found = Object.keys(words).filter((os) =>
    words[os].test(String(text ?? "")),
  );
  return found.length === 1 ? found[0] : "unknown";
}

// The OS a value names: "Windows: installer", "Arch Linux", "2. linux".
export function operatingSystem(text) {
  return osIn(text, OS_LOOSE);
}

export function versionParts(text) {
  const match = /(\d+)\.(\d+)(?:\.(\d+))?/u.exec(String(text ?? ""));
  if (!match) return null;
  return [
    Number(match[1]),
    Number(match[2]),
    match[3] == null ? null : Number(match[3]),
  ];
}

// "behind" only when a newer release is certain: "0.36" is not behind 0.36.2.
export function compareVersion(reported, latest) {
  if (!reported) return "unknown";
  if (!latest) return "current";
  for (let index = 0; index < 3; index += 1) {
    if (reported[index] == null || latest[index] == null) return "current";
    if (reported[index] !== latest[index]) {
      return reported[index] < latest[index] ? "behind" : "current";
    }
  }
  return "current";
}

export function formatVersion(parts) {
  return parts ? parts.filter((part) => part != null).join(".") : "";
}

function isLogLine(line) {
  return LOG_LINE.test(line) || SHORT_LOG_LINE.test(line);
}

// Log lines in any text: the problems (warnings and errors) and the facts the
// app writes about itself. The facts block of "Copy logs" describes the app
// as it is now and wins over the start lines of older sessions.
export function readLogs(text) {
  const logs = { lines: 0, problems: [], version: "", os: "", install: "" };
  let fromFacts = false;
  const lines = String(text ?? "")
    .split(/\r?\n/u)
    .map((line) => line.trim());
  for (let index = 0; index < lines.length; index += 1) {
    const line = lines[index];
    let entry = null;
    const full = LOG_LINE.exec(line);
    const short = full ? null : SHORT_LOG_LINE.exec(line);
    if (full) {
      entry = { target: full[1], level: full[2], message: full[3] };
    } else if (short) {
      entry = { level: short[1], target: short[2], message: short[3] };
    } else if (
      VIEWER_LEVEL.test(line) &&
      VIEWER_TIME.test(lines[index - 1] ?? "") &&
      lines[index + 1]
    ) {
      const next = lines[index + 1];
      const space = next.indexOf(" ");
      entry = {
        level: line.toUpperCase(),
        target: space < 0 ? next : next.slice(0, space),
        message: space < 0 ? "" : next.slice(space + 1),
      };
      index += 1;
    }
    const app = FACTS_APP.exec(line);
    if (app) {
      logs.lines += 1;
      [, logs.version, logs.os, logs.install] = app;
      fromFacts = true;
      continue;
    }
    const header = VERSION_HEADER.exec(line);
    if (header && !logs.version) [, logs.version, logs.os] = header;
    if (!entry) continue;
    logs.lines += 1;
    const started = STARTED.exec(entry.message);
    if (started && !fromFacts) [, logs.version, logs.os] = started;
    const level = entry.level.startsWith("WARN") ? "WARN" : entry.level;
    if (level === "ERROR" || level === "WARN") {
      logs.problems.push({
        level,
        target: entry.target,
        message: entry.message,
      });
    }
  }
  return logs;
}

// The warnings and errors, redacted, each distinct line once with its count,
// errors first.
export function logDigest(problems, { maxLines = 30, maxChars = 5000 } = {}) {
  const counts = new Map();
  for (const problem of problems) {
    const line = redactSensitiveText(
      `${problem.level} ${problem.target}: ${problem.message}`,
    )
      .replace(NOISY_VALUES, "$1=N")
      .replace(/\s+/gu, " ")
      .slice(0, 260);
    counts.set(line, (counts.get(line) ?? 0) + 1);
  }
  const ordered = [...counts].sort(
    ([left], [right]) =>
      Number(!left.startsWith("ERROR")) - Number(!right.startsWith("ERROR")),
  );
  const digest = [];
  let used = 0;
  for (const [line, count] of ordered.slice(0, maxLines)) {
    const text = count > 1 ? `${line} (x${count})` : line;
    if (used + text.length > maxChars) break;
    digest.push(text);
    used += text.length + 1;
  }
  return digest;
}

// Text for the model with the log lines taken out (they are in the digest)
// and the quoted text of earlier comments dropped.
function prose(text, limit) {
  const kept = [];
  let dropped = 0;
  for (const line of String(text ?? "").split(/\r?\n/u)) {
    const trimmed = line.trim();
    if (trimmed.startsWith(">")) continue;
    if (isLogLine(trimmed)) {
      dropped += 1;
      continue;
    }
    kept.push(line);
  }
  let result = redactSensitiveText(kept.join("\n"))
    .replace(/\n{3,}/gu, "\n\n")
    .trim();
  if (dropped)
    result = `${result}\n[${dropped} log lines: see "Log digest"]`.trim();
  return result.length > limit ? `${result.slice(0, limit - 1)}…` : result;
}

// The questions of one of the bot's triage comments, or null when the
// comment is not one.
export function triageQuestions(body) {
  const text = String(body ?? "");
  const heading = TRIAGE_HEADING.exec(text);
  if (!heading) return MARKER.test(text) ? [] : null;
  const after = text.slice(heading.index + heading[0].length);
  const listed = [];
  for (const line of after.split("\n")) {
    const item = /^\s*(?:\d+\.|-)\s+(.+)$/u.exec(line);
    if (item) listed.push(item[1].trim());
    else if (listed.length && !line.trim()) break;
  }
  if (!listed.length && heading[1].trim()) listed.push(heading[1].trim());
  return listed;
}

export function triageMarker(round, seen) {
  return `<!-- donut-triage round=${round} seen=${seen} -->`;
}

// Who said what on an issue, and the bot's earlier rounds of questions.
export function readConversation(comments, reporter) {
  const entries = [];
  const rounds = [];
  let maintainerSpoke = false;
  let lastId = 0;
  for (const comment of Array.isArray(comments) ? comments : []) {
    const login = String(comment?.user?.login ?? "");
    const body = String(comment?.body ?? "");
    const id = Number(comment?.id) || 0;
    lastId = Math.max(lastId, id);
    let role = "other";
    if (comment?.user?.type === "Bot" || login.endsWith("[bot]")) role = "bot";
    else if (login === reporter) role = "reporter";
    else if (MAINTAINER_ROLES.has(comment?.author_association))
      role = "maintainer";
    if (role === "maintainer") maintainerSpoke = true;
    if (role === "bot") {
      const questions = triageQuestions(body);
      if (questions) {
        const mark = MARKER.exec(body);
        rounds.push({ id, seen: mark ? Number(mark[2]) : id, questions });
      }
    }
    entries.push({ id, role, body });
  }
  return { entries, rounds, maintainerSpoke, lastId };
}

function conversationText(conversation, { limit = 1500, total = 9000 } = {}) {
  const lines = [];
  let used = 0;
  for (const entry of conversation.entries) {
    const text =
      entry.role === "bot"
        ? entry.body
            .replace(MARKER, "")
            .replace(/\s+/gu, " ")
            .trim()
            .slice(0, limit)
        : prose(entry.body, limit);
    if (!text) continue;
    const line = `[${entry.role}] ${text}`;
    if (used + line.length > total) {
      lines.push("[later comments cut]");
      break;
    }
    lines.push(line);
    used += line.length;
  }
  return lines.join("\n\n");
}

function firstWords(text, limit) {
  const flat = String(text ?? "")
    .replace(/```[\s\S]*?```/gu, " ")
    .replace(/<[^>]+>/gu, " ")
    .replace(/\s+/gu, " ")
    .trim();
  return flat.length > limit ? `${flat.slice(0, limit - 1)}…` : flat;
}

// The reporter's other issues, newest first: what they said there about their
// setup, what the bot asked and what they answered.
export function otherIssuesText(
  issues,
  reporter,
  { limit = 5, maxChars = 6000 } = {},
) {
  const blocks = [];
  let used = 0;
  for (const issue of (Array.isArray(issues) ? issues : []).slice(0, limit)) {
    const fields = parseFields(issue.body);
    const safe = parseFields(redactIssueBody(issue.body));
    const setup = [
      ["platform", fields.Platform || fields["Operating System"]],
      ["app version", fields["Donut Browser version"]],
      ["Wayfern version", fields["Wayfern version"]],
    ]
      .filter(([, value]) => value)
      .map(
        ([name, value]) =>
          `${name}: ${redactSensitiveText(value).slice(0, 60)}`,
      );
    const summary = firstWords(
      safe["What happened?"] ||
        safe["What do you want?"] ||
        prose(issue.body, 2000),
      300,
    );
    const conversation = readConversation(issue.comments, reporter);
    const said = (role, size) =>
      conversation.entries
        .filter((entry) => entry.role === role)
        .map((entry) => firstWords(prose(entry.body, size), size))
        .filter(Boolean)
        .join(" | ");
    const replied = said("reporter", 500);
    const answered = said("maintainer", 200);
    const asked = conversation.rounds.flatMap((round) => round.questions);
    const block = [
      `#${issue.number} [${issue.state === "closed" ? "closed" : "open"}] ${firstWords(redactSensitiveText(issue.title), 120)}`,
      setup.join("; "),
      summary ? `summary: ${summary}` : "",
      asked.length
        ? `bot asked: ${asked.map((q, i) => `${i + 1}. ${q}`).join(" ")}`
        : "",
      replied ? `reporter replied: ${replied}` : "",
      answered ? `maintainer replied: ${answered}` : "",
    ]
      .filter(Boolean)
      .join("\n");
    if (used + block.length > maxChars) break;
    blocks.push(block);
    used += block.length;
  }
  return blocks.join("\n\n");
}

// The OS the reporter named on their other issues (a form field, the logs,
// or a numbered answer to the bot's OS question), when all name the same one.
export function otherIssuesOs(issues, reporter) {
  const found = new Set();
  const add = (text) => {
    const os = operatingSystem(text);
    if (os !== "unknown") found.add(os);
  };
  for (const issue of (Array.isArray(issues) ? issues : []).slice(0, 5)) {
    const fields = parseFields(issue.body);
    add(fields.Platform || fields["Operating System"]);
    add(readLogs(issue.body).os);
    const conversation = readConversation(issue.comments, reporter);
    for (const round of conversation.rounds) {
      const index = round.questions.findIndex((question) =>
        /\boperating system\b/iu.test(question),
      );
      if (index < 0) continue;
      const answer = new RegExp(`^\\s*${index + 1}[.)]\\s*(.+)$`, "mu");
      for (const entry of conversation.entries) {
        if (entry.role === "reporter" && entry.id > round.id) {
          add(answer.exec(entry.body)?.[1]);
        }
      }
    }
  }
  return found.size === 1 ? [...found][0] : "unknown";
}

export function logAttachmentUrls(texts, max = 3) {
  const urls = new Set();
  for (const text of texts) {
    for (const url of String(text ?? "").match(LOG_ATTACHMENT) ?? [])
      urls.add(url);
  }
  return [...urls].slice(0, max);
}

// The text of a log file attached to the issue. GitHub serves it from its own
// file host after a redirect; nothing else is read.
export async function downloadLog(
  url,
  { maxBytes = 2_000_000, timeoutMs = 20_000 } = {},
) {
  try {
    const response = await fetch(url, {
      redirect: "follow",
      signal: AbortSignal.timeout(timeoutMs),
    });
    const host = new URL(response.url).hostname;
    if (
      !response.ok ||
      !/(?:^|\.)(?:github\.com|githubusercontent\.com)$/u.test(host)
    ) {
      return "";
    }
    const chunks = [];
    let size = 0;
    for await (const chunk of response.body) {
      chunks.push(chunk);
      size += chunk.length;
      if (size >= maxBytes) break;
    }
    return Buffer.concat(chunks).subarray(0, maxBytes).toString("utf8");
  } catch {
    return "";
  }
}

function strictOs(text) {
  return osIn(text, OS_STRICT);
}

// What the issue holds, read without a model. `replies` is the reporter's
// comments; `attachedLogs` the text of the log files they attached.
export function readFacts({
  title = "",
  body,
  replies = [],
  attachedLogs = [],
  earlierOs = "unknown",
  latestVersion,
}) {
  const fields = parseFields(body);
  const template =
    "What happened?" in fields
      ? "bug"
      : "What do you want?" in fields
        ? "feature"
        : "none";
  const platform = fields.Platform || fields["Operating System"] || "";
  const replyText = replies.join("\n");
  const logs = readLogs([body, replyText, ...attachedLogs].join("\n"));

  // The app's own facts first, then the form, then free text.
  let os = "unknown";
  let osSource = "";
  const pickOs = (value, source) => {
    if (os === "unknown" && value !== "unknown") {
      os = value;
      osSource = source;
    }
  };
  if (logs.os) pickOs(operatingSystem(logs.os), "the logs");
  pickOs(operatingSystem(platform), "the form");
  const labeled = LABELED_OS.exec(body ?? "");
  if (labeled) pickOs(operatingSystem(labeled[1]), "the text");
  pickOs(strictOs(`${title}\n${body ?? ""}`), "the text");
  pickOs(strictOs(replyText), "a reply");
  pickOs(earlierOs, "the reporter's other issues");

  const field = fields["Donut Browser version"] || "";
  let reported = null;
  let versionSource = "";
  const pickVersion = (text, source) => {
    const parts = versionParts(text);
    if (!reported && parts) {
      reported = parts;
      versionSource = source;
    }
  };
  if (logs.version) pickVersion(logs.version, "the logs");
  if (!/\b(?:dev|nightly)\b/iu.test(field)) pickVersion(field, "the form");
  pickVersion(DONUT_VERSION.exec(`${title}\n${body ?? ""}`)?.[1], "the text");
  pickVersion(REPLY_VERSION.exec(replyText)?.[1], "a reply");

  const latestParts = versionParts(latestVersion);
  let version = compareVersion(reported, latestParts);
  if (!reported) {
    if (/nightly|\bdev\b|built from source/iu.test(`${field} ${platform}`))
      version = "nightly";
    else if (/\b(?:latest|newest|current|all|any|every)\b/iu.test(field))
      version = "current";
  }

  const logsField = Object.entries(fields).find(([heading]) =>
    LOGS_HEADING.test(heading),
  );
  const attachments = [body, ...replies].some((text) =>
    ATTACHMENT.test(String(text ?? "")),
  );
  return {
    template,
    os,
    osSource,
    platform: redactSensitiveText(platform).slice(0, 60),
    version,
    reportedVersion: formatVersion(reported),
    versionSource,
    latestVersion: formatVersion(latestParts),
    wayfernVersion: redactSensitiveText(fields["Wayfern version"] || "").slice(
      0,
      40,
    ),
    lastWorking: redactSensitiveText(
      fields["Last version that worked"] || "",
    ).slice(0, 40),
    hasLogs:
      Boolean(logsField?.[1]) || logs.lines >= 2 || attachedLogs.some(Boolean),
    logLines: logs.lines,
    hasAttachment: attachments,
    logDigest: logDigest(logs.problems),
  };
}

// The text the model reads besides the facts: the conversation and the
// reporter's other issues.
export function contextTexts({ comments, reporter, otherIssues }) {
  const conversation = readConversation(comments, reporter);
  return {
    conversation,
    conversationText: conversationText(conversation),
    otherIssuesText: otherIssuesText(otherIssues, reporter),
  };
}
