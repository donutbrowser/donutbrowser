/**
 * The windows of the app for the docs pages, with invented data for what the
 * web demo has no data for.
 */
import { uid } from "./guides-uid.mjs";

const MINUTE = 60_000;
const HOUR = 60 * MINUTE;
const DAY = 24 * HOUR;
const ago = (ms) => Date.now() - ms;
const iso = (ms) => new Date(ms).toISOString();
const seconds = (ms) => Math.floor(ms / 1000);
/** The next full hour `hours` from the start of today. */
const today = (hours) => {
  const day = new Date();
  day.setHours(0, 0, 0, 0);
  return day.getTime() + hours * HOUR;
};

const dialog = (page) => page.getByRole("dialog").last();
const tile = (page, n) => page.locator("[data-slot=profile-tile]").nth(n);
const rail = (page, name) =>
  page.locator(`[data-tip-anchor="rail-${name}"]`).click();
const tab = (page, name) => page.getByRole("tab", { name }).first().click();
const button = (page, name) =>
  page.getByRole("button", { name, exact: true }).first().click();
const details = async (page, section, n = 0) => {
  await tile(page, n).click({ button: "right" });
  await page.getByRole("menuitem", { name: "Open details" }).click();
  if (section) {
    await page
      .locator(`[data-slot=profile-info-section][data-section=${section}]`)
      .click();
  }
};
const account = async (page, name) => {
  await rail(page, "account");
  if (name) await tab(page, name);
};
const agents = async (page, view) => {
  await rail(page, "agent");
  await page.locator("[data-slot=agent-settings-open]").click();
  await page.locator("[data-settings-tab=console]").click();
  if (view) await page.locator(`[data-testid=agent-tab-${view}]`).click();
};

const ENTITLEMENTS = {
  active: true,
  browserAutomation: true,
  crossOsFingerprints: true,
  cloudBackup: true,
  teamCollaboration: true,
  cookieBot: true,
  remoteInteractive: true,
  remoteControl: true,
  agent: true,
  scheduledAutomation: true,
  profileLimit: 0,
  requestsPerHour: 5000,
  remoteBrowserHours: 10,
};
const TEAM_USER = {
  user: {
    id: "u-1",
    email: "alex@example.com",
    plan: "team",
    planPeriod: "monthly",
    subscriptionStatus: "active",
    profileLimit: 0,
    cloudProfilesUsed: 7,
    proxyBandwidthLimitMb: 0,
    proxyBandwidthUsedMb: 0,
    proxyBandwidthExtraMb: 0,
    deviceOrdinal: 1,
    deviceCount: 1,
    isPrimaryDevice: true,
    teamId: "team-1",
    teamName: "Example team",
    teamRole: "owner",
    effectivePlan: "team",
    entitlements: ENTITLEMENTS,
  },
  logged_in_at: iso(ago(90 * DAY)),
};
const SYNCED = {
  0: { sync_mode: "Regular", last_sync: seconds(ago(8 * MINUTE)) },
  1: { sync_mode: "Regular", last_sync: seconds(ago(3 * HOUR)) },
  2: { sync_mode: "Regular", last_sync: seconds(ago(20 * MINUTE)) },
  3: { sync_mode: "Regular", last_sync: seconds(ago(DAY)) },
};

