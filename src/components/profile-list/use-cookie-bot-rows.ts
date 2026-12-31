import * as React from "react";
import { useTranslation } from "react-i18next";
import {
  enableProfileSync,
  outcomeLabel,
  type PreflightFix,
  preflight,
  runStatusLabel,
} from "@/components/cookie-bot-shared";
import type { ProfilesListProps } from "@/components/profile-list/types";
import { useCloudAuth } from "@/hooks/use-cloud-auth";
import { cookieBotScopeFor, useCookieBot } from "@/hooks/use-cookie-bot";
import { useSyncPasswordSet } from "@/hooks/use-sync-password";
import { parseBackendError, translateBackendError } from "@/lib/backend-errors";
import {
  type CookieBotSchedule,
  cancelCookieBotRun,
  deleteCookieBotSchedule,
  runCookieBotNow,
} from "@/lib/cookie-bot";
import { showSpendError } from "@/lib/credit-errors";
import { canUseCookieBot } from "@/lib/entitlements";
import { showErrorToast, showSuccessToast } from "@/lib/toast-utils";
import type { BrowserProfile, ProfileBotState } from "@/types";

/**
 * Run statuses that mean the browser never came up.
 *
 * `POST /cookie-bot/runs` answers 202 with the run row it recorded, so a
 * refusal (no capacity, no sites, a profile someone else has open) arrives as
 * a successful response carrying a terminal status.
 */
const RUN_DID_NOT_START = new Set(["skipped", "failed", "cancelled"]);

