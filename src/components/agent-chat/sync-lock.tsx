import { useState } from "react";
import { useTranslation } from "react-i18next";
import { DeleteConfirmationDialog } from "@/components/delete-confirmation-dialog";
import { Button } from "@/components/ui/button";
import { useAgentChatSync } from "@/hooks/use-agent-chat";
import { spacedCode } from "@/lib/access";
import { eraseSyncedAgentChats, showNewAccessCode } from "@/lib/agent-chat";
import { translateBackendError } from "@/lib/backend-errors";
import { showErrorToast } from "@/lib/toast-utils";

/**
 * Shown while this device has to be let in: it has no key for the synced chats,
 * they were erased elsewhere, or it cannot check what another computer made. The
 * code goes into another computer. The way without one is to start again here.
 */
export function ChatSyncLock() {
  const { t } = useTranslation();
  const { sync } = useAgentChatSync();
  const [confirming, setConfirming] = useState(false);
  const [busy, setBusy] = useState(false);

  const state = sync.replaced
    ? "replaced"
    : sync.locked
      ? "locked"
      : sync.unsigned
        ? "unsigned"
        : null;
  if (state === null) return null;

  const run = async (act: () => Promise<void>) => {
    setBusy(true);
    try {
      await act();
      setConfirming(false);
    } catch (error) {
      showErrorToast(translateBackendError(t, error));
    } finally {
      setBusy(false);
    }
  };
  const link = "h-auto p-0 text-[11px]";
  const about = () => {
    if (state === "replaced") return t("agent.chat.sync.replaced");
    if (sync.usedUp) return t("agent.chat.sync.usedUp");
    if (state === "unsigned") return t("agent.chat.sync.unsigned");
    return sync.code
      ? t("agent.chat.sync.locked")
      : t("agent.chat.sync.connecting");
  };

  return (
    <div
      data-slot={`chat-sync-${state}`}
      className="mb-1.5 flex shrink-0 flex-col items-start gap-1.5 rounded-xl bg-foreground/5 px-2.5 py-2"
    >
      <p className="text-[11px] leading-4 text-muted-foreground">{about()}</p>
      {sync.code && (
        <output
          data-slot="chat-sync-code"
          className="font-mono text-lg tabular-nums select-text"
        >
          {spacedCode(sync.code)}
        </output>
      )}
      {sync.usedUp && (
        <Button
          type="button"
          variant="link"
          data-slot="chat-sync-new-code"
          className={link}
          disabled={busy}
          onClick={() => void run(showNewAccessCode)}
        >
          {t("agent.chat.sync.newCode")}
        </Button>
      )}
      {state === "replaced" ? (
        <Button
          type="button"
          variant="link"
          data-slot="chat-sync-keep"
          className={link}
          disabled={busy}
          onClick={() => void run(eraseSyncedAgentChats)}
        >
          {t("agent.chat.sync.keep")}
        </Button>
      ) : (
        <Button
          type="button"
          variant="link"
          data-slot="chat-sync-erase"
          className={link}
          onClick={() => {
            setConfirming(true);
          }}
        >
          {t("agent.chat.sync.startNew")}
        </Button>
      )}
      <DeleteConfirmationDialog
        isOpen={confirming}
        onClose={() => {
          setConfirming(false);
        }}
        onConfirm={() => run(eraseSyncedAgentChats)}
        title={t("agent.chat.sync.startNewTitle")}
        description={t("agent.chat.sync.startNewBody")}
        confirmButtonText={t("agent.chat.sync.eraseConfirm")}
        isLoading={busy}
      />
    </div>
  );
}
