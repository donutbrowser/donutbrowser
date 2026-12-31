import { DOCS } from "./guides-docs.mjs";
import { uid } from "./guides-uid.mjs";

/**
 * The windows of the app for the guides about profiles, proxies and scripts.
 * `open` brings the app to the window with invented values. `shows` is the part
 * to take, else the whole app. `windows` are the shops of the demo marketplace
 * that the first profiles have open.
 */
const tiles = (page) => page.locator("[data-slot=profile-tile]");
const pick = async (page, count) => {
  for (let n = 0; n < count; n += 1) {
    await tiles(page)
      .nth(n)
      .locator("[data-slot=tile-check]")
      .dispatchEvent("click");
  }
};
const SHOPS = [
  ["Tidewear", "us", "windows", "Shops"],
  ["Nordlicht Home", "de", "macos", "Shops"],
  ["Osaka Craft", "jp", "linux", "Shops"],
  ["Kiln & Clay", "gb", "macos", "Shops"],
  ["Paper Fox", "fr", "windows", "Shops"],
  ["Support inbox", "nl", "linux", "Team"],
  ["Price watch", "nl", "linux", "Research"],
];
const UNSORTED = [
  ["Tidewear", "us", "windows", "Shops"],
  ["Nordlicht Home", "de", "macos", "Shops"],
  ["Olive Row", "it", "windows"],
  ["Field Goods", "pl", "windows"],
  ["Social BR", "br", "windows"],
  ["Social ES", "es", "macos"],
  ["Social SE", "se", "windows"],
  ["Price watch", "nl", "linux"],
  ["Market research", "gb", "windows"],
];
const dialog = (page) => page.getByRole("dialog").last();
const network = async (page, tab) => {
  await page.locator('[data-tip-anchor="rail-proxies"]').click();
  if (tab) await page.getByRole("tab", { name: tab }).click();
};
const press = (page, name) =>
  page.getByRole("button", { name, exact: true }).first().click();
const newProxy = async (page, type) => {
  await network(page);
  await press(page, "New");
  await page.locator("#proxy-type").click();
  await page.getByRole("option", { name: type }).click();
};
const settings = async (page, section) => {
  await page.locator('[data-tip-anchor="rail-settings"]').click();
  await page
    .locator(`[data-slot=settings-nav-item][data-section=${section}]`)
    .click();
};

