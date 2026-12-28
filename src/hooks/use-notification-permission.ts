import { invoke } from "@tauri-apps/api/core";
import { useCallback, useEffect, useState } from "react";
import {
  type NotificationPermission,
  notificationPermission,
} from "@/lib/system-notify";

/**
 * Whether the system lets Donut notify, read while `open` and again when the
 * window comes back from the system's settings.
 */
export function useNotificationPermission(open: boolean) {
  const [permission, setPermission] = useState<NotificationPermission | null>(
    null,
  );
  useEffect(() => {
    if (!open) return;
    let disposed = false;
    const read = () => {
      notificationPermission()
        .then((next) => {
          if (!disposed) setPermission(next);
        })
        .catch(() => undefined);
    };
    read();
    window.addEventListener("focus", read);
    return () => {
      disposed = true;
      window.removeEventListener("focus", read);
    };
  }, [open]);

  const ask = useCallback(async () => {
    try {
      setPermission(
        await invoke<NotificationPermission>("request_notification_permission"),
      );
    } catch {
      // The row then stays as it was.
    }
  }, []);
  return { permission, ask };
}
