import { invoke } from "@tauri-apps/api/core";
import type {
  AgentApproval,
  AgentPartial,
  AgentRoutineDraft,
  AgentRunOptions,
  AgentStep,
  AgentTaskStatus,
} from "@/lib/agent-tasks";

/**
 * Agent chats: one conversation with the agent in one profile's browser. The
 * thin client over `src-tauri/src/agent_tasks/chat.rs`.
 */

/** Mirrors `TurnKind`: a follow-up that had to start over is `fresh`. */
export type ChatTurnKind = "start" | "follow_up" | "fresh";

export interface ChatSteer {
  text: string;
  at: number;
}

/**
 * A change the engine asks for in the app, completed from the routine it
 * names. Mirrors `HostRequest` in `src-tauri/src/agent_tasks/host.rs`.
 */
export type HostRequest =
  | { method: "routines.save"; id: string | null; routine: AgentRoutineDraft }
  | { method: "routines.run"; id: string; name: string; profileIds: string[] }
  | { method: "routines.delete"; id: string; name: string }
  | {
      method: "tasks.run";
      prompt: string;
      startUrl: string | null;
      profileIds: string[];
    };

export interface HostCall {
  callId: string;
  request: HostRequest;
  state: "pending" | "done" | "declined";
  outcome: {
    routineId: string | null;
    batchId: string | null;
    profiles: number | null;
  } | null;
  at: number;
}

export interface ChatTurn {
  id: string;
  text: string;
  kind: ChatTurnKind;
  steers: ChatSteer[];
  hostCalls: HostCall[];
  profileId: string;
  taskId: string | null;
  status: AgentTaskStatus;
  steps: AgentStep[];
  approval: AgentApproval | null;
  result: string | null;
  /** Set when the result is what the agent had as a limit stopped it. */
  partial?: AgentPartial;
  error: string | null;
  creditsUsed: number;
  /** Which credits it counts in. Absent, ten were what one is now. */
  creditUnit?: number;
  startedAt: number | null;
  finishedAt: number | null;
}

export interface AgentChat {
  id: string;
  title: string;
  profileId: string;
  /** The profile's name when the chat last synced, for a device without it. */
  profileName?: string;
  /** Written on the account page, not at this window. */
  fromAccount?: boolean;
  createdAt: number;
  updatedAt: number;
  /** The effort, pace and caps of every turn. */
  options?: AgentRunOptions;
  turns: ChatTurn[];
}

export interface AgentChatSummary {
  id: string;
  title: string;
  profileId: string;
  profileName: string | null;
  fromAccount?: boolean;
  createdAt: number;
  updatedAt: number;
  status: AgentTaskStatus | null;
  turns: number;
}

/** The `agent-chat-turn` event: the current turn of a chat changed. */
export interface ChatTurnEvent {
  chatId: string;
  index: number;
  updatedAt: number;
  turn: ChatTurn;
}

/** What a turn cost, in the credits of today. */
export function turnCredits(
  turn: Pick<ChatTurn, "creditsUsed" | "creditUnit">,
): number {
  if (turn.creditUnit === 2 || turn.creditsUsed <= 0) return turn.creditsUsed;
  return Math.max(1, Math.round(turn.creditsUsed / 10));
}

export type ChatControl = "pause" | "resume" | "stop";

/** Chat sync on this device. */
export interface AgentChatSync {
  /** The chats of the account stay closed until `code` is entered on a
   * computer that has them. */
  locked: boolean;
  /** In each of the three states: what the person enters on another computer. */
  code: string | null;
  /** Wrong codes were typed too often: the person asks for another. */
  usedUp: boolean;
  /** They were erased on another device, and this one still has its own. */
  replaced: boolean;
  /** This device has them, and cannot check yet what another computer made. */
  unsigned: boolean;
}

export const listAgentChats = () =>
  invoke<AgentChatSummary[]>("list_agent_chats");
export const getAgentChat = (chatId: string) =>
  invoke<AgentChat>("get_agent_chat", { chatId });
export const createAgentChat = (
  profileId: string,
  text: string,
  options: AgentRunOptions | null = null,
) => invoke<AgentChat>("create_agent_chat", { profileId, text, options });
export const sendAgentChatMessage = (chatId: string, text: string) =>
  invoke<AgentChat>("send_agent_chat_message", { chatId, text });
