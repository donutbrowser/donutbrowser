import type { TFunction } from "i18next";
import { ApiError } from "@/api/client";

export const ERROR_CODES = [
  "bad_request",
  "unauthorized",
  "invalid_credentials",
  "totp_required",
  "invalid_totp",
  "account_disabled",
  "oidc_failed",
  "forbidden",
  "quota_exceeded",
  "not_found",
  "method_not_allowed",
  "conflict",
  "validation_failed",
  "rate_limited",
  "unavailable",
  "internal_error",
] as const;

/** Codes whose server message adds what the translated title cannot say. */
const WITH_SERVER_MESSAGE = new Set([
  "forbidden",
  "quota_exceeded",
  "conflict",
  "validation_failed",
  "not_found",
  "bad_request",
]);

/** A message for the user: translated by error code, with the server's detail where useful. */
export function describeError(t: TFunction, error: unknown): string {
  if (error instanceof ApiError) {
    const known = (ERROR_CODES as readonly string[]).includes(error.code);
    const title = known
      ? t(`errors.codes.${error.code}`)
      : t("errors.http", { status: error.status });
    return WITH_SERVER_MESSAGE.has(error.code) && error.message
      ? `${title}: ${error.message}`
      : title;
  }
  if (error instanceof TypeError) return t("errors.network");
  return t("errors.unknown");
}

export function requestIdOf(error: unknown): string | null {
  return error instanceof ApiError ? error.requestId : null;
}

export function isForbidden(error: unknown): boolean {
  return error instanceof ApiError && error.status === 403;
}
