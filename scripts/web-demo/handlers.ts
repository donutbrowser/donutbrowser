import type { BrowserProfile, StoredProxy } from "@/types";
import { version } from "../../package.json";
import { type Args, emit, type Handler } from "./bridge";
import {
  groups,
  newId,
  orderOf,
  profileBase,
  profiles,
  proxies,
  routeOf,
} from "./business";
import { closeWindow, openWindow } from "./windows";
import { language } from "./words";

/** Clients that the app finds on this computer; the first is connected. */
const CLIENTS = [
  ["claude-code", "Claude Code", "cli"],
  ["claude-desktop", "Claude Desktop", "desktop-app"],
  ["codex", "Codex", "cli"],
  ["cursor", "Cursor", "editor"],
  ["vscode", "VS Code", "editor"],
  ["windsurf", "Windsurf", "editor"],
  ["zed", "Zed", "editor"],
  ["gemini-cli", "Gemini CLI", "cli"],
].map(([id, display_name, category], n) => ({
  id,
  display_name,
  category,
  connected: n === 0,
  detected: true,
}));

const remote = {
  enabled: false,
  connected: false,
  instanceId: "demo",
  lastError: null,
};
const switchRemote = (on: boolean) => {
  remote.enabled = on;
  remote.connected = on;
  return { ...remote };
};

/** One profile is open already, so that its tile shows a live picture. */
const OPEN_AT_START = [4];
export const running = new Set<string>(
  profiles.filter((_, n) => OPEN_AT_START.includes(n)).map(({ id }) => id),
);
const changed = () => {
  emit("profiles-changed", null);
};
const profileOf = (id: unknown) => profiles.find((one) => one.id === id);

function remove<T extends { id: string }>(list: T[], ids: unknown[]): void {
  list.splice(0, list.length, ...list.filter((one) => !ids.includes(one.id)));
}

function add(name: string, more: Partial<BrowserProfile>): BrowserProfile {
  const profile: BrowserProfile = {
    ...profileBase,
    id: newId(),
    name,
    created_at: Math.floor(Date.now() / 1000),
    ...more,
  };
  profiles.unshift(profile);
  changed();
  return { ...profile };
}

/** `update_profile_x({ profileId, someField })` sets `some_field`. */
function patch(args: Args, names: Record<string, string> = {}) {
  const profile = profileOf(args.profileId);
  if (!profile) return null;
  for (const [key, value] of Object.entries(args)) {
    if (key === "profileId") continue;
    const field =
      names[key] ?? key.replace(/[A-Z]/g, (c) => `_${c.toLowerCase()}`);
    Object.assign(profile, { [field]: value });
  }
  changed();
  return { ...profile };
}

function stopProfile(id: string): void {
  running.delete(id);
  closeWindow(id);
  changed();
  emit("profile-running-changed", { id, is_running: false });
}

const checkOf = (proxyId: unknown) => {
  const route = routeOf(String(proxyId));
  if (!route) return null;
  return {
    ip: route.ip,
    city: route.city,
    country: route.country,
    country_code: route.country,
    timestamp: Math.floor(Date.now() / 1000) - 120,
    is_valid: true,
    isp: "Residential ISP",
    timezone: route.timezone,
    udp: "yes",
    latency_ms: 138,
  };
};
const wait = (ms: number) =>
  new Promise((resolve) => {
    window.setTimeout(resolve, ms);
  });

/** How the visitor sees the profiles. */
const LARGEST = 320;
/** Three tiles stand in a row at each width of the frame: the rail and the gaps take the rest. */
const third = Math.floor((innerWidth - 104) / 3) - 2;
const view = {
  view: "grid",
  tileSize: Math.min(LARGEST, third),
  undecided: false,
};

