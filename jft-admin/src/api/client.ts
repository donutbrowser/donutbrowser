/**
 * The typed API client (openapi-fetch over the generated `schema.d.ts`),
 * signed and refreshed by auth-fetch. Calls go to the same origin: the admin
 * panel is served next to the API (`/admin/` and `/api/` on one domain).
 */
import createClient from "openapi-fetch";
import { createAuthFetch, type SessionEndReason } from "./auth-fetch";
import type { components, paths } from "./schema";
import { createStorageSessionStore, memoryStorage } from "./session";

export type Schemas = components["schemas"];

export class ApiError extends Error {
  constructor(
    readonly status: number,
    readonly code: string,
    message: string,
    readonly requestId: string | null,
    readonly details: unknown,
  ) {
    super(message);
    this.name = "ApiError";
  }
}

export const sessionStore = createStorageSessionStore(
  typeof localStorage === "undefined" ? memoryStorage() : localStorage,
);

const sessionEndListeners = new Set<(reason: SessionEndReason) => void>();

export function onSessionEnded(listener: (reason: SessionEndReason) => void) {
  sessionEndListeners.add(listener);
  return () => {
    sessionEndListeners.delete(listener);
  };
}

export const authFetch = createAuthFetch({
  store: sessionStore,
  onSessionEnded: (reason) => {
    for (const listener of sessionEndListeners) listener(reason);
  },
});

export const api = createClient<paths>({
  baseUrl: globalThis.location?.origin ?? "http://localhost",
  fetch: (request) => authFetch.fetch(request),
});

interface ErrorEnvelope {
  error?: {
    code?: string;
    message?: string;
    request_id?: string | null;
    details?: unknown;
  };
}

export function toApiError(response: Response, body: unknown): ApiError {
  const error = (body as ErrorEnvelope | undefined)?.error;
  return new ApiError(
    response.status,
    error?.code ?? `http_${response.status}`,
    error?.message ?? response.statusText,
    error?.request_id ?? response.headers.get("x-request-id"),
    error?.details,
  );
}

/** The response data, or an ApiError for any non-2xx answer. */
export async function call<T>(
  request: Promise<{ data?: T; error?: unknown; response: Response }>,
): Promise<T> {
  const { data, error, response } = await request;
  if (!response.ok) throw toApiError(response, error);
  return data as T;
}
