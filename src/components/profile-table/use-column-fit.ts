import type { ColumnVisibilityState as VisibilityState } from "@tanstack/react-table";
import * as React from "react";
import { useTranslation } from "react-i18next";
import { profileSystem } from "@/components/profile-list/row-runtime";
import type { ProfileList } from "@/components/profile-list/use-profile-list";
import {
  type FitColumn,
  fitColumns,
} from "@/components/profile-table/column-fit";
import { getOSDisplayName } from "@/lib/browser-utils";
import { dnsBlocklistLabelKey } from "@/lib/dns-blocklist-levels";
import { useProxyPlaces } from "@/lib/proxy-check-store";
import { contentColumnWidth, textWidth } from "@/lib/text-width";
import type { BrowserProfile } from "@/types";

/**
 * Below this container width the bot column keeps its state mark but drops the
 * "next run" label: an operator still sees at a glance which rows are enrolled
 * and which are running, and the row menu stays reachable, without taking the
 * width the name needs.
 */
const BOT_LABEL_WIDTH = 880;

/**
 * The name column keeps at least this much, or its longest name when that
 * is shorter; other columns leave first.
 */
export const NAME_MIN_WIDTH = 212;

/**
 * The columns that always show: select (wide enough to show the browser or
 * OS icon beside the checkbox), launch, sync and details.
 */
export const SELECT_COLUMN_WIDTH = 60;
const FIXED_COLUMNS_WIDTH = SELECT_COLUMN_WIDTH + 44 + 28 + 32;

/** Columns sized to their content: padding of the cell and of its button. */
const CONTENT_CHROME = 32;

/**
 * Optional columns, most expendable first, with their floor and their share
 * of the container. Proxy, extensions, DNS and status take the width of
 * their content instead (`contentWants`). The id, the note and the tags
 * leave first: the details panel and the search reach them. DNS and status stay longest: they are the
 * controls the onboarding tour and the tips point at. The proxy column stays:
 * it is where a running row shows its traffic.
 */
const FIT_COLUMNS: FitColumn[] = [
  { id: "profileId", floor: 100, pct: 0 },
  { id: "launched", floor: 92, pct: 0.08 },
  { id: "note", floor: 80, pct: 0.1 },
  { id: "tags", floor: 100, pct: 0.12 },
  { id: "ext", floor: 95, pct: 0.11 },
  { id: "dns", floor: 95, pct: 0.11 },
  { id: "state", floor: 90, pct: 0.1 },
  { id: "bot", floor: 84, pct: 0.09 },
  { id: "agent", floor: 140, pct: 0.24 },
  { id: "system", floor: 84, pct: 0.08 },
  { id: "proxy", floor: 110, pct: 0.13, pinned: true },
];

