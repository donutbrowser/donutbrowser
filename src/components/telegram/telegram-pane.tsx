import { openUrl } from "@tauri-apps/plugin-opener";
import { useId, useState } from "react";
import { useTranslation } from "react-i18next";
import { SidebarToggle } from "@/components/agent-shell";
import { PaneHeader } from "@/components/agent-tasks/parts";
import { DeleteConfirmationDialog } from "@/components/delete-confirmation-dialog";
import { QrCode } from "@/components/telegram/qr-code";
import { TokenForm } from "@/components/telegram/token-form";
import { AnimatedSwitch } from "@/components/ui/animated-switch";
import { Button } from "@/components/ui/button";
import { FadingScrollArea } from "@/components/ui/fading-scroll-area";
import { Label } from "@/components/ui/label";
import { Skeleton } from "@/components/ui/skeleton";
import { useTelegram, useTelegramPageOpen } from "@/hooks/use-telegram";
import { translateBackendError } from "@/lib/backend-errors";
import {
  BOT_FATHER_URL,
  disconnectTelegram,
  dismissTelegramWarning,
  sendTelegramTest,
  setTelegramOptions,
  startTelegramPairing,
  type TelegramState,
  unpairTelegram,
} from "@/lib/telegram";
import { showErrorToast, showSuccessToast } from "@/lib/toast-utils";
import { cn } from "@/lib/utils";

const SMALL_BUTTON = "h-8 rounded-lg text-xs";

/** Runs one action of the pane at a time and shows why it failed. */
function useAction(adopt: (state: TelegramState) => void) {
  const { t } = useTranslation();
  const [busy, setBusy] = useState(false);
  const run = async (action: () => Promise<TelegramState | void>) => {
    setBusy(true);
    try {
      const next = await action();
      if (next) adopt(next);
      return true;
    } catch (error) {
      showErrorToast(translateBackendError(t, error));
      return false;
    } finally {
      setBusy(false);
    }
  };
  return [busy, run] as const;
}

/** How to make a bot, and the field for its token. */
function Setup({ onConnected }: { onConnected: (s: TelegramState) => void }) {
  const { t } = useTranslation();
  return (
    <ol className="flex list-decimal flex-col gap-5 pl-5 text-sm leading-6 marker:text-muted-foreground marker:tabular-nums">
      <li className="pl-1">
        <div className="flex flex-col items-start gap-2">
          <p className="max-w-prose text-pretty">{t("telegram.stepBot")}</p>
          <Button
            type="button"
            variant="soft"
            size="sm"
            data-slot="telegram-bot-father"
            className={SMALL_BUTTON}
            onClick={() => void openUrl(BOT_FATHER_URL)}
          >
            {t("telegram.openBotFather")}
          </Button>
        </div>
      </li>
      <li className="pl-1">
        <div className="flex flex-col gap-2">
          <p>{t("telegram.stepToken")}</p>
          <TokenForm onConnected={onConnected} />
        </div>
      </li>
    </ol>
  );
}

/** The one-time code that ties the person's account to this app. */
function Pairing({
  state,
  adopt,
}: {
  state: TelegramState;
  adopt: (state: TelegramState) => void;
}) {
  const { t, i18n } = useTranslation();
  const [busy, run] = useAction(adopt);
  const { pairing } = state;
  return (
    <div
      data-slot="telegram-pairing"
      className="flex flex-wrap items-center gap-x-6 gap-y-4"
    >
      {pairing?.qr && <QrCode qr={pairing.qr} label={t("telegram.qrLabel")} />}
      <div className="flex min-w-56 flex-1 flex-col items-start gap-2">
        <h4 className="text-sm font-medium">{t("telegram.pairTitle")}</h4>
        <p className="max-w-prose text-sm leading-6 text-pretty">
          {state.pairingFailed && !pairing
            ? t("telegram.pairFailed")
            : t("telegram.pairBody")}
        </p>
        {pairing ? (
          <>
            <p className="text-xs text-muted-foreground tabular-nums">
              {t("telegram.expires", {
                time: new Date(pairing.expiresAt).toLocaleTimeString(
                  i18n.language,
                  { hour: "numeric", minute: "2-digit" },
                ),
              })}
            </p>
            <Button
              type="button"
              variant="soft"
              size="sm"
              data-slot="telegram-open-link"
              data-url={pairing.url}
              className={cn(SMALL_BUTTON, "mt-1")}
              onClick={() => void openUrl(pairing.url)}
            >
              {t("telegram.openLink")}
            </Button>
          </>
        ) : (
          <Button
            type="button"
            size="sm"
            disabled={busy || state.link === "off"}
            data-slot="telegram-show-code"
            className={cn(SMALL_BUTTON, "mt-1")}
            onClick={() => void run(startTelegramPairing)}
          >
            {t("telegram.showCode")}
          </Button>
        )}
      </div>
    </div>
  );
}

