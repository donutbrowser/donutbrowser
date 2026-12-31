import * as React from "react";
import { useTranslation } from "react-i18next";
import { BulkEditDialog } from "@/components/bulk-edit-dialog";
import { CookieBotEnrolDialog } from "@/components/cookie-bot-enrol-dialog";
import { CookieBotRunsDialog } from "@/components/cookie-bot-runs-dialog";
import { DeleteConfirmationDialog } from "@/components/delete-confirmation-dialog";
import type { ProfileList } from "@/components/profile-list/use-profile-list";
import { ProfileStatusesDialog } from "@/components/profile-statuses-dialog";
import { SaveTemplateDialog } from "@/components/save-template-dialog";
import { lazyNamed } from "@/lib/lazy-named";

const TrafficDetailsDialog = lazyNamed(
  () => import("@/components/traffic-details-dialog"),
  "TrafficDetailsDialog",
);

/** The dialogs that a row, a tile or the selection opens. */
export function ProfileListDialogs({ list }: { list: ProfileList }) {
  const { t } = useTranslation();
  const { props, bot, deletion, trafficDialogProfile: traffic } = list;
  const enrolment = bot.scheduleDialog;
  return (
    <>
      <DeleteConfirmationDialog
        isOpen={deletion.profile !== null}
        onClose={() => {
          deletion.setProfile(null);
        }}
        onConfirm={deletion.confirm}
        title={t("profiles.delete.title")}
        description={t("profiles.delete.description", {
          profileName: deletion.profile?.name ?? "",
        })}
        confirmButtonText={t("profiles.delete.confirmButton")}
        isLoading={deletion.isDeleting}
      />
      {traffic && (
        <React.Suspense fallback={null}>
          <TrafficDetailsDialog
            isOpen={traffic !== null}
            onClose={() => {
              list.setTrafficDialogProfile(null);
            }}
            profileId={traffic.id}
            profileName={traffic.name}
          />
        </React.Suspense>
      )}
      <SaveTemplateDialog
        profile={list.templateProfile}
        onClose={() => list.setTemplateProfile(null)}
      />
      <BulkEditDialog
        isOpen={list.bulkEditOpen}
        onClose={() => list.setBulkEditOpen(false)}
        profileIds={props.selectedProfiles}
        statuses={list.profileStatuses}
      />
      <ProfileStatusesDialog
        isOpen={list.statusesDialogOpen}
        onClose={() => list.setStatusesDialogOpen(false)}
        statuses={list.profileStatuses}
        profiles={list.allProfiles}
      />
      {enrolment && (
        <CookieBotEnrolDialog
          isOpen
          onClose={() => {
            bot.setScheduleDialog(null);
          }}
          profiles={enrolment.profiles}
          existing={enrolment.existing}
          onOpenProfileSync={props.onOpenProfileSyncDialog}
          // Most profiles fail on "A proxy or VPN is required": the dialog
          // offers the way to add one.
          onAssignProxy={props.onAssignProfilesToProxy}
          onSaved={() => {
            // The other bulk actions clear the selection too: a second pass
            // would meet profiles that are enrolled already.
            if (enrolment.profiles.length > 1) {
              props.onSelectedProfilesChange([]);
            }
          }}
        />
      )}
      <CookieBotRunsDialog
        isOpen={bot.runsProfile !== null}
        onClose={() => {
          bot.setRunsProfile(null);
        }}
        profileId={bot.runsProfile?.id ?? null}
        profileName={bot.runsProfile?.name}
        onRunCancelled={() => {
          void bot.refreshCookieBotState();
        }}
      />
      <DeleteConfirmationDialog
        isOpen={bot.unenrolProfile !== null}
        onClose={() => {
          bot.setUnenrolProfile(null);
        }}
        onConfirm={bot.handleUnenrol}
        title={t("cookieBot.schedule.unenrolTitle", {
          name: bot.unenrolProfile?.name ?? "",
        })}
        description={t("cookieBot.schedule.unenrolDescription")}
        confirmButtonText={t("cookieBot.schedule.unenrol")}
        isLoading={bot.isUnenrolling}
      />
    </>
  );
}
