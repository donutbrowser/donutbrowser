import * as React from "react";
import type { IconType } from "react-icons";
import {
  getRowRuntime,
  hasLocalWindow,
  showRowWindow,
  toggleRowRun,
} from "@/components/profile-list/row-runtime";
import { SelectionMenuContent } from "@/components/profile-list/selection-menu";
import type { ProfileList } from "@/components/profile-list/use-profile-list";
import { profileIdAt } from "@/components/profile-list/use-row-keys";
import {
  RowContextMenuContent,
  type RowMenuActions,
} from "@/components/profile-table/row-context-menu";
import { ContextMenu, ContextMenuTrigger } from "@/components/ui/context-menu";
import { setPictureHidden, usePictureHidden } from "@/hooks/use-live-pictures";
import { translateBackendError } from "@/lib/backend-errors";
import { isCrossOsProfile } from "@/lib/browser-utils";
import { showErrorToast } from "@/lib/toast-utils";
import type { BrowserProfile } from "@/types";

/** What the menu of a profile offers right now. */
function menuActions(
  profile: BrowserProfile,
  list: ProfileList,
  openMethod: () => "pointer" | "keyboard",
  onRename: () => void,
): RowMenuActions {
  const { meta, rights, props, order } = list;
  const runtime = getRowRuntime(profile, meta);
  const mayEdit = rights.may("edit", profile);
  const duplicate =
    props.onDuplicateProfile ??
    ((target: BrowserProfile) => {
      void props.onCloneProfile(target);
    });
  return {
    isRunning: runtime.isRunning,
    canToggleRun: runtime.canToggle,
    canRename:
      !runtime.isRuntimeLocked && !isCrossOsProfile(profile) && mayEdit,
    canTrash: !runtime.isRuntimeLocked && !runtime.isRunningRemotely,
    onToggleRun: () => toggleRowRun(profile, meta),
    onShowWindow: hasLocalWindow(profile, meta)
      ? () => showRowWindow(profile, meta)
      : undefined,
    onOpenDetails: () => list.openDetails(profile, openMethod()),
    onRename,
    onOpenTraffic: meta.onOpenTrafficDialog
      ? () => meta.onOpenTrafficDialog?.(profile.id)
      : undefined,
    onDuplicate: rights.mayDuplicate(profile)
      ? () => duplicate(profile)
      : undefined,
    onMoveToGroup: mayEdit
      ? () => props.onAssignProfilesToGroup([profile.id])
      : undefined,
    isPinned: order.pinned.has(profile.id),
    onTogglePin: () => order.togglePinned([profile.id]),
    onRunRemote:
      props.onRunRemote && rights.may("start", profile)
        ? () => props.onRunRemote?.(profile)
        : undefined,
    onAskAgent: props.onAskAgent
      ? () => props.onAskAgent?.(profile)
      : undefined,
    onLockNow: props.onLockProfile
      ? () => props.onLockProfile?.(profile)
      : undefined,
    onTrash: rights.may("delete", profile)
      ? () => list.trashProfiles(profile, true)
      : undefined,
  };
}

/**
 * The right-click menu of the list. One menu serves every row and tile: the
 * one under the pointer names the profile it acts on. `children` is the
 * element that holds them.
 */
export function RowMenu({
  list,
  openedByKeyboard,
  changesOf,
  forSelection = false,
  children,
}: {
  list: ProfileList;
  /** What a tile offers to change. The menu closes first, then it runs. */
  changesOf?: (
    profile: BrowserProfile,
  ) => { id: string; label: string; icon?: IconType; run: () => void }[];
  /** Set by the key that opens the menu (`useRowKeys`). */
  openedByKeyboard: React.RefObject<boolean>;
  /** A selected profile opens the menu of the whole selection. */
  forSelection?: boolean;
  children: React.ReactElement<{
    onContextMenu?: (event: React.MouseEvent<HTMLElement>) => void;
  }>;
}) {
  const { rename, cells, profilesById } = list;
  const [profileId, setProfileId] = React.useState<string | null>(null);
  const profile = profileId ? (profilesById.get(profileId) ?? null) : null;
  /** Takes the focus once the menu is gone. */
  const next = React.useRef<(() => void) | null>(null);
  const isPictureHidden = usePictureHidden(profileId ?? "");
  const { selectedProfiles } = list.props;
  const isForSelection =
    forSelection &&
    selectedProfiles.length > 1 &&
    profile !== null &&
    selectedProfiles.includes(profile.id);
  const inlineEditorOpen = Boolean(
    rename.profileToRename ||
      cells.openNoteEditorFor ||
      cells.openTagsEditorFor,
  );
  return (
    <ContextMenu
      onOpenChange={(open) => {
        // The profile stays set so the menu can play its exit.
        if (!open) openedByKeyboard.current = false;
      }}
    >
      <ContextMenuTrigger asChild disabled={inlineEditorOpen}>
        {React.cloneElement(children, {
          onContextMenu: (event: React.MouseEvent<HTMLElement>) => {
            const id = profileIdAt(event.target);
            if (!id) {
              event.preventDefault();
              return;
            }
            if (event.isTrusted) openedByKeyboard.current = false;
            setProfileId(id);
          },
        })}
      </ContextMenuTrigger>
      {profile && isForSelection && <SelectionMenuContent list={list} />}
      {profile && !isForSelection && (
        <RowContextMenuContent
          profile={profile}
          actions={{
            ...menuActions(
              profile,
              list,
              () => (openedByKeyboard.current ? "keyboard" : "pointer"),
              () => {
                next.current = () => {};
                list.startRename(profile);
              },
            ),
            isPictureHidden,
            onTogglePicture: () => {
              setPictureHidden(profile.id, !isPictureHidden).catch(
                (error: unknown) => {
                  showErrorToast(translateBackendError(list.meta.t, error));
                },
              );
            },
            changes: changesOf?.(profile).map(({ id, label, icon, run }) => ({
              id,
              label,
              icon,
              onSelect: () => {
                next.current = run;
              },
            })),
          }}
          onCloseAutoFocus={(event) => {
            const run = next.current;
            if (!run) return;
            event.preventDefault();
            next.current = null;
            run();
          }}
        />
      )}
    </ContextMenu>
  );
}
