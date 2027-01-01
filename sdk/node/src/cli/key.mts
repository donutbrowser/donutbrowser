/** The token of the local API: from the environment, else from the file that `donut key` wrote. */

import { mkdirSync, readFileSync, writeFileSync } from "node:fs";
import { homedir } from "node:os";
import { dirname, join } from "node:path";

function keyFile(): string {
  const { APPDATA, XDG_CONFIG_HOME } = process.env;
  const base =
    process.platform === "win32"
      ? (APPDATA ?? join(homedir(), "AppData", "Roaming"))
      : (XDG_CONFIG_HOME ?? join(homedir(), ".config"));
  return join(base, "donutbrowser-cli", "key");
}

export function readKey(): string | undefined {
  const fromEnv = process.env.DONUT_API_KEY ?? process.env.DONUT_API_TOKEN;
  if (fromEnv) return fromEnv.trim();
  try {
    return readFileSync(keyFile(), "utf8").trim() || undefined;
  } catch {
    return undefined;
  }
}

/** Saves the token for this user only and gives the path of the file. */
export function saveKey(key: string): string {
  const file = keyFile();
  mkdirSync(dirname(file), { recursive: true, mode: 0o700 });
  writeFileSync(file, `${key}\n`, { mode: 0o600 });
  return file;
}
