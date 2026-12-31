import { invoke } from "@tauri-apps/api/core";

/**
 * Who may use this computer from outside, and what was made elsewhere and
 * would run here. The client over `src-tauri/src/access/` and the browsers of
 * `src-tauri/src/agent_tasks/web/`.
 */

export const CODE_DIGITS = 6;
/** The field for a code. */
export const CODE_SLOT = "access-code";
/** Something waits for its code: a message offers the field. */
export const CODE_WANTED = "access-code-wanted";
/** The message has one place, so that the field can take it away. */
export const CODE_WANTED_TOAST = "access-code-wanted";
export const MCP_ACCESS_CHANGED = "mcp-access-changed";
export const WEB_TASKS_CHANGED = "web-tasks-changed";

/** Whoever shows a code: how it names itself, when it does. */
export interface CodeOwner {
  who: "browser" | "computer" | "agent";
  name: string | null;
}

/** An MCP credential or a connected app. */
export interface McpCaller {
  id: string;
  name: string;
  prefix: string | null;
  /** When it was let in, or since when it waits. */
  at: number;
  usedAt: number | null;
}

export interface McpAccess {
  allowed: McpCaller[];
  waiting: McpCaller[];
}

export interface WebBrowser {
  id: string;
  /** `Chrome, Windows`, as the browser named itself. */
  label: string | null;
  allowedAt: number;
  usedAt: number;
}

/** Another computer with the synced tasks. */
export interface OtherComputer {
  id: string;
  /** Null until its record was read. */
  name: string | null;
  seenAt: number;
}

export interface WebTasks {
  /** False until the chats of the account sync on this computer. */
  ready: boolean;
  browsers: WebBrowser[];
  computers: OtherComputer[];
}

export const enterAccessCode = (code: string) =>
  invoke<CodeOwner>("enter_access_code", { code });
export const getMcpAccess = () => invoke<McpAccess>("get_mcp_access");
export const forgetMcpAccess = (id: string) =>
  invoke<McpAccess>("forget_mcp_access", { id });
export const getWebTasks = () => invoke<WebTasks>("get_web_tasks");
export const forgetWebBrowser = (browserId: string) =>
  invoke<WebTasks>("forget_web_browser", { browserId });

/** What was typed or pasted, as the digits of a code. */
export function codeDigits(text: string): string {
  return text.replace(/\D/g, "").slice(0, CODE_DIGITS);
}

/** A code as people read it: `614 523`. */
export function spacedCode(code: string): string {
  return `${code.slice(0, CODE_DIGITS / 2)} ${code.slice(CODE_DIGITS / 2)}`;
}

/** The field is on the screen already, so nobody has to be told about it. */
export function asksForCode(): boolean {
  return document.querySelector(`[data-slot="${CODE_SLOT}"]`) !== null;
}
