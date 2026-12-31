import { invoke } from "@tauri-apps/api/core";

/**
 * Answers from the phone: the person's own Telegram bot, the account that is
 * paired with it, and what it sends. The thin client over
 * `src-tauri/src/telegram`.
 */

export interface TelegramState {
  bot: { id: number; name: string; username: string } | null;
  /** The one account that may answer. */
  person: { name: string; username: string | null } | null;
  link: "off" | "connecting" | "on" | "problem";
  /** A backend error, while `link` is `problem`. */
  problem: string | null;
  pairing: {
    url: string;
    qr: { size: number; path: string } | null;
    expiresAt: number;
  } | null;
  pairingFailed: boolean;
  fullText: boolean;
  ends: boolean;
  /** When another program read this bot, until the person has seen it. */
  sharedAt: number | null;
}

export const TELEGRAM_STATE = "telegram-state";
export const TELEGRAM_ANSWERED = "telegram-answered";
export const BOT_FATHER_URL = "https://t.me/BotFather";

export const getTelegram = () => invoke<TelegramState>("get_telegram");
export const connectTelegram = (token: string, replaceWebhook: boolean) =>
  invoke<TelegramState>("connect_telegram", { token, replaceWebhook });
export const disconnectTelegram = () =>
  invoke<TelegramState>("disconnect_telegram");
export const startTelegramPairing = () =>
  invoke<TelegramState>("start_telegram_pairing");
export const unpairTelegram = () => invoke<TelegramState>("unpair_telegram");
export const sendTelegramTest = () => invoke<void>("send_telegram_test");
export const setTelegramOptions = (fullText: boolean, ends: boolean) =>
  invoke<TelegramState>("set_telegram_options", { fullText, ends });
export const dismissTelegramWarning = () =>
  invoke<TelegramState>("dismiss_telegram_warning");

type Words = string | { [key: string]: Words };

/** `{ a: { b: "x" } }` as `{ "a.b": "x" }`. */
function flatten(value: Words, prefix: string): Record<string, string> {
  if (typeof value === "string") return { [prefix]: value };
  return Object.assign(
    {},
    ...Object.entries(value).map(([key, inner]) =>
      flatten(inner, prefix ? `${prefix}.${key}` : key),
    ),
  );
}

/** Where the phone's words are in a locale file. */
const WORDS: Record<string, string> = {
  "": "telegram.phone",
  needsYou: "agent.inbox.notifyQuestion",
  approve: "agent.tasks.approve",
  decline: "agent.tasks.decline",
  dismiss: "agent.actions.dismiss",
  handBack: "agent.actions.handBack",
  progress: "agent.tasks.progress",
  status: "agent.tasks.status",
  changes: "agent.inbox.changes",
  effects: "agent.approval.effects",
};

/**
 * What Donut writes on the phone, in the language `read` answers in. The
 * `{{name}}` marks stay: the backend fills them in.
 */
export function phoneWords(
  read: (key: string) => unknown,
): Record<string, string> {
  return Object.assign(
    {},
    ...Object.entries(WORDS).map(([prefix, key]) =>
      flatten(read(key) as Words, prefix),
    ),
  );
}