export const appHandlers: Record<string, Handler> = {
  get_system_language: () => language,
  get_system_info: () => ({
    os: "macos",
    os_version: "26.0",
    arch: "aarch64",
    app_version: version,
    portable: false,
  }),
  // The website has the tips, and their recordings are not in this build.
  get_tips_state: () => ({
    auto_show: false,
    seen: [],
    used: [],
    inline: null,
    last_auto_shown_at: null,
    next_auto_show_at: null,
  }),
  get_profiles_view: () => ({ ...view }),
  set_profiles_view: (args) => {
    view.view = String(args.view);
  },
  set_profiles_tile_size: ({ size }) => {
    view.tileSize = Number(size);
  },
  get_table_preferences: () => ({
    sizing: {},
    sorting: [],
    density: "comfortable",
    visibility: {
      launched: false,
      note: false,
      tags: false,
      ext: false,
      dns: false,
      bot: false,
      agent: false,
      profileId: false,
    },
  }),
  // Every profile of the demo has its group.
  suggest_groups: () => [],
  get_word_table: async () => {
    const { default: url } = await import(
      "../../templates/search/table.bin?url"
    );
    return (await fetch(url)).arrayBuffer();
  },
  list_browser_profiles: () =>
    profiles.map((profile) =>
      running.has(profile.id) ? { ...profile, process_id: 41_000 } : profile,
    ),
  check_browser_status: ({ profile }) =>
    running.has((profile as BrowserProfile).id),
  launch_browser_profile: async ({ profile }) => {
    const found = profileOf((profile as BrowserProfile).id);
    if (!found) return profile;
    await wait(500);
    running.add(found.id);
    found.last_launch = Math.floor(Date.now() / 1000);
    changed();
    emit("profile-running-changed", { id: found.id, is_running: true });
    openWindow(found, orderOf(found.id), () => {
      stopProfile(found.id);
    });
    return { ...found, process_id: 41_000 };
  },
  kill_browser_profile: ({ profile }) => {
    stopProfile((profile as BrowserProfile).id);
  },
  get_all_traffic_snapshots: () => {
    const now = Math.floor(Date.now() / 1000);
    return [...running].map((id, order) => {
      const recent = Array.from({ length: 60 }, (_, n) => {
        const at = now - 59 + n;
        const x = at * 0.37 + order * 11;
        const wave = Math.sin(x) * 0.5 + Math.sin(x * 0.31) * 0.8 + 1.2;
        const received = Math.round(Math.max(0, wave) * 180_000);
        return {
          timestamp: at,
          bytes_sent: Math.round(received * 0.12),
          bytes_received: received,
        };
      });
      const last = recent[recent.length - 1];
      return {
        profile_id: id,
        session_start: now - 900,
        last_update: now,
        total_bytes_sent: 18_400_000,
        total_bytes_received: 214_000_000,
        total_requests: 4210,
        current_bytes_sent: last?.bytes_sent ?? 0,
        current_bytes_received: last?.bytes_received ?? 0,
        recent_bandwidth: recent,
      };
    });
  },
  show_profile_window: ({ profileId }) => {
    const found = profileOf(profileId);
    if (found) {
      openWindow(found, orderOf(found.id), () => {
        stopProfile(found.id);
      });
    }
  },
  create_browser_profile_new: (args) =>
    add(String(args.name), {
      proxy_id: (args.proxyId as string | null) ?? undefined,
      group_id: (args.groupId as string | null) ?? undefined,
      wayfern_config: args.wayfernConfig as BrowserProfile["wayfern_config"],
    }),
  bulk_create_profiles: async ({ count, name, settings }) => {
    const chosen = (settings ?? {}) as Record<string, unknown>;
    const routes = (chosen.proxy_ids as string[] | undefined) ?? [];
    const created: BrowserProfile[] = [];
    const total = Number(count);
    for (let n = 0; n < total; n += 1) {
      created.push(
        add(total > 1 ? `${name} ${n + 1}` : String(name), {
          proxy_id:
            routes[n % (routes.length || 1)] ??
            (chosen.proxy_id as string | undefined),
          group_id: chosen.group_id as string | undefined,
          wayfern_config:
            chosen.wayfern_config as BrowserProfile["wayfern_config"],
        }),
      );
      emit("profiles-bulk-create-progress", { done: n + 1, total });
      await wait(80);
    }
    return { created, error: null, cancelled: false };
  },
  clone_profile: ({ profileId, name }) => {
    const source = profileOf(profileId);
    if (!source) return null;
    const { id: _, ...rest } = source;
    return add(String(name ?? `${source.name} 2`), rest);
  },
  rename_profile: ({ profileId, newName }) =>
    patch({ profileId, name: newName }),
  delete_profile: ({ profileId }) => {
    closeWindow(String(profileId));
    remove(profiles, [profileId]);
    changed();
  },
  delete_selected_profiles: ({ profileIds }) => {
    remove(profiles, profileIds as string[]);
    changed();
  },
  assign_profiles_to_group: ({ profileIds, groupId }) => {
    for (const id of profileIds as string[]) {
      patch({ profileId: id, groupId: groupId ?? undefined });
    }
    emit("groups-changed", null);
  },
  set_profiles_status: ({ profileIds, statusId }) => {
    for (const id of profileIds as string[]) {
      patch({ profileId: id, statusId });
    }
  },
  bulk_update_profiles: ({ profileIds, patch: change }) => {
    const {
      tags_add = [],
      tags_remove = [],
      ...fields
    } = change as { tags_add?: string[]; tags_remove?: string[] };
    for (const id of profileIds as string[]) {
      const tags = new Set([...(profileOf(id)?.tags ?? []), ...tags_add]);
      for (const tag of tags_remove) tags.delete(tag);
      patch({ profileId: id, ...fields, tags: [...tags] });
    }
    return (profileIds as string[]).length;
  },
  update_profile_proxy: ({ profileId, proxyId }) =>
    patch({ profileId, proxyId, vpnId: null }),
  update_profile_vpn: ({ profileId, vpnId }) =>
    patch({ profileId, vpnId, proxyId: null }),
  update_wayfern_config: ({ profileId, config }) =>
    patch({ profileId, wayfernConfig: config }),
  update_profile_proxy_bypass_rules: (args) =>
    patch(args, { rules: "proxy_bypass_rules" }),
  update_profile_tags: patch,
  update_profile_note: patch,
  update_profile_dns_blocklist: patch,
  update_profile_dns_server: patch,
  update_profile_start_urls: patch,
  update_profile_window_color: patch,
  update_profile_clear_on_close: patch,
  update_profile_launch_hook: patch,
  set_profile_save_downloads: ({ profileId, save, folder }) =>
    patch({ profileId, saveDownloads: save ? { folder } : null }),
  get_profile_persona: () => [],

  get_mcp_remote_status: () => ({ ...remote }),
  start_mcp_remote_bridge: () => switchRemote(true),
  stop_mcp_remote_bridge: () => switchRemote(false),
  get_web_tasks: () => ({ ready: true, browsers: [] }),
  get_mcp_access: () => ({ asks: true, allowed: [], waiting: [] }),
  list_foreign_plans: () => [],
  get_local_api_request: () => null,

  list_mcp_agents: () => CLIENTS.map((client) => ({ ...client })),
  add_mcp_to_agent: ({ agentId }) => {
    const client = CLIENTS.find((one) => one.id === agentId);
    if (client) client.connected = true;
  },
  remove_mcp_from_agent: ({ agentId }) => {
    const client = CLIENTS.find((one) => one.id === agentId);
    if (client) client.connected = false;
  },

  get_groups_with_profile_counts: () =>
    groups.map((group) => ({
      ...group,
      count: profiles.filter((one) => one.group_id === group.id).length,
    })),
  get_profile_groups: () => [...groups],
  get_groups: () => [...groups],
  create_profile_group: ({ name }) => {
    const group = { id: newId(), name: String(name), sync_enabled: false };
    groups.push(group);
    emit("groups-changed", null);
    return { ...group };
  },
  update_profile_group: ({ groupId, name }) => {
    const group = groups.find((one) => one.id === groupId);
    if (group) group.name = String(name);
    emit("groups-changed", null);
    return { ...group };
  },

  get_stored_proxies: () => [...proxies],
  get_cached_proxy_check: ({ proxyId }) => checkOf(proxyId),
  check_proxy_validity: async ({ proxyId }) => {
    await wait(700);
    const check = checkOf(proxyId);
    return check
      ? { ...check, timestamp: Math.floor(Date.now() / 1000) }
      : new Error(JSON.stringify({ code: "PROXY_NOT_WORKING" }));
  },
  create_stored_proxy: ({ name, proxySettings }) => {
    const proxy: StoredProxy = {
      id: newId(),
      name: String(name),
      proxy_settings: proxySettings as StoredProxy["proxy_settings"],
    };
    proxies.unshift(proxy);
    emit("stored-proxies-changed", null);
    return proxy;
  },
  update_stored_proxy: ({ proxyId, name, proxySettings }) => {
    const proxy = proxies.find((one) => one.id === proxyId);
    if (proxy) {
      proxy.name = String(name ?? proxy.name);
      proxy.proxy_settings =
        (proxySettings as StoredProxy["proxy_settings"]) ??
        proxy.proxy_settings;
    }
    emit("stored-proxies-changed", null);
    return proxy ?? null;
  },
  trash_entity: ({ kind, id }) => {
    trash(kind, [id]);
    return { trashed: true };
  },
  trash_entities: ({ kind, ids }) => {
    trash(kind, ids as string[]);
    return { trashed: true, removed: ids, failed: [] };
  },
};

function trash(kind: unknown, ids: unknown[]): void {
  if (kind === "proxy") {
    remove(proxies, ids);
    emit("stored-proxies-changed", null);
  }
  if (kind === "group") {
    remove(groups, ids);
    emit("groups-changed", null);
  }
}
