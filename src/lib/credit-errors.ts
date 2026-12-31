import type { TFunction } from "i18next";
import { buyCredits } from "@/hooks/use-credits";
import { parseBackendError, translateBackendError } from "@/lib/backend-errors";
import { showErrorToast } from "@/lib/toast-utils";

const OUT_OF_CREDITS = new Set(["NO_CREDITS", "REMOTE_HOURS_EXHAUSTED"]);

/** Work that spends credits was refused: say why, and how to get more. */
export function showSpendError(t: TFunction, error: unknown) {
  const code = parseBackendError(error)?.code;
  showErrorToast(
    translateBackendError(t, error),
    code && OUT_OF_CREDITS.has(code)
      ? { action: { label: t("credits.buy"), onClick: buyCredits } }
      : undefined,
  );
}