export const controlAgentChat = (chatId: string, action: ChatControl) =>
  invoke<void>("control_agent_chat", { chatId, action });
export const answerAgentChatApproval = (
  chatId: string,
  approvalId: string,
  approve: boolean,
  text?: string,
) =>
  invoke<void>("answer_agent_chat_approval", {
    chatId,
    approvalId,
    approve,
    text: text ?? null,
  });
export const deleteAgentChat = (chatId: string) =>
  invoke<void>("delete_agent_chat", { chatId });
export const getAgentChatSync = () =>
  invoke<AgentChatSync>("get_agent_chat_sync");
/** While the chat panel is open, other devices' changes arrive sooner. */
export const watchAgentChats = (open: boolean) =>
  invoke<void>("watch_agent_chats", { open });
/**
 * The account starts again with the chats of this device and with new keys, so
 * every other computer and browser has to be let in once more.
 */
export const eraseSyncedAgentChats = () =>
  invoke<void>("erase_synced_agent_chats");
export const showNewAccessCode = () => invoke<void>("show_new_access_code");
/** The person's answer to a change: the request as they left it, or null. */
export const answerAgentChatHostCall = (
  chatId: string,
  callId: string,
  request: HostRequest | null,
) => invoke<void>("answer_agent_chat_host_call", { chatId, callId, request });

const ACTIVE: ReadonlySet<AgentTaskStatus> = new Set([
  "queued",
  "launching",
  "running",
  "paused",
  "needs_approval",
]);

export function isTurnActive(
  turn: { status: AgentTaskStatus } | null | undefined,
): boolean {
  return turn ? ACTIVE.has(turn.status) : false;
}

/** What the composer does with the next message. */
export function composerMode(
  chat: AgentChat | null,
): "start" | "followUp" | "steer" {
  const last = chat?.turns.at(-1);
  if (!chat || !last) return "start";
  return isTurnActive(last) ? "steer" : "followUp";
}

/**
 * A chat with a changed turn. A turn of another chat, or one older than what
 * the chat already shows, leaves it as it was.
 */
export function applyTurnEvent(
  chat: AgentChat,
  event: ChatTurnEvent,
): AgentChat {
  if (
    event.chatId !== chat.id ||
    event.index > chat.turns.length ||
    event.updatedAt < chat.updatedAt
  ) {
    return chat;
  }
  const turns = chat.turns.slice();
  turns[event.index] = event.turn;
  return {
    ...chat,
    turns,
    updatedAt: Math.max(chat.updatedAt, event.updatedAt),
  };
}

/** The list after a turn changed: newest first. */
export function applyTurnToList(
  list: readonly AgentChatSummary[],
  event: ChatTurnEvent,
): AgentChatSummary[] {
  const index = list.findIndex((chat) => chat.id === event.chatId);
  if (index === -1) return list as AgentChatSummary[];
  const next = list.slice();
  next[index] = {
    ...next[index],
    status: event.turn.status,
    turns: Math.max(next[index].turns, event.index + 1),
    updatedAt: Math.max(next[index].updatedAt, event.updatedAt),
  };
  return next.sort((a, b) => b.updatedAt - a.updatedAt);
}

/** Only the plain web links of an answer open, in the system browser. */
export function isExternalLink(href: string | undefined): href is string {
  if (!href) return false;
  try {
    const url = new URL(href);
    return url.protocol === "https:" || url.protocol === "http:";
  } catch {
    return false;
  }
}

/** When a chat was last used, in words for the list. */
export function chatAge(
  at: number,
  now: number,
  language: string,
): { kind: "now" } | { kind: "text"; text: string } {
  const elapsed = now - at;
  if (elapsed < 60_000) return { kind: "now" };
  const date = new Date(at);
  const today = new Date(now);
  const sameDay = date.toDateString() === today.toDateString();
  if (sameDay) {
    return {
      kind: "text",
      text: date.toLocaleTimeString(language, {
        hour: "2-digit",
        minute: "2-digit",
      }),
    };
  }
  const sameYear = date.getFullYear() === today.getFullYear();
  return {
    kind: "text",
    text: date.toLocaleDateString(language, {
      month: "short",
      day: "numeric",
      ...(sameYear ? {} : { year: "numeric" }),
    }),
  };
}
