import { invoke } from "@tauri-apps/api/core";
import { useEffect } from "react";

/** The longest the window waits for the page's first data. */
const LONGEST_WAIT_MS = 1500;

let told = false;

/**
 * Shows the app window once the page has drawn what it loads first, or after
 * a short wait when that takes long. The window opens hidden, so the theme
 * and the first content never flash.
 */
export function useMainWindowReady(ready: boolean) {
  useEffect(() => {
    if (told) return;
    const tell = () => {
      if (told) return;
      told = true;
      void invoke("main_window_ready").catch(() => {});
    };
    if (ready) {
      tell();
      return;
    }
    const timer = window.setTimeout(tell, LONGEST_WAIT_MS);
    return () => window.clearTimeout(timer);
  }, [ready]);
}