const botSchedule = (n, name, zone, minute, length, more = {}) => ({
  profile_id: uid("c", n),
  profile_name: name,
  platform: "windows",
  enabled: true,
  run_at_minute: minute,
  days_mask: 127,
  slots: [{ days_mask: 127, run_at_minute: minute }],
  timezone: zone,
  preset: null,
  template_id: "shopping",
  max_minutes: length,
  sites: [],
  jitter_seconds: 600,
  sync_enabled: true,
  encrypted_sync: false,
  has_proxy: true,
  touch_fingerprint: false,
  sticky_exit: true,
  blocked_by: null,
  next_run_at: iso(today(24 + minute / 60)),
  last_run_at: iso(today(minute / 60 - 24)),
  owner_user_id: "u-demo",
  owner_email: "you@example.com",
  ...more,
});
const botRun = (id, n, name, hours, length, status, more = {}) => ({
  id: `run-${id}`,
  profile_id: uid("c", n),
  profile_name: name,
  user_id: "u-demo",
  email: "you@example.com",
  trigger: "schedule",
  status,
  scheduled_for: iso(ago(hours * HOUR)),
  started_at: iso(ago(hours * HOUR)),
  ended_at: iso(ago(hours * HOUR) + length * MINUTE),
  max_minutes: length,
  chunks_total: 1,
  chunk_index: 0,
  sites_total: 24,
  sites_visited: status === "partial" ? 19 : 24,
  sites_failed: status === "partial" ? 5 : 0,
  consent_dismissed: 11,
  billed_seconds: length * 60,
  outcome_code: null,
  brought: {
    cookies_gained: 60 + ((id * 17) % 50),
    pages_read: 90 + ((id * 23) % 60),
    sites_new: 3,
    seconds_in_session: length * 60,
  },
  ...more,
});
const BOT_NAMES = ["Tidewear", "Nordlicht Home", "Osaka Craft", "Kiln & Clay"];
const BOT = {
  get_cookie_bot_schedules: {
    schedules: [
      botSchedule(0, "Tidewear", "America/New_York", 125, 60),
      botSchedule(1, "Nordlicht Home", "Europe/Berlin", 190, 20),
      botSchedule(3, "Kiln & Clay", "Europe/Berlin", 200, 60),
      botSchedule(2, "Osaka Craft", "Asia/Tokyo", 95, 180, {
        warmup: { days: 14, day: 5, ends_on: null, state: "active" },
      }),
    ],
  },
  get_cookie_bot_runs: {
    runs: Array.from({ length: 56 }, (_, n) =>
      botRun(
        n,
        n % 4,
        BOT_NAMES[n % 4],
        20 + Math.floor(n / 4) * 24 + (n % 4) * 2,
        [60, 20, 180, 60][n % 4],
        n === 5 ? "partial" : "succeeded",
      ),
    ),
    next_before: null,
  },
  get_cookie_bot_progress: {
    weeks: Array.from({ length: 6 }, (_, n) => ({
      week: iso(ago((5 - n) * 7 * DAY)).slice(0, 10),
      visits: 20 + n * 2,
      minutes: 1100 + n * 90,
      cookies_gained: 900 + n * 140,
      pages_read: 1900 + n * 160,
      sites_new: 30 - n * 3,
      cookies: null,
    })),
  },
  get_cookie_bot_presets: {
    presets: [],
    default_preset: null,
    templates: [
      { id: "shopping", site_count: 40, name: "Shopping", description: null },
      { id: "news", site_count: 35, name: "News", description: null },
    ],
    limits: { min_minutes: 10, max_minutes: 480, max_sites: 200 },
    lengths: [
      ["short", 20],
      ["standard", 60],
      ["long", 180],
      ["night", 480],
    ].map(([id, minutes]) => ({ id, minutes, credits: minutes / 2 })),
    warmups: [7, 14, 30],
  },
  // An hour each day of a month, at 30 credits an hour.
  estimate_cookie_bot: {
    credits_per_visit: 30,
    visits_per_month: 30,
    credits_per_month: 900,
  },
  get_remote_hours_quota: {
    granted_hours: 0,
    remaining_hours: 0,
    used_hours: 0,
    seats: 1,
    per_seat_hours: 0,
    members: [],
  },
};