function Choice({
  label,
  hint,
  checked,
  slot,
  onChange,
}: {
  label: string;
  hint?: string;
  checked: boolean;
  slot: string;
  onChange: (next: boolean) => void;
}) {
  const id = useId();
  return (
    <div className="flex items-start justify-between gap-6">
      <div className="flex min-w-0 flex-1 flex-col gap-0.5">
        <Label htmlFor={id} className="text-sm leading-6 font-normal">
          {label}
        </Label>
        {hint && (
          <p
            id={`${id}-hint`}
            className="max-w-prose text-xs leading-5 text-pretty text-muted-foreground"
          >
            {hint}
          </p>
        )}
      </div>
      <AnimatedSwitch
        id={id}
        checked={checked}
        aria-describedby={hint ? `${id}-hint` : undefined}
        data-slot={slot}
        className="mt-1"
        onCheckedChange={onChange}
      />
    </div>
  );
}

/** Another program read the bot, so its token may be stolen. */
function SharedWarning({
  sharedAt,
  adopt,
}: {
  sharedAt: number;
  adopt: (state: TelegramState) => void;
}) {
  const { t, i18n } = useTranslation();
  const [busy, run] = useAction(adopt);
  const [replacing, setReplacing] = useState(false);
  return (
    <section
      role="alert"
      data-slot="telegram-shared"
      className="flex flex-col gap-3 rounded-2xl bg-warning/10 p-4"
    >
      <div className="flex flex-col gap-1">
        <p className="max-w-prose text-sm leading-6 font-medium text-pretty">
          {t("telegram.shared")}
        </p>
        <p className="text-xs text-warning-text tabular-nums">
          {t("telegram.sharedSince", {
            when: new Date(sharedAt).toLocaleString(i18n.language, {
              dateStyle: "medium",
              timeStyle: "short",
            }),
          })}
        </p>
      </div>
      {replacing ? (
        <TokenForm
          onConnected={(state) => {
            setReplacing(false);
            adopt(state);
          }}
          onCancel={() => {
            setReplacing(false);
          }}
        />
      ) : (
        <div className="flex flex-wrap gap-2">
          <Button
            type="button"
            size="sm"
            data-slot="telegram-new-token"
            className={SMALL_BUTTON}
            onClick={() => {
              setReplacing(true);
            }}
          >
            {t("telegram.newToken")}
          </Button>
          <Button
            type="button"
            variant="subtle"
            size="sm"
            disabled={busy}
            data-slot="telegram-shared-ok"
            className={SMALL_BUTTON}
            onClick={() => void run(dismissTelegramWarning)}
          >
            {t("telegram.mySecondComputer")}
          </Button>
        </div>
      )}
    </section>
  );
}

/** The state in words: who Donut writes to, or what is wrong. */
function Status({
  state,
  adopt,
}: {
  state: TelegramState;
  adopt: (state: TelegramState) => void;
}) {
  const { t } = useTranslation();
  const [busy, run] = useAction(adopt);
  // The warning above says it already, and Donut keeps trying.
  const warned =
    state.sharedAt !== null &&
    (state.problem?.includes("TELEGRAM_BOT_SHARED") ?? false);
  const words =
    state.link === "problem" && state.problem && !warned
      ? translateBackendError(t, state.problem)
      : state.link === "on" && state.person
        ? t("telegram.writesTo", { name: state.person.name })
        : state.link === "on"
          ? null
          : t("telegram.connecting");
  const refused = state.problem?.includes("TELEGRAM_TOKEN_REFUSED") ?? false;
  return (
    <section className="flex flex-col gap-3">
      <div className="flex flex-wrap items-center justify-between gap-x-6 gap-y-3">
        <div className="flex min-w-56 flex-1 flex-col gap-0.5">
          {words && (
            <p
              data-slot="telegram-status"
              data-link={state.link}
              aria-live="polite"
              className="flex items-start gap-2.5 text-sm leading-6"
            >
              <span
                aria-hidden="true"
                className={cn(
                  "mt-2 size-2 shrink-0 rounded-full transition-colors duration-200 motion-reduce:transition-none",
                  {
                    on: "bg-success",
                    problem: "bg-warning",
                    connecting: "bg-foreground/30",
                    off: "bg-foreground/30",
                  }[state.link],
                )}
              />
              <span className="max-w-prose text-pretty">{words}</span>
            </p>
          )}
          {state.bot && (
            <p
              data-slot="telegram-bot"
              className={cn(
                "text-xs leading-5 text-muted-foreground",
                words && "pl-4.5",
              )}
            >
              {t("telegram.bot", { username: state.bot.username })}
            </p>
          )}
        </div>
        {state.person && (
          <Button
            type="button"
            variant="soft"
            size="sm"
            disabled={busy || state.link !== "on"}
            data-slot="telegram-test"
            className={SMALL_BUTTON}
            onClick={() =>
              void run(async () => {
                await sendTelegramTest();
                showSuccessToast(t("telegram.testSent"));
              })
            }
          >
            {t("telegram.sendTest")}
          </Button>
        )}
      </div>
      {refused && state.sharedAt === null && <TokenForm onConnected={adopt} />}
    </section>
  );
}

