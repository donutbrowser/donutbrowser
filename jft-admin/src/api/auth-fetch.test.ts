import { beforeEach, describe, expect, it, vi } from "vitest";
import { createAuthFetch } from "./auth-fetch";
import {
  createStorageSessionStore,
  memoryStorage,
  type SessionStore,
  type StoredSession,
} from "./session";

const ORIGIN = "https://jft.example.test";
const NOW = 1_800_000_000_000;

function json(status: number, body: unknown): Response {
  return new Response(JSON.stringify(body), {
    status,
    headers: { "content-type": "application/json" },
  });
}

const unauthorized = () =>
  json(401, {
    error: { code: "unauthorized", message: "Invalid or expired access token" },
  });

function tokens(n: number) {
  return {
    access_token: `access-${n}`,
    token_type: "Bearer",
    expires_in: 900,
    refresh_token: `refresh-${n}`,
    session_id: "session-1",
    session_expires_at: "2027-01-20T10:00:00Z",
  };
}

function session(n: number, expiresIn = 900_000): StoredSession {
  return {
    accessToken: `access-${n}`,
    refreshToken: `refresh-${n}`,
    accessExpiresAt: NOW + expiresIn,
    sessionId: "session-1",
    sessionExpiresAt: "2027-01-20T10:00:00Z",
  };
}

/** A fake server: valid access tokens and the refresh tokens it accepts. */
function fakeServer(
  opts: { refreshStatus?: number; validAccess?: Set<string> } = {},
) {
  const validAccess = opts.validAccess ?? new Set(["access-1"]);
  let issued = 1;
  const calls: { path: string; auth: string | null; body?: string }[] = [];
  const fetch = vi.fn(async (input: RequestInfo | URL, init?: RequestInit) => {
    const request = new Request(input, init);
    const path = new URL(request.url).pathname;
    const body = request.method === "POST" ? await request.text() : undefined;
    calls.push({ path, auth: request.headers.get("authorization"), body });
    if (path === "/api/v1/auth/refresh") {
      if (opts.refreshStatus)
        return json(opts.refreshStatus, { error: { code: "x" } });
      issued += 1;
      validAccess.add(`access-${issued}`);
      return json(200, tokens(issued));
    }
    if (path === "/api/v1/auth/login") return json(200, tokens(99));
    if (path === "/api/v1/auth/password") {
      return json(401, {
        error: { code: "invalid_credentials", message: "Wrong" },
      });
    }
    const token = request.headers.get("authorization")?.replace("Bearer ", "");
    if (!token || !validAccess.has(token)) return unauthorized();
    return json(200, { ok: true, token });
  });
  return { fetch, calls, validAccess };
}

let store: SessionStore;

beforeEach(() => {
  store = createStorageSessionStore(memoryStorage());
});

function client(server: ReturnType<typeof fakeServer>, extra = {}) {
  const ended = vi.fn();
  const { fetch } = createAuthFetch({
    store,
    fetch: server.fetch as unknown as typeof globalThis.fetch,
    now: () => NOW,
    withLock: (fn) => fn(),
    onSessionEnded: ended,
    ...extra,
  });
  return { fetch, ended };
}

