import type { ProfileListMeta } from "@/components/profile-list/types";
import { showProfileWindow } from "@/lib/agent-console";
import { parseBackendError, translateBackendError } from "@/lib/backend-errors";
import { showErrorToast } from "@/lib/toast-utils";
import type { BrowserProfile } from "@/types";

/**
 * What a row can do right now. The launch button, the row menu, a
 * double-click and Mod+Enter all read this, so they can never disagree.
 */
export function getRowRuntime(profile: BrowserProfile, meta: ProfileListMeta) {
  const handoff = meta.getRemoteHandoff(profile.id);
  // A profile open on the fleet IS running, and the control has to say so:
  // it is the control that stops it, and stopping now reaches the remote
  // browser rather than looking for a local process that was never there.
  const isRunningRemotely = handoff === "running";
  const isPendingRemotePull = handoff === "pending_sync";
  const isRunning =
    (meta.isClient && meta.runningProfiles.has(profile.id)) ||
    isRunningRemotely;
  const isLaunching = meta.launchingProfiles.has(profile.id);
  const isStopping = meta.stoppingProfiles.has(profile.id);
  const isLockedByAnother = meta.isProfileLockedByAnother(profile.id);
  // A sync of the profile never blocks its launch: the backend stops an upload
  // and waits for a download, and the row shows the launch meanwhile.
  //
  // A remote session holds the profile lock under a different holder than
  // this device, so `isLockedByAnother` is true for the user's OWN remote
  // session. That must not disable the control that stops it.
  const canLaunch = isRunningRemotely
    ? true
    : meta.browserState.canLaunchProfile(profile) &&
      (isRunning || meta.rights.may("start", profile)) &&
      !isPendingRemotePull &&
      !isLockedByAnother;
  return {
    isRunningRemotely,
    isPendingRemotePull,
    isRunning,
    isLaunching,
    isStopping,
    isLockedByAnother,
    canLaunch,
    canToggle: canLaunch && !isLaunching && !isStopping,
    isRuntimeLocked:
      (meta.isClient && meta.runningProfiles.has(profile.id)) ||
      isLaunching ||
      isStopping,
  };
}

/** Launches a stopped row or stops a running one, when it can. */
export function toggleRowRun(profile: BrowserProfile, meta: ProfileListMeta) {
  const runtime = getRowRuntime(profile, meta);
  if (!runtime.canToggle) return;
  if (runtime.isRunning) meta.stopRow(profile);
  else meta.launchRow(profile);
}

/** Whether the profile's browser window is on this device to bring forward. */
export function hasLocalWindow(profile: BrowserProfile, meta: ProfileListMeta) {
  const runtime = getRowRuntime(profile, meta);
  return (
    runtime.isRunning &&
    !runtime.isRunningRemotely &&
    !runtime.isLaunching &&
    !runtime.isStopping
  );
}

export function showRowWindow(profile: BrowserProfile, meta: ProfileListMeta) {
  void showProfileWindow(profile.id).catch((error: unknown) => {
    showErrorToast(translateBackendError(meta.t as never, error));
  });
}

/** A backend error as the person reads it; a plain string gets `fallback`. */
export function readableError(
  t: ProfileListMeta["t"],
  error: unknown,
  fallback: string,
): string {
  return parseBackendError(error)
    ? translateBackendError(t as never, error)
    : fallback;
}

/** The system a profile says it runs on. */
export function profileSystem(profile: BrowserProfile): string | null {
  return profile.wayfern_config?.os ?? profile.host_os ?? null;
}
