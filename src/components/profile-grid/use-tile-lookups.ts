import { useEffect, useMemo, useState } from "react";
import { useTranslation } from "react-i18next";
import type { TileLookups } from "@/components/profile-grid/tile-model";
import type { ProfileList } from "@/components/profile-list/use-profile-list";
import { useCloudAuth } from "@/hooks/use-cloud-auth";
import { useProxyCountries, useProxyPlaces } from "@/lib/proxy-check-store";

const seconds = () => Math.floor(Date.now() / 1000);

/** Unix seconds, again each minute: one clock for every "2h ago". */
function useMinute(): number {
  const [now, setNow] = useState(seconds);
  useEffect(() => {
    const timer = window.setInterval(() => setNow(seconds()), 60_000);
    return () => window.clearInterval(timer);
  }, []);
  return now;
}

const byId = <T extends { id: string }>(items: readonly T[]) =>
  new Map(items.map((item) => [item.id, item]));

/** What the tiles look up by ID, made once for all of them. */
export function useTileLookups(list: ProfileList): TileLookups {
  const { i18n } = useTranslation();
  const { user } = useCloudAuth();
  const now = useMinute();
  const { storedProxies, vpnConfigs } = list.route;
  const { extensionGroups, agentAsks } = list.props;
  const { profileStatuses } = list;
  const countries = useProxyCountries(storedProxies);
  const places = useProxyPlaces(storedProxies);
  return useMemo(
    () => ({
      proxies: byId(storedProxies),
      vpns: byId(vpnConfigs),
      statuses: byId(profileStatuses),
      extensionGroups: new Map(
        extensionGroups.map((group) => [group.id, group.name]),
      ),
      countries,
      places,
      asks: new Map([...(agentAsks ?? [])].map(([id, ask]) => [id, ask.text])),
      userId: user?.id ?? null,
      now,
      language: i18n.language,
    }),
    [
      storedProxies,
      vpnConfigs,
      profileStatuses,
      extensionGroups,
      countries,
      places,
      agentAsks,
      user?.id,
      now,
      i18n.language,
    ],
  );
}