describe("createAuthFetch", () => {
  it("signs requests with the access token", async () => {
    store.set(session(1));
    const server = fakeServer();
    const { fetch } = client(server);
    const response = await fetch(`${ORIGIN}/api/v1/orgs`);
    expect(response.status).toBe(200);
    expect(server.calls[0].auth).toBe("Bearer access-1");
  });

  it("refreshes once on 401 and retries with the new token", async () => {
    store.set(session(1));
    const server = fakeServer({ validAccess: new Set() });
    const { fetch, ended } = client(server);
    const response = await fetch(`${ORIGIN}/api/v1/orgs`, {
      method: "POST",
      body: JSON.stringify({ name: "x" }),
    });
    expect(response.status).toBe(200);
    expect(server.calls.map((c) => c.path)).toEqual([
      "/api/v1/orgs",
      "/api/v1/auth/refresh",
      "/api/v1/orgs",
    ]);
    expect(JSON.parse(server.calls[1].body ?? "{}")).toEqual({
      refresh_token: "refresh-1",
    });
    // The retried request keeps its body.
    expect(server.calls[2]).toMatchObject({
      auth: "Bearer access-2",
      body: '{"name":"x"}',
    });
    // The rotated refresh token replaces the used one.
    expect(store.get()).toMatchObject({
      accessToken: "access-2",
      refreshToken: "refresh-2",
    });
    expect(ended).not.toHaveBeenCalled();
  });

  it("shares one refresh between concurrent requests", async () => {
    store.set(session(1));
    const server = fakeServer({ validAccess: new Set() });
    const { fetch } = client(server);
    const responses = await Promise.all(
      [1, 2, 3].map(() => fetch(`${ORIGIN}/api/v1/orgs`)),
    );
    expect(responses.map((r) => r.status)).toEqual([200, 200, 200]);
    expect(
      server.calls.filter((c) => c.path === "/api/v1/auth/refresh"),
    ).toHaveLength(1);
  });

  it("refreshes before sending when the access token is about to expire", async () => {
    store.set(session(1, 10_000));
    const server = fakeServer();
    const { fetch } = client(server);
    await fetch(`${ORIGIN}/api/v1/orgs`);
    expect(server.calls.map((c) => c.path)).toEqual([
      "/api/v1/auth/refresh",
      "/api/v1/orgs",
    ]);
    expect(server.calls[1].auth).toBe("Bearer access-2");
  });

  it("reuses tokens another tab already refreshed", async () => {
    store.set(session(1));
    const server = fakeServer({ validAccess: new Set(["access-7"]) });
    const { fetch } = client(server, {
      // The other tab finished its refresh while this one waited for the lock.
      withLock: async <T>(fn: () => Promise<T>) => {
        store.set(session(7));
        return fn();
      },
    });
    const response = await fetch(`${ORIGIN}/api/v1/orgs`);
    expect(response.status).toBe(200);
    expect(server.calls.some((c) => c.path === "/api/v1/auth/refresh")).toBe(
      false,
    );
    expect(server.calls.at(-1)?.auth).toBe("Bearer access-7");
  });

  it("ends the session when the refresh token is refused", async () => {
    store.set(session(1));
    const server = fakeServer({ validAccess: new Set(), refreshStatus: 401 });
    const { fetch, ended } = client(server);
    const response = await fetch(`${ORIGIN}/api/v1/orgs`);
    expect(response.status).toBe(401);
    expect(store.get()).toBeNull();
    expect(ended).toHaveBeenCalledExactlyOnceWith("expired");
  });

  it("ends the session when the renewed token is refused too", async () => {
    store.set(session(1));
    const server = fakeServer({ validAccess: new Set() });
    // Every new access token is refused: the account was disabled.
    server.validAccess.add = () => server.validAccess;
    const { fetch, ended } = client(server);
    const response = await fetch(`${ORIGIN}/api/v1/orgs`);
    expect(response.status).toBe(401);
    expect(ended).toHaveBeenCalledExactlyOnceWith("revoked");
    expect(store.get()).toBeNull();
  });

  it("keeps the session when the refresh fails for a passing reason", async () => {
    store.set(session(1));
    const server = fakeServer({ validAccess: new Set(), refreshStatus: 503 });
    const { fetch, ended } = client(server);
    const response = await fetch(`${ORIGIN}/api/v1/orgs`);
    expect(response.status).toBe(401);
    expect(ended).not.toHaveBeenCalled();
    expect(store.get()?.refreshToken).toBe("refresh-1");
  });

  it("does not refresh on a wrong password", async () => {
    store.set(session(1));
    const server = fakeServer();
    const { fetch, ended } = client(server);
    const response = await fetch(`${ORIGIN}/api/v1/auth/password`, {
      method: "POST",
      body: "{}",
    });
    expect(response.status).toBe(401);
    expect(server.calls).toHaveLength(1);
    expect(ended).not.toHaveBeenCalled();
  });

  it("leaves sign-in requests unsigned", async () => {
    store.set(session(1));
    const server = fakeServer();
    const { fetch } = client(server);
    await fetch(`${ORIGIN}/api/v1/auth/login`, { method: "POST", body: "{}" });
    expect(server.calls[0].auth).toBeNull();
  });

  it("sends requests unsigned without a session", async () => {
    const server = fakeServer();
    const { fetch, ended } = client(server);
    const response = await fetch(`${ORIGIN}/api/v1/version`);
    expect(server.calls[0].auth).toBeNull();
    expect(response.status).toBe(401);
    expect(ended).not.toHaveBeenCalled();
  });
});

describe("session store", () => {
  it("ignores a damaged stored value", () => {
    const storage = memoryStorage();
    storage.setItem("jft-admin.session", "{not json");
    expect(createStorageSessionStore(storage).get()).toBeNull();
    storage.setItem("jft-admin.session", JSON.stringify({ accessToken: 1 }));
    expect(createStorageSessionStore(storage).get()).toBeNull();
  });
});
