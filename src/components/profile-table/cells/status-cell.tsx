import { invoke } from "@tauri-apps/api/core";
import * as React from "react";
import type { ProfileListMeta } from "@/components/profile-list/types";
import { ProfileStatusChip } from "@/components/profile-statuses-dialog";
import {
  CellLabel,
  EmptyCellValue,
  PickMark,
} from "@/components/profile-table/cell-parts";
import {
  Command,
  CommandEmpty,
  CommandGroup,
  CommandInput,
  CommandItem,
  CommandList,
  CommandSeparator,
} from "@/components/ui/command";
import { FOCUS_RING } from "@/components/ui/focus-ring";
import {
  Popover,
  PopoverContent,
  PopoverTrigger,
} from "@/components/ui/popover";
import { translateBackendError } from "@/lib/backend-errors";
import { showErrorToast } from "@/lib/toast-utils";
import { cn } from "@/lib/utils";
import type { BrowserProfile } from "@/types";

/** The statuses of the team, to choose one for a profile. */
export function StatusPicker({
  profile,
  meta,
  onDone,
}: {
  profile: BrowserProfile;
  meta: ProfileListMeta;
  /** The choice is made; the popover closes. */
  onDone: () => void;
}) {
  const current =
    meta.profileStatuses.find((status) => status.id === profile.status_id) ??
    null;
  const onPick = async (statusId: string | null) => {
    try {
      await invoke("set_profiles_status", {
        profileIds: [profile.id],
        statusId,
      });
    } catch (error) {
      showErrorToast(translateBackendError(meta.t as never, error));
    }
    onDone();
  };

  return (
    <Command>
      {meta.profileStatuses.length > 8 && (
        <CommandInput placeholder={meta.t("profileStatuses.search")} />
      )}
      <CommandList>
        <CommandEmpty>{meta.t("profileStatuses.noMatch")}</CommandEmpty>
        <CommandGroup>
          <CommandItem value="__none__" onSelect={() => void onPick(null)}>
            <PickMark on={current === null} />
            <span className="min-w-0 truncate">
              {meta.t("profileStatuses.none")}
            </span>
          </CommandItem>
          {meta.profileStatuses.map((status) => (
            <CommandItem
              key={status.id}
              value={`${status.name} ${status.id}`}
              onSelect={() => void onPick(status.id)}
            >
              <PickMark on={current?.id === status.id} />
              <span className="min-w-0">
                <ProfileStatusChip status={status} />
              </span>
            </CommandItem>
          ))}
        </CommandGroup>
        <CommandSeparator />
        <CommandGroup>
          <CommandItem
            value="__manage__"
            onSelect={() => {
              onDone();
              meta.onManageStatuses();
            }}
          >
            <PickMark />
            <span>{meta.t("profileStatuses.manage")}</span>
          </CommandItem>
        </CommandGroup>
      </CommandList>
    </Command>
  );
}

/**
 * The status of a row, changed in place. A status is a label, so it stays
 * editable while the profile runs.
 */
export function StatusCell({
  profile,
  meta,
}: {
  profile: BrowserProfile;
  meta: ProfileListMeta;
}) {
  const [open, setOpen] = React.useState(false);
  const current =
    meta.profileStatuses.find((status) => status.id === profile.status_id) ??
    null;

  return (
    <Popover open={open} onOpenChange={setOpen}>
      <PopoverTrigger asChild>
        <button
          type="button"
          data-slot="profile-status-cell"
          disabled={!meta.rights.may("edit", profile)}
          className={cn(
            "flex h-6 w-full min-w-0 items-center rounded-md px-2 text-left text-sm transition-colors duration-100 hover:bg-foreground/8 disabled:opacity-50",
            FOCUS_RING,
          )}
        >
          <CellLabel
            text={meta.t("profileTable.aria.status", { name: profile.name })}
          />
          {current ? (
            <ProfileStatusChip status={current} />
          ) : (
            <EmptyCellValue label={meta.t("profileStatuses.none")} />
          )}
        </button>
      </PopoverTrigger>
      <PopoverContent className="w-52 p-0" align="start">
        <StatusPicker
          profile={profile}
          meta={meta}
          onDone={() => setOpen(false)}
        />
      </PopoverContent>
    </Popover>
  );
}
