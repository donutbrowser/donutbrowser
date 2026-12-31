import { invoke } from "@tauri-apps/api/core";
import * as React from "react";
import type { ProfileListMeta } from "@/components/profile-list/types";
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

/** The extension groups, to choose one for a profile. */
export function ExtensionPicker({
  profile,
  meta,
  onDone,
}: {
  profile: BrowserProfile;
  meta: ProfileListMeta;
  /** The choice is made; the popover closes. */
  onDone: () => void;
}) {
  const groupId = profile.extension_group_id ?? null;
  const onPick = async (nextId: string | null) => {
    try {
      await invoke("assign_extension_group_to_profile", {
        profileId: profile.id,
        extensionGroupId: nextId,
      });
    } catch (err) {
      showErrorToast(translateBackendError(meta.t as never, err));
    }
    onDone();
  };

  return (
    <Command>
      <CommandInput placeholder={meta.t("profiles.table.extSearch")} />
      <CommandList>
        <CommandEmpty>{meta.t("profiles.table.extEmpty")}</CommandEmpty>
        <CommandGroup>
          <CommandItem
            value="__default__"
            onSelect={() => {
              void onPick(null);
            }}
          >
            <PickMark on={groupId === null} />
            <span className="min-w-0 truncate">
              {meta.t("profiles.table.none")}
            </span>
          </CommandItem>
          {meta.extensionGroups.map((g) => (
            <CommandItem
              key={g.id}
              value={g.name}
              onSelect={() => {
                void onPick(g.id);
              }}
            >
              <PickMark on={groupId === g.id} />
              <span className="min-w-0 truncate">{g.name}</span>
            </CommandItem>
          ))}
        </CommandGroup>
      </CommandList>
    </Command>
  );
}

/** The extension group of a row, changed in place. */
export function ExtCell({
  profile,
  meta,
}: {
  profile: BrowserProfile;
  meta: ProfileListMeta;
}) {
  const [open, setOpen] = React.useState(false);
  const groupId = profile.extension_group_id ?? null;
  const group = groupId
    ? meta.extensionGroups.find((g) => g.id === groupId)
    : undefined;
  const label = group?.name ?? meta.t("profiles.table.none");

  return (
    <Popover open={open} onOpenChange={setOpen}>
      <PopoverTrigger asChild>
        <button
          type="button"
          className={cn(
            "flex h-6 w-full items-center rounded-md px-2 text-left text-sm transition-colors duration-100 hover:bg-foreground/8",
            FOCUS_RING,
          )}
        >
          <CellLabel
            text={meta.t("profileTable.aria.extensionGroup", {
              name: profile.name,
            })}
          />
          {group ? (
            <span className="flex-1 truncate" title={label}>
              {group.name}
            </span>
          ) : (
            <EmptyCellValue label={label} />
          )}
        </button>
      </PopoverTrigger>
      <PopoverContent className="w-56 p-0" align="start">
        <ExtensionPicker
          profile={profile}
          meta={meta}
          onDone={() => setOpen(false)}
        />
      </PopoverContent>
    </Popover>
  );
}
