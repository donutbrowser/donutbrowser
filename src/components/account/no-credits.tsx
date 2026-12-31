import { useTranslation } from "react-i18next";
import {
  AccountHero,
  HERO_NUMBER,
  HERO_TITLE,
} from "@/components/account/account-hero";
import { useCreditFormat } from "@/components/credits/credit-format";
import { RingRow } from "@/components/credits/ring-row";
import { Button } from "@/components/ui/button";
import { SettingsPanel } from "@/components/ui/settings-panel";
import type { RemoteHoursQuota } from "@/lib/cookie-bot";
import { ringWorth } from "@/lib/credits";

const HOURS_HEAP = "hours";

/** The balance of a cloud that counts hours of cloud browser. */
export function HoursBalance({
  quota,
  onTeamUsage,
}: {
  quota: RemoteHoursQuota;
  onTeamUsage?: () => void;
}) {
  const { t } = useTranslation();
  const format = useCreditFormat();
  const left = Math.max(0, quota.remaining_hours);
  const resets = format.reset(quota.period_end);
  return (
    <AccountHero
      id="hours"
      slot="account-remote-hours"
      label={t("cookieBot.hours.label")}
      number={<p className={HERO_NUMBER}>{format.hours(left)}</p>}
      unit={t("account.hours.unit")}
      worth={t("account.hours.body")}
      heaps={[{ id: HOURS_HEAP, left, full: quota.granted_hours, deep: false }]}
      lines={[
        {
          heap: HOURS_HEAP,
          slot: "remote-hours-month",
          label: t("credits.heaps.month"),
          value: t("account.hoursLeftOf", {
            left: format.hours(left),
            total: format.hours(quota.granted_hours),
          }),
          note: resets ? t("cookieBot.hours.resets", { date: resets }) : null,
        },
      ]}
      caption={() => null}
      room="most"
    >
      {onTeamUsage && (
        <Button
          type="button"
          variant="soft"
          size="sm"
          onClick={onTeamUsage}
          className="h-9 self-start rounded-lg"
        >
          {t("account.viewTeamUsage")}
        </Button>
      )}
    </AccountHero>
  );
}

const MOST_RINGS = 8;

/** What used the hours of this month, beside the plan. */
export function HoursUsed({ quota }: { quota: RemoteHoursQuota }) {
  const { t } = useTranslation();
  const format = useCreditFormat();
  const { breakdown, used_hours: used } = quota;
  if (!breakdown || used <= 0) return null;
  const parts = [
    { label: t("credits.kinds.cookieBot"), hours: breakdown.bot_hours },
    {
      label: t("credits.kinds.cloudBrowser"),
      hours: breakdown.interactive_hours,
    },
  ].filter(({ hours }) => hours > 0);
  const worth = ringWorth(
    Math.max(0, ...parts.map(({ hours }) => hours)),
    MOST_RINGS,
  );
  return (
    <SettingsPanel
      data-slot="hours-used"
      aria-labelledby="hours-used-title"
      className="flex min-w-0 flex-[1_1_18rem] flex-col gap-4"
    >
      <div>
        <h2
          id="hours-used-title"
          className="text-2xl leading-tight font-medium tracking-tight"
        >
          {t("credits.usage.title")}
        </h2>
        <p className="mt-1 text-sm text-muted-foreground tabular-nums">
          {t("cookieBot.hours.used", {
            used: format.hours(used),
            total: format.hours(quota.granted_hours),
          })}
        </p>
      </div>
      <dl className="mt-auto flex flex-col gap-3">
        {parts.map(({ label, hours }) => (
          <div key={label} className="flex flex-wrap items-center gap-x-3">
            <dt className="text-sm">{label}</dt>
            <dd className="ml-auto text-sm font-medium tabular-nums">
              {t("account.hours.amount", { hours: format.hours(hours) })}
            </dd>
            <dd className="mt-1.5 basis-full">
              <RingRow value={hours / worth} />
            </dd>
          </div>
        ))}
      </dl>
    </SettingsPanel>
  );
}

/** An account on a cloud that has neither credits nor hours for it. */
export function CreditsToCome({ onSeePlans }: { onSeePlans?: () => void }) {
  const { t } = useTranslation();
  return (
    <AccountHero
      id="to-come"
      slot="account-no-credits"
      label={t("credits.title")}
      number={<h2 className={HERO_TITLE}>{t("account.toCome.title")}</h2>}
      worth={t("account.toCome.body")}
      heaps={[{ id: "month", left: 8, full: 8, deep: false, waits: true }]}
      caption={() => null}
      room="most"
    >
      {onSeePlans && (
        <Button
          type="button"
          variant="soft"
          size="sm"
          data-slot="account-plan-action"
          onClick={onSeePlans}
          className="h-9 self-start rounded-lg"
        >
          {t("account.seePlans")}
        </Button>
      )}
    </AccountHero>
  );
}

/** The balance could not be read: an empty peg, the reason and another try. */
export function CreditsUnread({
  message,
  onRetry,
}: {
  message: string;
  onRetry: () => void;
}) {
  const { t } = useTranslation();
  return (
    <AccountHero
      id="unread"
      slot="account-credits-unread"
      label={t("credits.title")}
      number={
        <p
          role="alert"
          className="max-w-[28ch] text-2xl leading-snug font-medium tracking-tight text-balance"
        >
          {message}
        </p>
      }
      heaps={[{ id: "month", left: 0, full: 5, deep: false }]}
      caption={() => null}
      room="most"
    >
      <Button
        type="button"
        size="sm"
        variant="soft"
        onClick={onRetry}
        className="h-9 self-start rounded-lg"
      >
        {t("common.buttons.retry")}
      </Button>
    </AccountHero>
  );
}
