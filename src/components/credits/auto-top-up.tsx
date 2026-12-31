import { openUrl } from "@tauri-apps/plugin-opener";
import { useTranslation } from "react-i18next";
import { useCreditFormat } from "@/components/credits/credit-format";
import { Button } from "@/components/ui/button";
import {
  packCredits,
  type AutoTopUp as Settings,
  TOP_UP_URL,
} from "@/lib/credits";
import { cn } from "@/lib/utils";

/** Whether Donut buys credits by itself. It is set on the website. */
export function AutoTopUp({ settings }: { settings: Settings }) {
  const { t } = useTranslation();
  const format = useCreditFormat();
  const pack = packCredits(settings.pack);
  const problems: Record<string, string> = {
    CARD_DECLINED: t("credits.topUp.declined"),
    CARD_NEEDS_APPROVAL: t("credits.topUp.approval"),
    MONTHLY_MAX: t("credits.topUp.monthlyMax"),
  };
  const problem = settings.problem
    ? (problems[settings.problem] ?? t("credits.topUp.problem"))
    : null;
  const state = !settings.enabled
    ? t("credits.topUp.off")
    : pack === null
      ? t("credits.topUp.on")
      : t("credits.topUp.onDetail", {
          ...format.amount(pack),
          below: format.credits(settings.below),
        });
  return (
    <div
      data-slot="auto-top-up"
      data-enabled={settings.enabled}
      className="flex flex-wrap items-center gap-x-2 gap-y-1 text-sm"
    >
      <p
        className={cn("text-muted-foreground", problem && "text-warning-text")}
      >
        {problem ?? state}
      </p>
      <Button
        type="button"
        variant="ghost"
        size="sm"
        className="-ml-1 h-7 rounded-lg px-2 text-xs"
        onClick={() => void openUrl(TOP_UP_URL)}
      >
        {settings.enabled || problem
          ? t("credits.topUp.change")
          : t("credits.topUp.setUp")}
      </Button>
    </div>
  );
}
