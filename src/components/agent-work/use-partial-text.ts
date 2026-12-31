import { useCallback } from "react";
import { useTranslation } from "react-i18next";
import { partialReason } from "@/lib/agent-work";

/** Says why an answer is not complete. */
export function usePartialText() {
  const { t } = useTranslation();
  return useCallback(
    (ended: Parameters<typeof partialReason>[0]) => {
      const { reason, steps } = partialReason(ended);
      return t(`agent.partial.${reason}`, { n: steps });
    },
    [t],
  );
}
