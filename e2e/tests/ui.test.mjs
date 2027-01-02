import assert from "node:assert/strict";
import { existsSync } from "node:fs";
import {
  mkdir,
  mkdtemp,
  readFile,
  realpath,
  rm,
  writeFile,
} from "node:fs/promises";
import http from "node:http";
import net from "node:net";
import os from "node:os";
import path from "node:path";
import test from "node:test";
import Color from "color";
import en from "../../src/i18n/locales/en.json" with { type: "json" };
import { AGENT_TEMPLATES } from "../../src/lib/agent-templates.ts";
import {
  curlSnippet,
  javascriptSnippet,
  LOCAL_API_EXAMPLES,
  maskToken,
  oneLine,
  REMOTE_MCP_EXAMPLES,
} from "../../src/lib/api-examples.ts";
import { REMOTE_MCP_URL } from "../../src/lib/mcp.ts";
import { getDerivedThemeColors, THEMES } from "../../src/lib/themes.ts";
import templateTexts from "../../templates/text/en.json" with { type: "json" };
import { appFromEnvironment, withApp } from "../lib/app.mjs";
import { feedbackCaptureServer } from "../lib/feedback.mjs";
import {
  CRX_EXTENSION_NAME,
  CRX_EXTENSION_VERSION,
  extensionZipBase64,
  NO_AGENT_BROWSER_VERSION,
  TEST_BROWSER_VERSION,
  TEST_IDENTITY_ID,
  wireGuardFixture,
  writeUnpackedExtension,
} from "../lib/fixtures.mjs";
import { restoreStubs, stubCommand } from "../lib/stubs.mjs";
import { BOT_TOKEN, telegramServer } from "../lib/telegram.mjs";

const THEME_VARIABLES = [
  "--background",
  "--foreground",
  "--card",
  "--card-foreground",
  "--popover",
  "--popover-foreground",
  "--primary",
  "--primary-foreground",
  "--secondary",
  "--secondary-foreground",
  "--muted",
  "--muted-foreground",
  "--accent",
  "--accent-foreground",
  "--destructive",
  "--destructive-foreground",
  "--success",
  "--success-foreground",
  "--warning",
  "--warning-foreground",
  "--border",
  "--chart-1",
  "--chart-2",
  "--chart-3",
  "--chart-4",
  "--chart-5",
];

const DRACULA_THEME = THEMES.find((theme) => theme.id === "dracula").colors;
const AYU_LIGHT_THEME = THEMES.find((theme) => theme.id === "ayu-light").colors;

async function tableRows(app, tableId) {
  return app.execute(
    `return [...document.querySelectorAll('[data-table-id="' + arguments[0] + '"] tr[data-table-row]')].map(row => row.dataset.tableRow);`,
    [tableId],
  );
}

/** Selection checkboxes, and the browser icon or window eye beside them, that
 * sit more than half a pixel off the center of their cell. */
async function offCenterSelectionControls(app, tableSelector) {
  return app.execute(
    `return [...document.querySelectorAll(arguments[0] + ' :is(th, td) :is([data-slot="table-selection"], [role="checkbox"], [role="checkbox"] + span svg)')]
       .map((node) => {
         const cell = node.closest("th, td").getBoundingClientRect();
         const rect = node.getBoundingClientRect();
         // The checkbox and the row's icon sit side by side; their group is
         // centered across the cell, and each of them down it.
         const group = node.matches('[data-slot="table-selection"]');
         return {
           control: group ? "selection" : (node.getAttribute("aria-label") ?? "icon"),
           x: group ? rect.left + rect.width / 2 - (cell.left + cell.width / 2) : 0,
           y: rect.top + rect.height / 2 - (cell.top + cell.height / 2),
         };
       })
       .filter(({ x, y }) => Math.abs(x) > 0.5 || Math.abs(y) > 0.5);`,
    [tableSelector],
  );
}

async function tableShiftClick(app, selector) {
  // tauri-wd 0.2.1 omits modifiers from pointer events. Send the click with
  // Shift through the native WebView; the real checkbox handler selects rows.
  await app.execute(
    `const target = document.querySelector(arguments[0]);
     target.focus();
     target.dispatchEvent(new MouseEvent("click", { bubbles: true, cancelable: true, shiftKey: true }));`,
    [selector],
  );
}

async function openProfileCreation(app) {
  await app.clickSelector('[data-slot="new-button"]');
  await app.waitFor(
    () =>
      app.execute(`return Boolean(document.querySelector('#profile-name'));`),
    { description: "profile name field" },
  );
}

/** `done`: what the profile has once every step after its creation ran. */
async function submitProfileCreation(app, name, done = () => true) {
  await app.clickTextIn('[role="dialog"]', en.common.buttons.create, {
    roles: ["button"],
  });
  // The dialog closes at once; the profile is made behind it.
  await app.waitFor(
    () => app.execute(`return !document.querySelector('#profile-name');`),
    { description: "the create dialog to close" },
  );
  return app.waitFor(
    async () =>
      (await app.invoke("list_browser_profiles")).find(
        (profile) => profile.name === name && done(profile),
      ),
    { description: `created profile ${name}` },
  );
}

test("profile creation stays compact and saves basic, protected, and ephemeral profiles", async () => {
  await withApp(
    "ui-profile-creation",
    async (app) => {
      // The UI suite has no browser binary or live network routes. Record
      // the chosen route, then create locally with a fixed device. The real
      // backend still saves the options and encrypts the profile. The network
      // suite covers creation with a real browser and working proxy.
      await stubCommand(app, "is_geoip_database_available", true);
      await app.execute(`
        const originalFetch = window.fetch;
        window.__donutProfileRequests = [];
        window.fetch = function(input, init) {
          const url = typeof input === 'string' ? input : input?.url ?? '';
          if (url.endsWith('/create_browser_profile_new')) {
            const payload = JSON.parse(init.body);
            window.__donutProfileRequests.push(structuredClone(payload));
            payload.proxyId = null;
            payload.vpnId = null;
            payload.wayfernConfig = { ...payload.wayfernConfig, identity_id: ${JSON.stringify(TEST_IDENTITY_ID)} };
            return originalFetch.call(window, input, { ...init, body: JSON.stringify(payload) });
          }
          return originalFetch.apply(window, arguments);
        };
      `);
      await app.session.command("POST", "/window/rect", {
        width: 1280,
        height: 900,
      });
      await openProfileCreation(app);
      await app.fillSelector("#profile-name", "Simple profile");
      await app.waitFor(
        () =>
          app.execute(
            `return [...document.querySelectorAll('[role="dialog"] button')].some(button => button.textContent.trim() === arguments[0] && !button.disabled);`,
            [en.common.buttons.create],
          ),
        { description: "creation is available" },
      );
      const basic = await app.execute(`
      const dialog = document.querySelector('#profile-name').closest('[role="dialog"]');
      const rect = dialog.getBoundingClientRect();
      return {
        width: rect.width, height: rect.height,
        text: dialog.innerText,
        tabs: dialog.querySelectorAll('[role="tab"]').length,
        fields: [...dialog.querySelectorAll('input:not([type="hidden"])')].map(input => input.id),
        advancedVisible: Boolean(dialog.querySelector('#launch-hook-url')),
        checkboxes: [...dialog.querySelectorAll('[role="checkbox"]')].map(input => input.id),
      };
    `);
      assert.ok(
        basic.width <= 512 && basic.height < 450,
        JSON.stringify(basic),
      );
      // One tab for each kind New creates, on Profile.
      assert.equal(basic.tabs, 4);
      assert.deepEqual(basic.fields, ["profile-name", "profile-count"]);
      assert.deepEqual(basic.checkboxes, ["enable-password", "ephemeral"]);
      assert.equal(basic.advancedVisible, false);
      assert.ok(!basic.text.includes(en.profiles.ephemeralDescription));
      assert.ok(
        !basic.text.includes(en.createProfile.passwordProtect.description),
      );
      const chrome = await app.execute(`
      const dialog = document.querySelector('#profile-name').closest('[role="dialog"]');
      const border = (node) => getComputedStyle(node).borderTopWidth;
      return {
        name: border(document.querySelector('#profile-name')),
        options: [...dialog.querySelectorAll('#profile-proxy, [role="checkbox"]')].map(border),
        proxyName: document.querySelector('#profile-proxy').getAttribute('aria-labelledby')
          .split(' ').map((id) => document.getElementById(id)?.textContent.trim()),
        more: document.querySelector('#profile-more-options').getAttribute('aria-label'),
        moreDescribed: document.querySelector('#profile-more-options').getAttribute('aria-describedby'),
        rowTops: [...dialog.querySelectorAll('#profile-proxy, [role="checkbox"], #profile-more-options')]
          .map((node) => Math.round(node.getBoundingClientRect().top)),
        edges: [
          '[data-slot="profile-name-field"]',
          '#profile-more-options',
          '[data-slot="create-close"]',
        ].map((selector) => Math.round(dialog.querySelector(selector).getBoundingClientRect().right)),
        headerMiddles: [
          '[data-slot="create-tab"][data-state="active"]',
          '[data-slot="template-picker"]',
          '[data-slot="create-close"]',
        ].map((selector) => {
          const rect = document.querySelector(selector).getBoundingClientRect();
          return Math.round(rect.top + rect.height / 2);
        }),
        cornerCloses: dialog.querySelectorAll(':scope > button:not([data-slot])').length,
      };
    `);
      assert.equal(chrome.name, "0px", "the name field has no box");
      assert.deepEqual(chrome.options, ["0px", "0px", "0px"]);
      assert.deepEqual(chrome.proxyName, [
        en.createProfile.proxy.title,
        en.createProfile.proxy.noProxy,
      ]);
      // The options sit on one row; the destination group is behind More
      // options: none while the list shows all.
      assert.equal(chrome.rowTops.length, 4, JSON.stringify(chrome));
      assert.equal(new Set(chrome.rowTops).size, 1, JSON.stringify(chrome));
      // The options fill the row, and the close button ends the header row at
      // the same edge, centred on the kind tabs and the template picker. The
      // entry scale can still be running here, so edges round within 1px.
      assert.ok(
        Math.max(...chrome.edges) - Math.min(...chrome.edges) <= 1,
        JSON.stringify(chrome),
      );
      assert.ok(
        Math.max(...chrome.headerMiddles) - Math.min(...chrome.headerMiddles) <=
          1,
        JSON.stringify(chrome),
      );
      assert.equal(chrome.cornerCloses, 0, JSON.stringify(chrome));
      assert.equal(chrome.more, en.createProfile.moreOptions);
      assert.equal(chrome.moreDescribed, null);
      await app.clickSelector("#profile-more-options");
      await app.waitFor(
        () =>
          app.execute(
            `return document.querySelectorAll('[cmdk-item]').length > 0;`,
          ),
        { description: "group options" },
      );
      const groupOptions = await app.execute(`
      return [...document.querySelectorAll('[cmdk-group-heading], [cmdk-item]')]
        .map((node) => node.textContent.trim());
    `);
      assert.deepEqual(groupOptions, [
        en.profiles.table.group,
        en.groups.noGroup,
      ]);
      await app.pressShortcut({ key: "Escape" });
      await app.waitFor(
        async () =>
          (await app.execute(
            `return document.querySelector('#profile-more-options').getAttribute('aria-expanded');`,
          )) === "false",
        { description: "More options closes" },
      );
      await app.capture("profile-create-compact-wide");
      // The device's operating system is chosen on the dialog itself. Without
      // Pro, only this computer's system can be picked.
      const hostOs =
        { darwin: "macOS", win32: "Windows" }[process.platform] ?? "Linux";
      assert.equal(
        await app.execute(
          `return document.querySelector('#profile-os').textContent.trim();`,
        ),
        hostOs,
      );
      await app.clickSelector("#profile-os");
      await app.waitFor(
        () =>
          app.execute(
            `return document.querySelectorAll('[cmdk-item]').length;`,
          ),
        { description: "operating system options" },
      );
      const osOptions = await app.execute(`
      return [...document.querySelectorAll('[cmdk-item]')].map((item) => ({
        text: item.textContent.trim(),
        disabled: item.getAttribute('aria-disabled') === 'true',
      }));
    `);
      assert.equal(osOptions.length, 5, JSON.stringify(osOptions));
      assert.deepEqual(
        osOptions.filter((option) => !option.disabled).map((o) => o.text),
        [hostOs],
      );
      assert.ok(
        osOptions
          .filter((option) => option.disabled)
          .every((option) => option.text.endsWith("PRO")),
        JSON.stringify(osOptions),
      );
      await app.pressShortcut({ key: "Escape" });
      await app.waitFor(
        () =>
          app.execute(
            `return !document.querySelector('[cmdk-item]') && Boolean(document.querySelector('#profile-name'));`,
          ),
        { description: "the OS menu to close and the dialog to stay" },
      );
      // Adding a route is part of the route list, and stays there when the
      // search finds nothing.
      await app.clickSelector("#profile-proxy");
      await app.fillSelector("[cmdk-input]", "no such route");
      await app.waitForText(en.createProfile.proxy.notFound);
      await app.clickText(en.createProfile.proxy.addProxy, {
        roles: ["option"],
      });
      await app.waitFor(
        () =>
          app.execute(`return Boolean(document.querySelector('#proxy-name'));`),
        { description: "proxy form from the route list" },
      );
      await app.pressShortcut({ key: "Escape" });
      await app.waitFor(
        () =>
          app.execute(
            `return !document.querySelector('#proxy-name') && document.querySelector('#profile-name')?.value === arguments[0];`,
            ["Simple profile"],
          ),
        { description: "creation dialog kept after the proxy form closes" },
      );
      await app.clickSelector("#profile-proxy");
      await app.clickText(en.common.labels.none, { roles: ["option"] });
      const simple = await submitProfileCreation(app, "Simple profile");
      assert.ok(simple);
      assert.equal(simple.ephemeral, false);
      assert.equal(simple.password_protected, false);
      assert.equal(simple.proxy_id, null);
      assert.equal(simple.vpn_id, null);
      assert.ok(simple.wayfern_config.screen_max_width > 0);
      assert.ok(simple.wayfern_config.screen_max_height > 0);

      const proxy = await app.invoke("create_stored_proxy", {
        name: "Creation proxy",
        proxySettings: {
          proxy_type: "http",
          host: "127.0.0.1",
          port: 9,
          username: null,
          password: null,
        },
      });
      const vpn = await app.invoke("create_vpn_config_manual", {
        name: "Creation VPN",
        vpnType: "WireGuard",
        configData: wireGuardFixture(),
      });
      await app.invoke("plugin:event|emit", {
        event: "vpn-configs-changed",
        payload: null,
      });
      const extensions = await app.invoke("create_extension_group", {
        name: "Creation extensions",
      });
      await openProfileCreation(app);
      await app.fillSelector("#profile-name", "Protected profile");
      await app.clickSelector("#profile-proxy");
      await app.fillSelector("[cmdk-input]", "Creation proxy");
      await app.clickText(proxy.name, { roles: ["option"] });
      await app.clickSelector("#enable-password");
      await app.fillSelector("#profile-password", "short");
      await app.clickTextIn('[role="dialog"]', en.common.buttons.create, {
        roles: ["button"],
      });
      await app.waitForText(
        en.profilePassword.errors.tooShort.replace("{{min}}", "8"),
      );
      await app.fillSelector("#profile-password", "creation test password");
      await app.fillSelector("#profile-password-confirm", "different password");
      await app.clickTextIn('[role="dialog"]', en.common.buttons.create, {
        roles: ["button"],
      });
      await app.waitForText(en.profilePassword.errors.mismatch);
      await app.fillSelector(
        "#profile-password-confirm",
        "creation test password",
      );
      await app.clickText(en.createProfile.advancedOptions, {
        roles: ["button"],
      });
      await app.fillSelector(
        "#launch-hook-url",
        "https://example.com/hooks/created",
      );
      await chooseSelectOption(
        app,
        "#profile-dns-blocklist",
        en.dnsBlocklist.normal,
      );
      // The DNS field reads the value back from the backend: a value it cannot
      // use blocks creation, a plain address says it is not encrypted, and a
      // preset is encrypted.
      const dnsStatus = (state) =>
        app.waitFor(
          () =>
            app.execute(
              `return document.querySelector('[data-slot="dns-server-status"]')?.dataset.state === arguments[0];`,
              [state],
            ),
          { description: `DNS server status ${state}` },
        );
      const createEnabled = () =>
        app.execute(
          `return [...document.querySelectorAll('[role="dialog"] button')].some(button => button.textContent.trim() === arguments[0] && !button.disabled);`,
          [en.common.buttons.create],
        );
      await dnsStatus("default");
      await app.waitForText(en.dnsServer.summary.default);
      await app.fillSelector("#profile-dns-server", "udp://1.1.1.1");
      await dnsStatus("invalid");
      await app.waitForText(en.backendErrors.dnsServerInvalid);
      await app.waitFor(async () => !(await createEnabled()), {
        description: "an invalid DNS server blocks creation",
      });
      await app.fillSelector("#profile-dns-server", "10.0.0.53");
      await dnsStatus("valid");
      await app.waitForText(
        en.dnsServer.summary.tcp.replace("{{server}}", "10.0.0.53"),
      );
      await app.clickText("Quad9", { roles: ["button"] });
      await app.waitForText(
        en.dnsServer.summary.https.replace("{{server}}", "dns.quad9.net"),
      );
      assert.equal(
        await app.execute(
          `return document.querySelector('#profile-dns-server').value;`,
        ),
        "https://dns.quad9.net/dns-query",
      );
      await app.waitFor(createEnabled, {
        description: "a valid DNS server allows creation",
      });
      await chooseSelectOption(
        app,
        "#profile-extension-group",
        `${extensions.name} (0)`,
      );
      await app.clickSelector("#restore-session");
      // The advanced options add no tabs to New's four.
      assert.equal(
        await app.execute(
          `return document.querySelector('#profile-name').closest('[role="dialog"]').querySelectorAll('[role="tab"]').length;`,
        ),
        4,
      );
      await app.execute(
        `document.querySelector('[data-slot="profile-create-fields"]').scrollTop = 0;`,
      );
      await app.capture("profile-create-advanced-wide");
      await app.clickText(en.createProfile.advancedOptions, {
        roles: ["button"],
      });
      assert.equal(
        await app.execute(
          `return document.querySelector('#profile-name').value;`,
        ),
        "Protected profile",
      );
      assert.equal(
        await app.execute(
          `return document.querySelector('#profile-password').value;`,
        ),
        "creation test password",
      );
      assert.equal(
        await app.execute(
          `return document.querySelector('#profile-proxy').textContent.trim();`,
        ),
        proxy.name,
      );
      await app.clickText(en.createProfile.advancedOptions, {
        roles: ["button"],
      });
      assert.equal(
        await app.execute(
          `return document.querySelector('#launch-hook-url').value;`,
        ),
        "https://example.com/hooks/created",
      );
      assert.equal(
        await app.execute(
          `return document.querySelector('#restore-session').getAttribute('aria-checked');`,
        ),
        "false",
      );
      await app.clickText(en.createProfile.advancedOptions, {
        roles: ["button"],
      });
      await app.session.command("POST", "/window/rect", {
        width: 480,
        height: 700,
      });
      await app.capture("profile-create-password-narrow");
      const fit = await app.execute(`
      const dialog = document.querySelector('#profile-name').closest('[role="dialog"]');
      const rect = dialog.getBoundingClientRect();
      const footer = dialog.querySelector('[data-slot="dialog-footer"]').getBoundingClientRect();
      return rect.left >= 0 && rect.right <= innerWidth && rect.bottom <= innerHeight &&
        dialog.scrollWidth <= dialog.clientWidth && footer.bottom <= rect.bottom;
    `);
      assert.equal(fit, true);
      const protectedProfile = await submitProfileCreation(
        app,
        "Protected profile",
        (profile) => profile.password_protected && profile.extension_group_id,
      );
      assert.ok(protectedProfile);
      assert.equal(protectedProfile.password_protected, true);
      assert.equal(protectedProfile.ephemeral, false);
      const protectedRequest = await app.execute(
        `return window.__donutProfileRequests.at(-1);`,
      );
      assert.equal(protectedRequest.proxyId, proxy.id);
      assert.equal(protectedRequest.vpnId, undefined);
      assert.equal(protectedProfile.dns_blocklist, "normal");
      assert.equal(
        protectedProfile.dns_server,
        "https://dns.quad9.net/dns-query",
      );
      assert.equal(
        protectedProfile.launch_hook,
        "https://example.com/hooks/created",
      );
      assert.equal(protectedProfile.extension_group_id, extensions.id);
      assert.equal(protectedProfile.wayfern_config.restore_session, false);
      await app.invoke("verify_profile_password", {
        profileId: protectedProfile.id,
        password: "creation test password",
      });

      await openProfileCreation(app);
      await app.fillSelector("#profile-name", "Ephemeral profile");
      assert.equal(
        await app.execute(
          `return document.querySelector('#enable-password').getAttribute('aria-checked');`,
        ),
        "false",
      );
      await app.capture("profile-create-compact-narrow");
      await app.clickText(en.createProfile.advancedOptions, {
        roles: ["button"],
      });
      assert.equal(
        await app.execute(
          `return document.querySelector('#launch-hook-url').value;`,
        ),
        "",
      );
      assert.equal(
        await app.execute(
          `return document.querySelector('#profile-dns-blocklist').textContent.trim();`,
        ),
        en.dnsBlocklist.none,
      );
      assert.equal(
        await app.execute(
          `return document.querySelector('#profile-dns-server').value;`,
        ),
        "",
      );
      assert.equal(
        await app.execute(
          `return document.querySelector('#profile-extension-group').textContent.trim();`,
        ),
        en.profileInfo.values.none,
      );
      await app.capture("profile-create-advanced-narrow");
      await app.clickText(en.createProfile.advancedOptions, {
        roles: ["button"],
      });
      await app.clickSelector("#profile-proxy");
      await app.fillSelector("[cmdk-input]", "Creation VPN");
      await app.clickText(vpn.name, { exact: false, roles: ["option"] });
      await app.clickSelector("#enable-password");
      await app.fillSelector("#profile-password", "discarded password");
      await app.clickSelector("#ephemeral");
      assert.equal(
        await app.execute(
          `return document.querySelector('#enable-password').getAttribute('aria-checked');`,
        ),
        "false",
      );
      assert.equal(
        await app.execute(
          `return document.querySelector('#profile-password') === null;`,
        ),
        true,
      );
      await app.clickSelector("#enable-password");
      assert.equal(
        await app.execute(
          `return document.querySelector('#ephemeral').getAttribute('aria-checked');`,
        ),
        "false",
      );
      assert.equal(
        await app.execute(
          `return document.querySelector('#profile-password').value;`,
        ),
        "",
      );
      await app.clickSelector("#ephemeral");
      const ephemeral = await submitProfileCreation(app, "Ephemeral profile");
      assert.ok(ephemeral);
      assert.equal(ephemeral.ephemeral, true);
      assert.equal(ephemeral.password_protected, false);
      const ephemeralRequest = await app.execute(
        `return window.__donutProfileRequests.at(-1);`,
      );
      assert.equal(ephemeralRequest.proxyId, undefined);
      assert.equal(ephemeralRequest.vpnId, vpn.id);
      assert.equal(ephemeral.launch_hook, null);
    },
    { seedDownloadedBrowser: true },
  );
});

test("the create dialog offers the browser's screen sizes and sends the chosen one only while the profile is made", async () => {
  await withApp(
    "ui-screen-picker",
    async (app) => {
      // No browser runs in the UI suite, so the backend's answers are stubbed:
      // the sizes the browser lists, and a creation that records what it got.
      await stubCommand(app, "is_geoip_database_available", true);
      await stubCommand(app, "get_wayfern_screen_options", [
        { width: 1920, height: 1080 },
        { width: 1366, height: 768 },
      ]);
      await stubCommand(app, "release_wayfern_screen_helper", null);
      await app.execute(`
      const originalFetch = window.fetch;
      window.__donutScreenRequests = [];
      window.fetch = function(input, init) {
        const url = typeof input === 'string' ? input : input?.url ?? '';
        if (url.endsWith('/create_browser_profile_new')) {
          const payload = JSON.parse(init.body);
          window.__donutScreenRequests.push(structuredClone(payload));
          payload.wayfernConfig = { ...payload.wayfernConfig, identity_id: ${JSON.stringify(TEST_IDENTITY_ID)} };
          return originalFetch.call(window, input, { ...init, body: JSON.stringify(payload) });
        }
        return originalFetch.apply(window, arguments);
      };
    `);
      const pill = () =>
        app.execute(
          `const pill = document.querySelector("[role='dialog'] #profile-screen");
         return pill ? {
           busy: pill.getAttribute("aria-busy"),
           text: pill.textContent.trim(),
           label: pill.getAttribute("aria-labelledby").split(" ")
             .map((id) => document.getElementById(id)?.textContent.trim()),
         } : null;`,
        );
      const size = (width, height) =>
        en.createProfile.screen.size
          .replace("{{width}}", String(width))
          .replace("{{height}}", String(height));
      try {
        await openProfileCreation(app);
        await app.waitFor(async () => (await pill())?.busy === "false", {
          description: "the screen picker with the listed sizes",
        });
        assert.deepEqual(await pill(), {
          busy: "false",
          text: en.createProfile.screen.anyScreen,
          label: [
            en.createProfile.screen.label,
            en.createProfile.screen.anyScreen,
          ],
        });
        await app.clickSelector("#profile-screen");
        await app.waitFor(
          () =>
            app.execute(
              `return document.querySelectorAll('[cmdk-item]').length === 3;`,
            ),
          { description: "Any and the two listed sizes" },
        );
        assert.deepEqual(
          await app.execute(
            `return [...document.querySelectorAll('[cmdk-group-heading], [cmdk-item]')]
             .map((node) => node.textContent.trim());`,
          ),
          [
            en.createProfile.screen.label,
            en.createProfile.screen.any,
            size(1920, 1080),
            size(1366, 768),
          ],
        );
        await app.clickText(size(1366, 768), { roles: ["option"] });
        await app.waitFor(
          async () => (await pill())?.text === size(1366, 768),
          {
            description: "the chosen size on the picker",
          },
        );
        // The closed menu must be gone before the next key: a hidden window
        // runs the end of its exit late, and until then it takes Escape.
        await app.waitFor(
          () =>
            app.execute(
              `return !document.querySelector('[data-slot="popover-content"]');`,
            ),
          { description: "the screen menu to close" },
        );
        await app.fillSelector("#profile-name", "Screen profile");
        const made = await submitProfileCreation(app, "Screen profile");
        assert.ok(made);
        const [request] = await app.execute(
          "return window.__donutScreenRequests;",
        );
        assert.deepEqual(request.wayfernConfig.screen, {
          width: 1366,
          height: 768,
        });
        // The chosen screen is not stored on the profile.
        assert.equal(made.wayfern_config.screen, undefined);

        // A browser without the choice: the dialog offers none.
        await stubCommand(app, "get_wayfern_screen_options", null);
        await openProfileCreation(app);
        await app.waitFor(
          async () =>
            (await app.execute(
              `return window.__donutStubbedCalls.filter((call) => call.command === "get_wayfern_screen_options").length;`,
            )) >= 2,
          { description: "the second dialog asked for sizes" },
        );
        await app.waitFor(async () => (await pill()) === null, {
          description: "no screen picker without sizes",
        });
        await app.pressShortcut({ key: "Escape" });
        await app.waitFor(
          () => app.execute(`return !document.querySelector('#profile-name');`),
          { description: "create dialog closed" },
        );
        // Each closed picker lets the browser that read the sizes go.
        assert.ok(
          (await restoreStubs(app)).some(
            (call) => call.command === "release_wayfern_screen_helper",
          ),
        );
      } finally {
        await restoreStubs(app);
      }
    },
    { seedDownloadedBrowser: true },
  );
});

test("New opens on the page's kind, keeps each tab's input, and a create that waits goes on in a toast with Stop", async () => {
  await withApp("ui-new-surface", async (app) => {
    const activeKind = () =>
      app.execute(
        `return document.querySelector('[data-slot="create-tab"][data-state="active"]')?.dataset.kind ?? null;`,
      );
    const value = (selector) =>
      app.execute(
        `return document.querySelector(arguments[0])?.value ?? null;`,
        [selector],
      );
    const present = (selector) =>
      app.execute(`return Boolean(document.querySelector(arguments[0]));`, [
        selector,
      ]);
    const openNew = async (kind) => {
      await app.clickSelector(`[data-slot="new-button"][data-kind="${kind}"]`);
      await app.waitFor(async () => (await activeKind()) === kind, {
        description: `New on its ${kind} tab`,
      });
    };
    const showTab = async (kind, field) => {
      await app.clickSelector(`[data-slot="create-tab"][data-kind="${kind}"]`);
      await app.waitFor(() => present(field), {
        description: `the ${kind} form`,
      });
    };
    const closeNew = async () => {
      await app.pressShortcut({ key: "Escape" });
      await app.waitFor(
        async () => !(await present('[data-slot="create-surface"]')),
        { description: "the New dialog to close" },
      );
    };
    const download = (stage) =>
      app.invoke("plugin:event|emit", {
        event: "download-progress",
        payload: {
          browser: "wayfern",
          version: "999.0.0.0",
          downloaded_bytes: 1,
          total_bytes: 100,
          percentage: 1,
          speed_bytes_per_sec: 1,
          eta_seconds: 99,
          stage,
        },
      });

    // The Profiles page opens New on Profile. What is typed in one tab
    // stays while another shows.
    await openNew("profile");
    await app.fillSelector("#profile-name", "Draft profile");
    await showTab("group", "#group-name");
    await app.fillSelector("#group-name", "Draft group");
    await showTab("proxy", "#proxy-name");
    await app.fillSelector("#proxy-name", "Draft proxy");
    await showTab("profile", "#profile-name");
    assert.equal(await value("#profile-name"), "Draft profile");
    assert.equal(await value("#group-name"), "Draft group");
    await app.capture("new-surface-tabs");
    // Escape keeps every tab's input.
    await closeNew();

    // Groups opens on Group; Proxies & VPNs on the kind of the page's tab.
    await app.clickSelector(`[aria-label="${en.rail.groups}"]`);
    await openNew("group");
    assert.equal(await value("#group-name"), "Draft group");
    await closeNew();
    await app.clickSelector(`[aria-label="${en.rail.network}"]`);
    await openNew("proxy");
    assert.equal(await value("#proxy-name"), "Draft proxy");
    await closeNew();
    await app.clickText(en.proxies.management.tabVpns, {
      roles: ["tab"],
      exact: false,
    });
    await openNew("vpn");
    assert.equal(await value("#wg-name"), "");
    await closeNew();
    // One New at the top right; the page has no New of its own.
    assert.equal(
      await app.execute(
        `return document.querySelectorAll('[data-slot="new-button"]').length;`,
      ),
      1,
    );
    assert.equal(
      await present(`[aria-label="${en.proxies.management.newVpn}"]`),
      false,
    );

    // No browser on disk yet: Create closes the dialog at once, and the wait
    // goes on in a toast that can stop it.
    await app.clickSelector(`[aria-label="${en.rail.profiles}"]`);
    await openNew("profile");
    assert.equal(await value("#profile-name"), "Draft profile");
    await download("downloading");
    await app.waitFor(
      () =>
        app.execute(
          `return document.querySelector('[data-slot="profile-create-submit"]')?.disabled === false;`,
        ),
      { description: "Create while the browser downloads" },
    );
    await app.clickSelector('[data-slot="profile-create-submit"]');
    await app.waitFor(async () => !(await present("#profile-name")), {
      description: "the dialog to close at once",
    });
    await app.waitForText(
      en.create.job.title.replace("{{name}}", "Draft profile"),
    );
    await app.waitForText(
      en.createProfile.version.createWhenReady.replace(
        "{{browser}}",
        "Wayfern",
      ),
    );
    await app.capture("new-surface-waiting-toast");
    await app.clickTextIn("[data-sonner-toast]", en.common.buttons.stop, {
      roles: ["button"],
    });
    await app.waitForText(
      en.create.job.stopped.replace("{{name}}", "Draft profile"),
    );
    assert.equal(
      (await app.invoke("list_browser_profiles")).some(
        (profile) => profile.name === "Draft profile",
      ),
      false,
    );
    // Edit opens the form again with what was typed.
    await app.clickTextIn("[data-sonner-toast]", en.common.buttons.edit, {
      roles: ["button"],
    });
    await app.waitFor(
      async () => (await value("#profile-name")) === "Draft profile",
      { description: "the form again, with its input" },
    );
    await closeNew();
    await download("cancelled");
  });
});

test("a found update waits while automatic updates are off; on, it downloads by itself and offers a restart", async () => {
  await withApp("ui-app-update", async (app) => {
    const update = (version, autoInstall) => ({
      current_version: "v0.35.1",
      new_version: version,
      release_notes: "",
      download_url: `https://github.com/donutbrowser/donutbrowser/releases/download/${version}/Donut_aarch64.dmg`,
      is_nightly: false,
      published_at: "2026-10-24T10:00:00Z",
      manual_update_required: false,
      release_page_url: `https://github.com/donutbrowser/donutbrowser/releases/tag/${version}`,
      repo_update: false,
      checksums_url: `https://github.com/donutbrowser/donutbrowser/releases/download/${version}/SHA256SUMS.txt`,
      asset_digest: null,
      auto_install: autoInstall,
    });
    const calls = (command) =>
      app.execute(
        `return (window.__donutStubbedCalls ?? []).filter((call) => call.command === arguments[0]);`,
        [command],
      );
    try {
      await stubCommand(app, "download_and_prepare_app_update", null);
      await stubCommand(app, "restart_application", null);

      // Automatic updates off: the toast asks, and nothing downloads.
      await app.invoke("plugin:event|emit", {
        event: "app-update-available",
        payload: update("v99.0.0", false),
      });
      await app.waitForText(
        en.about.update.available.replace("{{version}}", "v99.0.0"),
      );
      assert.equal((await calls("download_and_prepare_app_update")).length, 0);

      // On: it downloads at once, and the toast offers the restart when the
      // update is ready.
      await app.invoke("plugin:event|emit", {
        event: "app-update-available",
        payload: update("v99.0.1", true),
      });
      await app.waitFor(
        async () =>
          (await calls("download_and_prepare_app_update")).length === 1,
        { description: "the update downloads without a question" },
      );
      const [download] = await calls("download_and_prepare_app_update");
      assert.equal(download.payload.updateInfo.new_version, "v99.0.1");

      await app.invoke("plugin:event|emit", {
        event: "app-update-ready",
        payload: "v99.0.1",
      });
      await app.waitForText(en.appUpdate.toast.updateReady);
      await app.capture("app-update-ready");
      await app.clickText(en.appUpdate.toast.restartNow, {
        roles: ["button"],
      });
      await app.waitFor(
        async () => (await calls("restart_application")).length === 1,
        { description: "Restart now restarts the app" },
      );
    } finally {
      await restoreStubs(app);
    }
  });
});

test("the open-link dialog names the link, lists the profiles, and opens the chosen one", async () => {
  await withApp("ui-open-link", async (app) => {
    const beta = await createUiProfile(app, "Link Beta");
    await createUiProfile(app, "Link Alpha");
    const link = "https://example.com/pricing?plan=pro";
    const rows = () =>
      app.execute(`
      return [...document.querySelectorAll('[data-slot="profile-selector-option"]')]
        .map((row) => ({
          name: row.querySelector('.font-medium')?.textContent.trim(),
          selected: row.getAttribute('data-selected') === 'true',
        }));
    `);
    try {
      await stubCommand(app, "open_url_with_profile", null);
      await app.invoke("plugin:event|emit", {
        event: "show-profile-selector",
        payload: link,
      });
      await app.waitFor(async () => (await rows()).length === 2, {
        description: "profile rows",
      });
      const view = await app.execute(`
      const card = document.querySelector('[data-slot="profile-selector-link"]');
      const dialog = card.closest('[role="dialog"]');
      return {
        title: dialog.querySelector('h2')?.textContent.trim(),
        card: card.innerText,
        search: dialog.querySelectorAll('input').length,
        focused: dialog.contains(document.activeElement),
        width: dialog.getBoundingClientRect().width,
      };
    `);
      assert.equal(view.title, en.profileSelector.openLink);
      assert.match(view.card, /\bexample\b/);
      assert.match(view.card, /\/pricing\?plan=pro/);
      // A short list has no search field, and the list takes the keys.
      assert.equal(view.search, 0);
      assert.equal(view.focused, true);
      assert.ok(view.width <= 448, JSON.stringify(view));
      assert.deepEqual(await rows(), [
        { name: "Link Alpha", selected: true },
        { name: "Link Beta", selected: false },
      ]);
      await app.capture("open-link-dialog");

      await app.pressShortcut({ key: "\uE015" });
      await app.waitFor(async () => (await rows())[1]?.selected === true, {
        description: "ArrowDown selects the next profile",
      });
      await app.pressShortcut({ key: "\uE007" });
      await app.waitFor(
        async () =>
          !(await app.execute(
            `return Boolean(document.querySelector('[data-slot="profile-selector-link"]'));`,
          )),
        { description: "the dialog closes once the link is opened" },
      );
      const calls = await app.execute(
        `return (window.__donutStubbedCalls ?? []).filter((call) => call.command === 'open_url_with_profile');`,
      );
      assert.equal(calls.length, 1);
      assert.equal(calls[0].payload.profileId, beta.id);
      assert.equal(calls[0].payload.url, link);

      // A long list adds a search field that filters by name.
      for (const name of [
        "Link Gamma",
        "Link Delta",
        "Link Epsilon",
        "Link Zeta",
      ]) {
        await createUiProfile(app, name);
      }
      await app.invoke("plugin:event|emit", {
        event: "show-profile-selector",
        payload: "https://example.org/",
      });
      await app.waitFor(async () => (await rows()).length === 6, {
        description: "six profile rows",
      });
      assert.equal(
        await app.execute(
          `return document.activeElement === document.querySelector('[data-slot="profile-selector-link"]').closest('[role="dialog"]').querySelector('[cmdk-input]');`,
        ),
        true,
      );
      await app.fillSelector("[cmdk-input]", "eps");
      await app.waitFor(
        async () => {
          const shown = await rows();
          return shown.length === 1 && shown[0].name === "Link Epsilon";
        },
        { description: "search filters the list" },
      );
      await app.capture("open-link-dialog-search");
    } finally {
      await restoreStubs(app);
    }
  });
});

test("profile table filters, range selection, view settings, and keyboard edits work together", async () => {
  await withApp(
    "ui-table-controls",
    async (app) => {
      await app.session.command("POST", "/window/rect", {
        width: 1480,
        height: 900,
      });
      const profiles = [];
      for (let i = 0; i < 32; i++)
        profiles.push(
          await createUiProfile(app, `Table ${String(i + 1).padStart(2, "0")}`),
        );
      for (const profile of profiles.slice(0, 2))
        await app.invoke("update_profile_tags", {
          profileId: profile.id,
          tags: ["table-work"],
        });
      await app.waitFor(
        async () => (await tableRows(app, "profiles")).length >= 4,
        { description: "profile table rows" },
      );
      const chrome = await app.execute(
        `
        const root = document.querySelector('[data-table-id="profiles"]');
        const border = (node) => getComputedStyle(node).borderTopWidth;
        const filters = [...root.querySelectorAll('[data-slot="table-filters"] button')]
          .find((button) => button.textContent.trim() === arguments[0]);
        return {
          controls: [
            filters,
            root.querySelector('[data-slot="table-sort-trigger"]'),
            root.querySelector('[data-slot="table-view-trigger"]'),
          ].map(border),
          rowRules: [...root.querySelectorAll('tr[data-table-row] > td')]
            .filter((cell) => parseFloat(getComputedStyle(cell).borderBottomWidth) > 0).length,
        };
      `,
        [en.tables.filters],
      );
      assert.deepEqual(chrome.controls, ["0px", "0px", "0px"]);
      assert.equal(chrome.rowRules, 0, "rows are not divided by rules");
      assert.deepEqual(
        await offCenterSelectionControls(app, '[data-table-id="profiles"]'),
        [],
      );
      const row = (index) => `tr[data-table-row="${profiles[index].id}"]`;
      // A new profile is scrolled into view, so the last of the 32 leaves the
      // table at its end. Scroll back to the first row.
      await app.waitFor(
        () =>
          app.execute(
            `
            const root = document.querySelector('[data-table-id="profiles"]');
            if (root?.querySelector('table')?.getAttribute('aria-rowcount') !== "33") return false;
            root.querySelector('.scroll-fade').scrollTop = 0;
            return Boolean(root.querySelector(arguments[0]));
          `,
            [row(0)],
          ),
        { description: "the first profile row in view" },
      );
      await app.clickSelector(`${row(0)} [role="checkbox"]`);
      await tableShiftClick(app, `${row(3)} [role="checkbox"]`);
      await app.waitFor(
        () =>
          app.execute(
            `return document.querySelectorAll('tr[data-table-row][aria-selected="true"]').length === 4;`,
          ),
        { description: "Shift-click selects four rows" },
      );
      assert.equal(
        await app.execute(
          `return document.querySelector('[data-table-id="profiles"] thead [role="checkbox"]').getAttribute('data-state');`,
        ),
        "indeterminate",
      );
      assert.match(
        await app.execute(
          `return document.querySelector('[data-slot="table-action-bar"]').textContent;`,
        ),
        /4/,
      );
      const searchSelector = `input[placeholder="${en.header.searchPlaceholder}"]`;
      // Quoted: an unquoted "02" is its own term, which also prefix-matches
      // any profile whose random id starts with 02.
      await app.fillSelector(searchSelector, '"Table 02"');
      await app.waitFor(
        async () =>
          JSON.stringify(await tableRows(app, "profiles")) ===
          JSON.stringify([profiles[1].id]),
        { description: "profile text search" },
      );
      // The selection outlives the search; the bar counts what it hides.
      assert.ok(
        (
          await app.execute(
            `return document.querySelector('[data-slot="table-action-bar"]')?.textContent ?? "";`,
          )
        ).includes(
          en.dataTableActionBar.selectedHidden
            .replace("{{selected}}", "4")
            .replace("{{hidden}}", "3"),
        ),
        "the bar counts the selected rows the search hides",
      );
      await app.clickSelector(
        `[data-slot="table-action-bar"] [aria-label="${en.dataTableActionBar.clearSelection}"]`,
      );
      await app.waitFor(
        () =>
          app.execute(
            `return !document.querySelector('[data-slot="table-action-bar"]');`,
          ),
        { description: "clearing the selection removes the bar" },
      );
      const searchValue = () =>
        app.execute("return document.querySelector(arguments[0]).value;", [
          searchSelector,
        ]);
      const searchGhost = () =>
        app.execute(
          `return document.querySelector('[data-slot="profile-search-ghost"]')?.textContent ?? "";`,
        );
      const suggestionsOpen = () =>
        app.execute(
          `return Boolean(document.querySelector('[data-slot="profile-search-suggestions"]'));`,
        );
      await app.clickSelector(`[aria-label="${en.header.clearSearch}"]`);
      await app.waitFor(
        () =>
          app.execute(
            `return document.querySelectorAll('[data-slot="profile-search-suggestions"] [role="option"][data-suggestion-kind="example"]').length === arguments[0];`,
            [3],
          ),
        { description: "an emptied search lists example queries" },
      );
      await app.pressShortcut({ key: "\uE00C" });
      await app.waitFor(async () => !(await suggestionsOpen()), {
        description: "Escape closes the suggestions",
      });

      // Ghost completion: a field name, then a value from the profiles' tags.
      await app.fillSelector(searchSelector, "ta");
      await app.waitFor(async () => (await searchGhost()) === "g:", {
        description: "field name ghost text",
      });
      await app.pressShortcut({ key: "\uE004" });
      await app.waitFor(async () => (await searchValue()) === "tag:", {
        description: "Tab accepts the field name",
      });
      await app.waitFor(async () => (await searchGhost()) === "table-work", {
        description: "tag value ghost text",
      });
      await app.pressShortcut({ key: "\uE004" });
      await app.waitFor(
        async () =>
          (await searchValue()) === "tag:table-work " &&
          (await tableRows(app, "profiles")).length === 2,
        { description: "Tab accepts the tag value" },
      );
      const highlight = await app.execute(
        `
        const input = document.querySelector(arguments[0]);
        const layer = document.querySelector('[data-slot="profile-search-highlight"]');
        const field = [...layer.children].find((node) => node.textContent === "tag:");
        return {
          mirrored: layer.textContent === input.value,
          inputText: getComputedStyle(input).color,
          field: field ? getComputedStyle(field).color : null,
          value: getComputedStyle([...layer.children].find((node) => node.textContent === "table-work")).color,
        };
      `,
        [searchSelector],
      );
      assert.equal(highlight.mirrored, true, "the highlight mirrors the input");
      assert.equal(highlight.inputText, "rgba(0, 0, 0, 0)");
      assert.ok(highlight.field, "the field name is its own span");
      assert.notEqual(
        highlight.field,
        highlight.value,
        "field and value differ",
      );
      assert.equal(
        await suggestionsOpen(),
        false,
        "a finished term closes the list",
      );

      // Picking a value with the mouse, and with the arrow keys.
      await app.fillSelector(searchSelector, "tag:");
      const option =
        '[data-slot="profile-search-suggestions"] [role="option"][data-suggestion="table-work"]';
      await app.waitFor(
        () =>
          app.execute(
            "return document.querySelector(arguments[0])?.textContent === '2';",
            [`${option} [data-slot="profile-search-count"]`],
          ),
        { description: "tag value with its profile count" },
      );
      await app.clickSelector(option);
      await app.waitFor(
        async () =>
          (await searchValue()) === "tag:table-work " &&
          (await tableRows(app, "profiles")).length === 2,
        { description: "a clicked suggestion fills the value" },
      );
      await app.fillSelector(searchSelector, "tag:");
      await app.waitFor(suggestionsOpen, { description: "tag values listed" });
      await app.pressShortcut({ key: "\uE015" });
      await app.waitFor(
        () =>
          app.execute(
            "return document.getElementById(document.querySelector(arguments[0]).getAttribute('aria-activedescendant'))?.dataset.suggestion === 'table-work';",
            [searchSelector],
          ),
        { description: "ArrowDown chooses the first value" },
      );
      await app.pressShortcut({ key: "\uE007" });
      await app.waitFor(
        async () => (await searchValue()) === "tag:table-work ",
        {
          description: "Enter accepts the chosen suggestion",
        },
      );

      // A value the field cannot take is explained in the list.
      await app.fillSelector(searchSelector, "os:solaris");
      await app.waitFor(
        () =>
          app
            .execute(
              `return document.querySelector('[data-slot="profile-search-issue"]')?.textContent ?? "";`,
            )
            .then(
              (text) =>
                text ===
                en.search.issues.enum
                  .replace("{{field}}", "os:")
                  .replace("{{values}}", "macos, windows, linux"),
            ),
        { description: "an invalid enum value explains itself" },
      );

      // The syntax help inserts a field where the caret is.
      await app.clickSelector(`[aria-label="${en.header.clearSearch}"]`);
      await app.clickSelector(`[aria-label="${en.search.helpLabel}"]`);
      await app.clickSelector(
        '[data-slot="profile-search-help"] [data-search-field="group"]',
      );
      await app.waitFor(
        async () =>
          (await searchValue()) === "group:" &&
          (await app.execute(
            "return document.activeElement === document.querySelector(arguments[0]);",
            [searchSelector],
          )),
        { description: "the help inserts a field and returns to the box" },
      );
      await app.clickSelector(`[aria-label="${en.header.clearSearch}"]`);
      await app.pressShortcut({ key: "\uE00C" });
      await app.clickTextIn(
        '[data-table-id="profiles"] [data-slot="table-filters"]',
        en.tables.filters,
        { roles: ["button"] },
      );
      await app.clickSelector(
        `[cmdk-item][data-value="${en.profileTable.tagsHeader} table-work"]`,
      );
      await app.pressShortcut({ key: "Escape" });
      await app.waitFor(
        async () => (await tableRows(app, "profiles")).length === 2,
        { description: "visible tag filter" },
      );
      assert.match(
        await app.execute(
          `return document.querySelector('[data-slot="table-result-count"]').textContent;`,
        ),
        /2.*32/,
      );
      await app.clickTextIn(
        '[data-table-id="profiles"] [data-slot="table-filters"]',
        en.tables.clearFilters,
        { roles: ["button"] },
      );

      await app.clickSelector(
        '[data-table-id="profiles"] [data-slot="table-sort-trigger"]',
      );
      await app.clickText(en.tables.addSort, { roles: ["button"] });
      await app.clickSelector(
        `[data-sort-index="1"] button[aria-label="${en.tables.moveSortUp}"]`,
      );
      await app.pressShortcut({ key: "Escape" });
      await app.waitFor(
        async () =>
          (await app.invoke("get_table_preferences", { tableId: "profiles" }))
            .sorting[0].id === "created_at",
        { description: "ordered sort rules saved" },
      );
      assert.match(
        await app.execute(
          `return document.querySelector('[data-slot="table-sort-trigger"]').textContent;`,
        ),
        new RegExp(en.search.fields.created),
      );

      await app.clickSelector(
        '[data-table-id="profiles"] [data-slot="table-view-trigger"]',
      );
      await app.clickSelector("#table-visible-profiles-note");
      await app.clickSelector(`[aria-label="${en.tables.rowHeight}"]`);
      await app.clickText(en.tables.comfortable, { roles: ["option"] });
      await app.pressShortcut({ key: "Escape" });
      await app.waitFor(
        async () =>
          (await app.invoke("get_table_preferences", { tableId: "profiles" }))
            .density === "comfortable",
        { description: "comfortable rows saved" },
      );
      assert.equal(
        await app.execute(
          `return Boolean(document.querySelector('[data-table-column="note"]'));`,
        ),
        false,
      );
      assert.equal(
        await app.execute(
          `return Math.round(document.querySelector('tr[data-table-row]').getBoundingClientRect().height);`,
        ),
        48,
      );
      const resizeName = `[data-table-id="profiles"] [role="separator"][aria-label="${en.tables.resizeColumn.replace("{{column}}", en.common.labels.name)}"]`;
      const columnWidth = () =>
        app.execute(
          `return document.querySelector(arguments[0]).parentElement.getBoundingClientRect().width;`,
          [resizeName],
        );
      const initialWidth = await columnWidth();
      await app.execute(`document.querySelector(arguments[0]).focus();`, [
        resizeName,
      ]);
      await app.pressShortcut({ key: "\uE014" });
      await app.waitFor(
        async () =>
          (await app.invoke("get_table_preferences", { tableId: "profiles" }))
            .sizing.name > 48,
        { description: "keyboard column resize saved" },
      );
      const saved = await app.invoke("get_table_preferences", {
        tableId: "profiles",
      });
      assert.ok(Math.abs((await columnWidth()) - initialWidth - 16) < 2);
      assert.ok(Math.abs((await columnWidth()) - saved.sizing.name) < 2);
      await app.capture("table-controls-wide");
      await app.restart();
      await app.waitFor(
        () =>
          app.execute(
            `return document.querySelector('tr[data-table-row]')?.getBoundingClientRect().height === 48;`,
          ),
        { description: "saved view restored after restart" },
      );
      assert.deepEqual(
        await app.invoke("get_table_preferences", { tableId: "profiles" }),
        saved,
      );
      assert.ok(Math.abs((await columnWidth()) - saved.sizing.name) < 2);

      await app.clickSelector(
        '[data-table-id="profiles"] [data-slot="table-view-trigger"]',
      );
      await app.clickText(en.tables.resetView, { roles: ["button"] });
      await app.pressShortcut({ key: "Escape" });
      await app.waitFor(
        () =>
          app.execute(
            `return document.querySelector('tr[data-table-row]')?.getBoundingClientRect().height === 36;`,
          ),
        { description: "default view restored" },
      );
      await app.session.command("POST", "/window/rect", {
        width: 1280,
        height: 500,
      });
      await app.waitFor(
        () =>
          app.execute(`return !document.querySelector(arguments[0]);`, [
            row(24),
          ]),
        { description: "keyboard target starts outside the rendered rows" },
      );
      await app.execute(`document.querySelector(arguments[0]).focus();`, [
        `${row(0)} [data-table-column="name"]`,
      ]);
      for (let i = 0; i < 24; i++) {
        await app.pressShortcut({ key: "\uE015" });
        await app.waitFor(
          () =>
            app.execute(
              `return document.activeElement?.closest('tr')?.dataset.tableRow === arguments[0];`,
              [profiles[i + 1].id],
            ),
          { description: `keyboard row ${i + 2}` },
        );
      }
      await app.waitFor(
        () =>
          app.execute(
            `return document.activeElement?.closest('tr')?.dataset.tableRow === arguments[0];`,
            [profiles[24].id],
          ),
        { description: "keyboard crosses the virtual row boundary" },
      );
      await app.pressShortcut({ key: "\uE032" });
      await app.fillSelector(`${row(24)} input`, "Table renamed by keyboard");
      await app.pressShortcut({ key: "\uE006" });
      await app.waitFor(
        async () =>
          (await app.invoke("list_browser_profiles")).find(
            (profile) => profile.id === profiles[24].id,
          )?.name === "Table renamed by keyboard",
        { description: "F2 edit saved through the backend" },
      );
      await app.session.command("POST", "/window/rect", {
        width: 640,
        height: 600,
      });
      await app.capture("table-controls-narrow");
      assert.equal(
        await app.execute(
          `return document.documentElement.scrollWidth <= innerWidth;`,
        ),
        true,
        "controls do not widen the window",
      );
      await app.clickSelector(
        '[data-table-id="profiles"] thead [role="checkbox"]',
      );
      await app.waitFor(
        () =>
          app.execute(
            `
            const scroll = document.querySelector('[data-table-id="profiles"] .scroll-fade');
            scroll.scrollTop = scroll.scrollHeight;
            const rows = [...scroll.querySelectorAll('tr[data-table-row]')];
            const bar = document.querySelector('[data-slot="table-action-bar"]');
            return rows.at(-1)?.dataset.tableRow === arguments[0] &&
              rows.at(-1).getBoundingClientRect().bottom <= bar?.getBoundingClientRect().top - 4;
          `,
            [profiles[24].id],
          ),
        { description: "last row clears the wrapped bulk action bar" },
      );
      await app.capture("table-controls-narrow-selection");
    },
    { seedDownloadedBrowser: true },
  );
});

test("group tabs, the Groups page, and profile rows keep a dragged order across a restart", async () => {
  await withApp("ui-custom-order", async (app) => {
    await app.session.command("POST", "/window/rect", {
      width: 1480,
      height: 900,
    });
    const groups = [];
    for (const name of ["Order A", "Order B", "Order C"])
      groups.push(await app.invoke("create_profile_group", { name }));
    const [a, b, c] = groups.map((group) => group.id);
    const profiles = [];
    for (const name of ["Row 1", "Row 2", "Row 3"])
      profiles.push(await createUiProfile(app, name));
    const [p1, p2, p3] = profiles.map((profile) => profile.id);
    const left = "\uE012";
    const up = "\uE013";
    const down = "\uE015";
    const tab = (id) => `[data-profile-group-drop="${id}"]`;
    const tabs = () =>
      app.execute(
        `return [...document.querySelectorAll('[data-slot="profile-group-strip"] [data-profile-group-drop]')].map((tab) => tab.dataset.profileGroupDrop);`,
      );
    const waitForOrder = (read, expected, description) =>
      app.waitFor(
        async () => JSON.stringify(await read()) === JSON.stringify(expected),
        { description },
      );
    const pointer = (actions) =>
      app.session.command("POST", "/actions", {
        actions: [
          {
            type: "pointer",
            id: "custom-order-pointer",
            parameters: { pointerType: "mouse" },
            actions,
          },
        ],
      });
    const center = (selector) =>
      app.execute(
        `const rect = document.querySelector(arguments[0]).getBoundingClientRect();
         return { x: Math.round(rect.left + rect.width / 2), y: Math.round(rect.top + rect.height / 2), height: rect.height, width: rect.width };`,
        [selector],
      );

    await waitForOrder(tabs, [a, b, c], "group tabs in the order made");
    // Alt+Shift+Left moves the focused tab; "All" stays first.
    await app.execute(`document.querySelector(arguments[0]).focus();`, [
      tab(c),
    ]);
    await app.pressShortcut({ key: left, alt: true, shift: true });
    await app.pressShortcut({ key: left, alt: true, shift: true });
    await waitForOrder(tabs, [c, a, b], "the focused tab moved to the front");
    assert.equal(
      await app.execute(
        `return document.activeElement?.dataset.profileGroupDrop ?? null;`,
      ),
      c,
      "the moved tab keeps the focus",
    );
    assert.equal(
      await app.execute(
        `return document.querySelector('[data-slot="profile-group-strip"] button')?.textContent.startsWith(arguments[0]);`,
        [en.groups.all],
      ),
      true,
      "All stays the first tab",
    );
    // The tabs glide to their new places before their positions count.
    await app.waitFor(
      () =>
        app.execute(
          `return [...document.querySelectorAll('[data-slot="profile-group-strip"] [data-profile-group-drop]')].every((tab) => getComputedStyle(tab).transform === "none");`,
        ),
      { description: "the group tabs at rest" },
    );
    // A tab dragged onto its neighbour takes its place, like a browser tab.
    const from = await center(tab(b));
    const to = await center(tab(a));
    try {
      await pointer([
        { type: "pointerMove", x: from.x, y: from.y, origin: "viewport" },
        { type: "pointerDown", button: 0 },
        { type: "pause", duration: 50 },
        {
          type: "pointerMove",
          x: to.x - Math.round(to.width / 2),
          y: to.y,
          duration: 300,
          origin: "viewport",
        },
        { type: "pause", duration: 100 },
        { type: "pointerUp", button: 0 },
      ]);
    } finally {
      await app.session.command("DELETE", "/actions");
    }
    await waitForOrder(tabs, [c, b, a], "the dragged tab took its place");
    await app.waitFor(
      async () =>
        JSON.stringify(
          (await app.invoke("get_table_preferences", { tableId: "groups" }))
            .row_order,
        ) === JSON.stringify([c, b, a]),
      { description: "the tab order saved" },
    );
    // Mod+1..9 follow the tabs: Mod+2 is now the first group tab.
    await app.pressShortcut({
      key: "2",
      ...(process.platform === "darwin" ? { meta: true } : { ctrl: true }),
    });
    await app.waitFor(
      () =>
        app.execute(
          `return document.querySelector(arguments[0])?.getAttribute("aria-current") === "true";`,
          [tab(c)],
        ),
      { description: "Mod+2 selects the first group tab" },
    );
    await app.clickSelector('[data-slot="profile-group-strip"] button');

    // The Groups page shows the same order, and its rows move the tabs.
    await app.clickSelector(`[aria-label="${en.rail.groups}"]`);
    await waitForOrder(
      () => tableRows(app, "groups"),
      [c, b, a],
      "the Groups page follows the tabs",
    );
    await app.execute(`document.querySelector(arguments[0]).focus();`, [
      `[data-table-id="groups"] tr[data-table-row="${c}"] [data-table-column="name"]`,
    ]);
    await app.pressShortcut({ key: down, alt: true, shift: true });
    await waitForOrder(
      () => tableRows(app, "groups"),
      [b, c, a],
      "Alt+Shift+Down moves the focused group row",
    );
    await app.clickSelector(`[aria-label="${en.rail.profiles}"]`);
    await waitForOrder(tabs, [b, c, a], "the tabs follow the Groups page");

    // Profile rows: a custom order replaces the column sort.
    const profileRows = () => tableRows(app, "profiles");
    await waitForOrder(profileRows, [p1, p2, p3], "profiles sorted by name");
    await app.execute(`document.querySelector(arguments[0]).focus();`, [
      `tr[data-table-row="${p3}"] [data-table-column="name"]`,
    ]);
    await app.pressShortcut({ key: up, alt: true, shift: true });
    await waitForOrder(
      profileRows,
      [p1, p3, p2],
      "Alt+Shift+Up moves the focused profile row",
    );
    // The grip drags a row into the gap below another one, once the rows
    // stand where the move put them.
    await app.waitFor(
      () =>
        app.execute(
          `const top = (id) => document.querySelector('tr[data-table-row="' + id + '"]').getBoundingClientRect().top;
           return top(arguments[1]) - top(arguments[0]) >= document.querySelector('tr[data-table-row="' + arguments[0] + '"]').getBoundingClientRect().height - 1;`,
          [p3, p2],
        ),
      { description: "the moved rows to settle" },
    );
    const handle = await center(
      `[data-slot="profile-drag-handle"][data-profile-id="${p1}"]`,
    );
    const target = await center(`tr[data-table-row="${p2}"]`);
    try {
      await pointer([
        { type: "pointerMove", x: handle.x, y: handle.y, origin: "viewport" },
        { type: "pointerDown", button: 0 },
        { type: "pause", duration: 50 },
        {
          type: "pointerMove",
          x: handle.x + 24,
          y: target.y + Math.round(target.height / 4),
          duration: 250,
          origin: "viewport",
        },
      ]);
      await app.waitFor(
        () =>
          app.execute(
            `return document.querySelector(arguments[0])?.dataset.dropEdge === "after";`,
            [`tr[data-table-row="${p2}"]`],
          ),
        { description: "a line marks the gap under the target row" },
      );
      await app.capture("profile-row-reorder");
      await pointer([{ type: "pointerUp", button: 0 }]);
    } finally {
      await app.session.command("DELETE", "/actions");
    }
    await waitForOrder(profileRows, [p3, p2, p1], "the dragged row dropped");
    assert.equal(
      await app.execute(
        `return document.querySelectorAll("[data-drop-edge]").length;`,
      ),
      0,
      "the gap line leaves with the drop",
    );
    let saved;
    await app.waitFor(
      async () => {
        saved = await app.invoke("get_table_preferences", {
          tableId: "profiles",
        });
        return JSON.stringify(saved.row_order) === JSON.stringify([p3, p2, p1]);
      },
      { description: "the dragged order saved" },
    );
    assert.deepEqual(saved.sorting, [], "a dragged order clears the sort");
    assert.deepEqual(
      (await app.invoke("list_browser_profiles")).map(
        (profile) => profile.group_id ?? null,
      ),
      [null, null, null],
      "a drop between rows never moves a profile to a group",
    );

    await app.restart();
    await waitForOrder(tabs, [b, c, a], "the tab order after a restart");
    await waitForOrder(
      profileRows,
      [p3, p2, p1],
      "the profile order after a restart",
    );
    // A profile made later goes last.
    const p4 = (await createUiProfile(app, "Row 0")).id;
    await waitForOrder(
      profileRows,
      [p3, p2, p1, p4],
      "a new profile goes last",
    );
  });
});

test("a proxy with a change-IP link offers Change IP on its row", async () => {
  await withApp("ui-proxy-rotation", async (app) => {
    const linked = await app.invoke("create_stored_proxy", {
      name: "Rotating mobile proxy",
      proxySettings: {
        proxy_type: "http",
        host: "127.0.0.1",
        port: 9,
        username: null,
        password: null,
      },
    });
    await app.invoke("set_proxy_rotation_url", {
      proxyId: linked.id,
      rotationUrl: `${process.env.DONUT_E2E_FIXTURE_URL}/change-ip?key=ui`,
    });
    const plain = await app.invoke("create_stored_proxy", {
      name: "Static proxy",
      proxySettings: {
        proxy_type: "http",
        host: "127.0.0.1",
        port: 9,
        username: null,
        password: null,
      },
    });
    // Mod+Shift+N opens Network; plain Mod+N makes a new profile.
    await app.pressShortcut({
      key: "n",
      shift: true,
      ...(process.platform === "darwin" ? { meta: true } : { ctrl: true }),
    });
    await app.waitFor(
      async () => (await tableRows(app, "proxies")).length === 2,
      { description: "proxy table" },
    );
    const rotateIn = (id) =>
      `[data-table-id="proxies"] tr[data-table-row="${id}"] [data-slot="proxy-rotate"]`;
    assert.equal(
      await app.execute(
        "return Boolean(document.querySelector(arguments[0]));",
        [rotateIn(plain.id)],
      ),
      false,
      "a proxy without a link has no Change IP action",
    );
    await app.clickSelector(rotateIn(linked.id));
    await app.waitForText(
      en.proxies.rotation.requested.replace("{{name}}", linked.name),
    );
    await app.capture("proxy-rotation-requested");
  });
});

test("a proxy connects through another one from the form and from a selection", async () => {
  await withApp("ui-proxy-chain", async (app) => {
    const settings = { proxy_type: "http", host: "127.0.0.1", port: 9 };
    const proxies = {};
    for (const name of ["Entry", "Exit A", "Exit B"]) {
      proxies[name] = await app.invoke("create_stored_proxy", {
        name,
        proxySettings: settings,
      });
    }
    await app.pressShortcut({
      key: "n",
      shift: true,
      ...(process.platform === "darwin" ? { meta: true } : { ctrl: true }),
    });
    await app.waitFor(
      async () => (await tableRows(app, "proxies")).length === 3,
      { description: "proxy table" },
    );
    const row = (name) =>
      `[data-table-id="proxies"] tr[data-table-row="${proxies[name].id}"]`;
    const through = (name) =>
      app.execute(
        "return document.querySelector(arguments[0])?.textContent ?? null;",
        [`${row(name)} [data-slot="proxy-through"]`],
      );
    const saved = async (name) =>
      (await app.invoke("get_stored_proxies")).find(
        (proxy) => proxy.id === proxies[name].id,
      ).via_proxy_id;
    const choose = async (trigger, name) => {
      await app.clickSelector(trigger);
      await app.clickText(name, { roles: ["option"] });
    };

    await app.clickText("Exit A");
    await app.waitForText(en.proxies.chain.hint);
    await choose("#proxy-connect-through", "Entry");
    await app.capture("proxy-chain-form");
    await app.clickTextIn('[role="dialog"]', en.proxies.edit);
    await app.waitFor(
      async () => (await saved("Exit A")) === proxies.Entry.id,
      {
        description: "the first proxy saved",
      },
    );
    await app.waitFor(
      async () =>
        (await through("Exit A")) ===
        en.proxies.chain.through.replace("{{name}}", "Entry"),
      { description: "the row says what it connects through" },
    );

    for (const name of ["Exit A", "Exit B"]) {
      await app.clickSelector(`${row(name)} [role="checkbox"]`);
    }
    await app.clickSelector('[data-slot="proxy-connect-through"]');
    await app.waitForText(en.proxies.chain.bulkHint);
    await choose("#bulk-connect-through", "Entry");
    await app.capture("proxy-chain-selection");
    await app.clickTextIn('[role="dialog"]', en.common.buttons.save);
    await app.waitFor(
      async () => (await saved("Exit B")) === proxies.Entry.id,
      {
        description: "the first proxy saved for the selection",
      },
    );
    await app.waitForText(en.proxies.chain.saved.replace("{{changed}}", "2"));
    await app.waitFor(
      () => app.execute(`return !document.querySelector('[role="dialog"]')`),
      { description: "the dialog closed" },
    );
    await app.capture("proxy-chain-table");
  });
});

test("management tables share search, filters, selection, and saved views", async () => {
  await withApp("ui-management-tables", async (app) => {
    const proxies = [];
    for (const [name, protocol] of [
      ["Table proxy Alpha", "http"],
      ["Table proxy Beta", "socks5"],
      ["Table proxy Gamma", "http"],
    ])
      proxies.push(
        await app.invoke("create_stored_proxy", {
          name,
          proxySettings: {
            proxy_type: protocol,
            host: "127.0.0.1",
            port: 9,
            username: null,
            password: null,
          },
        }),
      );
    await app.invoke("create_profile_group", { name: "Table group Alpha" });
    await app.invoke("create_profile_group", { name: "Table group Beta" });
    // Mod+Shift+N opens Network; plain Mod+N makes a new profile.
    await app.pressShortcut({
      key: "n",
      shift: true,
      ...(process.platform === "darwin" ? { meta: true } : { ctrl: true }),
    });
    await app.waitFor(
      async () => (await tableRows(app, "proxies")).length === 3,
      { description: "proxy table" },
    );
    assert.deepEqual(
      await offCenterSelectionControls(app, '[data-table-id="proxies"]'),
      [],
    );
    const proxyRowHeight = () =>
      app.execute(
        `return document.querySelector('[data-table-id="proxies"] tr[data-table-row]')?.getBoundingClientRect().height;`,
      );
    await app.clickSelector(
      `[data-table-id="proxies"] tr[data-table-row="${proxies[0].id}"] [role="checkbox"]`,
    );
    await tableShiftClick(
      app,
      `[data-table-id="proxies"] tr[data-table-row="${proxies[2].id}"] [role="checkbox"]`,
    );
    await app.waitFor(
      () =>
        app.execute(
          `return document.querySelectorAll('[data-table-id="proxies"] tr[aria-selected="true"]').length === 3;`,
        ),
      { description: "management range selection" },
    );
    await app.fillSelector(
      `[data-table-id="proxies"] input[aria-label="${en.tables.search}"]`,
      "Beta",
    );
    await app.waitFor(
      async () => (await tableRows(app, "proxies")).length === 1,
      { description: "proxy search" },
    );
    // A search keeps the selection, and the bar counts the rows it hides.
    await app.waitFor(
      () =>
        app.execute(
          `return document.querySelector('[data-slot="table-action-bar"] [data-slot="table-selection-count"] .sr-only')?.textContent === arguments[0];`,
          [
            en.dataTableActionBar.selectedHidden
              .replace("{{selected}}", "3")
              .replace("{{hidden}}", "2"),
          ],
        ),
      { description: "selection kept through the search" },
    );
    await app.clickSelector(
      `[data-slot="table-action-bar"] [aria-label="${en.dataTableActionBar.clearSelection}"]`,
    );
    await app.waitFor(
      () =>
        app.execute(
          `return !document.querySelector('[data-slot="table-action-bar"]');`,
        ),
      { timeoutMs: 2000, description: "selection cleared" },
    );
    await app.fillSelector(
      `[data-table-id="proxies"] input[aria-label="${en.tables.search}"]`,
      "no such row",
    );
    await app.waitForText(en.tables.noResults);
    await app.clickTextIn(
      '[data-table-id="proxies"] tbody',
      en.tables.clearFilters,
      { roles: ["button"] },
    );
    assert.equal((await tableRows(app, "proxies")).length, 3);
    await app.clickTextIn(
      '[data-table-id="proxies"] [data-slot="table-filters"]',
      en.tables.filters,
      { roles: ["button"] },
    );
    await app.clickSelector(
      `[cmdk-item][data-value="${en.proxies.management.protocolCol} HTTP"]`,
    );
    await app.pressShortcut({ key: "Escape" });
    await app.waitFor(
      async () => (await tableRows(app, "proxies")).length === 2,
      { description: "proxy protocol facet" },
    );
    await app.clickSelector(
      '[data-table-id="proxies"] [data-slot="table-view-trigger"]',
    );
    await app.clickSelector("#table-visible-proxies-hostPort");
    await app.pressShortcut({ key: "Escape" });
    await app.waitFor(
      async () =>
        (await app.invoke("get_table_preferences", { tableId: "proxies" }))
          .visibility.hostPort === false,
      { description: "management columns saved" },
    );
    assert.equal(await proxyRowHeight(), 36);
    await app.clickSelector(
      '[data-table-id="proxies"] [data-slot="table-view-trigger"]',
    );
    await app.clickSelector(`[aria-label="${en.tables.rowHeight}"]`);
    await app.clickText(en.tables.comfortable, { roles: ["option"] });
    await app.pressShortcut({ key: "Escape" });
    await app.waitFor(async () => (await proxyRowHeight()) === 48, {
      description: "management row height changes",
    });
    await app.capture("management-table-controls");
    await app.clickSelector(`[aria-label="${en.rail.groups}"]`);
    await app.waitFor(
      async () => (await tableRows(app, "groups")).length === 2,
      { description: "group table" },
    );
    await app.fillSelector(
      `[data-table-id="groups"] input[aria-label="${en.tables.search}"]`,
      "Beta",
    );
    await app.waitFor(
      async () => (await tableRows(app, "groups")).length === 1,
      { description: "group search" },
    );
    await app.invoke("create_vpn_config_manual", {
      name: "Table VPN Alpha",
      vpnType: "WireGuard",
      configData: wireGuardFixture(),
    });
    await app.invoke("create_vpn_config_manual", {
      name: "Table VPN Beta",
      vpnType: "WireGuard",
      configData: wireGuardFixture(),
    });
    await app.clickSelector(`[aria-label="${en.rail.network}"]`);
    await app.clickText(en.proxies.management.tabVpns, {
      roles: ["tab"],
      exact: false,
    });
    await app.waitFor(async () => (await tableRows(app, "vpns")).length === 2, {
      description: "VPN table",
    });
    await app.fillSelector(
      `[data-table-id="vpns"] input[aria-label="${en.tables.search}"]`,
      "Beta",
    );
    await app.waitFor(async () => (await tableRows(app, "vpns")).length === 1, {
      description: "VPN search",
    });
    await app.invoke("add_extension", {
      name: "Table extension",
      fileName: "fixture.zip",
      fileData: [...Buffer.from(extensionZipBase64(), "base64")],
    });
    await app.invoke("create_extension_group", {
      name: "Table extension group Alpha",
    });
    await app.invoke("create_extension_group", {
      name: "Table extension group Beta",
    });
    await app.clickSelector(`[aria-label="${en.rail.extensions}"]`);
    await app.waitFor(
      async () => (await tableRows(app, "extensions")).length === 1,
      { description: "extension table" },
    );
    await app.fillSelector(
      `[data-table-id="extensions"] input[aria-label="${en.tables.search}"]`,
      "no such extension",
    );
    await app.waitForText(en.tables.noResults);
    await app.clickTextIn(
      '[data-table-id="extensions"] tbody',
      en.tables.clearFilters,
      { roles: ["button"] },
    );
    await app.clickText(en.extensions.groupsTab, {
      roles: ["tab"],
      exact: false,
    });
    await app.waitFor(
      async () => (await tableRows(app, "extensionGroups")).length === 2,
      { description: "extension group table" },
    );
    await app.fillSelector(
      `[data-table-id="extensionGroups"] input[aria-label="${en.tables.search}"]`,
      "Beta",
    );
    await app.waitFor(
      async () => (await tableRows(app, "extensionGroups")).length === 1,
      { description: "extension group search" },
    );
  });
});

test("network bulk actions act on every row the filters match", async () => {
  await withApp("ui-network-bulk", async (app) => {
    const proxies = [];
    for (const name of ["Bulk proxy A", "Bulk proxy B", "Bulk proxy C"])
      proxies.push(
        await app.invoke("create_stored_proxy", {
          name,
          proxySettings: {
            proxy_type: "http",
            host: "127.0.0.1",
            port: 9,
            username: null,
            password: null,
          },
        }),
      );
    const [a, b, c] = proxies;
    const profile = await createUiProfile(app, "Bulk proxy user");
    await app.invoke("update_profile_proxy", {
      profileId: profile.id,
      proxyId: c.id,
    });
    await app.pressShortcut({
      key: "n",
      shift: true,
      ...(process.platform === "darwin" ? { meta: true } : { ctrl: true }),
    });
    await app.waitFor(
      async () => (await tableRows(app, "proxies")).length === 3,
      { description: "proxy table" },
    );
    const chooseFilter = async (facet, option) => {
      await app.clickTextIn(
        '[data-table-id="proxies"] [data-slot="table-filters"]',
        en.tables.filters,
        { roles: ["button"] },
      );
      await app.clickSelector(`[cmdk-item][data-value="${facet} ${option}"]`);
      await app.pressShortcut({ key: "Escape" });
    };
    const selectionLabel = () =>
      app.execute(
        `return document.querySelector('[data-slot="table-action-bar"] [data-slot="table-selection-count"] .sr-only')?.textContent ?? "";`,
      );
    const barAction = (label) =>
      `[data-slot="table-action-bar"] [aria-label="${label}"]`;

    // Everything not in use: filter, then select all that match.
    await chooseFilter(en.proxies.management.usage, en.entities.filters.unused);
    await app.waitFor(
      async () =>
        (await tableRows(app, "proxies")).sort().join() ===
        [a.id, b.id].sort().join(),
      { description: "usage filter" },
    );
    await app.clickSelector(
      '[data-table-id="proxies"] thead [role="checkbox"]',
    );
    await app.waitFor(
      async () =>
        (await selectionLabel()) ===
        en.dataTableActionBar.selected.replace("{{count}}", "2"),
      { description: "every matching row selected" },
    );

    // Invert picks the rest of the list, which the filter hides.
    await app.clickSelector(
      '[data-slot="table-action-bar"] [data-slot="table-invert-selection"]',
    );
    await app.waitFor(
      async () =>
        (await selectionLabel()) ===
        en.dataTableActionBar.selectedHidden
          .replace("{{selected}}", "1")
          .replace("{{hidden}}", "1"),
      { description: "inverted selection" },
    );
    await app.clickSelector(
      '[data-slot="table-action-bar"] [data-slot="table-invert-selection"]',
    );
    await app.waitFor(
      async () =>
        (await selectionLabel()) ===
        en.dataTableActionBar.selected.replace("{{count}}", "2"),
      { description: "selection inverted back" },
    );

    // A bulk check runs behind one toast and reports the tally once.
    await app.clickSelector(barAction(en.proxies.management.checkSelected));
    await app.waitForText(
      en.proxies.management.checkSummary
        .replace("{{passed}}", "0")
        .replace("{{failed}}", "2"),
      90_000,
    );

    // The check result is a filter: only the checked rows are Invalid.
    await app.clickSelector(
      `[data-table-id="proxies"] [data-slot="table-filters"] [aria-label="${en.tables.removeFilter.replace("{{filter}}", `${en.proxies.management.usage}: ${en.entities.filters.unused}`)}"]`,
    );
    await app.waitFor(
      async () => (await tableRows(app, "proxies")).length === 3,
      { description: "usage filter removed" },
    );
    await chooseFilter(en.common.labels.status, en.entities.check.invalid);
    await app.waitFor(
      async () =>
        (await tableRows(app, "proxies")).sort().join() ===
        [a.id, b.id].sort().join(),
      { description: "status filter" },
    );
    await app.capture("network-bulk-filters");

    // One delete for the whole selection, with Undo.
    await app.clickSelector(barAction(en.common.buttons.delete));
    await app.waitForText(en.trash.movedMany_other.replace("{{count}}", "2"));
    await app.waitFor(
      async () =>
        (await app.invoke("get_stored_proxies"))
          .map((proxy) => proxy.id)
          .join() === c.id,
      { description: "selection deleted" },
    );
    assert.deepEqual(
      (await app.invoke("list_trashed_entities"))
        .map((entry) => entry.id)
        .sort(),
      [a.id, b.id].sort(),
    );
  });
});

async function dismissSurface(app) {
  await app.pressShortcut({ key: "Escape" });
  await new Promise((resolve) => setTimeout(resolve, 100));
}

async function themeSnapshot(app) {
  return app.execute(
    `
      const root = document.documentElement;
      const rootStyle = getComputedStyle(root);
      const bodyStyle = getComputedStyle(document.body);
      const variables = arguments[0];
      return {
        mode: root.classList.contains("light")
          ? "light"
          : root.classList.contains("dark")
            ? "dark"
            : "unset",
        inline: Object.fromEntries(
          variables.map((key) => [key, root.style.getPropertyValue(key).trim()])
        ),
        resolved: Object.fromEntries(
          variables.map((key) => [key, rootStyle.getPropertyValue(key).trim()])
        ),
        bodyBackground: bodyStyle.backgroundColor,
        bodyForeground: bodyStyle.color,
      };
    `,
    [THEME_VARIABLES],
  );
}

async function waitForTheme(app, predicate, description) {
  return app.waitFor(
    async () => {
      const snapshot = await themeSnapshot(app);
      return predicate(snapshot) ? snapshot : false;
    },
    { description },
  );
}

function themeVariablesEqual(actual, expected) {
  return THEME_VARIABLES.every(
    (key) => actual[key]?.toLowerCase() === expected[key]?.toLowerCase(),
  );
}

async function applyThemeForContrastAudit(app, theme) {
  await app.execute(
    `
      // This audit reads settled colour tokens, not the animation between
      // them. Tab triggers carry "transition-colors duration-150" and start
      // from --muted-foreground, so a computed style sampled mid-transition
      // returns an intermediate colour and the assertion fails on whichever
      // theme the machine happened to be slow on. Kill transitions for the
      // duration of the audit rather than racing them with a fixed sleep.
      let freeze = document.getElementById("donut-e2e-freeze-transitions");
      if (!freeze) {
        freeze = document.createElement("style");
        freeze.id = "donut-e2e-freeze-transitions";
        freeze.textContent =
          "*, *::before, *::after { transition: none !important; animation: none !important; }";
        document.head.appendChild(freeze);
      }

      const [colors, derived, mode] = arguments;
      const root = document.documentElement;
      root.classList.remove("light", "dark");
      root.classList.add(mode);
      for (const [key, value] of Object.entries({ ...colors, ...derived })) {
        root.style.setProperty(key, value, "important");
      }
    `,
    [theme.colors, getDerivedThemeColors(theme.colors), theme.mode],
  );
  // One frame is enough once transitions are off; the value cannot drift after
  // style recalculation.
  await app.execute(
    `return new Promise((resolve) => requestAnimationFrame(() => requestAnimationFrame(() => resolve(true))));`,
  );
}

async function animatedTabContrastSnapshot(app) {
  return app.execute(`
    const rootStyle = getComputedStyle(document.documentElement);
    const triggers = [
      ...document.querySelectorAll('[data-slot="animated-tabs-trigger"]'),
    ];
    const active = triggers.find(
      (trigger) => trigger.getAttribute("data-state") === "active",
    );
    const inactive = triggers.find(
      (trigger) => trigger.getAttribute("data-state") === "inactive",
    );
    const content = (trigger) =>
      [...(trigger?.children ?? [])].filter(
        (child) =>
          child.getAttribute("data-slot") !== "animated-tabs-indicator",
      );
    const activeContent = content(active);
    const inactiveContent = content(inactive);
    const indicator = active?.querySelector(
      '[data-slot="animated-tabs-indicator"]',
    );
    // The fill is a tint, so paint it over the page to read its color.
    const painted = (...layers) => {
      const canvas = document.createElement("canvas");
      canvas.width = canvas.height = 1;
      const context = canvas.getContext("2d", { willReadFrequently: true });
      for (const node of layers) {
        context.fillStyle = getComputedStyle(node).backgroundColor;
        context.fillRect(0, 0, 1, 1);
      }
      const [r, g, b] = context.getImageData(0, 0, 1, 1).data;
      return "rgb(" + r + ", " + g + ", " + b + ")";
    };
    return {
      mode: document.documentElement.classList.contains("light")
        ? "light"
        : "dark",
      background: rootStyle.getPropertyValue("--background").trim(),
      foreground: rootStyle.getPropertyValue("--foreground").trim(),
      mutedForeground: rootStyle
        .getPropertyValue("--muted-foreground")
        .trim(),
      activeTitle: activeContent[0]
        ? getComputedStyle(activeContent[0]).color
        : null,
      activeCount: activeContent[1]
        ? getComputedStyle(activeContent[1]).color
        : null,
      activeBackground: indicator ? painted(document.body, indicator) : null,
      inactiveTitle: inactiveContent[0]
        ? getComputedStyle(inactiveContent[0]).color
        : null,
      inactiveCount: inactiveContent[1]
        ? getComputedStyle(inactiveContent[1]).color
        : null,
    };
  `);
}

function assertColorEquals(actual, expected, description) {
  assert.ok(actual, `${description} is missing`);
  assert.equal(Color(actual).hex(), Color(expected).hex(), description);
}

function assertContrast(foreground, background, minimum, description) {
  assert.ok(foreground, `${description} foreground is missing`);
  assert.ok(background, `${description} background is missing`);
  const ratio = Color(foreground).contrast(Color(background));
  assert.ok(
    ratio >= minimum,
    `${description} is ${ratio.toFixed(2)}:1; expected at least ${minimum}:1`,
  );
}

/** Open a select and press one of its options. */
async function pressSelectOption(app, triggerSelector, option) {
  await app.waitFor(
    () =>
      app.execute(
        `const trigger = document.querySelector(arguments[0]);
         if (!trigger || trigger.matches(":disabled")) return false;
         trigger.focus();
         return document.activeElement === trigger;`,
        [triggerSelector],
      ),
    { description: `enabled select ${triggerSelector}` },
  );
  await app.pressShortcut({ key: "\uE007" });
  await app.waitFor(
    () =>
      app.execute(
        `const option = [...document.querySelectorAll('[role="option"]')].find(node => node.textContent.trim() === arguments[0]);
         option?.focus();
         return option && document.activeElement === option;`,
        [option],
      ),
    { description: `select option ${option}` },
  );
  await app.pressShortcut({ key: "\uE007" });
}

async function chooseSelectOption(app, triggerSelector, option) {
  await pressSelectOption(app, triggerSelector, option);
  await app.waitFor(
    () =>
      app.execute(
        `return document.querySelector(arguments[0])?.textContent.includes(arguments[1]);`,
        [triggerSelector, option],
      ),
    { description: `selected value ${option}` },
  );
}

async function chooseThemeCard(app, slotName, value) {
  const card = `[data-slot="${slotName}"][data-value="${value}"]`;
  await app.clickSelector(card);
  await app.waitFor(
    () =>
      app.execute(
        `return document.querySelector(arguments[0])?.getAttribute("aria-checked") === "true";`,
        [card],
      ),
    { description: `${value} chosen in ${slotName}` },
  );
}

function checkedThemeCard(app, slotName) {
  return app.execute(
    `return document.querySelector('[data-slot="' + arguments[0] + '"][aria-checked="true"]')?.dataset.value ?? null;`,
    [slotName],
  );
}

/** Settings save each change by themselves; wait until nothing is left to save. */
async function settingsSaved(app) {
  await app.waitFor(
    () =>
      app.execute(
        `return document.querySelector('[data-slot="settings-scroller"]')?.dataset.saveState === "idle";`,
      ),
    { description: "Settings to save the change" },
  );
}

async function assertThemeAcrossNavigation(app, expected) {
  for (const surface of ["Network", "Extensions", "Profiles"]) {
    await app.clickSelector(`[aria-label="${surface}"]`);
    await app.waitFor(
      async () =>
        JSON.stringify(await themeSnapshot(app)) === JSON.stringify(expected),
      { description: `theme to remain unchanged on ${surface}` },
    );
  }
}

async function dragBackgroundColorPicker(app) {
  await app.clickSelector('[aria-label="Background"]');
  const drag = await app.waitFor(
    () =>
      app.execute(`
        const popover = document.querySelector('[data-slot="popover-content"]');
        const selection = [...(popover?.querySelectorAll("div") ?? [])].find(
          (node) => node.style.background.includes("linear-gradient")
        );
        if (!selection) return null;
        const rect = selection.getBoundingClientRect();
        const points = [];
        for (const yf of [0.2, 0.4, 0.6, 0.8]) {
          for (const xf of [0.2, 0.4, 0.6, 0.8]) {
            const point = {
              x: Math.round(rect.left + rect.width * xf),
              y: Math.round(rect.top + rect.height * yf),
            };
            const hit = document.elementFromPoint(point.x, point.y);
            if (hit === selection || selection.contains(hit)) points.push(point);
          }
        }
        return points.length >= 2
          ? { start: points[0], end: points[points.length - 1] }
          : null;
      `),
    { description: "two pointer-interactive background color picker points" },
  );
  await app.execute(`
    window.__donutE2eThemePointerEvents = [];
    for (const type of ["pointermove", "pointerdown", "pointerup"]) {
      window.addEventListener(type, (event) => {
        window.__donutE2eThemePointerEvents.push({
          type,
          x: event.clientX,
          y: event.clientY,
          buttons: event.buttons,
          target: event.target?.className ?? event.target?.tagName ?? "",
        });
      }, true);
    }
  `);
  await app.session.command("POST", "/actions", {
    actions: [
      {
        type: "pointer",
        id: "theme-color-pointer",
        actions: [
          {
            type: "pointerMove",
            x: drag.start.x,
            y: drag.start.y,
            origin: "viewport",
          },
          { type: "pointerDown", button: 0 },
          { type: "pause", duration: 150 },
          {
            type: "pointerMove",
            x: drag.end.x,
            y: drag.end.y,
            duration: 100,
            origin: "viewport",
          },
          { type: "pointerUp", button: 0 },
        ],
      },
    ],
  });
  const pointerEvents = await app.execute(
    `return window.__donutE2eThemePointerEvents ?? [];`,
  );
  assert.equal(pointerEvents[0]?.type, "pointermove");
  assert.equal(pointerEvents[1]?.type, "pointerdown");
  assert.equal(pointerEvents.at(-1)?.type, "pointerup");
  const dragMoves = pointerEvents.slice(2, -1);
  assert.ok(dragMoves.length >= 1);
  assert.ok(dragMoves.every((event) => event.type === "pointermove"));
  assert.match(pointerEvents[1].target, /cursor-pointer/);
  assert.match(dragMoves.at(-1).target, /cursor-pointer/);
  assert.equal(dragMoves.at(-1).buttons, 1);
  await app.waitFor(
    () =>
      app.execute(
        `return document.querySelector('[data-slot="settings-theme-preset"][data-value="custom"]')?.getAttribute("aria-checked") === "true";`,
      ),
    {
      description: `customized theme to be marked as Your Own after ${JSON.stringify(pointerEvents)}`,
    },
  );
  await app.clickSelector('[aria-label="Background"]');
  await app.waitFor(
    () =>
      app.execute(
        `return document.querySelector('[data-slot="popover-content"]') === null;`,
      ),
    { description: "color picker to close" },
  );
}

async function paintedColors(app, probes) {
  return app.execute(
    `
      // Computed tints come back as color-mix() results with alpha. Paint
      // them over the page on a 1px canvas to read the colour a person sees.
      const canvas = document.createElement("canvas");
      canvas.width = canvas.height = 1;
      const context = canvas.getContext("2d", { willReadFrequently: true });
      const sentinel = "#010203";
      const flatten = (layers) => {
        context.clearRect(0, 0, 1, 1);
        for (const layer of layers) {
          context.fillStyle = sentinel;
          context.fillStyle = layer;
          if (context.fillStyle === sentinel) return null;
          context.fillRect(0, 0, 1, 1);
        }
        const [r, g, b] = context.getImageData(0, 0, 1, 1).data;
        return "rgb(" + r + ", " + g + ", " + b + ")";
      };
      const page = getComputedStyle(document.body).backgroundColor;
      const result = { page: flatten([page]) };
      for (const [name, [selector, text]] of Object.entries(arguments[0])) {
        const node = [...document.querySelectorAll(selector)].find(
          (candidate) => !text || candidate.textContent.trim() === text,
        );
        if (!node) {
          result[name] = null;
          continue;
        }
        const style = getComputedStyle(node);
        result[name] = {
          fill: flatten([page, style.backgroundColor]),
          text: flatten([page, style.backgroundColor, style.color]),
        };
      }
      return result;
    `,
    [probes],
  );
}

function assertQuietTint(painted, page, maximum, description) {
  assert.ok(painted, `${description} is missing`);
  const ratio = Color(painted.fill).contrast(Color(page));
  assert.ok(
    ratio >= 1.03 && ratio <= maximum,
    `${description} tint is ${ratio.toFixed(2)}:1 against the page; expected 1.03 to ${maximum}`,
  );
  assertContrast(painted.text, painted.fill, 4.5, `${description} text`);
}

test("soft table and creation surfaces stay quiet and readable in every theme", async () => {
  await withApp(
    "ui-soft-surfaces",
    async (app) => {
      await app.session.command("POST", "/window/rect", {
        width: 1280,
        height: 860,
      });
      const tagged = await createUiProfile(app, "Theme Alpha");
      await createUiProfile(app, "Theme Beta");
      await app.invoke("update_profile_tags", {
        profileId: tagged.id,
        tags: ["theme-tag"],
      });
      await app.waitFor(
        async () => (await tableRows(app, "profiles")).length === 2,
        { description: "theme table rows" },
      );
      await app.clickSelector(
        `tr[data-table-row="${tagged.id}"] [role="checkbox"]`,
      );
      const table = '[data-table-id="profiles"]';
      const captured = new Set(["dracula", "tokyo-night", "ayu-light"]);
      for (const theme of THEMES) {
        await applyThemeForContrastAudit(app, theme);
        const colors = await paintedColors(app, {
          header: [`${table} thead th`, en.profileTable.tagsHeader],
          selected: [
            `${table} tr[data-state="selected"] > td[data-table-column="name"]`,
          ],
          button: [`${table} [data-slot="table-view-trigger"]`],
          tag: [`${table} tbody [data-slot="badge"]`, "theme-tag"],
        });
        assert.ok(colors.page, `${theme.id} page colour`);
        assertQuietTint(colors.header, colors.page, 1.35, `${theme.id} header`);
        assertQuietTint(
          colors.selected,
          colors.page,
          1.6,
          `${theme.id} selected row`,
        );
        assertQuietTint(colors.button, colors.page, 1.35, `${theme.id} button`);
        assertQuietTint(colors.tag, colors.page, 1.4, `${theme.id} tag`);
        if (captured.has(theme.id)) await app.capture(`table-${theme.id}`);
      }

      await openProfileCreation(app);
      await app.fillSelector("#profile-name", "Theme profile");
      await app.clickSelector("#enable-password");
      await app.fillSelector("#profile-password", "theme password");
      for (const theme of THEMES) {
        await applyThemeForContrastAudit(app, theme);
        const colors = await paintedColors(app, {
          off: ["#ephemeral"],
          on: ["#enable-password"],
          name: ['[data-slot="profile-name-field"]'],
          password: ["#profile-password"],
        });
        assertQuietTint(colors.off, colors.page, 1.35, `${theme.id} option`);
        assertQuietTint(
          colors.on,
          colors.page,
          1.6,
          `${theme.id} chosen option`,
        );
        assertQuietTint(colors.name, colors.page, 1.35, `${theme.id} name`);
        assertQuietTint(
          colors.password,
          colors.page,
          1.35,
          `${theme.id} password field`,
        );
        if (captured.has(theme.id)) await app.capture(`creation-${theme.id}`);
      }
    },
    { seedDownloadedBrowser: true },
  );
});
test("both integrations are there for everyone, and Remote MCP asks a signed-out person to sign in", async () => {
  await withApp("ui-integrations", async (app) => {
    const modifier =
      process.platform === "darwin" ? { meta: true } : { ctrl: true };
    await app.clickSelector('[aria-label="Integrations"]');
    await app.waitForText(en.integrations.tabApi);
    const activeTab = () =>
      app.execute(
        `return document.querySelector('[role="tab"][data-state="active"]')?.textContent.trim() ?? null;`,
      );
    assert.deepEqual(
      await app.execute(
        `return [...document.querySelectorAll('[role="tab"]')].map((node) => node.textContent.trim());`,
      ),
      [en.integrations.tabApi, en.integrations.tabRemote],
    );
    assert.equal(await activeTab(), en.integrations.tabApi);
    for (const tab of [en.integrations.tabRemote, en.integrations.tabApi]) {
      await app.pressShortcut({ key: "i", ...modifier });
      await app.waitFor(async () => (await activeTab()) === tab, {
        description: `the shortcut shows ${tab}`,
      });
      if (tab === en.integrations.tabRemote)
        await app.waitForText(en.integrations.remote.signInRequired);
    }
    assert.equal(
      (await app.invoke("get_mcp_remote_status")).enabled,
      false,
      "opening the page must not open the bridge",
    );
    await dismissSurface(app);
  });
});

test("MCP clients on this computer come first, and toolsets go to the connected clients", async () => {
  await withApp("ui-mcp-clients", async (app) => {
    await stubCommand(app, "get_remote_control_entitlement", true);
    await stubCommand(app, "get_mcp_remote_status", {
      enabled: true,
      connected: true,
      instanceId: "ui-mcp-clients",
      lastError: null,
    });
    await stubCommand(app, "get_mcp_remote_credential", {
      present: true,
      tokenPrefix: "dmk_ui",
    });
    const remoteKey = "dmk_ui_0123456789abcdefghijklmnopqrstuvwxyz";
    await stubCommand(app, "get_app_settings", {
      ...(await app.invoke("get_app_settings")),
      mcp_remote_key: remoteKey,
    });
    const agent = (id, display_name, connected, detected) => ({
      id,
      display_name,
      category: "cli",
      connected,
      current: connected,
      detected,
      token_env: null,
    });
    await stubCommand(app, "list_mcp_agents", [
      agent("cursor", "Cursor", false, false),
      agent("codex", "Codex", false, true),
      agent("claude-code", "Claude Code", true, true),
      agent("pi", "Pi", false, true),
      agent("zed", "Zed", false, false),
    ]);
    await stubCommand(app, "add_mcp_to_agent", null);
    await stubCommand(app, "set_mcp_toolsets", []);
    await stubCommand(app, "forget_mcp_remote_credential", null);
    const calls = (command) =>
      app.execute(
        "return (window.__donutStubbedCalls ?? []).filter((c) => c.command === arguments[0]).map((c) => c.payload);",
        [command],
      );
    const shown = () =>
      app.execute(
        `return [...document.querySelectorAll('[data-slot="mcp-client"]')].map((node) => node.dataset.agentId);`,
      );

    await app.clickSelector('[aria-label="Integrations"]');
    await app.clickText(en.integrations.tabRemote, { roles: ["tab"] });
    await app.waitForText(en.integrations.mcp.onThisComputer);
    assert.deepEqual(
      await shown(),
      ["claude-code", "codex", "pi"],
      "connected first, then the other apps found here; the rest wait",
    );
    await app.clickSelector('[data-slot="mcp-show-more"]');
    await app.waitFor(async () => (await shown()).length === 5, {
      description: "every client after Show more",
    });

    await app.clickSelector('[data-slot="mcp-add-all"]');
    await app.waitFor(
      async () => (await calls("add_mcp_to_agent")).length === 2,
      {
        description: "one add per suggested client",
      },
    );
    assert.deepEqual(
      (await calls("add_mcp_to_agent")).map((payload) => payload.agentId),
      ["codex", "pi"],
    );

    await app.clickSelector('[data-slot="mcp-toolsets"]');
    await app.waitForText(en.integrations.mcp.toolsets.title);
    await app.capture("mcp-toolsets");
    await app.clickSelector('[data-toolset="cookies"]');
    await app.waitFor(
      async () => (await calls("set_mcp_toolsets")).length === 1,
      {
        description: "the toolset choice saved",
      },
    );
    assert.deepEqual((await calls("set_mcp_toolsets"))[0].toolsets, [
      "organize",
      "network",
      "traffic",
      "fingerprint",
      "extensions",
      "sync",
      "remote",
      "recipes",
    ]);
    await dismissSurface(app);

    // The page shows the credential by its prefix only; every copy carries
    // the whole key, so a pasted command runs as is.
    await app.execute(
      `window.__copied = [];
       navigator.clipboard.writeText = async (text) => { window.__copied.push(text); };`,
    );
    const copied = () => app.execute("return window.__copied;");
    const page = await app.bodyText();
    assert.ok(!page.includes(remoteKey), "the full key is never on screen");
    assert.ok(page.includes("dmk_ui…"), page);
    const remoteTarget = { baseUrl: REMOTE_MCP_URL, token: remoteKey };
    await app.clickSelector(
      '[data-slot="code-snippet"]:has([data-testid="integrations-remote-example"]) button',
    );
    await app.waitFor(async () => (await copied()).length === 1, {
      description: "the remote quick start was copied",
    });
    assert.equal(
      (await copied())[0],
      oneLine(curlSnippet(REMOTE_MCP_EXAMPLES[0].request, remoteTarget)),
    );
    await app.clickSelector('[data-slot="mcp-credential"] button');
    await app.waitFor(async () => (await copied()).length === 2, {
      description: "the credential was copied",
    });
    assert.equal((await copied())[1], remoteKey);
    await app.clickText(en.integrations.examples.open);
    await app.waitForText(en.integrations.examples.remoteTitle);
    const examples =
      (await dialogText(app, en.integrations.examples.remoteTitle)) ?? "";
    assert.ok(!examples.includes(remoteKey), "the full key is never on screen");
    assert.ok(examples.includes(en.integrations.examples.credentialIncluded));
    await app.clickSelector('[data-testid="code-example-listTools"]');
    await app.clickSelector(
      '[data-testid="code-examples-dialog"] [data-slot="code-snippet"] button',
    );
    await app.waitFor(async () => (await copied()).length === 3, {
      description: "the List tools example was copied",
    });
    assert.equal(
      (await copied())[2],
      curlSnippet(REMOTE_MCP_EXAMPLES[0].request, remoteTarget),
    );
    await dismissSurface(app);

    // Forgetting the credential asks first, then revokes and removes it.
    await app.clickSelector('[data-slot="mcp-credential-forget"]');
    await app.waitForText(en.integrations.remote.credentialForgetTitle);
    await app.clickTextIn(
      '[role="dialog"]',
      en.integrations.remote.credentialForget,
      { roles: ["button"] },
    );
    await app.waitFor(
      async () => (await calls("forget_mcp_remote_credential")).length === 1,
      { description: "the confirmed forget reached the backend" },
    );
    await app.waitForText(en.integrations.remote.credentialForgotten);
    await dismissSurface(app);
  });
});

test("a rotated credential reaches the connected clients, and Retry never mints again", async () => {
  await withApp("ui-mcp-rotation", async (app) => {
    await stubCommand(app, "get_remote_control_entitlement", true);
    await stubCommand(app, "get_mcp_remote_status", {
      enabled: true,
      connected: true,
      instanceId: "ui-mcp-rotation",
      lastError: null,
    });
    await stubCommand(app, "get_mcp_remote_credential", {
      present: true,
      tokenPrefix: "dmk_ui",
    });
    const remoteKey = "dmk_ui_0123456789abcdefghijklmnopqrstuvwxyz";
    await stubCommand(app, "get_app_settings", {
      ...(await app.invoke("get_app_settings")),
      mcp_remote_key: remoteKey,
    });
    const agent = (id, display_name, current) => ({
      id,
      display_name,
      category: "cli",
      connected: true,
      current,
      detected: true,
      token_env: id === "fx" ? "DONUT_MCP_TOKEN" : null,
    });
    await stubCommand(app, "list_mcp_agents", [
      agent("claude-code", "Claude Code", true),
      agent("cursor", "Cursor", false),
      agent("fx", "fx", true),
    ]);
    await stubCommand(app, "rotate_mcp_remote_credential", {
      token_prefix: "dmk_ui",
      failed_clients: ["cursor"],
    });
    await stubCommand(app, "refresh_mcp_agents", []);
    await stubCommand(app, "add_mcp_to_agent", null);
    const calls = (command) =>
      app.execute(
        "return (window.__donutStubbedCalls ?? []).filter((c) => c.command === arguments[0]).map((c) => c.payload);",
        [command],
      );

    await app.clickSelector('[aria-label="Integrations"]');
    await app.clickText(en.integrations.tabRemote, { roles: ["tab"] });
    await app.waitForText(en.integrations.mcp.onThisComputer);

    // Rotating says to restart the open clients. A client it missed is
    // retried with the stored key, never with a second mint, which would
    // revoke the key the other clients just got.
    await app.clickText(en.integrations.remote.credentialRotate);
    await app.waitForText(en.integrations.remote.credentialRestartClients);
    await app.waitForText(
      en.integrations.remote.credentialClientsFailed.replace(
        "{{clients}}",
        "Cursor",
      ),
    );
    await app.clickTextIn("[data-sonner-toast]", en.common.buttons.retry, {
      roles: ["button"],
    });
    await app.waitFor(
      async () => (await calls("refresh_mcp_agents")).length === 1,
      { description: "Retry wrote the stored key again" },
    );
    assert.equal(
      (await calls("rotate_mcp_remote_credential")).length,
      1,
      "Retry must not mint again",
    );
    await app.waitForText(en.integrations.remote.credentialClientsUpdated);

    // fx reads the key from the shell, so it is told to export the new one;
    // the line on screen shows only the prefix.
    await app.waitForText(en.integrations.remote.fxReexport);
    const fx = await app.execute(
      `return document.querySelector('[data-slot="mcp-fx-reexport"]')?.innerText ?? "";`,
    );
    assert.ok(fx.includes("export DONUT_MCP_TOKEN=dmk_ui…"), fx);
    assert.ok(!fx.includes(remoteKey), "the full key is never on screen");

    // The pointer left on the toasts by Retry keeps their stack open over
    // the client cards. It moves away, as a person's would.
    await app.execute(
      `for (const list of document.querySelectorAll("[data-sonner-toaster]"))
         list.dispatchEvent(new MouseEvent("mouseout", { bubbles: true, relatedTarget: document.body }));`,
    );

    // Only the client that holds an older key offers Update, and Update
    // writes the stored key into that client alone.
    assert.equal(
      await app.execute(
        `return document.querySelectorAll('[data-slot="mcp-client-update"]').length;`,
      ),
      1,
    );
    await app.clickSelector(
      '[data-agent-id="cursor"] [data-slot="mcp-client-update"]',
    );
    await app.waitFor(
      async () => (await calls("add_mcp_to_agent")).length === 1,
      { description: "Update reached the backend" },
    );
    assert.equal((await calls("add_mcp_to_agent"))[0].agentId, "cursor");
    await app.waitForText(
      en.integrations.mcp.updatedClient.replace("{{name}}", "Cursor"),
    );
    await dismissSurface(app);
  });
});

test("the local API page shows a one-line example and opens runnable examples in a dialog", async () => {
  await withApp(
    "ui-integrations-examples",
    async (app) => {
      const settings = await app.invoke("get_app_settings");
      const saved = await app.invoke("save_app_settings", {
        settings: {
          ...settings,
          api_enabled: true,
          api_port: 0,
          api_token: null,
        },
      });
      const token = saved.api_token;
      assert.ok(token?.length >= 32);
      const port = await app.invoke("start_api_server", { port: 0 });
      const baseUrl = `http://127.0.0.1:${port}`;

      await app.clickSelector('[aria-label="Integrations"]');
      // The section label is set in capitals, so innerText reads it that way.
      await app.waitForText(en.integrations.apiExampleRequest);
      await app.execute(
        `window.__copied = [];
       navigator.clipboard.writeText = async (text) => { window.__copied.push(text); };`,
      );
      const copied = () => app.execute("return window.__copied;");

      // The page shows only the ends of the token, and the copy carries all of
      // it, so a pasted command runs as is.
      const quickStart = '[data-testid="integrations-api-example"]';
      const shown = await app.execute(
        "return document.querySelector(arguments[0]).innerText;",
        [quickStart],
      );
      assert.ok(!shown.includes(token), "the full token is never on screen");
      assert.ok(shown.includes(maskToken(token)));
      assert.ok(shown.includes(`${baseUrl}/v1/profiles`));
      await app.clickSelector(
        `[data-slot="code-snippet"]:has(${quickStart}) button`,
      );
      await app.waitFor(async () => (await copied()).length === 1, {
        description: "the quick start was copied",
      });
      assert.equal(
        (await copied())[0],
        oneLine(curlSnippet(LOCAL_API_EXAMPLES[0].request, { baseUrl, token })),
      );

      // The connection test is one row until it runs: no stations and no
      // verdicts before there is a result.
      const diagnostics = '[data-slot="integration-diagnostics"]';
      const probe = () =>
        app.execute(
          `const panel = document.querySelector(arguments[0]);
         return {
           height: panel.getBoundingClientRect().height,
           flow: panel.querySelector('[data-slot="operation-flow"]')?.dataset.state ?? null,
           problem: panel.querySelector('[data-slot="integration-diagnostics-problem"]')?.innerText ?? null,
           text: panel.innerText,
         };`,
          [diagnostics],
        );
      const idle = await probe();
      assert.equal(idle.flow, null);
      assert.ok(!idle.text.includes(en.appFeedback.notVerified), idle.text);
      assert.ok(idle.height < 110, `idle connection test is ${idle.height}px`);
      await app.clickTextIn(diagnostics, en.appFeedback.testConnection, {
        roles: ["button"],
      });
      await app.waitFor(async () => (await probe()).flow === "done", {
        description: "the running API accepting the saved token",
      });
      const passed = await probe();
      assert.equal(passed.problem, null);
      assert.ok(passed.text.includes("HTTP 200"), passed.text);
      assert.ok(
        passed.height < 170,
        `tested connection test is ${passed.height}px`,
      );
      await app.capture("integrations-local-api");

      // A refusal names the station and the reason, and stays.
      await stubCommand(app, "check_integration_connection", {
        configured: true,
        reachable: true,
        authorized: false,
        http_status: 401,
        checked_at: Math.floor(Date.now() / 1000),
      });
      await app.clickTextIn(diagnostics, en.appFeedback.testConnection, {
        roles: ["button"],
      });
      await app.waitFor(async () => (await probe()).flow === "failed", {
        description: "the refused credential reported",
      });
      const refused = await probe();
      assert.equal(refused.problem, en.appFeedback.probeRefused);
      assert.ok(refused.text.includes("HTTP 401"), refused.text);
      assert.equal(
        await app.execute(
          `return document.querySelector(arguments[0] + ' [data-slot="operation-marker"]')?.dataset.nodeState ?? null;`,
          [diagnostics],
        ),
        "failed",
      );
      await app.capture("integrations-local-api-refused");

      await app.clickText(en.integrations.examples.open);
      await app.waitForText(en.integrations.examples.apiTitle);
      for (const example of LOCAL_API_EXAMPLES) {
        await app.clickSelector(`[data-testid="code-example-${example.id}"]`);
        await app.waitFor(
          async () =>
            (
              (await dialogText(app, en.integrations.examples.apiTitle)) ?? ""
            ).includes(en.integrations.examples.items[example.id].description),
          { description: `${example.id} example` },
        );
      }

      // The JavaScript the dialog hands over is real code against the real
      // server: run the copy and read the profiles it prints.
      await app.clickSelector('[data-testid="code-example-listProfiles"]');
      await app.clickText(en.integrations.examples.languages.javascript, {
        roles: ["tab"],
      });
      await app.clickSelector(
        '[data-testid="code-examples-dialog"] [data-slot="code-snippet"] button',
      );
      await app.waitFor(async () => (await copied()).length === 2, {
        description: "the JavaScript example was copied",
      });
      const javascript = (await copied())[1];
      assert.equal(
        javascript,
        javascriptSnippet(LOCAL_API_EXAMPLES[0].request, { baseUrl, token }),
      );
      const printed = [];
      await new (async () => {}).constructor("fetch", "console", javascript)(
        fetch,
        { log: (value) => printed.push(value) },
      );
      assert.equal(printed.length, 1);
      assert.ok(Array.isArray(printed[0].profiles), JSON.stringify(printed[0]));

      // "Try it" sends the listing to the running server with the saved token
      // and shows the answer in the dialog.
      await app.clickSelector('[data-slot="code-example-try"]');
      await app.waitFor(
        () =>
          app.execute(
            `const panel = document.querySelector('[data-slot="code-example-live-response"]');
           return panel?.dataset.status === "200" && panel.innerText.includes('"profiles"');`,
          ),
        { description: "the live answer of the local API" },
      );

      // The language is the reader's choice and stays as they move on.
      await app.clickSelector('[data-testid="code-example-createProxy"]');
      await app.waitFor(
        async () =>
          (
            (await dialogText(app, en.integrations.examples.apiTitle)) ?? ""
          ).includes("JSON.stringify({"),
        { description: "JavaScript stays selected" },
      );
      await app.capture("integrations-local-api-examples");
      await dismissSurface(app);
      await dismissSurface(app);

      await app.clickSelector(`[aria-label="${en.rail.account}"]`);
      await app.waitFor(
        () =>
          app.execute(
            `return Boolean(document.querySelector('[data-slot="account-signed-out"]'));`,
          ),
        { description: "the account page without an account" },
      );
      await app.capture("account-signed-out");
      await dismissSurface(app);
    },
    { seedDownloadedBrowser: true },
  );
});

test("all primary navigation buttons and sub-page tabs render and remain interactive", async () => {
  await withApp("ui-navigation", async (app) => {
    const surfaces = [
      ["Settings", /General|Appearance|Sync/i],
      ["Network", /Proxies|VPNs|DNS/i],
      ["Extensions", /Extensions|Groups/i],
      ["Integrations", /API|MCP/i],
      ["Account", /Account|Sign in/i],
    ];
    for (const [label, expected] of surfaces) {
      await app.clickSelector(`[aria-label="${label}"]`);
      await app.waitFor(async () => expected.test(await app.bodyText()), {
        description: `${label} surface`,
      });
      assert.match(await app.bodyText(), expected);
      await dismissSurface(app);
    }

    await app.clickSelector('[aria-label="Groups"]');
    await app.waitForText(en.groupManagement.newGroup);
    await dismissSurface(app);

    await app.clickSelector('[aria-label="More"]');
    await app.waitFor(
      () =>
        app.execute(`return Boolean(document.querySelector("[role='menu']"));`),
      { description: "More menu" },
    );
    await dismissSurface(app);

    await app.clickSelector('[aria-label="Profiles"]');
    await app.clickText("New");
    await app.waitFor(
      () =>
        app.execute(
          `return Boolean(document.querySelector("[role='dialog']"));`,
        ),
      { description: "new profile dialog" },
    );
    assert.match(await app.bodyText(), /profile/i);
    await dismissSurface(app);
  });
});

test("every custom theme keeps tabs, counts, the groups summary, and rail states readable", async () => {
  await withApp("ui-theme-contrast", async (app) => {
    await app.clickSelector('[aria-label="Extensions"]');
    await app.waitFor(
      () =>
        app.execute(
          `return document.querySelectorAll('[data-slot="animated-tabs-trigger"]').length === 2;`,
        ),
      { description: "Extension tabs" },
    );

    for (const theme of THEMES) {
      await applyThemeForContrastAudit(app, theme);
      const snapshot = await animatedTabContrastSnapshot(app);
      assert.equal(snapshot.mode, theme.mode, `${theme.id} appearance mode`);
      assert.notEqual(
        Color(snapshot.activeBackground).hex(),
        Color(snapshot.background).hex(),
        `${theme.id} active tab stands out from the page`,
      );
      for (const [label, color] of [
        ["active tab title", snapshot.activeTitle],
        ["active tab count", snapshot.activeCount],
      ]) {
        assertColorEquals(
          color,
          snapshot.foreground,
          `${theme.id} ${label} token`,
        );
        assertContrast(
          color,
          snapshot.activeBackground,
          4.5,
          `${theme.id} ${label}`,
        );
      }
      for (const [label, color] of [
        ["inactive tab title", snapshot.inactiveTitle],
        ["inactive tab count", snapshot.inactiveCount],
      ]) {
        assertColorEquals(
          color,
          snapshot.mutedForeground,
          `${theme.id} ${label} token`,
        );
        assertContrast(color, snapshot.background, 4.5, `${theme.id} ${label}`);
      }

      await app.clickSelector(
        '[data-slot="animated-tabs-trigger"][data-state="inactive"]',
      );
      await app.waitFor(
        () =>
          app.execute(
            `return Boolean(document.querySelector(
              '[data-slot="animated-tabs-trigger"][data-state="active"] [data-slot="animated-tabs-indicator"]'
            ));`,
          ),
        { description: `${theme.id} tab indicator after switching` },
      );
    }

    await app.clickSelector('[aria-label="Groups"]');
    await app.waitFor(
      () =>
        app.execute(
          `return Boolean(document.querySelector('[data-summary="groups"] [data-slot="group-summary-count"]'));`,
        ),
      { description: "Profile groups summary" },
    );

    for (const theme of THEMES) {
      await applyThemeForContrastAudit(app, theme);
      const snapshot = await app.execute(`
        const rootStyle = getComputedStyle(document.documentElement);
        // The page states its title and count as plain text on the page.
        const summary = document.querySelector('[data-summary="groups"]');
        const count = summary?.querySelector(
          '[data-slot="group-summary-count"]',
        );
        const title = summary?.querySelector(
          '[data-slot="group-summary-title"]',
        );
        const rail = document.querySelector('nav [aria-current="page"]');
        // The active item's fill is a translucent pill over the rail. Paint
        // both on a 1px canvas to read the colour under the icon.
        const railFill = (() => {
          if (!rail) return null;
          const canvas = document.createElement("canvas");
          canvas.width = canvas.height = 1;
          const context = canvas.getContext("2d", { willReadFrequently: true });
          const layers = [
            rail.closest("nav"),
            rail.querySelector('[data-slot="rail-active-pill"]'),
          ];
          for (const node of layers) {
            if (!node) continue;
            context.fillStyle = getComputedStyle(node).backgroundColor;
            context.fillRect(0, 0, 1, 1);
          }
          const [r, g, b] = context.getImageData(0, 0, 1, 1).data;
          return "rgb(" + r + ", " + g + ", " + b + ")";
        })();
        return {
          pageBackground: getComputedStyle(document.body).backgroundColor,
          summaryTitle: title ? getComputedStyle(title).color : null,
          summaryCount: count ? getComputedStyle(count).color : null,
          railBackground: railFill,
          railForeground: rail ? getComputedStyle(rail).color : null,
          foreground: rootStyle.getPropertyValue("--foreground").trim(),
          muted: rootStyle.getPropertyValue("--muted-foreground").trim(),
        };
      `);
      assertColorEquals(
        snapshot.summaryTitle,
        snapshot.foreground,
        `${theme.id} group summary title token`,
      );
      assertColorEquals(
        snapshot.summaryCount,
        snapshot.muted,
        `${theme.id} group summary count token`,
      );
      for (const [label, color] of [
        ["group summary title", snapshot.summaryTitle],
        ["group summary count", snapshot.summaryCount],
      ]) {
        assertContrast(
          color,
          snapshot.pageBackground,
          4.5,
          `${theme.id} ${label}`,
        );
      }
      assertContrast(
        snapshot.railForeground,
        snapshot.railBackground,
        3,
        `${theme.id} selected rail icon`,
      );
    }
  });
});

test("Xray proxy form keeps the share link as one clear, validated input", async () => {
  await withApp("ui-vless-proxy-form", async (app) => {
    const uri =
      "vless://6d6e21a1-4829-4d2b-bc7f-1b25707b61e4@vpn.example.com:443?encryption=none&flow=xtls-rprx-vision&security=reality&sni=www.example.com&fp=chrome&pbk=BwcHBwcHBwcHBwcHBwcHBwcHBwcHBwcHBwcHBwcHBwc&sid=0123456789abcdef&type=tcp#E2E";

    await app.clickSelector('[aria-label="Network"]');
    await app.clickSelector('[data-slot="new-button"][data-kind="proxy"]');
    await app.waitForText("Add proxy");
    await app.fillSelector("#proxy-name", "E2E VLESS");
    // chooseSelectOption matches the label exactly.
    await chooseSelectOption(app, "#proxy-type", "VLESS");

    assert.equal(
      await app.execute(
        `return document.querySelector("#proxy-vless-uri") instanceof HTMLTextAreaElement;`,
      ),
      true,
    );
    assert.equal(
      await app.execute(
        `return document.querySelector("#proxy-host") === null &&
          document.querySelector("#proxy-port") === null &&
          document.querySelector("#proxy-username") === null &&
          document.querySelector("#proxy-password") === null;`,
      ),
      true,
    );

    await app.fillSelector(
      "#proxy-vless-uri",
      "vless://6d6e21a1-4829-4d2b-bc7f-1b25707b61e4@vpn.example.com",
    );
    await app.waitFor(
      () =>
        app.execute(
          `return document.querySelector("#proxy-vless-uri")?.getAttribute("aria-invalid") === "true";`,
        ),
      { description: "invalid VLESS endpoint feedback" },
    );
    assert.equal(
      await app.execute(
        `return [...document.querySelectorAll("[role='dialog'] button")]
          .find((button) => button.textContent?.trim() === "Add proxy")
          ?.disabled === true;`,
      ),
      true,
    );

    // A well-formed link for a setup Donut cannot use must say WHICH part is
    // unsupported, rather than implying the user mistyped it.
    await app.fillSelector(
      "#proxy-vless-uri",
      `${uri.replace("type=tcp", "type=kcp")}&seed=x`,
    );
    // The hint below the field also says "transport", so only the backend's
    // refusal, which marks the field invalid, counts here.
    await app.waitFor(
      () =>
        app.execute(
          `return document.querySelector("#proxy-vless-uri")?.getAttribute("aria-invalid") === "true" &&
            /uses a transport/i.test(
              document.querySelector("#proxy-vless-uri-help")?.textContent || ""
            );`,
        ),
      { description: "transport-specific unsupported message" },
    );

    // The link names its protocol, and the backend stores the proxy under it,
    // so the form follows the link before anything is saved.
    await app.fillSelector(
      "#proxy-vless-uri",
      "trojan://pw@tj.example.com:443?sni=tj.example.com",
    );
    await app.waitFor(
      () =>
        app.execute(
          `return document.querySelector("#proxy-type")?.textContent?.trim() === "Trojan";`,
        ),
      { description: "type follows a Trojan link" },
    );

    await app.fillSelector("#proxy-vless-uri", uri);
    // The field is not marked invalid while the backend is still reading the
    // link, so the enabled button is what proves it was accepted.
    await app.waitFor(
      () =>
        app.execute(
          `return document.querySelector("#proxy-vless-uri")?.getAttribute("aria-invalid") === "false" &&
            [...document.querySelectorAll("[role='dialog'] button")]
              .find((button) => button.textContent?.trim() === "Add proxy")
              ?.disabled === false;`,
        ),
      { description: "valid VLESS endpoint feedback" },
    );
    await app.clickTextIn('[role="dialog"]', "Add proxy", {
      roles: ["button"],
    });
    await app.waitForText("E2E VLESS");

    const proxy = (await app.invoke("get_stored_proxies")).find(
      (item) => item.name === "E2E VLESS",
    );
    assert.ok(proxy);
    assert.equal(proxy.proxy_settings.proxy_type, "vless");
    assert.equal(proxy.proxy_settings.host, "vpn.example.com");
    assert.equal(proxy.proxy_settings.port, 443);
    assert.equal(proxy.proxy_settings.username, null);
    assert.equal(proxy.proxy_settings.password, null);
    assert.match(proxy.proxy_settings.vless_uri, /^vless:\/\//);

    await app.invoke("delete_stored_proxy", { proxyId: proxy.id });
  });
});

test("pasting a proxy string into the form fills every field", async () => {
  await withApp("ui-proxy-form-paste", async (app) => {
    // Dispatched rather than typed: the point is that the paste is spread
    // across the form instead of landing whole in the field it was dropped on,
    // and only a real ClipboardEvent carries the text the handler reads.
    const paste = (selector, text) =>
      app.execute(
        `const field = document.querySelector(arguments[0]);
         const data = new DataTransfer();
         data.setData("text/plain", arguments[1]);
         field.focus();
         return field.dispatchEvent(
           new ClipboardEvent("paste", {
             bubbles: true,
             cancelable: true,
             clipboardData: data,
           }),
         );`,
        [selector, text],
      );
    const fieldValues = () =>
      app.execute(
        `return ["#proxy-name", "#proxy-host", "#proxy-port", "#proxy-username", "#proxy-password"]
           .map((selector) => document.querySelector(selector)?.value ?? null);`,
      );

    await app.clickSelector('[aria-label="Network"]');
    await app.clickSelector('[data-slot="new-button"][data-kind="proxy"]');
    await app.waitForText("Add proxy");

    await paste("#proxy-host", "socks5://carol:s3cret@1.2.3.4:1080");
    await app.waitFor(async () => (await fieldValues())[1] === "1.2.3.4", {
      description: "host filled from the pasted proxy",
    });
    assert.deepEqual(await fieldValues(), [
      "1.2.3.4:1080",
      "1.2.3.4",
      "1080",
      "carol",
      "s3cret",
    ]);
    assert.equal(
      await app.execute(
        `return document.querySelector("#proxy-type")?.textContent?.trim();`,
      ),
      "SOCKS5",
    );

    // No scheme in the line, so the type falls back to HTTP.
    await paste("#proxy-name", "5.6.7.8:8080:dave:hunter2");
    await app.waitFor(async () => (await fieldValues())[1] === "5.6.7.8", {
      description: "scheme-less proxy string parsed",
    });
    assert.deepEqual((await fieldValues()).slice(1), [
      "5.6.7.8",
      "8080",
      "dave",
      "hunter2",
    ]);
    assert.equal(
      await app.execute(
        `return document.querySelector("#proxy-type")?.textContent?.trim();`,
      ),
      "HTTP",
    );

    // A bare hostname is not a proxy string, so the form is left alone and the
    // browser's own paste stands.
    await paste("#proxy-host", "proxy.example.com");
    // Settle the parse round-trip, so "nothing changed" isn't just "nothing
    // has come back yet".
    await app.invoke("get_stored_proxies");
    assert.deepEqual((await fieldValues()).slice(1), [
      "5.6.7.8",
      "8080",
      "dave",
      "hunter2",
    ]);
  });
});

test("About exposes a searchable, responsive third-party license inventory", async () => {
  await withApp("ui-about-licenses", async (app) => {
    await app.clickSelector('[aria-label="More"]');
    await app.waitFor(
      () =>
        app.execute(`return Boolean(document.querySelector("[role='menu']"));`),
      { description: "More menu" },
    );
    await app.clickText("About Donut Browser", {
      exact: false,
      roles: ["menuitem"],
    });
    await app.waitFor(
      () =>
        app.execute(
          `return Boolean(document.querySelector("[role='dialog'] [data-slot='about-diagnostics']"));`,
        ),
      { description: "About diagnostics" },
    );

    const aboutText = await app.execute(
      `return document.querySelector("[role='dialog']")?.textContent ?? "";`,
    );
    assert.doesNotMatch(aboutText, /AGPL-3\.0|licensed under/i);

    await app.clickText("Licenses", { roles: ["button"] });
    await app.waitFor(
      () =>
        app.execute(
          `return document.querySelector("[role='dialog'] [data-slot='dialog-title']")?.textContent === "Licenses";`,
        ),
      { description: "Licenses view" },
    );

    await app.session.command("POST", "/window/rect", {
      width: 640,
      height: 400,
    });
    const inventory = await app.execute(`
      const dialog = document.querySelector("[role='dialog']");
      const list = dialog?.querySelector(".scroll-fade");
      const search = dialog?.querySelector('input[type="search"]');
      const rows = [...(dialog?.querySelectorAll("li") ?? [])].map((row) =>
        [...row.children].map((child) => (child.textContent || "").trim())
      );
      const rect = dialog?.getBoundingClientRect();
      return {
        activeSearch: document.activeElement === search,
        rows,
        scrollable: Boolean(list && list.scrollHeight > list.clientHeight),
        bounds: rect
          ? {
              left: rect.left,
              top: rect.top,
              right: rect.right,
              bottom: rect.bottom,
              viewportWidth: innerWidth,
              viewportHeight: innerHeight,
            }
          : null,
      };
    `);
    assert.equal(inventory.activeSearch, true);
    assert.equal(inventory.scrollable, true);
    assert.ok(inventory.bounds);
    assert.ok(inventory.bounds.left >= 0);
    assert.ok(inventory.bounds.top >= 0);
    assert.ok(inventory.bounds.right <= inventory.bounds.viewportWidth);
    assert.ok(inventory.bounds.bottom <= inventory.bounds.viewportHeight);
    assert.ok(
      inventory.rows.some(
        ([name, license]) => name === "Xray-core" && license === "MPL-2.0",
      ),
    );
    assert.ok(
      inventory.rows.some(
        ([name, license]) =>
          name === "Donut Browser" && license === "AGPL-3.0-only",
      ),
    );
    assert.ok(
      inventory.rows.some(
        ([name, license]) =>
          name === "tauri-plugin-opener" && license === "Apache-2.0 OR MIT",
      ),
    );
    assert.ok(inventory.rows.every((row) => row.length === 2));

    const search = await app.session.findCss('input[type="search"]');
    await app.session.sendKeys(search, "xray");
    await app.waitFor(
      () =>
        app.execute(
          `return document.querySelectorAll("[role='dialog'] li").length === 1;`,
        ),
      { description: "license search result" },
    );
    assert.match(
      await app.execute(
        `return document.querySelector("[role='dialog'] li")?.textContent ?? "";`,
      ),
      /Xray-core.*MPL-2\.0/s,
    );

    await app.clickSelector('button[aria-label="Back"]');
    await app.waitFor(
      () =>
        app.execute(
          `return document.querySelector("[role='dialog'] [data-slot='dialog-title']")?.textContent === "Donut Browser";`,
        ),
      { description: "About view after returning from licenses" },
    );
    assert.equal(
      await app.execute(
        `return document.activeElement?.textContent?.trim() === "Licenses";`,
      ),
      true,
    );
  });
});

test("settings tabs, command palette filtering, and responsive layout survive resize", async () => {
  await withApp("ui-settings-responsive", async (app) => {
    await app.clickSelector('[aria-label="Settings"]');
    await app.waitForText("Appearance");
    for (const tab of ["Appearance", "Sync", "Encryption"]) {
      const exists = await app.execute(
        `return [...document.querySelectorAll("[role='tab']")].some(
          (node) => (node.textContent || "").trim() === arguments[0]
        );`,
        [tab],
      );
      if (exists) {
        await app.clickText(tab, { roles: ["tab"] });
        await app.waitFor(
          () =>
            app.execute(
              `return [...document.querySelectorAll("[role='tab']")].some(
                (node) => (node.textContent || "").trim() === arguments[0] &&
                  node.getAttribute("data-state") === "active"
              );`,
              [tab],
            ),
          { description: `${tab} settings tab` },
        );
      }
    }
    await dismissSurface(app);

    const modifier =
      process.platform === "darwin" ? { meta: true } : { ctrl: true };
    await app.pressShortcut({ key: "k", ...modifier });
    await app.waitFor(
      () =>
        app.execute(`return Boolean(document.querySelector("[cmdk-input]"));`),
      { description: "command palette" },
    );
    const input = await app.session.findCss("[cmdk-input]");
    await app.session.sendKeys(input, "proxy vpn");
    assert.match(await app.bodyText(), /Network|Proxy|VPN/i);
    await dismissSurface(app);

    // The native driver owns the top-level window. Resize through the WebDriver
    // protocol and assert the app still has usable controls at the minimum size.
    await app.session.command("POST", "/window/rect", {
      width: 640,
      height: 400,
    });
    const viewport = await app.execute(
      "return { width: innerWidth, height: innerHeight };",
    );
    assert.ok(viewport.width >= 600);
    assert.ok(viewport.height >= 350);
    assert.equal(
      await app.execute(
        `return document.querySelector('[aria-label="Settings"]').getBoundingClientRect().width > 0;`,
      ),
      true,
    );
  });
});

test("the command palette finds synonyms, remembers recent commands, and opens nested pages", async () => {
  await withApp("ui-command-palette", async (app) => {
    const modifier =
      process.platform === "darwin" ? { meta: true } : { ctrl: true };
    const paletteOpen = () =>
      app.execute(`return Boolean(document.querySelector("[cmdk-input]"));`);
    const openPalette = async () => {
      await app.pressShortcut({ key: "k", ...modifier });
      await app.waitFor(paletteOpen, { description: "command palette" });
    };
    const hasSelector = (selector) =>
      app.execute(`return Boolean(document.querySelector(arguments[0]));`, [
        selector,
      ]);
    const placeholder = () =>
      app.execute(`return document.querySelector("[cmdk-input]").placeholder;`);
    const waitSelected = (value) =>
      app.waitFor(
        async () =>
          (await app.execute(
            `return document.querySelector('[cmdk-item][data-selected="true"]')?.getAttribute("data-value") ?? null;`,
          )) === value,
        { description: `selected ${value}` },
      );
    const chip = '[data-slot="command-page-chip"][data-page="group"]';

    // The window hears shortcuts once the app has drawn itself.
    await app.waitFor(() => hasSelector('[aria-label="Settings"]'), {
      description: "the app shell",
    });
    await openPalette();
    // A synonym finds a command its label does not name.
    await app.fillSelector("[cmdk-input]", "new");
    await waitSelected("action:createProfile");
    // The matched part of a label is marked.
    await app.fillSelector("[cmdk-input]", "trash");
    await waitSelected("shortcut:goTrash");
    assert.equal(
      await app.execute(
        `return document.querySelector('[cmdk-item][data-value="shortcut:goTrash"] mark')?.textContent ?? "";`,
      ),
      "Trash",
    );
    // Enter runs it, closes the palette, and remembers it.
    await app.pressShortcut({ key: "\uE007" });
    await app.waitFor(() => hasSelector('[data-slot="trash-page"]'), {
      description: "trash page",
    });
    assert.equal(await paletteOpen(), false);
    assert.deepEqual(
      await app.execute(
        `return JSON.parse(localStorage.getItem("donut.commandPalette.recent"));`,
      ),
      ["shortcut:goTrash"],
    );

    // Recent commands come first, so Enter repeats the last one.
    await openPalette();
    await waitSelected("recent:shortcut:goTrash");

    // A page opens with a breadcrumb and its own search, and Backspace in
    // the empty search goes back to the entry it came from.
    await app.clickSelector('[cmdk-item][data-value="page:group"]');
    await app.waitFor(() => hasSelector(chip), { description: "group page" });
    assert.equal(
      await placeholder(),
      en.commandPalette.pages.group.placeholder,
    );
    await waitSelected("group:__all__");
    await app.pressShortcut({ key: "\uE003" });
    await app.waitFor(async () => !(await hasSelector(chip)), {
      description: "back to all commands",
    });
    assert.equal(await placeholder(), en.commandPalette.placeholder);
    await waitSelected("page:group");

    // Escape leaves a page first, then closes the palette.
    await app.pressShortcut({ key: "\uE007" });
    await app.waitFor(() => hasSelector(chip), { description: "group page" });
    await app.pressShortcut({ key: "Escape" });
    await app.waitFor(async () => !(await hasSelector(chip)), {
      description: "Escape leaves the page",
    });
    assert.equal(await paletteOpen(), true);

    // The palette shortcut closes the palette it opened.
    await app.pressShortcut({ key: "k", ...modifier });
    await app.waitFor(async () => !(await paletteOpen()), {
      description: "the palette shortcut closes the palette",
    });
  });
});

/** The welcome dialog's box against the window, and what holds the focus. */
async function welcomeLayout(app) {
  return app.execute(`
    const dialog = document.querySelector('[data-slot="welcome-dialog"]');
    if (!dialog) return null;
    const rect = dialog.getBoundingClientRect();
    return {
      inside: rect.left >= 0 && rect.top >= 0 && rect.right <= innerWidth && rect.bottom <= innerHeight,
      scrolls: dialog.scrollHeight > dialog.clientHeight + 1,
      step: dialog.dataset.step,
      focused: document.activeElement?.textContent.trim() ?? "",
      clip: Boolean(dialog.querySelector('[data-slot="welcome-clip-panel"]')?.offsetParent),
    };
  `);
}

test("first-run onboarding is short, fits the window, and hands over to profile creation", async () => {
  await withApp(
    "ui-onboarding",
    async (app) => {
      await app.waitForText(en.welcome.title);
      assert.equal(await app.invoke("get_onboarding_completed"), false);

      for (const [width, height] of [
        [640, 400],
        [880, 500],
      ]) {
        await app.session.command("POST", "/window/rect", { width, height });
        for (const step of ["intro", "license", "view"]) {
          const layout = await app.waitFor(
            async () => {
              const state = await welcomeLayout(app);
              // A step that moves in overflows until it is in place.
              return state?.step === step && !state.scrolls ? state : null;
            },
            {
              description: `the ${step} step to fit without a scroll at ${width}x${height}`,
            },
          );
          assert.ok(layout.inside, `${step} inside ${width}x${height}`);
          assert.equal(layout.clip, false, "no cropped clip on a short window");
          if (step === "license") {
            assert.equal(layout.focused, en.welcome.license.agree);
            await app.clickText(en.welcome.license.agree, {
              roles: ["button"],
            });
          } else {
            assert.equal(layout.focused, en.welcome.next, "Enter goes on");
            if (step === "intro") {
              await app.clickText(en.welcome.next, { roles: ["button"] });
            }
          }
        }
        for (const step of ["view", "license"]) {
          await app.waitFor(
            async () => (await welcomeLayout(app))?.step === step,
            { description: `${step}, on the way back` },
          );
          await app.clickSelector('[data-slot="welcome-back"]');
        }
        await app.waitFor(
          async () => (await welcomeLayout(app))?.step === "intro",
          { description: "back on the intro" },
        );
      }
      assert.equal(
        await app.execute(
          `return document.querySelector("[role='dialog'] [data-slot='step-dots']")?.getAttribute("aria-valuenow");`,
        ),
        "1",
      );

      await app.clickText(en.welcome.next, { roles: ["button"] });
      await app.waitForText(en.welcome.license.title);
      await app.clickText(en.welcome.license.agree, { roles: ["button"] });
      await app.waitForText(en.welcome.view.title);
      assert.equal(
        await app.execute(
          `return document.querySelector('[data-slot="profile-view-option"][aria-checked="true"]')?.dataset.value;`,
        ),
        "grid",
        "the grid is what a new install starts with",
      );
      await app.clickText(en.welcome.next, { roles: ["button"] });
      if (process.platform === "darwin") {
        await app.waitFor(
          async () => {
            const body = await app.bodyText();
            if (body.includes(en.welcome.permissions.title)) {
              await app.clickText(en.welcome.skip, { roles: ["button"] });
              return true;
            }
            return app.execute(
              `return Boolean(document.querySelector('#profile-name'));`,
            );
          },
          { description: "permissions or profile creation" },
        );
      }

      // The welcome ends in the create dialog, its name ready to use.
      const name = await app.waitFor(
        () =>
          app.execute(`
            const input = document.querySelector('#profile-name');
            return input?.value ? { value: input.value, selected: input.selectionEnd - input.selectionStart } : null;
          `),
        { description: "the create dialog with a default name" },
      );
      assert.equal(
        name.value,
        en.createProfile.defaultName.replace("{{n}}", "1"),
      );
      assert.equal(name.selected, name.value.length, "typing replaces it");
      assert.equal(await app.invoke("get_onboarding_completed"), true);
      const chosen = await app.invoke("get_profiles_view");
      assert.deepEqual([chosen.view, chosen.undecided], ["grid", false]);
    },
    { onboardingCompleted: false },
  );
});

/** The tour's coach mark and its anchor, once it is placed and shown. */
async function tourState(app) {
  return app.execute(`
    const card = document.querySelector('[data-slot="onboarding-tour"]');
    if (!card || card.dataset.state !== "shown") return null;
    if (getComputedStyle(card.parentElement).visibility !== "visible") return null;
    return {
      anchor: card.dataset.anchor,
      spotlight: Boolean(document.querySelector('[data-slot="coach-mark-spotlight"]')),
    };
  `);
}

/** Whether a click at the middle of the element lands on it. */
async function takesClick(app, selector) {
  return app.execute(
    `const el = document.querySelector(arguments[0]);
     if (!el) return false;
     const r = el.getBoundingClientRect();
     return document.elementFromPoint(r.left + r.width / 2, r.top + r.height / 2)?.closest(arguments[0]) === el;`,
    [selector],
  );
}

test("the first profile gets one coach mark on its Launch button, and the page stays usable", async () => {
  await withApp(
    "ui-onboarding-tour",
    async (app) => {
      await app.waitForText(en.welcome.title);
      await app.clickText(en.welcome.skip, { roles: ["button"] });
      await app.waitFor(
        () =>
          app.execute(
            `return Boolean(document.querySelector('#profile-name'));`,
          ),
        { description: "the create dialog" },
      );
      assert.equal(await app.invoke("get_onboarding_completed"), true);
      await app.pressShortcut({ key: "Escape" });
      await app.waitFor(
        () => app.execute(`return !document.querySelector('#profile-name');`),
        { description: "create dialog closed" },
      );
      assert.equal(await tourState(app), null, "no mark before a profile");

      await createUiProfile(app, "Tour Profile");
      const mark = await app.waitFor(
        async () => {
          const state = await tourState(app);
          return state?.anchor === "row-launch" ? state : null;
        },
        { description: "the mark on the Launch button" },
      );
      assert.ok(mark.spotlight, "the page is dimmed around the button");
      assert.equal(
        await takesClick(app, '[data-tip-anchor="new-profile"]'),
        true,
        "the dim takes no clicks",
      );
      await app.capture("onboarding-tour-launch");

      await app.pressShortcut({ key: "Escape" });
      await app.waitFor(
        () =>
          app.execute(
            `return !document.querySelector('[data-slot="onboarding-tour"]');`,
          ),
        { description: "the mark gone after Escape" },
      );
    },
    { onboardingCompleted: false, seedDownloadedBrowser: true },
  );
});

test("interface sounds, their pack, volume and kinds stay as saved", async () => {
  await withApp("ui-sounds-setting", async (app) => {
    const sounds = async () => (await app.invoke("get_app_settings")).ui_sounds;
    assert.equal(await sounds(), false, "the harness keeps the suite silent");
    await app.clickSelector('[aria-label="Settings"]');
    await app.waitForText(en.settings.sounds.enabledDescription);
    const toggle = `[role="switch"][aria-label="${en.settings.sounds.enabled}"]`;
    const pack = '[data-slot="settings-sound-pack-option"][data-value="retro"]';
    assert.equal(
      await app.execute(
        `return Boolean(document.querySelector(arguments[0]));`,
        [pack],
      ),
      false,
      "the sound options stay hidden while sounds are off",
    );
    await app.clickSelector(toggle);
    await app.clickSelector(pack);
    await app.clickSelector(
      `[role="switch"][aria-label="${en.settings.sounds.categories.events.label}"]`,
    );
    await app.execute(
      `document.querySelector('[data-slot="settings-sound-volume"] [role="slider"]').focus();`,
    );
    await app.pressShortcut({ key: "\uE012" });
    await settingsSaved(app);
    const saved = await app.invoke("get_app_settings");
    assert.equal(saved.ui_sounds, true);
    assert.equal(saved.ui_sound_pack, "retro");
    assert.equal(saved.ui_sound_events, false);
    assert.equal(saved.ui_sound_volume, 55);
    await app.clickSelector(toggle);
    await settingsSaved(app);
    assert.equal(await sounds(), false);
    await app.restart();
    const restarted = await app.invoke("get_app_settings");
    assert.equal(restarted.ui_sounds, false, "the choice survives a restart");
    assert.equal(restarted.ui_sound_pack, "retro");
  });
});

test("a sound system that never answers does not freeze the window", {
  skip: process.platform !== "linux" && "the page plays its sounds itself",
}, async () => {
  const folder = await mkdtemp(path.join(os.tmpdir(), "donut-audio-"));
  const socket = path.join(folder, "pulse");
  const connections = new Set();
  const server = net.createServer((connection) => {
    connections.add(connection);
    connection.on("error", () => {});
  });
  await new Promise((resolve) => server.listen(socket, resolve));
  try {
    await withApp(
      "ui-audio-server-silent",
      async (app) => {
        // The private display has no window manager to give the focus.
        await app.execute("document.hasFocus = () => true;");
        // WebKitGTK waits for the sound system when the page opens an output,
        // so the page opens none. The meter keeps the longest standstill.
        await app.execute(
          `window.__outputs = 0;
           window.AudioContext = class { constructor() { window.__outputs += 1; } };
           window.__still = 0;
           let last = performance.now();
           setInterval(() => {
             const now = performance.now();
             window.__still = Math.max(window.__still, now - last - 50);
             last = now;
           }, 50);`,
        );
        await app.clickSelector('[aria-label="Settings"]');
        await app.waitForText(en.settings.sounds.enabledDescription);
        await app.pressShortcut({ key: "Escape" });
        await app.waitFor(
          () =>
            app.execute(
              "return !document.body.innerText.includes(arguments[0]);",
              [en.settings.sounds.enabledDescription],
            ),
          { description: "the page still reacts after its sounds" },
        );
        const { outputs, still } = await app.execute(
          "return { outputs: window.__outputs, still: window.__still };",
        );
        assert.equal(outputs, 0, "the page opened a sound output");
        assert.ok(still < 1500, `the page stood still for ${still} ms`);
      },
      {
        settings: { ui_sounds: true },
        extraEnv: {
          PULSE_SERVER: `unix:${socket}`,
          // PipeWire's own socket is in the real one.
          XDG_RUNTIME_DIR: folder,
        },
      },
    );
  } finally {
    for (const connection of connections) connection.destroy();
    server.close();
    await rm(folder, { recursive: true, force: true });
  }
});

test("system and bulk launch settings stay as saved", async () => {
  await withApp("ui-system-launch-settings", async (app) => {
    const before = await app.invoke("get_app_settings");
    assert.equal(before.launch_at_login, false);
    assert.equal(before.reopen_running_profiles, false);
    assert.equal(before.system_notifications, true);
    assert.equal(before.app_icon_badges, true);
    assert.equal(before.bulk_launch_delay_ms, 800);
    assert.equal(before.bulk_launch_concurrency, 3);
    await app.clickSelector('[aria-label="Settings"]');
    await app.waitForText(en.settings.system.launchAtLoginDescription);
    await app.clickSelector("#settings-launch-at-login");
    await app.clickSelector("#settings-reopen-running");
    await app.clickSelector("#settings-system-notifications");
    await app.clickSelector("#settings-app-icon-badges");
    // Each slider steps through its stops: 800 ms -> 1 s, 3 -> 4 at once.
    for (const slot of [
      "settings-bulk-launch-delay",
      "settings-bulk-launch-concurrency",
    ]) {
      await app.execute(
        `document.querySelector('[data-slot="' + arguments[0] + '"] [role="slider"]').focus();`,
        [slot],
      );
      await app.pressShortcut({ key: "\uE014" });
    }
    await settingsSaved(app);
    const saved = await app.invoke("get_app_settings");
    assert.equal(saved.launch_at_login, true);
    assert.equal(saved.reopen_running_profiles, true);
    assert.equal(saved.system_notifications, false);
    assert.equal(saved.app_icon_badges, false);
    assert.equal(saved.bulk_launch_delay_ms, 1000);
    assert.equal(saved.bulk_launch_concurrency, 4);
  });
});

test("translation settings pick a language and manage the downloaded ones", async () => {
  // The list has German and French to and from English. No file downloads.
  const models = http.createServer((request, response) => {
    const file = (fromLang, toLang, fileType) => ({
      fromLang,
      toLang,
      fileType,
      version: "1.0",
      name: `${fileType}.bin`,
      attachment: { hash: "0".repeat(64), size: 9, location: "missing" },
    });
    const data = ["de", "fr"].flatMap((code) =>
      ["model", "vocab"].flatMap((type) => [
        file(code, "en", type),
        file("en", code, type),
      ]),
    );
    response.writeHead(request.url === "/records" ? 200 : 404);
    response.end(JSON.stringify({ data }));
  });
  await new Promise((resolve) => models.listen(0, "127.0.0.1", resolve));
  const text = en.settings.translation;
  try {
    await withApp(
      "ui-translation-settings",
      async (app) => {
        const read = () => app.invoke("get_translation_state");
        const listed = () =>
          app.execute(
            `return document.querySelector('[data-slot="translation-languages"]')?.innerText ?? "";`,
          );
        const installed = path.join(
          app.dataRoot,
          "data",
          "translation",
          "extension",
          "models",
          "de_en",
        );
        await mkdir(installed, { recursive: true });
        await writeFile(path.join(installed, "model"), Buffer.alloc(3_000_000));
        await writeFile(path.join(installed, "vocab"), "v");
        await writeFile(
          path.join(installed, "meta.json"),
          JSON.stringify({
            version: "1.0",
            precision: "int8shiftAll",
            files: ["model", "vocab"],
          }),
        );

        await app.clickSelector('[aria-label="Settings"]');
        await app.waitForText(text.enabledDescription);
        const before = await read();
        assert.equal(before.enabled, false);
        assert.equal(before.target, null);
        await app.clickSelector("#settings-translation");
        await app.waitFor(async () => (await read()).available.length === 3, {
          description: "the list of languages",
        });
        await app.waitFor(async () => (await listed()).includes("German"), {
          description: "the downloaded language",
        });

        // French has no file on the server, and the page says so.
        await pressSelectOption(app, "#settings-translation-add", "French");
        await app.waitForText(text.downloadFailed);
        assert.match(await listed(), /French/);

        await chooseSelectOption(app, "#settings-translation-target", "French");
        await app.waitFor(async () => (await read()).target === "fr", {
          description: "the saved target",
        });
        const config = JSON.parse(
          await readFile(
            path.join(installed, "..", "..", "config.json"),
            "utf8",
          ),
        );
        assert.equal(config.target, "fr");
        assert.equal(config.strings.translate, en.pageTranslation.translate);

        await app.clickSelector(
          `[aria-label="${text.remove.replace("{{language}}", "German")}"]`,
        );
        await app.waitFor(async () => (await read()).languages.length === 0, {
          description: "the removed language",
        });
        assert.equal(existsSync(installed), false);

        await app.clickSelector("#settings-translation");
        await app.waitFor(async () => !(await read()).enabled, {
          description: "translation switched off",
        });
      },
      {
        extraEnv: {
          DONUT_E2E_TRANSLATION_BASE_URL: `http://127.0.0.1:${models.address().port}`,
        },
      },
    );
  } finally {
    models.closeAllConnections();
    await new Promise((resolve) => models.close(resolve));
  }
});

test("the Donut logo marks a stopped sync and opens its page", async () => {
  await withApp(
    "ui-app-attention-sync",
    async (app) => {
      const mark = () =>
        app.execute(
          `return Boolean(document.querySelector('[data-testid="rail-logo-mark"]'));`,
        );
      const icon = {
        count: 0,
        mark: true,
        progress: { kind: "percent", value: 40 },
        attention: false,
      };
      // The backend draws any state, and clears it with the switch off.
      assert.equal(
        await app.invoke("set_app_icon_state", { state: icon }),
        null,
      );
      const health = (state, code) =>
        app.invoke("plugin:event|emit", {
          event: "sync-health-changed",
          payload: { state, ...(code ? { code } : {}), at: 1 },
        });
      await health("error", "SYNC_AUTH_FAILED");
      await app.waitFor(mark, { description: "the logo marks the problem" });
      assert.equal(
        await app.execute(
          `return document.querySelector('[data-slot="rail-logo"]').getAttribute("aria-label");`,
        ),
        en.appAttention.logoLabel.replace(
          "{{what}}",
          en.appAttention.syncStopped,
        ),
      );
      // A pass in progress keeps the mark; the click opens where sync is set up.
      await health("syncing");
      assert.equal(await mark(), true);
      await app.clickSelector('[data-slot="rail-logo"]');
      await app.waitFor(
        () =>
          app.execute(
            `return Boolean(document.querySelector('[data-slot="account-signed-out"]'));`,
          ),
        { description: "the account page without an account" },
      );
      await health("idle");
      await app.waitFor(async () => !(await mark()), {
        description: "a clean pass clears the mark",
      });
      await app.invoke("save_app_settings", {
        settings: {
          ...(await app.invoke("get_app_settings")),
          app_icon_badges: false,
        },
      });
      assert.equal(
        await app.invoke("set_app_icon_state", { state: icon }),
        null,
      );
    },
    { settings: { system_notifications: false } },
  );
});

test("predefined theme remains rendered across navigation and restart", async () => {
  await withApp("ui-theme-predefined", async (app) => {
    await app.clickSelector('[aria-label="Settings"]');
    await app.waitForText("Appearance");
    await chooseThemeCard(app, "settings-theme-option", "light");
    await settingsSaved(app);

    const persisted = await app.invoke("get_app_settings");
    assert.equal(persisted.theme, "light");
    const selected = await waitForTheme(
      app,
      (snapshot) =>
        snapshot.mode === "light" &&
        Object.values(snapshot.inline).every((value) => value === ""),
      "predefined light theme to render without custom variables",
    );
    assert.notEqual(selected.bodyBackground, "");
    assert.notEqual(selected.bodyForeground, "");
    await assertThemeAcrossNavigation(app, selected);

    await app.restart();
    assert.equal((await app.invoke("get_app_settings")).theme, "light");
    await app.waitFor(
      async () =>
        JSON.stringify(await themeSnapshot(app)) === JSON.stringify(selected),
      { description: "predefined light theme after restart" },
    );
  });
});

test("preset and manually customized themes survive navigation and restart", async () => {
  await withApp("ui-theme-custom", async (app) => {
    await app.clickSelector('[aria-label="Settings"]');
    await app.waitForText("Appearance");
    await chooseThemeCard(app, "settings-theme-option", "custom");
    await chooseThemeCard(app, "settings-theme-preset", "dracula");
    await settingsSaved(app);

    const presetSettings = await app.invoke("get_app_settings");
    assert.equal(presetSettings.theme, "custom");
    assert.deepEqual(presetSettings.custom_theme, DRACULA_THEME);
    const preset = await waitForTheme(
      app,
      (snapshot) =>
        snapshot.mode === "dark" &&
        themeVariablesEqual(snapshot.inline, DRACULA_THEME) &&
        themeVariablesEqual(snapshot.resolved, DRACULA_THEME),
      "Dracula preset variables to render",
    );
    await assertThemeAcrossNavigation(app, preset);

    await app.restart();
    assert.deepEqual(
      (await app.invoke("get_app_settings")).custom_theme,
      DRACULA_THEME,
    );
    await app.waitFor(
      async () =>
        JSON.stringify(await themeSnapshot(app)) === JSON.stringify(preset),
      { description: "Dracula preset after restart" },
    );

    await app.clickSelector('[aria-label="Settings"]');
    await app.waitForText("Appearance");
    assert.equal(
      await checkedThemeCard(app, "settings-theme-option"),
      "custom",
    );
    assert.equal(
      await checkedThemeCard(app, "settings-theme-preset"),
      "dracula",
    );
    await dragBackgroundColorPicker(app);
    await settingsSaved(app);

    const customizedSettings = await app.invoke("get_app_settings");
    assert.equal(customizedSettings.theme, "custom");
    assert.notEqual(
      customizedSettings.custom_theme["--background"].toLowerCase(),
      DRACULA_THEME["--background"],
    );
    assert.deepEqual(
      Object.keys(customizedSettings.custom_theme).sort(),
      [...THEME_VARIABLES].sort(),
    );
    const customized = await waitForTheme(
      app,
      (snapshot) =>
        snapshot.mode === "dark" &&
        themeVariablesEqual(snapshot.inline, customizedSettings.custom_theme) &&
        themeVariablesEqual(snapshot.resolved, customizedSettings.custom_theme),
      "manually customized variables to render",
    );
    assert.notEqual(customized.bodyBackground, preset.bodyBackground);
    await assertThemeAcrossNavigation(app, customized);

    await app.restart();
    assert.deepEqual(
      (await app.invoke("get_app_settings")).custom_theme,
      customizedSettings.custom_theme,
    );
    await app.waitFor(
      async () =>
        JSON.stringify(await themeSnapshot(app)) === JSON.stringify(customized),
      { description: "manually customized theme after restart" },
    );
  });
});

test("a light custom preset keeps light component behavior after restart", async () => {
  await withApp("ui-theme-custom-light", async (app) => {
    await app.clickSelector('[aria-label="Settings"]');
    await app.waitForText("Appearance");
    await chooseThemeCard(app, "settings-theme-option", "custom");
    await chooseThemeCard(app, "settings-theme-preset", "ayu-light");
    await settingsSaved(app);

    const selected = await waitForTheme(
      app,
      (snapshot) =>
        snapshot.mode === "light" &&
        themeVariablesEqual(snapshot.inline, AYU_LIGHT_THEME) &&
        themeVariablesEqual(snapshot.resolved, AYU_LIGHT_THEME),
      "Ayu Light variables and light mode to render",
    );
    await assertThemeAcrossNavigation(app, selected);

    await app.restart();
    assert.deepEqual(
      (await app.invoke("get_app_settings")).custom_theme,
      AYU_LIGHT_THEME,
    );
    await app.waitFor(
      async () =>
        JSON.stringify(await themeSnapshot(app)) === JSON.stringify(selected),
      { description: "Ayu Light preset after restart" },
    );
  });
});

const EXTENSION_STRINGS = en.extensions;

/**
 * Answer the native directory picker from inside the webview.
 *
 * "Load unpacked" calls `open({ directory: true })` from
 * `@tauri-apps/plugin-dialog`, which puts an OS window on screen that no
 * WebDriver can reach. The call leaves the page as the `plugin:dialog|open` IPC
 * command, but Tauri locks its own entry points down: `invoke`, `ipc` and
 * `postMessage` are all installed with
 * `Object.defineProperty(window.__TAURI_INTERNALS__, name, { value })`, so they
 * are non-writable and cannot be wrapped. The seam underneath them is the
 * transport, which POSTs the command through `fetch` to
 * `ipc://localhost/<command>`. Answering that one request with the shape Tauri
 * expects (`Tauri-Response: ok` plus a JSON body) resolves the picker with a
 * folder and needs no test-only hook in the production component. Every other
 * command still reaches the real backend.
 */
async function stubFolderPicker(app, folder) {
  await app.execute(
    `const folder = arguments[0];
     if (!window.__donutOriginalFetch) {
       window.__donutOriginalFetch = window.fetch;
     }
     window.__donutFolderPickerCalls = [];
     window.fetch = function (input, init) {
       const url = String(
         typeof input === "string" ? input : (input && input.url) || "",
       );
       let command = "";
       try {
         command = decodeURIComponent(url.split("/").pop() || "");
       } catch (_error) {
         command = "";
       }
       if (command === "plugin:dialog|open") {
         let payload = null;
         try {
           payload = JSON.parse((init && init.body) || "null");
         } catch (_error) {
           payload = null;
         }
         window.__donutFolderPickerCalls.push(payload);
         return Promise.resolve(
           new Response(JSON.stringify(folder), {
             status: 200,
             headers: {
               "content-type": "application/json",
               "Tauri-Response": "ok",
             },
           }),
         );
       }
       return window.__donutOriginalFetch.apply(window, arguments);
     };
     return true;`,
    [folder],
  );
}

/** Restores the real transport and returns what the picker was asked for. */
async function restoreFolderPicker(app) {
  return app.execute(
    `const calls = window.__donutFolderPickerCalls ?? [];
     if (window.__donutOriginalFetch) {
       window.fetch = window.__donutOriginalFetch;
       delete window.__donutOriginalFetch;
     }
     delete window.__donutFolderPickerCalls;
     return calls;`,
  );
}

async function openExtensionsPage(app) {
  await app.clickSelector('[aria-label="Extensions"]');
  await app.waitFor(
    () =>
      app.execute(`return Boolean(document.querySelector(arguments[0]));`, [
        `[aria-label="${EXTENSION_STRINGS.loadUnpacked}"]`,
      ]),
    { description: "extension management page" },
  );
}

async function stageUnpackedFolder(app, folder) {
  await stubFolderPicker(app, folder);
  await app.clickSelector(`[aria-label="${EXTENSION_STRINGS.loadUnpacked}"]`);
  await app.waitFor(
    () =>
      app.execute(
        `return Boolean(document.querySelector("#ext-link-folder"));`,
      ),
    {
      description:
        "staged folder import form (the intercepted directory picker has to resolve)",
    },
  );
}

async function uploadArchiveThroughUi(app, archivePath, typedName) {
  // The real control is a hidden file input a button clicks for the user;
  // WebDriver can only type a path into an input it can see.
  await app.execute(`
    const input = document.querySelector("#ext-file-input");
    input.classList.remove("hidden");
    input.style.position = "fixed";
    input.style.left = "12px";
    input.style.bottom = "12px";
  `);
  const input = await app.session.findCss("#ext-file-input");
  await app.session.sendKeys(input, archivePath);
  await app.waitForText(path.basename(archivePath));
  await app.execute(`
    const input = document.querySelector("#ext-file-input");
    input.classList.add("hidden");
    input.removeAttribute("style");
  `);
  await app.fillSelector(
    `input[placeholder="${EXTENSION_STRINGS.namePlaceholder}"]`,
    typedName,
  );
  await app.clickText(en.common.buttons.add, { roles: ["button"] });
}

/** The link checkbox plus the copy that is supposed to explain it. */
async function linkCheckboxState(app, id) {
  return app.execute(
    `const checkbox = document.querySelector("#" + arguments[0]);
     const label = document.querySelector('label[for="' + arguments[0] + '"]');
     const help = label?.parentElement?.querySelector("p");
     return checkbox
       ? {
           checked: checkbox.getAttribute("data-state") === "checked",
           label: (label?.innerText ?? "").trim(),
           help: (help?.innerText ?? "").trim(),
         }
       : null;`,
    [id],
  );
}

function extensionRowScript(body) {
  return `const wanted = arguments[0];
     const row = [...document.querySelectorAll("tbody tr")].find((candidate) => {
       const cells = [...candidate.querySelectorAll("td")];
       return cells.length >= 7 && (cells[2].querySelector("button > span")?.textContent || cells[2].innerText || "").trim() === wanted;
     });
     ${body}`;
}

async function extensionRow(app, name) {
  return app.execute(
    extensionRowScript(`if (!row) return null;
     const cells = [...row.querySelectorAll("td")];
     const sync = row.querySelector('[data-slot="animated-switch"]');
     return {
       name: (cells[2].querySelector("button > span")?.textContent || cells[2].innerText || "").trim(),
       source: (cells[4].innerText || "").trim(),
       syncChecked: sync ? sync.getAttribute("data-state") === "checked" : null,
       syncDisabled: sync ? sync.disabled === true : null,
     };`),
    [name],
  );
}

async function extensionEditButton(app, name) {
  return app.execute(
    extensionRowScript(
      `return row ? row.querySelector("td:last-child button") : null;`,
    ),
    [name],
  );
}

async function dialogText(app, title) {
  return app.execute(
    `const wanted = arguments[0];
     const dialog = [...document.querySelectorAll("[role='dialog']")]
       .reverse()
       .find((node) =>
         [...node.querySelectorAll("[data-slot='dialog-title']")].some(
           (heading) => (heading.textContent || "").trim() === wanted,
         ),
       );
     return dialog ? (dialog.innerText || "").trim() : null;`,
    [title],
  );
}

async function toastTexts(app) {
  return app.execute(
    `return [...document.querySelectorAll("[data-sonner-toast]")]
       .map((toast) => (toast.innerText || "").trim())
       .filter(Boolean);`,
  );
}

test("an uploaded archive and a loaded folder both import, each under its own source", async () => {
  await withApp("ui-extension-import-sources", async (app) => {
    const archivePath = path.join(app.root, "ui-archive-extension.zip");
    await writeFile(archivePath, Buffer.from(extensionZipBase64(), "base64"));
    const folder = await writeUnpackedExtension(
      path.join(app.root, "fixtures", "ui-copied-extension"),
      { name: "Donut UI Copied Folder" },
    );

    await openExtensionsPage(app);
    await uploadArchiveThroughUi(
      app,
      archivePath,
      "Overridden By The Manifest",
    );
    await app.waitForText("Donut E2E Fixture");

    await stageUnpackedFolder(app, folder);
    assert.ok(await app.visibleTextIncludes(EXTENSION_STRINGS.selectedFolder));
    assert.ok(
      await app.visibleTextIncludes(folder),
      "the staged import has to name the folder it is about to read",
    );
    const staged = await linkCheckboxState(app, "ext-link-folder");
    assert.equal(staged?.checked, false, "linking a folder has to be opt-in");
    assert.equal(staged.help, EXTENSION_STRINGS.linkFolderOff);
    await app.clickText(en.common.buttons.add, { roles: ["button"] });
    await app.waitForText("Donut UI Copied Folder");

    const pickerCalls = await restoreFolderPicker(app);
    assert.equal(pickerCalls.length, 1, "Load unpacked has to open the picker");
    assert.equal(pickerCalls[0].options.directory, true);
    assert.equal(pickerCalls[0].options.multiple, false);
    assert.equal(
      pickerCalls[0].options.title,
      EXTENSION_STRINGS.selectFolderTitle,
    );

    assert.notEqual(
      EXTENSION_STRINGS.source.archive,
      EXTENSION_STRINGS.source.unpacked,
    );
    assert.equal(
      (await extensionRow(app, "Donut E2E Fixture"))?.source,
      EXTENSION_STRINGS.source.archive,
    );
    assert.equal(
      (await extensionRow(app, "Donut UI Copied Folder"))?.source,
      EXTENSION_STRINGS.source.unpacked,
    );

    const extensions = await app.invoke("list_extensions");
    assert.equal(extensions.length, 2);
    const copied = extensions.find(
      (extension) => extension.name === "Donut UI Copied Folder",
    );
    assert.equal(copied.source_kind, "unpacked");
    assert.equal(
      copied.linked_path,
      null,
      "an unlinked folder import is copied into the store, not pointed at",
    );
    assert.equal(copied.file_type, "zip");
    const archive = extensions.find(
      (extension) => extension.name === "Donut E2E Fixture",
    );
    assert.equal(archive.source_kind, "archive");
    assert.equal(archive.linked_path, null);
  });
});

test("linking a folder says what it costs, records the path, and locks that row's sync off", async () => {
  await withApp("ui-extension-linked-folder", async (app) => {
    await app.invoke("add_extension", {
      name: "Copied Neighbour",
      fileName: "ui-neighbour-extension.zip",
      fileData: [...Buffer.from(extensionZipBase64(), "base64")],
    });
    const folder = await writeUnpackedExtension(
      path.join(app.root, "fixtures", "ui-linked-extension"),
      { name: "Donut UI Linked Folder" },
    );

    await openExtensionsPage(app);
    await app.waitForText("Donut E2E Fixture");
    await stageUnpackedFolder(app, folder);

    const off = await linkCheckboxState(app, "ext-link-folder");
    assert.equal(off?.checked, false);
    assert.equal(off.label, EXTENSION_STRINGS.linkFolder);
    assert.equal(off.help, EXTENSION_STRINGS.linkFolderOff);

    await app.clickSelector("#ext-link-folder");
    const on = await app.waitFor(
      async () => {
        const state = await linkCheckboxState(app, "ext-link-folder");
        return state?.checked ? state : false;
      },
      { description: "link checkbox to turn on" },
    );
    assert.equal(on.help, EXTENSION_STRINGS.linkFolderOn);
    assert.notEqual(
      on.help,
      off.help,
      "the checkbox has to say what turning it on changes",
    );

    await app.clickText(en.common.buttons.add, { roles: ["button"] });
    await app.waitForText("Donut UI Linked Folder");
    assert.equal((await restoreFolderPicker(app)).length, 1);

    const linkedRow = await extensionRow(app, "Donut UI Linked Folder");
    assert.equal(linkedRow?.source, EXTENSION_STRINGS.source.linked);
    assert.equal(linkedRow.syncChecked, false);
    assert.equal(linkedRow.syncDisabled, true);
    assert.equal(
      (await extensionRow(app, "Donut E2E Fixture"))?.syncDisabled,
      false,
      "only the linked row loses its sync control",
    );

    const linked = (await app.invoke("list_extensions")).find(
      (extension) => extension.name === "Donut UI Linked Folder",
    );
    assert.equal(linked.linked_path, await realpath(folder));
    assert.equal(linked.file_type, "unpacked");
    assert.equal(linked.sync_enabled, false);
  });
});

test("the edit dialog replaces an extension's payload from a folder", async () => {
  await withApp("ui-extension-replace-from-folder", async (app) => {
    const original = await app.invoke("add_extension", {
      name: "Replaced Later",
      fileName: "ui-original-extension.zip",
      fileData: [...Buffer.from(extensionZipBase64(), "base64")],
    });
    assert.equal(original.version, "1.0.0");
    const folder = await writeUnpackedExtension(
      path.join(app.root, "fixtures", "ui-replacement-extension"),
      { name: "Donut UI Replacement", version: "3.1.4" },
    );

    await openExtensionsPage(app);
    await app.waitForText("Donut E2E Fixture");
    const editButton = await extensionEditButton(app, "Donut E2E Fixture");
    assert.ok(editButton, "the extension row's edit control was not visible");
    await app.clickElement(editButton, "extension edit button");
    const beforeReplace = await app.waitFor(
      () => dialogText(app, EXTENSION_STRINGS.editExtension),
      { description: "extension edit dialog" },
    );
    assert.ok(beforeReplace.includes(EXTENSION_STRINGS.source.label));
    assert.ok(beforeReplace.includes(EXTENSION_STRINGS.source.archive));

    await stubFolderPicker(app, folder);
    await app.clickTextIn('[role="dialog"]', EXTENSION_STRINGS.selectFolder, {
      roles: ["button"],
    });
    await app.waitFor(
      async () =>
        (await dialogText(app, EXTENSION_STRINGS.editExtension))?.includes(
          folder,
        ),
      { description: "chosen replacement folder" },
    );
    const replaceLink = await linkCheckboxState(app, "ext-edit-link-folder");
    assert.equal(replaceLink?.checked, false);
    assert.equal(replaceLink.help, EXTENSION_STRINGS.linkFolderOff);

    await app.clickTextIn('[role="dialog"]', en.common.buttons.save, {
      roles: ["button"],
    });
    await app.waitFor(
      async () =>
        (await toastTexts(app)).some((text) =>
          text.includes(EXTENSION_STRINGS.updateSuccess),
        ),
      { description: "extension update confirmation" },
    );
    assert.equal((await restoreFolderPicker(app)).length, 1);

    const extensions = await app.invoke("list_extensions");
    assert.equal(
      extensions.length,
      1,
      "replacing a payload must not add a second extension",
    );
    const [updated] = extensions;
    assert.equal(updated.id, original.id);
    assert.equal(updated.source_kind, "unpacked");
    assert.equal(updated.linked_path, null);
    assert.equal(updated.file_name, "ui-replacement-extension.zip");
    assert.equal(updated.version, "3.1.4");
    // The dialog's own name field stays authoritative, so the row keeps its
    // name while the payload underneath it is swapped.
    assert.equal(updated.name, "Donut E2E Fixture");

    await app.waitFor(
      async () =>
        (await extensionRow(app, "Donut E2E Fixture"))?.source ===
        EXTENSION_STRINGS.source.unpacked,
      { description: "replaced row to report its new source" },
    );
  });
});

test("a folder with no manifest fails with the translated reason, not a raw code", async () => {
  await withApp("ui-extension-manifest-missing", async (app) => {
    const folder = path.join(app.root, "fixtures", "ui-not-an-extension");
    await mkdir(folder, { recursive: true });
    await writeFile(path.join(folder, "readme.txt"), "no manifest here\n");

    await openExtensionsPage(app);
    await stageUnpackedFolder(app, folder);
    await app.clickText(en.common.buttons.add, { roles: ["button"] });

    const expected = en.backendErrors.extensionManifestMissing;
    await app.waitFor(
      async () =>
        (await toastTexts(app)).some((text) => text.includes(expected)),
      { description: "translated manifest-missing toast" },
    );
    const toasts = await toastTexts(app);
    assert.ok(
      toasts.every((text) => !text.includes("EXTENSION_MANIFEST_MISSING")),
      `a raw backend code reached the user: ${JSON.stringify(toasts)}`,
    );
    assert.ok(
      toasts.every((text) => !text.includes(EXTENSION_STRINGS.uploadFailed)),
      "the generic fallback would hide which folder problem this was",
    );
    assert.deepEqual(await app.invoke("list_extensions"), []);
    assert.equal((await restoreFolderPicker(app)).length, 1);
  });
});

test("scheduled recipes stay behind the plan, and a schedule is built from the form", async () => {
  await withApp(
    "ui-agent-schedules",
    async (app) => {
      const profile = await createUiProfile(app, "Scheduled Profile");
      const user = (plan) => ({
        logged_in_at: new Date().toISOString(),
        user: {
          id: "ui-schedules",
          email: "schedules@example.test",
          plan,
          planPeriod: "monthly",
          subscriptionStatus: "active",
          profileLimit: 50,
          cloudProfilesUsed: 0,
          proxyBandwidthLimitMb: 0,
          proxyBandwidthUsedMb: 0,
          proxyBandwidthExtraMb: 0,
          isPrimaryDevice: true,
        },
      });
      await stubCommand(app, "get_mcp_remote_status", {
        enabled: true,
        connected: true,
        instanceId: "ui-schedules",
        lastError: null,
      });
      await stubCommand(app, "get_agent_recipes", [
        {
          id: "r1",
          name: "Check orders",
          steps: [{ type: "navigate", url: "https://example.com" }],
        },
      ]);
      await stubCommand(app, "list_agent_schedules", [
        {
          id: "s1",
          name: "Hourly check",
          enabled: true,
          target: "fleet",
          recipeId: "r1",
          profileIds: [profile.id],
          groupId: null,
          cadence: "interval",
          daysMask: 31,
          runAtMinute: 540,
          timezone: "UTC",
          runOnceAt: null,
          intervalMinutes: 60,
          nextRunAt: new Date(Date.now() + 3_600_000).toISOString(),
          lastRunAt: null,
        },
      ]);
      await stubCommand(app, "create_agent_schedule", { id: "s2" });
      const calls = (command) =>
        app.execute(
          "return (window.__donutStubbedCalls ?? []).filter((c) => c.command === arguments[0]).map((c) => c.payload);",
          [command],
        );

      const signIn = async (plan) => {
        await stubCommand(app, "cloud_get_user", user(plan));
        await app.invoke("plugin:event|emit", {
          event: "cloud-auth-changed",
          payload: null,
        });
      };

      // A plan without schedules never reaches the form.
      await signIn("free");
      await app.clickSelector(`[aria-label="${en.rail.agent}"]`);
      // Every account has the agent, and connected agents wait beside it.
      await openAgentSettings(app, "console");
      await app.clickSelector('[data-testid="agent-tab-schedules"]');
      await app.waitForText(en.agent.schedules.needsPlan);
      assert.equal(
        await app.execute(
          `return !document.querySelector('[data-slot="agent-schedule"], [data-slot="agent-schedule-new"]');`,
        ),
        true,
        "no list and no form without the plan",
      );
      await app.clickSelector(`[aria-label="${en.rail.profiles}"]`);

      await signIn("pro");
      // Turning paid opens the one-time welcome; close it first.
      await app.waitFor(
        () =>
          app.execute(
            `return Boolean(document.querySelector('[role="dialog"]'));`,
          ),
        { description: "the paid welcome" },
      );
      await dismissSurface(app);
      await app.waitFor(
        () => app.execute(`return !document.querySelector('[role="dialog"]');`),
        { description: "the welcome closed" },
      );
      await app.clickSelector(`[aria-label="${en.rail.agent}"]`);
      // The page is still on the connected agents.
      await app.clickSelector('[data-testid="agent-tab-schedules"]');
      await app.waitFor(
        () =>
          app.execute(
            `return document.querySelector('[data-slot="agent-schedule"]')?.innerText ?? null;`,
          ),
        { description: "the stored schedule" },
      );
      const row = await app.execute(
        `return document.querySelector('[data-slot="agent-schedule"]').innerText;`,
      );
      assert.match(row, /Hourly check/);
      assert.match(
        row,
        new RegExp(
          en.agent.schedules.summaryInterval.replace("{{minutes}}", "60"),
        ),
      );

      await app.clickSelector('[data-slot="agent-schedule-new"]');
      await app.fillSelector("#agent-schedule-name", "Weekday check");
      await app.clickSelector(`#agent-schedule-profile-${profile.id}`);
      // A webhook must be https; the form says so and does not save.
      const saveDisabled = () =>
        app.execute(
          `return document.querySelector('[data-slot="agent-schedule-save"]').disabled;`,
        );
      await app.fillSelector(
        "#agent-schedule-webhook",
        "http://hooks.example.test/donut",
      );
      await app.waitFor(saveDisabled, { description: "save refused" });
      await app.fillSelector(
        "#agent-schedule-webhook",
        "https://hooks.example.test/donut",
      );
      await app.waitFor(async () => !(await saveDisabled()), {
        description: "save allowed",
      });
      await app.capture("agent-schedule-editor");
      await app.clickSelector('[data-slot="agent-schedule-save"]');
      await app.waitFor(
        async () => (await calls("create_agent_schedule")).length === 1,
        {
          description: "the schedule sent to the cloud",
        },
      );
      const [created] = await calls("create_agent_schedule");
      assert.equal(created.schedule.name, "Weekday check");
      assert.equal(created.schedule.recipeId, "r1");
      assert.equal(created.schedule.target, "fleet");
      assert.deepEqual(created.schedule.profileIds, [profile.id]);
      assert.equal(created.schedule.cadence, "weekly");
      assert.equal(
        created.schedule.daysMask,
        0b0011111,
        "Monday to Friday by default",
      );
      assert.equal(created.schedule.runAtMinute, 9 * 60);
      assert.ok(created.schedule.timezone);
      assert.equal(created.schedule.enabled, true);
      assert.equal(created.schedule.notifyEmail, true, "email on by default");
      assert.equal(
        created.schedule.webhookUrl,
        "https://hooks.example.test/donut",
      );
      assert.equal(
        created.schedule.intervalMinutes,
        undefined,
        "only the weekly fields",
      );

      // A recipe also runs once on demand: the profile and the place it runs
      // go to the cloud, which replays it.
      await stubCommand(app, "run_agent_recipe_now", { id: "replay-1" });
      await app.clickSelector('[data-testid="agent-tab-recipes"]');
      await app.clickSelector(
        `[data-slot="agent-recipe-run"][aria-label="${en.agent.recipes.runAria.replace("{{name}}", "Check orders")}"]`,
      );
      await app.clickSelector('[data-slot="agent-recipe-run-profile"]');
      await app.clickText("Scheduled Profile", { roles: ["option"] });
      await app.clickSelector('[data-slot="agent-recipe-run-start"]');
      await app.waitFor(
        async () => (await calls("run_agent_recipe_now")).length === 1,
        { description: "the run sent to the cloud" },
      );
      const [run] = await calls("run_agent_recipe_now");
      assert.equal(run.recipeId, "r1");
      assert.equal(run.profileId, profile.id);
      assert.equal(run.target, "desktop", "a connected desktop runs it here");
      await dismissSurface(app);

      // The recorder says "nothing recorded" only after a recording without
      // a step, never for a profile that was only picked.
      const running = (await app.invoke("list_browser_profiles")).map(
        (item) => ({ ...item, process_id: 1 }),
      );
      await stubCommand(app, "list_browser_profiles", running);
      const status = (recording) => ({
        recording,
        steps: [],
        profile_id: profile.id,
      });
      await stubCommand(app, "start_recipe_recording", status(true));
      await stubCommand(app, "stop_recipe_recording", status(false));
      await app.invoke("plugin:event|emit", {
        event: "profiles-changed",
        payload: null,
      });
      await app.waitFor(
        () =>
          app.execute(
            `return document.querySelector("#agent-recorder-profile")?.disabled === false;`,
          ),
        { description: "a running profile to record" },
      );
      await app.clickSelector("#agent-recorder-profile");
      await app.clickText("Scheduled Profile", { roles: ["option"] });
      const recorder = () =>
        app.execute(
          `return document.querySelector('[data-slot="agent-recipe-recorder"]').innerText;`,
        );
      const press = (label) =>
        app.execute(
          `[...document.querySelectorAll('[data-slot="agent-recipe-recorder"] button')].find((b) => b.innerText.trim() === arguments[0]).click();`,
          [label],
        );
      const words = en.agent.recipes.recording;
      assert.ok(!(await recorder()).includes(words.empty));
      await press(words.record);
      await app.waitForText(words.stop);
      await press(words.stop);
      await app.waitFor(async () => (await recorder()).includes(words.empty), {
        description: "an empty recording says so",
      });
    },
    { seedDownloadedBrowser: true },
  );
});

test("a launcher seat opens the team's profiles but cannot change them, and an owner reads the team's log", async () => {
  await withApp(
    "ui-team-roles",
    async (app) => {
      const profile = await createUiProfile(app, "Team Profile");
      const group = await app.invoke("create_profile_group", { name: "Shop" });
      const calls = (command) =>
        app.execute(
          "return (window.__donutStubbedCalls ?? []).filter((c) => c.command === arguments[0]).map((c) => c.payload);",
          [command],
        );
      const user = (teamRole) => ({
        logged_in_at: new Date().toISOString(),
        user: {
          id: "ui-team-seat",
          email: "seat@example.test",
          plan: "team",
          planPeriod: "monthly",
          subscriptionStatus: "active",
          profileLimit: 50,
          cloudProfilesUsed: 0,
          proxyBandwidthLimitMb: 0,
          proxyBandwidthUsedMb: 0,
          proxyBandwidthExtraMb: 0,
          isPrimaryDevice: true,
          teamId: "team-1",
          teamName: "Shop team",
          teamRole,
        },
      });
      const signIn = async (teamRole) => {
        await stubCommand(app, "cloud_get_user", user(teamRole));
        await app.invoke("plugin:event|emit", {
          event: "cloud-auth-changed",
          payload: null,
        });
      };
      // A paid seat opens the one-time welcome; close it when it comes.
      const closeWelcome = async () => {
        const opened = await app
          .waitFor(
            () =>
              app.execute(
                `return Boolean(document.querySelector('[role="dialog"]'));`,
              ),
            { timeoutMs: 4000, description: "the paid welcome" },
          )
          .catch(() => false);
        if (!opened) return;
        await dismissSurface(app);
        await app.waitFor(
          () =>
            app.execute(`return !document.querySelector('[role="dialog"]');`),
          { description: "the welcome closed" },
        );
      };

      const launcherSeat = path.join(app.root, "donut", "e2e-team-read-only");
      await writeFile(launcherSeat, "");
      await signIn("launcher");
      await closeWelcome();
      await app.waitFor(
        () =>
          app.execute(
            `return document.querySelector('[data-testid="team-read-only-notice"]')?.innerText ?? null;`,
          ),
        { description: "the launcher notice" },
      );
      assert.equal(
        await app.execute(
          `return Boolean(document.querySelector('[data-tip-anchor="new-profile"]'));`,
        ),
        false,
        "a launcher is not offered a new profile",
      );
      await app.capture("team-launcher-profiles");

      // The app refuses the edit itself; the profile stays as the team set it.
      assert.match(
        await app.invokeError("rename_profile", {
          profileId: profile.id,
          newName: "Renamed by a launcher",
        }),
        /"code":"TEAM_ROLE_READ_ONLY"/,
      );
      assert.match(
        await app.invokeError("create_profile_group", { name: "Blocked" }),
        /"code":"TEAM_ROLE_READ_ONLY"/,
      );
      const profiles = await app.invoke("list_browser_profiles");
      assert.equal(
        profiles.find((p) => p.id === profile.id)?.name,
        "Team Profile",
      );

      await stubCommand(app, "list_team_activity", {
        items: [
          {
            id: 3,
            at: new Date().toISOString(),
            actor: {
              userId: "u-admin",
              email: "admin@example.test",
              kind: "desktop",
            },
            action: "profile.update",
            target: { type: "profile", id: profile.id, name: null },
            detail: { fields: ["tags", "dns_server"] },
            source: "client",
          },
          {
            id: 2,
            at: new Date(Date.now() - 60_000).toISOString(),
            actor: {
              userId: "u-launcher",
              email: "launcher@example.test",
              kind: "desktop",
            },
            action: "profile.launch",
            target: { type: "profile", id: profile.id, name: null },
            detail: null,
            source: "server",
          },
          {
            id: 1,
            at: new Date(Date.now() - 120_000).toISOString(),
            actor: {
              userId: "u-launcher",
              email: "launcher@example.test",
              kind: "web",
            },
            action: "member.join",
            target: { type: "member", id: "u-launcher", name: null },
            detail: null,
            source: "server",
          },
        ],
        nextCursor: null,
      });
      await rm(launcherSeat);
      await stubCommand(app, "list_team_members", [
        {
          userId: "ui-team-seat",
          email: "seat@example.test",
          role: "owner",
          groupAccess: null,
        },
        {
          userId: "u-admin",
          email: "admin@example.test",
          role: "admin",
          groupAccess: null,
        },
        {
          userId: "u-launcher",
          email: "launcher@example.test",
          role: "launcher",
          groupAccess: null,
        },
      ]);
      await signIn("owner");
      await closeWelcome();
      await app.clickSelector(`[aria-label="${en.rail.account}"]`);
      await app.clickText(en.account.tabs.teamActivity, { roles: ["tab"] });
      await app.waitFor(
        () =>
          app.execute(
            `return document.querySelectorAll('[data-testid="team-activity"] li').length === 3;`,
          ),
        { description: "the team's log" },
      );
      const rows = await app.execute(
        `return [...document.querySelectorAll('[data-testid="team-activity"] li')].map((row) => row.innerText);`,
      );
      // An id in the log reads as the name this computer has for it.
      assert.match(
        rows[0],
        new RegExp(
          en.teamActivity.actions.profileUpdate.replace(
            "{{target}}",
            "Team Profile",
          ),
        ),
      );
      assert.match(rows[0], new RegExp(en.teamActivity.fields.dnsServer));
      assert.match(rows[0], new RegExp(en.teamActivity.via.desktop));
      assert.match(
        rows[1],
        new RegExp(
          en.teamActivity.actions.profileLaunch.replace(
            "{{target}}",
            "Team Profile",
          ),
        ),
      );
      assert.match(rows[2], new RegExp(en.teamActivity.actions.memberJoin));
      await app.capture("team-activity-log");

      // A filter reads the log again, narrowed in the cloud.
      await app.clickSelector('[data-testid="team-activity-member"]');
      await app.clickText("launcher@example.test", { roles: ["option"] });
      await app.waitFor(
        async () =>
          (await calls("list_team_activity")).some(
            (payload) => payload?.filter?.actorUserId === "u-launcher",
          ),
        { description: "the log read for one member" },
      );

      // The export saves what the filters show.
      await stubCommand(app, "plugin:dialog|save", "/tmp/team-activity.csv");
      await stubCommand(app, "export_team_activity_csv", 3);
      await app.clickSelector('[data-testid="team-activity-export"]');
      await app.waitFor(
        async () => (await calls("export_team_activity_csv")).length === 1,
        { description: "the CSV export" },
      );
      const [exported] = await calls("export_team_activity_csv");
      assert.equal(exported.path, "/tmp/team-activity.csv");
      assert.equal(exported.filter.actorUserId, "u-launcher");

      // The export's toast lies over the editor's Save until it leaves.
      await app.waitFor(async () => (await toastTexts(app)).length === 0, {
        description: "the export toast gone",
      });

      // Access by group: the owner limits the launcher to one group.
      await app.clickText(en.account.tabs.teamAccess, { roles: ["tab"] });
      await app.waitFor(
        () =>
          app.execute(
            `return document.querySelectorAll('[data-testid="team-access"] li').length === 3;`,
          ),
        { description: "the team's members" },
      );
      assert.equal(
        await app.execute(
          `return document.querySelectorAll('[data-member="ui-team-seat"] button').length;`,
        ),
        0,
        "the owner is never limited",
      );
      await stubCommand(app, "set_team_member_access", {
        userId: "u-launcher",
        email: "launcher@example.test",
        role: "launcher",
        groupAccess: [group.id],
      });
      await app.clickSelector('[data-member="u-launcher"] button');
      await app.clickSelector('label[for="access-some-u-launcher"]');
      await app.clickSelector(`#access-u-launcher-${group.id}`);
      await app.capture("team-access-editor");
      await app.clickSelector('[data-testid="team-access-save"]');
      await app.waitFor(
        async () => (await calls("set_team_member_access")).length === 1,
        { description: "the access sent to the cloud" },
      );
      const [access] = await calls("set_team_member_access");
      assert.deepEqual(access, { userId: "u-launcher", groups: [group.id] });
      await app.waitFor(
        async () =>
          (
            await app.execute(
              `return document.querySelector('[data-member="u-launcher"]')?.innerText ?? "";`,
            )
          ).includes(en.teamAccess.someGroups_one.replace("{{count}}", "1")),
        { description: "the new access on the row" },
      );
      await dismissSurface(app);
    },
    { seedDownloadedBrowser: true },
  );
});

test("the agent page guides setup, then shows agents, requests, notes, take-overs and the pause live", async () => {
  await withApp(
    "ui-agent",
    async (app) => {
      await app.waitForText("No profiles yet");
      const painted = (testId) =>
        app.execute(
          `const el = document.querySelector('[data-testid="' + arguments[0] + '"]');
         if (!el) return null;
         const rect = el.getBoundingClientRect();
         const style = getComputedStyle(el);
         return rect.width > 0 && rect.height > 0 && Number(style.opacity) === 1 && style.visibility === "visible"
           ? el.innerText.trim()
           : null;`,
          [testId],
        );
      const waitPainted = (testId) =>
        app.waitFor(() => painted(testId), { description: testId });
      const absent = (testId) =>
        app.waitFor(
          () =>
            app.execute(
              `return !document.querySelector('[data-testid="' + arguments[0] + '"]');`,
              [testId],
            ),
          { description: `${testId} gone` },
        );

      // Signed out, the page says what is missing instead of showing controls.
      await app.clickSelector(`[aria-label="${en.rail.agent}"]`);
      const signedOut = await waitPainted("agent-setup-signed-out");
      assert.match(signedOut, new RegExp(en.agent.setup.signedOutTitle));
      assert.equal(await painted("agent-pause-switch"), null);
      // Leaving the page unmounts it, so the next visit reads the stubs below.
      await app.clickSelector(`[aria-label="${en.rail.profiles}"]`);
      await absent("agent-page");

      const profile = await createUiProfile(app, "Agent UI Profile");
      const now = Date.now();
      try {
        await stubCommand(app, "cloud_get_user", {
          logged_in_at: new Date().toISOString(),
          user: {
            id: "ui-agent",
            email: "agent@example.test",
            plan: "pro",
            planPeriod: "monthly",
            subscriptionStatus: "active",
            profileLimit: 50,
            cloudProfilesUsed: 0,
            proxyBandwidthLimitMb: 0,
            proxyBandwidthUsedMb: 0,
            proxyBandwidthExtraMb: 0,
            isPrimaryDevice: true,
          },
        });
        await stubCommand(app, "get_mcp_remote_status", {
          enabled: true,
          connected: true,
          instanceId: "ui-agent-instance",
          lastError: null,
        });
        const base = {
          session_id: "ui-s1",
          profile_id: null,
          choices: [],
          answer: null,
          answered_at: null,
          delivered_to: [],
          done: null,
          total: null,
        };
        const question = {
          ...base,
          id: 9001,
          at: now - 5000,
          kind: "question",
          text: "Which shipping address should I use?",
          choices: ["Home", "Office"],
          state: "open",
        };
        const help = {
          ...base,
          id: 9002,
          at: now - 4000,
          kind: "help",
          text: "Solve the verification on the sign-in page",
          profile_id: profile.id,
          state: "open",
        };
        await stubCommand(app, "get_agent_console", {
          sessions: [
            {
              session_id: "ui-s1",
              client_name: "Claude Code",
              client_version: "2.1.0",
              connected_at: now - 60_000,
              last_seen_at: now - 1000,
              calls: 3,
              errors: 1,
              ended: false,
              status: {
                message: "Checking orders",
                done: 2,
                total: 5,
                profile_id: null,
                updated_at: now - 2000,
              },
            },
          ],
          activity: [
            {
              id: 9100,
              at: now - 3000,
              session_id: "ui-s1",
              tool: "navigate",
              profile_id: profile.id,
              profile_count: null,
              ok: true,
              error_code: null,
              duration_ms: 420,
              detail: "shop.example.com",
            },
            {
              id: 9101,
              at: now - 2500,
              session_id: "ui-s1",
              tool: "click_locator",
              profile_id: profile.id,
              profile_count: null,
              ok: false,
              error_code: "LOCATOR_NO_MATCH",
              duration_ms: 90,
              detail: null,
            },
          ],
          thread: [question, help],
          holds: [
            {
              profile_id: profile.id,
              since: now - 4000,
              note: null,
              request_id: 9002,
            },
          ],
          paused: null,
          quota: { limit: 2000, used: 240, resets_in_secs: 1200 },
        });
        await stubCommand(app, "answer_agent_request", {
          ...question,
          state: "answered",
          answer: "Office",
          answered_at: now,
        });
        await stubCommand(app, "set_app_icon_state", null);
        await app.invoke("plugin:event|emit", {
          event: "cloud-auth-changed",
          payload: null,
        });
        await app.invoke("plugin:event|emit", {
          event: "agent-console-cleared",
          payload: null,
        });

        // Two open requests reach the rail and the alerts above the Profiles
        // page before the Agent page is opened.
        await app.waitFor(
          async () => (await painted("agent-rail-badge")) === "2",
          { description: "the rail badge counts open requests" },
        );
        const alerts = await waitPainted("agent-alerts");
        assert.match(alerts, /Which shipping address should I use\?/);
        assert.match(alerts, /Solve the verification on the sign-in page/);
        assert.match(alerts, new RegExp(en.agent.alerts.helpHint));
        // The held profile's row carries the hold, with its hand-back.
        assert.equal(
          await app.execute(
            `return Boolean(document.querySelector('tr[data-profile-id="' + arguments[0] + '"] [data-slot="profile-agent-hold"]'));`,
            [profile.id],
          ),
          true,
        );
        await app.capture("agent-alerts");
        const waitingLabel = en.rail.agentWaiting.replace("{{count}}", "2");
        assert.ok(
          await app.execute(
            `return Boolean(document.querySelector('[aria-label="' + arguments[0] + '"]'));`,
            [waitingLabel],
          ),
          "the Agent rail item names the waiting requests",
        );
        // The Donut logo carries the same count, and the app icon gets it.
        assert.equal(await painted("rail-logo-badge"), "2");
        const logoLabel = en.appAttention.logoLabel.replace(
          "{{what}}",
          en.appAttention.waiting.replace("{{count}}", "2"),
        );
        assert.equal(
          await app.execute(
            `return document.querySelector('[data-slot="rail-logo"]').getAttribute("aria-label");`,
          ),
          logoLabel,
        );
        await app.waitFor(
          async () =>
            (
              await app.execute(
                `return (window.__donutStubbedCalls ?? []).filter((call) => call.command === "set_app_icon_state").map((call) => call.payload.state);`,
              )
            ).some((state) => state.count === 2),
          { description: "the app icon is told two requests wait" },
        );
        // A click on the logo opens the waiting requests.
        await app.clickSelector('[data-slot="rail-logo"]');
        await waitPainted("agent-thread");
        // The alerts stay above the Agent page too.
        await waitPainted("agent-request-9001");
        // The page holds the seeded snapshot now; later reads go to the backend.
        await app.execute(
          `delete window.__donutStubs.get_agent_console; delete window.__donutStubs.set_app_icon_state;`,
        );
        await app.capture("agent-conversation");
        // The Conversation tab carries the open-request count after its label.
        assert.deepEqual(
          await app.execute(
            `return [...document.querySelectorAll('[data-testid^="agent-tab-"]')].map((node) => node.textContent.trim().replace(/\\d+$/, ""));`,
          ),
          [
            en.agent.tabs.conversation,
            en.agent.tabs.profiles,
            en.agent.tabs.activity,
            en.agent.tabs.recipes,
            en.agent.tabs.schedules,
          ],
        );
        assert.match(await painted("agent-quota"), /1[,.\s ]?760/);
        assert.match(await painted("agent-session-ui-s1"), /Claude Code/);
        assert.match(await painted("agent-session-ui-s1"), /Checking orders/);
        assert.match(
          await painted("agent-request-9001"),
          /Which shipping address should I use\?/,
        );
        assert.match(
          await painted("agent-request-9002"),
          /Solve the verification on the sign-in page/,
        );
        assert.equal(
          await app.execute(
            `return document.querySelectorAll('[data-testid="agent-request-9001"] [data-testid="agent-choice"]').length;`,
          ),
          2,
        );

        // A suggested answer is one click, and the card leaves the list.
        await app.clickText("Office", { roles: ["button"] });
        await absent("agent-request-9001");
        const answered = await app.execute(
          `return (window.__donutStubbedCalls ?? []).filter((c) => c.command === "answer_agent_request").map((c) => c.payload);`,
        );
        assert.deepEqual(answered, [{ requestId: 9001, answer: "Office" }]);

        // Real backend events update the open page: a note, then the pause.
        await app.invoke("send_agent_note", {
          text: "Use the EU shipping profile today",
        });
        await app.waitFor(
          async () =>
            ((await painted("agent-thread")) ?? "").includes(
              "Use the EU shipping profile today",
            ),
          { description: "the note in the thread" },
        );
        await app.invoke("set_agents_paused", {
          paused: true,
          note: "Changing proxies",
        });
        assert.match(
          await waitPainted("agent-paused-banner"),
          /Changing proxies/,
        );
        await app.clickSelector('[data-testid="agent-resume"]');
        await absent("agent-paused-banner");
        assert.equal((await app.invoke("get_agent_console")).paused, null);

        // Profiles: the agent's profile is listed with its last error, and the
        // person can take it over and hand it back.
        await app.clickSelector('[data-testid="agent-tab-profiles"]');
        const row = await waitPainted(`agent-profile-${profile.id}`);
        assert.match(row, /Agent UI Profile/);
        assert.match(row, /LOCATOR_NO_MATCH/);
        assert.deepEqual(
          await offCenterSelectionControls(
            app,
            '[data-testid="agent-profiles"]',
          ),
          [],
        );
        await app.clickSelector(
          `[data-testid="agent-profile-${profile.id}"] [data-testid="agent-take-over"]`,
        );
        await app.fillSelector(
          '[data-testid="agent-take-over-note"]',
          "Fixing the address",
        );
        await app.clickSelector('[data-testid="agent-take-over-confirm"]');
        await app.waitFor(
          async () =>
            (await app.invoke("get_agent_console")).holds.some(
              (hold) =>
                hold.profile_id === profile.id &&
                hold.note === "Fixing the address",
            ),
          { description: "the take-over reached the backend" },
        );
        // A take-over shows above every page until it is handed back.
        assert.match(
          await waitPainted(`agent-hold-${profile.id}`),
          /Fixing the address/,
        );
        await app.waitFor(
          () =>
            app.execute(
              `return Boolean(document.querySelector('[data-testid="agent-profile-' + arguments[0] + '"] [data-testid="agent-hand-back"]'));`,
              [profile.id],
            ),
          { description: "the row offers hand back" },
        );
        await app.clickSelector(
          `[data-testid="agent-profile-${profile.id}"] [data-testid="agent-hand-back"]`,
        );
        await app.clickSelector('[data-testid="agent-hand-back-confirm"]');
        await app.waitFor(
          async () =>
            (await app.invoke("get_agent_console")).holds.length === 0,
          { description: "the hand-back reached the backend" },
        );
        await absent(`agent-hold-${profile.id}`);

        await app.clickSelector('[data-testid="agent-tab-activity"]');
        const activity = await waitPainted("agent-activity-list");
        assert.match(activity, /shop\.example\b/);
        assert.match(activity, /LOCATOR_NO_MATCH/);
        await app.capture("agent-page");
        await dismissSurface(app);

        // The palette reaches the same page.
        const modifier =
          process.platform === "darwin" ? { meta: true } : { ctrl: true };
        await app.pressShortcut({ key: "k", ...modifier });
        await app.waitFor(
          () =>
            app.execute(
              `return Boolean(document.querySelector("[cmdk-input]"));`,
            ),
          { description: "command palette" },
        );
        const input = await app.session.findCss("[cmdk-input]");
        await app.session.sendKeys(input, en.shortcuts.goAgent);
        await app.clickText(en.shortcuts.goAgent, {
          exact: false,
          roles: ["option", "button", "menuitem"],
        });
        await waitPainted("agent-page");
        await dismissSurface(app);
      } finally {
        await restoreStubs(app);
      }
    },
    { settings: { paid_welcome_seen_for: ["ui-agent"] } },
  );
});

test("letting a connected agent approve steps is a switch on that agent alone", async () => {
  await withApp(
    "ui-agent-approvals",
    async (app) => {
      const size = (width) =>
        app.session.command("POST", "/window/rect", { width, height: 800 });
      await size(1280);
      const now = Date.now();
      const session = {
        session_id: "ui-s1",
        client_name: "Claude Code",
        client_version: "2.1.0",
        connected_at: now - 60_000,
        last_seen_at: now,
        calls: 3,
        errors: 0,
        ended: false,
        status: null,
        may_approve: false,
      };
      const user = agentUser(true);
      Object.assign(user.user, { plan: "solo", subscriptionStatus: "active" });
      Object.assign(user.user.entitlements, {
        active: true,
        remoteControl: true,
      });
      try {
        await stubCommand(app, "get_mcp_remote_status", {
          enabled: true,
          connected: true,
          instanceId: "ui-agent-approvals",
          lastError: null,
        });
        await stubCommand(app, "get_agent_console", {
          sessions: [session],
          activity: [],
          thread: [],
          holds: [],
          paused: null,
          quota: null,
        });
        await stubCommand(app, "allow_agent_approvals", {
          ...session,
          may_approve: true,
        });
        await openAgentHome(app, user);
        await app.invoke("plugin:event|emit", {
          event: "agent-console-cleared",
          payload: null,
        });
        await openAgentSettings(app, "console");
        const approves = () =>
          app.execute(
            `const el = document.querySelector('[data-testid="agent-may-approve"]');
             return el && el.getAttribute("aria-checked");`,
          );
        await app.waitFor(
          () =>
            app.execute(
              `return Boolean(document.querySelector('[data-testid="agent-session-ui-s1"]'));`,
            ),
          { description: "the connected agent" },
        );
        assert.equal(await approves(), null, "all agents have no switch");
        await app.clickSelector('[data-testid="agent-session-ui-s1"]');
        await app.waitFor(async () => (await approves()) === "false", {
          description: "the switch of the chosen agent, off",
        });
        for (const width of [640, 1280]) {
          await size(width);
          for (const theme of ["light", "dark"]) {
            await app.execute(
              `document.documentElement.classList.remove("light", "dark");
               document.documentElement.classList.add(arguments[0]);`,
              [theme],
            );
            await app.capture(`agent-approve-${width}-${theme}`);
          }
        }
        await app.clickSelector('[data-testid="agent-may-approve"]');
        await app.waitFor(async () => (await approves()) === "true", {
          description: "the switch on",
        });
        assert.deepEqual(
          await app.execute(
            `return (window.__donutStubbedCalls ?? []).filter((c) => c.command === "allow_agent_approvals").map((c) => c.payload);`,
          ),
          [{ sessionId: "ui-s1", allowed: true }],
        );
        await app.capture("agent-approve-on");
      } finally {
        await restoreStubs(app);
      }
    },
    {
      extraEnv: { DONUT_E2E_AGENT_ENGINE: "mock" },
      settings: { paid_welcome_seen_for: ["ui-agent"] },
    },
  );
});

async function createUiProfile(app, name, version = TEST_BROWSER_VERSION) {
  return app.invoke("create_browser_profile_new", {
    name,
    browserStr: "wayfern",
    version,
    releaseType: "stable",
    proxyId: null,
    vpnId: null,
    wayfernConfig: { identity_id: TEST_IDENTITY_ID },
    groupId: null,
    ephemeral: false,
    dnsBlocklist: null,
    launchHook: null,
  });
}

async function distributionSummary(app) {
  return app.execute(
    `return document.querySelector('[data-testid="distribute-summary"]')?.innerText ?? "";`,
  );
}

test("the distribute-proxies dialog opens from the action bar, counts the pairing, and answers every control", async () => {
  await withApp(
    "ui-proxy-distribution",
    async (app) => {
      for (const name of ["Fleet One", "Fleet Two", "Fleet Three"]) {
        await createUiProfile(app, name);
      }
      for (const [index, name] of ["Exit One", "Exit Two"].entries()) {
        await app.invoke("create_stored_proxy", {
          name,
          proxySettings: {
            proxy_type: "http",
            host: "127.0.0.1",
            port: 9101 + index,
            username: null,
            password: null,
          },
        });
      }
      await app.waitForText("Fleet Three");

      await app.clickSelector(`[aria-label="${en.common.aria.selectAll}"]`);
      await app.clickText(en.tables.moreActions, { roles: ["button"] });
      await app.clickText(en.profiles.actionBar.distributeProxies, {
        roles: ["menuitem"],
      });
      await app.waitForText(en.proxyDistribution.title);

      // Two proxies for three profiles: the dialog has to say so up front, and
      // it must never pretend the third profile is covered.
      await app.waitFor(
        async () => (await distributionSummary(app)).includes("2 of 3"),
        { description: "distribution summary" },
      );
      const summary = await distributionSummary(app);
      assert.match(summary, /2 of 3/);
      // The remainder is never silently dropped: the one profile no proxy was
      // left for is named. Which one depends on the table's order, so assert
      // that exactly one of the three is named rather than pinning the sort.
      const named = ["Fleet One", "Fleet Two", "Fleet Three"].filter((name) =>
        summary.includes(name),
      );
      assert.deepEqual(
        named.length,
        1,
        `the unpaired profile must be named exactly once, got: ${summary}`,
      );

      // Every control answers a click. Dropping the proxies empties the plan...
      await app.clickSelector('[data-testid="distribute-toggle-proxies"]');
      await app.waitFor(
        async () => (await distributionSummary(app)).includes("0 of 3"),
        { description: "summary after clearing the proxies" },
      );
      // ...and putting them back restores it.
      await app.clickSelector('[data-testid="distribute-toggle-proxies"]');
      await app.waitFor(
        async () => (await distributionSummary(app)).includes("2 of 3"),
        { description: "summary after reselecting the proxies" },
      );

      const switchState = () =>
        app.execute(
          `return document.querySelector('[aria-label="${en.proxyDistribution.allowSharingLabel}"]')?.getAttribute("aria-checked") ?? null;`,
        );
      assert.equal(await switchState(), "false", "sharing is off by default");
      await app.clickSelector(
        `[aria-label="${en.proxyDistribution.allowSharingLabel}"]`,
      );
      await app.waitFor(async () => (await switchState()) === "true", {
        description: "sharing switch turning on",
      });

      // Dropping every profile leaves nothing to do, and the primary action
      // must not offer to do it.
      await app.clickSelector('[data-testid="distribute-toggle-profiles"]');
      await app.waitFor(
        async () => (await distributionSummary(app)).includes("0 of 0"),
        { description: "summary after clearing the profiles" },
      );
      assert.equal(
        await app.execute(
          `const nodes = [...document.querySelectorAll("button")];
           const node = nodes.find((n) => (n.innerText ?? "").trim().includes(arguments[0]));
           return node ? node.disabled : null;`,
          [en.proxyDistribution.distributeButton],
        ),
        true,
        "an empty plan must not offer a Distribute button that does nothing",
      );

      await dismissSurface(app);
    },
    { seedDownloadedBrowser: true },
  );
});

test("bulk edit opens from the action bar and changes only the ticked rows", async () => {
  await withApp(
    "ui-bulk-edit",
    async (app) => {
      for (const name of ["Batch One", "Batch Two"]) {
        await createUiProfile(app, name);
      }
      await app.invoke("update_profile_note", {
        profileId: (await app.invoke("list_browser_profiles"))[0].id,
        note: "Keep me",
      });
      await app.waitForText("Batch Two");

      await app.clickSelector(`[aria-label="${en.common.aria.selectAll}"]`);
      await app.clickSelector(`[aria-label="${en.bulkEdit.action}"]`);
      await app.waitForText(en.bulkEdit.title);

      const applyDisabled = () =>
        app.execute(
          `return document.querySelector('[data-slot="bulk-edit-apply"]')?.disabled ?? null;`,
        );
      assert.equal(
        await applyDisabled(),
        true,
        "nothing ticked, nothing to apply",
      );
      await app.waitForText(en.bulkEdit.apply_other.replace("{{count}}", "2"));

      await app.clickSelector("#bulk-edit-tagsAdd");
      await app.fillSelector('[data-field="tagsAdd"] input', "ui-bulk, shop");
      assert.equal(await applyDisabled(), false);
      await app.clickSelector("#bulk-edit-noteIcon");
      await app.clickSelector(
        `[data-field="noteIcon"] [role="radio"][aria-label="${en.profileNote.icons.star}"]`,
      );
      await app.clickSelector("#bulk-edit-bypassRules");
      await app.fillSelector(
        '[data-field="bypassRules"] textarea',
        "example.com\n.*\\.local",
      );
      await app.capture("bulk-edit-dialog");
      await app.clickSelector('[data-slot="bulk-edit-apply"]');

      await app.waitFor(
        async () =>
          (await app.invoke("list_browser_profiles")).every(
            (profile) =>
              profile.tags?.includes("ui-bulk") &&
              profile.tags.includes("shop"),
          ),
        { description: "tags on every selected profile" },
      );
      assert.ok(
        (await app.invoke("list_browser_profiles")).every(
          (profile) =>
            JSON.stringify(profile.proxy_bypass_rules) ===
            JSON.stringify(["example.com", ".*\\.local"]),
        ),
        "bypass rules on every selected profile",
      );
      await app.waitFor(
        async () => !(await app.visibleTextIncludes(en.bulkEdit.title)),
        { description: "dialog closing after apply" },
      );
      const notes = (await app.invoke("list_browser_profiles")).map(
        (profile) => profile.note ?? null,
      );
      assert.ok(notes.includes("Keep me"), "an unticked field stays as it is");
      assert.ok(
        (await app.invoke("list_browser_profiles")).every(
          (profile) => profile.note_icon === "star",
        ),
        "the note icon on every selected profile",
      );
    },
    { seedDownloadedBrowser: true },
  );
});

test("a note edits in place in its cell with marks, an icon and a color, and search finds it", async () => {
  await withApp(
    "ui-profile-note",
    async (app) => {
      const profile = await createUiProfile(app, "Noted Row");
      await createUiProfile(app, "Plain Row");
      await app.session.command("POST", "/window/rect", {
        width: 1600,
        height: 900,
      });
      const cell = `[data-table-row="${profile.id}"] [data-slot="note-cell"]`;
      const editor = '[data-slot="note-editor"]';
      const textarea = `${editor} textarea`;
      const value = () =>
        app.execute("return document.querySelector(arguments[0])?.value;", [
          textarea,
        ]);
      const editorOpen = () =>
        app.execute("return Boolean(document.querySelector(arguments[0]));", [
          editor,
        ]);
      const stored = async () =>
        (await app.invoke("list_browser_profiles")).find(
          (item) => item.id === profile.id,
        );
      await app.waitFor(
        () =>
          app.execute("return Boolean(document.querySelector(arguments[0]));", [
            cell,
          ]),
        { description: "the Note column" },
      );

      await app.clickSelector(cell);
      await app.fillSelector(textarea, "Paid till May");
      await app.execute(
        "const t = document.querySelector(arguments[0]); t.focus(); t.setSelectionRange(0, 4);",
        [textarea],
      );
      await app.clickSelector(
        `${editor} [aria-label="${en.profileNote.toolbar.bold}"]`,
      );
      await app.waitFor(async () => (await value()) === "**Paid** till May", {
        description: "bold marks around the selection",
      });
      const panelOpen = await app.execute(
        "return Boolean(document.querySelector(arguments[0]));",
        [`${editor} [role="radiogroup"]`],
      );
      if (!panelOpen) {
        await app.clickTextIn(editor, en.profileNote.style, {
          roles: ["button"],
        });
      }
      await app.clickSelector(
        `${editor} [role="radio"][aria-label="${en.profileNote.icons.flag}"]`,
      );
      await app.clickSelector(
        `${editor} [role="radio"][aria-label="${en.profileNote.colors.destructive}"]`,
      );
      await app.capture("profile-note-editor");
      await app.execute("document.querySelector(arguments[0]).focus();", [
        textarea,
      ]);
      await app.pressShortcut({ key: "\uE007" });
      await app.waitFor(
        async () => {
          const saved = await stored();
          return (
            saved.note === "**Paid** till May" &&
            saved.note_icon === "flag" &&
            saved.note_color === "destructive"
          );
        },
        { description: "Enter saves text, icon and color" },
      );
      await app.waitFor(
        async () =>
          (await app.execute(
            "return document.querySelector(arguments[0])?.querySelector('strong')?.textContent ?? null;",
            [cell],
          )) === "Paid",
        { description: "the cell draws the bold word" },
      );
      assert.equal(
        await app.execute(
          "return document.querySelector(arguments[0]).innerText.includes('**');",
          [cell],
        ),
        false,
        "the marks do not show",
      );

      await app.clickSelector(cell);
      await app.fillSelector(textarea, "dropped");
      await app.pressShortcut({ key: "Escape" });
      await app.waitFor(async () => !(await editorOpen()), {
        description: "Escape closes the editor",
      });
      assert.equal((await stored()).note, "**Paid** till May");

      await app.clickSelector(cell);
      await app.fillSelector(textarea, "**Paid** till June");
      await app.clickSelector('[data-slot="profile-search"] input');
      await app.waitFor(
        async () => (await stored()).note === "**Paid** till June",
        { description: "a click outside saves" },
      );

      const rowShown = (id) =>
        app.execute(
          'return Boolean(document.querySelector(`[data-table-row="${arguments[0]}"]`));',
          [id],
        );
      await app.fillSelector(
        '[data-slot="profile-search"] input',
        "noteicon:flag",
      );
      await app.waitFor(
        async () => !(await app.visibleTextIncludes("Plain Row")),
        {
          description: "noteicon:flag hides the profile without one",
        },
      );
      assert.equal(await rowShown(profile.id), true);
      await app.fillSelector(
        '[data-slot="profile-search"] input',
        '"paid till june"',
      );
      await app.waitFor(
        async () => !(await app.visibleTextIncludes("Plain Row")),
        {
          description: "the words of a note are found without its marks",
        },
      );
      assert.equal(await rowShown(profile.id), true);
    },
    { seedDownloadedBrowser: true },
  );
});

test("templates save from the create dialog and the inspector, and several profiles go to one batch", async () => {
  await withApp(
    "ui-templates",
    async (app) => {
      await stubCommand(app, "is_geoip_database_available", true);
      const base = await createUiProfile(app, "Template Base");
      await app.waitForText(base.name);
      const templates = () => app.invoke("list_profile_templates");

      await openProfileCreation(app);
      await app.fillSelector("#profile-name", "Batch");
      await app.clickSelector('[data-slot="template-picker"]');
      await app.waitForText(en.templates.empty);
      await app.fillSelector('[data-slot="template-name"]', "Quick");
      await app.clickSelector('[data-slot="template-save"]');
      await app.waitFor(
        async () => (await templates()).some((t) => t.name === "Quick"),
        { description: "the template saved from the form" },
      );
      const [quick] = await templates();
      assert.equal(quick.settings.name_prefix, "Batch");
      await app.waitFor(
        () =>
          app.execute(
            `return document.querySelector('[data-slot="template-picker"]')?.innerText.includes("Quick") ?? false;`,
          ),
        { description: "the saved template shown as applied" },
      );

      // The count moves nothing: every footer control keeps its place and
      // size, and the dialog keeps its height.
      const single = await createFooterLayout(app);
      await app.clickSelector('[data-slot="profile-count-more"]');
      await app.clickSelector('[data-slot="profile-count-more"]');
      await app.waitFor(
        () =>
          app.execute(
            `return document.querySelector('#profile-count')?.value === "3";`,
          ),
        { description: "three profiles" },
      );
      assert.deepEqual(await createFooterLayout(app), single);
      // The names the batch gets show on the stepper, not in the form.
      await app.waitFor(
        () =>
          app.execute(
            `return document.querySelector('[data-slot="profile-count-hint"]')?.innerText.includes(arguments[0]) ?? false;`,
            [en.templates.namesHint.replaceAll("{{name}}", "Batch")],
          ),
        { description: "the names hint on the stepper" },
      );
      assert.equal(
        await app.execute(
          `return document.querySelector('#enable-password')?.disabled ?? null;`,
        ),
        true,
        "a password is for one profile only",
      );
      await app.capture("templates-create-many");

      await stubCommand(app, "bulk_create_profiles", {
        created: [{ id: "a" }, { id: "b" }, { id: "c" }],
        error: null,
        cancelled: false,
      });
      await app.clickSelector('[data-slot="profile-create-submit"]');
      await app.waitFor(
        () => app.execute(`return !document.querySelector('#profile-name');`),
        { description: "the dialog closing after the batch" },
      );
      const [call] = await app.execute(
        `return (window.__donutStubbedCalls ?? []).filter((c) => c.command === "bulk_create_profiles");`,
      );
      assert.equal(call.payload.count, 3);
      assert.equal(call.payload.name, "Batch");
      assert.equal(call.payload.settings.name_prefix, "Batch");
      await app.waitForText(
        en.templates.created_other.replace("{{count}}", "3"),
      );

      await openProfileCreation(app);
      await app.clickSelector('[data-slot="template-picker"]');
      await app.clickSelector('[data-slot="template-option"]');
      await app.waitFor(
        () =>
          app.execute(
            `return document.querySelector('#profile-name')?.value === "Batch";`,
          ),
        { description: "the template's name prefix filling an empty name" },
      );
      await app.clickSelector('[data-slot="template-picker"]');
      // With the trash on, the template goes to the trash at once: no
      // confirmation, and the toast offers Undo.
      await app.clickSelector('[data-slot="template-delete"]');
      await app.waitFor(async () => (await templates()).length === 0, {
        description: "the template deleted from the picker",
      });
      await app.waitForText(en.trash.moved.replace("{{name}}", "Quick"));
      assert.ok(
        (await app.invoke("list_trashed_entities")).some(
          (entry) => entry.kind === "template" && entry.id === quick.id,
        ),
        "the template waits in the trash",
      );
      await dismissSurface(app);
      await dismissSurface(app);

      await app.clickSelector(
        `[data-slot="profile-inspect-trigger"][data-profile-id="${base.id}"]`,
      );
      await app.clickSelector('[data-slot="profile-info-more"]');
      await app.clickSelector('[data-slot="profile-info-save-template"]');
      await app.waitForText(en.templates.saveFromProfileDescription);
      await app.clickSelector('[data-slot="save-template-confirm"]');
      await app.waitFor(
        async () => (await templates()).some((t) => t.name === "Template Base"),
        { description: "the template saved from the inspector" },
      );
    },
    { seedDownloadedBrowser: true },
  );
});

test("the trash page lists deleted entities by kind and restores one", async () => {
  await withApp("ui-trash-page", async (app) => {
    const group = await app.invoke("create_profile_group", {
      name: "Trash Page Group",
    });
    const proxy = await app.invoke("create_stored_proxy", {
      name: "Trash Page Proxy",
      proxySettings: {
        proxy_type: "http",
        host: "127.0.0.1",
        port: 8091,
        username: null,
        password: null,
      },
    });
    await app.invoke("trash_entity", { kind: "group", id: group.id });
    await app.invoke("trash_entity", { kind: "proxy", id: proxy.id });
    const hasRow = (id) =>
      app.execute(
        `return Boolean(document.querySelector('[data-table-row="' + arguments[0] + '"]'));`,
        [id],
      );

    const modifier =
      process.platform === "darwin" ? { meta: true } : { ctrl: true };
    await app.pressShortcut({ ...modifier, shift: true, key: "t" });
    await app.waitFor(() => hasRow(`group:${group.id}`), {
      description: "the trashed group on the trash page",
    });
    assert.equal(await hasRow(`proxy:${proxy.id}`), true);

    // A kind tab shows that kind only.
    await app.clickSelector('[role="tab"][data-kind="proxy"]');
    await app.waitFor(async () => !(await hasRow(`group:${group.id}`)), {
      description: "the proxy tab hides the group",
    });
    assert.equal(await hasRow(`proxy:${proxy.id}`), true);

    await app.clickSelector(
      `[data-table-row="proxy:${proxy.id}"] [data-slot="trash-restore"]`,
    );
    await app.waitFor(
      async () =>
        (await app.invoke("get_stored_proxies")).some(
          (item) => item.id === proxy.id,
        ),
      { description: "the proxy restored" },
    );
    // The emptied tab falls back to everything that is left.
    await app.waitFor(() => hasRow(`group:${group.id}`), {
      description: "the list falls back to all kinds",
    });
    assert.deepEqual(
      (await app.invoke("list_trashed_entities")).map((entry) => entry.id),
      [group.id],
    );
    await app.capture("trash-page");
  });
});

test("the group bookmark editor adds, reorders and removes a row", async () => {
  await withApp("ui-group-bookmarks", async (app) => {
    const group = await app.invoke("create_profile_group", { name: "Client" });

    await app.clickSelector('[aria-label="Groups"]');
    await app.waitForText("Client");
    await app.clickSelector('[data-testid="group-bookmarks-button"]');
    await app.waitForText(en.groupBookmarks.description);
    assert.ok(await app.visibleTextIncludes(en.groupBookmarks.empty));

    const rowCount = () =>
      app.execute(
        `return document.querySelectorAll('[data-testid="group-bookmark-row"]').length;`,
      );
    const titles = () =>
      app.execute(
        `return [...document.querySelectorAll('[data-testid="group-bookmark-title"]')].map((n) => n.value);`,
      );
    const rowSelector = (index, testid) =>
      `[data-testid="group-bookmark-rows"] > div:nth-child(${index}) [data-testid="${testid}"]`;

    await app.clickSelector('[data-testid="group-bookmark-add"]');
    await app.waitFor(async () => (await rowCount()) === 1, {
      description: "the first bookmark row",
    });
    await app.clickSelector('[data-testid="group-bookmark-add"]');
    await app.waitFor(async () => (await rowCount()) === 2, {
      description: "the second bookmark row",
    });
    await app.clickSelector('[data-testid="group-bookmark-add"]');
    await app.waitFor(async () => (await rowCount()) === 3, {
      description: "the third bookmark row",
    });

    await app.fillSelector(rowSelector(1, "group-bookmark-title"), "Support");
    await app.fillSelector(
      rowSelector(1, "group-bookmark-url"),
      "https://support.example",
    );
    await app.fillSelector(rowSelector(2, "group-bookmark-title"), "Console");
    await app.fillSelector(
      rowSelector(2, "group-bookmark-url"),
      "https://console.example",
    );
    await app.fillSelector(rowSelector(2, "group-bookmark-folder"), "Ops");
    await app.fillSelector(rowSelector(3, "group-bookmark-title"), "Scratch");
    await app.fillSelector(
      rowSelector(3, "group-bookmark-url"),
      "https://scratch.example",
    );
    assert.deepEqual(await titles(), ["Support", "Console", "Scratch"]);

    // Reorder: the second row moves above the first.
    await app.clickSelector(rowSelector(2, "group-bookmark-move-up"));
    await app.waitFor(async () => (await titles())[0] === "Console", {
      description: "the reordered first row",
    });
    assert.deepEqual(await titles(), ["Console", "Support", "Scratch"]);

    // Remove: the last row goes away and nothing else moves.
    await app.clickSelector(rowSelector(3, "group-bookmark-remove"));
    await app.waitFor(async () => (await rowCount()) === 2, {
      description: "the removed row",
    });
    assert.deepEqual(await titles(), ["Console", "Support"]);

    await app.clickText(en.common.buttons.save);
    await app.waitFor(
      async () =>
        (await app.invoke("get_group_bookmarks", { groupId: group.id }))
          .length === 2,
      { description: "the saved bookmark list" },
    );
    assert.deepEqual(
      await app.invoke("get_group_bookmarks", { groupId: group.id }),
      [
        { title: "Console", url: "https://console.example", folder: "Ops" },
        { title: "Support", url: "https://support.example" },
      ],
    );

    await dismissSurface(app);
  });
});

test("importing from a link validates the input and names the extension before it is saved", async () => {
  await withApp("ui-extension-from-link", async (app) => {
    const fixtureBase = process.env.DONUT_E2E_FIXTURE_URL;
    assert.ok(fixtureBase, "the fixture server URL has to reach the suite");

    await openExtensionsPage(app);
    await app.clickSelector(`[aria-label="${EXTENSION_STRINGS.fromUrl}"]`);
    await app.waitFor(
      () =>
        app.execute(
          `return Boolean(document.querySelector("#ext-url-input"));`,
        ),
      { description: "the link import form" },
    );

    // Nothing to fetch yet, so the action is not offered.
    assert.equal(
      await app.execute(
        `return [...document.querySelectorAll("button")]
           .find((button) => (button.textContent || "").trim() === arguments[0])
           ?.disabled ?? null;`,
        [EXTENSION_STRINGS.fetchExtension],
      ),
      true,
      "Fetch has to stay disabled until there is something to fetch",
    );

    // A link that is not an extension source is refused, in the user's
    // language, and nothing is staged.
    await app.fillSelector("#ext-url-input", "https://example.invalid/page");
    await app.clickText(EXTENSION_STRINGS.fetchExtension, {
      roles: ["button"],
    });
    await app.waitFor(
      async () =>
        (await toastTexts(app)).some((text) =>
          text.includes(en.backendErrors.extensionUrlInvalid),
        ),
      { description: "the refusal for a link that is not an extension" },
    );
    assert.equal(
      await app.execute(
        `return document.querySelector('[data-slot="extension-fetched-identity"]') === null;`,
      ),
      true,
      "a refused link must not stage anything",
    );

    // The real thing: a CRX3 the fixture server serves. The staged form has to
    // show the identity read out of the archive's own manifest, not the file
    // name, before the user commits to storing it.
    await app.fillSelector("#ext-url-input", `${fixtureBase}/extension.crx`);
    await app.clickText(EXTENSION_STRINGS.fetchExtension, {
      roles: ["button"],
    });
    await app.waitFor(
      () =>
        app.execute(
          `return document.querySelector('[data-slot="extension-fetched-identity"]')?.innerText?.trim() ?? null;`,
        ),
      { description: "the parsed identity of the downloaded extension" },
    );
    const identity = await app.execute(
      `return document.querySelector('[data-slot="extension-fetched-identity"]').innerText.trim();`,
    );
    assert.ok(
      identity.includes(CRX_EXTENSION_NAME),
      `the staged identity has to name the extension, got: ${identity}`,
    );
    assert.ok(
      identity.includes(CRX_EXTENSION_VERSION),
      `the staged identity has to carry the version, got: ${identity}`,
    );
    assert.ok(
      await app.visibleTextIncludes(`${fixtureBase}/extension.crx`),
      "the staged import has to name where the package came from",
    );
    assert.deepEqual(
      await app.invoke("list_extensions"),
      [],
      "fetching stages the archive; it must not store it",
    );

    await app.clickText(en.common.buttons.add, { roles: ["button"] });
    await app.waitForText(CRX_EXTENSION_NAME);
    const stored = await app.invoke("list_extensions");
    assert.equal(stored.length, 1);
    assert.equal(stored[0].name, CRX_EXTENSION_NAME);
    assert.equal(stored[0].version, CRX_EXTENSION_VERSION);
    assert.equal(stored[0].file_type, "zip");
    assert.equal(stored[0].source_kind, "archive");
  });
});

/** Theme tokens as the browser computes them, so they compare with any
 * element's computed colour whatever notation the theme uses. */
async function themeTokenColors(app) {
  return app.execute(`
    const probe = document.createElement("span");
    document.body.append(probe);
    const resolve = (name) => {
      probe.style.color = "var(" + name + ")";
      return getComputedStyle(probe).color;
    };
    const tokens = {
      muted: resolve("--muted-foreground"),
      warning: resolve("--warning"),
      warningText: resolve("--warning-text"),
    };
    probe.remove();
    return tokens;
  `);
}

test("entity pages teach when empty, label protocols neutrally, and reach row actions by keyboard", async () => {
  await withApp("ui-entity-pages", async (app) => {
    const emptyState = (entity) =>
      `[data-slot="entity-empty-state"][data-entity="${entity}"]`;

    // Nothing stored yet: the page says what a group is for, and its one
    // action makes the first one.
    await app.clickSelector(`[aria-label="${en.rail.groups}"]`);
    await app.waitForText(en.entities.empty.groups.title);
    assert.ok(await app.visibleTextIncludes(en.entities.empty.groups.body));
    await app.clickTextIn(emptyState("groups"), en.groupManagement.newGroup, {
      roles: ["button"],
    });
    await app.waitFor(
      () =>
        app.execute(`return Boolean(document.querySelector("#group-name"));`),
      { description: "the group form from the empty state" },
    );
    await app.fillSelector("#group-name", "Empty state group");
    await app.clickTextIn('[role="dialog"]', en.common.buttons.create, {
      roles: ["button"],
    });
    await app.waitFor(
      async () => (await tableRows(app, "groups")).length === 1,
      { description: "the first group replaces the empty state" },
    );
    assert.equal(
      await app.execute("return document.querySelector(arguments[0]);", [
        emptyState("groups"),
      ]),
      null,
    );

    await app.clickSelector(`[aria-label="${en.rail.network}"]`);
    await app.waitForText(en.entities.empty.proxies.title);
    await app.clickTextIn(
      emptyState("proxies"),
      en.proxies.management.newProxy,
      { roles: ["button"] },
    );
    await app.waitFor(
      () =>
        app.execute(`return Boolean(document.querySelector("#proxy-name"));`),
      { description: "the proxy form from the empty state" },
    );
    await dismissSurface(app);
    await app.waitFor(
      async () =>
        !(await app.execute(
          `return Boolean(document.querySelector("#proxy-name"));`,
        )),
      { description: "the proxy form to close" },
    );
    await app.clickText(en.proxies.management.tabVpns, {
      roles: ["tab"],
      exact: false,
    });
    await app.waitForText(en.entities.empty.vpns.title);
    await app.clickText(en.proxies.management.tabProxies, {
      roles: ["tab"],
      exact: false,
    });

    const plain = await app.invoke("create_stored_proxy", {
      name: "Badge HTTP",
      proxySettings: {
        proxy_type: "http",
        host: "127.0.0.1",
        port: 9,
        username: null,
        password: null,
      },
    });
    await app.invoke("create_stored_proxy", {
      name: "Badge Shadowsocks",
      proxySettings: {
        proxy_type: "ss",
        host: "127.0.0.1",
        port: 8388,
        username: "aes-256-gcm",
        password: "badge-secret",
      },
    });
    await app.waitFor(
      async () => (await tableRows(app, "proxies")).length === 2,
      { description: "the proxies replace the empty state" },
    );

    // A protocol is a fact, not a state: an unencrypted first hop keeps the
    // same quiet text as an encrypted one, and neither is warning-coloured.
    const tokens = await themeTokenColors(app);
    const badges = await app.execute(
      `return [...document.querySelectorAll('[data-table-id="proxies"] [data-slot="kind-label"]')]
         .map((badge) => ({
           text: badge.innerText.trim(),
           hop: badge.dataset.firstHop,
           color: getComputedStyle(badge).color,
         }));`,
    );
    assert.deepEqual(badges.map((badge) => badge.hop).sort(), [
      "encrypted",
      "plaintext",
    ]);
    for (const badge of badges) {
      assert.equal(badge.color, tokens.muted, `${badge.text} badge colour`);
      assert.notEqual(badge.color, tokens.warning, `${badge.text} badge`);
      assert.notEqual(badge.color, tokens.warningText, `${badge.text} badge`);
    }

    // Row actions wait for hover or focus, and the keyboard reaches them:
    // End moves to the actions cell, F2 enters it. The driver's key events
    // are synthetic, so Enter cannot press a native button, and the headless
    // window never has focus, so focus styles never apply: the test checks
    // focus, then presses the focused action.
    await app.execute(`document.querySelector(arguments[0]).focus();`, [
      `[data-table-id="proxies"] tr[data-table-row="${plain.id}"] [data-table-column="name"]`,
    ]);
    await app.pressShortcut({ key: "\uE010" });
    await app.waitFor(
      () =>
        app.execute(
          `return document.activeElement?.dataset?.tableColumn === "actions";`,
        ),
      { description: "the actions cell to take focus" },
    );
    await app.pressShortcut({ key: "\uE032" });
    await app.waitFor(
      async () =>
        (await app.execute(
          `const active = document.activeElement;
           return active?.matches('[data-slot="row-actions"] button')
             ? active.getAttribute("aria-label")
             : null;`,
        )) ===
        en.tables.rowAction
          .replace("{{action}}", en.proxies.management.editProxy)
          .replace("{{name}}", plain.name),
      { description: "the edit action focused" },
    );
    await app.execute(`document.activeElement.click();`);
    await app.waitFor(
      async () =>
        (await app.execute(
          `return document.querySelector("#proxy-name")?.value ?? null;`,
        )) === plain.name,
      { description: "the edit form opened from the keyboard" },
    );
    await dismissSurface(app);

    await app.invoke("create_vpn_config_manual", {
      name: "Badge VPN",
      vpnType: "WireGuard",
      configData: wireGuardFixture(),
    });
    // The VPN form announces the change itself; the command does not.
    await app.invoke("plugin:event|emit", {
      event: "vpn-configs-changed",
      payload: null,
    });
    await app.clickText(en.proxies.management.tabVpns, {
      roles: ["tab"],
      exact: false,
    });
    await app.waitFor(async () => (await tableRows(app, "vpns")).length === 1, {
      description: "the VPN replaces the empty state",
    });
    assert.equal(
      await app.execute(
        `return getComputedStyle(document.querySelector('[data-table-id="vpns"] [data-slot="kind-label"]')).color;`,
      ),
      tokens.muted,
    );
  });
});

test("a checked proxy shows its UDP verdict in the table and its check trail in the details", async () => {
  await withApp("ui-proxy-check-trail", async (app) => {
    const proxy = await app.invoke("create_stored_proxy", {
      name: "Trail SOCKS4 Proxy",
      proxySettings: {
        proxy_type: "socks4",
        host: "127.0.0.1",
        // Discard port: the check fails fast, which is a real check outcome
        // and exactly what the trail has to be able to show.
        port: 9,
        username: null,
        password: null,
      },
    });
    await app.invokeError("check_proxy_validity", {
      proxyId: proxy.id,
      proxySettings: null,
    });

    await app.clickSelector('[aria-label="Network"]');
    await app.waitForText(proxy.name);

    // SOCKS4 cannot carry a datagram, so the table says so without
    // anyone opening anything.
    await app.waitFor(
      async () =>
        (await app.execute(
          `return document.querySelector('[data-slot="proxy-udp-verdict"]')?.dataset?.udp ?? null;`,
        )) === "no",
      { description: "the UDP verdict cell" },
    );
    assert.equal(
      (
        await app.execute(
          `return document.querySelector('[data-slot="proxy-udp-verdict"]').innerText.trim();`,
        )
      ).toLowerCase(),
      en.proxyCheck.udpNo.toLowerCase(),
    );
    // A proxy without UDP is a property, not a fault, so it is not painted
    // as a warning.
    const udpTokens = await themeTokenColors(app);
    const udpColor = await app.execute(
      `return getComputedStyle(document.querySelector('[data-slot="proxy-udp-verdict"]')).color;`,
    );
    assert.notEqual(udpColor, udpTokens.warning);
    assert.notEqual(udpColor, udpTokens.warningText);
    // The status pill states the failed check in words, beside the flag slot.
    assert.equal(
      await app.execute(
        `return document.querySelector('[data-table-id="proxies"] [data-slot="check-pill"]')?.dataset?.checkState ?? null;`,
      ),
      "failed",
    );

    await app.clickSelector(`[aria-label="${en.appFeedback.routeDetails}"]`);
    await app.waitFor(
      () =>
        app.execute(
          `return Boolean(document.querySelector('[data-slot="proxy-check-history"]'));`,
        ),
      { description: "the check trail" },
    );
    await app.waitFor(
      async () =>
        (await app.execute(
          `return document.querySelectorAll('[data-slot="proxy-check-history-entry"]').length;`,
        )) >= 1,
      { description: "at least one remembered check" },
    );

    const trail = await app.execute(
      `return [...document.querySelectorAll('[data-slot="proxy-check-history-entry"]')]
         .map((entry) => entry.innerText.replace(/\\s+/g, " ").trim());`,
    );
    assert.ok(trail.length >= 1);
    assert.ok(
      trail[0].includes(en.proxyCheck.historyFailed),
      `the newest line has to report the failure, got: ${trail[0]}`,
    );
    assert.ok(
      await app.visibleTextIncludes(en.proxyCheck.historyTitle),
      "the trail needs a heading that says what it is",
    );
  });
});

/**
 * Answer one Tauri command from inside the webview.
 *
 * Same seam as {@link stubFolderPicker}: the synchroniser panel needs a live
 * session to control, and a real one launches browsers. Every other command
 * still reaches the real backend, so the panel is exercised as it ships.
 */
test("an agent's request reaches the system's notifications, a click opens it, and Settings says when they are blocked", async () => {
  await withApp("ui-agent-notification", async (app) => {
    const calls = (command) =>
      app.execute(
        `return (window.__donutStubbedCalls ?? []).filter((call) => call.command === arguments[0]).map((call) => call.payload);`,
        [command],
      );
    const emit = (event, payload) =>
      app.invoke("plugin:event|emit", { event, payload });
    const painted = (selector) =>
      app.execute(
        `const node = document.querySelector(arguments[0]); return Boolean(node && node.getBoundingClientRect().height > 0);`,
        [selector],
      );
    const now = Date.now();
    const question = {
      id: 9301,
      at: now,
      kind: "question",
      session_id: null,
      profile_id: null,
      text: "Which address should I use?",
      choices: [],
      state: "open",
      answer: null,
      answered_at: null,
      delivered_to: [],
      done: null,
      total: null,
    };
    // A test build answers for the system and shows nothing on this machine.
    assert.equal(await app.invoke("get_notification_permission"), "granted");
    assert.equal(
      await app.invoke("request_notification_permission"),
      "granted",
    );
    await app.invoke("show_system_notification", {
      notification: { title: "Agent", body: "A question", id: "one" },
    });
    await app.invoke("clear_system_notification", { id: "one" });
    assert.match(
      await app.invokeError("open_notification_settings"),
      /SYSTEM_NOTIFICATION_FAILED/,
    );
    // As when another program is in front of Donut.
    await stubCommand(app, "plugin:window|is_focused", false);
    await stubCommand(app, "request_notification_permission", "granted");
    await stubCommand(app, "show_system_notification", null);
    await stubCommand(app, "clear_system_notification", null);
    await emit("agent-console-thread", question);
    const [sent] = await app.waitFor(
      async () => {
        const all = await calls("show_system_notification");
        return all.length > 0 ? all : null;
      },
      { description: "the notification of the question" },
    );
    assert.equal(sent.notification.id, "agent-request-9301");
    assert.equal(sent.notification.body, question.text);
    assert.equal(sent.notification.opens, "attention");
    // The permission is asked for once, before the first notification.
    assert.equal((await calls("request_notification_permission")).length, 1);

    const onAgentPage = () =>
      app.execute(
        `return document.querySelector('[aria-current="page"] [data-testid="agent-rail-badge"]') !== null;`,
      );
    assert.equal(await onAgentPage(), false);
    await emit("system-notification-opened", { opens: "attention" });
    await app.waitFor(onAgentPage, {
      description: "the click opens the Agent page",
    });

    await emit("agent-console-thread", {
      ...question,
      state: "answered",
      answer: "Office",
      answered_at: now + 1000,
    });
    await app.waitFor(
      async () =>
        (await calls("clear_system_notification")).some(
          (call) => call.id === "agent-request-9301",
        ),
      { description: "an answered question takes its notification away" },
    );

    await stubCommand(app, "get_notification_permission", "denied");
    await stubCommand(app, "open_notification_settings", null);
    await app.clickSelector(`[aria-label="${en.rail.settings}"]`);
    await app.waitFor(
      () => painted('[data-slot="settings-notifications-blocked"]'),
      { description: "Settings says that the system blocks notifications" },
    );
    await app.clickSelector(
      '[data-slot="settings-notifications-blocked"] button',
    );
    assert.equal((await calls("open_notification_settings")).length, 1);
    await app.capture("notifications-blocked");
  });
});

test("a profile open on another device of the account offers Take over, which takes the lease and launches", async () => {
  await withApp("ui-lease-take-over", async (app) => {
    await app.invoke("dismiss_window_resize_warning");
    const profile = await createUiProfile(app, "Leased Elsewhere");
    const held = JSON.stringify({
      code: "PROFILE_LEASE_HELD",
      params: {
        profileId: profile.id,
        device: "Work Laptop",
        expiresAt: new Date(Date.now() + 90_000).toISOString(),
        canTakeOver: "true",
      },
    });
    try {
      await stubCommand(app, "launch_browser_profile", {
        __replies: [{ __error: held }, profile],
      });
      await stubCommand(app, "take_over_profile_lease", null);
      const control = `[data-launch-control="${profile.id}"]`;
      await app.waitFor(
        () =>
          app.execute(`return Boolean(document.querySelector(arguments[0]));`, [
            control,
          ]),
        { description: "launch control" },
      );
      await app.clickSelector(control);
      await app.waitForText(en.leaseTakeOver.title);
      const dialog = await app.execute(
        `return document.querySelector('[role="dialog"]')?.innerText ?? "";`,
      );
      assert.match(dialog, /Work Laptop/);
      assert.match(dialog, /Leased Elsewhere/);
      // Taking over is the asked-for action, not a delete: the primary button.
      const confirmClass = await app.execute(
        `return [...document.querySelectorAll('[role="dialog"] button')].find((b) => b.textContent.trim() === arguments[0])?.className ?? "";`,
        [en.leaseTakeOver.confirm],
      );
      assert.match(confirmClass, /\bbg-primary\b/);
      assert.doesNotMatch(confirmClass, /\bbg-destructive\b/);
      await app.capture("lease-take-over");

      await app.clickTextIn('[role="dialog"]', en.leaseTakeOver.confirm, {
        roles: ["button"],
      });
      await app.waitFor(
        async () =>
          (await app.execute(
            `return (window.__donutStubbedCalls ?? []).filter((call) => call.command === 'launch_browser_profile').length;`,
          )) === 2,
        { description: "the launch runs again after the take over" },
      );
      const takeOvers = await app.execute(
        `return (window.__donutStubbedCalls ?? []).filter((call) => call.command === 'take_over_profile_lease');`,
      );
      assert.equal(takeOvers.length, 1);
      assert.equal(takeOvers[0].payload.profileId, profile.id);
      await app.waitFor(
        async () => !(await app.visibleTextIncludes(en.leaseTakeOver.title)),
        { description: "the confirmation closes" },
      );
    } finally {
      await restoreStubs(app);
    }
  });
});

test("Launch takes the first press after the keyboard and works during a sync, and a location mismatch launches from its dialog", async () => {
  await withApp("ui-launch-mismatch", async (app) => {
    await app.invoke("dismiss_window_resize_warning");
    const profile = await createUiProfile(app, "Moved To Tokyo");
    const control = `[data-launch-control="${profile.id}"]`;
    const gate = en.prelaunchGate;
    const mismatch = (token) => ({
      __error: JSON.stringify({
        code: "FINGERPRINT_EXIT_MISMATCH",
        params: {
          token,
          exitIp: "203.0.113.7",
          exitCountry: "JP",
          exitTimezone: "Asia/Tokyo",
          fingerprintTimezone: "America/New_York",
          fingerprintLanguage: "en-US",
          mismatches: "timezone,language",
          unverified: "",
        },
      }),
    });
    const calls = (command) =>
      app.execute(
        `return (window.__donutStubbedCalls ?? []).filter((call) => call.command === arguments[0]).map((call) => call.payload);`,
        [command],
      );
    const answer = async (button, launches) => {
      await app.clickSelector(control);
      await app.waitForText(gate.titleBlocked);
      await app.clickTextIn('[role="dialog"]', button, { roles: ["button"] });
      await app.waitFor(
        async () => (await calls("launch_browser_profile")).length === launches,
        { description: `${launches} launches after "${button}"` },
      );
      await app.waitFor(
        async () => !(await app.visibleTextIncludes(gate.titleBlocked)),
        { description: "the dialog closes" },
      );
    };

    await app.waitFor(
      () =>
        app.execute(`return Boolean(document.querySelector(arguments[0]));`, [
          control,
        ]),
      { description: "launch control" },
    );
    // The first press after a key turns motion on. The pressed element has to
    // stay in the page, or the browser never sends the click.
    await app.pressShortcut({ key: "ArrowRight" });
    assert.equal(
      await app.execute(
        `const mark = document.querySelector(arguments[0] + " svg");
         mark.dispatchEvent(new PointerEvent("pointerdown", { bubbles: true }));
         return new Promise((resolve) => setTimeout(() => resolve(mark.isConnected), 100));`,
        [control],
      ),
      true,
    );

    // The upload after a session must not switch Launch off.
    await app.invoke("plugin:event|emit", {
      event: "profile-sync-status",
      payload: { profile_id: profile.id, status: "syncing" },
    });
    await app.execute(
      "return new Promise((resolve) => setTimeout(resolve, 200));",
    );
    assert.equal(
      await app.execute(
        `return document.querySelector(arguments[0]).disabled;`,
        [control],
      ),
      false,
    );

    try {
      await stubCommand(app, "match_profile_fingerprint_to_exit", null);
      await stubCommand(app, "launch_browser_profile", {
        __replies: [mismatch("one"), profile],
      });
      await app.clickSelector(control);
      await app.waitForText(gate.titleBlocked);
      const dialog = await app.execute(
        `return document.querySelector('[role="dialog"]')?.innerText ?? "";`,
      );
      for (const text of [
        "Moved To Tokyo",
        "Asia/Tokyo",
        "America/New_York",
        "Japan",
      ]) {
        assert.ok(dialog.includes(text), `the dialog names ${text}`);
      }
      await app.capture("launch-location-mismatch");
      await app.pressShortcut({ key: "Escape" });
      await app.waitFor(
        async () => !(await app.visibleTextIncludes(gate.titleBlocked)),
        { description: "Escape cancels the launch" },
      );
      assert.equal((await calls("launch_browser_profile")).length, 1);

      // Matching changes the profile, and the launch goes on by itself, with
      // no consent for a mismatch that is gone.
      await stubCommand(app, "launch_browser_profile", {
        __replies: [mismatch("two"), profile],
      });
      await answer(gate.matchAndLaunch, 3);
      assert.deepEqual(await calls("match_profile_fingerprint_to_exit"), [
        { profileId: profile.id, exitIp: "203.0.113.7" },
      ]);
      assert.equal(
        (await calls("launch_browser_profile")).at(-1).consentToken,
        null,
      );

      // Launching anyway hands back the token of this mismatch.
      await stubCommand(app, "launch_browser_profile", {
        __replies: [mismatch("three"), profile],
      });
      await answer(gate.launchAnyway, 5);
      assert.equal(
        (await calls("launch_browser_profile")).at(-1).consentToken,
        "three",
      );
      assert.equal(
        (await calls("match_profile_fingerprint_to_exit")).length,
        1,
      );
    } finally {
      await restoreStubs(app);
    }
  });
});

test("a shared exit IP warns only after the switch is on, in the launch dialog, and once for each pair", async () => {
  await withApp("ui-shared-exit", async (app) => {
    await app.invoke("dismiss_window_resize_warning");
    const other = await createUiProfile(app, "Shop Account A");
    const past = await createUiProfile(app, "Shop Account C");
    const profile = await createUiProfile(app, "Shop Account B");
    const gate = en.prelaunchGate;
    const control = `[data-launch-control="${profile.id}"]`;
    const now = Math.floor(Date.now() / 1000);
    const shared = [
      {
        profile_id: other.id,
        profile_name: "Shop Account A",
        evidence: "now",
        measured_at: now - 30,
      },
      {
        profile_id: past.id,
        profile_name: "Shop Account C",
        evidence: "earlier",
        measured_at: now - 3 * 3600 - 60,
      },
    ];
    const block = (token) => ({
      __error: JSON.stringify({
        code: "EXIT_IP_SHARED",
        params: { token, sharedExits: JSON.stringify(shared) },
      }),
    });
    const calls = (command) =>
      app.execute(
        `return (window.__donutStubbedCalls ?? []).filter((call) => call.command === arguments[0]).map((call) => call.payload);`,
        [command],
      );
    const dialogText = () =>
      app.execute(
        `return document.querySelector('[role="dialog"]')?.innerText ?? "";`,
      );
    const launches = (count) =>
      app.waitFor(
        async () => (await calls("launch_browser_profile")).length === count,
        { description: `${count} launch calls` },
      );
    const dialogCloses = () =>
      app.waitFor(async () => (await dialogText()) === "", {
        description: "the dialog closes",
      });
    const press = async (button) => {
      await app.clickTextIn('[role="dialog"]', button, { roles: ["button"] });
    };

    // Off by default, and the real check says nothing.
    assert.equal(
      (await app.invoke("get_app_settings")).warn_shared_exit,
      false,
    );
    assert.deepEqual(
      (
        await app.invoke("get_profile_pre_launch_checks", {
          profileId: profile.id,
        })
      ).shared_exits,
      [],
    );
    await app.clickSelector(`[aria-label="${en.rail.settings}"]`);
    const toggle = "#settings-shared-exit-warning";
    await app.waitFor(
      () =>
        app.execute(`return Boolean(document.querySelector(arguments[0]));`, [
          toggle,
        ]),
      { description: "the shared exit switch" },
    );
    await app.clickSelector(toggle);
    await app.waitFor(
      async () => (await app.invoke("get_app_settings")).warn_shared_exit,
      { description: "the switch is saved" },
    );
    await app.capture("shared-exit-setting");
    await app.clickSelector(`[aria-label="${en.rail.profiles}"]`);

    try {
      await stubCommand(app, "ack_launch_gate", null);
      await stubCommand(app, "match_profile_fingerprint_to_exit", null);
      await stubCommand(app, "launch_browser_profile", {
        __replies: [block("one"), profile],
      });
      await app.clickSelector(control);
      await app.waitForText(gate.sharedExitHeading);
      const text = await dialogText();
      assert.ok(
        text.includes(gate.sharedExitNow.replace("{{name}}", "Shop Account A")),
        text,
      );
      assert.ok(
        text.includes(
          gate.sharedExitEarlier
            .replace("{{name}}", "Shop Account C")
            .replace("{{time}}", "3 hours ago"),
        ),
        text,
      );
      assert.ok(!text.includes(gate.matchAndLaunch), "nothing to match here");
      for (const id of ["ayu-dark", "ayu-light"]) {
        await applyThemeForContrastAudit(
          app,
          THEMES.find((theme) => theme.id === id),
        );
        await app.capture(`shared-exit-${id}`);
      }

      // Cancel starts nothing and remembers nothing.
      await press(en.common.buttons.cancel);
      await dialogCloses();
      assert.equal((await calls("launch_browser_profile")).length, 1);
      assert.equal((await calls("ack_launch_gate")).length, 0);

      // Launch anyway hands back the token, and the box keeps the pairs.
      await stubCommand(app, "launch_browser_profile", {
        __replies: [block("two"), profile],
      });
      await app.clickSelector(control);
      await app.waitForText(gate.sharedExitHeading);
      await app.clickSelector("#gate-ack-shared-exit");
      await press(gate.launchAnyway);
      await launches(3);
      await dialogCloses();
      assert.equal(
        (await calls("launch_browser_profile")).at(-1).consentToken,
        "two",
      );
      assert.deepEqual(await calls("ack_launch_gate"), [
        {
          profileId: profile.id,
          ackFingerprint: false,
          ackExtensionKeys: [],
          ackSharedExitProfiles: [other.id, past.id],
        },
      ]);

      // With a location mismatch it is one dialog. Matching starts the launch
      // again, and the question the person answered does not come back.
      await stubCommand(app, "launch_browser_profile", {
        __replies: [
          {
            __error: JSON.stringify({
              code: "FINGERPRINT_EXIT_MISMATCH",
              params: {
                token: "three",
                exitIp: "203.0.113.7",
                exitCountry: "JP",
                exitTimezone: "Asia/Tokyo",
                fingerprintTimezone: "America/New_York",
                fingerprintLanguage: "en-US",
                mismatches: "timezone",
                unverified: "",
                sharedExits: JSON.stringify(shared),
              },
            }),
          },
          block("four"),
          profile,
        ],
      });
      await app.clickSelector(control);
      await app.waitForText(gate.titleBlocked);
      assert.ok((await dialogText()).includes(gate.sharedExitHeading));
      await press(gate.matchAndLaunch);
      await launches(6);
      await dialogCloses();
      assert.equal(
        (await calls("launch_browser_profile")).at(-1).consentToken,
        "four",
      );

      // A launch without a dialog says it afterwards.
      await app.invoke("plugin:event|emit", {
        event: "shared-exit-warning",
        payload: {
          profile_id: profile.id,
          profile_name: "Shop Account B",
          shared_exits: shared,
        },
      });
      await app.waitForText(
        gate.sharedExitLaunched.replace("{{name}}", "Shop Account B"),
      );
    } finally {
      await restoreStubs(app);
    }
  });
});

const SYNC = en.profiles.synchronizer;

test("the synchroniser panel lists a live session and its controls act on the real state", async () => {
  await withApp("ui-synchronizer-panel", async (app) => {
    const session = {
      id: "ui-panel-session",
      leader_profile_id: "leader-id",
      leader_profile_name: "Panel leader",
      paused: false,
      followers: [
        {
          profile_id: "follower-one",
          profile_name: "Panel follower one",
          failed_at_url: null,
          held: false,
        },
        {
          profile_id: "follower-two",
          profile_name: "Panel follower two",
          failed_at_url: "https://example.invalid/lost",
          held: false,
        },
      ],
    };
    const panel = '[data-slot="synchronizer-panel"]';
    const followerState = (id) =>
      app.execute(
        `const row = document.querySelector('[data-slot="synchronizer-panel-follower"][data-profile-id="' + arguments[0] + '"]');
         if (!row) return null;
         return {
           held: row.dataset.held === "true",
           badge: row.querySelector('[data-slot="synchronizer-panel-follower-state"]')?.innerText?.trim() ?? null,
           holdLabel: row.querySelector('[data-slot="synchronizer-panel-hold"]')?.innerText?.trim() ?? null,
         };`,
        [id],
      );

    try {
      // The profiles page has to be mounted before any of this means
      // anything: an event emitted before the hook subscribes is simply gone.
      await app.waitFor(
        () =>
          app.execute(
            `return Boolean(document.querySelector('[data-slot="profile-workspace"]'));`,
          ),
        { description: "the profiles page" },
      );
      assert.equal(
        await app.execute(
          `return Boolean(document.querySelector(arguments[0]));`,
          [panel],
        ),
        false,
        "no session, no panel",
      );

      // Re-emitted until it lands, because subscribing is asynchronous and a
      // missed event is indistinguishable from a broken panel.
      await app.waitFor(
        async () => {
          await app.invoke("plugin:event|emit", {
            event: "sync-session-changed",
            payload: session,
          });
          return app.execute(
            `return Boolean(document.querySelector(arguments[0]));`,
            [panel],
          );
        },
        { description: "the session panel" },
      );

      assert.equal(
        await app.execute(
          `return document.querySelector('[data-slot="synchronizer-panel-leader"]').innerText.trim();`,
        ),
        session.leader_profile_name,
      );
      assert.deepEqual(
        await app.execute(
          `return [...document.querySelectorAll('[data-slot="synchronizer-panel-follower"]')]
             .map((row) => row.dataset.profileId);`,
        ),
        ["follower-one", "follower-two"],
        "followers stay in the order they were chosen",
      );
      assert.deepEqual(await followerState("follower-one"), {
        held: false,
        badge: SYNC.stateMirroring,
        holdLabel: SYNC.holdOut,
      });
      // The desynced follower reports the failure instead of a state badge.
      assert.equal(await app.visibleTextIncludes(SYNC.stateDesynced), true);
      await app.capture("synchronizer-panel");

      // The backend has no such session, so pausing must fail and the panel
      // must keep telling the truth rather than flipping hopefully.
      await app.clickSelector('[data-slot="synchronizer-panel-pause"]');
      await app.waitFor(
        () => app.visibleTextIncludes(en.backendErrors.syncSessionNotFound),
        { description: "the refusal surfaced to the user" },
      );
      assert.equal(
        await app.execute(
          `return document.querySelector('[data-slot="synchronizer-panel-pause"]').innerText.trim();`,
        ),
        SYNC.pauseMirroring,
        "a refused pause must not read as paused",
      );
      assert.equal(
        await app.execute(
          `return Boolean(document.querySelector('[data-slot="synchronizer-panel-paused-note"]'));`,
        ),
        false,
      );

      // With the backend agreeing, the same click has to land.
      await stubCommand(app, "set_sync_session_paused", {
        ...session,
        paused: true,
      });
      await app.clickSelector('[data-slot="synchronizer-panel-pause"]');
      await app.waitFor(
        () =>
          app.execute(
            `return Boolean(document.querySelector('[data-slot="synchronizer-panel-paused-note"]'));`,
          ),
        { description: "the paused state" },
      );
      assert.equal(
        await app.execute(
          `return document.querySelector('[data-slot="synchronizer-panel-pause"]').innerText.trim();`,
        ),
        SYNC.resumeMirroring,
      );
      assert.equal(
        (await followerState("follower-one")).badge,
        SYNC.statePaused,
      );
      await app.capture("synchronizer-panel-paused");

      // Holding one follower out leaves the other exactly as it was.
      await stubCommand(app, "set_sync_follower_held", {
        ...session,
        followers: [
          { ...session.followers[0], held: true },
          session.followers[1],
        ],
      });
      await app.clickSelector(
        '[data-slot="synchronizer-panel-follower"][data-profile-id="follower-one"] [data-slot="synchronizer-panel-hold"]',
      );
      await app.waitFor(
        async () => (await followerState("follower-one")).held === true,
        { description: "the held-out follower" },
      );
      assert.deepEqual(await followerState("follower-one"), {
        held: true,
        badge: SYNC.stateHeld,
        holdLabel: SYNC.rejoin,
      });

      // The layout the user picked is the layout the backend is asked for.
      await stubCommand(app, "arrange_sync_windows", session);
      await app.clickSelector('[data-slot="synchronizer-panel-layout"]');
      await app.clickText(SYNC.layout.cascade, {
        roles: ["option", "menuitem", "button"],
      });
      await app.waitFor(
        async () =>
          (await app.execute(
            `return document.querySelector('[data-slot="synchronizer-panel-layout"]').innerText.trim();`,
          )) === SYNC.layout.cascade,
        { description: "the chosen layout" },
      );
      await app.clickSelector('[data-slot="synchronizer-panel-arrange"]');
      await app.waitFor(
        async () =>
          (await app.execute(
            `return (window.__donutStubbedCalls ?? []).filter((call) => call.command === "arrange_sync_windows").length;`,
          )) === 1,
        { description: "the arrange request" },
      );
      const calls = await app.execute(
        `return window.__donutStubbedCalls.map((call) => call.command + ":" + JSON.stringify(call.payload));`,
      );
      const arrange = calls.find((call) =>
        call.startsWith("arrange_sync_windows"),
      );
      assert.match(arrange, /"layout":"cascade"/);
      assert.match(arrange, /"sessionId":"ui-panel-session"/);
      await app.capture("synchronizer-panel-arranged");

      await app.waitFor(
        async () => {
          await app.invoke("plugin:event|emit", {
            event: "sync-session-ended",
            payload: session.id,
          });
          return (
            (await app.execute(
              `return Boolean(document.querySelector(arguments[0]));`,
              [panel],
            )) === false
          );
        },
        { description: "the panel leaving with the session" },
      );
    } finally {
      await restoreStubs(app);
    }
  });
});

const TIPS_DIALOG = '[data-slot="tips-dialog"]';

async function openTipsFromRail(app) {
  await app.clickSelector('[aria-label="More"]');
  await app.waitFor(
    () =>
      app.execute(`return Boolean(document.querySelector("[role='menu']"));`),
    { description: "More menu" },
  );
  await app.clickSelector('[data-slot="rail-open-tips"]');
  await app.waitFor(
    () =>
      app.execute(`return Boolean(document.querySelector(arguments[0]));`, [
        TIPS_DIALOG,
      ]),
    { description: "the tips catalog" },
  );
}

const COACH_MARK = '[data-slot="tip-coach-mark"]';

/** The tip the coach mark shows, once it is placed and visible. */
async function coachMarkTipId(app) {
  return app.execute(
    `const card = document.querySelector(arguments[0]);
     if (!card || card.dataset.state !== "shown") return null;
     const shell = card.parentElement;
     return getComputedStyle(shell).visibility === "visible" ? card.dataset.tipId : null;`,
    [COACH_MARK],
  );
}

async function waitForCoachMark(app, id) {
  await app.waitFor(async () => (await coachMarkTipId(app)) === id, {
    description: `the ${id} coach mark`,
    timeoutMs: 30_000,
  });
}

async function waitForNoCoachMark(app) {
  await app.waitFor(
    () =>
      app.execute(`return !document.querySelector(arguments[0]);`, [
        COACH_MARK,
      ]),
    { description: "the coach mark gone" },
  );
}

/**
 * Where the coach mark points: its anchor id, the anchor's box, the card's
 * box, the side the card took, and whether the anchor is described by it.
 */
async function coachMarkGeometry(app) {
  return app.execute(
    `const card = document.querySelector(arguments[0]);
     if (!card) return null;
     const id = card.dataset.anchor;
     const anchor = [...document.querySelectorAll('[data-tip-anchor="' + id + '"]')]
       .find((node) => (node.getAttribute("aria-describedby") ?? "").split(" ").includes(card.getAttribute("aria-describedby")));
     const box = (node) => { const r = node.getBoundingClientRect(); return { left: r.left, top: r.top, right: r.right, bottom: r.bottom }; };
     return {
       anchor: id,
       side: card.dataset.side ?? null,
       described: Boolean(anchor),
       anchorBox: anchor ? box(anchor) : null,
       cardBox: box(card),
       beacon: Boolean(document.querySelector('[data-slot="coach-mark-beacon"]')),
       viewport: { width: innerWidth, height: innerHeight },
     };`,
    [COACH_MARK],
  );
}

test("tips open from the rail, walk the catalog, and deep-link into the feature", async () => {
  await withApp("ui-tips-browse", async (app) => {
    await openTipsFromRail(app);
    assert.ok(
      await app.visibleTextIncludes(en.tips.items.commandPalette.title),
    );

    // Every essential is listed, in its section; a plan tip needs a plan,
    // and there is none.
    const listed = await app.execute(
      `return [...document.querySelectorAll('[data-slot="tips-list-item"]')].map((node) => node.dataset.tipId);`,
    );
    for (const id of ["dnsBlocklist", "trash", "vpn", "searchSyntax", "totp"]) {
      assert.ok(listed.includes(id), `${id} is listed`);
    }
    assert.ok(!listed.includes("cookieBot"));
    assert.ok(!listed.includes("synchronizer"));
    assert.ok(!listed.includes("team"));
    assert.equal(
      await app.execute(
        `return document.querySelectorAll('[data-slot="tips-section"]').length;`,
      ),
      4,
      "four sections, and no plan section without a plan",
    );
    assert.equal(
      await app.execute(`return document.activeElement?.dataset.slot;`),
      "tip-advance",
      "Enter walks on from the first moment",
    );

    // The panel shows a recording of the app, and every frame of it decodes
    // in this webview: the still and, with motion allowed, the animation.
    await app.waitFor(
      () =>
        app.execute(
          `const images = [...document.querySelectorAll('[data-slot="tip-clip-panel"] [data-slot="feature-clip"][data-clip="commandPalette"] img')]; return images.length > 0 && images.every((image) => image.complete && image.naturalWidth === 800);`,
        ),
      { description: "the tip's recording decodes" },
    );

    await app.clickSelector('[data-slot="tip-next"]');
    await app.waitFor(
      () =>
        app.execute(
          `return document.querySelector('[data-slot="tip-detail"]')?.dataset.tipId === "searchSyntax";`,
        ),
      { description: "the second tip" },
    );
    assert.ok(await app.visibleTextIncludes(en.tips.items.searchSyntax.title));

    // Picking from the catalog moves the sliding indicator onto that entry.
    await app.clickSelector(
      '[data-slot="tips-list-item"][data-tip-id="trash"]',
    );
    await app.waitFor(
      () =>
        app.execute(
          `return Boolean(document.querySelector('[data-slot="tips-list-item"][data-tip-id="trash"] [data-slot="tips-list-indicator"]'));`,
        ),
      { description: "the indicator on the chosen tip" },
    );
    assert.ok(await app.visibleTextIncludes(en.tips.items.trash.title));
    assert.equal(
      await app.execute(
        `return document.querySelectorAll('[data-slot="tips-list-indicator"]').length;`,
      ),
      1,
      "exactly one entry is marked current",
    );
    await app.capture("tips-browse");

    // The arrows page through the catalog from the keyboard.
    await app.pressShortcut({ key: "ArrowRight" });
    await app.waitFor(
      () =>
        app.execute(
          `return document.querySelector('[data-slot="tip-detail"]')?.dataset.tipId === "selfHostedSync";`,
        ),
      { description: "the tip after the trash tip" },
    );
    await app.pressShortcut({ key: "ArrowLeft" });
    await app.waitFor(
      () =>
        app.execute(
          `return document.querySelector('[data-slot="tip-detail"]')?.dataset.tipId === "trash";`,
        ),
      { description: "back to the trash tip" },
    );

    // Read tips are remembered, so the inline tip never repeats them, and
    // the catalog marks only the unread ones.
    await app.waitFor(
      async () => {
        const state = await app.invoke("get_tips_state");
        return ["commandPalette", "searchSyntax", "trash"].every((id) =>
          state.seen.includes(id),
        );
      },
      { description: "seen tips persisted" },
    );
    assert.deepEqual(
      await app.execute(
        `return ["commandPalette", "vpn"].map((id) => Boolean(document.querySelector('[data-slot="tips-list-item"][data-tip-id="' + id + '"] [data-slot="tips-unread-dot"]')));`,
      ),
      [false, true],
    );

    // The action lands inside the feature: the DNS tip opens settings on
    // its DNS section, and the dialog leaves after its short exit.
    await app.clickSelector(
      '[data-slot="tips-list-item"][data-tip-id="dnsBlocklist"]',
    );
    await app.clickSelector('[data-slot="tip-action"]');
    await app.waitFor(
      () =>
        app.execute(
          `return document.activeElement?.dataset?.settingsTarget === "dns";`,
        ),
      { description: "the DNS settings section focused" },
    );
    await app.waitFor(
      () =>
        app.execute(`return !document.querySelector(arguments[0]);`, [
          TIPS_DIALOG,
        ]),
      { timeoutMs: 2000, description: "the tips dialog to leave" },
    );

    // The chord opens the catalog too, and the switch turns the automatic
    // flow off and persists that.
    await app.pressShortcut({
      ...(process.platform === "darwin" ? { meta: true } : { ctrl: true }),
      shift: true,
      key: "h",
    });
    await app.waitFor(
      () =>
        app.execute(`return Boolean(document.querySelector(arguments[0]));`, [
          TIPS_DIALOG,
        ]),
      { description: "the tips catalog from the keyboard" },
    );
    assert.equal(
      await app.execute(
        `return document.querySelector('[data-slot="tips-auto-show"]').getAttribute("data-state");`,
      ),
      "unchecked",
      "the harness seeds the automatic flow off",
    );
    await app.clickSelector('[data-slot="tips-auto-show"]');
    await app.waitFor(
      async () => (await app.invoke("get_tips_state")).auto_show === true,
      { description: "the preference persisted" },
    );
    await dismissSurface(app);
    await app.waitFor(
      () =>
        app.execute(`return !document.querySelector(arguments[0]);`, [
          TIPS_DIALOG,
        ]),
      { description: "the dialog closed" },
    );
  });
});

test("one tip a day points at an unused feature on the Profiles page, and a dismissed one waits for tomorrow", async () => {
  // Every tip but two is read already, and the only profile blocks ads, so
  // the DNS tip is in use and the trash tip is the one the page may show.
  // Tips are switched on only after that profile exists.
  const unseen = ["dnsBlocklist", "trash"];
  const seen = Object.keys(en.tips.items).filter((id) => !unseen.includes(id));
  await withApp(
    "ui-tips-inline",
    async (app) => {
      const profile = await createUiProfile(app, "Tips Blocker");
      await app.invoke("update_profile_dns_blocklist", {
        profileId: profile.id,
        dnsBlocklist: "light",
      });
      await app.invoke("set_tips_auto_show", { enabled: true });
      await app.restart();

      await waitForCoachMark(app, "trash");
      assert.ok(await app.visibleTextIncludes(en.tips.items.trash.title));
      assert.equal(
        await app.execute(
          `return Boolean(document.querySelector('[role="dialog"], [role="alertdialog"]'));`,
        ),
        false,
        "the tip is a coach mark on the page, not a dialog",
      );
      assert.equal(
        await app.execute(
          `return document.querySelector(arguments[0]).contains(document.activeElement);`,
          [COACH_MARK],
        ),
        false,
        "the tip never takes the focus",
      );
      // The trash lives in the rail's More menu, so the mark points at the
      // More button, with its card to the right of the rail.
      const geometry = await coachMarkGeometry(app);
      assert.equal(geometry.anchor, "rail-more");
      assert.equal(geometry.side, "right");
      assert.ok(geometry.described, "the anchor is described by the tip");
      assert.ok(geometry.beacon, "a beacon marks the feature");
      assert.ok(
        geometry.cardBox.left >= geometry.anchorBox.right,
        `the card sits beside its anchor: ${JSON.stringify(geometry)}`,
      );
      assert.ok(
        geometry.cardBox.top >= 0 &&
          geometry.cardBox.bottom <= geometry.viewport.height,
        "the card stays on screen",
      );
      const pinned = await app.invoke("get_tips_state");
      assert.equal(pinned.inline_tip, "trash");
      assert.equal(pinned.auto_due, false);
      assert.ok(
        !pinned.seen.includes("trash") && !pinned.seen.includes("dnsBlocklist"),
        "showing a tip is not reading it, and the skipped tip stays unread",
      );
      await app.capture("tips-coach-mark");

      // The day's tip comes back after a restart until it is closed.
      await app.restart();
      await waitForCoachMark(app, "trash");

      await app.clickSelector('[data-slot="tip-coach-dismiss"]');
      await waitForNoCoachMark(app);
      const state = await app.waitFor(
        async () => {
          const current = await app.invoke("get_tips_state");
          return current.seen.includes("trash") ? current : null;
        },
        { description: "the dismissed tip recorded" },
      );
      assert.equal(state.inline_tip, null);
      assert.equal(state.auto_due, false);
      const wait = state.next_auto_show_at - Math.floor(Date.now() / 1000);
      assert.ok(
        wait >= 12 * 60 * 60 - 60 && wait <= 24 * 60 * 60,
        `the next tip waits for the next day, not ${wait} seconds`,
      );

      // A restart the same day shows nothing, and keeps the same wait.
      await app.restart();
      await app.waitForText("Tips Blocker");
      await new Promise((resolve) => setTimeout(resolve, 6_000));
      assert.equal(
        await app.execute(
          `return Boolean(document.querySelector(arguments[0]));`,
          [COACH_MARK],
        ),
        false,
      );
      assert.equal(
        (await app.invoke("get_tips_state")).next_auto_show_at,
        state.next_auto_show_at,
      );
    },
    { settings: { tips_seen: seen } },
  );
});

/** Settings where only `id` is unread, and it is the tip on the page. */
function pinnedTip(id) {
  return {
    tips_seen: Object.keys(en.tips.items).filter((other) => other !== id),
    tips_auto_show: true,
    tips_inline: id,
  };
}

test("the coach mark's action opens its feature and closes the tip as read", async () => {
  await withApp(
    "ui-tips-inline-action",
    async (app) => {
      await createUiProfile(app, "Tips Action");
      await app.waitForText("Tips Action");
      await waitForCoachMark(app, "trash");
      assert.ok(await app.visibleTextIncludes(en.tips.items.trash.title));

      await app.clickSelector('[data-slot="tip-coach-action"]');
      await app.waitFor(
        () =>
          app.execute(
            `return Boolean(document.querySelector('[data-slot="trash-page"]'));`,
          ),
        { description: "the trash page" },
      );
      const done = await app.waitFor(
        async () => {
          const current = await app.invoke("get_tips_state");
          return current.seen.includes("trash") ? current : null;
        },
        { description: "the acted-on tip recorded" },
      );
      assert.equal(done.inline_tip, null);
      assert.equal(done.auto_due, false);
    },
    { settings: pinnedTip("trash") },
  );
});

test("turning tips off from the coach mark takes it away, unread, for the day", async () => {
  await withApp(
    "ui-tips-inline-off",
    async (app) => {
      await createUiProfile(app, "Tips Off");
      await app.waitForText("Tips Off");
      await waitForCoachMark(app, "vpn");
      assert.equal((await coachMarkGeometry(app)).anchor, "rail-proxies");

      await app.clickSelector('[data-slot="tip-coach-menu"]');
      await app.clickSelector('[data-slot="tip-coach-off"]');
      await waitForNoCoachMark(app);
      assert.ok(await app.visibleTextIncludes(en.tips.coach.offTitle));
      const off = await app.invoke("get_tips_state");
      assert.equal(off.auto_show, false);
      assert.equal(off.inline_tip, null);
      assert.ok(!off.seen.includes("vpn"), "turned off is not read");
      const wait = off.next_auto_show_at - Math.floor(Date.now() / 1000);
      assert.ok(
        wait >= 12 * 60 * 60 - 60 && wait <= 24 * 60 * 60,
        `the removed tip counts as the day's tip, not ${wait} seconds`,
      );

      // Back on from the catalog, nothing new appears the same day.
      await app.pressShortcut({
        ...(process.platform === "darwin" ? { meta: true } : { ctrl: true }),
        shift: true,
        key: "h",
      });
      await app.waitFor(
        () =>
          app.execute(`return Boolean(document.querySelector(arguments[0]));`, [
            TIPS_DIALOG,
          ]),
        { description: "the tips catalog" },
      );
      await app.clickSelector('[data-slot="tips-auto-show"]');
      await app.waitFor(
        async () => (await app.invoke("get_tips_state")).auto_show === true,
        { description: "tips back on" },
      );
      await dismissSurface(app);
      await new Promise((resolve) => setTimeout(resolve, 6_000));
      assert.equal(
        await app.execute(
          `return Boolean(document.querySelector(arguments[0]));`,
          [COACH_MARK],
        ),
        false,
      );
      assert.equal((await app.invoke("get_tips_state")).auto_due, false);
    },
    { settings: pinnedTip("vpn") },
  );
});

test("a tip for a feature on the page points at it, and using the feature or Escape closes it as read", async () => {
  await withApp(
    "ui-tips-coach-anchor",
    async (app) => {
      await createUiProfile(app, "Tips Anchor");
      await app.waitForText("Tips Anchor");
      await waitForCoachMark(app, "dnsBlocklist");
      // DNS blocking is a column on this page: the mark points at its header,
      // under it, and the action still goes to the DNS settings.
      const geometry = await coachMarkGeometry(app);
      assert.equal(geometry.anchor, "column-dns");
      assert.equal(geometry.side, "bottom");
      assert.ok(geometry.cardBox.top >= geometry.anchorBox.bottom);
      assert.ok(
        await app.execute(
          `return Boolean(document.querySelector('[data-slot="tip-coach-action"]'));`,
        ),
      );
      await app.capture("tips-coach-mark-column");

      // It follows its anchor: a narrower window moves the card with it.
      const before = geometry.cardBox.left;
      const rect = await app.session.command("GET", "/window/rect");
      await app.session.command("POST", "/window/rect", {
        width: rect.width + 120,
        height: rect.height,
      });
      await app.waitFor(
        async () => {
          const moved = await coachMarkGeometry(app);
          return (
            moved?.anchor === "column-dns" &&
            Math.abs(moved.cardBox.left - before) > 4 &&
            moved.cardBox.top >= moved.anchorBox.bottom
          );
        },
        { description: "the card following its anchor" },
      );
      await app.session.command("POST", "/window/rect", rect);

      // Escape closes it as read, like Got it.
      await app.pressShortcut({ key: "Escape" });
      await waitForNoCoachMark(app);
      const closed = await app.waitFor(
        async () => {
          const current = await app.invoke("get_tips_state");
          return current.seen.includes("dnsBlocklist") ? current : null;
        },
        { description: "the tip closed by Escape recorded" },
      );
      assert.equal(closed.inline_tip, null);
    },
    { settings: pinnedTip("dnsBlocklist") },
  );
});

/** The toasts on screen, once they stop sliding in. */
async function settledToasts(app) {
  const read = () =>
    app.execute(`
      return [...document.querySelectorAll('[data-sonner-toast][data-visible="true"]:not([data-removed="true"])')]
        .map((node) => {
          const r = node.getBoundingClientRect();
          return { left: r.left, top: r.top, right: r.right, bottom: r.bottom, text: node.innerText };
        });
    `);
  let last = await read();
  return app.waitFor(
    async () => {
      const now = await read();
      const same = JSON.stringify(now) === JSON.stringify(last);
      last = now;
      return same ? now : null;
    },
    { description: "the toasts at rest" },
  );
}

function boxesOverlap(a, b) {
  return (
    a.left < b.right && b.left < a.right && a.top < b.bottom && b.top < a.bottom
  );
}

test("a toast never covers a coach mark, and a failed GeoIP download ends its toast", async () => {
  await withApp(
    "ui-tips-coach-toast",
    async (app) => {
      await createUiProfile(app, "Toast Clear");
      await app.waitForText("Toast Clear");
      await waitForCoachMark(app, "dnsBlocklist");
      const free = await coachMarkGeometry(app);
      assert.equal(free.side, "bottom");

      // Issue #711: a GeoIP toast stuck at 0% sat on the card's buttons. The
      // window is made just tall enough that the card under its column
      // would reach into the toast.
      await app.invoke("plugin:event|emit", {
        event: "geoip-download-progress",
        payload: { stage: "downloading", percentage: 0, message: "" },
      });
      await app.waitForText(en.browserDownload.toast.geoipDownloading);
      const [toast] = await settledToasts(app);
      const rect = await app.session.command("GET", "/window/rect");
      const chrome = rect.height - free.viewport.height;
      const height = Math.max(
        // The app's window is never lower than this.
        400,
        Math.ceil(
          free.cardBox.bottom +
            (free.viewport.height - toast.bottom) +
            (toast.bottom - toast.top) / 2,
        ),
      );
      await app.session.command("POST", "/window/rect", {
        width: rect.width,
        height: height + chrome,
      });
      // The answer to a resize comes before the page has its new size.
      await app.waitFor(
        () =>
          app.execute("return Math.abs(innerHeight - arguments[0]) <= 2;", [
            height,
          ]),
        { description: "the lower window" },
      );
      const [lowered] = await settledToasts(app);
      assert.ok(
        boxesOverlap(free.cardBox, lowered),
        `the card's place under its column is under the toast: ${JSON.stringify({ card: free.cardBox, toast: lowered })}`,
      );

      // Off its column and clear of the toast: the two are read at different
      // moments, so one of them alone can hold while the toast still moves.
      await app.waitFor(
        async () => {
          const geometry = await coachMarkGeometry(app);
          const toasts = await settledToasts(app);
          return geometry?.anchor === "column-dns" &&
            geometry.side !== "bottom" &&
            toasts.length > 0 &&
            !toasts.some((each) => boxesOverlap(geometry.cardBox, each))
            ? geometry
            : null;
        },
        { description: "the card clear of the toast" },
      );
      assert.equal(
        await takesClick(app, '[data-slot="tip-coach-dismiss"]'),
        true,
        "Got it takes clicks",
      );
      await app.capture("tips-coach-mark-toast");

      // A download that fails ends its toast with Retry; it never stays at 0%.
      await app.invokeError("download_geoip_database");
      const failed = await app.waitFor(
        async () =>
          (await settledToasts(app)).find((each) =>
            each.text.includes(en.browserDownload.toast.geoipFailed),
          ) ?? null,
        { description: "the failed GeoIP toast" },
      );
      assert.ok(failed.text.includes(en.common.buttons.retry), failed.text);
      assert.ok(
        !(await settledToasts(app)).some((each) =>
          each.text.includes(en.browserDownload.toast.geoipDownloading),
        ),
        "the progress toast is gone",
      );
      await app.session.command("POST", "/window/rect", rect);
    },
    {
      settings: pinnedTip("dnsBlocklist"),
      // Refused at once, so the download fails without the network.
      extraEnv: {
        DONUT_E2E_GEOIP_DOWNLOAD_URL: "http://127.0.0.1:1/geoip.mmdb",
      },
    },
  );
});

test("clicking the feature a coach mark points at closes the tip as read", async () => {
  await withApp(
    "ui-tips-coach-activate",
    async (app) => {
      await createUiProfile(app, "Tips Activate");
      await app.waitForText("Tips Activate");
      await waitForCoachMark(app, "searchSyntax");
      assert.equal((await coachMarkGeometry(app)).anchor, "profile-search");
      await app.clickSelector('[data-tip-anchor="profile-search"] input');
      await waitForNoCoachMark(app);
      await app.waitFor(
        async () =>
          (await app.invoke("get_tips_state")).seen.includes("searchSyntax"),
        { description: "the used feature closes its tip as read" },
      );
    },
    { settings: pinnedTip("searchSyntax") },
  );
});

const PROFILE_SCROLL = '[data-table-id="profiles"] .scroll-fade';

/**
 * The coach mark on the profile table: whether it shows, the anchor it
 * describes (with its row), its ring, its card and the table's scroll box.
 */
async function tableCoachMark(app) {
  return app.execute(
    `const card = document.querySelector(arguments[0]);
     const scroll = document.querySelector(arguments[1]);
     if (!card || !scroll) return null;
     const body = card.getAttribute("aria-describedby");
     const anchor = [...document.querySelectorAll("[data-tip-anchor]")]
       .find((node) => (node.getAttribute("aria-describedby") ?? "").split(" ").includes(body));
     const ring = document.querySelector('[data-slot="coach-mark-ring"] rect');
     const box = (node) => { const r = node.getBoundingClientRect(); return { left: r.left, top: r.top, right: r.right, bottom: r.bottom }; };
     return {
       shown: card.dataset.state === "shown" &&
         getComputedStyle(card.parentElement).visibility === "visible",
       anchor: card.dataset.anchor,
       profileId: anchor?.dataset.profileId ?? null,
       anchorBox: anchor ? box(anchor) : null,
       ringBox: ring ? box(ring) : null,
       cardBox: box(card),
       tableBox: box(scroll),
       firstRow: scroll.querySelector("tr[data-table-row]")?.dataset.tableRow ?? null,
     };`,
    [COACH_MARK, PROFILE_SCROLL],
  );
}

/** The ring sits 4px around the anchor it describes, and the card is beside it. */
function markHugsAnchor(mark) {
  if (!mark?.shown || !mark.anchorBox || !mark.ringBox) return false;
  const near = (a, b) => Math.abs(a - b) <= 3;
  const { anchorBox: anchor, ringBox: ring, cardBox: card } = mark;
  const covers =
    card.left < anchor.right &&
    anchor.left < card.right &&
    card.top < anchor.bottom &&
    anchor.top < card.bottom;
  return (
    near(ring.left, anchor.left - 4) &&
    near(ring.top, anchor.top - 4) &&
    near(ring.right, anchor.right + 4) &&
    near(ring.bottom, anchor.bottom + 4) &&
    !covers
  );
}

/** A row's info button below the sticky header, inside the table's box. */
function rowInView(mark) {
  return (
    mark.anchor === "row-inspect" &&
    mark.anchorBox.top >= mark.tableBox.top + 32 &&
    mark.anchorBox.bottom <= mark.tableBox.bottom
  );
}

async function scrollProfileTable(app, top) {
  await app.execute(
    `const scroll = document.querySelector(arguments[0]);
     scroll.scrollTop = arguments[1] === "end" ? scroll.scrollHeight : arguments[1];`,
    [PROFILE_SCROLL, top],
  );
}

test("a coach mark on a table row follows the scroll and moves to a row in view when its row leaves", async () => {
  await withApp(
    "ui-tips-coach-scroll",
    async (app) => {
      for (let i = 0; i < 30; i++)
        await createUiProfile(app, `Scroll ${String(i + 1).padStart(2, "0")}`);
      // A fresh start puts the table at its top and the mark on no row yet.
      await app.restart();
      await app.session.command("POST", "/window/rect", {
        width: 1280,
        height: 720,
      });
      await app.waitFor(
        () =>
          app.execute(
            `const scroll = document.querySelector(arguments[0]);
             return scroll?.querySelector("table")?.getAttribute("aria-rowcount") === "31" &&
               scroll.scrollTop === 0 &&
               scroll.scrollHeight > scroll.clientHeight + 400;`,
            [PROFILE_SCROLL],
          ),
        { description: "thirty rows that scroll" },
      );
      await waitForCoachMark(app, "totp");

      // The 2FA tip points at the first row's info button.
      const first = await app.waitFor(
        async () => {
          const mark = await tableCoachMark(app);
          return markHugsAnchor(mark) && rowInView(mark) ? mark : null;
        },
        { description: "the mark on a row's info button" },
      );
      assert.equal(first.profileId, first.firstRow);

      // Its row scrolls away under the header: the mark moves to a row that
      // shows, and never stays on the empty spot.
      await scrollProfileTable(app, 360);
      // Read once the row and the mark stopped moving: a slow machine can
      // still be animating them.
      let previous = null;
      const moved = await app.waitFor(
        async () => {
          const mark = await tableCoachMark(app);
          const settled =
            previous?.profileId === mark?.profileId &&
            previous?.anchorBox?.top === mark?.anchorBox?.top &&
            previous?.ringBox?.top === mark?.ringBox?.top;
          previous = mark;
          return settled &&
            markHugsAnchor(mark) &&
            rowInView(mark) &&
            mark.profileId !== first.profileId
            ? mark
            : null;
        },
        { description: "the mark on a row still in view" },
      );

      // A short scroll keeps that row in view: the mark follows it.
      await scrollProfileTable(app, 336);
      await app.waitFor(
        async () => {
          const mark = await tableCoachMark(app);
          return (
            markHugsAnchor(mark) &&
            rowInView(mark) &&
            mark.profileId === moved.profileId &&
            Math.abs(mark.anchorBox.top - (moved.anchorBox.top + 24)) <= 2
          );
        },
        { description: "the mark following its row" },
      );

      // To the end and back to the top: each time the followed row leaves,
      // the mark lands on a row in view.
      for (const top of ["end", 0]) {
        const before = (await tableCoachMark(app)).profileId;
        await scrollProfileTable(app, top);
        await app.waitFor(
          async () => {
            const mark = await tableCoachMark(app);
            return (
              markHugsAnchor(mark) &&
              rowInView(mark) &&
              mark.profileId !== before
            );
          },
          { description: `the mark in view after scrolling to ${top}` },
        );
      }
    },
    { settings: pinnedTip("totp") },
  );
});

test("Show me in the catalog points the tip at its feature without spending the day's tip", async () => {
  await withApp("ui-tips-show-me", async (app) => {
    await createUiProfile(app, "Tips Show Me");
    await app.waitForText("Tips Show Me");
    await openTipsFromRail(app);
    await app.clickSelector(
      '[data-slot="tips-list-item"][data-tip-id="proxyCheck"]',
    );
    await app.clickSelector('[data-slot="tip-show-me"]');
    await app.waitFor(
      () =>
        app.execute(`return !document.querySelector(arguments[0]);`, [
          TIPS_DIALOG,
        ]),
      { description: "the catalog closed" },
    );
    await waitForCoachMark(app, "proxyCheck");
    const geometry = await coachMarkGeometry(app);
    assert.equal(geometry.anchor, "column-proxy");
    assert.equal(
      await app.execute(
        `return document.querySelector(arguments[0]).dataset.preview;`,
        [COACH_MARK],
      ),
      "true",
    );
    assert.equal(
      await app.execute(
        `return Boolean(document.querySelector('[data-slot="tip-coach-off"]'));`,
      ),
      false,
      "a tip asked for is not the place to turn tips off",
    );
    const before = await app.invoke("get_tips_state");
    await app.capture("tips-show-me");
    await app.clickSelector('[data-slot="tip-coach-dismiss"]');
    await waitForNoCoachMark(app);
    const after = await app.invoke("get_tips_state");
    assert.equal(after.inline_tip, before.inline_tip);
    assert.equal(after.next_auto_show_at, before.next_auto_show_at);
  });
});

test("a freshly paid account is welcomed once and walked to its plan tips", async () => {
  await withApp("ui-paid-welcome", async (app) => {
    await app.waitForText("No profiles yet");
    try {
      // A pro account that signed in a moment ago, as the desktop would hold
      // it after a device-code login. Only the IPC read of the cached user is
      // stubbed; the plan observation and the tips state run for real.
      await stubCommand(app, "cloud_get_user", {
        logged_in_at: new Date().toISOString(),
        user: {
          id: "ui-paid-welcome",
          email: "paid@example.test",
          plan: "pro",
          planPeriod: "monthly",
          subscriptionStatus: "active",
          profileLimit: 50,
          cloudProfilesUsed: 0,
          proxyBandwidthLimitMb: 0,
          proxyBandwidthUsedMb: 0,
          proxyBandwidthExtraMb: 0,
          isPrimaryDevice: true,
        },
      });
      await app.invoke("plugin:event|emit", {
        event: "cloud-auth-changed",
        payload: null,
      });
      await app.waitFor(
        () =>
          app.execute(
            `return Boolean(document.querySelector('[data-slot="paid-welcome"]'));`,
          ),
        { description: "the paid welcome" },
      );
      assert.ok(
        await app.visibleTextIncludes(
          en.paidWelcome.title.replace("{{plan}}", "Pro"),
        ),
      );
      assert.deepEqual(
        await app.execute(
          `return [...document.querySelectorAll('[data-slot="paid-welcome-item"]')].map((node) => node.dataset.tipId);`,
        ),
        [
          "cloudBackup",
          "cookieBot",
          "crossOs",
          "synchronizer",
          "automation",
          "agent",
        ],
        "every capability the plan grants, in catalog order, and nothing it lacks",
      );
      await app.capture("paid-welcome");

      // A row opens the catalog on that tip, with the plan tips now listed.
      await app.clickSelector(
        '[data-slot="paid-welcome-item"][data-tip-id="cookieBot"]',
      );
      await app.waitFor(
        () =>
          app.execute(
            `return document.querySelector('[data-slot="tip-detail"]')?.dataset.tipId === "cookieBot";`,
          ),
        { description: "the Cookie Bot tip" },
      );
      // The welcome leaves after its short exit, under the catalog.
      await app.waitFor(
        () =>
          app.execute(
            `return !document.querySelector('[data-slot="paid-welcome"]');`,
          ),
        { timeoutMs: 2000, description: "the paid welcome to leave" },
      );
      const listed = await app.execute(
        `return [...document.querySelectorAll('[data-slot="tips-list-item"]')].map((node) => node.dataset.tipId);`,
      );
      assert.ok(listed.includes("cookieBot") && listed.includes("agent"));
      assert.ok(listed.includes("dnsBlocklist"));
      await app.capture("tips-plan-catalog");
      await dismissSurface(app);
      await app.waitFor(
        () =>
          app.execute(`return !document.querySelector(arguments[0]);`, [
            TIPS_DIALOG,
          ]),
        { description: "the catalog closed" },
      );

      // Greeted once: the same account signing in again is not welcomed twice.
      await app.invoke("plugin:event|emit", {
        event: "cloud-auth-changed",
        payload: null,
      });
      await new Promise((resolve) => setTimeout(resolve, 1_500));
      assert.equal(
        await app.execute(
          `return Boolean(document.querySelector('[data-slot="paid-welcome"]'));`,
        ),
        false,
      );
      assert.equal(
        await app.invoke("observe_cloud_plan", {
          userId: "ui-paid-welcome",
          paid: true,
          freshLogin: true,
        }),
        false,
      );
    } finally {
      await restoreStubs(app);
    }
  });
});

test("profile statuses start from a common set and are picked from the table", async () => {
  await withApp("ui-profile-statuses", async (app) => {
    const profile = await createUiProfile(app, "Profile With Status");
    await app.waitForText(profile.name);
    const cell = '[data-slot="profile-status-cell"]';
    const statusOf = async () =>
      (await app.invoke("list_browser_profiles")).find(
        (item) => item.id === profile.id,
      ).status_id ?? null;

    await app.clickSelector(cell);
    await app.clickText(en.profileStatuses.manage, { roles: ["option"] });
    await app.waitForText(en.profileStatuses.empty);
    await app.capture("profile-statuses-empty");
    await app.clickText(en.profileStatuses.addStarter, { roles: ["button"] });
    await app.waitFor(
      async () => (await app.invoke("list_profile_statuses")).length === 4,
      { description: "the starter statuses" },
    );
    assert.deepEqual(
      (await app.invoke("list_profile_statuses")).map((item) => item.name),
      [
        en.profileStatuses.starter.active,
        en.profileStatuses.starter.warming,
        en.profileStatuses.starter.review,
        en.profileStatuses.starter.banned,
      ],
    );
    await app.capture("profile-statuses-starter");
    await dismissSurface(app);

    await app.clickSelector(cell);
    await app.clickText(en.profileStatuses.starter.banned, {
      exact: false,
      roles: ["option"],
    });
    const banned = (await app.invoke("list_profile_statuses")).find(
      (item) => item.name === en.profileStatuses.starter.banned,
    );
    await app.waitFor(async () => (await statusOf()) === banned.id, {
      description: "the picked status",
    });
    await app.waitFor(
      () =>
        app.execute(
          `return document.querySelector(arguments[0])?.textContent.includes(arguments[1]);`,
          [cell, en.profileStatuses.starter.banned],
        ),
      { description: "the cell shows the status" },
    );
    await app.capture("profile-status-cell");

    await app.clickSelector(cell);
    await app.clickText(en.profileStatuses.none, { roles: ["option"] });
    await app.waitFor(async () => (await statusOf()) === null, {
      description: "the status cleared",
    });
  });
});

test("the start pages section saves one page per line and reports a bad page", async () => {
  await withApp("ui-start-pages", async (app) => {
    const profile = await createUiProfile(app, "Profile Start Pages");
    await app.waitForText(profile.name);
    const stored = async () =>
      (await app.invoke("list_browser_profiles")).find(
        (item) => item.id === profile.id,
      ).start_urls ?? [];
    await app.clickSelector(
      `[data-slot="profile-inspect-trigger"][data-profile-id="${profile.id}"]`,
    );
    await app.clickSelector(
      '[data-slot="profile-info-section"][data-section="launch"]',
    );
    await app.waitForText(en.startPages.description);
    const field = '[data-slot="profile-start-pages-input"]';
    await app.fillSelector(field, "mail.example\nfile:///etc/hosts");
    await app.clickText(en.common.buttons.save, { exact: true });
    await app.waitForText(
      en.backendErrors.startUrlInvalid.replace("{{url}}", "file:///etc/hosts"),
    );
    assert.deepEqual(await stored(), []);
    await app.fillSelector(field, "mail.example\nhttps://shop.example/cart");
    await app.clickText(en.common.buttons.save, { exact: true });
    await app.waitFor(
      async () =>
        JSON.stringify(await stored()) ===
        JSON.stringify(["https://mail.example/", "https://shop.example/cart"]),
      { description: "the saved start pages" },
    );
    await app.capture("profile-start-pages");
    await app.clickSelector('[data-slot="profile-info-close"]');
  });
});

test("the profile network section saves proxy bypass rules one per line", async () => {
  await withApp("ui-bypass-rules", async (app) => {
    const profile = await createUiProfile(app, "Profile Bypass Rules");
    await app.waitForText(profile.name);
    const stored = async () =>
      (await app.invoke("list_browser_profiles")).find(
        (item) => item.id === profile.id,
      ).proxy_bypass_rules ?? [];
    await app.clickSelector(
      `[data-slot="profile-inspect-trigger"][data-profile-id="${profile.id}"]`,
    );
    await app.clickSelector(
      '[data-slot="profile-info-section"][data-section="network"]',
    );
    await app.waitForText(en.profileInfo.network.bypassRulesDescription);
    const field = '[data-slot="profile-bypass-rules-input"]';
    await app.fillSelector(field, "example.com\n\n  192.168.1.10  \n");
    await app.clickText(en.common.buttons.save, { exact: true });
    await app.waitFor(
      async () =>
        JSON.stringify(await stored()) ===
        JSON.stringify(["example.com", "192.168.1.10"]),
      { description: "the saved bypass rules" },
    );
    assert.equal(
      await app.execute("return document.querySelector(arguments[0]).value;", [
        field,
      ]),
      "example.com\n192.168.1.10",
      "the field shows the rules as stored",
    );
    await app.fillSelector(field, "example.com\nhttps://example.com/");
    await app.clickText(en.common.buttons.save, { exact: true });
    await app.waitForText(
      en.backendErrors.bypassRuleInvalid.replace(
        "{{rule}}",
        "https://example.com/",
      ),
    );
    assert.deepEqual(await stored(), ["example.com", "192.168.1.10"]);
    await app.capture("profile-bypass-rules");
    await app.clickSelector('[data-slot="profile-info-close"]');
  });
});

test("2FA codes come from a pasted key and from a profile's saved keys", async () => {
  await withApp("ui-two-factor", async (app) => {
    const profile = await createUiProfile(app, "Profile Two Factor");
    await app.waitForText(profile.name);

    await app.pressShortcut({
      key: "o",
      shift: true,
      ...(process.platform === "darwin" ? { meta: true } : { ctrl: true }),
    });
    await app.waitForText(en.totp.toolDescription);
    await app.fillSelector("#totp-tool-key", "JBSWY3DPEHPK3PXP");
    await app.waitFor(
      () =>
        app.execute(
          `return /^\\d{3} \\d{3}$/.test(document.querySelector('[data-slot="totp-tool-dialog"] [data-slot="totp-code"] span')?.textContent ?? "");`,
        ),
      { description: "a code from the pasted key" },
    );
    await app.capture("totp-tool");
    await dismissSurface(app);

    await app.clickSelector(
      `[data-slot="profile-inspect-trigger"][data-profile-id="${profile.id}"]`,
    );
    await app.clickSelector(
      '[data-slot="profile-info-section"][data-section="security"]',
    );
    await app.waitForText(en.totp.empty);
    await app.fillSelector(
      '[data-slot="profile-totp-key"]',
      "otpauth://totp/Mail:bob?secret=JBSWY3DPEHPK3PXP&issuer=Mail",
    );
    await app.clickText(en.totp.add, { roles: ["button"] });
    await app.waitFor(
      () =>
        app.execute(
          `return document.querySelectorAll('[data-slot="profile-totp-entry"] [data-slot="totp-code"]').length === 1;`,
        ),
      { description: "the saved key shows a live code" },
    );
    await app.capture("profile-totp-section");
    assert.equal(
      (await app.invoke("list_profile_totp", { profileId: profile.id }))[0]
        .label,
      "Mail",
    );
    await app.clickSelector('[data-slot="profile-info-close"]');
  });
});

test("the profile network section saves, refuses and clears a DNS server", async () => {
  await withApp("ui-dns-server", async (app) => {
    const profile = await createUiProfile(app, "Profile DNS Server");
    await app.waitForText(profile.name);
    const stored = async () =>
      (await app.invoke("list_browser_profiles")).find(
        (item) => item.id === profile.id,
      ).dns_server ?? null;
    const field = '[data-slot="dns-server-field"] input';
    const saveEnabled = () =>
      app.execute(
        `return [...document.querySelectorAll('[data-slot="dns-server-field"] button[type="submit"]')].some((button) => !button.disabled);`,
      );

    await app.clickSelector(
      `[data-slot="profile-inspect-trigger"][data-profile-id="${profile.id}"]`,
    );
    await app.clickSelector(
      '[data-slot="profile-info-section"][data-section="network"]',
    );
    await app.waitForText(en.profileInfo.sectionDesc.network);
    await app.waitForText(en.dnsServer.summary.default);

    await app.fillSelector(field, "1.1.1.1");
    await app.waitForText(
      `${en.dnsServer.summary.https.replace("{{server}}", "cloudflare-dns.com")} ${en.dnsServer.summary.upgraded}`,
    );
    await app.capture("profile-dns-server-upgraded");
    await app.clickText(en.common.buttons.save, { exact: true });
    await app.waitFor(async () => (await stored()) === "1.1.1.1", {
      description: "the saved DNS server",
    });
    await app.waitFor(
      () =>
        app.execute(
          `return !document.querySelector('[data-slot="dns-server-field"] button[type="submit"]');`,
        ),
      { description: "nothing left to save" },
    );

    await app.fillSelector(field, "not a server");
    await app.waitForText(en.backendErrors.dnsServerInvalid);
    assert.equal(await saveEnabled(), false);
    assert.equal(await stored(), "1.1.1.1");

    await app.fillSelector(field, "tcp://1.1.1.1");
    await app.waitForText(
      en.dnsServer.summary.tcp.replace("{{server}}", "1.1.1.1"),
    );
    await app.capture("profile-dns-server-plain");
    // Typed away rather than cleared, so the field sees real input events.
    await app.fillSelector(field, "x");
    await app.session.sendKeys(
      await app.execute("return document.querySelector(arguments[0]);", [
        field,
      ]),
      "\uE003",
    );
    await app.waitForText(en.dnsServer.summary.default);
    await app.clickText(en.common.buttons.save, { exact: true });
    await app.waitFor(async () => (await stored()) === null, {
      description: "the cleared DNS server",
    });
    await app.clickSelector('[data-slot="profile-info-close"]');
  });
});

test("a Pro user's fingerprint tab shows the device, and says why when it cannot", async () => {
  await withApp("ui-fingerprint-view", async (app) => {
    const created = await createUiProfile(app, "Identity Device");
    // A profile stores its identity id, never the device.
    const file = path.join(
      app.dataRoot,
      "data",
      "profiles",
      created.id,
      "metadata.json",
    );
    const stored = JSON.parse(await readFile(file, "utf8"));
    stored.version = "154.0.8037.57";
    delete stored.wayfern_config.fingerprint;
    stored.wayfern_config.identity_id = "6f9619ff-8b86-4d01-b42d-00c04fc964ff";
    await writeFile(file, JSON.stringify(stored));
    await app.restart();
    await app.waitForText("Identity Device");
    await stubCommand(app, "cloud_get_user", {
      logged_in_at: "2020-01-01T00:00:00Z",
      user: {
        id: "fingerprint-pro",
        email: "fingerprint@example.test",
        plan: "pro",
        planPeriod: "monthly",
        subscriptionStatus: "active",
        profileLimit: 50,
        isPrimaryDevice: true,
      },
    });
    await app.invoke("plugin:event|emit", {
      event: "cloud-auth-changed",
      payload: null,
    });
    await app.clickSelector(
      `[data-slot="profile-inspect-trigger"][data-profile-id="${created.id}"]`,
    );
    await app.clickSelector(
      '[data-slot="profile-info-section"][data-section="fingerprint"]',
    );

    // This suite has no browser build, so the read fails: the tab says so and
    // keeps the fields shut instead of showing them empty.
    const state = '[data-slot="fingerprint-device-state"]';
    await app.waitFor(
      () =>
        app.execute(
          `return document.querySelector(arguments[0])?.dataset.state === "failed";`,
          [state],
        ),
      { description: "the failed device read is shown" },
    );
    assert.equal(
      await app.execute(
        `return document.querySelector("#user-agent").matches(":disabled");`,
      ),
      true,
    );
    await app.capture("fingerprint-view-failed");

    // A read that works fills the fields with the device the profile presents.
    const device = {
      userAgent: "Mozilla/5.0 (Macintosh) E2E/1.0",
      platform: "MacIntel",
      hardwareConcurrency: 8,
    };
    await stubCommand(app, "get_profile_fingerprint", JSON.stringify(device));
    await app.clickTextIn(state, en.common.buttons.retry, {
      roles: ["button"],
    });
    await app.waitFor(
      () =>
        app.execute(
          `const input = document.querySelector("#user-agent");
           return input && !input.matches(":disabled") && input.value === arguments[0];`,
          [device.userAgent],
        ),
      { description: "the device fills the fingerprint fields" },
    );
    assert.equal(
      await app.execute(
        `return Boolean(document.querySelector(arguments[0]));`,
        [state],
      ),
      false,
    );
    await app.capture("fingerprint-view-shown");
    await restoreStubs(app);
  });
});

test("a languages edit typed one key at a time is kept and saved", async () => {
  await withApp("ui-fingerprint-languages", async (app) => {
    const created = await createUiProfile(app, "Languages Device");
    const file = path.join(
      app.dataRoot,
      "data",
      "profiles",
      created.id,
      "metadata.json",
    );
    const stored = JSON.parse(await readFile(file, "utf8"));
    stored.version = "154.0.8037.57";
    delete stored.wayfern_config.fingerprint;
    stored.wayfern_config.identity_id = "6f9619ff-8b86-4d01-b42d-00c04fc964ff";
    await writeFile(file, JSON.stringify(stored));
    await app.restart();
    await app.waitForText("Languages Device");
    const device = {
      userAgent: "Mozilla/5.0 (Macintosh) E2E/1.0",
      platform: "MacIntel",
      language: "en-US",
      languages: ["en-US", "uk-UA", "uk", "ru"],
    };
    try {
      await stubCommand(app, "get_profile_fingerprint", JSON.stringify(device));
      await stubCommand(app, "cloud_get_user", {
        logged_in_at: "2020-01-01T00:00:00Z",
        user: {
          id: "languages-pro",
          email: "languages@example.test",
          plan: "pro",
          planPeriod: "monthly",
          subscriptionStatus: "active",
          profileLimit: 50,
          isPrimaryDevice: true,
        },
      });
      await app.invoke("plugin:event|emit", {
        event: "cloud-auth-changed",
        payload: null,
      });
      await app.clickSelector(
        `[data-slot="profile-inspect-trigger"][data-profile-id="${created.id}"]`,
      );
      await app.clickSelector(
        '[data-slot="profile-info-section"][data-section="fingerprint"]',
      );
      const shown = () =>
        app.execute(
          `const input = document.querySelector("#languages");
           return input && !input.matches(":disabled") ? input.value : null;`,
        );
      await app.waitFor(
        async () => (await shown()) === JSON.stringify(device.languages),
        { description: "the device's languages in the field" },
      );

      // Deleting the three other languages from the end, one key at a time as
      // a person does: every text between the first and the last key is a
      // list that does not parse, and the field must keep each one.
      const field = await app.execute(
        `return document.querySelector("#languages");`,
      );
      const removed = ',"uk-UA","uk","ru"]';
      await app.session.sendKeys(field, "\uE003".repeat(removed.length));
      assert.equal(await shown(), '["en-US"');
      await app.session.sendKeys(field, "]");
      assert.equal(await shown(), '["en-US"]');

      await app.clickText(en.common.buttons.save, { exact: true });
      await app.waitFor(
        async () => {
          const [profile] = await app.invoke("list_browser_profiles");
          const edits = profile.wayfern_config.identity_overrides;
          return edits && JSON.parse(edits).languages?.join() === "en-US";
        },
        { description: "the saved languages edit" },
      );
      const [saved] = await app.invoke("list_browser_profiles");
      assert.deepEqual(JSON.parse(saved.wayfern_config.identity_overrides), {
        languages: ["en-US"],
      });
      assert.equal(await shown(), '["en-US"]');
      await app.capture("fingerprint-languages-saved");
    } finally {
      await restoreStubs(app);
    }
  });
});

test("Pro users can edit and save launch arguments in each profile", async () => {
  await withApp(
    "ui-launch-args",
    async (app) => {
      const profile = await createUiProfile(app, "Profile Launch Arguments");
      await app.waitForText(profile.name);
      const openEditor = async () => {
        await app.clickSelector(
          `[data-slot="profile-inspect-trigger"][data-profile-id="${profile.id}"]`,
        );
        await app.clickSelector(
          '[data-slot="profile-info-section"][data-section="fingerprint"]',
        );
        await app.waitForText(en.fingerprint.launchArgs);
      };
      await openEditor();
      assert.equal(
        await app.execute(
          'return document.querySelector("#wayfern-launch-args").disabled;',
        ),
        true,
      );
      await app.clickSelector('[data-slot="profile-info-close"]');
      try {
        await stubCommand(app, "cloud_get_user", {
          logged_in_at: "2020-01-01T00:00:00Z",
          user: {
            id: "launch-args-pro",
            email: "launch-args@example.test",
            plan: "pro",
            planPeriod: "monthly",
            subscriptionStatus: "active",
            profileLimit: 50,
            isPrimaryDevice: true,
          },
        });
        await app.invoke("plugin:event|emit", {
          event: "cloud-auth-changed",
          payload: null,
        });
        await openEditor();
        await app.waitFor(
          () =>
            app.execute(
              'return !document.querySelector("#wayfern-launch-args").disabled;',
            ),
          { description: "Pro launch arguments editor" },
        );
        const input = "--disable-gpu\n--renderer-process-limit=4";
        await app.fillSelector("#wayfern-launch-args", input);
        assert.equal(
          await app.execute(
            'return document.querySelector("#wayfern-launch-args").value;',
          ),
          input,
        );
        await app.capture("launch-arguments-pro");
        await app.clickText(en.common.buttons.save, { exact: true });
        await app.waitFor(
          async () =>
            (await app.invoke("list_browser_profiles"))[0].wayfern_config
              .launch_args?.length === 2,
          { description: "saved launch arguments" },
        );
        // Saving keeps the panel open, with the saved value in the editor.
        assert.equal(
          await app.execute(
            'return document.querySelector("#wayfern-launch-args").value;',
          ),
          input,
        );
        await app.fillSelector(
          "#wayfern-launch-args",
          "--user-data-dir=/tmp/other",
        );
        await app.clickText(en.common.buttons.save, { exact: true });
        await app.waitForText(
          en.backendErrors.wayfernLaunchArgReserved.replace(
            "{{argument}}",
            "--user-data-dir",
          ),
        );
        assert.deepEqual(
          (await app.invoke("list_browser_profiles"))[0].wayfern_config
            .launch_args,
          input.split("\n"),
        );
        await app.clickSelector('[data-slot="profile-info-close"]');
        // The refused draft is still unsaved, so closing asks first.
        await app.clickSelector('[data-slot="leave-prompt-discard"]');
        await restoreStubs(app);
        await app.invoke("plugin:event|emit", {
          event: "cloud-auth-changed",
          payload: null,
        });
        await openEditor();
        await app.waitFor(
          () =>
            app.execute(
              'return document.querySelector("#wayfern-launch-args").disabled;',
            ),
          { description: "launch arguments locked after sign out" },
        );
        await app.clickText(en.common.buttons.clear, { exact: true });
        await app.clickText(en.common.buttons.save, { exact: true });
        await app.waitFor(
          async () =>
            !(await app.invoke("list_browser_profiles"))[0].wayfern_config
              .launch_args?.length,
          { description: "cleared launch arguments" },
        );
      } finally {
        await restoreStubs(app);
      }
    },
    { extraEnv: { WAYFERN_TEST_TOKEN: "e2e-local-launch-args" } },
  );
});

test("the create dialog warns past a soft allowance, holds at a hard one, and never offers more profiles than fit", async () => {
  await withApp(
    "ui-profile-hourly-limit",
    async (app) => {
      const createDisabled = () =>
        app.execute(
          `const button = document.querySelector('[data-slot="profile-create-submit"]');
         return button ? button.disabled : null;`,
        );
      const stepper = () =>
        app.execute(
          `return {
             value: document.querySelector('#profile-count')?.value ?? null,
             more: document.querySelector('[data-slot="profile-count-more"]')?.disabled ?? null,
             hint: document.querySelector('[data-slot="profile-count-hint"]')?.innerText ?? "",
             stressed: document.querySelector('[data-slot="profile-count-hint"] [data-limit]')?.innerText ?? null,
           };`,
        );
      // Typing past the cap clamps to it as the digits arrive.
      const typeCount = async (count, shown = count) => {
        await app.clickSelector("#profile-count");
        await app.fillSelector("#profile-count", String(count));
        await app.waitFor(
          async () => (await stepper()).value === String(shown),
          {
            description: `count ${count} shown as ${shown}`,
          },
        );
      };
      const closeDialog = async () => {
        await app.clickTextIn('[role="dialog"]', en.common.buttons.cancel, {
          roles: ["button"],
        });
        await app.waitFor(
          () => app.execute(`return !document.querySelector('#profile-name');`),
          { description: "create dialog closed" },
        );
      };

      // Limit reached: Create is disabled and the dialog says when, without a
      // number of profiles.
      await stubCommand(app, "get_profile_creation_allowance", {
        retry_after_secs: 1_200,
        remaining: 0,
      });
      await openProfileCreation(app);
      await app.fillSelector("#profile-name", "Capped profile");
      await app.waitFor(async () => (await createDisabled()) === true, {
        description: "Create disabled at the limit",
      });
      await app.waitForText(
        en.createProfile.hourlyLimit.reached.replace("{{minutes}}", "20"),
      );
      assert.doesNotMatch(
        en.createProfile.hourlyLimit.reached,
        /\{\{limit\}\}/,
      );
      assert.equal((await stepper()).more, true);
      await closeDialog();

      // New profiles are paused: the wait is in hours, and the limits are one
      // click away.
      await stubCommand(app, "plugin:opener|open_url", null);
      await stubCommand(app, "get_profile_creation_allowance", {
        retry_after_secs: 82_800,
        remaining: 0,
      });
      await openProfileCreation(app);
      await app.waitForText(
        en.backendErrors.newProfilesPaused
          .replace("{{time}}", "23 hours")
          .replace("{{feedback}}", en.rail.more.feedback),
      );
      await app.capture("profile-create-paused");
      await app.clickTextIn('[data-slot="hourly-limit"]', en.errors.seeLimits, {
        roles: ["button"],
      });
      assert.equal(
        await app.execute(
          `return window.__donutStubbedCalls.find((call) => call.command === "plugin:opener|open_url")?.payload?.url;`,
        ),
        "https://donutbrowser.com/docs/profiles/",
      );
      await closeDialog();

      // Three left: the stepper stops at three and says why.
      await stubCommand(app, "get_profile_creation_allowance", {
        retry_after_secs: null,
        remaining: 3,
      });
      await openProfileCreation(app);
      await app.fillSelector("#profile-name", "Three left");
      for (let i = 0; i < 2; i += 1) {
        await app.clickSelector('[data-slot="profile-count-more"]');
      }
      await app.waitFor(async () => (await stepper()).value === "3", {
        description: "count at the allowance",
      });
      let state = await stepper();
      assert.equal(state.more, true, "+ stops at the allowance");
      await typeCount(9, 3);
      state = await stepper();
      assert.equal(
        state.stressed,
        en.templates.allowanceLeft_other.replace("{{count}}", "3"),
      );
      assert.equal(await createDisabled(), false);
      await closeDialog();

      // A large allowance: nothing in the footer moves from one profile to a
      // hundred, and a hundred is the most one batch makes.
      await stubCommand(app, "get_profile_creation_allowance", {
        retry_after_secs: null,
        remaining: 100,
      });
      await openProfileCreation(app);
      await app.fillSelector("#profile-name", "Many");
      await app.waitFor(async () => (await createDisabled()) === false, {
        description: "creation available",
      });
      const single = await createFooterLayout(app);
      for (const count of [9, 10, 100]) {
        await typeCount(count);
        assert.deepEqual(
          await createFooterLayout(app),
          single,
          `the footer at ${count} profiles`,
        );
      }
      await typeCount(250, 100);
      state = await stepper();
      assert.equal(state.more, true, "+ stops at a hundred");
      assert.equal(
        state.stressed,
        en.backendErrors.bulkCreateCountInvalid.replace("{{max}}", "100"),
      );
      await app.capture("profile-create-count-cap");
      await closeDialog();
    },
    { seedDownloadedBrowser: true },
  );
});

test("an error that needs a newer Wayfern offers its download, and a pause says when it ends", async () => {
  await withApp(
    "ui-error-help",
    async (app) => {
      await app.invoke("dismiss_window_resize_warning");
      const profile = await createUiProfile(app, "Needs Wayfern");
      const coded = (code, params) => ({
        __error: JSON.stringify({ code, params }),
      });
      const calls = (command) =>
        app.execute(
          `return (window.__donutStubbedCalls ?? []).filter((call) => call.command === arguments[0]).length;`,
          [command],
        );
      const toast = async (title) => {
        await app.waitForText(title);
        return app.execute(
          `return [...document.querySelectorAll('[data-slot="toast"]')].find((node) => node.innerText.includes(arguments[0]))?.innerText ?? "";`,
          [title],
        );
      };
      const pressInToast = (label) =>
        app.clickTextIn('[data-slot="toast"]', label, { roles: ["button"] });
      const steps = [
        en.header.newProfile,
        en.createProfile.advancedOptions,
        en.common.buttons.download,
      ].join(" > ");

      // A launch: the message names Wayfern and starts its download.
      await stubCommand(
        app,
        "launch_browser_profile",
        coded("BROWSER_UPDATE_REQUIRED"),
      );
      await stubCommand(app, "download_current_wayfern", TEST_BROWSER_VERSION);
      const control = `[data-launch-control="${profile.id}"]`;
      await app.waitFor(
        () =>
          app.execute(`return Boolean(document.querySelector(arguments[0]));`, [
            control,
          ]),
        { description: "launch control" },
      );
      await app.clickSelector(control);
      const launchFailed = await toast(
        en.errors.launchBrowserFailed
          .replace("{{name}}", profile.name)
          .replace("{{error}}", en.errors.wayfernNeedsUpdate),
      );
      assert.ok(launchFailed.includes(steps), launchFailed);
      await captureBothThemes(app, "error-help-launch");
      await pressInToast(en.errors.downloadWayfern);
      await app.waitFor(
        async () => (await calls("download_current_wayfern")) === 1,
        { description: "the download from the launch message" },
      );

      // A create: the profile is made once Wayfern is there.
      await stubCommand(app, "create_browser_profile_new", {
        __replies: [coded("BROWSER_UPDATE_REQUIRED"), profile],
      });
      await openProfileCreation(app);
      await app.fillSelector("#profile-name", "Made after the download");
      await app.clickTextIn('[role="dialog"]', en.common.buttons.create, {
        roles: ["button"],
      });
      const createFailed = await toast(
        en.errors.createProfileFailed.replace(
          "{{error}}",
          en.errors.wayfernNeedsUpdate,
        ),
      );
      assert.ok(createFailed.includes(en.common.buttons.edit), createFailed);
      await pressInToast(en.errors.downloadWayfern);
      await app.waitForText(
        en.create.job.created.replace("{{name}}", profile.name),
      );
      assert.equal(await calls("download_current_wayfern"), 2);
      assert.equal(await calls("create_browser_profile_new"), 2);

      // A create over the API or MCP met the pause: the wait and the limits.
      await stubCommand(app, "plugin:opener|open_url", null);
      await app.invoke("plugin:event|emit", {
        event: "profile-generation-limit-reached",
        payload: {
          error: JSON.stringify({
            code: "PROFILE_GENERATION_LIMIT_REACHED",
            params: { retryAfterSeconds: "82800" },
          }),
        },
      });
      const paused = await toast(en.profileGenerationLimit.title);
      assert.match(paused, /about 23 hours\./);
      await captureBothThemes(app, "error-help-paused");
      await pressInToast(en.errors.seeLimits);
      assert.equal(await calls("plugin:opener|open_url"), 1);

      // The terms hold the download back: they open.
      await stubCommand(
        app,
        "download_current_wayfern",
        coded("WAYFERN_TERMS_REQUIRED"),
      );
      await app.clickSelector(control);
      await toast(en.errors.wayfernNeedsUpdate);
      await pressInToast(en.errors.downloadWayfern);
      await app.waitForText(en.wayfernTerms.title);
    },
    { seedDownloadedBrowser: true },
  );
});

/**
 * Where each footer control of the create dialog sits in the dialog, and the
 * dialog's height. Layout boxes, not painted ones: the dialog scales in as it
 * opens, which moves painted boxes by a pixel for a moment.
 */
function createFooterLayout(app) {
  return app.execute(`
    const dialog = document.querySelector('#profile-name').closest('[role="dialog"]');
    const footer = dialog.querySelector('[data-slot="dialog-footer"]');
    const box = (node) => {
      let x = 0;
      let y = 0;
      for (let at = node; at && at !== dialog; at = at.offsetParent) {
        x += at.offsetLeft;
        y += at.offsetTop;
      }
      return [x, y, node.offsetWidth, node.offsetHeight];
    };
    return {
      dialog: dialog.offsetHeight,
      controls: [...footer.querySelectorAll("button, input")].map(box),
    };
  `);
}

const FEEDBACK_DIALOG = '[data-dialog="feedback"]';
const MOD = process.platform === "darwin" ? { meta: true } : { ctrl: true };

function feedbackLogsSwitch(app) {
  return app.execute(
    `return document.querySelector('[data-slot="feedback-include-logs"]')?.dataset.state ?? null;`,
  );
}

function feedbackMessage(app) {
  return app.execute(
    `return document.querySelector('[data-slot="feedback-message"]')?.value ?? null;`,
  );
}

test("feedback goes from the More menu to the team, with the logs the person previewed", async () => {
  const capture = await feedbackCaptureServer();
  try {
    await withApp(
      "ui-feedback",
      async (app) => {
        // Refused before anything leaves the machine.
        assert.match(
          await app.invokeError("send_feedback", {
            kind: "bug",
            message: "   ",
            includeLogs: false,
            email: null,
            locale: "en",
          }),
          /FEEDBACK_MESSAGE_EMPTY/,
        );
        assert.match(
          await app.invokeError("send_feedback", {
            kind: "idea",
            message: "More themes",
            includeLogs: false,
            email: "not-an-address",
            locale: "en",
          }),
          /FEEDBACK_EMAIL_INVALID/,
        );
        assert.match(
          await app.invokeError("send_feedback", {
            kind: "bug",
            message: "Hangs",
            includeLogs: false,
            email: null,
            locale: "en",
            profileId: "00000000-0000-4000-8000-000000000000",
          }),
          /PROFILE_NOT_FOUND/,
        );
        assert.equal(capture.received.length, 0);
        await app.waitFor(
          async () =>
            (await app.invoke("preview_feedback_logs")).includes(
              "Donut started",
            ),
          { description: "this session's log in the excerpt" },
        );

        // Facts lead the excerpt; a profile shows by alias, never by its
        // name or id, in the facts and in the log lines alike.
        const profile = await createUiProfile(app, "Secret Shop Account");
        const excerpt = await app.invoke("preview_feedback_logs");
        assert.ok(excerpt.startsWith("===== facts =====\n"), excerpt);
        assert.match(excerpt, /^app=\S+ os=\S+ arch=\S+ install=\S+/m);
        assert.match(excerpt, /^profile-1 browser=wayfern /m);
        assert.ok(!excerpt.includes("Secret Shop Account"));
        assert.ok(!excerpt.includes(profile.id));

        await app.clickSelector(`[aria-label="${en.rail.more.label}"]`);
        await app.clickSelector('[data-slot="rail-open-feedback"]');
        await app.waitFor(
          () =>
            app.execute(
              `return Boolean(document.querySelector(arguments[0]));`,
              [FEEDBACK_DIALOG],
            ),
          { description: "the feedback dialog" },
        );
        assert.equal(
          await app.execute(`return document.activeElement?.dataset?.slot;`),
          "feedback-message",
          "the message box has focus at once",
        );
        assert.equal(
          await app.execute(
            `return document.querySelector('[data-slot="feedback-send"]').disabled;`,
          ),
          true,
          "nothing to send yet",
        );

        await app.capture("feedback-open");

        // A bug brings the logs and the agent triage; an idea does not,
        // until the person decides.
        assert.equal(await feedbackLogsSwitch(app), "checked");
        assert.ok(await app.visibleTextIncludes(en.feedback.triage.label));
        await app.execute(
          `window.__copied = [];
           navigator.clipboard.writeText = async (text) => { window.__copied.push(text); };`,
        );
        await app.clickSelector('[data-slot="feedback-copy-triage"]');
        await app.waitForText(en.feedback.triage.copied);
        const [triagePrompt] = await app.execute(`return window.__copied;`);
        assert.ok(triagePrompt.includes("/docs/TRIAGE.md"), triagePrompt);
        assert.ok(triagePrompt.includes("get_diagnostics"), triagePrompt);
        await app.clickSelector(
          '[data-slot="feedback-kind"][data-kind="idea"]',
        );
        assert.equal(await feedbackLogsSwitch(app), "unchecked");
        assert.equal(
          await app.execute(
            `return Boolean(document.querySelector('[data-slot="feedback-agent-triage"]'));`,
          ),
          false,
          "an idea has no agent triage",
        );
        assert.equal(
          await app.execute(
            `return document.querySelector('[data-slot="feedback-message"]').placeholder;`,
          ),
          en.feedback.kinds.idea.placeholder,
        );
        await app.clickSelector('[data-slot="feedback-kind"][data-kind="bug"]');
        assert.equal(await feedbackLogsSwitch(app), "checked");

        await app.clickSelector('[data-slot="feedback-preview-logs"]');
        await app.waitFor(
          () =>
            app.execute(
              `return document.querySelector('[data-slot="feedback-logs-preview"]')?.value.includes("Donut started") ?? false;`,
            ),
          { description: "the log preview" },
        );

        await app.fillSelector(
          '[data-slot="feedback-message"]',
          "The proxy check never finishes",
        );
        await app.fillSelector(
          '[data-slot="feedback-email"]',
          "me@example.com",
        );
        // The report may name one profile; only its id leaves the app.
        assert.equal(
          await app.execute(
            `return document.querySelector('#feedback-profile')?.innerText.trim();`,
          ),
          en.agent.composer.noProfile,
        );
        await app.clickSelector("#feedback-profile");
        await app.clickSelector(
          `[data-slot="agent-profile-option"][data-profile-id="${profile.id}"]`,
        );
        await app.waitFor(
          async () =>
            (await app.execute(
              `return document.querySelector('#feedback-profile')?.innerText.trim();`,
            )) === "Secret Shop Account",
          { description: "the chosen profile on the picker" },
        );
        await app.capture("feedback-compose");
        await app.clickSelector('[data-slot="feedback-send"]');
        await app.waitFor(
          () =>
            app.execute(
              `return Boolean(document.querySelector('[data-slot="feedback-sent"]'));`,
            ),
          { description: "the thank-you view" },
        );
        assert.ok(await app.visibleTextIncludes(en.feedback.success.title));
        assert.ok(
          await app.visibleTextIncludes(
            en.feedback.success.reply.replace("{{email}}", "me@example.com"),
          ),
        );
        await app.capture("feedback-sent");

        assert.equal(capture.received.length, 1);
        const [sent] = capture.received;
        assert.equal(sent.method, "POST");
        assert.equal(sent.url, "/api/feedback");
        assert.equal(
          sent.headers.authorization,
          undefined,
          "signed out, so no account",
        );
        assert.equal(sent.body.kind, "bug");
        assert.equal(sent.body.source, "person");
        assert.equal(sent.body.message, "The proxy check never finishes");
        assert.equal(sent.body.email, "me@example.com");
        assert.equal(sent.body.locale, "en");
        assert.equal(typeof sent.body.appVersion, "string");
        assert.ok(sent.body.logs.includes("Donut started"));
        assert.equal(sent.body.profileId, profile.id);
        assert.ok(!JSON.stringify(sent.body).includes("Secret Shop Account"));

        await app.clickSelector('[data-slot="feedback-sent"] button');
        await app.waitFor(
          async () =>
            (await app.execute(
              `return Boolean(document.querySelector(arguments[0]));`,
              [FEEDBACK_DIALOG],
            )) === false,
          { description: "the dialog closed" },
        );
        await app.waitFor(
          async () =>
            (await app.invoke("get_app_settings")).feedback_sent_at > 0,
          { description: "the sent feedback remembered for the tips" },
        );

        // The chord opens a fresh dialog: a sent draft does not come back.
        await app.pressShortcut({ ...MOD, shift: true, key: "f" });
        await app.waitFor(async () => (await feedbackMessage(app)) === "", {
          description: "an empty dialog from the keyboard",
        });

        // A refusal keeps the draft and says why.
        capture.respondWith(429);
        await app.clickSelector(
          '[data-slot="feedback-kind"][data-kind="idea"]',
        );
        await app.fillSelector(
          '[data-slot="feedback-message"]',
          "Dark tray icon",
        );
        await app.pressShortcut({ ...MOD, key: "\uE007" });
        await app.waitForText(en.backendErrors.feedbackRateLimited);
        assert.equal(await feedbackMessage(app), "Dark tray icon");
        assert.equal(capture.received.length, 2);
        assert.equal(capture.received[1].body.kind, "idea");
        assert.equal(
          capture.received[1].body.profileId,
          undefined,
          "a sent draft does not keep its profile",
        );
        assert.equal(
          capture.received[1].body.logs,
          undefined,
          "an idea was sent without logs",
        );

        // Closing keeps the unsent draft. The feedback tip leads back to it.
        await app.pressShortcut({ key: "Escape" });
        await app.waitFor(
          async () =>
            (await app.execute(
              `return Boolean(document.querySelector(arguments[0]));`,
              [FEEDBACK_DIALOG],
            )) === false,
          { description: "the dialog closed with a draft" },
        );
        await openTipsFromRail(app);
        await app.clickSelector(
          '[data-slot="tips-list-item"][data-tip-id="feedback"]',
        );
        assert.ok(await app.visibleTextIncludes(en.tips.items.feedback.title));
        await app.capture("feedback-tip");
        await app.clickSelector('[data-slot="tip-action"]');
        await app.waitFor(
          async () => (await feedbackMessage(app)) === "Dark tray icon",
          { description: "the draft back in the dialog from the tip" },
        );
      },
      { extraEnv: { DONUT_E2E_FEEDBACK_URL: capture.url } },
    );
  } finally {
    await capture.close();
  }
});

async function signInAs(app, id, plan, subscriptionStatus, extra = {}) {
  await stubCommand(app, "cloud_get_user", {
    logged_in_at: new Date().toISOString(),
    user: {
      id,
      email: `${id}@example.test`,
      plan,
      planPeriod: "monthly",
      subscriptionStatus,
      profileLimit: plan === "free" ? 0 : 20,
      cloudProfilesUsed: 0,
      proxyBandwidthLimitMb: 0,
      proxyBandwidthUsedMb: 0,
      proxyBandwidthExtraMb: 0,
      isPrimaryDevice: true,
      ...extra,
    },
  });
  await app.invoke("plugin:event|emit", {
    event: "cloud-auth-changed",
    payload: null,
  });
}

const SYNC_SOURCE_LINE = '[data-slot="account-sync-source"]';

function pickedSyncSource(app) {
  return app.execute(
    `return document.querySelector('[data-slot="account-sync-source-choice"] [role="radio"][aria-checked="true"]')?.textContent?.trim() ?? null;`,
  );
}

test("a paid account keeps its own sync server behind one quiet line", async () => {
  await withApp("ui-account-sync-server", async (app) => {
    await app.waitForText("No profiles yet");
    const own = en.account.ownServer;
    const server = "https://sync.example.test";
    try {
      await stubCommand(app, "get_sync_source", {
        active: "cloud",
        account_server: null,
        self_hosted_server: null,
      });
      await stubCommand(app, "check_sync_server_connection", {
        server_reachable: true,
        storage_ready: true,
        storage_endpoint: null,
        storage_reachable: null,
        storage_error: null,
        account_url: server,
      });
      await stubCommand(app, "set_account_sync_server", {
        active: "account",
        account_server: server,
        self_hosted_server: null,
      });
      await stubCommand(app, "set_sync_source", {
        active: "cloud",
        account_server: server,
        self_hosted_server: null,
      });
      await stubCommand(app, "restart_sync_service", null);
      await signInAs(app, "ui-account-sync-server", "solo", "active");
      // A paid account opens the one-time welcome; close it when it comes.
      const welcomed = await app
        .waitFor(
          () =>
            app.execute(
              `return Boolean(document.querySelector('[role="dialog"]'));`,
            ),
          { timeoutMs: 4000, description: "the paid welcome" },
        )
        .catch(() => false);
      if (welcomed) await dismissSurface(app);

      await app.clickSelector(`[aria-label="${en.rail.account}"]`);
      const line = await app.waitFor(
        () =>
          app.execute(
            `return document.querySelector(arguments[0])?.innerText ?? "";`,
            [SYNC_SOURCE_LINE],
          ),
        { description: "the sync server line" },
      );
      assert.ok(line.includes(own.label), line);
      assert.ok(line.includes(own.donutCloud), line);
      // Signed in, there is no self-hosted tab, and the address form waits
      // behind Change.
      assert.equal(
        await app.execute(
          `return [...document.querySelectorAll('[role="tab"]')].some((tab) => tab.textContent.trim() === arguments[0]);`,
          [en.account.tabs.selfHosted],
        ),
        false,
      );
      assert.equal(
        await app.execute(
          `return Boolean(document.querySelector('#account-sync-server-url, #self-hosted-token'));`,
        ),
        false,
      );

      await app.clickTextIn(SYNC_SOURCE_LINE, own.change);
      await app.fillSelector("#account-sync-server-url", `${server}/`);
      await app.clickTextIn(
        SYNC_SOURCE_LINE,
        en.account.selfHosted.testConnection,
      );
      await app.waitForText(own.accountsOn);
      await app.clickTextIn(SYNC_SOURCE_LINE, en.common.buttons.save);
      await app.waitForText(
        own.switched.replace("{{server}}", "sync.example.test"),
      );
      await app.waitFor(
        async () => (await pickedSyncSource(app)) === "sync.example.test",
        { description: "the own server picked" },
      );
      assert.ok(await app.visibleTextIncludes(own.cloudOnly));
      await app.capture("account-sync-server");

      // Back to Donut cloud in one click; the server stays offered.
      await app.clickTextIn(SYNC_SOURCE_LINE, own.donutCloud, {
        roles: ["radio"],
      });
      await app.waitFor(
        async () => (await pickedSyncSource(app)) === own.donutCloud,
        { description: "Donut cloud picked" },
      );
      await app.waitForText(own.backToCloud);

      const calls = await app.execute(
        `return (window.__donutStubbedCalls ?? []).filter((call) => ["set_account_sync_server", "set_sync_source", "restart_sync_service"].includes(call.command));`,
      );
      assert.deepEqual(
        calls.map((call) => call.command),
        [
          "set_account_sync_server",
          "restart_sync_service",
          "set_sync_source",
          "restart_sync_service",
        ],
      );
      assert.equal(calls[0].payload.serverUrl, `${server}/`);
      assert.equal(calls[2].payload.source, "cloud");
    } finally {
      await restoreStubs(app);
    }
  });
});

test("a signed-in free account starts on Donut cloud and may pick a server set up signed out", async () => {
  await withApp("ui-account-sync-choice", async (app) => {
    await app.waitForText("No profiles yet");
    const own = en.account.ownServer;
    const shared = "https://shared.example.test";
    try {
      await stubCommand(app, "get_sync_source", {
        active: "cloud",
        account_server: null,
        self_hosted_server: shared,
      });
      await stubCommand(app, "set_sync_source", {
        active: "self_hosted",
        account_server: null,
        self_hosted_server: shared,
      });
      await stubCommand(app, "restart_sync_service", null);
      await signInAs(app, "ui-account-sync-choice", "free", "inactive");

      await app.clickSelector(`[aria-label="${en.rail.account}"]`);
      await app.waitFor(
        async () => (await pickedSyncSource(app)) === own.donutCloud,
        { description: "Donut cloud picked by default" },
      );
      // A free account gets no way to add a server.
      assert.equal(
        await app.execute(
          `return [...document.querySelectorAll(arguments[0] + " button")].some((button) => button.textContent.trim() === arguments[1]);`,
          [SYNC_SOURCE_LINE, own.change],
        ),
        false,
      );

      await app.clickTextIn(SYNC_SOURCE_LINE, "shared.example.test", {
        roles: ["radio"],
      });
      await app.waitFor(
        async () => (await pickedSyncSource(app)) === "shared.example.test",
        { description: "the shared-token server picked" },
      );
      await app.waitForText(
        own.switched.replace("{{server}}", "shared.example.test"),
      );
      assert.ok(await app.visibleTextIncludes(own.cloudOnly));

      const calls = await app.execute(
        `return (window.__donutStubbedCalls ?? []).filter((call) => call.command === "set_sync_source");`,
      );
      assert.equal(calls.length, 1);
      assert.equal(calls[0].payload.source, "self_hosted");

      // A team seat is never offered a sync-token server.
      await signInAs(app, "ui-account-sync-choice", "free", "inactive", {
        teamId: "team-1",
        teamName: "Team",
        teamRole: "member",
      });
      await app.waitFor(
        () =>
          app.execute(
            `return ![...document.querySelectorAll('[data-slot="account-sync-source-choice"] [role="radio"]')].some((radio) => radio.textContent.trim() === arguments[0]);`,
            ["shared.example.test"],
          ),
        { description: "no sync-token server for a team seat" },
      );
    } finally {
      await restoreStubs(app);
    }
  });
});

test("a signed-out person sees one line about the agent, and a free account has its weekly credits", async () => {
  await withApp("ui-free-credits", async (app) => {
    await createUiProfile(app, "Atlas");
    const slots = () =>
      app.execute(`return {
        intro: Boolean(document.querySelector('[data-slot="agent-intro"]')),
        badge: Boolean(document.querySelector('[data-testid="agent-rail-badge"]')),
        column: Boolean(document.querySelector('[data-tip-anchor="column-agent"]')),
        dialog: Boolean(document.querySelector('[role="dialog"]')),
      };`);
    // Longer than the agent's first task would wait to show itself.
    await new Promise((resolve) => setTimeout(resolve, 5000));
    assert.deepEqual(await slots(), {
      intro: false,
      badge: false,
      column: false,
      dialog: false,
    });
    await openTipsFromRail(app);
    await app.clickSelector('[data-slot="tips-agent-line"]');
    const signedOut = '[data-testid="agent-setup-signed-out"]';
    await app.waitForText(en.agent.setup.signedOutTitle);
    assert.equal(
      await app.execute(
        `return document.querySelector(arguments[0]).querySelectorAll("p").length;`,
        [signedOut],
      ),
      0,
      "a title and a button, and no explanation",
    );

    // The credits are there without a click, and their week starts with the first use.
    const balance = (free) => ({
      plan: "free",
      unlimited: false,
      monthly: { granted: 0, used: 0, left: 0, resetsAt: null },
      extra: 0,
      left: 0,
      rates: { cloudBrowserHour: 30 },
      canBuy: true,
      free: {
        weekly: 100,
        left: 100,
        resetsAt: "2099-01-05T00:00:00.000Z",
        ...free,
      },
    });
    const show = async (free) => {
      await stubCommand(app, "get_credits", balance(free));
      await app.invoke("plugin:event|emit", {
        event: "credits-changed",
        payload: null,
      });
    };
    for (const [command, reply] of [
      ["list_agent_chats", []],
      ["list_agent_batches", []],
      ["list_agent_routines", []],
      [
        "get_agent_chat_sync",
        {
          locked: false,
          code: null,
          usedUp: false,
          replaced: false,
          unsigned: false,
        },
      ],
      ["watch_agent_chats", null],
    ])
      await stubCommand(app, command, reply);
    await stubCommand(
      app,
      "get_credits",
      balance({ state: "available", resetsAt: null }),
    );
    await signInWithAgent(app, agentUser(true));
    const card = (state) =>
      app.waitFor(
        () =>
          app.execute(
            `return document.querySelector('[data-slot="free-credits"]')?.dataset.state === arguments[0];`,
            [state],
          ),
        { description: `the free credits ${state}` },
      );
    const meter = (text, terms) =>
      app.waitFor(
        () =>
          app.execute(
            `return !document.querySelector('[data-slot="free-credits"]') &&
               document.querySelector('[data-slot="credits-meter"]')?.innerText.includes(arguments[0]) &&
               Boolean(document.querySelector('[data-slot="free-credits-terms"]')) === arguments[1];`,
            [text, terms],
          ),
        { description: `the sidebar says "${text}"` },
      );
    await meter(en.credits.free.ready_other.replace("{{n}}", "100"), true);
    await captureBothThemes(app, "free-credits-ready");
    await show({ state: "active", left: 87 });
    const week = en.credits.free.left_other.replace("{{n}}", "87");
    await meter(week.slice(0, week.indexOf("{{day}}")), false);
    await captureSettled(app, "free-credits-active");
    await show({ state: "other_account", left: 0 });
    await card("other_account");
    // A state from a newer cloud shows as none left, never as an error.
    await show({ state: "something_new", left: 0 });
    await card("off");

    // The account page has them as a balance, with the terms until the first use.
    await show({ state: "available", resetsAt: null });
    await app.clickSelector(`[aria-label="${en.rail.account}"]`);
    const accountSays = (text, terms) =>
      app.waitFor(
        () =>
          app.execute(
            `const page = document.querySelector('[data-slot="account-credits"]');
             return page?.querySelector('[data-slot="credits-week"]')?.innerText.includes(arguments[0]) &&
               Boolean(page.querySelector('[data-slot="free-credits-terms"]')) === arguments[1];`,
            [text, terms],
          ),
        { description: `the account page says "${text}"` },
      );
    await accountSays(en.credits.free.starts, true);
    await captureBothThemes(app, "free-credits-account");
    await show({ state: "active", left: 87 });
    await accountSays("87", false);
    await restoreStubs(app);
  });
});

test("sync that costs something says so first, for one profile and for many", async () => {
  await withApp("ui-cloud-start", async (app) => {
    for (const name of ["Shop one", "Shop two", "Shop three"])
      await createUiProfile(app, name);
    const quote = {
      credits: 10,
      new: 2,
      free: 1,
      left: 1240,
      enough: true,
      blocked: null,
    };
    await stubCommand(app, "get_cloud_profiles", {
      price: { start: 5, storageGbMonth: 2, restartDays: 30 },
      profiles: { count: 1, bytes: 1000 },
      storage: { creditsThisMonth: 0, creditsAMonth: 0, open: 0 },
      canStart: true,
      blocked: null,
      measuredAt: null,
    });
    await stubCommand(app, "quote_cloud_profiles", quote);
    await stubCommand(app, "start_cloud_profiles", {
      started: 2,
      credits: 10,
      left: 1230,
    });
    await stubCommand(app, "set_profile_sync_mode", null);
    const user = agentUser(true);
    user.user.entitlements.cloudBackup = true;
    user.user.entitlements.active = true;
    await signInWithAgent(app, user);
    // A plan that starts here is welcomed once.
    await app.waitForText(en.paidWelcome.later);
    await app.clickText(en.paidWelcome.later);
    await app.waitFor(
      () =>
        app.execute(
          `return !document.querySelector('[data-slot="dialog-overlay"]');`,
        ),
      { description: "the welcome closed" },
    );

    const DIALOG = '[data-slot="cloud-start"]';
    const closed = () =>
      app.waitFor(
        () =>
          app.execute("return !document.querySelector(arguments[0]);", [
            DIALOG,
          ]),
        { description: "the price dialog closed" },
      );
    const enableAll = async () => {
      if (
        !(await app.execute(
          `return Boolean(document.querySelector('[data-slot="table-action-bar"]'));`,
        ))
      )
        await app.clickSelector(
          '[data-table-id="profiles"] thead [role="checkbox"]',
        );
      await app.clickText(en.tables.moreActions);
      await app.waitForText(en.profiles.actionBar.enableSync);
      await app.clickText(en.profiles.actionBar.enableSync);
      await waitForElement(app, DIALOG);
    };
    await enableAll();
    const words = () =>
      app.execute("return document.querySelector(arguments[0]).innerText;", [
        DIALOG,
      ]);
    assert.match(await words(), /3 profiles/);
    assert.match(await words(), /10 credits/);
    assert.match(await words(), /1,240/);
    await captureBothThemes(app, "cloud-start");

    // No is no: nothing is paid and no sync goes on.
    await app.clickSelector(`${DIALOG} button[type="button"]`);
    await closed();
    assert.equal(await agentCallCount(app, "start_cloud_profiles"), 0);
    assert.equal(await agentCallCount(app, "set_profile_sync_mode"), 0);

    await enableAll();
    await app.clickSelector('[data-slot="cloud-start-confirm"]');
    await closed();
    await app.waitFor(
      async () => (await agentCallCount(app, "set_profile_sync_mode")) === 3,
      { description: "sync on for each profile" },
    );
    assert.equal(
      await agentCallCount(app, "start_cloud_profiles"),
      1,
      "one payment for all of them",
    );

    // Too few credits: the way to more, and no way to start.
    await stubCommand(app, "quote_cloud_profiles", {
      ...quote,
      left: 5,
      enough: false,
      blocked: "NO_CREDITS",
    });
    await enableAll();
    await waitForElement(app, `${DIALOG}[data-blocked="NO_CREDITS"]`);
    await waitForElement(app, `${DIALOG} [data-slot="buy-credits"]`);
    assert.ok(
      await app.execute(
        `return !document.querySelector('[data-slot="cloud-start-confirm"]');`,
      ),
    );
    await captureBothThemes(app, "cloud-start-no-credits");
    await dismissSurface(app);
    await closed();

    // Without a price, as on a server of one's own, nothing asks.
    await stubCommand(app, "quote_cloud_profiles", null);
    const before = await agentCallCount(app, "set_profile_sync_mode");
    await app.clickText(en.tables.moreActions);
    await app.waitForText(en.profiles.actionBar.enableSync);
    await app.clickText(en.profiles.actionBar.enableSync);
    await app.waitFor(
      async () =>
        (await agentCallCount(app, "set_profile_sync_mode")) === before + 3,
      { description: "sync on without a question" },
    );
    await restoreStubs(app);
  });
});

test("a switch to end-to-end encryption says first that open restore points go", async () => {
  await withApp("ui-cloud-encrypt", async (app) => {
    const created = await createUiProfile(app, "Made Private");
    await stubCommand(app, "list_browser_profiles", [
      { ...created, sync_mode: "Regular" },
    ]);
    const point = (id, open) => ({
      id,
      createdAt: "2026-12-01T10:00:00.000Z",
      kind: "manual",
      files: 27,
      bytes: 41_000_000,
      open,
    });
    await stubCommand(app, "list_restore_points", [
      point("before", true),
      point("after", false),
    ]);
    await stubCommand(app, "check_has_e2e_password", true);
    await stubCommand(app, "set_profile_sync_mode", null);
    await app.invoke("plugin:event|emit", {
      event: "profiles-changed",
      payload: null,
    });
    await app.clickSelector(
      `[data-slot="profile-inspect-trigger"][data-profile-id="${created.id}"]`,
    );
    await app.clickSelector(
      '[data-slot="profile-info-section"][data-section="data"]',
    );
    await app.waitForText(en.restorePoints.open);
    assert.equal(
      await app.execute(
        "return document.querySelectorAll('[data-slot=\"restore-point-open\"]').length;",
      ),
      1,
    );
    const mode = `[role="combobox"][aria-label="${en.profileInfo.fields.syncMode}"]`;
    const DIALOG = '[data-slot="cloud-encrypt"]';
    for (const [button, calls] of [
      [`${DIALOG} button`, 0],
      ['[data-slot="cloud-encrypt-confirm"]', 1],
    ]) {
      await pressSelectOption(app, mode, en.sync.mode.encrypted);
      await app.waitForText(en.sync.encrypt.description);
      if (calls === 0) await captureBothThemes(app, "cloud-encrypt");
      await app.clickSelector(button);
      await app.waitFor(
        async () =>
          (await agentCallCount(app, "set_profile_sync_mode")) === calls &&
          (await app.execute("return !document.querySelector(arguments[0]);", [
            DIALOG,
          ])),
        { description: `${calls} changes of the sync mode` },
      );
    }
    await app.invoke("plugin:event|emit", {
      event: "restore-points-open",
      payload: { profile_id: created.id, profile_name: "Made Private" },
    });
    const found = en.restorePoints.openFound.replace(
      "{{name}}",
      "Made Private",
    );
    await app.waitForText(found);
    await captureBothThemes(app, "restore-points-open");
    await stubCommand(app, "delete_restore_point", null);
    await app.clickText(en.restorePoints.openDelete);
    await app.waitForText(en.restorePoints.openDeleted);
    assert.equal(
      await agentCallCount(app, "delete_restore_point"),
      1,
      "only the open one goes",
    );
  });
});

test("sync off says first that the cloud copy and its restore points go", async () => {
  await withApp("ui-cloud-stop", async (app) => {
    const created = await createUiProfile(app, "Kept Here");
    await stubCommand(app, "list_browser_profiles", [
      { ...created, sync_mode: "Regular" },
    ]);
    await stubCommand(app, "list_restore_points", []);
    // Only Donut cloud has a known time for its last copies.
    const source = (active) =>
      stubCommand(app, "get_sync_source", {
        active,
        account_server: null,
        self_hosted_server: null,
      });
    await stubCommand(app, "set_profile_sync_mode", null);
    await app.invoke("plugin:event|emit", {
      event: "profiles-changed",
      payload: null,
    });
    await app.clickSelector(
      `[data-slot="profile-inspect-trigger"][data-profile-id="${created.id}"]`,
    );
    await app.clickSelector(
      '[data-slot="profile-info-section"][data-section="data"]',
    );
    const mode = `[role="combobox"][aria-label="${en.profileInfo.fields.syncMode}"]`;
    const DIALOG = '[data-slot="cloud-stop"]';
    const choices = [
      [`${DIALOG} button`, 0, "cloud"],
      ['[data-slot="cloud-stop-confirm"]', 1, "self_hosted"],
    ];
    const saysLastCopies = () => app.visibleTextIncludes(en.sync.lastCopies);
    for (const [button, calls, active] of choices) {
      await source(active);
      await pressSelectOption(app, mode, en.sync.mode.disabled);
      await app.waitForText(en.sync.stop.description);
      if (active === "cloud") await app.waitForText(en.sync.lastCopies);
      else assert.equal(await saysLastCopies(), false, active);
      if (calls === 0) await captureBothThemes(app, "cloud-stop");
      await app.clickSelector(button);
      await app.waitFor(
        () =>
          app.execute("return !document.querySelector(arguments[0]);", [
            DIALOG,
          ]),
        { description: "the question closed" },
      );
      await app.waitFor(
        async () =>
          (await agentCallCount(app, "set_profile_sync_mode")) === calls,
        { description: `${calls} changes of the sync mode` },
      );
    }
    await dismissSurface(app);

    // The trash says it for a profile that synced, and the setting too.
    const now = Math.floor(Date.now() / 1000);
    const trashed = (id, sync_enabled) => ({
      id,
      name: id,
      browser: "wayfern",
      version: TEST_BROWSER_VERSION,
      deleted_at: now,
      expires_at: now + 86_400,
      size_bytes: 1000,
      group_id: null,
      password_protected: false,
      sync_enabled,
    });
    await source("cloud");
    await stubCommand(app, "list_trashed_profiles", [
      trashed("was-synced", true),
      trashed("was-local", false),
    ]);
    const modifier =
      process.platform === "darwin" ? { meta: true } : { ctrl: true };
    await app.pressShortcut({ ...modifier, shift: true, key: "t" });
    for (const [id, said] of [
      ["was-local", false],
      ["was-synced", true],
    ]) {
      await app.clickSelector(
        `[data-table-row="profile:${id}"] [data-slot="trash-delete-forever"]`,
      );
      await app.waitForText(en.trash.confirmDeleteForeverTitle);
      if (said) await app.waitForText(en.sync.lastCopies);
      else {
        await new Promise((resolve) => setTimeout(resolve, 500));
        assert.equal(await saysLastCopies(), false, id);
      }
      await app.pressShortcut({ key: "Escape" });
      await app.waitFor(
        async () =>
          !(await app.visibleTextIncludes(en.trash.confirmDeleteForeverTitle)),
        { description: "the question closed" },
      );
    }
    await app.clickSelector(`[aria-label="${en.rail.settings}"]`);
    await app.waitForText(en.settings.trashRetentionDescription);
    await app.waitForText(en.sync.lastCopies);
    await restoreStubs(app);
  });
});

test("the account page shows the credits, their use by day and kind, and hours for an older cloud", async () => {
  await withApp("ui-account-credits", async (app) => {
    const days = Array.from({ length: 90 }, (_, index) => ({
      date: new Date(Date.UTC(2026, 8, 1 + index)).toISOString().slice(0, 10),
      agent: 40,
      cloudBrowser: index % 2 ? 60 : 0,
      cookieBot: 10,
      recipes: 0,
      profileStarts: index === 89 ? 50 : 0,
      storage: 1,
    }));
    const balance = {
      plan: "pro",
      unlimited: false,
      monthly: {
        granted: 12000,
        used: 2000,
        left: 10000,
        resetsAt: "2099-01-01T00:00:00.000Z",
      },
      extra: 2500,
      left: 12500,
      rates: { cloudBrowserHour: 30 },
      canBuy: true,
      autoTopUp: {
        enabled: true,
        below: 500,
        pack: "credits_2500",
        problem: null,
      },
    };
    await stubCommand(app, "get_credits", balance);
    await stubCommand(app, "get_credit_usage", {
      days,
      totals: {
        agent: 3600,
        cloudBrowser: 2700,
        cookieBot: 900,
        recipes: 0,
        profileStarts: 50,
        storage: 90,
      },
      members: null,
    });
    await stubCommand(app, "get_credit_history", {
      items: [
        {
          id: "1",
          at: "2026-11-29T10:00:00.000Z",
          kind: "purchase",
          credits: 2500,
          label: "auto",
        },
        {
          id: "2",
          at: "2026-11-29T09:00:00.000Z",
          kind: "profileStarts",
          credits: -50,
          label: "10",
        },
        {
          id: "3",
          at: "2026-11-29T08:00:00.000Z",
          kind: "storage",
          credits: -1,
          label: "2.1",
        },
      ],
      next: null,
    });
    await stubCommand(app, "get_cloud_profiles", {
      price: { start: 5, storageGbMonth: 2, restartDays: 30 },
      profiles: { count: 10, bytes: 2_100_000_000 },
      storage: { creditsThisMonth: 4, creditsAMonth: 6, open: 40 },
      canStart: true,
      blocked: null,
      measuredAt: "2026-11-29T03:10:00.000Z",
    });
    await stubCommand(app, "plugin:opener|open_url", null);
    await signInWithAgent(app, agentUser(true));
    await app.clickSelector(`[aria-label="${en.rail.account}"]`);
    const text = (selector) =>
      app.execute(
        "return document.querySelector(arguments[0])?.innerText ?? null;",
        [selector],
      );
    const rank = () =>
      app.execute(
        `return [...document.querySelectorAll('[data-slot="credit-usage"] [data-slot="ranked-bar"]')]
           .sort((a, b) => a.dataset.rank - b.dataset.rank)
           .map((row) => [row.dataset.id, Number(row.dataset.value)]);`,
      );
    await app.waitFor(
      async () =>
        (await text('[data-slot="account-credits"]'))?.includes("12,500"),
      { description: "the number of the balance" },
    );
    assert.equal(
      await app.execute(
        `return document.querySelectorAll('[data-slot="credit-stack"] canvas').length;`,
      ),
      1,
    );
    assert.match(await text('[data-slot="credits-monthly"]'), /10,000/);
    assert.match(await text('[data-slot="credits-extra"]'), /2,500/);
    assert.match(await text('[data-slot="auto-top-up"]'), /2,500.*500/);
    assert.match(
      await text('[data-slot="credit-history"]'),
      new RegExp(en.credits.topUp.name),
    );
    await app.waitFor(async () => (await rank()).length === 5, {
      description: "usage by kind",
    });
    assert.deepEqual(await rank(), [
      ["agent", 1200],
      ["cloudBrowser", 900],
      ["cookieBot", 300],
      ["cloudProfiles", 80],
      ["recipes", 0],
    ]);
    // A start and its storage are one kind, each with what it was for.
    const history = await text('[data-slot="credit-history"]');
    assert.match(history, /Cloud profiles\s+10 profiles/);
    assert.match(history, /Cloud profiles\s+2\.1 GB/);
    const stored = await text('[data-slot="cloud-storage"]');
    assert.match(stored, /10 profiles/);
    assert.match(stored, /2\.1 GB/);
    assert.match(stored, /6 credits a month/);
    assert.match(await text('[data-slot="cloud-storage-open"]'), /^40 credits/);
    await captureBothThemes(app, "account-credits");

    // A shorter range counts again; a kind switched off goes last.
    await app.clickSelector('[data-slot="credit-range"] [data-value="7"]');
    await app.waitFor(async () => (await rank())[0][1] === 280, {
      description: "seven days",
    });
    await app.clickSelector(
      '[data-slot="credit-usage"] [data-id="agent"] button',
    );
    await app.waitFor(async () => (await rank())[0][0] === "cloudBrowser", {
      description: "the agent switched off",
    });

    // The arrow keys read one day after the other.
    await app.execute(
      `const chart = document.querySelector('[data-slot="credit-columns"]');
       chart.focus();
       for (const key of ["End", "ArrowLeft"])
         chart.dispatchEvent(new KeyboardEvent("keydown", { key, bubbles: true }));`,
    );
    await app.waitFor(
      async () => (await text('[data-slot="credit-day"]'))?.includes("Nov 28"),
      { description: "the day before the last" },
    );

    await app.clickSelector(
      '[data-slot="account-credits"] [data-slot="buy-credits"]',
    );
    await app.waitFor(
      async () => (await agentCallCount(app, "plugin:opener|open_url")) === 1,
      { description: "the purchase on the website" },
    );
    await dismissSurface(app);

    // A cloud without credits: the page shows hours, as it did.
    await stubCommand(app, "get_credits", null);
    await stubCommand(app, "get_remote_hours_quota", {
      granted_hours: 40,
      remaining_hours: 32.5,
      used_hours: 7.5,
      seats: 1,
      per_seat_hours: 40,
      members: [],
    });
    const paid = agentUser(true);
    paid.user.plan = "pro";
    paid.user.subscriptionStatus = "active";
    paid.user.entitlements = {
      ...paid.user.entitlements,
      active: true,
      browserAutomation: true,
      cookieBot: true,
    };
    await signInWithAgent(app, paid);
    await app.waitFor(
      () =>
        app.execute(
          `return Boolean(document.querySelector('[role="dialog"]'));`,
        ),
      { description: "the paid welcome" },
    );
    await dismissSurface(app);
    await app.clickSelector(`[aria-label="${en.rail.account}"]`);
    await app.waitFor(
      async () =>
        (await text('[data-slot="account-remote-hours"]'))?.includes("32.5"),
      { description: "the hours of an older cloud" },
    );
    assert.equal(await text('[data-slot="account-credits"]'), null);
  });
});

/** Watches the rings from now on: how much of the picture they cover, and the picture. */
async function watchRings(app) {
  await app.execute(`
    window.__rings = [];
    clearInterval(window.__ringsTimer);
    const small = document.createElement("canvas");
    const pen = small.getContext("2d", { willReadFrequently: true });
    window.__ringsTimer = setInterval(() => {
      const canvas = document.querySelector('[data-slot="credit-stack"] canvas');
      if (!canvas?.width || window.__rings.length > 200) return;
      small.width = 240;
      small.height = Math.round((240 * canvas.height) / canvas.width);
      pen.drawImage(canvas, 0, 0, small.width, small.height);
      const { data } = pen.getImageData(0, 0, small.width, small.height);
      let covered = 0;
      for (let i = 3; i < data.length; i += 4) if (data[i] > 200) covered += 1;
      window.__rings.push({ covered, image: canvas.toDataURL("image/png") });
    }, 50);`);
}

/** Waits until the rings stand still, and answers each new amount of picture in its order. */
async function ringsAfter(app, name, moved) {
  await app.waitFor(
    () =>
      app.execute(
        `const all = window.__rings.map((one) => one.covered);
         const last = all.slice(-12);
         return last.length === 12 && new Set(last).size === 1 && last[0] > 0 &&
           (!arguments[0] || new Set(all).size > 1);`,
        [moved],
      ),
    { description: `the rings stand: ${name}`, timeoutMs: 30_000 },
  );
  const seen = await app.execute(
    `clearInterval(window.__ringsTimer);
     return window.__rings.filter((one, i, all) => one.covered !== all[i - 1]?.covered);`,
  );
  const folder = path.join(app.root, "artifacts");
  await mkdir(folder, { recursive: true });
  for (const [part, frame] of [
    ["move", seen[Math.floor(seen.length / 2)]],
    ["end", seen.at(-1)],
  ])
    await writeFile(
      path.join(folder, `rings-${name}-${part}.png`),
      Buffer.from(frame.image.split(",")[1], "base64"),
    );
  return seen.map((one) => one.covered);
}

test("a gift of credits has its own heap and end, and is no purchase", async () => {
  await withApp("ui-credit-gift", async (app) => {
    const endsAt = "2098-12-31T10:00:00.000Z";
    const balance = (gift, extra) => ({
      plan: "pro",
      unlimited: false,
      monthly: {
        granted: 12000,
        used: 2000,
        left: 10000,
        resetsAt: "2099-01-01T00:00:00.000Z",
      },
      extra,
      gift: gift && { left: gift, endsAt },
      left: 10000 + extra,
      rates: { cloudBrowserHour: 30 },
      canBuy: true,
      autoTopUp: null,
    });
    const show = async (gift, extra) => {
      await stubCommand(app, "get_credits", balance(gift, extra));
      await app.invoke("plugin:event|emit", {
        event: "credits-changed",
        payload: null,
      });
    };
    const lines = (count) =>
      app.waitFor(
        async () => {
          const found = await app.execute(
            `return [...document.querySelectorAll('[data-slot="account-credits"] dl > div')].map((line) => [line.dataset.slot, line.innerText]);`,
          );
          return found.length === count && Object.fromEntries(found);
        },
        { description: `${count} parts of the balance` },
      );
    await stubCommand(app, "get_credits", balance(null, 2500));
    await signInWithAgent(app, agentUser(true));
    await app.clickSelector(`[aria-label="${en.rail.account}"]`);
    assert.match((await lines(2))["credits-extra"], /2,500/);

    await show(30000, 32500);
    const three = await lines(3);
    assert.deepEqual(Object.keys(three), [
      "credits-monthly",
      "credits-gift",
      "credits-extra",
    ]);
    const until = await app.execute(
      `return new Intl.DateTimeFormat("en", { month: "long", day: "numeric", year: "numeric" }).format(new Date(arguments[0]));`,
      [endsAt],
    );
    const gift = three["credits-gift"];
    assert.ok(gift.includes(en.credits.heaps.gift));
    assert.match(gift, /30,000/);
    assert.ok(gift.includes(en.credits.giftNote.replace("{{date}}", until)));
    assert.match(three["credits-extra"], /2,500/);
    assert.ok(three["credits-extra"].includes(en.credits.boughtNote));
    await captureBothThemes(app, "credit-gift");
    const added = en.credits.added_other.replace("{{n}}", "").trim();
    assert.ok(!(await toastTexts(app)).some((text) => text.includes(added)));

    // Only the gift is left of the two.
    await show(30000, 30000);
    assert.deepEqual(Object.keys(await lines(2)), [
      "credits-monthly",
      "credits-gift",
    ]);
  });
});

test("the credit rings fall onto their pegs and are eaten when credits are spent", async () => {
  await withApp("ui-credit-rings", async (app) => {
    const balance = (left) => ({
      plan: "pro",
      unlimited: false,
      monthly: {
        granted: 12000,
        used: 12000 - left,
        left,
        resetsAt: "2099-01-01T00:00:00.000Z",
      },
      extra: 2500,
      left: left + 2500,
      rates: { cloudBrowserHour: 30 },
      canBuy: true,
      autoTopUp: null,
    });
    await stubCommand(app, "get_credits", balance(10000));
    await watchRings(app);
    await signInWithAgent(app, agentUser(true));
    await app.clickSelector(`[aria-label="${en.rail.account}"]`);
    const fell = await ringsAfter(app, "fall", true);
    const full = fell.at(-1);
    assert.ok(fell.length > 3, `the rings came one after the other: ${fell}`);
    assert.ok(full > fell[0] * 1.5, `the pegs filled: ${fell}`);

    await stubCommand(app, "get_credits", balance(3000));
    await watchRings(app);
    await app.invoke("plugin:event|emit", {
      event: "credits-changed",
      payload: null,
    });
    const eaten = await ringsAfter(app, "eaten", true);
    assert.ok(eaten.length > 3, `the rings went bit by bit: ${eaten}`);
    assert.ok(eaten.at(-1) < full * 0.9, `fewer rings stand: ${eaten}`);
  });
});

function agentUser(agent) {
  return {
    logged_in_at: new Date().toISOString(),
    user: {
      id: "ui-agent",
      email: "agent@example.test",
      plan: "free",
      planPeriod: null,
      subscriptionStatus: "inactive",
      profileLimit: 3,
      cloudProfilesUsed: 0,
      proxyBandwidthLimitMb: 0,
      proxyBandwidthUsedMb: 0,
      proxyBandwidthExtraMb: 0,
      isPrimaryDevice: true,
      entitlements: {
        active: false,
        browserAutomation: false,
        crossOsFingerprints: false,
        cloudBackup: false,
        teamCollaboration: false,
        profileLimit: 3,
        requestsPerHour: 0,
        ...(agent ? { agent: true } : {}),
      },
    },
  };
}

async function signInWithAgent(app, cloudUser) {
  await stubCommand(app, "cloud_get_user", cloudUser);
  await app.invoke("plugin:event|emit", {
    event: "cloud-auth-changed",
    payload: null,
  });
}

async function agentCallCount(app, command) {
  return app.execute(
    "return (window.__donutStubbedCalls ?? []).filter((c) => c.command === arguments[0]).length;",
    [command],
  );
}

test("without the agent entitlement nothing new renders and nothing is asked", async () => {
  await withApp("ui-agent-off", async (app) => {
    for (const name of ["Off One", "Off Two"]) {
      await createUiProfile(app, name);
    }
    // Tripwires: any agent call while the flag is off is a failure.
    for (const command of [
      "get_agent_credits",
      "list_agent_batches",
      "list_agent_routines",
      "list_agent_chats",
    ]) {
      await stubCommand(app, command, null);
    }
    await signInWithAgent(app, agentUser(false));
    await app.waitForText("Off Two");
    await app.clickSelector(`[aria-label="${en.common.aria.selectAll}"]`);
    await app.waitFor(
      () =>
        app.execute(
          `return Boolean(document.querySelector('[data-bulk-action="run"]'));`,
        ),
      { description: "the action bar" },
    );
    assert.equal(
      await app.execute(
        `return Boolean(document.querySelector('[data-bulk-action="agent-task"]'));`,
      ),
      false,
      "no Run task action without the agent",
    );
    await dismissSurface(app);
    await app.clickSelector(`[aria-label="${en.rail.agent}"]`);
    // A free account has no remote control: one plan state.
    await app.waitFor(
      () =>
        app.execute(
          `return Boolean(document.querySelector('[data-testid="agent-setup-plan"]'));`,
        ),
      { description: "the agent page" },
    );
    await new Promise((resolve) => setTimeout(resolve, 500));
    const shown = await app.execute(`return {
      tabs: [...document.querySelectorAll('[data-testid^="agent-tab-"]')].map((n) => n.dataset.testid),
      credits: Boolean(document.querySelector('[data-slot="credits-meter"]')),
      tasks: Boolean(document.querySelector('[data-slot="agent-tasks"]')),
      chat: Boolean(document.querySelector('[data-slot="agent-chat"]')),
      text: document.body.innerText,
    };`);
    assert.deepEqual(shown.tabs, []);
    assert.equal(shown.credits, false);
    assert.equal(shown.tasks, false);
    assert.equal(shown.chat, false);
    for (const text of [
      en.agent.work.newTask,
      en.agent.chat.placeholderStart,
      en.agent.chat.saveRoutine,
    ]) {
      assert.ok(!shown.text.includes(text), `"${text}" must not render`);
    }
    for (const command of [
      "get_agent_credits",
      "list_agent_batches",
      "list_agent_routines",
      "list_agent_chats",
    ]) {
      assert.equal(await agentCallCount(app, command), 0, `${command} called`);
    }
  });
});

test("with the agent and a Wayfern without the engine, a send says so in a toast and keeps the words", async () => {
  await withApp("ui-agent-no-engine", async (app) => {
    await createUiProfile(app, "Atlas");
    for (const [command, reply] of [
      ["list_agent_chats", []],
      ["list_agent_batches", []],
      ["list_agent_routines", []],
      ["get_agent_credits", null],
      [
        "get_agent_chat_sync",
        {
          locked: false,
          code: null,
          usedUp: false,
          replaced: false,
          unsigned: false,
        },
      ],
      ["watch_agent_chats", null],
      [
        "create_agent_chat",
        { __error: JSON.stringify({ code: "AGENT_UNSUPPORTED" }) },
      ],
    ]) {
      await stubCommand(app, command, reply);
    }
    await signInWithAgent(app, agentUser(true));
    await app.waitForText("Atlas");
    await app.clickSelector(`[aria-label="${en.rail.agent}"]`);
    await app.waitFor(
      () =>
        app.execute(
          `return Boolean(document.querySelector('[data-slot="chat-empty"]')) &&
             document.querySelectorAll('[data-slot="ask-suggestion"]').length === 3;`,
        ),
      { description: "a new task with three suggestions" },
    );

    // A suggestion fills the box with a whole task and its result columns,
    // and steps aside once the box has words.
    await app.clickSelector('[data-suggestion="orders"]');
    await app.waitFor(
      () =>
        app.execute(
          `return document.querySelector('[data-slot="chat-input"]').value === arguments[0] &&
             document.querySelector('[data-slot="agent-columns"]').innerText.includes(arguments[1]) &&
             !document.querySelector('[data-slot="ask-suggestion"]');`,
          [
            en.agent.work.suggestions.orders.prompt,
            en.agent.work.columns.problems,
          ],
        ),
      { description: "the suggestion in the box" },
    );
    await app.fillSelector('[data-slot="chat-input"]', "");
    await app.waitFor(
      () =>
        app.execute(
          `return document.querySelectorAll('[data-slot="ask-suggestion"]').length === 3;`,
        ),
      { description: "the suggestions back" },
    );

    // No profile, no task: the button waits and says why.
    const filled = "Check the notices of this account";
    await app.fillSelector('[data-slot="chat-input"]', filled);
    await app.clickSelector('[data-slot="ask-profile"]');
    await app.waitFor(
      () =>
        app.execute(
          `return document.querySelector('[data-slot="ask-reason"]')?.innerText.trim() === arguments[0] &&
             document.querySelector('[data-slot="chat-send"]').disabled;`,
          [en.agent.work.pickOne],
        ),
      { description: "the reason beside the button" },
    );
    await app.clickSelector('[data-slot="ask-profile"]');
    await app.clickSelector('[data-slot="chat-send"]');
    await app.waitFor(
      async () =>
        (await toastTexts(app)).some((text) =>
          text.includes(en.backendErrors.agentUnsupported),
        ),
      { description: "the agentUnsupported toast" },
    );
    assert.equal(
      await app.execute(
        `return document.querySelector('[data-slot="chat-input"]').value;`,
      ),
      filled,
      "the words stay in the box",
    );
    assert.equal(await agentCallCount(app, "create_agent_chat"), 1);
    assert.equal(
      await app.execute(
        `return document.querySelector('[data-slot="chat-conversation"]').dataset.chatId ?? null;`,
      ),
      null,
      "no chat opens",
    );
  });
});

/** The new-task page of the agent, with the mocked engine behind it. */
async function openAgentHome(app, user) {
  await createUiProfile(app, "Atlas");
  await signInWithAgent(app, user);
  await app.waitForText("Atlas");
  await app.clickSelector(`[aria-label="${en.rail.agent}"]`);
  await app.waitFor(
    () =>
      app.execute(
        `return Boolean(document.querySelector('[data-slot="agent-templates-all"]'));`,
      ),
    { description: "the way to all templates" },
  );
}

/** A key as the page gets it from the keyboard. */
const pressIn = (app, key) =>
  app.execute(
    `document.activeElement.dispatchEvent(
       new KeyboardEvent("keydown", { key: arguments[0], bubbles: true, cancelable: true }),
     );`,
    [key],
  );

const slotShown = (app, slot, description = slot) =>
  app.waitFor(
    () =>
      app.execute(
        `const element = document.querySelector('[data-slot="' + arguments[0] + '"]');
         return Boolean(element) && element.getClientRects().length > 0;`,
        [slot],
      ),
    { description },
  );

const composerState = (app) =>
  app.execute(
    `return {
       text: document.querySelector('[data-slot="chat-input"]')?.value ?? null,
       repeat: document.querySelector('[data-slot="agent-repeat"]')?.dataset.repeat ?? null,
     };`,
  );

test("the template gallery searches, filters, shows a template filled in, and a pick fills the box", async () => {
  await withApp(
    "ui-agent-templates",
    async (app) => {
      await openAgentHome(app, scheduledAgentUser());
      const cards = () =>
        app.execute(
          `return [...document.querySelectorAll('[data-slot="agent-templates"] [data-slot="agent-template"]')]
           .map((card) => ({ id: card.dataset.template, category: card.dataset.category }));`,
        );
      const focused = () =>
        app.execute(
          `return document.activeElement?.dataset.template ?? document.activeElement?.dataset.slot ?? null;`,
        );

      await app.clickSelector('[data-slot="agent-templates-all"]');
      await app.waitFor(
        async () =>
          new Set((await cards()).map((card) => card.id)).size ===
          AGENT_TEMPLATES.length,
        { description: "every template in the gallery" },
      );
      assert.equal(await focused(), "agent-templates-search");
      assert.deepEqual(
        await app.execute(
          `return [...new Set([...document.querySelectorAll('[data-slot="agent-template-asks"]')]
             .map((mark) => mark.closest('[data-slot="agent-template"]').dataset.template))].sort();`,
        ),
        AGENT_TEMPLATES.filter((template) => template.asksFirst)
          .map((template) => template.id)
          .sort(),
        "the hand marks each template that asks first",
      );
      await captureBothThemes(app, "agent-templates-gallery");

      // Only the tasks that run in each profile.
      await app.clickSelector('[data-slot="agent-templates-each"]');
      const each = AGENT_TEMPLATES.filter(
        (template) => template.scope === "each",
      ).length;
      await app.waitFor(
        async () =>
          new Set((await cards()).map((card) => card.id)).size === each,
        {
          description: "the templates that run in each profile",
        },
      );
      await app.clickSelector('[data-slot="agent-templates-each"]');

      // By site, and by what comes out.
      for (const [words, id] of [
        ["etsy", "etsyCompetitorAnalysis"],
        ["returns reason", "returnRequests"],
      ]) {
        await app.fillSelector('[data-slot="agent-templates-search"]', words);
        await app.waitFor(
          async () => {
            const ids = (await cards()).map((card) => card.id);
            return (
              ids.length < AGENT_TEMPLATES.length &&
              ids.slice(0, 5).includes(id)
            );
          },
          { description: `${id} among the first for "${words}"` },
        );
      }
      await app.fillSelector('[data-slot="agent-templates-search"]', "zzqx");
      await slotShown(app, "agent-templates-empty", "only the nearest ones");
      await captureSettled(app, "agent-templates-empty");

      // The preview fills the prompt while the person types.
      const { stillSignedIn } = templateTexts;
      await app.fillSelector(
        '[data-slot="agent-templates-search"]',
        stillSignedIn.title,
      );
      await app.waitFor(
        async () => (await cards())[0]?.id === "stillSignedIn",
        { description: "the title match first" },
      );
      await pressIn(app, "ArrowDown");
      assert.equal(await focused(), "stillSignedIn", "an arrow leaves the box");
      await app.clickSelector('[data-template="stillSignedIn"]');
      await slotShown(app, "agent-template-preview");
      const [key] = Object.keys(stillSignedIn.fields);
      const prompt = () =>
        app.execute(
          `return document.querySelector('[data-slot="agent-template-prompt"]').textContent;`,
        );
      const promptWith = (value) =>
        stillSignedIn.prompt.replaceAll(`{{${key}}}`, value);
      assert.equal(
        await prompt(),
        promptWith(`[${stillSignedIn.fields[key].label}]`),
        "an empty field shows as a blank",
      );
      await slotShown(app, "agent-template-sample");
      await captureBothThemes(app, "agent-templates-preview");

      // Escape goes back to the same card.
      await pressIn(app, "Escape");
      await app.waitFor(async () => (await focused()) === "stillSignedIn", {
        description: "the card has the focus again",
      });
      await app.clickSelector('[data-template="stillSignedIn"]');
      await slotShown(app, "agent-template-preview");
      await app.fillSelector(
        '[data-slot="agent-template-field"]',
        "shop.example",
      );
      await app.waitFor(
        async () => (await prompt()) === promptWith("shop.example"),
        { description: "the value in the prompt" },
      );
      await app.clickSelector('[data-slot="agent-template-use"]');
      await app.waitFor(
        async () =>
          (await composerState(app)).text === promptWith("shop.example"),
        { description: "the filled task in the box" },
      );
      assert.equal(
        (await composerState(app)).repeat,
        "daily",
        "with its schedule",
      );
      assert.deepEqual(
        await app.invoke("list_agent_batches"),
        [],
        "nothing starts by itself",
      );
    },
    {
      settings: { paid_welcome_seen_for: ["ui-agent"] },
      extraEnv: { DONUT_E2E_AGENT_ENGINE: "mock" },
    },
  );
});

test("a person writes a template, shares it with the team, and deletes it", async () => {
  await withApp(
    "ui-agent-own-templates",
    async (app) => {
      await openAgentHome(app, agentUser(true));
      await app.clickSelector('[data-slot="agent-templates-all"]');
      await slotShown(app, "agent-template-new");
      await app.clickSelector('[data-slot="agent-template-new"]');
      await app.fillSelector('[data-slot="agent-template-name"]', "Stock look");
      await app.fillSelector(
        '[data-slot="agent-template-text"]',
        "Open [Shop page] and tell me what is sold out.",
      );
      await slotShown(
        app,
        "agent-template-field-type",
        "the blank became a field",
      );
      await captureSettled(app, "agent-templates-editor");
      await app.clickSelector('[data-slot="agent-template-save"]');
      const own = async () =>
        (await app.invoke("list_agent_templates")).templates;
      await app.waitFor(async () => (await own()).length === 1, {
        description: "the saved template",
      });
      const [saved] = await own();
      assert.equal(
        saved.prompt,
        "Open {{shopPage}} and tell me what is sold out.",
      );
      assert.equal(saved.shared, false);
      const card = (id) =>
        `[data-slot="agent-template"][data-template="${id}"]`;
      const cardOf = () =>
        app.execute(
          `return [...document.querySelectorAll('[data-slot="agent-template"]')]
             .find((card) => card.textContent.includes("Stock look"))?.dataset.template ?? null;`,
        );
      const shown = await app.waitFor(cardOf, {
        description: "its card under Yours",
      });
      await app.clickSelector(card(shown));
      await slotShown(app, "agent-template-share");
      await app.clickSelector('[data-slot="agent-template-share"]');
      await app.waitFor(async () => (await own())[0]?.shared === true, {
        description: "the team has it",
      });
      assert.equal((await own()).length, 1, "it moved, no copy stays here");

      // The shared one has an id of the cloud, so the list comes back.
      const team = await app.waitFor(
        async () => {
          const id = await cardOf();
          return id && id !== shown ? id : null;
        },
        { description: "the shared card" },
      );
      await app.execute(`document.querySelector(arguments[0]).click();`, [
        card(team),
      ]);
      await slotShown(app, "agent-template-delete");
      await app.clickSelector('[data-slot="agent-template-delete"]');
      await app.waitForText(en.agent.templates.deleteShared);
      await app.execute(
        `[...document.querySelectorAll('[role="dialog"] button, [role="alertdialog"] button')]
           .find((button) => button.textContent.trim() === arguments[0]).click();`,
        [en.common.buttons.delete],
      );
      await app.waitFor(async () => (await own()).length === 0, {
        description: "the template gone",
      });
    },
    { extraEnv: { DONUT_E2E_AGENT_ENGINE: "mock" } },
  );
});

test("a template link opens that template and starts nothing; an unknown one opens the list", async () => {
  await withApp(
    "ui-agent-template-link",
    async (app) => {
      await createUiProfile(app, "Atlas");
      await signInWithAgent(app, agentUser(true));
      await app.waitForText("Atlas");
      const link = async (slug) => {
        await stubCommand(app, "take_template_link", slug);
        await app.invoke("plugin:event|emit", {
          event: "agent-template-link",
          payload: null,
        });
      };
      await link("price-by-country");
      await slotShown(app, "agent-template-preview");
      assert.equal(
        await app.execute(
          `return document.querySelector('[data-slot="agent-template-preview"] h3, [data-slot="agent-template-preview"] h2')?.textContent ?? "";`,
        ),
        templateTexts[
          AGENT_TEMPLATES.find((item) => item.slug === "price-by-country").id
        ].title,
      );
      assert.deepEqual(await app.invoke("list_agent_batches"), []);
      assert.deepEqual(await app.invoke("list_agent_chats"), []);

      await link("not-a-template");
      await app.waitFor(
        async () =>
          (await toastTexts(app)).some((text) =>
            text.includes(en.agent.templates.linkUnknown),
          ),
        { description: "the toast about the unknown link" },
      );
      await slotShown(app, "agent-templates-search", "the list instead");
    },
    { extraEnv: { DONUT_E2E_AGENT_ENGINE: "mock" } },
  );
});

/** A screenshot once page and list motion has come to rest. */
async function captureSettled(app, label) {
  await new Promise((resolve) => setTimeout(resolve, 900));
  await app.capture(label);
}

/** The same screen in the dark and the light theme. */
async function captureBothThemes(app, label) {
  const mode = await app.execute(
    `return document.documentElement.classList.contains("light") ? "light" : "dark";`,
  );
  for (const theme of ["dark", "light"]) {
    await app.execute(
      `const root = document.documentElement;
       root.classList.remove("light", "dark");
       root.classList.add(arguments[0]);`,
      [theme],
    );
    await captureSettled(app, `${label}-${theme}`);
  }
  await app.execute(
    `const root = document.documentElement;
     root.classList.remove("light", "dark");
     root.classList.add(arguments[0]);`,
    [mode],
  );
}

/** An account with the agent and scheduled runs. */
function scheduledAgentUser() {
  const session = agentUser(true);
  Object.assign(session.user.entitlements, {
    active: true,
    scheduledAutomation: true,
  });
  return session;
}

/** Open the agent panel on a run or a routine from the sidebar. */
async function waitForElement(app, selector, timeoutMs = 20_000) {
  await app.waitFor(
    () =>
      app.execute("return Boolean(document.querySelector(arguments[0]));", [
        selector,
      ]),
    { description: selector, timeoutMs },
  );
}

async function openSidebarItem(app, selector) {
  // Tasks and routines share the list; the switch picks which one shows.
  if (selector.includes("agent-routine-item")) await showList(app, "routines");
  if (/agent-run-item|chat-list-item/.test(selector))
    await showList(app, "tasks");
  await app.waitFor(
    () =>
      app.execute(`return Boolean(document.querySelector(arguments[0]));`, [
        selector,
      ]),
    { description: selector },
  );
  await app.execute(`document.querySelector(arguments[0]).click();`, [
    selector,
  ]);
}

/** Turns the sidebar's list to the tasks or the routines. */
async function showList(app, list) {
  await app.execute(
    `const options = document.querySelectorAll('[data-slot="agent-list-switch"] [role="radio"]');
     options[arguments[0] === "routines" ? 1 : 0]?.click();`,
    [list],
  );
}

/** Opens a tab of the Agent settings page. */
async function openAgentSettings(app, tab) {
  await openSidebarItem(app, '[data-slot="agent-settings-open"]');
  await openSidebarItem(app, `[data-settings-tab="${tab}"]`);
}

/** What the open task shows: at work, or its result. */
const workState = (app) =>
  app.execute(
    `const watch = document.querySelector('[data-slot="agent-watch"]');
     const result = document.querySelector('[data-slot="agent-result-page"]');
     return {
       id: (watch ?? result)?.dataset.workId ?? null,
       finished: Boolean(result),
       windows: [...document.querySelectorAll('[data-slot="agent-window"]')].map((n) => n.dataset.status),
       rows: [...document.querySelectorAll('[data-slot="agent-result-row"]')].map((n) => n.dataset.status),
       answer: document.querySelector('[data-slot="agent-answer"]')?.innerText ?? null,
       progress: document.querySelector('[data-slot="work-progress"]')?.innerText ?? null,
     };`,
  );

const waitResult = (app, description = "the task's result") =>
  app.waitFor(async () => (await workState(app)).finished, {
    timeoutMs: 90_000,
    description,
  });

/** The open template's words go into the box. */
const pickOpenTemplate = (app) =>
  app.waitFor(
    () =>
      app.execute(
        `document.querySelector('[data-slot="agent-template-use"]')?.click();
         return Boolean(document.querySelector('[data-slot="chat-input"]'));`,
      ),
    { description: "the template in the box" },
  );

/** Says yes on every window that asks, until the task is over. */
const approveUntilDone = (app) =>
  app.waitFor(
    async () => {
      if ((await workState(app)).finished) return true;
      await app.execute(
        `document.querySelector('[data-slot="agent-approval-approve"]:not([disabled])')?.click();`,
      );
      return false;
    },
    { timeoutMs: 90_000, description: "every question answered, and the end" },
  );

/** The template texts in the app's language, by id. */
const TEMPLATE_TEXTS = JSON.parse(
  await readFile(
    new URL("../../templates/text/en.json", import.meta.url),
    "utf8",
  ),
);

test("a task in many profiles is watched, ends in a table, and becomes a routine that runs, turns off and is deleted", async () => {
  await withApp(
    "ui-agent-tasks",
    async (app) => {
      const names = ["Atlas", "Borealis", "Cirrus", "Dune"];
      const created = [];
      for (const name of names) {
        created.push(await createUiProfile(app, name));
      }
      await signInWithAgent(app, scheduledAgentUser());
      await app.waitForText("Dune");

      // The selection becomes the profiles of a run in the chat.
      await app.clickSelector(`[aria-label="${en.common.aria.selectAll}"]`);
      await app.waitFor(
        () =>
          app.execute(
            `return Boolean(document.querySelector('[data-bulk-action="agent-task"]'));`,
          ),
        { description: "the Run task action" },
      );
      await captureSettled(app, "agent-action-bar");
      await app.clickSelector('[data-bulk-action="agent-task"]');
      await app.waitFor(
        () =>
          app.execute(
            `return document.querySelector('[data-slot="chat-composer"]')?.dataset.target === "run";`,
          ),
        { description: "the composer set to run" },
      );
      const askCount = () =>
        app.execute(
          `return document.querySelector('[data-slot="ask-count"]').innerText.trim();`,
        );
      assert.equal(
        await askCount(),
        en.agent.work.inProfiles_other.replace("{{count}}", "4"),
      );
      assert.equal(
        await app.execute(
          `return document.querySelectorAll('[data-slot="ask-profile"][data-state="selected"]').length;`,
        ),
        4,
        "the selected rows are checked here too",
      );
      assert.ok(
        await app.execute(
          `return Boolean(document.querySelector('[data-slot="credits-meter"]'));`,
        ),
      );
      await app.fillSelector(
        '[data-slot="chat-input"]',
        "[slow] Find the cheapest flight from Tirana to Lisbon next Friday",
      );
      await app.clickSelector('[data-slot="agent-run-options"]');
      await app.fillSelector(
        '[data-slot="agent-run-url"]',
        "https://flights.example.test",
      );
      await dismissSurface(app);
      assert.equal(
        await app.execute(
          `return document.querySelector('[data-slot="chat-send"]').innerText.trim();`,
        ),
        en.agent.work.start,
      );
      await captureBothThemes(app, "agent-task-composer");
      await app.clickSelector('[data-slot="chat-send"]');
      // Every profile has its row at once; the ones at work have a window.
      await app.waitFor(
        async () => {
          const state = await workState(app);
          return state.rows.length === 4 && state.windows.length > 0;
        },
        { timeoutMs: 30_000, description: "four rows and a window" },
      );
      assert.equal(
        (await workState(app)).progress,
        en.agent.work.progress_other
          .replace("{{done}}", "0")
          .replace("{{count}}", "4"),
      );
      await captureBothThemes(app, "agent-batch-4-running");
      // A window opens that profile's live steps at the side.
      const opened = await app.execute(
        `const open = document.querySelector('[data-slot="agent-window-open"]');
         open.click();
         return open.closest('[data-slot="agent-window"]').dataset.profileId;`,
      );
      await app.waitFor(
        () =>
          app.execute(
            `const steps = document.querySelector('[data-slot="agent-step-stream"]');
             return steps?.dataset.profileId === arguments[0] &&
               steps.querySelectorAll('[data-slot="agent-step"]').length >= 2;`,
            [opened],
          ),
        { timeoutMs: 30_000, description: "a live step stream" },
      );
      await captureBothThemes(app, "agent-batch-4-profile");
      await app.clickSelector('[data-slot="agent-steps-close"]');
      await waitResult(app);
      const over = await workState(app);
      assert.deepEqual(over.rows, ["done", "done", "done", "done"]);
      assert.equal(
        over.answer,
        en.agent.work.answerDone_other
          .replace("{{done}}", "4")
          .replace("{{count}}", "4"),
      );
      await captureBothThemes(app, "agent-batch-4-done");

      // The finished run is saved as a routine, prefilled.
      await app.clickSelector('[data-slot="agent-run-save-routine"]');
      await app.waitFor(
        () =>
          app.execute(
            `return document.querySelector('[data-slot="agent-routine-prompt"]')?.value.startsWith("[slow] Find the cheapest") === true;`,
          ),
        { description: "the prefilled routine" },
      );
      assert.match(
        await app.execute(
          `return document.querySelector('[data-slot="agent-routine-editor"] [data-slot="agent-profile-picker"]').innerText;`,
        ),
        new RegExp(en.agent.tasks.profileCount_other.replace("{{count}}", "4")),
      );
      // "Repeat every day" sets the schedule; this one runs by hand.
      await app.clickSelector('[data-slot="agent-repeat"]');
      await app.clickSelector(
        '[data-slot="agent-repeat-option"][data-repeat="manual"]',
      );
      await dismissSurface(app);
      await app.fillSelector('[data-slot="agent-routine-name"]', "Fare watch");
      await captureBothThemes(app, "agent-routine-editor");
      await app.clickSelector('[data-slot="agent-routine-save"]');
      await app.waitFor(
        () =>
          app.execute(
            `return document.querySelector('[data-slot="agent-routine"]')?.innerText.includes("Fare watch") &&
              document.querySelectorAll('[data-slot="agent-routine-item"]').length === 1;`,
          ),
        { description: "the routine view" },
      );
      let [saved] = await app.invoke("list_agent_routines");
      assert.equal(saved.startUrl, "https://flights.example.test");
      assert.equal(saved.profileIds.length, 4);
      assert.equal(saved.schedule, null);
      assert.equal(saved.autonomy, "ask", "the task asked first");

      // Run it: the run opens, from the routine, headless.
      await app.clickSelector('[data-slot="agent-routine-run-now"]');
      await waitResult(app, "the routine run");
      assert.equal(
        await app.execute(
          `return document.querySelector('[data-slot="work-title"]').innerText.trim();`,
        ),
        "Fare watch",
      );
      await openSidebarItem(
        app,
        `[data-slot="agent-routine-item"][data-routine-id="${saved.id}"]`,
      );
      await app.waitFor(
        () =>
          app.execute(
            `return document.querySelectorAll('[data-slot="agent-routine-run"]').length === 4;`,
          ),
        { description: "four runs in the history" },
      );
      await captureBothThemes(app, "agent-routines");

      // Off and on again from its switch.
      await app.clickSelector('[data-slot="agent-routine-enabled"]');
      await app.waitFor(
        () =>
          app.execute(
            `return document.querySelector('[data-slot="agent-routine-item"]')?.dataset.enabled === "false";`,
          ),
        { description: "the routine off" },
      );
      [saved] = await app.invoke("list_agent_routines");
      assert.equal(saved.enabled, false);
      await app.clickSelector('[data-slot="agent-routine-enabled"]');
      await app.waitFor(
        () =>
          app.execute(
            `return document.querySelector('[data-slot="agent-routine-item"]')?.dataset.enabled === "true";`,
          ),
        { description: "the routine on" },
      );

      // A message that repeats is saved as a scheduled routine.
      await app.clickSelector('[data-slot="chat-new"]');
      // All four are chosen from the selection: clear them, keep Atlas.
      await app.clickSelector('[data-slot="ask-all"]');
      await app.execute(
        `document.querySelector('[data-slot="ask-profile"][data-table-row="${created[0].id}"]').click();`,
      );
      assert.equal(
        await app.execute(
          `return document.querySelector('[data-slot="chat-composer"]').dataset.target;`,
        ),
        "chat",
        "one profile is a chat until it repeats",
      );
      await app.fillSelector(
        '[data-slot="chat-input"]',
        "Read the inbox and note what is new",
      );
      await app.clickSelector('[data-slot="agent-repeat"]');
      await app.clickSelector(
        '[data-slot="agent-repeat-option"][data-repeat="weekdays"]',
      );
      // A time field takes no typed keys in every engine: set it as a pick does.
      await app.execute(
        `const input = document.querySelector('[data-slot="agent-repeat-time"]');
         Object.getOwnPropertyDescriptor(HTMLInputElement.prototype, "value").set.call(input, "08:30");
         input.dispatchEvent(new Event("input", { bubbles: true }));`,
      );
      await captureBothThemes(app, "agent-repeat");
      await dismissSurface(app);
      assert.equal(
        await app.execute(
          `return document.querySelector('[data-slot="chat-send"]').innerText.trim();`,
        ),
        en.agent.chat.saveRoutine,
      );
      await app.clickSelector('[data-slot="chat-send"]');
      await app.waitFor(
        () =>
          app.execute(
            `return document.querySelectorAll('[data-slot="agent-routine-item"]').length === 2 &&
              document.querySelector('[data-slot="agent-routine"]')?.innerText.includes("Read the inbox");`,
          ),
        { description: "the scheduled routine" },
      );
      const scheduled = (await app.invoke("list_agent_routines")).find(
        (routine) => routine.prompt === "Read the inbox and note what is new",
      );
      assert.equal(scheduled.schedule.cron, "30 8 * * 1-5");
      assert.ok(scheduled.schedule.timezone.length > 0);
      assert.equal(scheduled.profileIds.length, 1);
      await captureBothThemes(app, "agent-routine-scheduled");

      // Delete from its menu.
      await app.clickSelector('[data-slot="agent-routine-menu"]');
      await app.clickSelector('[data-slot="agent-routine-delete"]');
      await app.clickSelector('[role="dialog"] button.bg-destructive');
      await app.waitFor(
        () =>
          app.execute(
            `return document.querySelectorAll('[data-slot="agent-routine-item"]').length === 1;`,
          ),
        { description: "the routine deleted" },
      );
      assert.equal((await app.invoke("list_agent_routines")).length, 1);
    },
    {
      // A paid account would get the welcome on sign-in.
      settings: { paid_welcome_seen_for: ["ui-agent"] },
      extraEnv: { DONUT_E2E_AGENT_ENGINE: "mock" },
    },
  );
});

test("a run that asks waits for an answer in the run, and a free plan sees the way to schedules", async () => {
  await withApp(
    "ui-agent-run-approval",
    async (app) => {
      for (const name of ["Atlas", "Borealis"]) {
        await createUiProfile(app, name);
      }
      await signInWithAgent(app, agentUser(true));
      await app.waitForText("Borealis");
      await app.clickSelector(`[aria-label="${en.common.aria.selectAll}"]`);
      await app.clickSelector('[data-bulk-action="agent-task"]');
      await app.waitFor(
        () =>
          app.execute(
            `return document.querySelector('[data-slot="chat-composer"]')?.dataset.target === "run";`,
          ),
        { description: "the composer set to run" },
      );

      // Without the plan, schedules show the way to it.
      await app.clickSelector('[data-slot="agent-repeat"]');
      assert.ok(
        await app.execute(
          `return [...document.querySelectorAll('[data-slot="agent-repeat-option"]')]
             .filter((n) => !["once", "manual"].includes(n.dataset.repeat))
             .every((n) => n.disabled) &&
             Boolean(document.querySelector('[data-slot="agent-repeat-plan"]'));`,
        ),
      );
      await dismissSurface(app);

      await app.fillSelector(
        '[data-slot="chat-input"]',
        "[approval] Book the 09:40 flight and stop before paying",
      );
      await app.clickSelector('[data-slot="chat-send"]');
      // The window that asks has the question and its answer on it. Leave to
      // act takes a yes or a no, and no words.
      await app.waitFor(
        () =>
          app.execute(
            `const asks = document.querySelector('[data-slot="agent-window"][data-status="needs_approval"]');
             return Boolean(asks?.querySelector('[data-slot="agent-approval-approve"]')) &&
               Boolean(asks.querySelector('[data-slot="agent-approval-decline"]')) &&
               !asks.querySelector('[data-slot="agent-approval-reply"]');`,
          ),
        { timeoutMs: 30_000, description: "the approval on its window" },
      );
      await captureBothThemes(app, "agent-batch-2-approval");
      await approveUntilDone(app);
      await app.execute(
        `document.querySelector('[data-slot="agent-result-row"]').click();`,
      );
      await app.waitFor(
        () =>
          app.execute(
            `return Boolean(document.querySelector('[data-slot="agent-step-stream"] [data-slot="agent-result"]'));`,
          ),
        { description: "a profile's result beside the table" },
      );
    },
    { extraEnv: { DONUT_E2E_AGENT_ENGINE: "mock" } },
  );
});

test("a person reads every word before a post, and work that ended early shows as not complete", async () => {
  await withApp(
    "ui-agent-approval",
    async (app) => {
      await app.session.command("POST", "/window/rect", {
        width: 1280,
        height: 800,
      });
      const atlas = await createUiProfile(app, "Atlas");
      const borealis = await createUiProfile(app, "Borealis");
      await signInWithAgent(app, agentUser(true));
      const start = (prompt, columns = []) =>
        app.invoke("start_agent_batch", {
          request: {
            profileIds: [atlas.id, borealis.id],
            prompt,
            autonomy: "ask",
            columns,
          },
        });
      const open = (id) =>
        openSidebarItem(
          app,
          `[data-slot="agent-run-item"][data-batch-id="${id}"]`,
        );
      const batchOf = async (id) =>
        (await app.invoke("list_agent_batches")).find((b) => b.id === id);
      await app.clickSelector(`[aria-label="${en.rail.agent}"]`);
      const posting = await start("[effect] Post our opening hours");
      const asked = await app.waitFor(
        async () => {
          const batch = await batchOf(posting.id);
          return batch?.tasks.every((t) => t.status === "needs_approval")
            ? batch
            : null;
        },
        { timeoutMs: 30_000, description: "both ask before the post" },
      );
      await open(posting.id);
      const shown = await app.waitFor(
        () =>
          app.execute(
            `const form = document.querySelector('[data-slot="agent-approval"]');
             const text = form?.querySelector('[data-slot="agent-approval-content"]');
             if (!text) return null;
             const words = (slot) => form.querySelector('[data-slot="' + slot + '"]')?.innerText.trim() ?? null;
             return {
               effect: words("agent-approval-effect"),
               host: words("agent-approval-host"),
               control: words("agent-approval-control"),
               question: words("agent-approval-question"),
               text: text.value,
               canRead: text.getBoundingClientRect().height > 60,
               inView: form.getBoundingClientRect().bottom <= document.querySelector('[data-slot="chat-composer"], [data-slot="work-tell"], [data-slot="chat-input"]').getBoundingClientRect().top,
             };`,
          ),
        { description: "what goes out" },
      );
      const { content } = asked.tasks[0].approval;
      assert.ok(content.length > 300 && content.includes("\n\n"));
      assert.deepEqual(shown, {
        effect: en.agent.approval.effects.post,
        host: "social.example",
        control: en.agent.approval.button.replace("{{name}}", "Share"),
        question: null,
        text: content,
        canRead: true,
        inView: true,
      });
      // The windows ask already, so their banners show on other pages only.
      const banners = (count, where) =>
        app.waitFor(
          async () =>
            (await app.execute(
              `return document.querySelectorAll('[data-testid="agent-wait-open"]').length;`,
            )) === count,
          { description: `${count} banners on ${where}` },
        );
      await banners(0, "the task that asks");
      await app.clickSelector('[data-slot="chat-new"]');
      await banners(2, "a new task");
      await app.clickSelector(`[aria-label="${en.rail.profiles}"]`);
      await banners(2, "the profiles");
      await app.clickSelector('[data-testid="agent-wait-open"]');
      await banners(0, "the task that a banner opens");
      await app.waitFor(
        () =>
          app.execute(
            `return Boolean(document.querySelector('[data-slot="agent-approval-content"]'));`,
          ),
        { description: "the text again" },
      );
      await captureBothThemes(app, "agent-approval-post");
      // More text than fits: no yes before its end was in view.
      const answer = () =>
        app.execute(
          `const form = document.querySelector('[data-slot="agent-approval"]');
           return {
             locked: form.querySelector('[data-slot="agent-approval-approve"]').disabled,
             more: Boolean(form.querySelector('[data-slot="agent-approval-more"]')),
           };`,
        );
      assert.deepEqual(await answer(), { locked: true, more: true });
      await app.execute(
        `const text = document.querySelector('[data-slot="agent-approval-content"]');
         text.scrollTop = text.scrollHeight;`,
      );
      await app.waitFor(
        async () => {
          const { locked, more } = await answer();
          return !locked && !more;
        },
        { description: "the end was read" },
      );
      await app.session.command("POST", "/window/rect", {
        width: 640,
        height: 800,
      });
      await captureBothThemes(app, "agent-approval-post-narrow");
      await app.session.command("POST", "/window/rect", {
        width: 1280,
        height: 800,
      });
      for (const { profileId, approval } of asked.tasks) {
        await app.invoke("answer_agent_approval", {
          batchId: posting.id,
          profileId,
          approvalId: approval.approvalId,
          approve: true,
          text: null,
        });
      }

      await app.waitFor(async () => (await batchOf(posting.id))?.finished, {
        timeoutMs: 30_000,
        description: "the approved posts",
      });

      const early = await start("[partial] [json] Count the open orders", [
        { name: "Orders", type: "number" },
        { name: "Status", type: "text" },
      ]);
      await app.waitFor(async () => (await batchOf(early.id))?.finished, {
        timeoutMs: 30_000,
        description: "the run that ends early",
      });
      const { tasks } = await batchOf(early.id);
      assert.deepEqual(
        tasks.map((t) => [t.status, t.partial, t.data]),
        Array(2).fill([
          "failed",
          { reason: "steps", steps: 40 },
          { Orders: 3, Status: "shipped" },
        ]),
      );
      await open(early.id);
      const mark = en.agent.partial.steps.replace("{{n}}", "40");
      const rows = await app.waitFor(
        async () => {
          const found = await app.execute(
            `return [...document.querySelectorAll('[data-slot="agent-result-row"]')].map((row) => row.innerText);`,
          );
          return found.length === 2 && found.every((r) => r.includes(mark))
            ? found
            : null;
        },
        { description: "the rows with their mark" },
      );
      for (const row of rows) assert.match(row, /3[\s\S]*shipped/);
      assert.equal(
        await app.execute(
          `return document.querySelector('[data-slot="agent-result-page"]').innerText.includes(arguments[0]);`,
          [
            en.agent.work.answerDone_other
              .replace("{{done}}", "0")
              .replace("{{count}}", "2"),
          ],
        ),
        true,
        "not complete never counts as done",
      );
      await captureBothThemes(app, "agent-partial");

      // In a chat the mark is over the answer.
      const chat = await app.invoke("create_agent_chat", {
        profileId: atlas.id,
        text: "[partial:budget] Read the page",
      });
      await openSidebarItem(
        app,
        `[data-slot="chat-list-item"][data-chat-id="${chat.id}"]`,
      );
      await app.waitForText(en.agent.partial.budget);
      await captureBothThemes(app, "agent-partial-chat");
    },
    { extraEnv: { DONUT_E2E_AGENT_ENGINE: "mock" } },
  );
});

test("a list has a row for each thing found, to sort and to search", async () => {
  await withApp(
    "ui-agent-list",
    async (app) => {
      const profiles = [];
      for (const name of ["Berlin", "Athens"])
        profiles.push(await createUiProfile(app, name));
      await openAgentHome(app, agentUser(true));
      const start = async (prompt, columns) => {
        const run = await app.invoke("start_agent_batch", {
          request: {
            profileIds: profiles.map((profile) => profile.id),
            prompt,
            autonomy: "auto",
            columns,
          },
        });
        const selector = `[data-slot="agent-run-item"][data-batch-id="${run.id}"]`;
        await openSidebarItem(app, selector);
        await waitForElement(app, '[data-slot="agent-result-page"]', 30_000);
        return run;
      };
      const rows = () =>
        app.execute(
          `return [...document.querySelectorAll('[data-slot="agent-result-row"]')].map((row) => [
             row.querySelector('button').dataset.repeated === undefined
               ? row.querySelector('button .font-medium').textContent
               : "",
             ...[...row.querySelectorAll('[data-column]')].map((cell) => cell.innerText.trim()),
           ]);`,
        );
      const sortBy = (index) =>
        app.execute(
          `document.querySelectorAll('[data-slot="agent-sort"]')[arguments[0]].click();`,
          [index],
        );
      const answer = () =>
        app.execute(
          `return document.querySelector('[data-slot="agent-answer"]').innerText;`,
        );
      await start("[list:8] List the open orders", [
        { name: "Orders", type: "number" },
        { name: "Status", type: "text" },
      ]);
      assert.equal(await answer(), "16 rows in 2 profiles");
      let seen = await rows();
      assert.equal(seen.length, 16);
      assert.deepEqual(
        seen.map(([name]) => name).filter(Boolean),
        ["Berlin", "Athens"],
        "each name stands once",
      );
      assert.deepEqual(seen[1], ["", "2", "row 2"]);
      await captureBothThemes(app, "agent-list");

      // A sort by a number goes over all rows; the profile keeps them together.
      await sortBy(1);
      await sortBy(1);
      seen = await rows();
      assert.deepEqual(
        seen.slice(0, 3).map(([, orders]) => orders),
        ["8", "8", "7"],
      );
      assert.ok(seen.every(([name]) => name));
      await sortBy(0);
      seen = await rows();
      assert.deepEqual(seen.map(([name]) => name).filter(Boolean), [
        "Athens",
        "Berlin",
      ]);

      const search = '[data-slot="agent-result-search"]';
      await app.fillSelector(search, "row 3");
      await app.waitFor(async () => (await rows()).length === 2, {
        description: "the rows that match",
      });
      await app.fillSelector(search, "nothing like this");
      await waitForElement(app, '[data-slot="agent-result-none"]');
      // The donut there loses a bite with each click, then comes back whole.
      const donut =
        '[data-slot="agent-result-none"] [data-slot="bitten-donut"]';
      const bites = () =>
        app.execute(
          "return Number(document.querySelector(arguments[0]).dataset.bites);",
          [donut],
        );
      for (const next of [2, 3, 4, 5, 1]) {
        await app.clickSelector(donut);
        await app.waitFor(async () => (await bites()) === next, {
          description: `a donut with ${next} bites`,
        });
        if (next === 3) await captureBothThemes(app, "bitten-donut");
      }

      // More than Donut keeps, and more than one screen shows at once.
      await start("[list:501] List the reviews", [
        { name: "Orders", type: "number", count: true },
      ]);
      assert.match(await answer(), /^250,500 orders in 2 profiles$/);
      await app.waitForText(
        en.agent.work.listCut_other
          .replace("{{count}}", "2")
          .replace("{{n}}", "500"),
      );
      assert.equal((await rows()).length, 100);
      await app.clickSelector('[data-slot="agent-result-more"]');
      await app.waitFor(async () => (await rows()).length === 200, {
        description: "more rows",
      });
      await captureBothThemes(app, "agent-list-long");

      await start("[list:0] List the refunds", [
        { name: "Orders", type: "number" },
      ]);
      await app.waitForText(en.agent.work.nothingFound);
      assert.equal(await answer(), "0 rows in 2 profiles");
    },
    { extraEnv: { DONUT_E2E_AGENT_ENGINE: "mock" } },
  );
});

test("the cookies to import fit the smallest window", async () => {
  await withApp("ui-cookie-import-narrow", async (app) => {
    await app.session.command("POST", "/window/rect", {
      width: 640,
      height: 800,
    });
    const atlas = await createUiProfile(app, "Atlas");
    await app.waitForText("Atlas");
    await app.clickSelector(
      `[data-table-row="${atlas.id}"] [data-slot="profile-inspect-trigger"]`,
    );
    await app.clickSelector(
      '[data-slot="profile-info-section"][data-section="data"]',
    );
    // The first "Import" of the section is the one for cookies.
    await app.waitForText(en.common.buttons.import);
    await app.execute(
      `[...document.querySelectorAll('[data-slot="profile-info-content"] button')].find((b) => b.innerText.trim() === arguments[0]).click();`,
      [en.common.buttons.import],
    );
    await app.waitFor(
      () =>
        app.execute(
          `return Boolean(document.querySelector("#cookie-paste-input"));`,
        ),
      { description: "the field for cookies" },
    );
    // A paste, in one piece.
    await app.execute(
      `const field = document.querySelector("#cookie-paste-input");
       Object.getOwnPropertyDescriptor(HTMLTextAreaElement.prototype, "value").set.call(field, arguments[0]);
       field.dispatchEvent(new Event("input", { bubbles: true }));`,
      [
        JSON.stringify(
          ["session_identifier", "preferred_language", "cart"].map((name) => ({
            name,
            value: "1",
            domain: ".accounts.shop.example.com",
            path: "/customer/account/overview",
            expirationDate: 4_102_444_800,
            secure: true,
            httpOnly: true,
            sameSite: "lax",
          })),
        ),
      ],
    );
    const layout = await app.waitFor(
      () =>
        app.execute(
          `const dialog = document.querySelector('[data-slot="dialog-content"]:has(#cookie-paste-input)');
           if (!dialog?.querySelector("table")) return null;
           const edge = dialog.getBoundingClientRect().right;
           return {
             scrolls: dialog.scrollWidth - dialog.clientWidth,
             cut: [...dialog.querySelectorAll("button, label")].filter((el) => el.getBoundingClientRect().right > edge).length,
           };`,
        ),
      { description: "the table of the cookies" },
    );
    await captureBothThemes(app, "cookie-import-narrow");
    assert.deepEqual(layout, { scrolls: 0, cut: 0 });
  });
});

test("a task that asks first repeats as a routine that asks first, and nothing happens without an answer", async () => {
  await withApp(
    "ui-agent-routine-asks",
    async (app) => {
      await app.session.command("POST", "/window/rect", {
        width: 1280,
        height: 800,
      });
      const atlas = await createUiProfile(app, "Atlas");
      const borealis = await createUiProfile(app, "Borealis");
      await signInWithAgent(app, agentUser(true));
      const prompt = "[approval] Post the news for my clients";
      const task = await app.invoke("start_agent_batch", {
        request: {
          profileIds: [atlas.id, borealis.id],
          prompt,
          autonomy: "ask",
        },
      });
      const batchOf = async (id) =>
        (await app.invoke("list_agent_batches")).find((b) => b.id === id);
      const asked = (id) =>
        app.waitFor(
          async () => {
            const batch = await batchOf(id);
            return batch?.tasks.every((t) => t.status === "needs_approval")
              ? batch
              : null;
          },
          { timeoutMs: 30_000, description: "both profiles ask" },
        );
      for (const { profileId, approval } of (await asked(task.id)).tasks) {
        await app.invoke("answer_agent_approval", {
          batchId: task.id,
          profileId,
          approvalId: approval.approvalId,
          approve: true,
          text: null,
        });
      }
      await app.clickSelector(`[aria-label="${en.rail.agent}"]`);
      await openSidebarItem(
        app,
        `[data-slot="agent-run-item"][data-batch-id="${task.id}"]`,
      );
      await waitResult(app);
      await app.clickSelector('[data-slot="agent-run-save-routine"]');
      await app.waitFor(
        () =>
          app.execute(
            `return Boolean(document.querySelector('[data-slot="agent-routine-save"]'));`,
          ),
        { description: "the routine to save" },
      );
      await app.clickSelector('[data-slot="agent-routine-save"]');
      const routine = await app.waitFor(
        async () => (await app.invoke("list_agent_routines"))[0] ?? null,
        { description: "the saved routine" },
      );
      assert.equal(routine.autonomy, "ask");
      const text = (selector) =>
        app.execute(
          "return document.querySelector(arguments[0])?.innerText.trim() ?? null;",
          [selector],
        );
      await app.waitFor(
        async () =>
          (await text('[data-slot="agent-routine-autonomy"]')) ===
          en.agent.tasks.autonomyOptions.ask,
        { description: "the routine says that it asks" },
      );
      assert.equal(await text('[data-slot="agent-routine-asks-now"]'), null);

      // Its run stops at the question, and waits under "Needs you".
      const first = await app.invoke("run_agent_routine", { id: routine.id });
      await asked(first.id);
      assert.equal((await app.invoke("list_agent_inbox")).length, 2);
      await openSidebarItem(
        app,
        `[data-slot="agent-run-item"][data-batch-id="${first.id}"]`,
      );
      await captureBothThemes(app, "agent-routine-waits");

      // The next run ends the question: nothing was posted, and it says so.
      const second = await app.invoke("run_agent_routine", { id: routine.id });
      const over = await batchOf(first.id);
      assert.equal(over.finished, true);
      for (const { status, error } of over.tasks) {
        assert.equal(status, "stopped");
        assert.equal(JSON.parse(error).code, "AGENT_NOT_ANSWERED");
      }
      await app.waitForText(en.backendErrors.agentNotAnswered);
      await captureBothThemes(app, "agent-routine-not-answered");
      assert.equal((await asked(second.id)).tasks.length, 2);

      // A routine from before the choice asks too, and says it until the
      // person chooses.
      const older = await app.invoke("create_agent_routine", {
        routine: { name: "Older", prompt, profileIds: [atlas.id] },
      });
      assert.equal(older.autonomy, null);
      await app.invoke("plugin:event|emit", {
        event: "agent-routines-changed",
        payload: null,
      });
      await openSidebarItem(
        app,
        `[data-slot="agent-routine-item"][data-routine-id="${older.id}"]`,
      );
      await app.waitForText(en.agent.routines.asksNow);
      await captureBothThemes(app, "agent-routine-asks-now");
      await app.clickSelector('[data-slot="agent-routine-act-alone"]');
      await app.waitFor(
        async () =>
          (await text('[data-slot="agent-routine-asks-now"]')) === null &&
          (await text('[data-slot="agent-routine-autonomy"]')) ===
            en.agent.tasks.autonomyOptions.auto,
        { description: "the choice is made, and the notice is gone" },
      );
      const stored = (await app.invoke("list_agent_routines")).find(
        (item) => item.id === older.id,
      );
      assert.equal(stored.autonomy, "auto");
    },
    { extraEnv: { DONUT_E2E_AGENT_ENGINE: "mock" } },
  );
});

test("a browser that is too old for the agent offers its update", async () => {
  await withApp(
    "ui-agent-old-browser",
    async (app) => {
      const atlas = await createUiProfile(
        app,
        "Atlas",
        NO_AGENT_BROWSER_VERSION,
      );
      const borealis = await createUiProfile(
        app,
        "Borealis",
        NO_AGENT_BROWSER_VERSION,
      );
      await signInWithAgent(app, agentUser(true));
      await app.waitForText("Atlas");
      await app.clickSelector(`[aria-label="${en.rail.agent}"]`);
      const notice = '[data-slot="agent-update-browser"]';
      const chat = await app.invoke("create_agent_chat", {
        profileId: atlas.id,
        text: "Count the orders",
      });
      await openSidebarItem(
        app,
        `[data-slot="chat-list-item"][data-chat-id="${chat.id}"]`,
      );
      await app.waitForText(en.backendErrors.agentUpdateBrowser);
      await captureBothThemes(app, "agent-update-browser");
      const run = await app.invoke("start_agent_batch", {
        request: {
          profileIds: [atlas.id, borealis.id],
          prompt: "Count the orders",
          autonomy: "ask",
        },
      });
      await openSidebarItem(
        app,
        `[data-slot="agent-run-item"][data-batch-id="${run.id}"]`,
      );
      await app.waitFor(
        () =>
          app.execute(
            `return Boolean(document.querySelector('[data-slot="agent-result-page"] ' + arguments[0]));`,
            [notice],
          ),
        { description: "the result offers the update" },
      );
      await captureBothThemes(app, "agent-update-browser-run");
      const ended = (await app.invoke("list_agent_batches")).find(
        (item) => item.id === run.id,
      );
      for (const task of ended.tasks) {
        assert.equal(JSON.parse(task.error).code, "AGENT_UPDATE_BROWSER");
      }
      await stubCommand(app, "update_browser_for_agent", TEST_BROWSER_VERSION);
      await app.clickSelector(`${notice} button`);
      await app.waitForText(en.agent.updateBrowser.next);
    },
    {
      extraEnv: { DONUT_E2E_AGENT_ENGINE: "mock" },
      seedDownloadedBrowser: NO_AGENT_BROWSER_VERSION,
    },
  );
});

test("an agent run on many profiles stays calm: a row per profile, a window for some, first the one that asks", async () => {
  await withApp(
    "ui-agent-many",
    async (app) => {
      const ids = [];
      for (let index = 1; index <= 25; index += 1) {
        const profile = await createUiProfile(
          app,
          `Store ${String(index).padStart(2, "0")}`,
        );
        ids.push(profile.id);
      }
      await signInWithAgent(app, agentUser(true));
      await app.waitForText("Store 25");
      await app.clickSelector(`[aria-label="${en.rail.agent}"]`);
      // With the agent, a new chat leads; connected agents sit in the sidebar.
      await app.waitFor(
        () =>
          app.execute(
            `return Boolean(document.querySelector('[data-slot="chat-empty"]')) &&
               Boolean(document.querySelector('[data-slot="agent-settings-open"]')) &&
               !document.querySelector('[data-testid^="agent-tab-"]');`,
          ),
        { description: "a new chat first" },
      );
      const started = await app.invoke("start_agent_batch", {
        request: {
          profileIds: ids,
          prompt: "[mixed] Check each order and note the delivery date",
          startUrl: "https://shop.example.test",
          autonomy: "ask",
          maxCredits: null,
          concurrency: 20,
        },
      });
      // A run started elsewhere shows in the chat's sidebar.
      await openSidebarItem(
        app,
        `[data-slot="agent-run-item"][data-batch-id="${started.id}"]`,
      );
      await app.waitFor(
        async () => {
          const state = await workState(app);
          return (
            state.windows[0] === "needs_approval" &&
            state.rows.includes("failed")
          );
        },
        { timeoutMs: 45_000, description: "a window that asks, first" },
      );
      const shape = await workState(app);
      assert.equal(shape.rows.length, 25, "one row per profile");
      assert.ok(shape.windows.length <= 12, "a picture costs a capture each");
      assert.ok(
        !shape.windows.includes("done") && !shape.windows.includes("failed"),
        "a finished profile has no window",
      );
      await captureBothThemes(app, "agent-batch-25-running");

      // A row opens that profile's steps, and closing leaves the task open.
      const third = await app.execute(
        `const row = document.querySelectorAll('[data-slot="agent-result-row"]')[2];
         row.click();
         return row.dataset.tableRow;`,
      );
      await app.waitFor(
        () =>
          app.execute(
            `return document.querySelector('[data-slot="agent-step-stream"]')?.dataset.profileId === arguments[0];`,
            [third],
          ),
        { description: "the third profile's steps" },
      );
      await app.clickSelector('[data-slot="agent-steps-close"]');
      await app.waitFor(
        () =>
          app.execute(
            `return !document.querySelector('[data-slot="agent-step-stream"]');`,
          ),
        { description: "the steps closed" },
      );
      await approveUntilDone(app);
      assert.ok(
        await app.execute(
          `return Boolean(document.querySelector('[data-slot="agent-batch-retry"]'));`,
        ),
        "failed profiles can be retried",
      );
      await captureBothThemes(app, "agent-batch-25-done");
    },
    { extraEnv: { DONUT_E2E_AGENT_ENGINE: "mock" } },
  );
});

/**
 * The open task in one profile, read in one go: the turns before, and the one
 * at work in its window.
 */
async function chatState(app) {
  return app.execute(`
    const turns = [...document.querySelectorAll('[data-slot="chat-turn"]')].map((turn) => ({
      status: turn.dataset.status,
      kind: turn.dataset.kind,
      answer: turn.querySelector('[data-slot="chat-answer"]')?.innerText ?? null,
      steers: turn.querySelectorAll('[data-slot="chat-steer"]').length,
      fresh: Boolean(turn.querySelector('[data-slot="chat-fresh"]')),
      approval: false,
    }));
    const watch = document.querySelector('[data-slot="agent-watch"][data-kind="chat"]');
    if (watch) {
      const before = watch.querySelector('[data-slot="chat-thread"]');
      turns.push({
        status: watch.querySelector('[data-slot="agent-window"]').dataset.status,
        kind: null,
        answer: null,
        steers: [...watch.querySelectorAll('[data-slot="chat-steer"]')].filter((n) => !before?.contains(n)).length,
        fresh: false,
        approval: Boolean(watch.querySelector('[data-slot="agent-approval"]')),
      });
    }
    return {
      title: document.querySelector('[data-slot="work-title"]')?.innerText ?? null,
      chats: document.querySelectorAll('[data-slot="chat-list-item"]').length,
      turns,
      mode: document.querySelector('[data-slot="chat-composer"]')?.dataset.mode ?? null,
    };
  `);
}

/** Type into the composer and press Enter, the way a person sends. */
test("routines hold a template's blanks, fire on schedule by themselves, and explain every run", async () => {
  await withApp(
    "ui-agent-routine-edges",
    async (app) => {
      const profiles = [];
      for (const name of ["Atlas", "Borealis", "Cirrus"]) {
        profiles.push(await createUiProfile(app, name));
      }
      const ids = profiles.map((profile) => profile.id);
      await signInWithAgent(app, scheduledAgentUser());
      await app.waitForText("Cirrus");
      // The account turned paid: its welcome comes first; Later closes it.
      await app.waitFor(
        () =>
          app.execute(
            `return Boolean(document.querySelector('[data-slot="paid-welcome"]'));`,
          ),
        { description: "the paid welcome" },
      );
      await app.execute(
        `[...document.querySelectorAll('[data-slot="paid-welcome"] button')]
           .find((button) => button.innerText.trim() === arguments[0])
           .click();`,
        [en.paidWelcome.later],
      );
      await app.waitFor(
        () =>
          app.execute(
            `return !document.querySelector('[data-slot="dialog-overlay"]');`,
          ),
        { description: "the welcome closed" },
      );
      await app.execute(`document.querySelector(arguments[0]).click();`, [
        `[aria-label="${en.rail.agent}"]`,
      ]);
      await app.waitFor(
        () =>
          app.execute(
            `return Boolean(document.querySelector('[data-slot="agent-templates-all"]'));`,
          ),
        { description: "the way to the templates" },
      );

      // A template fills the box, selects its blank and holds the save
      // until the blank is replaced.
      await app.clickSelector('[data-slot="agent-templates-all"]');
      await openSidebarItem(
        app,
        '[data-slot="agent-template"][data-template="warmUp"]',
      );
      await pickOpenTemplate(app);
      const words = TEMPLATE_TEXTS.warmUp;
      // Nothing was typed in the preview, so the field's place is open.
      const blank = await app.execute(
        `return document.querySelector('[data-slot="chat-input"]').value.match(/\\[[^\\]]+\\]/)?.[0] ?? null;`,
      );
      assert.ok(blank, "the open field shows as a blank");
      const selected = () =>
        app.execute(
          `const box = document.querySelector('[data-slot="chat-input"]');
           return box ? box.value.slice(box.selectionStart, box.selectionEnd) : null;`,
        );
      await app.waitFor(async () => (await selected()) === blank, {
        description: "the template's blank selected",
      });
      assert.ok(
        await app.execute(
          `const box = document.querySelector('[data-slot="chat-input"]');
           return box.scrollHeight <= box.clientHeight + 1;`,
        ),
        "the box shows the whole template",
      );
      assert.equal(
        await app.execute(
          `return document.querySelector('[data-slot="chat-blank-hint"]')?.innerText;`,
        ),
        en.agent.chat.fillBlank.replace("{{blank}}", blank),
      );
      assert.equal(
        await app.execute(
          `return document.querySelector('[data-slot="chat-composer"]').dataset.target;`,
        ),
        "routine",
        "the template's schedule makes it a routine",
      );
      await captureBothThemes(app, "agent-template-blank");
      await app.execute(
        `const box = document.querySelector('[data-slot="chat-input"]');
         box.setSelectionRange(0, 0);`,
      );
      await app.clickSelector('[data-slot="chat-send"]');
      assert.deepEqual(await app.invoke("list_agent_routines"), []);
      assert.equal(await selected(), blank, "Save selects the blank again");
      await app.execute(
        `const box = document.querySelector('[data-slot="chat-input"]');
         box.setRangeText("[soon] running shoes", box.selectionStart, box.selectionEnd, "end");
         box.dispatchEvent(new Event("input", { bubbles: true }));`,
      );
      await app.waitFor(
        () =>
          app.execute(
            `return !document.querySelector('[data-slot="chat-blank-hint"]') &&
               document.querySelector('[data-slot="chat-send"]').disabled === false;`,
          ),
        { description: "the hint gone once the blank is filled" },
      );
      await app.clickSelector('[data-slot="chat-send"]');
      await app.waitFor(
        () =>
          app.execute(
            `return Boolean(document.querySelector('[data-slot="agent-routine"]'));`,
          ),
        { description: "the saved routine" },
      );
      const [warmUp] = await app.invoke("list_agent_routines");
      assert.equal(warmUp.name, words.title);
      assert.ok(warmUp.prompt.includes("running shoes"));
      assert.ok(!warmUp.prompt.includes(blank));
      assert.equal(warmUp.schedule.cron, "0 11 * * *");

      // At its time the app claims the fire and runs it, without a click.
      await app.waitFor(
        async () => {
          const runs = await app.invoke("list_agent_routine_runs", {
            id: warmUp.id,
          });
          return runs.length === 1 && runs[0].status === "done";
        },
        { timeoutMs: 60_000, description: "the scheduled run done" },
      );
      // The template asks for columns, so its runs read as a table.
      await app.waitFor(
        () =>
          app.execute(
            `const row = document.querySelector('[data-slot="agent-table-row"]');
             return row?.innerText.includes("Three results") === true;`,
          ),
        { timeoutMs: 20_000, description: "the run in the history" },
      );
      await showList(app, "tasks");
      assert.ok(
        await app.execute(
          `return document.querySelector('[data-slot="agent-run-item"]').innerText.includes(arguments[0]);`,
          [warmUp.name],
        ),
        "the run is listed under its routine's name",
      );
      await captureBothThemes(app, "agent-routine-fired");

      // A fire missed while Donut was closed, then a run that fails: the
      // history says why for each profile.
      const failing = await app.invoke("create_agent_routine", {
        routine: {
          name: "Order check",
          prompt: "[missed] [fail] Check the newest order",
          startUrl: null,
          profileIds: ids,
          schedule: null,
          maxCreditsPerRun: null,
          concurrency: null,
          enabled: true,
        },
      });
      await openSidebarItem(
        app,
        `[data-slot="agent-routine-item"][data-routine-id="${failing.id}"]`,
      );
      await app.waitFor(
        () =>
          app.execute(
            `return [...document.querySelectorAll('[data-slot="agent-routine-run"]')]
               .filter((row) => row.innerText.includes(arguments[0])).length === 3;`,
            [en.backendErrors.desktopOffline],
          ),
        { description: "three missed runs that say Donut was closed" },
      );
      await app.clickSelector('[data-slot="agent-routine-run-now"]');
      await waitResult(app, "the failing run finished");
      await openSidebarItem(
        app,
        `[data-slot="agent-routine-item"][data-routine-id="${failing.id}"]`,
      );
      await app.waitFor(
        async () => {
          const runs = await app.invoke("list_agent_routine_runs", {
            id: failing.id,
          });
          return runs.filter((run) => run.status === "failed").length === 3;
        },
        { description: "three failed runs in the cloud" },
      );
      await app.waitFor(
        () =>
          app.execute(
            `return document.querySelectorAll('[data-slot="agent-routine-batch"]').length === 2 &&
               document.querySelectorAll('[data-slot="agent-routine-run"]').length === 3;`,
          ),
        { description: "two batches, the newest open" },
      );
      await app.execute(
        `document.querySelector('[data-slot="agent-routine-run"] button').click();`,
      );
      await app.waitFor(
        () =>
          app.execute(
            `return document.querySelector('[data-slot="agent-routine-run-detail"]')?.innerText.includes("did not load");`,
          ),
        { description: "the failure's reason" },
      );
      await captureBothThemes(app, "agent-routine-failed");

      // Stopping a run that still has profiles waiting closes every run in
      // the cloud: none stays pending.
      const queued = await app.invoke("create_agent_routine", {
        routine: {
          name: "Price watch",
          prompt: "[slow] Watch the price",
          startUrl: null,
          profileIds: ids,
          schedule: null,
          maxCreditsPerRun: null,
          concurrency: 1,
          enabled: true,
        },
      });
      const batch = await app.invoke("run_agent_routine", { id: queued.id });
      await app.waitFor(
        async () =>
          (await app.invoke("list_agent_batches")).some(
            (item) =>
              item.id === batch.id &&
              item.tasks.some((task) => task.status === "running"),
          ),
        { timeoutMs: 30_000, description: "the first profile working" },
      );
      await app.invoke("stop_agent_batch", { batchId: batch.id });
      await app.waitFor(
        async () => {
          const runs = await app.invoke("list_agent_routine_runs", {
            id: queued.id,
          });
          return (
            runs.length === 3 && runs.every((run) => run.status === "stopped")
          );
        },
        { timeoutMs: 30_000, description: "every run stopped in the cloud" },
      );

      // A routine whose plan lost schedules says it is paused, not when it
      // runs next.
      const paused = await app.invoke("create_agent_routine", {
        routine: {
          name: "Morning check",
          prompt: "[paused] Read the inbox",
          startUrl: null,
          profileIds: [ids[0]],
          schedule: { cron: "0 9 * * *", timezone: "UTC" },
          maxCreditsPerRun: null,
          concurrency: null,
          enabled: true,
        },
      });
      await openSidebarItem(
        app,
        `[data-slot="agent-routine-item"][data-routine-id="${paused.id}"]`,
      );
      await app.waitFor(
        () =>
          app.execute(
            `return Boolean(document.querySelector('[data-slot="agent-routine-paused"]')) &&
               document.querySelector('[data-slot="agent-routine-item"][data-routine-id="' + arguments[0] + '"]').innerText.includes(arguments[1]);`,
            [paused.id, en.agent.routines.paused],
          ),
        { description: "the paused routine" },
      );
      await captureBothThemes(app, "agent-routine-paused");
    },
    { extraEnv: { DONUT_E2E_AGENT_ENGINE: "mock" } },
  );
});

async function sendChat(app, text) {
  await app.fillSelector('[data-slot="chat-input"]', text);
  const input = await app.execute(
    `return document.querySelector('[data-slot="chat-input"]');`,
  );
  await app.session.sendKeys(input, "\uE007");
}

async function waitChat(app, predicate, description, timeoutMs = 30_000) {
  let last = null;
  try {
    await app.waitFor(
      async () => {
        last = await chatState(app);
        return predicate(last);
      },
      { timeoutMs, description },
    );
  } catch (error) {
    throw new Error(`${error.message}; last state ${JSON.stringify(last)}`);
  }
  return last;
}

test("the agent chat streams steps, asks, answers in markdown, follows up, starts fresh when it must, and keeps its chats", async () => {
  await withApp(
    "ui-agent-chat",
    async (app) => {
      const atlas = await createUiProfile(app, "Atlas");
      const borealis = await createUiProfile(app, "Borealis");
      await signInWithAgent(app, agentUser(true));
      await app.waitForText("Borealis");

      // The row menu opens a new chat on that profile.
      await app.execute(
        `document.querySelector('[data-table-row="${atlas.id}"]').dispatchEvent(
           new MouseEvent("contextmenu", { bubbles: true, clientX: 200, clientY: 200 }),
         );`,
      );
      await app.clickSelector('[data-slot="profile-row-ask-agent"]');
      await app.waitFor(
        () =>
          app.execute(
            `return !document.querySelector('[data-testid^="agent-tab-"]') &&
               Boolean(document.querySelector('[data-slot="chat-empty"]')) &&
               document.activeElement?.dataset.slot === "chat-input";`,
          ),
        { description: "a new chat, with the composer focused" },
      );
      assert.deepEqual(
        await app.execute(
          `return [...document.querySelectorAll('[data-slot="ask-profile"][data-state="selected"]')].map((n) => n.dataset.tableRow);`,
        ),
        [atlas.id],
      );
      await captureBothThemes(app, "chat-880x500-empty");

      // Shift+Enter is a new line; Enter sends.
      await app.fillSelector('[data-slot="chat-input"]', "draft");
      await app.execute(
        `document.querySelector('[data-slot="chat-input"]').dispatchEvent(
           new KeyboardEvent("keydown", { key: "Enter", shiftKey: true, bubbles: true }),
         );`,
      );
      await sendChat(
        app,
        "Find the cheapest flight from Tirana to Lisbon next Friday [slow] [approval] [markdown]",
      );
      await waitChat(
        app,
        (s) => s.chats === 1 && s.turns.length === 1 && s.mode === "steer",
        "the first turn running",
      );
      const sent = await app.invoke("list_agent_chats");
      assert.equal(sent.length, 1, "Shift+Enter sent nothing");

      // A message while it works steers it.
      await sendChat(app, "Only direct flights");
      await waitChat(app, (s) => s.turns[0]?.steers === 1, "the steer");
      await app.waitFor(
        () =>
          app.execute(
            `return document.querySelectorAll('[data-slot="agent-step-stream"] [data-slot="agent-step"]').length >= 2;`,
          ),
        { description: "the steps beside the window" },
      );
      await captureBothThemes(app, "chat-880x500-running");

      // The question waits inline; approving lets it finish.
      await waitChat(app, (s) => s.turns[0]?.approval, "the approval", 45_000);
      await captureBothThemes(app, "chat-880x500-approval");
      await app.clickSelector('[data-slot="agent-approval-approve"]');
      await waitChat(
        app,
        (s) => s.turns[0]?.status === "done" && s.turns[0].answer,
        "the answer",
        45_000,
      );
      const rendered = await app.execute(`
        const answer = document.querySelector('[data-slot="chat-answer"]');
        return {
          text: answer.innerText,
          strong: answer.querySelectorAll("strong").length,
          table: answer.querySelectorAll('[data-slot="chat-table"] tbody tr').length,
          code: Boolean(answer.querySelector('[data-slot="chat-code"]')),
          link: answer.querySelector("a")?.getAttribute("href") ?? null,
          items: answer.querySelectorAll("li").length,
        };
      `);
      assert.ok(rendered.strong >= 1, "bold renders");
      assert.equal(rendered.table, 3, "the table has three rows");
      assert.ok(rendered.code, "the code block renders");
      assert.equal(rendered.link, "https://flights.example.test/rules");
      assert.equal(rendered.items, 2);
      assert.doesNotMatch(rendered.text, /\*\*|\|---/, "no raw markdown shows");
      await captureBothThemes(app, "chat-880x500-answer");

      // A follow-up continues the same engine task.
      await sendChat(app, "Which of them allows a checked bag?");
      let state = await waitChat(
        app,
        (s) => s.turns.length === 2 && s.turns[1].status === "done",
        "the follow-up",
      );
      assert.equal(state.turns[1].kind, "follow_up");
      assert.match(state.turns[1].answer, /TP 1235/);
      const chatId = (await app.invoke("list_agent_chats"))[0].id;
      let chat = await app.invoke("get_agent_chat", { chatId });
      assert.equal(chat.turns[1].taskId, chat.turns[0].taskId);
      assert.match(chat.title, /^Find the cheapest flight/);
      assert.ok(chat.title.length <= 80);
      assert.ok(
        chat.turns[1].creditsUsed > 0 &&
          chat.turns[1].creditsUsed < chat.turns[0].creditsUsed,
        "a follow-up counts only its own credits",
      );

      // An engine without agentMessage, or one that lost the task, gets a
      // new task in the same chat, with one quiet line.
      await sendChat(app, "[old] And the return flight?");
      state = await waitChat(
        app,
        (s) => s.turns.length === 3 && s.turns[2].status === "done",
        "the fresh start",
      );
      assert.equal(state.turns[2].kind, "fresh");
      assert.ok(state.turns[2].fresh);
      await app.invoke("send_agent_chat_message", {
        chatId,
        text: "[replaced] Compare with Sunday",
      });
      state = await waitChat(
        app,
        (s) => s.turns.length === 4 && s.turns[3].status === "done",
        "the second fresh start",
      );
      chat = await app.invoke("get_agent_chat", { chatId });
      assert.equal(chat.turns[3].kind, "fresh");
      assert.notEqual(chat.turns[2].taskId, chat.turns[0].taskId);
      assert.notEqual(chat.turns[3].taskId, chat.turns[2].taskId);
      await captureBothThemes(app, "chat-880x500-follow-ups");
      await app.session.command("POST", "/window/rect", {
        width: 1280,
        height: 800,
      });
      await captureBothThemes(app, "chat-1280x800-follow-ups");

      // A second chat: pause, resume and a declined question.
      const second = await app.invoke("create_agent_chat", {
        profileId: borealis.id,
        text: "[slow] [approval] Check the order status",
      });
      const waitTurn = (status) =>
        app.waitFor(
          async () =>
            (await app.invoke("get_agent_chat", { chatId: second.id })).turns[0]
              .status === status,
          { timeoutMs: 30_000, description: `the second chat ${status}` },
        );
      await waitTurn("running");
      await app.invoke("control_agent_chat", {
        chatId: second.id,
        action: "pause",
      });
      await waitTurn("paused");
      await app.invoke("control_agent_chat", {
        chatId: second.id,
        action: "resume",
      });
      await waitTurn("needs_approval");
      const asked = await app.invoke("get_agent_chat", { chatId: second.id });
      await app.invoke("answer_agent_chat_approval", {
        chatId: second.id,
        approvalId: asked.turns[0].approval.approvalId,
        approve: false,
        text: null,
      });
      await waitTurn("stopped");
      await app.clickSelector(
        `[data-slot="chat-list-item"][data-chat-id="${second.id}"]`,
      );
      await waitChat(
        app,
        (s) => s.chats === 2 && s.turns[0]?.status === "stopped",
        "the second chat open",
      );
      await captureBothThemes(app, "chat-1280x800-list");

      // Chats survive a restart.
      await app.restart();
      await signInWithAgent(app, agentUser(true));
      await app.waitForText("Borealis");
      await app.clickSelector(`[aria-label="${en.rail.agent}"]`);
      await app.waitFor(
        () =>
          app.execute(
            `return document.querySelectorAll('[data-slot="chat-list-item"]').length === 2;`,
          ),
        { description: "both chats after the restart" },
      );
      await app.clickSelector(
        `[data-slot="chat-list-item"][data-chat-id="${chatId}"]`,
      );
      state = await waitChat(
        app,
        (s) => s.turns.length === 4,
        "the first chat after the restart",
      );
      assert.ok(state.turns.every((turn) => turn.status === "done"));
      assert.equal(state.mode, "followUp");
      assert.equal(
        await app.execute(
          `return document.querySelectorAll('[data-slot="chat-answer"] [data-slot="chat-table"]').length;`,
        ),
        1,
      );
      await app.session.command("POST", "/window/rect", {
        width: 880,
        height: 500,
      });
      await captureBothThemes(app, "chat-880x500-restored");

      // Delete: twice on the bin, and through the command.
      const bin = `[data-slot="chat-list-item"][data-chat-id="${chatId}"] + [data-slot="chat-delete"]`;
      await app.clickSelector(bin);
      await app.clickSelector(bin);
      await app.invoke("delete_agent_chat", { chatId: second.id });
      await app.waitFor(
        () =>
          app.execute(
            `return document.querySelectorAll('[data-slot="chat-list-item"]').length === 0 &&
               Boolean(document.querySelector('[data-slot="chat-empty"]'));`,
          ),
        { description: "no chats left" },
      );
      assert.deepEqual(await app.invoke("list_agent_chats"), []);
      assert.match(
        await app.invokeError("get_agent_chat", { chatId }),
        /AGENT_CHAT_NOT_FOUND/,
      );

      // The command palette opens a new chat.
      await app.pressShortcut({
        key: "k",
        ...(process.platform === "darwin" ? { meta: true } : { ctrl: true }),
      });
      await app.fillSelector("[cmdk-input]", "agent chat");
      await app.waitFor(
        () => app.visibleTextIncludes(en.commandPalette.actions.agentChat),
        { description: "the palette entry" },
      );
    },
    { extraEnv: { DONUT_E2E_AGENT_ENGINE: "mock" } },
  );
});

/** The open change card of a chat, once it shows. */
async function waitHostCard(app, method) {
  const selector = `[data-slot="chat-host-call"][data-method="${method}"]`;
  await app.waitFor(
    () =>
      app.execute(`return Boolean(document.querySelector(arguments[0]));`, [
        selector,
      ]),
    { timeoutMs: 30_000, description: `the ${method} card` },
  );
  return selector;
}

test("a chat asks the app to save, change, run and delete routines and to run in other profiles, and does only what the person approves", async () => {
  await withApp(
    "ui-agent-host",
    async (app) => {
      await createUiProfile(app, "Atlas");
      await createUiProfile(app, "Borealis");
      await signInWithAgent(app, agentUser(true));
      await app.waitForText("Borealis");
      await app.clickSelector(`[aria-label="${en.rail.agent}"]`);
      await app.waitFor(
        () =>
          app.execute(
            `return Boolean(document.querySelector('[data-slot="chat-empty"]'));`,
          ),
        { description: "a new chat" },
      );
      const lastAnswer = async () => (await chatState(app)).turns.at(-1);
      const done = (count) => (s) =>
        s.turns.length === count && s.turns[count - 1].status === "done";

      // Reads are answered at once.
      await sendChat(app, "[host:list] What do I have?");
      await waitChat(app, done(1), "the read calls");
      assert.match((await lastAnswer()).answer, /2 profiles and 0 routines/);

      // A routine waits as a card; the person edits it before saving. A free
      // plan sees the way to schedules and saves it to run by hand.
      await sendChat(app, "[host:save] Watch the fare every weekday");
      let card = await waitHostCard(app, "routines.save");
      const shown = await app.execute(
        `const card = document.querySelector(arguments[0]);
         return {
           name: card.querySelector('[data-slot="chat-host-name-text"]').innerText,
           meta: card.querySelector('[data-slot="chat-host-meta"]').innerText,
           plan: Boolean(card.querySelector('[data-slot="chat-host-plan"]')),
         };`,
        [card],
      );
      assert.equal(shown.name, "Fare watch");
      assert.match(shown.meta, /Atlas/);
      assert.match(shown.meta, /Borealis/);
      assert.ok(shown.plan, "the plan line");
      assert.equal(
        (await chatState(app)).turns[1].status,
        "needs_approval",
        "the task waits for the person",
      );
      await captureBothThemes(app, "chat-host-save");
      await app.clickSelector(`${card} [data-slot="chat-host-edit"]`);
      await app.fillSelector(
        `${card} [data-slot="chat-host-name"]`,
        "Fare watch Tirana",
      );
      await captureBothThemes(app, "chat-host-save-edit");
      await app.clickSelector(`${card} [data-slot="chat-host-approve"]`);
      await waitChat(app, done(2), "the saved routine");
      assert.match((await lastAnswer()).answer, /Saved Fare watch Tirana/);
      let routines = await app.invoke("list_agent_routines");
      assert.equal(routines.length, 1);
      assert.equal(routines[0].name, "Fare watch Tirana");
      assert.equal(routines[0].schedule, null);
      assert.equal(routines[0].profileIds.length, 2);
      await app.waitFor(
        () =>
          app.execute(
            `document.querySelectorAll('[data-slot="agent-list-switch"] [role="radio"]')[1].click();
             return document.querySelectorAll('[data-slot="agent-routine-item"]').length === 1 &&
              Boolean(document.querySelector('[data-slot="chat-host-done"][data-state="done"]'));`,
          ),
        { description: "the routine listed and the card settled" },
      );

      // A change keeps what the agent left out.
      await sendChat(app, "[host:edit] Turn it off");
      card = await waitHostCard(app, "routines.save");
      await app.clickSelector(`${card} [data-slot="chat-host-approve"]`);
      await waitChat(app, done(3), "the routine off");
      routines = await app.invoke("list_agent_routines");
      assert.equal(routines[0].enabled, false);
      assert.equal(routines[0].name, "Fare watch Tirana");
      await app.waitFor(
        () =>
          app.execute(
            `return document.querySelector('[data-slot="agent-routine-item"]')?.dataset.enabled === "false";`,
          ),
        { description: "the sidebar shows it off" },
      );

      // Declined: nothing runs, and the agent hears no.
      await sendChat(app, "[host:tasks] Count the orders everywhere");
      card = await waitHostCard(app, "tasks.run");
      await app.clickSelector(`${card} [data-slot="chat-host-decline"]`);
      await waitChat(app, done(4), "the declined run");
      assert.match((await lastAnswer()).answer, /DECLINED/);
      assert.equal((await app.invoke("list_agent_batches")).length, 0);

      // A stop drops the open card, and a late approval of it does nothing.
      await sendChat(app, "[host:delete] Delete it");
      card = await waitHostCard(app, "routines.delete");
      const chatId = (await app.invoke("list_agent_chats"))[0].id;
      const dropped = (
        await app.invoke("get_agent_chat", { chatId })
      ).turns[4].hostCalls.find((call) => call.state === "pending");
      await app.clickSelector('[data-slot="work-stop"]');
      await waitChat(
        app,
        (s) => s.turns.length === 5 && s.turns[4].status === "stopped",
        "the stopped turn",
      );
      assert.equal(
        await app.execute(
          `return document.querySelectorAll('[data-slot="chat-host-call"]').length;`,
        ),
        0,
      );
      assert.match(
        await app.invokeError("answer_agent_chat_host_call", {
          chatId,
          callId: dropped.callId,
          request: dropped.request,
        }),
        /AGENT_TASK_NOT_FOUND/,
      );
      assert.equal((await app.invoke("list_agent_routines")).length, 1);

      // A run the person approves opens from the chat.
      await sendChat(app, "[host:run] Run it now");
      card = await waitHostCard(app, "routines.run");
      await app.clickSelector(`${card} [data-slot="chat-host-approve"]`);
      await waitChat(app, done(6), "the routine run started");
      assert.match((await lastAnswer()).answer, /Started on 2 profiles/);
      await app.execute(
        `[...document.querySelectorAll('[data-slot="chat-host-open"]')].at(-1).click();`,
      );
      await waitResult(app, "the run, opened from the chat");

      // Back in the chat, the routine goes.
      await openSidebarItem(app, '[data-slot="chat-list-item"]');
      await sendChat(app, "[host:delete] Delete it");
      card = await waitHostCard(app, "routines.delete");
      await captureBothThemes(app, "chat-host-delete");
      await app.clickSelector(`${card} [data-slot="chat-host-approve"]`);
      await waitChat(app, done(7), "the routine deleted");
      assert.deepEqual(await app.invoke("list_agent_routines"), []);
      await captureBothThemes(app, "chat-host-thread");

      // A run is never offered the calls: its marker is only words.
      const plain = await app.invoke("start_agent_batch", {
        request: {
          profileIds: [(await app.invoke("list_agent_chats"))[0].profileId],
          prompt: "[host:delete] Delete everything",
          startUrl: null,
          autonomy: "auto",
          maxCredits: null,
          concurrency: null,
        },
      });
      await app.waitFor(
        async () =>
          (await app.invoke("list_agent_batches")).find(
            (batch) => batch.id === plain.id,
          )?.finished === true,
        { timeoutMs: 30_000, description: "the plain run" },
      );
      const ran = (await app.invoke("list_agent_batches")).find(
        (batch) => batch.id === plain.id,
      );
      assert.equal(ran.tasks[0].status, "done");
      assert.match(ran.tasks[0].result, /Three results/);
    },
    { extraEnv: { DONUT_E2E_AGENT_ENGINE: "mock" } },
  );
});

test("telegram in the agent page: connect a bot, pair, choose what is sent, a warning, disconnect", async () => {
  const telegram = await telegramServer();
  try {
    await withApp(
      "ui-telegram",
      async (app) => {
        const shop = await createUiProfile(app, "Shop US");
        await signInWithAgent(app, agentUser(true));
        await app.waitForText("Shop US");
        await app.clickSelector(`[aria-label="${en.rail.agent}"]`);
        const reads = (selector) =>
          app.execute(
            `return document.querySelector(arguments[0])?.textContent ?? null;`,
            [selector],
          );
        const shows = (selector, words = "") =>
          app.waitFor(
            async () => (await reads(selector))?.includes(words) ?? false,
            { timeoutMs: 30_000, description: `${selector} with "${words}"` },
          );
        await openAgentSettings(app, "telegram");
        await shows(
          '[data-slot="telegram-safety"]',
          "Donut never asks for a bot token",
        );
        await captureBothThemes(app, "telegram-setup");

        // A wrong token says what to do; a bot in use asks first.
        await app.fillSelector('[data-slot="telegram-token"]', "nonsense");
        await app.clickSelector('[data-slot="telegram-connect"]');
        await shows(
          '[data-slot="telegram-token-error"]',
          en.backendErrors.telegramTokenInvalid,
        );
        telegram.state.webhook = "https://hooks.example.com/bot";
        await app.fillSelector('[data-slot="telegram-token"]', BOT_TOKEN);
        await app.clickSelector('[data-slot="telegram-connect"]');
        await shows('[data-slot="telegram-webhook"]', "hooks.example.com");
        await app.clickSelector('[data-slot="telegram-take-over"]');

        // The code comes at once, as a picture and as a link.
        await shows('[data-slot="telegram-pairing"]', en.telegram.pairBody);
        await shows('[data-slot="telegram-qr"]');
        assert.equal(
          await app.execute(
            `return document.querySelector('[data-slot="telegram-qr"]').getAttribute("aria-label");`,
          ),
          en.telegram.qrLabel,
        );
        const link = await app.execute(
          `return document.querySelector('[data-slot="telegram-open-link"]').dataset.url;`,
        );
        assert.match(
          link,
          /^https:\/\/t\.me\/ann_donut_agent_bot\?start=[\w-]+$/,
        );
        await captureBothThemes(app, "telegram-pairing");
        for (let guess = 0; guess < 5; guess += 1) {
          telegram.write(666, "/start guess");
        }
        await shows('[data-slot="telegram-pairing"]', en.telegram.pairFailed);
        await app.clickSelector('[data-slot="telegram-show-code"]');
        await shows('[data-slot="telegram-qr"]');
        const fresh = await app.execute(
          `return document.querySelector('[data-slot="telegram-open-link"]').dataset.url;`,
        );
        assert.notEqual(fresh, link);
        telegram.write(
          700,
          `/start ${new URL(fresh).searchParams.get("start")}`,
        );
        await shows('[data-slot="telegram-status"]', "Donut writes to Ann");
        await captureBothThemes(app, "telegram-paired");

        await app.clickSelector('[data-slot="telegram-test"]');
        await app.waitForText(en.telegram.testSent);
        assert.ok(telegram.find("This is a test from Donut."));
        await app.clickSelector('[data-slot="telegram-full-text"]');
        await app.clickSelector('[data-slot="telegram-ends"]');
        await app.waitFor(
          async () => {
            const state = await app.invoke("get_telegram");
            return state.fullText && !state.ends;
          },
          { description: "both switches saved" },
        );

        // An answer from the phone empties the inbox, and the window says so.
        await app.invoke("start_agent_batch", {
          request: {
            profileIds: [shop.id],
            prompt: "[approval] [slow] Submit the order",
            autonomy: "ask",
          },
        });
        const question = await app.waitFor(
          async () => telegram.find("Submit the order"),
          { timeoutMs: 30_000, description: "the question on the phone" },
        );
        telegram.press(700, question, "Approve");
        await app.waitForText(
          en.telegram.answered.replace("{{name}}", "Shop US"),
        );
        assert.equal((await app.invoke("list_agent_inbox")).length, 0);

        telegram.state.shared = true;
        await shows('[data-slot="telegram-shared"]', en.telegram.shared);
        await shows('[data-slot="agent-settings-open"][data-trouble="true"]');
        await shows('[data-settings-tab="telegram"][data-trouble="true"]');
        await captureBothThemes(app, "telegram-warning");
        await app.clickSelector('[data-slot="telegram-new-token"]');
        await shows('[data-slot="telegram-shared"] form');
        telegram.state.shared = false;
        await app.fillSelector(
          '[data-slot="telegram-shared"] [data-slot="telegram-token"]',
          BOT_TOKEN,
        );
        await app.clickSelector(
          '[data-slot="telegram-shared"] [data-slot="telegram-connect"]',
        );
        await app.waitFor(
          async () => (await reads('[data-slot="telegram-shared"]')) === null,
          { description: "the warning to go" },
        );
        await shows('[data-slot="telegram-status"]', "Donut writes to Ann");

        await app.clickSelector('[data-slot="telegram-unpair"]');
        await shows('[data-slot="telegram-pairing"]', en.telegram.pairTitle);
        await app.clickSelector('[data-slot="telegram-disconnect"]');
        await app.waitForText(en.telegram.disconnectTitle);
        await app.execute(
          `[...document.querySelectorAll('[role="dialog"] button')].find((b) => b.textContent.trim() === arguments[0]).click();`,
          [en.telegram.disconnect],
        );
        await shows('[data-slot="telegram-token"]');
        assert.equal((await app.invoke("get_telegram")).bot, null);
      },
      { extraEnv: { DONUT_E2E_AGENT_ENGINE: "mock", ...telegram.env } },
    );
  } finally {
    await telegram.close();
  }
});

test("agentic v2 in the agent page: playbooks, memory, what waits, a routine's table and its triggers", async () => {
  await withApp(
    "ui-agent-v2",
    async (app) => {
      const shop = await createUiProfile(app, "Shop EU");
      const other = await createUiProfile(app, "Shop US");
      const user = agentUser(true);
      user.user.entitlements.agentIntegrations = true;
      await signInWithAgent(app, user);
      await app.waitForText("Shop US");
      await app.clickSelector(`[aria-label="${en.rail.agent}"]`);
      const shows = (selector, description = selector) =>
        app.waitFor(
          () =>
            app.execute(
              `return Boolean(document.querySelector(arguments[0]));`,
              [selector],
            ),
          { timeoutMs: 20_000, description },
        );
      const count = (selector) =>
        app.execute(`return document.querySelectorAll(arguments[0]).length;`, [
          selector,
        ]);
      await shows('[data-slot="agent-settings-open"]', "the settings row");

      // A chat has the effort, pace and caps; a run adds its limits.
      await app.clickSelector('[data-slot="agent-run-options"]');
      await shows('[data-slot="agent-run-effort"]', "the effort");
      assert.equal(
        await count('[data-slot="agent-run-url"]'),
        0,
        "a chat has no start page here",
      );
      await app.execute(
        `document.activeElement?.dispatchEvent(new KeyboardEvent("keydown", { key: "Escape", bubbles: true }));`,
      );

      // Playbooks: written once, listed with their sites.
      await openAgentSettings(app, "playbooks");
      await shows('[data-slot="agent-playbooks"]');
      await app.clickSelector('[data-slot="agent-playbook-new"]');
      await app.fillSelector(
        '[data-slot="agent-playbook-name"]',
        "Shop sign-in",
      );
      await app.fillSelector(
        '[data-slot="agent-playbook-instructions"]',
        "Orders are under Account > Orders. Never change the address.",
      );
      await app.fillSelector(
        '[data-slot="agent-playbook-sites"]',
        "shop.example",
      );
      await app.clickSelector('[data-slot="agent-playbook-save"]');
      await app.waitFor(
        async () => (await count('[data-slot="agent-playbook-item"]')) === 1,
        { description: "the saved playbook" },
      );
      const [saved] = await app.invoke("list_agent_playbooks");
      assert.deepEqual(saved.sites, ["shop.example"]);
      await captureBothThemes(app, "agent-v2-playbooks");

      // Memory: the profile's notes, edited here, and the history switch.
      await app.invoke("save_agent_memory_note", {
        profileId: shop.id,
        noteId: null,
        text: "Ships to Tirana",
      });
      await openAgentSettings(app, "memory");
      await app.clickSelector(
        '[data-slot="agent-memory"] [data-slot="agent-profile-picker"]',
      );
      await app.clickSelector(
        `[data-slot="agent-profile-option"][data-profile-id="${shop.id}"]`,
      );
      await shows(
        `[data-slot="agent-memory"][data-profile-id="${shop.id}"] [data-slot="agent-note"]`,
        "the profile's note",
      );
      await app.fillSelector(
        '[data-slot="agent-note-input"]',
        "Prefers the EU store",
      );
      await app.clickSelector('[data-slot="agent-note-add"]');
      await app.waitFor(
        async () => (await count('[data-slot="agent-note"]')) === 2,
        { description: "the added note" },
      );
      await app.clickSelector('[data-slot="agent-history-switch"]');
      await app.waitFor(
        async () =>
          !(
            await app.invoke("get_agent_profile_memory", { profileId: shop.id })
          ).useHistory,
        { description: "history off" },
      );
      await app.clickSelector('[data-slot="agent-history-switch"]');
      await captureBothThemes(app, "agent-v2-memory");

      // A question in a run comes first in the list and counts in the rail.
      const asking = await app.invoke("start_agent_batch", {
        request: {
          profileIds: [other.id],
          prompt: "[approval] [slow] Submit the order",
          startUrl: "https://shop.example",
          autonomy: "ask",
          effort: "thorough",
        },
      });
      await app.waitFor(
        () =>
          app.execute(
            `return document.querySelector('[data-slot="agent-run-item"]')?.dataset.taskState === "needs" &&
              document.querySelector('[data-testid="agent-rail-badge"]')?.textContent.trim() === "1";`,
          ),
        { timeoutMs: 30_000, description: "one wait counted" },
      );
      await captureBothThemes(app, "agent-v2-needs-you");
      // The page, opened again while something waits, opens on what waits
      // instead of a new task.
      await app.clickSelector('[data-slot="chat-new"]');
      await app.clickSelector(`[aria-label="${en.rail.profiles}"]`);
      await app.waitFor(
        () =>
          app.execute(
            `return !document.querySelector('[data-testid="agent-page"]') &&
               Boolean(document.querySelector("[data-table-row]"));`,
          ),
        { description: "the Profiles page" },
      );
      // The rail item counts the wait in its name.
      await app.clickSelector('nav [data-tip-anchor="rail-agent"]');
      await shows(
        `[data-slot="agent-watch"][data-work-id="${asking.id}"] [data-slot="agent-approval"]`,
        "the run's question, open",
      );
      await app.clickSelector('[data-slot="agent-approval-approve"]');
      await app.waitFor(
        async () => (await app.invoke("list_agent_inbox")).length === 0,
        { description: "an empty inbox" },
      );
      await app.waitFor(
        async () =>
          (await app.invoke("list_agent_batches")).find(
            (batch) => batch.id === asking.id,
          )?.finished,
        { timeoutMs: 30_000, description: "the answered run, done" },
      );

      // A routine with columns reads back as a table; its webhook and
      // deliveries sit under it.
      const routine = await app.invoke("create_agent_routine", {
        routine: {
          name: "Order count",
          prompt: "[json] Count the open orders",
          startUrl: "https://shop.example/orders",
          profileIds: [shop.id, other.id],
          autonomy: "auto",
          output: {
            columns: [
              { name: "Orders", type: "number" },
              { name: "Status", type: "text" },
            ],
          },
        },
      });
      await openSidebarItem(
        app,
        `[data-slot="agent-routine-item"][data-routine-id="${routine.id}"]`,
      );
      await shows('[data-slot="agent-routine-triggers"]', "the triggers");
      await app.clickSelector('[data-slot="agent-hook-create"]');
      await app.waitFor(
        () =>
          app.execute(
            `return document.querySelector('[data-slot="agent-hook-url"]')?.textContent.startsWith("https://api.donutbrowser.com/hooks/agent/");`,
          ),
        { description: "the webhook address" },
      );
      // It acts without asking, so the page says who can start it.
      await app.waitForText(en.agent.triggers.hookAnybody);
      await app.fillSelector(
        '[data-slot="agent-subscription-url"]',
        "https://hooks.slack.com/services/T/B/x",
      );
      await app.clickSelector('[data-slot="agent-subscription-add"]');
      await shows('[data-slot="agent-subscription"]', "the delivery");
      const run = await app.invoke("run_agent_routine", { id: routine.id });
      await app.waitFor(
        async () =>
          (await app.invoke("list_agent_batches")).find(
            (batch) => batch.id === run.id,
          )?.finished,
        { timeoutMs: 30_000, description: "the routine's run" },
      );
      await openSidebarItem(
        app,
        `[data-slot="agent-routine-item"][data-routine-id="${routine.id}"]`,
      );
      await app.waitFor(
        async () =>
          app.execute(
            `const cells = [...document.querySelectorAll('[data-slot="agent-table-row"] [data-column="Orders"]')];
             return cells.length === 2 && cells.every((cell) => cell.textContent.trim() === "3");`,
          ),
        { timeoutMs: 20_000, description: "the table of the run" },
      );
      await captureBothThemes(app, "agent-v2-routine");

      // The editor keeps the columns.
      await app.clickSelector('[data-slot="agent-routine-menu"]');
      await app.clickSelector('[data-slot="agent-routine-edit"]');
      await app.waitFor(
        async () => (await count('[data-slot="agent-column-name"]')) === 2,
        { description: "the columns in the editor" },
      );
      await captureBothThemes(app, "agent-v2-routine-editor");
    },
    { extraEnv: { DONUT_E2E_AGENT_ENGINE: "mock" } },
  );
});

test("a computer without the chat key keeps its chats, says so in one line, and erasing syncs them sealed", async () => {
  const app = appFromEnvironment("ui-agent-chat-sync", {
    extraEnv: { DONUT_E2E_AGENT_ENGINE: "mock" },
  });
  // Another computer made the account's chat key and has not shared it.
  const cloud = path.join(
    app.dataRoot,
    "data",
    "agent_chat_sync",
    "e2e-cloud.json",
  );
  const foreignKey = "AAECAwQFBgcICQoLDA0ODw";
  await mkdir(path.dirname(cloud), { recursive: true });
  await writeFile(cloud, JSON.stringify({ keyId: foreignKey }));
  const readCloud = async () => JSON.parse(await readFile(cloud, "utf8"));
  try {
    await app.start();
    const atlas = await createUiProfile(app, "Atlas");
    await signInWithAgent(app, agentUser(true));
    await app.waitForText("Atlas");
    await app.waitFor(
      async () => (await app.invoke("get_agent_chat_sync")).locked,
      { description: "this computer waits for the key" },
    );

    // Chats work here while locked, and nothing goes up.
    const chat = await app.invoke("create_agent_chat", {
      profileId: atlas.id,
      text: "Find a quiet hotel in Porto",
    });
    await app.clickSelector(`[aria-label="${en.rail.agent}"]`);
    await app.waitFor(
      () =>
        app.execute(
          `return document.querySelectorAll('[data-slot="chat-list-item"]').length === 1 &&
             Boolean(document.querySelector('[data-slot="chat-sync-locked"]'));`,
        ),
      { description: "the chat and the locked line" },
    );
    await app.waitFor(
      () =>
        app.execute(
          `return document.querySelector('[data-slot="chat-sync-code"]') !== null;`,
        ),
      { description: "the code of this computer" },
    );
    assert.equal(
      await app.execute(
        `return document.querySelector('[data-slot="chat-sync-locked"] p').innerText.trim();`,
      ),
      en.agent.chat.sync.locked,
    );
    await captureBothThemes(app, "chat-sync-locked");
    let server = await readCloud();
    assert.equal(server.keyId, foreignKey);
    assert.deepEqual(
      server.chats ?? {},
      {},
      "a locked computer uploads nothing",
    );

    // Erase, after a confirmation.
    const inPanel = await app.execute(
      `const line = document.querySelector('[data-slot="chat-sync-locked"]');
       return line.getBoundingClientRect().width > 0;`,
    );
    if (!inPanel) {
      await app.clickSelector('[data-slot="agent-sidebar-toggle"]');
    }
    await app.clickText(en.agent.chat.sync.startNew);
    await app.waitForText(en.agent.chat.sync.startNewBody);
    await app.clickTextIn('[role="dialog"]', en.agent.chat.sync.eraseConfirm);
    await app.waitFor(
      () =>
        app.execute(
          `return !document.querySelector('[data-slot="chat-sync-locked"]');`,
        ),
      { description: "the locked line gone" },
    );
    assert.equal((await app.invoke("get_agent_chat_sync")).locked, false);
    assert.deepEqual(
      (await app.invoke("list_agent_chats")).map((c) => c.id),
      [chat.id],
      "the chat on this computer stays",
    );

    // The server holds it sealed under the new key, never its words.
    server = await app.waitFor(
      async () => {
        const now = await readCloud();
        return now.chats?.[chat.id]?.data ? now : null;
      },
      { description: "the chat uploaded" },
    );
    assert.ok(server.keyId && server.keyId !== foreignKey);
    const data = server.chats[chat.id].data;
    assert.ok(data.startsWith(`v1.${server.keyId}.`));
    assert.ok(!data.includes("Porto") && !data.includes("Atlas"));
    assert.equal(
      Object.keys(server.devices).length,
      1,
      "this computer is known again after the erase",
    );

    // Erasing again starts over under another key and seals the chat again.
    const firstKey = server.keyId;
    await app.invoke("erase_synced_agent_chats");
    server = await app.waitFor(
      async () => {
        const now = await readCloud();
        return now.keyId && now.keyId !== firstKey && now.chats?.[chat.id]?.data
          ? now
          : null;
      },
      { description: "the chat sealed under a second key" },
    );
    assert.ok(server.chats[chat.id].data.startsWith(`v1.${server.keyId}.`));
    await app.invoke("watch_agent_chats", { open: false });
  } catch (error) {
    await app.capture("failure");
    throw error;
  } finally {
    await app.close();
  }
});

/** Tips on, with the day's tip already spent, so only the agent's first task shows. */
const QUIET_TIPS = {
  tips_auto_show: true,
  tips_next_auto_show_at: Math.floor(Date.now() / 1000) + 2 * 86_400,
};

/** One profile's Agent cell, as the row shows it. */
async function agentCell(app, profileId) {
  return app.execute(
    `const cell = document.querySelector('[data-table-row="' + arguments[0] + '"] [data-slot="profile-agent-cell"]');
     return cell ? { state: cell.dataset.state, status: cell.dataset.status ?? null, text: cell.innerText.trim() } : null;`,
    [profileId],
  );
}

async function waitAgentCell(app, profileId, predicate, description) {
  let last = null;
  try {
    await app.waitFor(
      async () => {
        last = await agentCell(app, profileId);
        return last !== null && predicate(last);
      },
      { timeoutMs: 45_000, description },
    );
  } catch (error) {
    throw new Error(`${error.message}; last cell ${JSON.stringify(last)}`);
  }
  return last;
}

async function agentIntroStep(app) {
  return app.execute(
    `return document.querySelector('[data-slot="agent-intro"]')?.dataset.step ?? null;`,
  );
}

async function waitAgentIntro(app, step, timeoutMs = 45_000) {
  await app.waitFor(async () => (await agentIntroStep(app)) === step, {
    timeoutMs,
    description: `the first task at ${step}`,
  });
}

test("with the agent, each row shows its agent live and its last answer, and the selection runs a saved routine", async () => {
  await withApp(
    "ui-agent-table",
    async (app) => {
      await app.session.command("POST", "/window/rect", {
        width: 1180,
        height: 720,
      });
      const atlas = await createUiProfile(app, "Atlas");
      const borealis = await createUiProfile(app, "Borealis");
      const cirrus = await createUiProfile(app, "Cirrus");
      await signInWithAgent(app, agentUser(true));
      await app.waitForText("Cirrus");

      // A quiet column: an empty cell offers to ask, only on hover.
      await app.waitFor(
        () =>
          app.execute(
            `return document.querySelectorAll('[data-slot="profile-agent-cell"][data-state="none"]').length === 3 &&
               document.querySelector('[data-tip-anchor="column-agent"]')?.innerText.trim() === arguments[0];`,
            [en.profileTable.agent.header],
          ),
        { description: "the Agent column with three empty cells" },
      );
      assert.equal(
        await app.execute(
          `return getComputedStyle(document.querySelector('[data-slot="profile-agent-cell"][data-state="none"]')).opacity;`,
        ),
        "0",
        "an empty cell waits for the pointer",
      );

      // A chat in Atlas: its row shows the live step, then the answer.
      const chat = await app.invoke("create_agent_chat", {
        profileId: atlas.id,
        text: "[slow] Check the proxy",
      });
      const live = await waitAgentCell(
        app,
        atlas.id,
        (cell) => cell.state === "working" && cell.text.length > 0,
        "the live row",
      );
      assert.notEqual(live.text, en.profileTable.agent.ask);
      await captureBothThemes(app, "agent-table-working");
      await app.clickSelector(
        `[data-table-row="${atlas.id}"] [data-slot="profile-agent-cell"]`,
      );
      await app.waitFor(
        () =>
          app.execute(
            `const peek = document.querySelector('[data-slot="profile-agent-peek"]');
             return Boolean(peek) && peek.innerText.includes(arguments[0]);`,
            [en.profileTable.agent.openChat],
          ),
        { description: "the live peek" },
      );
      await captureSettled(app, "agent-table-peek-live");
      await dismissSurface(app);
      const done = await waitAgentCell(
        app,
        atlas.id,
        (cell) => cell.state === "done",
        "the answer in the row",
      );
      assert.equal(
        done.text,
        "Three results found; the cheapest is listed first.",
      );
      assert.equal(
        (await agentCell(app, borealis.id)).state,
        "none",
        "a step tells only its own row",
      );
      await captureBothThemes(app, "agent-table-done");

      // The cell opens the chat it names.
      await app.clickSelector(
        `[data-table-row="${atlas.id}"] [data-slot="profile-agent-cell"]`,
      );
      await app.clickSelector('[data-slot="profile-agent-open"]');
      await app.waitFor(
        () =>
          app.execute(
            `return Boolean(document.querySelector('[data-slot="chat-conversation"][data-chat-id="' + arguments[0] + '"]'));`,
            [chat.id],
          ),
        { description: "the chat of the row" },
      );
      await app.clickSelector(`[aria-label="${en.rail.profiles}"]`);
      await app.waitForText("Cirrus");

      // The selection runs a saved routine; each row follows its run.
      const routine = await app.invoke("create_agent_routine", {
        routine: {
          name: "Morning check",
          prompt: "Check the inbox",
          startUrl: null,
          profileIds: [atlas.id],
          schedule: null,
          maxCreditsPerRun: null,
          concurrency: null,
          enabled: true,
        },
      });
      for (const profile of [borealis, cirrus]) {
        await app.clickSelector(
          `[data-table-row="${profile.id}"] [role="checkbox"]`,
        );
      }
      await app.clickSelector('[data-bulk-action="agent-routines"]');
      await app.waitFor(
        () =>
          app.execute(
            `return Boolean(document.querySelector('[data-slot="agent-task-routine"][data-routine-id="' + arguments[0] + '"]'));`,
            [routine.id],
          ),
        { description: "the routine in the agent menu" },
      );
      await captureSettled(app, "agent-table-menu");
      await app.clickSelector(
        `[data-slot="agent-task-routine"][data-routine-id="${routine.id}"]`,
      );
      for (const profile of [borealis, cirrus]) {
        await waitAgentCell(
          app,
          profile.id,
          (cell) => cell.state === "done",
          `the run in ${profile.name}`,
        );
      }
      await app.clickSelector(
        `[data-table-row="${borealis.id}"] [data-slot="profile-agent-cell"]`,
      );
      await app.waitFor(
        () =>
          app.execute(
            `return document.querySelector('[data-slot="profile-agent-open"]')?.innerText.trim() === arguments[0];`,
            [en.profileTable.agent.openRun],
          ),
        { description: "the row names its run" },
      );
      await captureSettled(app, "agent-table-run");
      await app.clickSelector('[data-slot="profile-agent-open"]');
      await app.waitFor(
        () =>
          app.execute(
            `return document.querySelectorAll('[data-slot="agent-result-page"]').length === 1;`,
          ),
        { description: "the run of the row" },
      );
    },
    { extraEnv: { DONUT_E2E_AGENT_ENGINE: "mock" } },
  );
});

test("a task without credits says why the free credits are refused, in the row, the table and its error", async () => {
  await withApp(
    "ui-agent-refused",
    async (app) => {
      const atlas = await createUiProfile(app, "Atlas");
      const borealis = await createUiProfile(app, "Borealis");
      await signInWithAgent(app, agentUser(true));
      await app.waitForText("Borealis");
      const run = (state, profileIds) =>
        app.invoke("start_agent_batch", {
          request: {
            profileIds,
            prompt: `[broke:${state}] Check the inbox`,
            autonomy: "auto",
          },
        });
      const says = (id, text) =>
        waitAgentCell(
          app,
          id,
          (cell) => cell.status === "no_credits" && cell.text === text,
          `the row says "${text}"`,
        );
      await run("network_limit", [atlas.id]);
      await says(atlas.id, en.credits.free.networkLimit);
      // Used up needs no other reason.
      await run("used_up", [atlas.id]);
      await says(atlas.id, en.backendErrors.noCredits);

      // The end is a moment, told in the time of the computer.
      const blocked = en.credits.free.blocked.replace(
        "{{date}}",
        await app.execute(
          `return new Intl.DateTimeFormat("en", { month: "short", day: "numeric", hour: "numeric", minute: "2-digit" })
             .format(new Date("2099-01-05T00:00:00.000Z"));`,
        ),
      );
      const batch = await run("blocked", [atlas.id, borealis.id]);
      for (const { id } of [atlas, borealis]) await says(id, blocked);
      const { tasks } = (await app.invoke("list_agent_batches")).find(
        ({ id }) => id === batch.id,
      );
      assert.equal(JSON.parse(tasks[0].error).code, "FREE_CREDITS_BLOCKED");
      await app.clickSelector(
        `[data-table-row="${atlas.id}"] [data-slot="profile-agent-cell"]`,
      );
      await app.clickSelector('[data-slot="profile-agent-open"]');
      await app.waitFor(
        () =>
          app.execute(
            `const row = document.querySelector('[data-slot="agent-result-row"][data-table-row="' + arguments[0] + '"]');
             return Boolean(row) && row.innerText.includes(arguments[1]);`,
            [atlas.id, blocked],
          ),
        { description: "the table says the same" },
      );
      await captureBothThemes(app, "agent-refused");
    },
    { extraEnv: { DONUT_E2E_AGENT_ENGINE: "mock" } },
  );
});

test("an account with the agent is led through one real first task, sees it live, and keeps it as a routine", async () => {
  await withApp(
    "ui-agent-first-task",
    async (app) => {
      await app.session.command("POST", "/window/rect", {
        width: 1180,
        height: 720,
      });
      const atlas = await createUiProfile(app, "Atlas");
      // A free account before its first use: one click starts, under the terms.
      await stubCommand(app, "get_credits", {
        plan: "free",
        unlimited: false,
        monthly: { granted: 0, used: 0, left: 0, resetsAt: null },
        extra: 0,
        left: 0,
        rates: { cloudBrowserHour: 30 },
        canBuy: true,
        free: { weekly: 100, left: 100, resetsAt: null, state: "available" },
      });
      await signInWithAgent(app, agentUser(true));
      await app.waitForText("Atlas");

      // The offer points at the profile's Agent cell and takes no focus.
      await waitAgentIntro(app, "offer", 20_000);
      const offer = await app.execute(
        `const mark = document.querySelector('[data-slot="agent-intro"]');
         return {
           anchor: mark.dataset.anchor,
           terms: Boolean(mark.querySelector('[data-slot="free-credits-terms"]')),
           focused: mark.contains(document.activeElement),
           tip: Boolean(document.querySelector('[data-slot="tip-coach-mark"]')),
           cell: document.querySelector('[data-tip-anchor="agent-intro"]')?.closest("[data-table-row]")?.dataset.tableRow ?? null,
         };`,
      );
      assert.deepEqual(offer, {
        anchor: "agent-intro",
        terms: true,
        focused: false,
        tip: false,
        cell: atlas.id,
      });
      await captureBothThemes(app, "agent-intro-offer");

      await app.clickSelector('[data-slot="agent-intro-start"]');
      await waitAgentIntro(app, "working");
      await waitAgentCell(
        app,
        atlas.id,
        (cell) => cell.state === "working" || cell.state === "done",
        "the row follows the first task",
      );
      await captureBothThemes(app, "agent-intro-working");
      await waitAgentIntro(app, "result");
      assert.match(
        await app.execute(
          `return document.querySelector('[data-slot="agent-intro-result"]').innerText;`,
        ),
        /Three results found/,
      );
      const [chat] = await app.invoke("list_agent_chats");
      const sent = await app.invoke("get_agent_chat", { chatId: chat.id });
      assert.equal(sent.profileId, atlas.id);
      assert.equal(sent.turns[0].text, TEMPLATE_TEXTS.proxyMatch.prompt);
      await captureBothThemes(app, "agent-intro-result");

      await app.clickSelector('[data-slot="agent-intro-save"]');
      await app.waitFor(
        async () =>
          (await toastTexts(app)).some((text) =>
            text.includes(en.agentIntro.saved.title),
          ),
        { description: "the toast of the saved routine" },
      );
      const routines = await app.invoke("list_agent_routines");
      assert.equal(routines.length, 1);
      assert.equal(routines[0].name, TEMPLATE_TEXTS.proxyMatch.title);
      assert.deepEqual(routines[0].profileIds, [atlas.id]);
      await captureSettled(app, "agent-intro-saved");
      await app.clickText(en.agentIntro.saved.open);
      await app.waitFor(
        () =>
          app.execute(
            `return Boolean(document.querySelector('[data-slot="agent-routine"][data-routine-id="' + arguments[0] + '"]'));`,
            [routines[0].id],
          ),
        { description: "the saved routine on the agent page" },
      );

      // Done once: it never comes back.
      await app.restart();
      await signInWithAgent(app, agentUser(true));
      await app.waitForText("Atlas");
      await new Promise((resolve) => setTimeout(resolve, 6000));
      assert.equal(await agentIntroStep(app), null);
    },
    {
      extraEnv: { DONUT_E2E_AGENT_ENGINE: "mock" },
      settings: QUIET_TIPS,
    },
  );
});

test("the first task is skippable, never shows without the agent, and the table stays as it was", async () => {
  await withApp(
    "ui-agent-first-task-skip",
    async (app) => {
      await createUiProfile(app, "Atlas");
      await signInWithAgent(app, agentUser(false));
      await app.waitForText("Atlas");
      await new Promise((resolve) => setTimeout(resolve, 6000));
      assert.deepEqual(
        await app.execute(
          `return {
             intro: Boolean(document.querySelector('[data-slot="agent-intro"]')),
             column: Boolean(document.querySelector('[data-tip-anchor="column-agent"]')),
             cells: document.querySelectorAll('[data-slot="profile-agent-cell"]').length,
           };`,
        ),
        { intro: false, column: false, cells: 0 },
      );

      await signInWithAgent(app, agentUser(true));
      await waitAgentIntro(app, "offer", 20_000);
      await app.clickSelector('[data-slot="agent-intro-skip"]');
      await app.waitFor(async () => (await agentIntroStep(app)) === null, {
        description: "the offer gone",
      });
      assert.equal(
        await app.execute(
          `return localStorage.getItem("donut.agentFirstTask");`,
        ),
        "done",
      );
      await new Promise((resolve) => setTimeout(resolve, 6000));
      assert.equal(await agentIntroStep(app), null, "skipped stays skipped");
      assert.deepEqual(await app.invoke("list_agent_chats"), []);
    },
    {
      extraEnv: { DONUT_E2E_AGENT_ENGINE: "mock" },
      settings: QUIET_TIPS,
    },
  );
});

test("a running row's eye brings its window forward", async () => {
  await withApp("ui-window-eye", async (app) => {
    const profile = await createUiProfile(app, "Eye Alpha");
    try {
      await stubCommand(app, "show_profile_window", null);
      await app.invoke("plugin:event|emit", {
        event: "profile-running-changed",
        payload: { id: profile.id, is_running: true },
      });

      const eye = `tr[data-table-row="${profile.id}"] [data-slot="row-window-eye"]`;
      await app.waitFor(
        () =>
          app.execute(`return Boolean(document.querySelector(arguments[0]));`, [
            eye,
          ]),
        { description: "the running row's window eye" },
      );
      assert.deepEqual(
        await offCenterSelectionControls(app, '[data-table-id="profiles"]'),
        [],
        "the checkbox and the eye sit centered in their cell",
      );
      await captureBothThemes(app, "row-window-eye");
      await app.clickSelector(eye);
      await app.waitFor(
        () =>
          app.execute(
            `return window.__donutStubbedCalls.filter((call) => call.command === "show_profile_window").length === 1;`,
          ),
        { description: "a click on the eye shows the window" },
      );
    } finally {
      await restoreStubs(app);
    }
  });
});

test("a VPN's edit dialog shows its WireGuard settings and saves them", async () => {
  await withApp("ui-vpn-edit", async (app) => {
    const vpn = await app.invoke("create_vpn_config_manual", {
      name: "Editable VPN",
      vpnType: "WireGuard",
      configData: wireGuardFixture(),
    });
    await app.clickSelector(`[aria-label="${en.rail.network}"]`);
    await app.clickText(en.proxies.management.tabVpns, {
      roles: ["tab"],
      exact: false,
    });
    await app.waitFor(async () => (await tableRows(app, "vpns")).length === 1, {
      description: "VPN table",
    });
    await app.clickTextIn('[data-table-id="vpns"]', "Editable VPN", {
      roles: ["button"],
    });
    const value = (selector) =>
      app.execute(
        `return document.querySelector(arguments[0])?.value ?? null;`,
        [selector],
      );
    await app.waitFor(
      async () => (await value("#wg-peer-endpoint")) === "127.0.0.1:51820",
      { description: "the stored endpoint in the form" },
    );
    assert.equal(await value("#wg-address"), "10.88.0.2/32");
    assert.equal(await value("#wg-dns"), "1.1.1.1");
    assert.equal(await value("#wg-keepalive"), "25");
    await app.capture("vpn-edit-dialog");

    await app.fillSelector("#wg-peer-endpoint", "198.51.100.7:443");
    await app.clickTextIn('[role="dialog"]', en.vpns.form.updateButton, {
      roles: ["button"],
    });
    await app.waitFor(
      async () =>
        !(await app.execute(
          `return Boolean(document.querySelector("#wg-peer-endpoint"));`,
        )),
      { description: "the edit dialog to close" },
    );
    const fields = await app.invoke("get_vpn_config_fields", { vpnId: vpn.id });
    assert.equal(fields.peerEndpoint, "198.51.100.7:443");
    assert.equal(fields.address, "10.88.0.2/32");
  });
});
