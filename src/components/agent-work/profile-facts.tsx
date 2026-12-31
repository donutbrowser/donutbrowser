import { useMemo } from "react";
import { useTranslation } from "react-i18next";
import { FlagIcon } from "@/components/flag-icon";
import { useProxyEvents } from "@/hooks/use-proxy-events";
import { useVpnEvents } from "@/hooks/use-vpn-events";
import type { AgentBatch } from "@/lib/agent-tasks";
import { getOSDisplayName, getOSIcon } from "@/lib/browser-utils";
import { useProxyCountries, useProxyPlaces } from "@/lib/proxy-check-store";
import { cn } from "@/lib/utils";
import type { BrowserProfile } from "@/types";

/** Where a profile goes out and what it says it is. */
export interface ProfileFacts {
  name: string;
  country: string | null;
  /** The city of its exit, else the name of its proxy or VPN. */
  place: string | null;
  ip: string | null;
  os: string | null;
}

export function useProfileFacts(
  profiles: readonly BrowserProfile[],
): (profileId: string) => ProfileFacts | null {
  const { storedProxies } = useProxyEvents();
  const { vpnConfigs } = useVpnEvents();
  const countries = useProxyCountries(storedProxies);
  const places = useProxyPlaces(storedProxies);
  const facts = useMemo(() => {
    const proxies = new Map(storedProxies.map((item) => [item.id, item]));
    const vpns = new Map(vpnConfigs.map((item) => [item.id, item]));
    return new Map(
      profiles.map((profile): [string, ProfileFacts] => {
        const proxyId = profile.proxy_id ?? "";
        const proxy = proxies.get(proxyId);
        const vpn = vpns.get(profile.vpn_id ?? "");
        const checked = places.get(proxyId);
        return [
          profile.id,
          {
            name: profile.name,
            country: countries.get(proxyId) ?? null,
            place:
              checked?.city ??
              proxy?.geo_city ??
              proxy?.name ??
              vpn?.name ??
              null,
            ip: checked?.ip ?? null,
            os: profile.wayfern_config?.os ?? profile.host_os ?? null,
          },
        ];
      }),
    );
  }, [profiles, storedProxies, vpnConfigs, countries, places]);
  return (profileId) => facts.get(profileId) ?? null;
}

/** Words for where a task comes from, when it is not this window. */
export function useGivenByText() {
  const { t } = useTranslation();
  return (
    givenBy: AgentBatch["givenBy"] | undefined,
    fromAccount = false,
  ): string | null =>
    !givenBy
      ? fromAccount
        ? t("agentTasks.fromAccount")
        : null
      : givenBy.via === "api"
        ? t("agentTasks.givenByApi")
        : t("agentTasks.givenBy", {
            name: givenBy.name ?? t("agent.sessions.fallback"),
          });
}

/** The flag of the country a profile goes out in. */
export function ProfileFlag({
  country,
  className,
}: {
  country: string | null;
  className?: string;
}) {
  if (!country) return null;
  return (
    <FlagIcon
      countryCode={country}
      className={cn("shrink-0 rounded-[2px] text-[11px]", className)}
    />
  );
}

export function PlaceText({ facts }: { facts: ProfileFacts | null }) {
  const { t } = useTranslation();
  return (
    <span className="flex min-w-0 items-center gap-2">
      <ProfileFlag country={facts?.country ?? null} />
      <span className="truncate">
        {facts?.place ?? t("agent.work.noProxy")}
      </span>
      {facts?.ip && (
        <span className="hidden shrink-0 text-muted-foreground tabular-nums @[46rem]:inline">
          {facts.ip}
        </span>
      )}
    </span>
  );
}

export function SystemText({ os }: { os: string | null }) {
  if (!os) return null;
  const Icon = getOSIcon(os);
  return (
    <span className="flex min-w-0 items-center gap-2">
      <Icon className="size-3 shrink-0" aria-hidden="true" />
      <span className="truncate">{getOSDisplayName(os)}</span>
    </span>
  );
}
