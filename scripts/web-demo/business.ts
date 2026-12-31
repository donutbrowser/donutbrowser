import type { BrowserProfile, ProfileGroup, StoredProxy } from "@/types";
import { SHOPS as MESSAGE_SHOPS } from "./stage/shops";
import { words } from "./words";

/**
 * The invented shops of the demo: five profiles, each with its own route. The IP
 * addresses are from the ranges that are reserved for documentation.
 */
interface Route {
  country: string;
  city: string;
  ip: string;
  timezone: string;
  language: string;
}
const route = (
  country: string,
  city: string,
  ip: string,
  timezone: string,
  language: string,
): Route => ({ country, city, ip, timezone, language });

export const ROUTES: Record<string, Route> = {
  us: route("US", "New York", "203.0.113.24", "America/New_York", "en-US"),
  de: route("DE", "Berlin", "198.51.100.17", "Europe/Berlin", "de-DE"),
  jp: route("JP", "Osaka", "203.0.113.140", "Asia/Tokyo", "ja-JP"),
  gb: route("GB", "London", "198.51.100.71", "Europe/London", "en-GB"),
  fr: route("FR", "Paris", "192.0.2.86", "Europe/Paris", "fr-FR"),
  it: route("IT", "Milan", "192.0.2.133", "Europe/Rome", "it-IT"),
  se: route("SE", "Malmö", "198.51.100.203", "Europe/Stockholm", "sv-SE"),
  pl: route("PL", "Kraków", "203.0.113.58", "Europe/Warsaw", "pl-PL"),
  ca: route("CA", "Toronto", "192.0.2.204", "America/Toronto", "en-CA"),
  es: route("ES", "Madrid", "198.51.100.142", "Europe/Madrid", "es-ES"),
  au: route("AU", "Sydney", "203.0.113.211", "Australia/Sydney", "en-AU"),
  br: route("BR", "São Paulo", "192.0.2.47", "America/Sao_Paulo", "pt-BR"),
  nl: route("NL", "Utrecht", "198.51.100.95", "Europe/Amsterdam", "nl-NL"),
};

const now = Math.floor(Date.now() / 1000);
const DAY = 86_400;

export const proxies: StoredProxy[] = Object.entries(ROUTES).map(
  ([key, { country, city }]) => ({
    id: `px-${key}`,
    name: city,
    proxy_settings: {
      proxy_type: "socks5",
      host: `${key}.proxy.example`,
      port: 1080,
    },
    geo_country: country,
    geo_city: city,
  }),
);
export const routeOf = (proxyId?: string | null): Route | null =>
  ROUTES[proxyId?.slice(3) ?? ""] ?? null;

const ROWS: [
  name: string,
  route: string,
  os: "windows" | "macos" | "linux",
  group: keyof typeof words.groups,
  status: "active" | "warm" | "review",
][] = [
  ["Tidewear", "us", "windows", "shops", "active"],
  ["Nordlicht Home", "de", "macos", "shops", "active"],
  ["Osaka Craft", "jp", "linux", "shops", "active"],
  ["Kiln & Clay", "gb", "macos", "shops", "active"],
  ["Paper Fox", "fr", "windows", "shops", "active"],
];

export const newId = (): string => crypto.randomUUID();
/** What every profile of the demo has. */
export const profileBase = {
  browser: "wayfern",
  version: "146.0.7680.31",
  release_type: "stable",
  host_os: "macos",
  tags: [] as string[],
};
export const profiles: BrowserProfile[] = ROWS.map(
  ([name, key, os, group, status], n) => ({
    ...profileBase,
    id: newId(),
    name,
    proxy_id: `px-${key}`,
    group_id: `g-${group}`,
    status_id: `st-${status}`,
    wayfern_config: { os },
    created_at: now - DAY * (40 - n),
    last_launch: now - 3600 * (n + 2),
  }),
);

export const groups: (ProfileGroup & { sync_enabled: boolean })[] = [
  { id: "g-shops", name: words.groups.shops, sync_enabled: false },
];

/** What a website sees in a profile. A profile that the visitor makes takes the next one. */
export const orderOf = (profileId: string): number =>
  Math.max(
    0,
    profiles.findIndex((one) => one.id === profileId),
  );

export interface Shop {
  key: string;
  host: string;
  /** Orders of the last day. */
  fresh: number;
  /** Rows of its order page that the agent looks at. */
  late?: string;
  warning?: boolean;
  side: boolean;
}
/** The shops, in the order of the profiles. */
export const SHOPS: Shop[] = [
  {
    key: "tidewear",
    host: "seller.tidewear.example",
    fresh: 5,
    warning: true,
    side: true,
  },
  {
    key: "nordlicht",
    host: "admin.nordlicht.example",
    fresh: 4,
    side: false,
  },
  { key: "osaka", host: "manage.osakacraft.example", fresh: 1, side: true },
  { key: "kiln", host: "shop.kilnclay.example", fresh: 2, side: false },
  {
    key: "paperfox",
    host: "admin.paperfox.example",
    fresh: 6,
    late: "4471",
    side: true,
  },
];
/** Whose messages wait in the first three shops. */
export const MESSAGES = MESSAGE_SHOPS.map(({ host, messages }) => ({
  host,
  from: messages.map((message) => message.from),
}));

const shopIds = new Map(
  SHOPS.map((shop, n) => [profiles[n]?.id ?? "", shop] as const),
);
export const shopOf = (profileId: string): Shop | undefined =>
  shopIds.get(profileId);

const pages = import.meta.glob<string>("./shops/*.webp", {
  eager: true,
  query: "?url",
  import: "default",
});
/** The picture of a page of a shop. `hit` is the row the agent reads. */
export const shopPage = (key: string, view: string, hit?: number): string =>
  pages[`./shops/${key}-${view}${hit === undefined ? "" : `-${hit}`}.webp`] ??
  "";

/** The picture of the inbox of one of the first three shops after a step. */
export const inboxPage = (order: number, step: string, index: number) =>
  pages[`./shops/${MESSAGE_SHOPS[order]?.key}-inbox-${index}-${step}.webp`] ??
  "";
