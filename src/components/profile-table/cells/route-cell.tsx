import type { ProfileListMeta } from "@/components/profile-list/types";
import {
  ProxyCellTrigger,
  ProxyPicker,
} from "@/components/profile-table/cells/proxy-cell";
import { RunningTrafficCell } from "@/components/profile-table/traffic-cell";
import { ProxyCheckButton } from "@/components/proxy-check-button";
import { Popover, PopoverContent } from "@/components/ui/popover";
import { isCrossOsProfile } from "@/lib/browser-utils";
import type { BrowserProfile } from "@/types";

/** The proxy or VPN of a row, or its live traffic while it runs. */
export function RouteCell({
  profile,
  meta,
}: {
  profile: BrowserProfile;
  meta: ProfileListMeta;
}) {
  const isCrossOs = isCrossOsProfile(profile);
  const isCrossOsBlocked = isCrossOs;
  const isRunning = meta.isClient && meta.runningProfiles.has(profile.id);
  const isLaunching = meta.launchingProfiles.has(profile.id);
  const isStopping = meta.stoppingProfiles.has(profile.id);
  const isDisabled =
    isRunning ||
    isLaunching ||
    isStopping ||
    isCrossOsBlocked ||
    !meta.rights.may("edit", profile);

  const hasProxyOverride = Object.hasOwn(meta.proxyOverrides, profile.id);
  const effectiveProxyId = hasProxyOverride
    ? meta.proxyOverrides[profile.id]
    : (profile.proxy_id ?? null);
  const effectiveProxy = effectiveProxyId
    ? (meta.storedProxies.find((p) => p.id === effectiveProxyId) ?? null)
    : null;

  const hasVpnOverride = Object.hasOwn(meta.vpnOverrides, profile.id);
  const effectiveVpnId = hasVpnOverride
    ? meta.vpnOverrides[profile.id]
    : (profile.vpn_id ?? null);
  const effectiveVpn = effectiveVpnId
    ? (meta.vpnConfigs.find((v) => v.id === effectiveVpnId) ?? null)
    : null;

  const hasAssignment = Boolean(effectiveProxy || effectiveVpn);
  const displayName = effectiveVpn
    ? effectiveVpn.name
    : effectiveProxy
      ? effectiveProxy.name
      : meta.t("profiles.table.none");
  const isSelectorOpen = meta.openProxySelectorFor === profile.id;
  const selectedId = effectiveVpnId ?? effectiveProxyId ?? null;

  // A running row shows its live traffic; the route name moves into
  // the tooltip.
  if (isRunning) {
    return (
      <RunningTrafficCell
        key={profile.id}
        profileId={profile.id}
        profileName={profile.name}
        store={meta.trafficStore}
        routeName={hasAssignment ? displayName : null}
        health={meta.proxyHealth.get(profile.id)}
        onOpen={() => meta.onOpenTrafficDialog?.(profile.id)}
      />
    );
  }

  return (
    <div className="flex min-w-0 items-center overflow-hidden">
      {effectiveProxy && !effectiveVpn && !isDisabled && (
        <ProxyCheckButton proxy={effectiveProxy} />
      )}
      <Popover
        open={isSelectorOpen}
        onOpenChange={(open) => {
          meta.setOpenProxySelectorFor(open ? profile.id : null);
        }}
      >
        <ProxyCellTrigger
          profileName={profile.name}
          displayName={displayName}
          hasAssignment={hasAssignment}
          isVpn={Boolean(effectiveVpn)}
          isDisabled={isDisabled}
          proxyId={effectiveVpn ? null : effectiveProxyId}
        />

        {!isDisabled && (
          <PopoverContent className="w-[240px] p-0" align="end" sideOffset={8}>
            <ProxyPicker
              profileId={profile.id}
              meta={meta}
              selectedId={selectedId}
              proxyId={effectiveVpn ? null : effectiveProxyId}
              vpnId={effectiveVpnId}
            />
          </PopoverContent>
        )}
      </Popover>
    </div>
  );
}
