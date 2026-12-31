import { useTranslation } from "react-i18next";
import { useCreditFormat } from "@/components/credits/credit-format";
import { RollingNumber } from "@/components/credits/rolling-number";
import { Button } from "@/components/ui/button";
import { buyCredits } from "@/hooks/use-credits";
import {
  type CreditBalance,
  freeLeft,
  isAgentOutOfCredits,
  isFreeWeekWaiting,
  shareLeft,
} from "@/lib/credits";
import { cn } from "@/lib/utils";

/**
 * The credits left, as a number and a thin bar: side by side, or spread
 * across the width. An empty balance has the way to buy more beside it.
 */
export function CreditsMeter({
  balance,
  layout = "inline",
  buy = true,
  className,
}: {
  balance: CreditBalance;
  layout?: "inline" | "spread";
  /** False where another button to buy stands near. */
  buy?: boolean;
  className?: string;
}) {
  const { t } = useTranslation();
  const format = useCreditFormat();
  if (balance.unlimited) {
    return (
      <span
        data-slot="credits-meter"
        className={cn("text-xs text-muted-foreground", className)}
      >
        {t("credits.unlimited")}
      </span>
    );
  }
  const out = isAgentOutOfCredits(balance);
  const share = shareLeft(balance);
  const free = freeLeft(balance);
  // Weekly credits say when new ones come; bought ones never run out.
  const only = free > 0 && balance.left <= 0;
  const waiting = only && isFreeWeekWaiting(balance);
  const day = only ? format.freeDay(balance.free?.resetsAt) : null;
  return (
    <div
      data-slot="credits-meter"
      className={cn(
        "flex items-center gap-2",
        layout === "spread" && "justify-between gap-3",
        className,
      )}
    >
      <RollingNumber
        value={Math.max(0, balance.left) + free}
        format={(n) =>
          waiting
            ? t("credits.free.ready", format.amount(n))
            : day
              ? t("credits.free.left", { ...format.amount(n), day })
              : t("credits.left", format.amount(n))
        }
        className={cn(
          "text-xs",
          !waiting && !day && "whitespace-nowrap",
          out ? "font-medium text-warning-text" : "text-muted-foreground",
        )}
      />
      {out && buy && balance.canBuy ? (
        <Button
          type="button"
          size="sm"
          variant="soft"
          data-slot="buy-credits"
          className="h-7 shrink-0 rounded-lg px-2.5 text-xs"
          onClick={buyCredits}
        >
          {t("credits.buy")}
        </Button>
      ) : (
        <span
          role="meter"
          aria-label={t("credits.meter")}
          aria-valuemin={0}
          aria-valuemax={100}
          aria-valuenow={Math.round(share * 100)}
          className="h-1.5 w-16 min-w-6 shrink overflow-hidden rounded-full bg-foreground/8"
        >
          <span
            className="block size-full rounded-full bg-primary transition-transform duration-300 ease-[var(--ease-out)] motion-reduce:transition-none"
            style={{ transform: `translateX(${share * 100 - 100}%)` }}
          />
        </span>
      )}
    </div>
  );
}
