import { invoke } from "@tauri-apps/api/core";
import { getCurrentWindow } from "@tauri-apps/api/window";

export type NotificationPermission =
  "granted" | "denied" | "not_asked" | "unavailable";

/** What a click on a notification opens; without one it only shows Donut. */
export type NotificationTarget = "attention";

/** The person clicked a notification of the system. */
export const NOTIFICATION_OPENED_EVENT = "system-notification-opened";

export interface SystemNotification {
  title: string;
  body?: string;
  /** Names it, so that `clearNotification` can take it away again. */
  id?: string;
  opens?: NotificationTarget;
}

interface NotifySettings {
  system_notifications?: boolean;
}

const MAX_BODY_CHARS = 200;

let asked: Promise<NotificationPermission> | null = null;

export function notificationPermission(): Promise<NotificationPermission> {
  return invoke<NotificationPermission>("get_notification_permission");
}

/** Asks the person at most once in a session, when the system has no answer. */
function ensurePermission(): Promise<NotificationPermission> {
  asked ??= invoke<NotificationPermission>(
    "request_notification_permission",
  ).catch(() => {
    asked = null;
    return "unavailable" as const;
  });
  return asked;
}

async function windowInFront(): Promise<boolean> {
  try {
    const window = getCurrentWindow();
    const [visible, focused, minimized] = await Promise.all([
      window.isVisible(),
      window.isFocused(),
      window.isMinimized(),
    ]);
    return visible && focused && !minimized;
  } catch {
    return typeof document !== "undefined" && document.hasFocus();
  }
}

async function enabled(): Promise<boolean> {
  try {
    const settings = await invoke<NotifySettings>("get_app_settings");
    return settings.system_notifications !== false;
  } catch {
    return false;
  }
}

/**
 * Ask for the permission ahead of the first notification, once there is
 * something that will need the person. macOS shows no badge on the Dock icon
 * without it either.
 */
export async function prepareNotifications(): Promise<void> {
  if (await enabled()) await ensurePermission();
}

/**
 * A notification from the OS, for an event the person would otherwise miss.
 * Does nothing when the setting is off or the window is in front, where the
 * app shows the event itself.
 */
export async function notifySystem(opts: SystemNotification): Promise<void> {
  if (await windowInFront()) return;
  if (!(await enabled())) return;
  if ((await ensurePermission()) === "denied") return;
  const body =
    opts.body && opts.body.length > MAX_BODY_CHARS
      ? `${opts.body.slice(0, MAX_BODY_CHARS - 1)}…`
      : opts.body;
  try {
    await invoke("show_system_notification", {
      notification: { ...opts, body: body || null },
    });
  } catch (error) {
    console.warn("System notification failed:", error);
  }
}

export function clearNotification(id: string): void {
  invoke("clear_system_notification", { id }).catch(() => undefined);
}