const session = {
  session_id: "s-1",
  client_name: "claude-code",
  client_version: "2.4.0",
  connected_at: ago(25 * MINUTE),
  last_seen_at: ago(4000),
  calls: 86,
  errors: 1,
  ended: false,
  may_approve: false,
  status: {
    message: "Checking orders",
    done: 2,
    total: 3,
    profile_id: uid("c", 0),
    updated_at: ago(6000),
  },
};
const thread = (id, kind, at, text, more = {}) => ({
  id,
  at: ago(at),
  kind,
  session_id: "s-1",
  text,
  profile_id: null,
  choices: [],
  state: "none",
  answer: null,
  answered_at: null,
  delivered_to: [],
  done: null,
  total: null,
  feedback: null,
  ...more,
});
const CONSOLE = {
  get_agent_console: {
    sessions: [session],
    activity: [
      ["get_human_updates", null, null, 40],
      ["run_profile", 0, null, 2100],
      ["navigate", 0, "seller.tidewear.example", 1240],
      ["perceive_page", 0, null, 310],
      ["click_by_index", 0, null, 180],
      ["get_page_content", 0, null, 220],
      ["ask_human", 0, null, 60],
      ["run_profile", 1, null, 1980],
      ["navigate", 1, "admin.nordlicht.example", 1420],
      ["click_locator", 1, null, 5010, "LOCATOR_NOT_FOUND"],
      ["perceive_page", 1, null, 290],
      ["type_by_index", 1, "18", 640],
      ["report_progress", null, null, 30],
    ].map(([tool, n, detail, ms, error], at) => ({
      id: at + 1,
      at: ago((14 - at) * 21_000),
      session_id: "s-1",
      tool,
      profile_id: n === null ? null : uid("c", n),
      profile_count: null,
      ok: !error,
      error_code: error ?? null,
      duration_ms: ms,
      detail,
    })),
    thread: [
      thread(1, "joined", 25 * MINUTE, ""),
      thread(2, "progress", 6 * MINUTE, "Checking orders", {
        done: 1,
        total: 3,
        profile_id: uid("c", 0),
      }),
      thread(3, "note", 5 * MINUTE, "Skip orders that are paid by invoice.", {
        state: "delivered",
        delivered_to: ["s-1"],
      }),
      thread(
        4,
        "question",
        2 * MINUTE,
        "Two orders go to the same address. Shall I combine them?",
        {
          profile_id: uid("c", 0),
          choices: ["Combine", "Ship separately"],
          state: "open",
        },
      ),
      thread(5, "help", MINUTE, "The shop asks for a code from an SMS.", {
        profile_id: uid("c", 1),
        state: "open",
      }),
    ],
    holds: [],
    paused: null,
    quota: { limit: 6000, used: 86, resets_in_secs: 1900 },
  },
  get_mcp_remote_status: {
    enabled: true,
    connected: true,
    instanceId: "demo",
    lastError: null,
  },
  get_mcp_remote_credential: { present: true, tokenPrefix: "dmk_7Qx2" },
  get_remote_control_entitlement: true,
  get_recipe_recording: { profile_id: null, steps: [], recording: false },
};
const step = (type, more) => ({ type, ...more });
/** The same without an open question, which would stand above every page. */
const QUIET = {
  ...CONSOLE,
  get_agent_console: { ...CONSOLE.get_agent_console, thread: [] },
};
const RECIPES = [
  ["r-1", "Check new orders", 4],
  ["r-2", "Read new reviews", 5],
  ["r-3", "Export the sales", 6],
].map(([id, name, count]) => ({
  id,
  name,
  steps: [
    step("navigate", { url: "https://seller.tidewear.example/orders" }),
    ...Array.from({ length: count - 1 }, () =>
      step("click", { locator: { role: "button", name: "Next" } }),
    ),
  ],
  createdAt: iso(ago(12 * DAY)),
  updatedAt: iso(ago(2 * DAY)),
}));
const schedule = (id, name, recipeId, more) => ({
  id,
  name,
  enabled: true,
  target: "desktop",
  recipeId,
  profileIds: [uid("c", 0), uid("c", 1)],
  groupId: null,
  cadence: "weekly",
  daysMask: 31,
  runAtMinute: 480,
  timezone: "Europe/Berlin",
  runOnceAt: null,
  intervalMinutes: null,
  nextRunAt: iso(today(32)),
  lastRunAt: iso(today(8 - 24)),
  notifyEmail: true,
  webhookUrl: null,
  webhookSecret: null,
  ...more,
});

const member = (userId, email, role, groupAccess = null) => ({
  userId,
  email,
  role,
  groupAccess,
  rules: [],
});
const MEMBERS = [
  member("u-1", "alex@example.com", "owner"),
  member("u-2", "maria@example.com", "admin"),
  member("u-3", "sam@example.com", "member", ["g-Shops", "g-Research"]),
  member("u-4", "jordan@example.com", "launcher", ["g-Shops"]),
];
const line = (id, minutes, who, kind, action, target, detail = null) => ({
  id,
  at: iso(ago(minutes * MINUTE)),
  actor: { userId: MEMBERS[who].userId, email: MEMBERS[who].email, kind },
  action,
  target,
  detail,
  source: "client",
});
const profileTarget = (n, name) => ({ type: "profile", id: uid("c", n), name });

