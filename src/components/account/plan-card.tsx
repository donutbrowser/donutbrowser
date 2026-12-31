import { openUrl } from "@tauri-apps/plugin-opener";
import { type ReactNode, useState } from "react";
import { useTranslation } from "react-i18next";
import {
  LuArrowUpRight,
  LuCircleCheck,
  LuLogOut,
  LuRefreshCw,
  LuTriangleAlert,
} from "react-icons/lu";
import { AccountSyncServer } from "@/components/account-sync-server";
import { LoadingButton } from "@/components/loading-button";
import { Button } from "@/components/ui/button";
import { SettingsPanel, StatusLight } from "@/components/ui/settings-panel";
import { refreshCredits } from "@/hooks/use-credits";
import { translateBackendError } from "@/lib/backend-errors";
import { effectivePlanOf, getEntitlements } from "@/lib/entitlements";
import {
  ACCOUNT_URL,
  PRICING_URL,
  periodLabel,
  planLabel,
  subscriptionStatusLabel,
} from "@/lib/plan-labels";
import { showErrorToast, showSuccessToast } from "@/lib/toast-utils";
import { cn } from "@/lib/utils";
import type { CloudUser } from "@/types";

/** Who is signed in, and the way out. It stands at the end of the page. */
export function AccountEnd({
  user,
  logout,
  refreshProfile,
}: {
  user: CloudUser;
  logout: () => Promise<void>;
  refreshProfile: () => Promise<CloudUser>;
}) {
  const { t } = useTranslation();
  const [isRefreshing, setIsRefreshing] = useState(false);
  const [isLoggingOut, setIsLoggingOut] = useState(false);
  const handleRefresh = async () => {
    setIsRefreshing(true);
    try {
      await refreshProfile();
      refreshCredits();
      showSuccessToast(t("account.refreshed"));
    } catch (e) {
      showErrorToast(translateBackendError(t, e));
    } finally {
      setIsRefreshing(false);
    }
  };

  const handleLogout = async () => {
    setIsLoggingOut(true);
    try {
      await logout();
      showSuccessToast(t("account.loggedOut"));
    } catch (e) {
      showErrorToast(translateBackendError(t, e));
    } finally {
      setIsLoggingOut(false);
    }
  };

  return (
    <footer className="flex flex-wrap items-center gap-x-1 gap-y-2 text-xs text-muted-foreground">
      <span className="mr-auto min-w-0 truncate">{user.email}</span>
      <Button
        size="sm"
        variant="ghost"
        onClick={() => {
          void handleRefresh();
        }}
        disabled={isRefreshing || isLoggingOut}
        aria-busy={isRefreshing}
        className="h-7 gap-1.5 rounded-lg px-2 text-xs"
      >
        <LuRefreshCw
          className={cn(
            "size-3.5",
            isRefreshing && "animate-spin motion-reduce:animate-none",
          )}
        />
        {t("account.refresh")}
      </Button>
      <LoadingButton
        size="sm"
        variant="ghost"
        isLoading={isLoggingOut}
        disabled={isRefreshing}
        onClick={() => {
          void handleLogout();
        }}
        className="h-7 gap-1.5 rounded-lg px-2 text-xs"
      >
        <LuLogOut className="size-3.5" />
        {t("account.logout")}
      </LoadingButton>
    </footer>
  );
}

