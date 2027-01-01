import { invoke } from "@tauri-apps/api/core";
import React from "react";
import { type ExternalToast, toast as sonnerToast } from "sonner";
import { UnifiedToast } from "@/components/custom-toast";
import i18n from "@/i18n";
import { playUiSound, type UiSound } from "@/lib/ui-sounds";

/** The toasts' stacking layer, above every dialog. */
export const TOAST_LAYER = 10001;

interface BaseToastProps {
  id?: string;
  title: string;
  description?: string;
  duration?: number;
  action?: ExternalToast["action"];
  /** A quieter button before `action`. */
  secondaryAction?: { label: string; onClick: () => void };
  onCancel?: () => void;
  // When false, the toast cannot be dismissed by the user (no swipe; combine
  // with duration: Infinity and no onCancel to make it fully non-closable).
  dismissible?: boolean;
}

interface LoadingToastProps extends BaseToastProps {
  type: "loading";
  /** Steps done of the whole, drawn as a bar. */
  progress?: { done: number; total: number };
}

interface SuccessToastProps extends BaseToastProps {
  type: "success";
}

interface ErrorToastProps extends BaseToastProps {
  type: "error";
}

interface InfoToastProps extends BaseToastProps {
  type: "info";
}

interface DownloadToastProps extends BaseToastProps {
  type: "download";
  stage?: "downloading" | "extracting" | "verifying" | "completed";
  progress?: {
    percentage: number;
    speed?: string;
    eta?: string;
  };
}

interface VersionUpdateToastProps extends BaseToastProps {
  type: "version-update";
  progress?: {
    current: number;
    total: number;
    found: number;
    current_browser?: string;
  };
}

interface SyncProgressToastProps extends BaseToastProps {
  type: "sync-progress";
  progress?: {
    completed_files: number;
    total_files: number;
    completed_bytes: number;
    total_bytes: number;
    speed_bytes_per_sec: number;
    eta_seconds: number;
    failed_count: number;
    phase: string;
  };
}

type ToastProps =
  | SuccessToastProps
  | ErrorToastProps
  | InfoToastProps
  | DownloadToastProps
  | LoadingToastProps
  | VersionUpdateToastProps
  | SyncProgressToastProps;

export function showToast(props: ToastProps & { id?: string }) {
  const toastId = props.id ?? `toast-${props.type}-${Date.now()}`;

  let duration: number;
  if (props.duration !== undefined) {
    duration = props.duration;
  } else {
    switch (props.type) {
      case "loading":
        duration = 10000;
        break;
      case "download":
        if ("stage" in props && props.stage === "completed") {
          duration = 3000;
        } else {
          duration = Number.POSITIVE_INFINITY;
        }
        break;
      case "success":
        duration = 3000;
        break;
      case "error":
        duration = 10000;
        break;
      case "version-update":
        duration = 15000;
        break;
      case "sync-progress":
        duration = Number.POSITIVE_INFINITY;
        break;
      default:
        duration = 5000;
    }
  }

  if (props.type === "success") {
    sonnerToast.custom(() => React.createElement(UnifiedToast, props), {
      id: toastId,
      duration,
      dismissible: props.dismissible,
      style: {
        background: "transparent",
        border: "none",
        boxShadow: "none",
        padding: 0,
        zIndex: TOAST_LAYER,
        pointerEvents: "auto",
      },
    });
  } else if (props.type === "error") {
    sonnerToast.custom(() => React.createElement(UnifiedToast, props), {
      id: toastId,
      duration,
      dismissible: props.dismissible,
      style: {
        background: "transparent",
        border: "none",
        boxShadow: "none",
        padding: 0,
        zIndex: TOAST_LAYER,
        pointerEvents: "auto",
      },
    });
  } else {
    sonnerToast.custom(() => React.createElement(UnifiedToast, props), {
      id: toastId,
      duration,
      dismissible: props.dismissible,
      style: {
        background: "transparent",
        border: "none",
        boxShadow: "none",
        padding: 0,
        zIndex: TOAST_LAYER,
        pointerEvents: "auto",
      },
    });
  }

  return toastId;
}

