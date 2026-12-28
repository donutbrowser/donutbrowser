import { invoke } from "@tauri-apps/api/core";
import { useEffect } from "react";
import { useTranslation } from "react-i18next";

/** The extension fills these in, in the language of the app. */
const SLOTS = {
  from: "{from}",
  to: "{to}",
  done: "{done}",
  total: "{total}",
};

/**
 * Give the page translator in the profiles' browsers its texts, in the
 * language the app shows. Mounted once by the app shell.
 */
export function useTranslationTexts() {
  const { t, i18n } = useTranslation();
  const language = i18n.resolvedLanguage ?? i18n.language;
  useEffect(() => {
    if (!language) return;
    const strings = {
      menu: t("pageTranslation.menu", SLOTS),
      idle: t("pageTranslation.idle", SLOTS),
      translate: t("pageTranslation.translate"),
      restore: t("pageTranslation.restore"),
      retry: t("common.buttons.retry"),
      downloading: t("pageTranslation.downloading", SLOTS),
      translating: t("pageTranslation.translating", SLOTS),
      done: t("pageTranslation.done", SLOTS),
      same: t("pageTranslation.same", SLOTS),
      unknown: t("pageTranslation.unknown"),
      unsupported: t("pageTranslation.unsupported", SLOTS),
      blocked: t("pageTranslation.blocked"),
      failed: t("pageTranslation.failed"),
      downloadFailed: t("settings.translation.downloadFailed"),
    };
    invoke("set_translation_texts", { language, strings }).catch((error) => {
      console.error("Failed to store the translation texts:", error);
    });
  }, [t, language]);
}
