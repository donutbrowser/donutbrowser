import { openUrl } from "@tauri-apps/plugin-opener";
import { useTranslation } from "react-i18next";
import { useCreditFormat } from "@/components/credits/credit-format";
import { Button } from "@/components/ui/button";
import { buyCredits } from "@/hooks/use-credits";
import {
  type CreditBalance,
  type FreeState,
  freeState,
  PRIVACY_URL,
} from "@/lib/credits";
import { cn } from "@/lib/utils";

/** What the free credits ask of the person, in view before the first use. */
export function FreeCreditsTerms({ className }: { className?: string }) {
  const { t } = useTranslation();
  return (
    <p
      data-slot="free-credits-terms"
      className={cn("text-xs text-pretty text-muted-foreground", className)}
    >
      {t("credits.free.terms")}{" "}
      <button
        type="button"
        className="cursor-pointer rounded-sm underline underline-offset-2 outline-none hover:text-foreground focus-visible:ring-2 focus-visible:ring-ring"
        onClick={() => void openUrl(PRIVACY_URL)}
      >
        {t("credits.free.privacy")}
      </button>
    </p>
  );
}

/** Why there are no free credits to use now, in one sentence. */
export function useFreeCreditsReason(balance: CreditBalance): string | null {
  const { t } = useTranslation();
  const format = useCreditFormat();
  const date = format.freeDay(balance.free?.resetsAt) ?? "";
  switch (freeState(balance.free)) {
    case "used_up":
      return date ? t("credits.free.usedUp", { date }) : null;
    case "other_account":
      return t("credits.free.otherAccount", { date });
    case "blocked":
      return t("credits.free.blocked", {
        date: format.moment(balance.free?.resetsAt),
      });
    case "network_limit":
      return t("credits.free.networkLimit");
    case "update_browser":
      return t("credits.free.updateBrowser");
    default:
      return null;
  }
}

/** States whose sentence is the whole story: no credits were ever there. */
const REFUSED: readonly FreeState[] = [
  "other_account",
  "blocked",
  "network_limit",
  "update_browser",
];

/**
 * An account without a plan has no credits for the agent now: the reason, and
 * the way to go on.
 */
export function FreeCredits({
  balance,
  className,
}: {
  balance: CreditBalance;
  className?: string;
}) {
  const { t } = useTranslation();
  const reason = useFreeCreditsReason(balance);
  const state = freeState(balance.free);
  const refused = REFUSED.includes(state);
  return (
    <div
      data-slot="free-credits"
      data-state={state}
      className={cn(
        "flex flex-wrap items-center gap-x-4 gap-y-3 rounded-2xl bg-foreground/5 p-4 text-left",
        className,
      )}
    >
      <div className="flex min-w-[min(100%,16rem)] flex-1 flex-col gap-1">
        <span className="text-sm font-medium">
          {refused ? reason : t("credits.outTitle")}
        </span>
        {!refused && reason && (
          <span className="text-sm text-pretty text-muted-foreground">
            {reason}
          </span>
        )}
      </div>
      {balance.canBuy && (
        <Button
          type="button"
          size="sm"
          data-slot="buy-credits"
          className="h-8 rounded-lg text-xs"
          onClick={buyCredits}
        >
          {t("credits.buy")}
        </Button>
      )}
    </div>
  );
}
