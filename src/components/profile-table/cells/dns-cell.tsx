import { invoke } from "@tauri-apps/api/core";
import * as React from "react";
import { LuShieldBan } from "react-icons/lu";
import type { ProfileListMeta } from "@/components/profile-list/types";
import {
  CellLabel,
  EmptyCellValue,
  PickMark,
} from "@/components/profile-table/cell-parts";
import {
  Command,
  CommandGroup,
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
import { tipAnchor } from "@/lib/coach-mark";
import { DNS_BLOCKLIST_LEVELS } from "@/lib/dns-blocklist-levels";
import { showErrorToast } from "@/lib/toast-utils";
import { cn } from "@/lib/utils";
import type { BrowserProfile } from "@/types";

/** The DNS blocklists of a profile, to choose one. */
export function DnsPicker({
  profile,
  meta,
  onDone,
}: {
  profile: BrowserProfile;
  meta: ProfileListMeta;
  /** The choice is made; the popover closes. */
  onDone: () => void;
}) {
  const level = profile.dns_blocklist ?? null;
  const onPick = async (nextLevel: string | null) => {
    try {
      await invoke("update_profile_dns_blocklist", {
        profileId: profile.id,
        dnsBlocklist: nextLevel,
      });
    } catch (err) {
      showErrorToast(translateBackendError(meta.t as never, err));
    }
    onDone();
  };

  return (
    <Command>
      <CommandList>
        <CommandGroup>
          <CommandItem
            value="__none__"
            onSelect={() => {
              void onPick(null);
            }}
          >
            <PickMark on={level === null} />
            <span className="min-w-0 truncate">
              {meta.t("dnsBlocklist.none")}
            </span>
          </CommandItem>
          {DNS_BLOCKLIST_LEVELS.map((l) => (
            <CommandItem
              key={l.value}
              value={l.value}
              onSelect={() => {
                void onPick(l.value);
              }}
            >
              <PickMark on={level === l.value} />
              <span className="min-w-0 truncate">{meta.t(l.labelKey)}</span>
            </CommandItem>
          ))}
        </CommandGroup>
      </CommandList>
    </Command>
  );
}

/** The DNS blocklist of a row, changed in place. */
export function DnsCell({
  profile,
  meta,
}: {
  profile: BrowserProfile;
  meta: ProfileListMeta;
}) {
  const [open, setOpen] = React.useState(false);
  const currentLabel =
    DNS_BLOCKLIST_LEVELS.find((l) => l.value === profile.dns_blocklist)
      ?.labelKey ?? null;

  return (
    <Popover open={open} onOpenChange={setOpen}>
      <PopoverTrigger asChild>
        <button
          type="button"
          {...tipAnchor("row-dns")}
          className={cn(
            "flex h-6 w-full items-center rounded-md px-2 text-left text-sm transition-colors duration-100 hover:bg-foreground/8",
            FOCUS_RING,
          )}
          title={
            currentLabel
              ? meta.t("profiles.table.dnsLevel", {
                  level: meta.t(currentLabel),
                })
              : meta.t("dnsBlocklist.none")
          }
        >
          <CellLabel
            text={meta.t("profileTable.aria.dns", { name: profile.name })}
          />
          {currentLabel ? (
            <span className="flex min-w-0 flex-1 items-center gap-1.5">
              <LuShieldBan
                aria-hidden="true"
                className="size-3.5 shrink-0 text-muted-foreground"
              />
              <span className="truncate">{meta.t(currentLabel)}</span>
            </span>
          ) : (
            <EmptyCellValue label={meta.t("dnsBlocklist.none")} />
          )}
        </button>
      </PopoverTrigger>
      <PopoverContent className="w-48 p-0" align="start">
        <DnsPicker
          profile={profile}
          meta={meta}
          onDone={() => setOpen(false)}
        />
      </PopoverContent>
    </Popover>
  );
}
