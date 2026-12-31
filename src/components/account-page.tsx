import { openUrl } from "@tauri-apps/plugin-opener";
import { useEffect, useMemo, useState } from "react";
import { useTranslation } from "react-i18next";
import { CloudStorage } from "@/components/account/cloud-storage";
import {
  CreditsToCome,
  CreditsUnread,
  HoursBalance,
  HoursUsed,
} from "@/components/account/no-credits";
import { AccountEnd, PlanCard } from "@/components/account/plan-card";
import { SelfHostedServer } from "@/components/account/self-hosted-server";
import { SignedOutAccount } from "@/components/account/signed-out";
import { CreditBalance } from "@/components/credits/credit-balance";
import { CreditHistory } from "@/components/credits/credit-history";
import { CreditUsage } from "@/components/credits/credit-usage";
import { TeamCredits } from "@/components/credits/team-credits";
import { TopTasks } from "@/components/credits/top-tasks";
import { SlowLoader } from "@/components/slow-loader";
import { TeamAccess } from "@/components/team-access";
import { TeamActivityLog } from "@/components/team-activity-log";
import { TeamUsagePanel } from "@/components/team-usage-panel";
import {
  AnimatedTabs,
  AnimatedTabsContent,
  AnimatedTabsList,
  AnimatedTabsTrigger,
} from "@/components/ui/animated-tabs";
import { Dialog, DialogContent } from "@/components/ui/dialog";
import { useAgentBatches } from "@/hooks/use-agent-tasks";
import { useCloudAuth } from "@/hooks/use-cloud-auth";
import { cookieBotScopeFor, useCookieBot } from "@/hooks/use-cookie-bot";
import { refreshCredits, useCredits } from "@/hooks/use-credits";
import { translateBackendError } from "@/lib/backend-errors";
import { taskPriceOf } from "@/lib/credits";
import {
  canUseCookieBot,
  canViewTeamActivity,
  effectivePlanOf,
  isTeamOwner,
} from "@/lib/entitlements";
import { PRICING_URL } from "@/lib/plan-labels";
import { profileList } from "@/lib/profile-list-store";
import { cn } from "@/lib/utils";

interface AccountPageProps {
  isOpen: boolean;
  onClose: () => void;
  subPage?: boolean;
  onOpenSignIn: () => void;
}

