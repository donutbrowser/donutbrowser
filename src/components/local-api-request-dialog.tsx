import { useEffect, useRef, useState } from "react";
import { useTranslation } from "react-i18next";
import { Button } from "@/components/ui/button";
import {
  Dialog,
  DialogContent,
  DialogDescription,
  DialogFooter,
  DialogHeader,
  DialogTitle,
} from "@/components/ui/dialog";
import { translateBackendError } from "@/lib/backend-errors";
import {
  answerLocalApiRequest,
  type LocalApiRequest,
  localApiRequest,
} from "@/lib/local-api-request";
import { showErrorToast, showSuccessToast } from "@/lib/toast-utils";

/**
 * The window comes to the front while the person works somewhere else. A click
 * or a key that was on its way there is no answer.
 */
const SETTLE_MS = 600;

/** The question of a program that opened a `donutbrowser://local-api` link. */
export function LocalApiRequestDialog({ ready }: { ready: boolean }) {
  const { t } = useTranslation();
  const [request, setRequest] = useState<LocalApiRequest | null>(null);
  const content = useRef<HTMLDivElement>(null);
  const shownAt = useRef(0);
  const shownId = ready ? request?.id : undefined;

  useEffect(() => {
    const off = localApiRequest.subscribe({ value: setRequest });
    localApiRequest
      .load()
      .then(setRequest)
      .catch((error: unknown) => {
        console.error("Failed to read who asks for the local API:", error);
      });
    return off;
  }, []);

  useEffect(() => {
    if (shownId) shownAt.current = performance.now();
  }, [shownId]);

  const answer = async (allow: boolean) => {
    if (!request || performance.now() - shownAt.current < SETTLE_MS) return;
    setRequest(null);
    try {
      await answerLocalApiRequest(request.id, allow);
      if (allow) {
        showSuccessToast(t("localApiRequest.allowed", { name: request.name }));
      }
    } catch (error) {
      showErrorToast(translateBackendError(t, error), {
        description: request.name,
      });
    }
  };

  return (
    <Dialog
      open={shownId !== undefined}
      onOpenChange={(open) => {
        if (!open) void answer(false);
      }}
    >
      <DialogContent
        ref={content}
        data-slot="local-api-request"
        className="sm:max-w-md"
        tabIndex={-1}
        // No button has the focus, so Enter answers nothing.
        onOpenAutoFocus={(event) => {
          event.preventDefault();
          content.current?.focus();
        }}
        onInteractOutside={(event) => {
          event.preventDefault();
        }}
      >
        <DialogHeader>
          <DialogTitle className="break-words">
            {t("localApiRequest.title", { name: request?.name })}
          </DialogTitle>
          <DialogDescription>{t("localApiRequest.body")}</DialogDescription>
        </DialogHeader>
        <p className="text-sm text-muted-foreground">
          {t("localApiRequest.ownName")}
        </p>
        {request && !request.isOn && (
          <p className="text-sm text-muted-foreground">
            {t("localApiRequest.turnsOn")}
          </p>
        )}
        <DialogFooter>
          <Button
            type="button"
            variant="outline"
            onClick={() => void answer(false)}
          >
            {t("localApiRequest.refuse")}
          </Button>
          <Button type="button" onClick={() => void answer(true)}>
            {t("localApiRequest.allow")}
          </Button>
        </DialogFooter>
      </DialogContent>
    </Dialog>
  );
}
