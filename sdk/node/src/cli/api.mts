/** Requests to the local REST API of Donut Browser. */

import { readKey } from "./key.mts";

const DEFAULT_PORT = "10108";
const TIMEOUT_MS = 60_000;

/** A failure with its remedy. The command prints both and ends with `exitCode`. */
export class CliError extends Error {
  readonly fix: string;
  readonly exitCode: number;

  constructor(message: string, fix: string, exitCode = 1) {
    super(message);
    this.name = "CliError";
    this.fix = fix;
    this.exitCode = exitCode;
  }
}

export interface Answer {
  status: number;
  /** Parsed JSON, else the text, else null. */
  body: unknown;
  retryAfter: string | null;
}

/** The key goes to this address, so nothing but a number may follow the host. */
export function baseUrl(): string {
  const port = process.env.DONUT_API_PORT ?? DEFAULT_PORT;
  if (!/^\d{1,5}$/.test(port)) {
    throw new CliError(
      `DONUT_API_PORT is not a port number: ${port}`,
      "Set it to the port in Donut under Integrations > Local API.",
    );
  }
  return `http://127.0.0.1:${port}`;
}

const NOT_REACHABLE =
  "Ask the person to open Donut, go to Integrations > Local API and turn on " +
  '"Enable local API server". With another port there, set DONUT_API_PORT.';

const FIXES: Readonly<Record<number, string>> = {
  400: "Compare the request with: donut api GET /openapi.json",
  401: "Set DONUT_API_KEY, or run: donut key - < file. The token is in Donut under Integrations > Local API.",
  402: "Do not repeat this. The plan does not include it, or no credits are left: https://donutbrowser.com/pricing",
  403: "Ask the person to open Donut and accept the terms, or to sign in when this needs an account.",
  404: "Check the ID, the group or the tag, and that the profile runs when the call needs its page. List the profiles with: donut profiles",
  409: "Another person, agent or browser uses the profile. Choose another one or wait.",
  422: "Compare the request with: donut api GET /openapi.json",
  429: "Wait before the next call.",
};

/** One request. It throws only when the app cannot be reached. */
export async function request(
  method: string,
  path: string,
  payload?: unknown,
): Promise<Answer> {
  const key = readKey();
  const headers: Record<string, string> = { Accept: "application/json" };
  if (key) headers.Authorization = `Bearer ${key}`;
  if (payload !== undefined) headers["Content-Type"] = "application/json";

  const base = baseUrl();
  let response: Response;
  let text: string;
  try {
    response = await fetch(base + path, {
      method,
      headers,
      signal: AbortSignal.timeout(TIMEOUT_MS),
      ...(payload === undefined ? {} : { body: JSON.stringify(payload) }),
    });
    text = await response.text();
  } catch {
    throw new CliError(`No answer from Donut at ${base}.`, NOT_REACHABLE);
  }
  let body: unknown = text === "" ? null : text;
  try {
    body = JSON.parse(text);
  } catch {
    // Errors come as plain text too.
  }
  return {
    status: response.status,
    body,
    retryAfter: response.headers.get("retry-after"),
  };
}

/** One request that must succeed. */
export async function call<T>(
  method: string,
  path: string,
  payload?: unknown,
): Promise<T> {
  const { status, body, retryAfter } = await request(method, path, payload);
  if (status < 400) return body as T;
  const detail =
    typeof body === "string" ? body : body === null ? "" : JSON.stringify(body);
  const wait = retryAfter
    ? `Wait ${retryAfter} seconds before the next call.`
    : undefined;
  throw new CliError(
    `${method} ${path} answered ${status}${detail ? `: ${detail}` : ""}`,
    wait ??
      FIXES[status] ??
      "Look at the message in Donut, then try again once.",
  );
}
