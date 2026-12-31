import * as React from "react";
import { useTranslation } from "react-i18next";
import { LuCheck, LuShieldCheck } from "react-icons/lu";
import type { ProfileListMeta } from "@/components/profile-list/types";
import { EmptyCellValue } from "@/components/profile-table/cell-parts";
import {
  Command,
  CommandEmpty,
  CommandGroup,
  CommandInput,
  CommandItem,
  CommandList,
} from "@/components/ui/command";
import { FOCUS_RING } from "@/components/ui/focus-ring";
import { PopoverTrigger } from "@/components/ui/popover";
import {
  Tooltip,
  TooltipContent,
  TooltipTrigger,
} from "@/components/ui/tooltip";
import { useProxyExitIp } from "@/lib/proxy-check-store";
import { cn } from "@/lib/utils";

/**
 * A row's proxy and VPN list. Its own component so the list is built only
 * while the popover shows, not on every render of every row.
 */
export function ProxyPicker({
  profileId,
  meta,
  selectedId,
  proxyId,
  vpnId,
}: {
  profileId: string;
  meta: ProfileListMeta;
  /** The assigned proxy or VPN, or null. */
  selectedId: string | null;
  /** The assigned proxy when no VPN overrides it. */
  proxyId: string | null;
  vpnId: string | null;
}) {
  const { t } = meta;
  return (
    <Command>
      <CommandInput
        placeholder={
          meta.canCreateLocationProxy
            ? t("createProfile.proxy.searchWithCountries")
            : t("createProfile.proxy.search")
        }
        onFocus={() => {
          if (meta.canCreateLocationProxy) void meta.loadCountries();
        }}
      />
      <CommandList>
        <CommandEmpty>{t("createProfile.proxy.notFound")}</CommandEmpty>
        <CommandGroup>
          <CommandItem
            value="__none__"
            onSelect={() => void meta.handleProxySelection(profileId, null)}
          >
            <LuCheck
              className={cn(
                "mr-2 size-4",
                selectedId === null ? "opacity-100" : "opacity-0",
              )}
            />
            {t("common.labels.none")}
          </CommandItem>
          {meta.pickableProxies.map((proxy) => (
            <CommandItem
              key={proxy.id}
              value={proxy.name}
              onSelect={() =>
                void meta.handleProxySelection(profileId, proxy.id)
              }
            >
              <LuCheck
                className={cn(
                  "mr-2 size-4",
                  proxyId === proxy.id ? "opacity-100" : "opacity-0",
                )}
              />
              {proxy.name}
            </CommandItem>
          ))}
        </CommandGroup>
        {meta.vpnConfigs.length > 0 && (
          <CommandGroup heading={t("profileTable.vpnsHeading")}>
            {meta.vpnConfigs.map((vpn) => (
              <CommandItem
                key={vpn.id}
                value={`vpn-${vpn.name}`}
                onSelect={() => void meta.handleVpnSelection(profileId, vpn.id)}
              >
                <LuCheck
                  className={cn(
                    "mr-2 size-4",
                    vpnId === vpn.id ? "opacity-100" : "opacity-0",
                  )}
                />
                <LuShieldCheck
                  aria-hidden="true"
                  className="mr-1.5 size-3.5 shrink-0 text-muted-foreground"
                />
                {vpn.name}
              </CommandItem>
            ))}
          </CommandGroup>
        )}
        {meta.canCreateLocationProxy && meta.creatableCountries.length > 0 && (
          <CommandGroup heading={t("profileTable.createByCountryHeading")}>
            {meta.creatableCountries.map((country) => (
              <CommandItem
                key={`country-${country.code}`}
                value={`create-${country.name}`}
                onSelect={() =>
                  void meta.handleCreateCountryProxy(profileId, country)
                }
              >
                <span className="mr-2 size-4" />+ {country.name}
              </CommandItem>
            ))}
          </CommandGroup>
        )}
      </CommandList>
    </Command>
  );
}

// Must be rendered inside a <Popover>; the tooltip shows the full assignment
// name only when it is truncated in the cell.
export const ProxyCellTrigger = React.memo<{
  profileName: string;
  displayName: string;
  hasAssignment: boolean;
  isVpn: boolean;
  isDisabled: boolean;
  /** The proxy whose last known exit address shows after the name. */
  proxyId: string | null;
}>(
  ({ profileName, displayName, hasAssignment, isVpn, isDisabled, proxyId }) => {
    const exitIp = useProxyExitIp(proxyId);
    const { t } = useTranslation();
    const textRef = React.useRef<HTMLSpanElement | null>(null);
    const [isOverflowing, setIsOverflowing] = React.useState(false);

    return (
      <Tooltip
        onOpenChange={(open) => {
          if (!open) return;
          const el = textRef.current;
          if (el) setIsOverflowing(el.scrollWidth > el.clientWidth);
        }}
      >
        <TooltipTrigger asChild>
          <PopoverTrigger asChild>
            <button
              type="button"
              disabled={isDisabled}
              aria-label={t("profileTable.aria.proxy", {
                name: profileName,
                value: displayName,
              })}
              className={cn(
                "flex h-6 max-w-full min-w-0 items-center gap-1.5 rounded-md border-none bg-transparent px-2 py-1 text-left transition-colors duration-100",
                FOCUS_RING,
                isDisabled
                  ? "cursor-not-allowed opacity-60"
                  : "cursor-pointer hover:bg-foreground/8",
              )}
            >
              {isVpn && (
                <LuShieldCheck
                  aria-hidden="true"
                  className="size-3.5 shrink-0 text-muted-foreground"
                />
              )}
              {hasAssignment ? (
                <span ref={textRef} className="min-w-0 truncate text-sm">
                  {displayName}
                </span>
              ) : (
                <EmptyCellValue label={displayName} />
              )}
              {exitIp && (
                <span
                  data-slot="profile-exit-ip"
                  className="min-w-0 shrink-[4] truncate text-xs text-muted-foreground tabular-nums"
                >
                  {exitIp}
                </span>
              )}
            </button>
          </PopoverTrigger>
        </TooltipTrigger>
        {hasAssignment && isOverflowing && (
          <TooltipContent>{displayName}</TooltipContent>
        )}
      </Tooltip>
    );
  },
);

ProxyCellTrigger.displayName = "ProxyCellTrigger";
