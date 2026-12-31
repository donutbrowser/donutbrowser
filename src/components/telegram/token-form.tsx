import { useId, useState } from "react";
import { useTranslation } from "react-i18next";
import { LoadingButton } from "@/components/loading-button";
import { Button } from "@/components/ui/button";
import { Input } from "@/components/ui/input";
import { Label } from "@/components/ui/label";
import { parseBackendError, translateBackendError } from "@/lib/backend-errors";
import { connectTelegram, type TelegramState } from "@/lib/telegram";

/**
 * The bot's token. A bot whose messages go to another service is taken over
 * only after the person agrees.
 */
export function TokenForm({
  onConnected,
  onCancel,
}: {
  onConnected: (state: TelegramState) => void;
  onCancel?: () => void;
}) {
  const { t } = useTranslation();
  const id = useId();
  const [token, setToken] = useState("");
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<unknown>(null);
  const parsed = error === null ? null : parseBackendError(error);
  const webhookHost =
    parsed?.code === "TELEGRAM_WEBHOOK_SET"
      ? (parsed.params?.host ?? "")
      : null;

  const connect = async (replaceWebhook: boolean) => {
    setBusy(true);
    setError(null);
    try {
      const state = await connectTelegram(token, replaceWebhook);
      setToken("");
      onConnected(state);
    } catch (reason) {
      setError(reason);
    } finally {
      setBusy(false);
    }
  };

  return (
    <form
      data-slot="telegram-token-form"
      className="flex flex-col gap-2"
      onSubmit={(event) => {
        event.preventDefault();
        void connect(false);
      }}
    >
      <Label htmlFor={id} className="sr-only">
        {t("telegram.token")}
      </Label>
      <div className="flex flex-wrap items-center gap-2">
        <Input
          id={id}
          type="password"
          value={token}
          autoComplete="off"
          spellCheck={false}
          placeholder="123456789:AAE…"
          aria-invalid={error !== null && webhookHost === null}
          aria-describedby={error === null ? undefined : `${id}-error`}
          data-slot="telegram-token"
          className="h-9 min-w-56 flex-1 font-mono text-xs md:text-xs"
          onChange={(event) => {
            setToken(event.target.value);
            setError(null);
          }}
        />
        <LoadingButton
          type="submit"
          size="sm"
          isLoading={busy}
          disabled={busy || token.trim() === ""}
          data-slot="telegram-connect"
          className="h-9 rounded-lg text-xs"
        >
          {t("telegram.connect")}
        </LoadingButton>
        {onCancel && (
          <Button
            type="button"
            variant="subtle"
            size="sm"
            className="h-9 rounded-lg text-xs"
            onClick={onCancel}
          >
            {t("common.buttons.cancel")}
          </Button>
        )}
      </div>
      {webhookHost !== null ? (
        <div
          id={`${id}-error`}
          data-slot="telegram-webhook"
          className="flex flex-wrap items-center gap-x-4 gap-y-2 rounded-xl bg-warning/10 px-3 py-2.5"
        >
          <p className="min-w-48 flex-1 text-xs leading-5 text-pretty">
            {t("telegram.webhook", { host: webhookHost })}
          </p>
          <Button
            type="button"
            variant="soft"
            size="sm"
            disabled={busy}
            data-slot="telegram-take-over"
            className="h-8 rounded-lg text-xs"
            onClick={() => void connect(true)}
          >
            {t("telegram.useBot")}
          </Button>
        </div>
      ) : (
        error !== null && (
          <p
            id={`${id}-error`}
            role="alert"
            data-slot="telegram-token-error"
            className="text-xs text-destructive-text"
          >
            {translateBackendError(t, error)}
          </p>
        )
      )}
    </form>
  );
}
