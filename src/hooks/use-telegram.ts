import { invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import { useEffect, useRef, useState } from "react";
import { useTranslation } from "react-i18next";
import type { AgentFocus } from "@/lib/agent-inbox";
import {
  getTelegram,
  phoneWords,
  TELEGRAM_ANSWERED,
  TELEGRAM_STATE,
  type TelegramState,
} from "@/lib/telegram";
import {
  dismissToast,
  showErrorToast,
  showSuccessToast,
} from "@/lib/toast-utils";

const SHARED_TOAST = "telegram-shared";

/** The Telegram page is open, and shows the warning itself. */
let pageOpen = false;

/** Called by the Telegram page: its warning takes the place of the toast. */
export function useTelegramPageOpen() {
  useEffect(() => {
    pageOpen = true;
    dismissToast(SHARED_TOAST);
    return () => {
      pageOpen = false;
    };
  }, []);
}

/** The Telegram bot, live. Null until it is known. */
export function useTelegram() {
  const [state, setState] = useState<TelegramState | null>(null);
  useEffect(() => {
    let disposed = false;
    // An event is newer than the answer to the first read.
    let heard = false;
    const unlisten = listen<TelegramState>(TELEGRAM_STATE, (event) => {
      heard = true;
      setState(event.payload);
    });
    getTelegram()
      .then((first) => {
        if (!disposed && !heard) setState(first);
      })
      .catch((error: unknown) => {
        console.warn("Failed to read the Telegram state:", error);
      });
    return () => {
      disposed = true;
      void unlisten.then((off) => {
        off();
      });
    };
  }, []);
  return [state, setState] as const;
}

/**
 * What the app does for Telegram wherever the person is: it gives the bot its
 * words in the app's language, says when the phone answered, and warns when
 * another program uses the bot. Mounted once by the app shell.
 */
export function useTelegramBridge(open: (focus: AgentFocus) => void) {
  const { t, i18n } = useTranslation();
  const language = i18n.resolvedLanguage ?? i18n.language;
  useEffect(() => {
    if (!language) return;
    const words = phoneWords((key) =>
      t(key, { returnObjects: true, skipInterpolation: true }),
    );
    invoke("set_telegram_texts", { language, words }).catch((error) => {
      console.error("Failed to store the Telegram texts:", error);
    });
  }, [t, language]);

  const latest = useRef({ t, open });
  latest.current = { t, open };
  const [state] = useTelegram();
  const sharedAt = state?.sharedAt ?? null;
  useEffect(() => {
    if (sharedAt === null || pageOpen) return;
    const { t: translate } = latest.current;
    showErrorToast(translate("telegram.shared"), {
      id: SHARED_TOAST,
      duration: 15_000,
      action: {
        label: translate("agent.notify.open"),
        onClick: () => {
          latest.current.open({ kind: "telegram" });
        },
      },
    });
  }, [sharedAt]);

  useEffect(() => {
    const unlisten = listen<{ name: string }>(TELEGRAM_ANSWERED, (event) => {
      const { t: translate } = latest.current;
      const name = event.payload.name || translate("telegram.phone.someAgent");
      showSuccessToast(translate("telegram.answered", { name }));
    });
    return () => {
      void unlisten.then((off) => {
        off();
      });
    };
  }, []);
}

/** The bot needs a look: another program reads it, or its link is broken. */
export function useTelegramTrouble(): boolean {
  const [state] = useTelegram();
  return (
    state !== null && (state.sharedAt !== null || state.link === "problem")
  );
}