export function showDownloadToast(
  browserName: string,
  version: string,
  stage: "downloading" | "extracting" | "verifying" | "completed",
  progress?: { percentage: number; speed?: string; eta?: string },
  options?: { suppressCompletionToast?: boolean; onCancel?: () => void },
) {
  const tParams = { browser: browserName, version };
  const title =
    stage === "completed"
      ? i18n.t("toasts.success.downloadComplete", tParams)
      : stage === "downloading"
        ? i18n.t("toasts.loading.downloading", tParams)
        : stage === "extracting"
          ? i18n.t("toasts.loading.extracting", tParams)
          : i18n.t("toasts.loading.verifying", tParams);

  // Don't show completion toast if suppressed (for auto-update scenarios)
  if (stage === "completed" && options?.suppressCompletionToast) {
    dismissToast(`download-${browserName.toLowerCase()}-${version}`);
    return;
  }

  if (stage === "completed") playUiSound("download");

  // Only show cancel button during active downloading, not for completed/extracting/verifying
  const showCancel = stage === "downloading";

  return showToast({
    type: "download",
    title,
    stage,
    progress,
    id: `download-${browserName.toLowerCase()}-${version}`,
    onCancel: showCancel ? options?.onCancel : undefined,
  });
}

interface ResultToastOptions {
  id?: string;
  description?: string;
  duration?: number;
  /** The sound to play instead of the toast's own; null plays none. */
  sound?: UiSound | null;
  /** One button that acts on the result, such as "Show". */
  action?: ExternalToast["action"];
  /** A quieter button before `action`. */
  secondaryAction?: { label: string; onClick: () => void };
}

export function showSuccessToast(
  title: string,
  { sound = "success", ...options }: ResultToastOptions = {},
) {
  if (sound) playUiSound(sound);
  return showToast({
    type: "success",
    title,
    ...options,
  });
}

export function showErrorToast(
  title: string,
  { sound = "error", ...options }: ResultToastOptions = {},
) {
  if (sound) playUiSound(sound);
  return showToast({
    type: "error",
    title,
    ...options,
  });
}

interface UndoToastOptions {
  id?: string;
  description?: string;
  /** How long Undo stays offered, in milliseconds. */
  duration?: number;
  /** The sound to play; null plays none. */
  sound?: UiSound | null;
}

/**
 * A finished, reversible action ("Moved to Trash") with an Undo button.
 * `onUndo` runs at most once, and the toast closes when it is pressed.
 */
export function showUndoToast(
  title: string,
  onUndo: () => void | Promise<void>,
  { sound = "trash", duration = 8000, ...options }: UndoToastOptions = {},
) {
  if (sound) playUiSound(sound);
  const id = options.id ?? `toast-undo-${Date.now()}`;
  let used = false;
  return showToast({
    type: "success",
    title,
    ...options,
    id,
    duration,
    action: {
      label: i18n.t("common.buttons.undo"),
      onClick: () => {
        if (used) return;
        used = true;
        dismissToast(id);
        void onUndo();
      },
    },
  });
}

export function showAutoUpdateToast(
  browserName: string,
  version: string,
  options?: {
    id?: string;
    description?: string;
    duration?: number;
  },
) {
  return showToast({
    type: "loading",
    title: i18n.t("versionUpdater.toast.updateStarted", {
      browser: browserName,
    }),
    description:
      options?.description ??
      i18n.t("versionUpdater.toast.autoDownloadStarted", {
        browser: browserName,
        version,
      }),
    id: options?.id ?? `auto-update-${browserName.toLowerCase()}-${version}`,
    duration: options?.duration ?? 4000,
  });
}

export function dismissToast(id: string) {
  sonnerToast.dismiss(id);
}

export function showSyncProgressToast(
  profileName: string,
  progress: {
    completed_files: number;
    total_files: number;
    completed_bytes: number;
    total_bytes: number;
    speed_bytes_per_sec: number;
    eta_seconds: number;
    failed_count: number;
    phase: string;
  },
  options?: { id?: string; profileId?: string },
) {
  return showToast({
    type: "sync-progress",
    title: i18n.t("toasts.loading.syncingProfile", { name: profileName }),
    progress,
    id: options?.id,
    duration: Number.POSITIVE_INFINITY,
    onCancel: () => {
      if (options?.profileId) {
        // Fire-and-forget — backend flips the cancel flag for the in-flight
        // upload/download loops to drain.
        void invoke("cancel_profile_sync", {
          profileId: options.profileId,
        }).catch((err: unknown) => {
          console.error("Failed to cancel sync:", err);
        });
      }
      if (options?.id) {
        dismissToast(options.id);
      }
    },
  });
}
