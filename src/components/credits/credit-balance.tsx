import { useMemo } from "react";
import { useTranslation } from "react-i18next";
import { LuArrowUpRight } from "react-icons/lu";
import {
  AccountHero,
  HERO_NUMBER,
  type HeapLine,
} from "@/components/account/account-hero";
import { AutoTopUp } from "@/components/credits/auto-top-up";
import { useCreditFormat } from "@/components/credits/credit-format";
import {
  FreeCredits,
  FreeCreditsTerms,
} from "@/components/credits/free-credits";
import { RollingNumber } from "@/components/credits/rolling-number";
import type { Heap } from "@/components/credits/stack/model";
import { Button } from "@/components/ui/button";
import { buyCredits } from "@/hooks/use-credits";
import {
  type CreditBalance as Balance,
  heapsOf,
  isAgentOutOfCredits,
  isFreeWeekWaiting,
  isRenewalLate,
  tasksFor,
} from "@/lib/credits";

/**
 * The account's balance: what is left as a number and as rings on pegs, what
 * it is worth in tasks, and the way to buy more.
 */
export function CreditBalance({
  balance,
  taskPrice,
  onSeePlans,
}: {
  balance: Balance;
  /** What one task of the agent costs this person, as a rule. */
  taskPrice: number;
  /** Given when the account has no plan yet. */
  onSeePlans?: () => void;
}) {
  const { t } = useTranslation();
  const format = useCreditFormat();
  const { monthly, extra, gift } = balance;
  const free = balance.free ?? null;
  const out = isAgentOutOfCredits(balance);
  const heaps = useMemo(() => heapsOf(balance), [balance]);
  const names: Record<string, string> = {
    month: t("credits.heaps.month"),
    week: t("credits.heaps.week"),
    gift: t("credits.heaps.gift"),
    bought: t("credits.heaps.bought"),
  };
  const caption = (heap: Heap) => (
    <>
      <span className="block font-medium text-foreground tabular-nums">
        {format.credits(heap.left)}
      </span>
      <span className="text-muted-foreground">{names[heap.id]}</span>
    </>
  );

  if (balance.unlimited) {
    return (
      <AccountHero
        id="credits"
        slot="account-credits"
        label={t("credits.title")}
        number={<p className={HERO_NUMBER}>{t("credits.unlimited")}</p>}
        worth={t("credits.unlimitedBody", format.amount(monthly.used))}
        heaps={heaps}
        caption={() => null}
      />
    );
  }

  const left = heaps.reduce((sum, heap) => sum + heap.left, 0);
  const tasks = tasksFor(left, taskPrice);
  const reset = format.reset(monthly.resetsAt);
  const waiting = isFreeWeekWaiting(balance);
  const freeDay = format.freeDay(free?.resetsAt);
  const notes: Record<string, string | null> = {
    month: isRenewalLate(balance)
      ? t("credits.renewsLate")
      : reset
        ? t("credits.resets", { date: reset })
        : null,
    week: waiting
      ? t("credits.free.starts")
      : freeDay
        ? t("credits.free.next", { day: freeDay })
        : null,
    gift: gift
      ? t("credits.giftNote", { date: format.giftEnd(gift.endsAt) })
      : null,
    bought: t("credits.boughtNote"),
  };
  const slots: Record<string, string> = {
    month: "credits-monthly",
    week: "credits-week",
    gift: "credits-gift",
    bought: "credits-extra",
  };
  const lines: HeapLine[] = heaps.map((heap) => ({
    heap: heap.id,
    slot: slots[heap.id],
    label: names[heap.id],
    value: (
      <>
        <RollingNumber value={heap.left} format={format.credits} />
        {!heap.deep && (
          <span className="font-normal text-muted-foreground">
            {" "}
            {t("credits.ofTotal", { total: format.credits(heap.full) })}
          </span>
        )}
      </>
    ),
    note: notes[heap.id],
  }));
  const outOfFree = free !== null && out;

  return (
    <AccountHero
      id="credits"
      slot="account-credits"
      label={t("credits.title")}
      number={
        <RollingNumber
          value={left}
          format={format.credits}
          className={HERO_NUMBER}
        />
      }
      unit={t("credits.leftLabel")}
      worth={
        out ? (
          outOfFree ? null : (
            <span data-slot="credits-out" className="text-warning-text">
              {t("credits.outTitle")}. {t("credits.outBody")}
            </span>
          )
        ) : tasks > 0 ? (
          t("credits.worth", format.amount(tasks))
        ) : null
      }
      heaps={heaps}
      lines={outOfFree && extra <= 0 ? [] : lines}
      caption={caption}
    >
      {outOfFree ? (
        <FreeCredits balance={balance} />
      ) : balance.canBuy ? (
        <div className="flex flex-col gap-3">
          <div className="flex flex-wrap items-center gap-2">
            <Button
              size="sm"
              data-slot="buy-credits"
              onClick={buyCredits}
              className="h-9 gap-1.5 rounded-lg"
            >
              {t("credits.buy")}
              <LuArrowUpRight className="size-4" />
            </Button>
            {onSeePlans && (
              <Button
                size="sm"
                variant="soft"
                data-slot="account-plan-action"
                onClick={onSeePlans}
                className="h-9 gap-1.5 rounded-lg"
              >
                {t("account.seePlans")}
              </Button>
            )}
          </div>
          {balance.autoTopUp && <AutoTopUp settings={balance.autoTopUp} />}
        </div>
      ) : (
        <p className="text-sm text-muted-foreground">
          {t("credits.ownerBuys")}
        </p>
      )}
      {waiting && <FreeCreditsTerms className="max-w-[52ch]" />}
    </AccountHero>
  );
}