/**
 * Answers from the phone: connect a bot of one's own, pair an account, and
 * choose what is sent.
 */
export function TelegramPane() {
  const { t } = useTranslation();
  useTelegramPageOpen();
  const [state, adopt] = useTelegram();
  const [busy, run] = useAction(adopt);
  const [leaving, setLeaving] = useState(false);

  // A new bot has nobody yet, so its code comes at once.
  const connected = (next: TelegramState) => {
    adopt(next);
    if (!next.person) void run(startTelegramPairing);
  };
  const options = (fullText: boolean, ends: boolean) =>
    void run(() => setTelegramOptions(fullText, ends));

  const body = () => {
    if (state === null) return <Skeleton className="h-24 w-full" />;
    if (!state.bot) return <Setup onConnected={connected} />;
    return (
      <>
        {state.sharedAt !== null && (
          <SharedWarning sharedAt={state.sharedAt} adopt={adopt} />
        )}
        <Status state={state} adopt={adopt} />
        {state.person ? (
          <div className="flex flex-col gap-4">
            <Choice
              label={t("telegram.fullText")}
              hint={t("telegram.fullTextHint")}
              checked={state.fullText}
              slot="telegram-full-text"
              onChange={(next) => {
                options(next, state.ends);
              }}
            />
            <Choice
              label={t("telegram.ends")}
              checked={state.ends}
              slot="telegram-ends"
              onChange={(next) => {
                options(state.fullText, next);
              }}
            />
          </div>
        ) : (
          <Pairing state={state} adopt={adopt} />
        )}
      </>
    );
  };

  return (
    <section
      data-slot="agent-telegram"
      data-link={state?.link}
      className="flex min-h-0 min-w-0 flex-1 flex-col gap-3"
    >
      <PaneHeader lead={<SidebarToggle />} title={t("telegram.title")} />
      <FadingScrollArea className="min-h-0 flex-1">
        <div className="mx-auto flex w-full max-w-2xl flex-col gap-7 px-1 py-2">
          {body()}
          <div className="flex max-w-prose flex-col gap-2 text-xs leading-5 text-pretty text-muted-foreground">
            <p>{t("telegram.limits")}</p>
            <p data-slot="telegram-safety">{t("telegram.safety")}</p>
          </div>
          {state?.bot && (
            <div className="-ml-1 flex flex-wrap gap-1">
              {state.person && (
                <Button
                  type="button"
                  variant="subtle"
                  size="sm"
                  disabled={busy}
                  data-slot="telegram-unpair"
                  className={cn(SMALL_BUTTON, "px-2")}
                  onClick={() => void run(unpairTelegram)}
                >
                  {t("telegram.unpair")}
                </Button>
              )}
              <Button
                type="button"
                variant="subtle"
                size="sm"
                disabled={busy}
                data-slot="telegram-disconnect"
                className={cn(
                  SMALL_BUTTON,
                  "px-2 hover:bg-destructive/10 hover:text-destructive-text",
                )}
                onClick={() => {
                  setLeaving(true);
                }}
              >
                {t("telegram.disconnect")}
              </Button>
            </div>
          )}
        </div>
      </FadingScrollArea>
      <DeleteConfirmationDialog
        isOpen={leaving}
        onClose={() => {
          setLeaving(false);
        }}
        onConfirm={async () => {
          if (await run(disconnectTelegram)) setLeaving(false);
        }}
        title={t("telegram.disconnectTitle")}
        description={t("telegram.disconnectBody")}
        confirmButtonText={t("telegram.disconnect")}
        isLoading={busy}
      />
    </section>
  );
}
