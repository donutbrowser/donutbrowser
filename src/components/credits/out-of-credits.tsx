import { useTranslation } from "react-i18next";
import { useCreditFormat } from "@/components/credits/credit-format";
import { FreeCredits } from "@/components/credits/free-credits";
import { Button } from "@/components/ui/button";
import { buyCredits } from "@/hooks/use-credits";
import { type CreditBalance, isRenewalLate } from "@/lib/credits";
import { cn } from "@/lib/utils";

/** The balance is empty: until when, and the way to go on. */
export function OutOfCredits({
  balance,
  className,
}: {
  /** Null while it is not known. */
  balance: CreditBalance | null;
  className?: string;
}) {
  const { t } = useTranslation();
  const format = useCreditFormat();
  if (balance?.free)
    return <FreeCredits balance={balance} className={className} />;
  const reset = format.reset(balance?.monthly.resetsAt);
  const canBuy = balance?.canBuy ?? true;
  const detail = !canBuy
    ? t("credits.outAskOwner")
    : balance && isRenewalLate(balance)
      ? t("credits.renewsLate")
      : balance && balance.monthly.granted > 0 && reset
        ? t("credits.resets", { date: reset })
        : null;
  return (
    <div
      data-slot="out-of-credits"
      className={cn(
        "flex flex-wrap items-center gap-x-4 gap-y-3 rounded-2xl bg-foreground/5 p-4 text-left",
        className,
      )}
    >
      <div className="flex min-w-[min(100%,16rem)] flex-1 flex-col gap-1">
        <span className="text-sm font-medium">{t("credits.outTitle")}</span>
        {detail && (
          <span className="text-sm text-pretty text-muted-foreground">
            {detail}
          </span>
        )}
      </div>
      {canBuy && (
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
