import { invoke } from "@tauri-apps/api/core";
import { useState } from "react";
import { useTranslation } from "react-i18next";
import { LoadingButton } from "@/components/loading-button";
import { parseBackendError, translateBackendError } from "@/lib/backend-errors";
import { showErrorToast, showSuccessToast } from "@/lib/toast-utils";
import { cn } from "@/lib/utils";

const TOO_OLD = new Set(["AGENT_UPDATE_BROWSER", "AGENT_UNSUPPORTED"]);

/** Whether a task did not start because its browser is too old. */
export function needsBrowserUpdate(error: string | null): boolean {
  return error !== null && TOO_OLD.has(parseBackendError(error)?.code ?? "");
}

/** The agent needs a newer browser: why, and the way to get it. */
export function UpdateBrowser({ className }: { className?: string }) {
  const { t } = useTranslation();
  const [updating, setUpdating] = useState(false);
  const update = async () => {
    setUpdating(true);
    try {
      await invoke("update_browser_for_agent");
      showSuccessToast(t("agent.updateBrowser.done"), {
        description: t("agent.updateBrowser.next"),
      });
    } catch (error) {
      showErrorToast(translateBackendError(t, error));
    } finally {
      setUpdating(false);
    }
  };
  return (
    <div
      data-slot="agent-update-browser"
      className={cn(
        "flex flex-wrap items-center justify-between gap-x-4 gap-y-3 rounded-xl bg-foreground/5 p-4",
        className,
      )}
    >
      <span className="text-sm font-medium">
        {t("backendErrors.agentUpdateBrowser")}
      </span>
      <LoadingButton
        type="button"
        size="sm"
        isLoading={updating}
        className="h-8 text-xs"
        onClick={() => void update()}
      >
        {t("agent.updateBrowser.action")}
      </LoadingButton>
    </div>
  );
}