/** The plan with its next step, the device, and where the account syncs. */
export function PlanCard({
  user,
  plansShownAbove,
}: {
  user: CloudUser;
  /** The credits above have the way to the plans already. */
  plansShownAbove: boolean;
}) {
  const { t } = useTranslation();
  // A member's own row says "free" because the owner pays. The plan the seat
  // is served under is the one the customer expects to read here, and the
  // billing period slot names the seat instead, since a seat has no period.
  const effectivePlan = effectivePlanOf(user);
  const isTeamSeat = user != null && effectivePlan !== user.plan;
  const seatRole =
    user?.teamRole === "owner"
      ? t("sync.team.roleOwner")
      : user?.teamRole === "admin"
        ? t("sync.team.roleAdmin")
        : user?.teamRole === "launcher"
          ? t("sync.team.roleLauncher")
          : t("sync.team.roleMember");
  const seatLabel = user?.teamName
    ? t("account.teamSeat", { role: seatRole, team: user.teamName })
    : t("account.teamSeatUnnamed", { role: seatRole });

  const subscriptionTone = (
    status: string | null | undefined,
  ): "success" | "warning" | "muted" => {
    if (status === "active" || status === "trialing") return "success";
    if (status === "past_due" || status === "unpaid") return "warning";
    return "muted";
  };

  // Only the person who pays manages the subscription; a seat on a team does
  // not see the action.
  const planAction =
    isTeamSeat || (plansShownAbove && effectivePlan === "free")
      ? null
      : effectivePlan === "free"
        ? { label: t("account.seePlans"), url: PRICING_URL }
        : user.teamId && user.teamRole !== "owner"
          ? null
          : { label: t("account.manageSubscription"), url: ACCOUNT_URL };
  const details: { id: string; label: string; value: ReactNode }[] = [];
  if (user.subscriptionStatus && effectivePlan !== "free") {
    details.push({
      id: "status",
      label: t("account.fields.status"),
      value: (
        <span className="inline-flex items-center gap-1.5">
          <StatusLight tone={subscriptionTone(user.subscriptionStatus)} />
          {subscriptionStatusLabel(t, user.subscriptionStatus)}
        </span>
      ),
    });
  }
  if (user.teamRole) {
    details.push({
      id: "teamRole",
      label: t("account.fields.teamRole"),
      value: seatRole,
    });
  }
  if (typeof user.deviceOrdinal === "number") {
    details.push({
      id: "device",
      label: t("account.fields.device"),
      value: t("account.deviceOrdinal", {
        ordinal: user.deviceOrdinal,
        count: user.deviceCount ?? user.deviceOrdinal,
      }),
    });
  }

  return (
    <SettingsPanel className="flex min-w-0 flex-[2_1_26rem] flex-col gap-4">
      <div className="flex flex-wrap items-center gap-x-6 gap-y-3">
        <div className="min-w-0 flex-1">
          <h2
            data-slot="account-plan"
            className="text-2xl leading-tight font-medium tracking-tight"
          >
            {t("account.planOnly", { plan: planLabel(t, effectivePlan) })}
          </h2>
          {(isTeamSeat || user.planPeriod) && (
            <p
              data-slot="account-plan-period"
              className="mt-1 text-sm text-muted-foreground"
            >
              {isTeamSeat ? seatLabel : periodLabel(t, user.planPeriod ?? "")}
            </p>
          )}
        </div>
        {planAction && (
          <Button
            size="sm"
            variant="soft"
            data-slot="account-plan-action"
            onClick={() => void openUrl(planAction.url)}
            className="h-9 gap-1.5 rounded-lg"
          >
            {planAction.label}
            <LuArrowUpRight className="size-4" />
          </Button>
        )}
      </div>

      {details.length > 0 && (
        <dl className="grid grid-cols-2 gap-2 text-xs @xl:grid-cols-3">
          {details.map((detail) => (
            <div key={detail.id} className="min-w-0">
              <dt className="text-[11px] text-muted-foreground">
                {detail.label}
              </dt>
              <dd className="mt-0.5 truncate font-medium">{detail.value}</dd>
            </div>
          ))}
        </dl>
      )}

      {getEntitlements(user).browserAutomation &&
        user.isPrimaryDevice === false && (
          <p className="flex items-start gap-2 text-xs text-warning-text">
            <LuTriangleAlert className="mt-0.5 size-3.5 shrink-0" />
            {t("account.automationPrimaryOnly")}
          </p>
        )}
      {getEntitlements(user).browserAutomation &&
        user.isPrimaryDevice === true &&
        (user.deviceCount ?? 1) > 1 && (
          <p className="flex items-start gap-2 text-xs text-success-text">
            <LuCircleCheck className="mt-0.5 size-3.5 shrink-0" />
            {t("account.automationActiveHere")}
          </p>
        )}

      <AccountSyncServer
        paid={getEntitlements(user).cloudBackup}
        teamSeat={Boolean(user.teamId)}
      />
    </SettingsPanel>
  );
}
