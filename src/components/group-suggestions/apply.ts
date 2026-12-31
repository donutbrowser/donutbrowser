import { invoke } from "@tauri-apps/api/core";
import i18n from "@/i18n";
import { translateBackendError } from "@/lib/backend-errors";
import { showErrorToast, showUndoToast } from "@/lib/toast-utils";
import type { BrowserProfile, ProfileGroup } from "@/types";
import type { Move } from "./plan";

interface Done {
  groupId: string;
  /** The group was made for this move. */
  made: boolean;
  profileIds: string[];
}

const assign = (profileIds: string[], groupId: string | null) =>
  invoke("assign_profiles_to_group", { profileIds, groupId });

/** Takes a new group away again, also out of the trash. */
async function removeGroup(id: string): Promise<void> {
  await invoke("trash_entity", { kind: "group", id });
  await invoke("purge_trashed_entity", { kind: "group", id }).catch(
    // With "Delete at once" there is nothing in the trash.
    () => undefined,
  );
}

/** Only what is still where the move put it goes back. */
async function undo(
  all: readonly Done[],
  profilesNow: () => readonly BrowserProfile[],
): Promise<void> {
  try {
    for (const { groupId, made, profileIds } of all) {
      const inside = profilesNow()
        .filter((one) => one.group_id === groupId)
        .map((one) => one.id);
      const back = inside.filter((id) => profileIds.includes(id));
      if (back.length > 0) await assign(back, null);
      if (made && back.length === inside.length) await removeGroup(groupId);
    }
  } catch (error) {
    showErrorToast(translateBackendError(i18n.t, error));
  }
}

/** Moves the profiles. False when a move failed; those before it are done. */
export async function applyMoves(
  moves: readonly Move[],
  profilesNow: () => readonly BrowserProfile[],
): Promise<boolean> {
  const done: Done[] = [];
  let count = 0;
  let failure: unknown = null;
  for (const { groupId, name, profileIds } of moves) {
    try {
      const id =
        groupId ??
        (await invoke<ProfileGroup>("create_profile_group", { name })).id;
      done.push({ groupId: id, made: groupId === null, profileIds });
      await assign(profileIds, id);
      count += profileIds.length;
    } catch (error) {
      failure = error;
      break;
    }
  }
  if (count > 0) {
    showUndoToast(
      i18n.t("groupSuggestions.moved", { count }),
      () => undo(done, profilesNow),
      { sound: "success", duration: 12_000 },
    );
  } else {
    await undo(done, profilesNow);
  }
  if (failure !== null) {
    showErrorToast(translateBackendError(i18n.t, failure));
  }
  return failure === null;
}