export const SCREENS = {
  /** The pictures of the docs pages that show the profiles. */
  docs: {
    ...DOCS,
    "profiles-grid": {
      demo: true,
      width: 900,
      height: 640,
      open: async () => {},
    },
    "profiles-table": {
      demo: true,
      width: 900,
      height: 560,
      open: (page) => page.keyboard.press("Meta+Shift+g"),
    },
    "profiles-selected": {
      demo: true,
      height: 600,
      open: (page) => pick(page, 6),
    },
    "command-palette": {
      demo: true,
      height: 560,
      open: (page) => page.keyboard.press("Meta+k"),
    },
    settings: {
      demo: true,
      height: 640,
      open: (page) => settings(page, "appearance"),
    },
    synchronizer: {
      height: 620,
      open: async () => {},
      windows: ["tidewear", "nordlicht-home", "osaka-craft"],
      mocks: {
        get_sync_sessions: [
          {
            id: "session",
            leader_profile_id: uid("c", 0),
            leader_profile_name: "Tidewear",
            followers: ["Nordlicht Home", "Osaka Craft"].map((name, n) => ({
              profile_id: uid("c", n + 1),
              profile_name: name,
              failed_at_url: null,
              held: false,
            })),
            paused: false,
          },
        ],
      },
    },
    "sort-into-groups": {
      height: 620,
      profiles: UNSORTED,
      mocks: {
        suggest_groups: [
          {
            group_id: "g-Shops",
            name: { kind: "text", value: "Shops" },
            reason: { kind: "start_page", value: "market.example" },
            profile_ids: [uid("c", 2), uid("c", 3)],
          },
          {
            group_id: null,
            name: { kind: "text", value: "Social" },
            reason: { kind: "names_start", value: "Social" },
            profile_ids: [uid("c", 4), uid("c", 5), uid("c", 6)],
          },
          {
            group_id: null,
            name: { kind: "topic", value: "research" },
            reason: { kind: "names_topic", value: "research" },
            profile_ids: [uid("c", 7), uid("c", 8)],
          },
        ],
      },
      async open(page) {
        await page.keyboard.press("Meta+k");
        await page.keyboard.type("Sort into groups");
        await page.waitForTimeout(300);
        await page.keyboard.press("Enter");
      },
    },
  },
  "bulk-create-profiles": {
    import: {
      height: 640,
      mocks: {
        parse_txt_proxies: [1, 2, 3, 4].map((n) => ({
          status: "parsed",
          proxy_type: "socks5",
          host: `us${n}.example.com`,
          port: 1080,
          username: `user-${n}`,
          password: "secret",
          original_line: `socks5://user-${n}:secret@us${n}.example.com:1080`,
        })),
      },
      shows: dialog,
      async open(page) {
        await network(page);
        await press(page, "Import");
        await dialog(page)
          .locator("input[type=file]")
          .setInputFiles({
            name: "proxies.txt",
            mimeType: "text/plain",
            buffer: Buffer.from("us1.example.com:1080"),
          });
        await dialog(page).getByRole("textbox").first().fill("Shop");
      },
    },
    create: {
      height: 620,
      shows: dialog,
      async open(page) {
        await page.keyboard.press("Meta+n");
        await page.getByRole("button", { name: /Template/ }).click();
        await page.locator("[data-slot=template-option]").first().click();
        const count = page.locator("[data-slot=profile-count-stepper] input");
        await count.fill("5");
      },
    },
    select: { height: 560, open: (page) => pick(page, 4) },
    distribute: {
      height: 620,
      mocks: {
        plan_proxy_distribution: {
          pairs: [0, 1, 2, 3].map((n) => ({
            profile_id: uid("c", n),
            proxy_id: `px-${["it", "se", "pl", "fr"][n]}`,
          })),
          unpaired_profile_ids: [],
          unused_proxy_ids: [],
          running_profile_ids: [],
          shared_proxy_ids: [],
        },
      },
      shows: dialog,
      async open(page) {
        await pick(page, 4);
        await page.getByRole("button", { name: "More actions" }).last().click();
        await page.getByText("Distribute proxies").click();
        await dialog(page).getByText("Select none").click();
        for (const name of [
          "Tidewear",
          "Nordlicht Home",
          "Osaka Craft",
          "Kiln & Clay",
          "Milan",
          "Kraków",
          "Malmö",
          "Paris",
        ]) {
          await dialog(page).getByText(name, { exact: true }).last().click();
        }
      },
    },
  },
  "match-timezone-to-proxy": {
    mismatch: {
      height: 560,
      shows: dialog,
      mismatch: "Osaka Craft",
      async open(page) {
        await tiles(page)
          .nth(2)
          .locator("[data-slot=tile-launch]")
          .dispatchEvent("click");
        await page.getByRole("button", { name: "Match and launch" }).waitFor();
      },
    },
    setting: {
      height: 560,
      async open(page) {
        await settings(page, "launches");
        await page
          .getByText("Block launches on a fingerprint mismatch")
          .evaluate((row) => {
            row.scrollIntoView({ block: "center" });
          });
      },
    },
  },
  "socks5-proxy-with-password": {
    form: {
      height: 700,
      shows: dialog,
      async open(page) {
        await newProxy(page, /SOCKS5/);
        await page.fill("#proxy-name", "US SOCKS5");
        await page.fill("#proxy-host", "proxy.example.com");
        await page.fill("#proxy-port", "1080");
        await page.fill("#proxy-username", "user-country-us");
        await page.fill("#proxy-password", "a-long-password");
      },
    },
    check: {
      height: 560,
      async open(page) {
        await network(page);
        await page
          .locator("tbody tr")
          .first()
          .getByRole("button")
          .first()
          .waitFor();
        await page
          .locator("tbody tr")
          .first()
          .locator("[data-slot=check-pill]")
          .first()
          .click();
      },
    },
  },
  "vless-trojan-shadowsocks": {
    form: {
      height: 620,
      shows: dialog,
      async open(page) {
        await newProxy(page, /VLESS/);
        await page.fill("#proxy-name", "NL VLESS");
        await dialog(page)
          .locator("textarea")
          .first()
          .fill(
            "vless://0b8f6a52-6f0e-4c43-9f5b-2a1c7d3e9f10@nl.example.com:443?security=tls&type=ws&host=nl.example.com&path=%2Fws#NL",
          );
      },
    },
  },
  "wireguard-one-browser": {
    form: {
      height: 760,
      shows: dialog,
      async open(page) {
        await network(page, /VPNs/);
        await press(page, "New");
        await page.fill("#wg-name", "DE WireGuard");
        await page.fill(
          "#wg-private-key",
          "aW52ZW50ZWQga2V5IGZvciB0aGUgcGljdHVyZSBvbmx5ISE=",
        );
        await page.fill("#wg-address", "10.66.0.2/32");
        await page.fill("#wg-dns", "10.66.0.1");
        await page.fill(
          "#wg-peer-public-key",
          "YW5vdGhlciBpbnZlbnRlZCBrZXkgZm9yIHRoZSBndWlkZSE=",
        );
        await page.fill("#wg-peer-endpoint", "de.vpn.example.com:51820");
      },
    },
  },
  "rotate-proxy-ip": {
    link: {
      height: 760,
      shows: dialog,
      async open(page) {
        await newProxy(page, /SOCKS5/);
        await page.fill("#proxy-name", "Mobile DE");
        await page.fill("#proxy-host", "mobile.example.com");
        await page.fill("#proxy-port", "1080");
        await page
          .getByLabel("Change IP link")
          .fill("https://provider.example/rotate?key=5f2c");
      },
    },
  },
  "block-ads-in-one-profile": {
    level: {
      height: 620,
      async open(page) {
        await tiles(page).nth(1).click({ button: "right" });
        await page.getByRole("menuitem", { name: "DNS blocklist" }).click();
      },
    },
    lists: {
      height: 700,
      mocks: {
        get_dns_blocklist_cache_status: [],
        get_custom_dns_config: {
          sources: ["https://lists.example.com/ads.txt"],
          block_domains: ["ads.example.com", "tracker.example.net"],
          allow_domains: ["pay.example.com"],
          allowlist_mode: false,
          updated_at: null,
        },
      },
      shows: dialog,
      async open(page) {
        await settings(page, "network");
        await page.getByRole("button", { name: "Manage" }).first().click();
        await dialog(page).getByRole("tab", { name: "Custom lists" }).click();
      },
    },
  },
  "open-links-in-a-profile": {
    default: {
      height: 520,
      open: (page) => settings(page, "system"),
    },
    picker: {
      height: 560,
      shows: dialog,
      async open(page) {
        await page.evaluate(() => {
          window.__clipEmit(
            "url-open-request",
            "https://shop.example/orders/4471",
          );
        });
      },
    },
  },
  "run-profiles-in-parallel": {
    open: {
      height: 520,
      open: async () => {},
      windows: [
        "tidewear",
        "nordlicht-home",
        "osaka-craft",
        "kiln-and-clay",
        "paper-fox",
      ],
    },
    settings: {
      height: 560,
      open: (page) => settings(page, "launches"),
    },
  },
  selenium: {
    api: {
      height: 560,
      async open(page) {
        await page.locator('[data-tip-anchor="rail-integrations"]').click();
        await page.getByRole("switch").first().click();
      },
    },
  },
};
export const SCREEN_PROFILES = SHOPS;
