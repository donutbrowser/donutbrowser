import { openUrl } from "@tauri-apps/plugin-opener";
import { useEffect, useState, useSyncExternalStore } from "react";
import { useTranslation } from "react-i18next";
import { useCreditFormat } from "@/components/credits/credit-format";
import { Button } from "@/components/ui/button";
import {
  Dialog,
  DialogContent,
  DialogDescription,
  DialogFooter,
  DialogHeader,
  DialogTitle,
} from "@/components/ui/dialog";
import { buyCredits, useCredits } from "@/hooks/use-credits";
import { useDonutCloud } from "@/hooks/use-donut-cloud";
import {
  blockOf,
  type CloudProfiles,
  encryptQuestion,
  getCloudProfiles,
  quoteCloudProfiles,
  type StartQuestion,
  startQuestion,
  stopQuestion,
} from "@/lib/cloud-profiles";
import { PRICING_URL } from "@/lib/plan-labels";

/** The questions of `src/lib/cloud-profiles.ts`, before sync goes on or off. */
export function CloudStartDialog() {
  return (
    <>
      <StartDialog />
      <DeleteDialog store={stopQuestion} texts="sync.stop" slot="cloud-stop" />
      <DeleteDialog
        store={encryptQuestion}
        texts="sync.encrypt"
        slot="cloud-encrypt"
      />
    </>
  );
}

/** Asks before a change deletes something in the cloud. */
function DeleteDialog({
  store,
  texts,
  slot,
}: {
  store: typeof stopQuestion;
  texts: "sync.stop" | "sync.encrypt";
  slot: string;
}) {
  const { t } = useTranslation();
  const question = useSyncExternalStore(store.subscribe, store.get);
  // The dialog keeps its words while it closes.
  const [name, setName] = useState("");
  const { cloud } = useDonutCloud(question !== null);
  if (question && question.name !== name) setName(question.name);
  return (
    <Dialog
      open={question !== null}
      onOpenChange={(open) => {
        if (!open) question?.answer(false);
      }}
    >
      <DialogContent data-slot={slot} className="max-w-sm">
        <DialogHeader>
          <DialogTitle>{t(`${texts}.title`, { name })}</DialogTitle>
          <DialogDescription>
            {t(`${texts}.description`)}
            {cloud && ` ${t("sync.lastCopies")}`}
          </DialogDescription>
        </DialogHeader>
        <DialogFooter>
          <Button
            type="button"
            variant="outline"
            onClick={() => {
              question?.answer(false);
            }}
          >
            {t("common.buttons.cancel")}
          </Button>
          <Button
            type="button"
            variant="destructive"
            data-slot={`${slot}-confirm`}
            onClick={() => {
              question?.answer(true);
            }}
          >
            {t(`${texts}.confirm`)}
          </Button>
        </DialogFooter>
      </DialogContent>
    </Dialog>
  );
}

/** Asks before profiles start in Donut cloud: what it costs, or why not. */
function StartDialog() {
  const question = useSyncExternalStore(
    startQuestion.subscribe,
    startQuestion.get,
  );
  // The dialog keeps its words while it closes.
  const [shown, setShown] = useState<StartQuestion | null>(question);
  if (question && question !== shown) setShown(question);
  return (
    <Dialog
      open={question !== null}
      onOpenChange={(open) => {
        if (!open) question?.answer(false);
      }}
    >
      {shown && <StartPrice key={shown.id} question={shown} />}
    </Dialog>
  );
}

function StartPrice({ question }: { question: StartQuestion }) {
  const { t } = useTranslation();
  const format = useCreditFormat();
  const { balance, purchases } = useCredits(true);
  const [quote, setQuote] = useState(question.quote);
  const [cloud, setCloud] = useState<CloudProfiles | null>(null);
  const count = question.profileIds.length;
  const blocked = blockOf(quote);

  useEffect(() => {
    getCloudProfiles().then(setCloud, () => {});
  }, []);
  // Credits bought while this is open count at once.
  useEffect(() => {
    if (purchases === 0) return;
    quoteCloudProfiles(question.profileIds).then(
      (next) => {
        if (next) setQuote(next);
      },
      () => {},
    );
  }, [purchases, question.profileIds]);

  const canBuy = balance?.canBuy ?? true;
  const reason = () => {
    switch (blocked) {
      case "PLAN":
        return t("cloudProfiles.blocked.plan");
      case "ROLE":
        return t("cloudProfiles.blocked.role");
      case "STORAGE_OPEN":
        return t(
          "cloudProfiles.blocked.storage",
          format.amount(cloud?.storage.open ?? 0),
        );
      case "NO_CREDITS":
        return t("cloudProfiles.blocked.credits", {
          ...format.amount(quote.credits),
          left: format.credits(quote.left),
        });
      default:
        return t("cloudProfiles.blocked.other");
    }
  };
  return (
    <DialogContent
      data-slot="cloud-start"
      data-blocked={blocked ?? undefined}
      className="max-w-sm"
    >
      <DialogHeader>
        <DialogTitle>{t("cloudProfiles.title", { count })}</DialogTitle>
        <DialogDescription data-slot="cloud-start-text">
          {blocked
            ? reason()
            : t("cloudProfiles.once", {
                left: format.credits(quote.left),
                count: Math.floor(quote.left),
              })}
        </DialogDescription>
      </DialogHeader>
      {!blocked && (
        <ul className="flex flex-col gap-1 text-sm text-muted-foreground">
          {quote.free > 0 && (
            <li>{t("cloudProfiles.freeOnes", { count: quote.free })}</li>
          )}
          {cloud && (
            <li>
              {t(
                "cloudProfiles.storage",
                format.amount(cloud.price.storageGbMonth),
              )}
            </li>
          )}
        </ul>
      )}
      <DialogFooter>
        <Button
          type="button"
          variant="outline"
          onClick={() => {
            question.answer(false);
          }}
        >
          {t("common.buttons.cancel")}
        </Button>
        {!blocked ? (
          <Button
            type="button"
            data-slot="cloud-start-confirm"
            onClick={() => {
              question.answer(true);
            }}
          >
            {t("cloudProfiles.start", format.amount(quote.credits))}
          </Button>
        ) : blocked === "PLAN" ? (
          <Button type="button" onClick={() => void openUrl(PRICING_URL)}>
            {t("account.seePlans")}
          </Button>
        ) : (blocked === "NO_CREDITS" || blocked === "STORAGE_OPEN") &&
          canBuy ? (
          <Button type="button" data-slot="buy-credits" onClick={buyCredits}>
            {t("credits.buy")}
          </Button>
        ) : null}
      </DialogFooter>
    </DialogContent>
  );
}