const DEVICE = {
  userAgent:
    "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/146.0.0.0 Safari/537.36",
  platform: "Win32",
  platformVersion: "19.0.0",
  brand: "Chromium",
  brandVersion: "146",
  hardwareConcurrency: 12,
  maxTouchPoints: 0,
  deviceMemory: 16,
  screenWidth: 1920,
  screenHeight: 1080,
  screenAvailWidth: 1920,
  screenAvailHeight: 1032,
  screenColorDepth: 24,
  screenPixelDepth: 24,
  devicePixelRatio: 1,
  windowOuterWidth: 1536,
  windowOuterHeight: 864,
  windowInnerWidth: 1536,
  windowInnerHeight: 730,
  screenX: 0,
  screenY: 0,
  language: "en-US",
  languages: ["en-US", "en"],
  timezone: "America/New_York",
  timezoneOffset: 300,
  latitude: 40.71,
  longitude: -74.01,
  accuracy: 1000,
  webglVendor: "Google Inc. (NVIDIA)",
  webglRenderer:
    "ANGLE (NVIDIA, NVIDIA GeForce RTX 4060 Direct3D11 vs_5_0 ps_5_0, D3D11)",
  audioSampleRate: 48000,
};
const fingerprint = {
  facts: {
    0: {
      wayfern_config: { os: "windows", fingerprint: JSON.stringify(DEVICE) },
    },
  },
  mocks: { get_profile_fingerprint: JSON.stringify(DEVICE) },
};
/** Brings a text of the open page near the top of its scroll area. */
const scrollTo = (page, text) =>
  page
    .getByText(text, { exact: true })
    .first()
    .evaluate((element) => {
      element.scrollIntoView({ block: "start" });
    });

const trafficNow = seconds(Date.now());
const extension = (id, name, version, more = {}) => ({
  id,
  name,
  file_name: `${id}.crx`,
  file_type: "crx",
  browser_compatibility: ["chromium"],
  created_at: seconds(ago(30 * DAY)),
  updated_at: seconds(ago(9 * DAY)),
  source_kind: "archive",
  version,
  sync_enabled: true,
  ...more,
});
const EXTENSIONS = {
  list_extensions: [
    extension("ext-1", "Coupon finder", "4.2.0"),
    extension("ext-2", "Ad filter", "2026.11.3"),
    extension("ext-3", "Order helper", "1.8.1"),
    extension("ext-4", "Dark pages", "4.9.110", { sync_enabled: false }),
  ],
  list_extension_groups: [
    {
      id: "eg-1",
      name: "Shop tools",
      extension_ids: ["ext-1", "ext-2", "ext-3"],
      created_at: seconds(ago(30 * DAY)),
      updated_at: seconds(ago(9 * DAY)),
    },
  ],
};