export function AccountPage({
  isOpen,
  onClose,
  subPage,
  onOpenSignIn,
}: AccountPageProps) {
  const { t } = useTranslation();
  const {
    user,
    isLoggedIn,
    isLoading: isCloudLoading,
    logout,
    refreshProfile,
  } = useCloudAuth();
  const credits = useCredits(isLoggedIn);
  const { balance } = credits;
  // A cloud without credits still counts hours, and the page shows them as it
  // always did.
  const hours =
    isLoggedIn && credits.supported === false && canUseCookieBot(user);
  const showTeamUsage =
    isTeamOwner(user) && (balance !== null || canUseCookieBot(user));
  const showTeamActivity = isLoggedIn && canViewTeamActivity(user);
  const { quota, isLoading: isQuotaLoading } = useCookieBot(
    hours,
    cookieBotScopeFor(user),
  );
  const [activeTab, setActiveTab] = useState("account");
  const { batches } = useAgentBatches(isLoggedIn);
  const names = useProfileNames(isLoggedIn);
  const taskPrice = useMemo(
    () =>
      taskPriceOf(
        batches.flatMap(({ tasks }) =>
          tasks
            .filter(({ status }) => status === "done")
            .map(({ creditsUsed }) => creditsUsed),
        ),
      ),
    [batches],
  );
  const stamp = balance ? `${balance.left}:${balance.extra}` : "";
  const seePlans =
    effectivePlanOf(user) === "free" && !user?.teamId
      ? () => void openUrl(PRICING_URL)
      : undefined;

  // Signing out (or losing the team) removes the tab while it is the selected
  // one, which would leave the page showing an empty panel with no trigger to
  // click back to.
  useEffect(() => {
    if (!showTeamUsage && activeTab === "team-usage") setActiveTab("account");
    if (
      !showTeamActivity &&
      (activeTab === "team-activity" || activeTab === "team-access")
    ) {
      setActiveTab("account");
    }
    if (isLoggedIn && activeTab === "self-hosted") setActiveTab("account");
  }, [showTeamUsage, showTeamActivity, isLoggedIn, activeTab]);

  const tabCount =
    1 +
    (showTeamUsage ? 1 : 0) +
    (showTeamActivity ? 2 : 0) +
    (isLoggedIn ? 0 : 1);

  const creditArea = isLoggedIn && credits.supported !== false && (
    <SlowLoader
      loading={balance === null && credits.error === null}
      label={t("credits.loading")}
      className="min-h-96"
    >
      {balance ? (
        <div className="flex flex-col gap-14">
          <CreditBalance
            balance={balance}
            taskPrice={taskPrice}
            onSeePlans={seePlans}
          />
          <CreditUsage stamp={stamp} />
          <TopTasks batches={batches} names={names} />
          <CreditHistory stamp={stamp} />
        </div>
      ) : (
        <CreditsUnread
          message={translateBackendError(t, credits.error)}
          onRetry={refreshCredits}
        />
      )}
    </SlowLoader>
  );

  return (
    <Dialog open={isOpen} onOpenChange={onClose} subPage={subPage}>
      <DialogContent className="flex max-h-[calc(100vh-5rem)] max-w-3xl flex-col">
        <div className="min-h-0 flex-1 overflow-y-auto">
          <div className={cn("px-1", subPage && "mx-auto w-full max-w-5xl")}>
            <AnimatedTabs value={activeTab} onValueChange={setActiveTab}>
              <AnimatedTabsList className={cn(tabCount < 2 && "hidden")}>
                <AnimatedTabsTrigger value="account">
                  {t("account.tabs.account")}
                </AnimatedTabsTrigger>
                {showTeamUsage && (
                  <AnimatedTabsTrigger value="team-usage">
                    {t("account.tabs.teamUsage")}
                  </AnimatedTabsTrigger>
                )}
                {showTeamActivity && (
                  <AnimatedTabsTrigger value="team-activity">
                    {t("account.tabs.teamActivity")}
                  </AnimatedTabsTrigger>
                )}
                {showTeamActivity && (
                  <AnimatedTabsTrigger value="team-access">
                    {t("account.tabs.teamAccess")}
                  </AnimatedTabsTrigger>
                )}
                {!isLoggedIn && (
                  <AnimatedTabsTrigger
                    value="self-hosted"
                    disabled={isCloudLoading}
                  >
                    {t("account.tabs.selfHosted")}
                  </AnimatedTabsTrigger>
                )}
              </AnimatedTabsList>

              <AnimatedTabsContent
                value="account"
                className={cn(
                  "@container flex flex-col gap-14",
                  tabCount > 1 && "mt-6",
                )}
              >
                {creditArea}
                {isLoggedIn &&
                  credits.supported === false &&
                  (hours ? (
                    quota ? (
                      <HoursBalance
                        quota={quota}
                        onTeamUsage={
                          showTeamUsage
                            ? () => {
                                setActiveTab("team-usage");
                              }
                            : undefined
                        }
                      />
                    ) : (
                      <SlowLoader
                        loading={isQuotaLoading}
                        label={t("credits.loading")}
                        className="min-h-96"
                      />
                    )
                  ) : (
                    <CreditsToCome onSeePlans={seePlans} />
                  ))}
                {user ? (
                  <>
                    <div className="flex flex-wrap gap-4">
                      <PlanCard
                        user={user}
                        plansShownAbove={seePlans !== undefined}
                      />
                      {balance && <CloudStorage stamp={stamp} />}
                      {hours && quota && <HoursUsed quota={quota} />}
                    </div>
                    <AccountEnd
                      user={user}
                      logout={logout}
                      refreshProfile={refreshProfile}
                    />
                  </>
                ) : (
                  !isCloudLoading && (
                    <SignedOutAccount onOpenSignIn={onOpenSignIn} />
                  )
                )}
              </AnimatedTabsContent>

              {showTeamUsage && (
                <AnimatedTabsContent
                  value="team-usage"
                  className="@container mt-6 flex flex-col gap-10"
                >
                  {balance && <TeamCredits stamp={stamp} />}
                  <TeamUsagePanel quota={quota} balance={balance} />
                </AnimatedTabsContent>
              )}

              {showTeamActivity && (
                <AnimatedTabsContent value="team-activity" className="mt-4">
                  <TeamActivityLog />
                </AnimatedTabsContent>
              )}

              {showTeamActivity && (
                <AnimatedTabsContent value="team-access" className="mt-4">
                  <TeamAccess actorRole={user?.teamRole} />
                </AnimatedTabsContent>
              )}

              {!isLoggedIn && !isCloudLoading && (
                <AnimatedTabsContent
                  value="self-hosted"
                  // Kept while the other tab shows, so typed text stays.
                  forceMount
                  className="@container mt-4 data-[state=inactive]:hidden"
                >
                  <SelfHostedServer />
                </AnimatedTabsContent>
              )}
            </AnimatedTabs>
          </div>
        </div>
      </DialogContent>
    </Dialog>
  );
}

/** The names of the profiles on this computer, by their id. */
function useProfileNames(enabled: boolean): ReadonlyMap<string, string> {
  const [names, setNames] = useState<ReadonlyMap<string, string>>(new Map());
  useEffect(() => {
    if (!enabled) return;
    let live = true;
    profileList.load().then(
      (profiles) => {
        if (live) setNames(new Map(profiles.map(({ id, name }) => [id, name])));
      },
      (error: unknown) => {
        console.warn("Failed to read the profiles:", error);
      },
    );
    return () => {
      live = false;
    };
  }, [enabled]);
  return names;
}
