import { openUrl } from "@tauri-apps/plugin-opener";
import type { TFunction } from "i18next";
import { parseBackendError, translateBackendError } from "@/lib/backend-errors";
import { dismissToast } from "@/lib/toast-utils";
import { downloadWayfern, openWayfernTerms } from "@/lib/wayfern-download";

/** How many new profiles each plan allows, and what a pause is. */
const PROFILE_LIMITS_URL = "https://donutbrowser.com/docs/profiles/";

/** A text with a button needs more time than one that is only read. */
const HELP_DURATION_MS = 20_000;

interface ErrorHelp {
  /** What went wrong, for a title that says what it stopped. */
  reason: string;
  /** The explanation, when `reason` is only its name. */
  description?: string;
  duration?: number;
  /** What the person can do about it. */
  action?: { label: string; onClick: () => void };
}

export function openProfileLimits() {
  void openUrl(PROFILE_LIMITS_URL);
}

/**
 * The toast of an error that stopped a launch or a new profile. The errors
 * that a person can fix come with the button that does it, which closes the
 * toast `toastId`. `download` replaces the plain download of Wayfern.
 */
export function errorHelp(
  t: TFunction,
  error: unknown,
  toastId: string,
  download: () => void = () => void downloadWayfern(),
): ErrorHelp {
  const text = translateBackendError(t, error);
  const closing = (act: () => void) => () => {
    dismissToast(toastId);
    act();
  };
  switch (parseBackendError(error)?.code) {
    case "PROFILE_GENERATION_LIMIT_REACHED":
    case "WAYFERN_GENERATION_LIMIT_REACHED":
      return {
        reason: t("profileGenerationLimit.title"),
        description: text,
        duration: HELP_DURATION_MS,
        action: { label: t("errors.seeLimits"), onClick: openProfileLimits },
      };
    case "BROWSER_UPDATE_REQUIRED":
      return {
        reason: t("errors.wayfernNeedsUpdate"),
        description: text,
        duration: HELP_DURATION_MS,
        action: {
          label: t("errors.downloadWayfern"),
          onClick: closing(download),
        },
      };
    case "WAYFERN_TERMS_REQUIRED":
      return {
        reason: text,
        duration: HELP_DURATION_MS,
        action: {
          label: t("errors.openWayfernTerms"),
          onClick: closing(openWayfernTerms),
        },
      };
    default:
      return { reason: text };
  }
}
