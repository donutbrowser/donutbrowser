import { invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import * as React from "react";
import { useTranslation } from "react-i18next";
import type { ProfilesListProps } from "@/components/profile-list/types";
import { translateBackendError } from "@/lib/backend-errors";
import { showErrorToast } from "@/lib/toast-utils";
import type { BrowserProfile } from "@/types";

/** How soon after Launch a click on the same button is still that click. */
const DOUBLE_CLICK_MS = 500;

/**
 * Which profiles start or stop now, and the ways to launch, cancel and stop
 * one. A profile leaves the set when the backend reports its new state.
 */
export function useLaunchControl({
  onLaunchProfile,
  onCancelLaunch,
  onKillProfile,
  getProfileSyncInfo,
}: Pick<
  ProfilesListProps,
  "onLaunchProfile" | "onCancelLaunch" | "onKillProfile" | "getProfileSyncInfo"
>) {
  const { t } = useTranslation();
  const [launchingProfiles, setLaunchingProfiles] = React.useState<Set<string>>(
    new Set(),
  );
  const [stoppingProfiles, setStoppingProfiles] = React.useState<Set<string>>(
    new Set(),
  );

  // Clear launching/stopping spinners when backend reports running status changes
  React.useEffect(() => {
    let unlisten: (() => void) | undefined;
    void (async () => {
      try {
        unlisten = await listen<{ id: string; is_running: boolean }>(
          "profile-running-changed",
          (event) => {
            const { id } = event.payload;
            // Clear launching state for this profile if present
            setLaunchingProfiles((prev) => {
              if (!prev.has(id)) return prev;
              const next = new Set(prev);
              next.delete(id);
              return next;
            });
            // Clear stopping state for this profile if present
            setStoppingProfiles((prev) => {
              if (!prev.has(id)) return prev;
              const next = new Set(prev);
              next.delete(id);
              return next;
            });
          },
        );
      } catch (error) {
        console.error("Failed to listen for profile running changes:", error);
      }
    })();
    return () => {
      if (unlisten) unlisten();
    };
  }, []);

  const launchedAtRef = React.useRef(new Map<string, number>());
  const launchRow = React.useCallback(
    async (profile: BrowserProfile) => {
      launchedAtRef.current.set(profile.id, performance.now());
      setLaunchingProfiles((prev) => new Set(prev).add(profile.id));
      try {
        await onLaunchProfile(profile);
      } catch {
        // The page reports a failed launch; the row only drops its ring.
      } finally {
        // The running state is tracked separately via profile-running-changed.
        setLaunchingProfiles((prev) => {
          const next = new Set(prev);
          next.delete(profile.id);
          return next;
        });
      }
    },
    [onLaunchProfile],
  );

  const cancelRow = React.useCallback(
    async (profile: BrowserProfile) => {
      // The second half of a double-click on Launch lands on the cancel button
      // that took its place. It must not end the launch it just started.
      const launchedAt = launchedAtRef.current.get(profile.id);
      if (
        launchedAt !== undefined &&
        performance.now() - launchedAt < DOUBLE_CLICK_MS
      ) {
        return;
      }
      try {
        await onCancelLaunch(profile);
      } catch (error) {
        showErrorToast(translateBackendError(t as never, error));
      }
    },
    [onCancelLaunch, t],
  );

  const stopRow = React.useCallback(
    async (profile: BrowserProfile) => {
      const syncInfo = getProfileSyncInfo?.(profile.id);
      if (syncInfo) {
        try {
          if (syncInfo.isLeader) {
            // Stopping the leader stops every follower with it.
            await invoke("stop_sync_session", {
              sessionId: syncInfo.session.id,
            });
          } else {
            await invoke("remove_sync_follower", {
              sessionId: syncInfo.session.id,
              followerProfileId: profile.id,
            });
          }
        } catch (error) {
          showErrorToast(translateBackendError(t as never, error));
        }
        return;
      }
      setStoppingProfiles((prev) => new Set(prev).add(profile.id));
      try {
        await onKillProfile(profile);
      } catch {
        // The page reports a failed stop; the row goes back to running.
        setStoppingProfiles((prev) => {
          const next = new Set(prev);
          next.delete(profile.id);
          return next;
        });
      }
    },
    [getProfileSyncInfo, onKillProfile, t],
  );

  return { launchingProfiles, stoppingProfiles, launchRow, cancelRow, stopRow };
}
