import { invoke } from "@tauri-apps/api/core";
import { emit } from "@tauri-apps/api/event";
import * as React from "react";
import { useTranslation } from "react-i18next";
import { useProxyEvents } from "@/hooks/use-proxy-events";
import { useVpnEvents } from "@/hooks/use-vpn-events";
import { translateBackendError } from "@/lib/backend-errors";
import { showErrorToast } from "@/lib/toast-utils";
import type { BrowserProfile, LocationItem, StoredProxy } from "@/types";

/** The proxy or VPN of a profile, changed from its row. */
export function useRouteEditing(allProfiles: BrowserProfile[]) {
  const { t } = useTranslation();
  const { storedProxies } = useProxyEvents();
  const { vpnConfigs } = useVpnEvents();
  const [proxyOverrides, setProxyOverrides] = React.useState<
    Record<string, string | null>
  >({});
  const [vpnOverrides, setVpnOverrides] = React.useState<
    Record<string, string | null>
  >({});
  const [openProxySelectorFor, setOpenProxySelectorFor] = React.useState<
    string | null
  >(null);

  // Country proxy creation state (for inline proxy creation in dropdown)
  const [countries, setCountries] = React.useState<LocationItem[]>([]);
  const [countriesLoaded, setCountriesLoaded] = React.useState(false);

  const canCreateLocationProxy = false;

  const loadCountries = React.useCallback(async () => {
    if (countriesLoaded || !canCreateLocationProxy) return;
    try {
      const data = await invoke<LocationItem[]>("cloud_get_countries");
      setCountries(data);
      setCountriesLoaded(true);
    } catch (e) {
      console.error("Failed to load countries:", e);
    }
  }, [countriesLoaded]);

  /**
   * Shows a new proxy or VPN at once and puts the old one back when the
   * backend refuses, with the reason in a toast.
   */
  const applyRouteChange = React.useCallback(
    async (
      profileId: string,
      next: { proxyId: string | null; vpnId: string | null },
      save: () => Promise<unknown>,
    ) => {
      const profile = allProfiles.find((item) => item.id === profileId);
      const before = {
        proxy: Object.hasOwn(proxyOverrides, profileId)
          ? proxyOverrides[profileId]
          : (profile?.proxy_id ?? null),
        vpn: Object.hasOwn(vpnOverrides, profileId)
          ? vpnOverrides[profileId]
          : (profile?.vpn_id ?? null),
      };
      setProxyOverrides((prev) => ({ ...prev, [profileId]: next.proxyId }));
      setVpnOverrides((prev) => ({ ...prev, [profileId]: next.vpnId }));
      setOpenProxySelectorFor(null);
      try {
        await save();
        await emit("profile-updated");
      } catch (error) {
        setProxyOverrides((prev) => ({ ...prev, [profileId]: before.proxy }));
        setVpnOverrides((prev) => ({ ...prev, [profileId]: before.vpn }));
        showErrorToast(translateBackendError(t as never, error));
      }
    },
    [allProfiles, proxyOverrides, vpnOverrides, t],
  );

  const handleProxySelection = React.useCallback(
    (profileId: string, proxyId: string | null) =>
      applyRouteChange(profileId, { proxyId, vpnId: null }, () =>
        invoke("update_profile_proxy", { profileId, proxyId }),
      ),
    [applyRouteChange],
  );

  const handleVpnSelection = React.useCallback(
    (profileId: string, vpnId: string | null) =>
      applyRouteChange(profileId, { proxyId: null, vpnId }, () =>
        invoke("update_profile_vpn", { profileId, vpnId }),
      ),
    [applyRouteChange],
  );

  const handleCreateCountryProxy = React.useCallback(
    async (profileId: string, country: LocationItem) => {
      try {
        await invoke("create_cloud_location_proxy", {
          name: country.name,
          country: country.code,
          region: null,
          city: null,
          isp: null,
        });
        await emit("stored-proxies-changed");
        // Wait briefly for proxy list to update, then find and assign the new proxy
        await new Promise((r) => setTimeout(r, 200));
        const updatedProxies =
          await invoke<StoredProxy[]>("get_stored_proxies");
        const newProxy = updatedProxies.find(
          (p: StoredProxy) =>
            p.is_cloud_derived && p.geo_country === country.code,
        );
        if (newProxy) {
          await handleProxySelection(profileId, newProxy.id);
        }
        setOpenProxySelectorFor(null);
      } catch (error) {
        showErrorToast(translateBackendError(t as never, error));
      }
    },
    [handleProxySelection, t],
  );

  // Computed once per list, not per row.
  const pickableProxies = React.useMemo(
    () =>
      storedProxies.filter(
        (proxy) => !proxy.is_cloud_managed && !proxy.is_cloud_derived,
      ),
    [storedProxies],
  );
  const creatableCountries = React.useMemo(
    () =>
      countries.filter(
        (country) =>
          !storedProxies.some(
            (proxy) =>
              proxy.is_cloud_derived && proxy.geo_country === country.code,
          ),
      ),
    [countries, storedProxies],
  );

  return React.useMemo(
    () => ({
      storedProxies,
      vpnConfigs,
      proxyOverrides,
      vpnOverrides,
      openProxySelectorFor,
      setOpenProxySelectorFor,
      pickableProxies,
      creatableCountries,
      canCreateLocationProxy,
      loadCountries,
      handleProxySelection,
      handleVpnSelection,
      handleCreateCountryProxy,
    }),
    [
      storedProxies,
      vpnConfigs,
      proxyOverrides,
      vpnOverrides,
      openProxySelectorFor,
      pickableProxies,
      creatableCountries,
      loadCountries,
      handleProxySelection,
      handleVpnSelection,
      handleCreateCountryProxy,
    ],
  );
}
