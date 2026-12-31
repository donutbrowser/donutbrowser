import { AnimatePresence, motion } from "motion/react";
import * as React from "react";
import { ProfileInfoDialog } from "@/components/profile-info-dialog";
import {
  getRowRuntime,
  toggleRowRun,
} from "@/components/profile-list/row-runtime";
import type { ProfileList } from "@/components/profile-list/use-profile-list";
import { isCrossOsProfile } from "@/lib/browser-utils";
import { MOTION_EASE_IN, MOTION_SPRING } from "@/lib/motion";

/** The details of one profile, beside the list or over it. */
export function ProfileInspector({
  list,
  beside,
}: {
  list: ProfileList;
  /** The page is wide enough for the panel to stand beside the list. */
  beside: boolean;
}) {
  const {
    props,
    meta,
    info,
    deletion,
    isClient,
    profilesById,
    runningProfiles,
    launchingProfiles,
    stoppingProfiles,
    motionAllowed,
    handoffFor,
    crossOsUnlocked,
    syncStatuses,
  } = list;
  // The closed inspector slides out for 120ms. Motion may decorate that exit,
  // never perform it: when a stalled clock never ends it, a fresh presence
  // drops the ghost after 200ms.
  const [presence, setPresence] = React.useState(0);
  const wasOpen = React.useRef(false);
  const open = info.profile !== null;
  React.useEffect(() => {
    if (open) {
      wasOpen.current = true;
      return;
    }
    if (!wasOpen.current) return;
    wasOpen.current = false;
    const timer = window.setTimeout(
      () => setPresence((value) => value + 1),
      200,
    );
    return () => window.clearTimeout(timer);
  }, [open]);

  const profile = info.profile
    ? (profilesById.get(info.profile.id) ?? info.profile)
    : null;
  const slides = beside && motionAllowed;
  const isRunning =
    profile !== null && isClient && runningProfiles.has(profile.id);
  const isLaunching = profile !== null && launchingProfiles.has(profile.id);
  const isStopping = profile !== null && stoppingProfiles.has(profile.id);
  return (
    <AnimatePresence key={presence} mode="popLayout" initial={false}>
      {profile && (
        <motion.div
          key="profile-inspector"
          data-slot="profile-inspector-frame"
          className={beside ? "flex min-h-0 shrink-0" : "contents"}
          initial={slides ? { x: 24 } : false}
          animate={{ x: 0, opacity: 1 }}
          exit={
            slides
              ? {
                  x: 24,
                  opacity: 0,
                  transition: { duration: 0.12, ease: MOTION_EASE_IN },
                }
              : { opacity: 1, transition: { duration: 0 } }
          }
          transition={MOTION_SPRING.page}
        >
          <ProfileInfoDialog
            presentation={beside ? "inspector" : "modal"}
            openMethod={info.openMethod}
            handoffState={handoffFor(profile.id)}
            isOpen
            onClose={() => {
              info.setProfile(null);
            }}
            profile={profile}
            storedProxies={list.route.storedProxies}
            vpnConfigs={list.route.vpnConfigs}
            onOpenProfileSyncDialog={props.onOpenProfileSyncDialog}
            onAssignProfilesToGroup={props.onAssignProfilesToGroup}
            onConfigureWayfern={props.onConfigureWayfern}
            onCopyCookiesToProfile={props.onCopyCookiesToProfile}
            onOpenCookieManagement={props.onOpenCookieManagement}
            onAssignExtensionGroup={props.onAssignExtensionGroup}
            onCloneProfile={props.onCloneProfile}
            onSaveAsTemplate={list.setTemplateProfile}
            onLaunchWithSync={props.onLaunchWithSync}
            onDeleteProfile={(target) => {
              info.setProfile(null);
              if (target.ephemeral) deletion.setProfile(target);
              else void props.onDeleteProfile(target);
            }}
            crossOsUnlocked={crossOsUnlocked}
            isRunning={isRunning}
            isDisabled={
              isRunning ||
              isLaunching ||
              isStopping ||
              isCrossOsProfile(profile)
            }
            isCrossOs={isCrossOsProfile(profile)}
            syncStatuses={syncStatuses}
            onToggleRun={() => toggleRowRun(profile, meta)}
            canToggleRun={getRowRuntime(profile, meta).canToggle}
            isLaunching={isLaunching}
            isStopping={isStopping}
          />
        </motion.div>
      )}
    </AnimatePresence>
  );
}
