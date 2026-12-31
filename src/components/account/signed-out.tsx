import { openUrl } from "@tauri-apps/plugin-opener";
import { useEffect, useState } from "react";
import { useTranslation } from "react-i18next";
import { LuArrowUpRight } from "react-icons/lu";
import { AccountHero, HERO_TITLE } from "@/components/account/account-hero";
import { SlowLoader } from "@/components/slow-loader";
import { Button } from "@/components/ui/button";
import { RippleButton } from "@/components/ui/ripple";
import { areCreditsOffered, WEEKLY_FREE_CREDITS } from "@/lib/credits";
import { PRICING_URL } from "@/lib/plan-labels";

const GIFT = "week";

/** True when the cloud gives free credits, null until that is known. A cloud that cannot say it gets no promise. */
function useCreditsOffered(): boolean | null {
  const [offered, setOffered] = useState<boolean | null>(null);
  useEffect(() => {
    let live = true;
    areCreditsOffered().then(
      (answer) => {
        if (live) setOffered(answer ?? false);
      },
      (error: unknown) => {
        console.warn("Failed to ask the cloud for credits:", error);
        if (live) setOffered(false);
      },
    );
    return () => {
      live = false;
    };
  }, []);
  return offered;
}

/** The account page without an account: what waits behind the sign-in, and the way in. */
export function SignedOutAccount({
  onOpenSignIn,
}: {
  onOpenSignIn: () => void;
}) {
  const { t } = useTranslation();
  const offered = useCreditsOffered();
  if (offered === null) {
    return (
      <SlowLoader
        loading
        label={t("credits.loading")}
        className="min-h-[60vh]"
      />
    );
  }
  return (
    <AccountHero
      id="signed-out"
      slot="account-signed-out"
      label={t("account.signedOut")}
      number={
        <h2 className={HERO_TITLE}>
          {offered
            ? t("account.out.title", { n: WEEKLY_FREE_CREDITS })
            : t("account.out.planTitle")}
        </h2>
      }
      worth={offered ? t("account.out.body") : t("account.out.planBody")}
      heaps={[
        {
          id: GIFT,
          left: WEEKLY_FREE_CREDITS,
          full: WEEKLY_FREE_CREDITS,
          deep: false,
          waits: true,
        },
      ]}
      caption={() => null}
      room="all"
    >
      {(point) => (
        <div className="flex flex-wrap items-center gap-2">
          <RippleButton
            size="sm"
            onClick={onOpenSignIn}
            onPointerEnter={() => {
              point(GIFT);
            }}
            onPointerLeave={() => {
              point(null);
            }}
            onFocus={() => {
              point(GIFT);
            }}
            onBlur={() => {
              point(null);
            }}
            className="h-9 rounded-lg"
          >
            {t("account.signIn")}
          </RippleButton>
          <Button
            size="sm"
            variant="soft"
            onClick={() => void openUrl(PRICING_URL)}
            className="h-9 gap-1.5 rounded-lg"
          >
            {t("account.seePlans")}
            <LuArrowUpRight className="size-4" />
          </Button>
        </div>
      )}
    </AccountHero>
  );
}
