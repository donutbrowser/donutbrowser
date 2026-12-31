import type { LegacyColumnDef as ColumnDef } from "@tanstack/react-table/legacy";
import { profileSystem } from "@/components/profile-list/row-runtime";
import type {
  BrowserProfile,
  ExtensionGroup,
  ProfileStatus,
  StoredProxy,
  VpnConfig,
} from "@/types";

/** The lists that turn the IDs of a profile into names. */
interface SortNames {
  storedProxies: StoredProxy[];
  vpnConfigs: VpnConfig[];
  extensionGroups: ExtensionGroup[];
  profileStatuses: ProfileStatus[];
}

const FIXED_COLUMNS = new Set(["select", "actions", "settings", "sync", "bot"]);

const nameMap = (items: { id: string; name: string }[]) =>
  new Map(items.map((item) => [item.id, item.name]));

/**
 * Gives each column the value it sorts by. The table and the grid sort with
 * the same columns, so an order looks the same in both.
 */
export function withSortValues(
  columns: ColumnDef<BrowserProfile>[],
  names: SortNames,
): ColumnDef<BrowserProfile>[] {
  const proxies = nameMap(names.storedProxies);
  const vpns = nameMap(names.vpnConfigs);
  const extensions = nameMap(names.extensionGroups);
  const statuses = nameMap(names.profileStatuses);
  const named = (map: Map<string, string>, id: string | null | undefined) =>
    (id && map.get(id)) || "";
  const text: Record<string, (row: BrowserProfile) => string> = {
    state: (row) => named(statuses, row.status_id),
    tags: (row) => (row.tags ?? []).join(", "),
    note: (row) => row.note ?? "",
    proxy: (row) => named(proxies, row.proxy_id) || named(vpns, row.vpn_id),
    system: (row) => profileSystem(row) ?? "",
    ext: (row) => named(extensions, row.extension_group_id),
    dns: (row) => row.dns_blocklist ?? "",
    profileId: (row) => row.id,
  };
  return columns.map((column) => {
    const id =
      column.id ?? ("accessorKey" in column ? String(column.accessorKey) : "");
    const fixed = FIXED_COLUMNS.has(id);
    return {
      ...column,
      id,
      enableResizing: !fixed && id !== "created_at",
      minSize: fixed ? column.size : 48,
      maxSize: 1600,
      ...(text[id]
        ? {
            accessorFn: text[id],
            enableSorting: true,
            sortFn: "alphanumeric" as const,
          }
        : id === "launched"
          ? {
              accessorFn: (row: BrowserProfile) => row.last_launch ?? 0,
              enableSorting: true,
              sortFn: "basic" as const,
            }
          : {}),
    };
  });
}