/** Cookie Bot in the list: the state of each profile, and what a row can do. */
export function useCookieBotRows({
  profiles,
  selectedProfiles,
  onAssignProfilesToProxy,
  onOpenProfileSyncDialog,
}: Pick<
  ProfilesListProps,
  | "profiles"
  | "selectedProfiles"
  | "onAssignProfilesToProxy"
  | "onOpenProfileSyncDialog"
>) {
  const { t } = useTranslation();
  const { user } = useCloudAuth();
  // Cookie Bot. Enrolments and live runs both live server-side, so the table
  // reads them from the shared store rather than from BrowserProfile.
  const cookieBotUnlocked = canUseCookieBot(user);
  const {
    scheduleFor,
    liveSessionFor,
    refresh: refreshCookieBotState,
  } = useCookieBot(cookieBotUnlocked, cookieBotScopeFor(user));
  const [botPendingProfiles, setBotPendingProfiles] = React.useState<
    Set<string>
  >(new Set());
  const syncPasswordSet = useSyncPasswordSet();
  const [botScheduleDialog, setBotScheduleDialog] = React.useState<{
    profiles: BrowserProfile[];
    existing: CookieBotSchedule | null;
  } | null>(null);
  const [botRunsProfile, setBotRunsProfile] =
    React.useState<BrowserProfile | null>(null);
  const [botUnenrolProfile, setBotUnenrolProfile] =
    React.useState<BrowserProfile | null>(null);
  const [isUnenrolling, setIsUnenrolling] = React.useState(false);

  const getProfileBotState = React.useCallback(
    (profileId: string): ProfileBotState => ({
      schedule: scheduleFor(profileId),
      liveSession: liveSessionFor(profileId),
    }),
    [scheduleFor, liveSessionFor],
  );

  const handleBotEnrol = React.useCallback((profile: BrowserProfile) => {
    setBotScheduleDialog({ profiles: [profile], existing: null });
  }, []);

  const handleBotEdit = React.useCallback(
    (profile: BrowserProfile, schedule: CookieBotSchedule) => {
      setBotScheduleDialog({ profiles: [profile], existing: schedule });
    },
    [],
  );

  const handleBotViewActivity = React.useCallback((profile: BrowserProfile) => {
    setBotRunsProfile(profile);
  }, []);

  const handleBotFix = React.useCallback(
    (profile: BrowserProfile, fix: PreflightFix) => {
      if (fix === "proxy") {
        onAssignProfilesToProxy?.([profile.id]);
        return;
      }
      if (fix === "syncSettings") {
        onOpenProfileSyncDialog?.(profile);
        return;
      }
      void enableProfileSync(profile).catch((error: unknown) => {
        showErrorToast(
          parseBackendError(error)
            ? translateBackendError(t as never, error)
            : t("cookieBot.preflight.fixFailed"),
        );
      });
    },
    [onAssignProfilesToProxy, onOpenProfileSyncDialog, t],
  );

  // Null rather than a no-op when nothing is wired: the menu then states the
  // reason without offering a repair it cannot perform.
  const botFixHandler =
    onAssignProfilesToProxy || onOpenProfileSyncDialog ? handleBotFix : null;

  const handleBotRunNow = React.useCallback(
    async (profile: BrowserProfile) => {
      // Held locally until the stream reports the session: the run is real the
      // moment the command returns, and a row that still looks idle invites a
      // second click that would spend a second hour.
      setBotPendingProfiles((prev) => new Set(prev).add(profile.id));
      try {
        const started = await runCookieBotNow(profile.id);
        // 202, not 200: the route answers with a RECORDED run, and a run that
        // could not get a host comes back already terminal, carrying an
        // `outcome_code`, rather than as an HTTP error. Treating every 2xx as
        // "started" told a user their run had begun on a night when no Windows
        // host was free, and the only trace was a row in a history panel they
        // had to go and open.
        if (RUN_DID_NOT_START.has(started.run.status)) {
          showErrorToast(
            t("cookieBot.actions.runNotStarted", {
              reason:
                outcomeLabel(t as never, started.run.outcome_code) ??
                runStatusLabel(t as never, started.run.status),
            }),
          );
        } else {
          // With two visits of the person in a browser, a third one waits.
          showSuccessToast(
            started.run.status === "pending" && !started.session_id
              ? t("cookieBot.plan.waits")
              : t("cookieBot.actions.runStarted"),
          );
        }
        await refreshCookieBotState();
      } catch (error) {
        showSpendError(t, error);
      } finally {
        setBotPendingProfiles((prev) => {
          const next = new Set(prev);
          next.delete(profile.id);
          return next;
        });
      }
    },
    [refreshCookieBotState, t],
  );

  const handleBotStopRun = React.useCallback(
    async (runId: string) => {
      try {
        await cancelCookieBotRun(runId);
        showSuccessToast(t("cookieBot.running.stopped"));
        await refreshCookieBotState();
      } catch (error) {
        showErrorToast(translateBackendError(t as never, error));
      }
    },
    [refreshCookieBotState, t],
  );

  const handleBotUnenrol = React.useCallback(async () => {
    if (!botUnenrolProfile) return;
    setIsUnenrolling(true);
    try {
      await deleteCookieBotSchedule(botUnenrolProfile.id);
      showSuccessToast(t("cookieBot.schedule.unenrolled"));
      setBotUnenrolProfile(null);
      await refreshCookieBotState();
    } catch (error) {
      showErrorToast(translateBackendError(t as never, error));
    } finally {
      setIsUnenrolling(false);
    }
  }, [botUnenrolProfile, refreshCookieBotState, t]);

  const handleBulkCookieBotEnrol = React.useCallback(() => {
    const targets = profiles.filter((p) => selectedProfiles.includes(p.id));
    if (targets.length === 0) return;
    const eligible = targets.filter(
      (p) => preflight(p, syncPasswordSet).eligible,
    );
    // Same guard as bulk run: an action that can touch nothing says so instead
    // of opening a dialog whose only outcome is a refusal.
    if (eligible.length === 0) {
      showErrorToast(t("cookieBot.actionBar.noneEligible"));
      return;
    }
    setBotScheduleDialog({ profiles: targets, existing: null });
  }, [profiles, selectedProfiles, syncPasswordSet, t]);

  return React.useMemo(
    () => ({
      cookieBotUnlocked,
      scheduleFor,
      getProfileBotState,
      botPendingProfiles,
      syncPasswordSet,
      handleBotEnrol,
      handleBotEdit,
      handleBotRunNow,
      handleBotStopRun,
      handleBotViewActivity,
      botFixHandler,
      handleBulkCookieBotEnrol,
      refreshCookieBotState,
      scheduleDialog: botScheduleDialog,
      setScheduleDialog: setBotScheduleDialog,
      runsProfile: botRunsProfile,
      setRunsProfile: setBotRunsProfile,
      unenrolProfile: botUnenrolProfile,
      setUnenrolProfile: setBotUnenrolProfile,
      isUnenrolling,
      handleUnenrol: handleBotUnenrol,
    }),
    [
      cookieBotUnlocked,
      scheduleFor,
      getProfileBotState,
      botPendingProfiles,
      syncPasswordSet,
      handleBotEnrol,
      handleBotEdit,
      handleBotRunNow,
      handleBotStopRun,
      handleBotViewActivity,
      botFixHandler,
      handleBulkCookieBotEnrol,
      refreshCookieBotState,
      botScheduleDialog,
      botRunsProfile,
      botUnenrolProfile,
      isUnenrolling,
      handleBotUnenrol,
    ],
  );
}