export const DOCS = {
  "create-profile": {
    height: 460,
    shows: dialog,
    async open(page) {
      await button(page, "New");
      await page.getByRole("textbox").first().fill("Olive Row");
    },
  },
  "create-profile-advanced": {
    height: 900,
    shows: dialog,
    async open(page) {
      await button(page, "New");
      await page.getByRole("textbox").first().fill("Olive Row");
      await dialog(page).getByText("Advanced options").click();
    },
  },
  "group-management": {
    height: 460,
    open: (page) => rail(page, "groups"),
  },
  "profile-info": { height: 680, open: (page) => details(page) },
  "profile-network": {
    height: 640,
    open: (page) => details(page, "network"),
  },
  "profile-security": {
    height: 620,
    open: (page) => details(page, "security"),
  },
  "two-factor-codes": {
    height: 620,
    mocks: {
      list_profile_totp: [
        {
          id: "totp-1",
          label: "seller@example.com",
          issuer: "Example Market",
          account: "seller@example.com",
          digits: 6,
          period: 30,
        },
      ],
      get_profile_totp_codes: [
        {
          id: "totp-1",
          code: "482913",
          valid_until: trafficNow + 32,
          period: 30,
        },
      ],
    },
    async open(page) {
      await details(page, "security");
      await scrollTo(page, "2FA codes");
    },
  },
  "cookie-management": {
    height: 640,
    facts: SYNCED,
    open: (page) => details(page, "data"),
  },
  "cookie-import": {
    height: 720,
    shows: dialog,
    facts: SYNCED,
    mocks: {
      analyze_pasted_cookies: {
        format: "json",
        cookies: [
          ["session_id", ".market.example", true],
          ["cart", ".market.example", false],
          ["locale", "www.market.example", false],
        ].map(([name, domain, isHttpOnly]) => ({
          name,
          domain,
          path: "/",
          expires: seconds(Date.now() + 30 * DAY),
          isSecure: true,
          isHttpOnly,
          sameSite: 1,
        })),
        issues: [],
        siteRequired: false,
        expiredCount: 0,
        replaceDeleteCount: 4,
        clearsOnClose: false,
        blockedBy: null,
      },
    },
    async open(page) {
      await details(page, "data");
      await button(page, "Import");
      await dialog(page)
        .getByRole("textbox")
        .first()
        .fill(
          '[{"domain": ".market.example", "name": "session_id", "value": "..."}]',
        );
    },
  },
  "profile-sync": {
    height: 640,
    async open(page) {
      await details(page, "data");
      await scrollTo(page, "Sync mode");
      await page
        .getByRole("combobox")
        .filter({ hasText: /Disabled|sync/i })
        .first()
        .click();
    },
  },
  "restore-points": {
    height: 640,
    facts: SYNCED,
    mocks: {
      list_restore_points: [
        ["auto", 5 * HOUR, 148_200_000],
        ["manual", 2 * DAY, 146_900_000],
        ["auto", DAY + 5 * HOUR, 147_600_000],
        ["auto", 2 * DAY + 5 * HOUR, 145_100_000],
      ].map(([kind, before, bytes], n) => ({
        id: `point-${n}`,
        createdAt: iso(ago(before)),
        kind,
        files: 1840 - n * 12,
        bytes,
      })),
    },
    async open(page) {
      await details(page, "data");
      await scrollTo(page, "Restore points");
    },
  },
  "fingerprint-config": {
    ...fingerprint,
    height: 700,
    open: (page) => details(page, "fingerprint"),
  },
  "fingerprint-device": {
    ...fingerprint,
    height: 700,
    async open(page) {
      await details(page, "fingerprint");
      await page.getByText("User agent & platform").first().waitFor();
      await scrollTo(page, "User agent & platform");
    },
  },
  "fingerprint-webgl": {
    ...fingerprint,
    height: 700,
    async open(page) {
      await details(page, "fingerprint");
      await scrollTo(page, "WebGL properties");
    },
  },
  "traffic-details": {
    height: 720,
    shows: dialog,
    windows: ["tidewear"],
    mocks: {
      get_traffic_stats_for_period: {
        profile_id: uid("c", 0),
        session_start: trafficNow - 900,
        last_update: trafficNow,
        total_bytes_sent: 18_400_000,
        total_bytes_received: 214_000_000,
        total_requests: 4210,
        period_bytes_sent: 3_800_000,
        period_bytes_received: 75_900_000,
        period_requests: 1620,
        bandwidth_history: Array.from({ length: 300 }, (_, n) => {
          const wave =
            Math.max(0, Math.sin(n * 0.09) + Math.sin(n * 0.031) + 0.7) *
            180_000;
          return {
            timestamp: trafficNow - 300 + n,
            bytes_sent: Math.round(wave * 0.12),
            bytes_received: Math.round(wave),
          };
        }),
        domains: {},
        unique_ips: [],
      },
    },
    async open(page) {
      await tile(page, 0).click({ button: "right" });
      await page.getByRole("menuitem", { name: "Traffic details" }).click();
    },
  },
  "profile-password": {
    height: 520,
    shows: dialog,
    facts: { 0: { password_protected: true } },
    mocks: { is_profile_locked: true },
    async open(page) {
      await tile(page, 0)
        .locator("[data-slot=tile-launch]")
        .dispatchEvent("click");
    },
  },
  trash: {
    height: 480,
    mocks: {
      list_trashed_profiles: [
        ["Old storefront", 2, 184_000_000],
        ["Test checkout", 6, 92_000_000],
      ].map(([name, days, size], n) => ({
        id: uid("e", n),
        name,
        browser: "wayfern",
        version: "146.0.7680.31",
        deleted_at: seconds(ago(days * DAY)),
        expires_at: seconds(ago((days - 30) * DAY)),
        size_bytes: size,
        group_id: "g-Shops",
        password_protected: false,
        sync_enabled: n === 0,
      })),
      list_trashed_entities: [
        {
          kind: "proxy",
          id: "px-old",
          name: "Lisbon",
          deleted_at: seconds(ago(4 * DAY)),
          expires_at: seconds(ago(-26 * DAY)),
          size_bytes: 400,
          sync_enabled: false,
          detail: "SOCKS5",
        },
      ],
    },
    open: (page) => page.keyboard.press("Meta+Shift+t"),
  },
  "extension-management": {
    height: 480,
    facts: {
      0: { extension_group_id: "eg-1" },
      1: { extension_group_id: "eg-1" },
    },
    mocks: EXTENSIONS,
    open: (page) => rail(page, "extensions"),
  },
  "import-profile": {
    height: 560,
    async open(page) {
      await page.keyboard.press("Meta+o");
    },
  },
  "proxy-management": {
    height: 560,
    open: (page) => rail(page, "proxies"),
  },
  "vpn-list": {
    height: 400,
    mocks: {
      list_vpn_configs: [
        ["Amsterdam WG", 21],
        ["Frankfurt WG", 40],
      ].map(([name, days], n) => ({
        id: `vpn-${n}`,
        name,
        vpn_type: "WireGuard",
        config_data: "",
        created_at: seconds(ago(days * DAY)),
        last_used: seconds(ago(5 * HOUR)),
        sync_enabled: n === 1,
      })),
    },
    async open(page) {
      await rail(page, "proxies");
      await tab(page, /VPNs/);
    },
  },
  "dns-blocklist": {
    height: 620,
    shows: dialog,
    mocks: {
      get_dns_blocklist_cache_status: [
        "light",
        "normal",
        "pro",
        "pro_plus",
        "ultimate",
        "analytics",
      ].map((level, n) => ({
        level,
        display_name: [
          "Light",
          "Normal",
          "Pro",
          "Pro++",
          "Ultimate",
          "Analytics",
        ][n],
        entry_count: 0,
        file_size_bytes: 0,
        last_updated: null,
        is_fresh: false,
        is_cached: false,
      })),
      get_custom_dns_config: {
        sources: [],
        block_domains: [],
        allow_domains: [],
        allowlist_mode: false,
        updated_at: null,
      },
    },
    async open(page) {
      await rail(page, "settings");
      await page
        .locator("[data-slot=settings-nav-item][data-section=network]")
        .click();
      await button(page, "Manage");
    },
  },
  integrations: {
    height: 600,
    async open(page) {
      await rail(page, "integrations");
      await page.getByRole("switch").first().click();
    },
  },
  "integrations-mcp": {
    height: 860,
    mocks: {
      ...QUIET,
      get_mcp_access: {
        asks: true,
        waiting: [],
        allowed: [
          {
            id: "k-1",
            name: "OpenClaw on the server",
            prefix: "dmk_4Lw81kd2",
            at: ago(9 * DAY),
            usedAt: ago(4 * MINUTE),
          },
        ],
      },
    },
    async open(page) {
      await rail(page, "integrations");
      await tab(page, /Remote MCP/);
    },
  },
  "agent-page": {
    pane: "[data-slot=agent-settings]",
    height: 720,
    mocks: CONSOLE,
    open: (page) => agents(page),
  },
  "agent-activity": {
    pane: "[data-slot=agent-settings]",
    height: 640,
    mocks: QUIET,
    open: (page) => agents(page, "activity"),
  },
  "agent-recipes": {
    pane: "[data-slot=agent-settings]",
    height: 560,
    mocks: { ...QUIET, get_agent_recipes: RECIPES, list_agent_schedules: [] },
    open: (page) => agents(page, "recipes"),
  },
  "agent-schedules": {
    pane: "[data-slot=agent-settings]",
    height: 600,
    mocks: {
      ...QUIET,
      get_agent_recipes: RECIPES,
      list_agent_schedules: [
        schedule("s-1", "Orders at 8", "r-1", {}),
        schedule("s-2", "Reviews", "r-2", {
          cadence: "interval",
          intervalMinutes: 360,
          target: "fleet",
          profileIds: [uid("c", 2)],
        }),
        schedule("s-3", "Sales on Friday", "r-3", {
          daysMask: 16,
          runAtMinute: 1020,
          enabled: false,
          nextRunAt: null,
        }),
      ],
    },
    open: (page) => agents(page, "schedules"),
  },
  "cookie-bot": {
    height: 760,
    facts: SYNCED,
    mocks: BOT,
    open: (page) => rail(page, "cookieBot"),
  },
  "cookie-bot-schedule": {
    height: 600,
    facts: SYNCED,
    mocks: BOT,
    async open(page) {
      await rail(page, "cookieBot");
      await tab(page, /Schedule/);
    },
  },
  "cookie-bot-enroll": {
    height: 820,
    shows: dialog,
    facts: SYNCED,
    mocks: { ...BOT, get_cookie_bot_schedules: { schedules: [] } },
    async open(page) {
      await tile(page, 0)
        .locator("[data-slot=tile-check]")
        .dispatchEvent("click");
      await button(page, "More actions");
      await page.getByText("Enroll in Cookie Bot").click();
    },
  },
  "cloud-price": {
    height: 520,
    shows: dialog,
    mocks: {
      quote_cloud_profiles: {
        credits: 15,
        new: 3,
        free: 0,
        left: 11_840,
        enough: true,
        blocked: null,
      },
      get_cloud_profiles: {
        price: { start: 5, storageGbMonth: 2, restartDays: 30 },
        profiles: { count: 4, bytes: 610_000_000 },
        storage: { creditsThisMonth: 1, creditsAMonth: 1, open: 0 },
        canStart: true,
        blocked: null,
        measuredAt: iso(ago(HOUR)),
      },
    },
    async open(page) {
      for (const n of [0, 1, 2]) {
        await tile(page, n)
          .locator("[data-slot=tile-check]")
          .dispatchEvent("click");
      }
      await button(page, "More actions");
      await page.locator("[data-bulk-action=sync]").click();
    },
  },
  "sync-config": {
    height: 520,
    // The app offers it only to a person who is signed out.
    mocks: { cloud_get_user: null },
    open: (page) => account(page, "Self-hosted"),
  },
  "team-access": {
    height: 720,
    mocks: { cloud_get_user: TEAM_USER, list_team_members: MEMBERS },
    async open(page) {
      await account(page, /access/i);
      await page.getByRole("button", { name: "Change" }).nth(1).click();
    },
  },
  "team-activity": {
    height: 640,
    mocks: {
      cloud_get_user: TEAM_USER,
      list_team_members: MEMBERS,
      list_team_activity: {
        items: [
          line(
            9,
            4,
            2,
            "desktop",
            "profile.launch",
            profileTarget(0, "Tidewear"),
          ),
          line(
            8,
            16,
            1,
            "desktop",
            "profile.update",
            profileTarget(1, "Nordlicht Home"),
            {
              fields: ["proxy", "tags"],
            },
          ),
          line(
            7,
            41,
            3,
            "desktop",
            "profile.stop",
            profileTarget(2, "Osaka Craft"),
          ),
          line(
            6,
            65,
            3,
            "mcp",
            "profile.launch",
            profileTarget(2, "Osaka Craft"),
          ),
          line(5, 180, 1, "desktop", "proxy.create", {
            type: "proxy",
            id: "px-it",
            name: "Milan",
          }),
          line(
            4,
            1500,
            1,
            "desktop",
            "profile.create",
            profileTarget(3, "Kiln & Clay"),
          ),
          line(3, 1560, 0, "desktop", "group.create", {
            type: "group",
            id: "g-Research",
            name: "Research",
          }),
          line(2, 2900, 0, "web", "member.access_change", {
            type: "member",
            id: "u-3",
            name: "sam@example.com",
          }),
          line(1, 2960, 0, "web", "member.invite", {
            type: "member",
            id: "u-4",
            name: "jordan@example.com",
          }),
        ],
        nextCursor: null,
      },
    },
    open: (page) => account(page, /activity/i),
  },
};
