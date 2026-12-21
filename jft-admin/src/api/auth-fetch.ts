/**
 * A `fetch` that signs requests with the session's access token and keeps the
 * session alive:
 *
 * - an access token about to expire is refreshed before the request;
 * - a 401 `unauthorized` (a missing, expired or revoked token; not a wrong
 *   password, which is `invalid_credentials`) triggers one refresh and one
 *   retry of the request;
 * - concurrent refreshes in this tab share one request, and a cross-tab lock
 *   (Web Locks) keeps other tabs from refreshing with the same single-use
 *   refresh token; a tab that waited reuses the tokens another tab stored;
 * - when the server refuses the refresh token, or the retried request is
 *   refused again, the session is over: it is cleared and `onSessionEnded`
 *   fires, so the app can send the user to the sign-in page.
 *
 * Transient failures (network, 429, 5xx) during a refresh keep the session.
 */
import {
  type SessionStore,
  type StoredSession,
  sessionFromTokens,
} from "./session";

export type SessionEndReason = "expired" | "revoked";

export interface AuthFetchOptions {
  store: SessionStore;
  fetch?: typeof fetch;
  now?: () => number;
  /** Refresh this long before the access token expires. */
  refreshSkewMs?: number;
  /** Runs `fn` while holding a lock shared by every tab. */
  withLock?: <T>(fn: () => Promise<T>) => Promise<T>;
  onSessionEnded?: (reason: SessionEndReason) => void;
  refreshPath?: string;
}

const UNSIGNED = ["/api/v1/auth/login", "/api/v1/auth/refresh"];

export function webLock<T>(fn: () => Promise<T>): Promise<T> {
  const locks = globalThis.navigator?.locks;
  return locks ? locks.request("jft-admin-session-refresh", fn) : fn();
}

export function createAuthFetch(options: AuthFetchOptions) {
  const {
    store,
    now = Date.now,
    refreshSkewMs = 30_000,
    withLock = webLock,
    onSessionEnded,
    refreshPath = "/api/v1/auth/refresh",
  } = options;
  const base: typeof fetch =
    options.fetch ?? ((...args) => globalThis.fetch(...args));
  let inflight: Promise<StoredSession | null> | null = null;

  function end(reason: SessionEndReason) {
    store.clear();
    onSessionEnded?.(reason);
  }

  const fresh = (s: StoredSession) => s.accessExpiresAt - now() > refreshSkewMs;

  async function doRefresh(
    staleAccessToken: string,
    origin: string,
  ): Promise<StoredSession | null> {
    const current = store.get();
    if (!current) return null;
    // Another tab, or an earlier refresh here, already renewed the tokens.
    if (current.accessToken !== staleAccessToken && fresh(current))
      return current;
    let response: Response;
    try {
      response = await base(
        new Request(new URL(refreshPath, origin), {
          method: "POST",
          headers: { "content-type": "application/json" },
          body: JSON.stringify({ refresh_token: current.refreshToken }),
        }),
      );
    } catch {
      return null;
    }
    if (response.status === 401) {
      end("expired");
      return null;
    }
    if (!response.ok) return null;
    try {
      const next = sessionFromTokens(await response.json(), now());
      store.set(next);
      return next;
    } catch {
      return null;
    }
  }

  /** One refresh at a time in this tab, and under the cross-tab lock. */
  function refresh(
    staleAccessToken: string,
    origin: string,
  ): Promise<StoredSession | null> {
    if (!inflight) {
      inflight = withLock(() => doRefresh(staleAccessToken, origin)).finally(
        () => {
          inflight = null;
        },
      );
    }
    return inflight;
  }

  function signed(request: Request, token: string): Request {
    const copy = new Request(request);
    copy.headers.set("authorization", `Bearer ${token}`);
    return copy;
  }

  async function authFetch(
    input: RequestInfo | URL,
    init?: RequestInit,
  ): Promise<Response> {
    const request = new Request(input, init);
    const url = new URL(request.url);
    let session = store.get();
    if (!session || UNSIGNED.some((p) => url.pathname.endsWith(p))) {
      return base(request);
    }
    if (!fresh(session)) {
      session = (await refresh(session.accessToken, url.origin)) ?? store.get();
      if (!session) return base(request);
    }
    const retry = request.clone();
    const response = await base(signed(request, session.accessToken));
    if (!(await isTokenRefused(response))) return response;
    const renewed = await refresh(session.accessToken, url.origin);
    if (!renewed) return response;
    const second = await base(signed(retry, renewed.accessToken));
    if (await isTokenRefused(second)) end("revoked");
    return second;
  }

  return { fetch: authFetch, refresh };
}

/** The server refused the credentials themselves (not, say, a wrong password). */
async function isTokenRefused(response: Response): Promise<boolean> {
  if (response.status !== 401) return false;
  try {
    const body: unknown = await response.clone().json();
    const code = (body as { error?: { code?: unknown } })?.error?.code;
    return code === undefined || code === "unauthorized";
  } catch {
    return true;
  }
}
