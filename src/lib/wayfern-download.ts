import { invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import i18n from "@/i18n";
import { parseBackendError, translateBackendError } from "@/lib/backend-errors";
import { dismissToast, showErrorToast } from "@/lib/toast-utils";

/** `useWayfernTerms` opens the terms when this event comes. */
export const WAYFERN_TERMS_WANTED = "wayfern-terms-wanted";

export function openWayfernTerms() {
  window.dispatchEvent(new Event(WAYFERN_TERMS_WANTED));
}

/**
 * Downloads the published Wayfern and answers whether it is installed. The
 * download's own toasts show its progress and its failures. A download that
 * never started has no toast, so this shows one, or the terms that stop it.
 */
export async function downloadWayfern(): Promise<boolean> {
  let reported = false;
  const unlisten = await listen<{ stage: string }>(
    "download-progress",
    ({ payload }) => {
      if (payload.stage === "error" || payload.stage === "cancelled") {
        reported = true;
      }
    },
  );
  try {
    await invoke("download_current_wayfern");
    return true;
  } catch (error) {
    console.error("Failed to download Wayfern:", error);
    if (parseBackendError(error)?.code === "WAYFERN_TERMS_REQUIRED") {
      openWayfernTerms();
    } else if (!reported) {
      const id = "wayfern-download-not-started";
      showErrorToast(translateBackendError(i18n.t, error), {
        id,
        action: {
          label: i18n.t("common.buttons.retry"),
          onClick: () => {
            dismissToast(id);
            void downloadWayfern();
          },
        },
      });
    }
    return false;
  } finally {
    unlisten();
  }
}
