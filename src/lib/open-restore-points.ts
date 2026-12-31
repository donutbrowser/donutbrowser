import { invoke } from "@tauri-apps/api/core";
import type { TFunction } from "i18next";
import { translateBackendError } from "@/lib/backend-errors";
import {
  dismissToast,
  showErrorToast,
  showSuccessToast,
  showToast,
} from "@/lib/toast-utils";

async function deleteOpenRestorePoints(profileId: string) {
  const points = await invoke<{ id: string; open?: boolean }[]>(
    "list_restore_points",
    { profileId },
  );
  for (const point of points.filter((point) => point.open))
    await invoke("delete_restore_point", { profileId, id: point.id });
}

/**
 * Restore points from before a profile's end-to-end encryption are still in
 * the cloud. The message stays until the person deletes or keeps them.
 */
export function askAboutOpenRestorePoints(
  t: TFunction,
  profile: { id: string; name: string },
) {
  const id = `restore-points-open-${profile.id}`;
  let answered = false;
  const answer = (then: () => void) => () => {
    if (answered) return;
    answered = true;
    dismissToast(id);
    then();
  };
  showToast({
    type: "info",
    id,
    title: t("restorePoints.openFound", { name: profile.name }),
    duration: Number.POSITIVE_INFINITY,
    secondaryAction: {
      label: t("restorePoints.openKeep"),
      onClick: answer(() => {}),
    },
    action: {
      label: t("restorePoints.openDelete"),
      onClick: answer(() => {
        deleteOpenRestorePoints(profile.id).then(
          () => showSuccessToast(t("restorePoints.openDeleted")),
          (error: unknown) => {
            showErrorToast(translateBackendError(t, error));
            askAboutOpenRestorePoints(t, profile);
          },
        );
      }),
    },
  });
}
