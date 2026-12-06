import * as React from "react";
import { useTranslation } from "react-i18next";
import { LuCheck, LuCircleDashed, LuX } from "react-icons/lu";
import {
  CheckPill,
  CheckSpinner,
  type CheckState,
} from "@/components/entity-page";
import {
  Tooltip,
  TooltipContent,
  TooltipTrigger,
} from "@/components/ui/tooltip";
import { translateBackendError } from "@/lib/backend-errors";
import { formatRelativeTime } from "@/lib/flag-utils";
import { showErrorToast, showSuccessToast } from "@/lib/toast-utils";
import { runVpnCheck, useVpnCheck } from "@/lib/vpn-check-store";
import type { VpnConfig } from "@/types";

interface VpnCheckButtonProps {
  vpn: VpnConfig;
  disabled?: boolean;
}

export function VpnCheckButton({ vpn, disabled = false }: VpnCheckButtonProps) {
  const { t } = useTranslation();
  const { checking, result } = useVpnCheck(vpn);

  const handleCheck = React.useCallback(async () => {
    try {
      const checked = await runVpnCheck(vpn);
      if (!checked) return;
      if (checked.is_valid) {
        showSuccessToast(t("vpnCheck.valid", { name: vpn.name }));
      } else {
        showErrorToast(t("vpnCheck.invalid", { name: vpn.name }));
      }
    } catch (error) {
      showErrorToast(
        t("vpnCheck.failed", { error: translateBackendError(t, error) }),
      );
    }
  }, [vpn, t]);

  const state: CheckState = checking
    ? "checking"
    : !result
      ? "idle"
      : result.is_valid
        ? "ok"
        : "failed";

  return (
    <Tooltip>
      <TooltipTrigger asChild>
        <CheckPill
          state={state}
          resultKey={result?.timestamp}
          onClick={() => void handleCheck()}
          disabled={disabled}
          aria-busy={checking}
          aria-label={t(
            checking ? "vpnCheck.tooltipChecking" : "vpnCheck.tooltipDefault",
          )}
          icon={
            state === "checking" ? (
              <CheckSpinner />
            ) : state === "ok" ? (
              <LuCheck className="text-success-text" />
            ) : state === "failed" ? (
              <LuX />
            ) : (
              <LuCircleDashed />
            )
          }
        >
          {state === "checking"
            ? t("appFeedback.checking")
            : state === "ok"
              ? t("entities.check.valid")
              : state === "failed"
                ? t("entities.check.invalid")
                : t("entities.check.notChecked")}
        </CheckPill>
      </TooltipTrigger>
      <TooltipContent>
        {checking ? (
          <p>{t("vpnCheck.tooltipChecking")}</p>
        ) : result ? (
          <div className="space-y-1">
            <p>
              {t(
                result.is_valid
                  ? "vpnCheck.tooltipValid"
                  : "vpnCheck.tooltipInvalid",
              )}
            </p>
            <p className="text-primary-foreground/75">
              {t("vpnCheck.tooltipChecked", {
                time: formatRelativeTime(result.timestamp),
              })}
            </p>
          </div>
        ) : (
          <p>{t("vpnCheck.tooltipDefault")}</p>
        )}
      </TooltipContent>
    </Tooltip>
  );
}
