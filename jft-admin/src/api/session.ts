/**
 * The signed-in session: a short-lived access token and the rotating refresh
 * token, kept in localStorage so every tab shares one session. A refresh
 * token is single-use (the server revokes the whole session when an old one
 * comes back), so tabs must never refresh with a stale copy: see auth-fetch.
 */
import { tokenResponseSchema } from "@/lib/schemas";

export interface StoredSession {
  accessToken: string;
  refreshToken: string;
  /** Epoch milliseconds when the access token stops working. */
  accessExpiresAt: number;
  sessionId: string;
  sessionExpiresAt: string;
}

export interface SessionStore {
  get(): StoredSession | null;
  set(session: StoredSession): void;
  clear(): void;
}

export const SESSION_KEY = "jft-admin.session";

function isStoredSession(value: unknown): value is StoredSession {
  if (typeof value !== "object" || value === null) return false;
  const v = value as Record<string, unknown>;
  return (
    typeof v.accessToken === "string" &&
    typeof v.refreshToken === "string" &&
    typeof v.accessExpiresAt === "number" &&
    typeof v.sessionId === "string" &&
    typeof v.sessionExpiresAt === "string"
  );
}

export function createStorageSessionStore(
  storage: Pick<Storage, "getItem" | "setItem" | "removeItem">,
  key = SESSION_KEY,
): SessionStore {
  return {
    get() {
      const raw = storage.getItem(key);
      if (!raw) return null;
      try {
        const parsed: unknown = JSON.parse(raw);
        return isStoredSession(parsed) ? parsed : null;
      } catch {
        return null;
      }
    },
    set(session) {
      storage.setItem(key, JSON.stringify(session));
    },
    clear() {
      storage.removeItem(key);
    },
  };
}

export function memoryStorage(): Pick<
  Storage,
  "getItem" | "setItem" | "removeItem"
> {
  const values = new Map<string, string>();
  return {
    getItem: (k) => values.get(k) ?? null,
    setItem: (k, v) => {
      values.set(k, v);
    },
    removeItem: (k) => {
      values.delete(k);
    },
  };
}

/** A `/auth/login` or `/auth/refresh` answer as a stored session. */
export function sessionFromTokens(body: unknown, now: number): StoredSession {
  const tokens = tokenResponseSchema.parse(body);
  return {
    accessToken: tokens.access_token,
    refreshToken: tokens.refresh_token,
    accessExpiresAt: now + tokens.expires_in * 1000,
    sessionId: tokens.session_id,
    sessionExpiresAt: tokens.session_expires_at,
  };
}
