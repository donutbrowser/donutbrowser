/** `donut check`: what the setup still needs, and who does it. */

import { baseUrl, CliError, request } from "./api.mts";

export interface Item {
  name: string;
  ok: boolean;
  /** Without a required item nothing works. The others limit what works. */
  required: boolean;
  detail: string;
}

const DRIVES_BROWSERS = new Set(["pro", "team", "enterprise"]);

async function apiItem(): Promise<Item> {
  const item = { name: "Local API", required: true };
  try {
    const { status } = await request("GET", "/openapi.json");
    return {
      ...item,
      ok: status === 200,
      detail: `${baseUrl()} answered ${status}`,
    };
  } catch (error) {
    if (!(error instanceof CliError)) throw error;
    return { ...item, ok: false, detail: `${error.message} ${error.fix}` };
  }
}

async function tokenItem(): Promise<Item> {
  const { status } = await request("GET", "/v1/profiles");
  const details: Readonly<Record<number, string>> = {
    200: "The token is right",
    401: "The token is missing or wrong. Ask the person for it (Integrations > Local API), then set DONUT_API_KEY or run: donut key -",
    403: "Ask the person to open Donut and accept the terms of Wayfern",
  };
  return {
    name: "Token",
    required: true,
    ok: status === 200,
    detail: details[status] ?? `GET /v1/profiles answered ${status}`,
  };
}

async function planItems(): Promise<Item[]> {
  const { status, body } = await request("GET", "/v1/credits");
  const { plan, left, free } = (body ?? {}) as {
    plan?: string;
    left?: number;
    free?: { left?: number } | null;
  };
  const signedIn = status === 200 && typeof plan === "string";
  const paid = signedIn && plan.toLowerCase() !== "free";
  const drives = signedIn && DRIVES_BROWSERS.has(plan.toLowerCase());
  return [
    {
      name: "Start and drive browsers",
      required: false,
      ok: drives,
      detail: drives
        ? `Plan: ${plan}`
        : "Needs Pro, Team or Enterprise. Only the person can buy a plan: https://donutbrowser.com/pricing",
    },
    {
      name: "Tasks for Donut's agent",
      required: false,
      ok: paid,
      detail: paid
        ? `Plan: ${plan}, ${(left ?? 0) + (free?.left ?? 0)} credits left`
        : "Needs Solo or higher, and credits. Only the person can buy a plan: https://donutbrowser.com/pricing",
    },
  ];
}

export async function check(): Promise<Item[]> {
  const api = await apiItem();
  if (!api.ok) return [api];
  const token = await tokenItem();
  if (!token.ok) return [api, token];
  return [api, token, ...(await planItems())];
}