/** Which columns the table shows at a width, and how wide each one is. */
export function useColumnFit(list: ProfileList, containerWidth: number) {
  const { t } = useTranslation();
  const { profiles, profileStatuses, agentEnabled } = list;
  const { storedProxies, vpnConfigs } = list.route;
  const { cookieBotUnlocked, scheduleFor } = list.bot;
  const { extensionGroups } = list.props;
  const { view } = list.order;
  const proxyPlaces = useProxyPlaces(storedProxies);
  const cookieBotCompact =
    containerWidth > 0 && containerWidth < BOT_LABEL_WIDTH;
  // Optional columns leave the table, most expendable first, until the name
  // keeps its minimum (`contentWants.name`); their data stays reachable in the details panel.
  // Visibility (not CSS hiding) so table-fixed reclaims the width. Before the
  // first measurement `bot` and `profileId` stay hidden: an unentitled account
  // must never see a paid column, and the id must not flash into a narrow
  // table, not even for one frame.
  const contentWants = React.useMemo<Record<string, number>>(() => {
    const header = (key: string) =>
      Math.max(48, textWidth(t(key), 12, "sans", 500) + 20);
    // The exit address is set smaller; three spaces are its gap.
    const proxyNames = new Map(
      storedProxies.map((p) => {
        const ip = proxyPlaces.get(p.id)?.ip;
        return [p.id, ip ? `${p.name}   ${ip}` : p.name];
      }),
    );
    const vpnNames = new Map(vpnConfigs.map((v) => [v.id, v.name]));
    const groupNames = new Map(extensionGroups.map((g) => [g.id, g.name]));
    const statusNames = new Map(profileStatuses.map((s) => [s.id, s.name]));
    const routes: string[] = [];
    const tunnels: string[] = [];
    for (const profile of profiles) {
      const vpn = profile.vpn_id ? vpnNames.get(profile.vpn_id) : undefined;
      if (vpn) tunnels.push(vpn);
      else if (profile.proxy_id)
        routes.push(proxyNames.get(profile.proxy_id) ?? "");
    }
    const column = (texts: string[], labelKey: string, chrome: number) =>
      contentColumnWidth(texts, {
        chrome: CONTENT_CHROME + chrome,
        min: header(labelKey),
        max: 280,
      });
    return {
      // Short names leave their room to the other columns.
      name: Math.min(
        NAME_MIN_WIDTH,
        contentColumnWidth(
          profiles.map((p) => p.name),
          { chrome: CONTENT_CHROME + 34, min: 120, max: NAME_MIN_WIDTH },
        ),
      ),
      // A proxy has its check button beside it; a VPN its shield.
      proxy: Math.max(
        column(routes, "profiles.table.proxy", 36),
        column(tunnels, "profiles.table.proxy", 20),
      ),
      ext: column(
        profiles.map((p) =>
          p.extension_group_id
            ? (groupNames.get(p.extension_group_id) ?? "")
            : "",
        ),
        "profiles.table.ext",
        0,
      ),
      dns: column(
        profiles.map((p) =>
          p.dns_blocklist ? t(dnsBlocklistLabelKey(p.dns_blocklist)) : "",
        ),
        "profiles.table.dns",
        20,
      ),
      system: column(
        profiles.map((p) => getOSDisplayName(profileSystem(p) ?? "")),
        "profiles.table.system",
        20,
      ),
      state: column(
        profiles.map((p) =>
          p.status_id ? (statusNames.get(p.status_id) ?? "") : "",
        ),
        "profileStatuses.column",
        14,
      ),
    };
  }, [
    t,
    profiles,
    storedProxies,
    proxyPlaces,
    vpnConfigs,
    extensionGroups,
    profileStatuses,
  ]);
  const enrolled = profiles.some((profile) => scheduleFor(profile.id));
  // A column without one value in the whole list leaves before the others.
  const emptyColumns = React.useMemo(() => {
    const has = (value: (profile: BrowserProfile) => unknown) =>
      profiles.some((profile) => Boolean(value(profile)));
    return new Set(
      Object.entries({
        note: has((p) => p.note),
        ext: has((p) => p.extension_group_id),
        bot: enrolled,
      }).flatMap(([id, filled]) => (filled ? [] : [id])),
    );
  }, [profiles, enrolled]);
  const columnFit = React.useMemo(() => {
    if (containerWidth <= 0) return null;
    const choices = view.preferences.visibility;
    const sizing = view.preferences.sizing;
    const compactBot = containerWidth < BOT_LABEL_WIDTH;
    const candidates: FitColumn[] = [];
    for (const column of FIT_COLUMNS) {
      if (column.id === "bot" && !cookieBotUnlocked) continue;
      if (column.id === "agent" && !agentEnabled) continue;
      if (choices[column.id] === false) continue;
      // The bot column has two shapes: a labelled state at full width, a
      // bare 28px mark when the table is narrow.
      const shaped =
        column.id === "bot" && compactBot
          ? { ...column, floor: 28, pct: 0 }
          : column;
      const resized = sizing[column.id];
      const want = contentWants[column.id];
      candidates.push({
        ...shaped,
        ...(want === undefined
          ? {}
          : { floor: Math.min(shaped.floor, want), want }),
        ...(resized ? { floor: resized, pct: 0, want: undefined } : {}),
        pinned: shaped.pinned || choices[column.id] === true,
      });
    }
    return fitColumns(
      containerWidth,
      FIXED_COLUMNS_WIDTH,
      [
        ...candidates.filter((column) => emptyColumns.has(column.id)),
        ...candidates.filter((column) => !emptyColumns.has(column.id)),
      ],
      contentWants.name,
    );
  }, [
    containerWidth,
    cookieBotUnlocked,
    agentEnabled,
    contentWants,
    emptyColumns,
    view.preferences.visibility,
    view.preferences.sizing,
  ]);
  const columnVisibility = React.useMemo<VisibilityState>(
    () => ({
      created_at: false,
      ...(columnFit
        ? columnFit.visible
        : { bot: false, agent: false, profileId: false }),
    }),
    [columnFit],
  );

  const columnLabels = React.useMemo(
    () => [
      { id: "name", label: t("common.labels.name"), hideable: false },
      { id: "created_at", label: t("search.fields.created"), hideable: false },
      { id: "profileId", label: t("profiles.table.profileId") },
      { id: "launched", label: t("profileInfo.fields.lastLaunched") },
      { id: "state", label: t("profileStatuses.column") },
      { id: "tags", label: t("profileTable.tagsHeader") },
      { id: "note", label: t("profileTable.noteHeader") },
      { id: "proxy", label: t("profiles.table.proxy") },
      { id: "system", label: t("profiles.table.system") },
      { id: "ext", label: t("profiles.table.ext") },
      { id: "dns", label: t("profiles.table.dns") },
      ...(cookieBotUnlocked
        ? [{ id: "bot", label: t("profiles.table.bot") }]
        : []),
      ...(agentEnabled
        ? [{ id: "agent", label: t("profileTable.agent.header") }]
        : []),
    ],
    [t, cookieBotUnlocked, agentEnabled],
  );
  const columnWidth = React.useCallback(
    (id: string, sizePx: number) => {
      const resized = view.preferences.sizing[id];
      if (resized) return `${resized}px`;
      const fitted = columnFit?.widths[id];
      if (fitted) return `${fitted}px`;
      return `${FIT_COLUMNS.find((column) => column.id === id)?.floor ?? sizePx}px`;
    },
    [columnFit, view.preferences.sizing],
  );

  return { columnVisibility, columnLabels, columnWidth, cookieBotCompact };
}
