import assert from "node:assert/strict";
import { execFile, execFileSync } from "node:child_process";
import { createHash } from "node:crypto";
import { existsSync } from "node:fs";
import { mkdir, readdir, readFile, stat, writeFile } from "node:fs/promises";
import http from "node:http";
import net from "node:net";
import os from "node:os";
import path from "node:path";
import test from "node:test";
import { promisify } from "node:util";
import en from "../../src/i18n/locales/en.json" with { type: "json" };
import { appFromEnvironment, wayfernTermsPath } from "../lib/app.mjs";
import { CdpClient, scriptLiteral } from "../lib/cdp.mjs";
import {
  cachedFixtureVersion,
  currentHostOs,
  prepareWayfern,
  writeUnpackedExtension,
} from "../lib/fixtures.mjs";
import { mcpClient } from "../lib/mcp.mjs";
import { startModelServer } from "../lib/translation.mjs";

const fixtureUrl = process.env.DONUT_E2E_FIXTURE_URL;

async function request(url, { method = "GET", token, body } = {}) {
  const response = await fetch(url, {
    method,
    headers: {
      ...(token ? { authorization: `Bearer ${token}` } : {}),
      ...(body === undefined ? {} : { "content-type": "application/json" }),
    },
    body: body === undefined ? undefined : JSON.stringify(body),
  });
  const text = await response.text();
  let value = null;
  if (text) {
    try {
      value = JSON.parse(text);
    } catch {
      value = text;
    }
  }
  return { response, value };
}

function processExists(pid) {
  if (!pid) return false;
  try {
    process.kill(pid, 0);
    return true;
  } catch {
    return false;
  }
}

function processCommandLine(pid) {
  assert.ok(Number.isInteger(pid) && pid > 0);
  if (process.platform === "win32") {
    return execFileSync(
      "powershell.exe",
      [
        "-NoProfile",
        "-NonInteractive",
        "-Command",
        `(Get-CimInstance Win32_Process -Filter 'ProcessId = ${pid}').CommandLine`,
      ],
      { encoding: "utf8" },
    );
  }
  return execFileSync("ps", ["-ww", "-p", String(pid), "-o", "command="], {
    encoding: "utf8",
  });
}

async function waitForProcessExit(app, pid) {
  await app.waitFor(() => !processExists(pid), {
    timeoutMs: 20_000,
    description: `Wayfern process ${pid} to exit`,
  });
}

function assertIdleResourceBounds(pid) {
  if (process.platform === "win32") return;
  const output = execFileSync("ps", ["-o", "rss=,%cpu=", "-p", String(pid)], {
    encoding: "utf8",
  }).trim();
  const [rssText, cpuText] = output.split(/\s+/);
  const rssKiB = Number(rssText);
  const cpuPercent = Number(cpuText);
  assert.ok(
    rssKiB > 0 && rssKiB < 2_000_000,
    `Wayfern main process RSS is ${rssKiB} KiB`,
  );
  assert.ok(
    cpuPercent >= 0 && cpuPercent < 200,
    `Wayfern main process CPU is ${cpuPercent}%`,
  );
}

function realWayfernTermsPath() {
  const home = os.homedir();
  return wayfernTermsPath({
    home,
    appData: process.env.APPDATA ?? path.join(home, "AppData", "Roaming"),
    configHome: process.env.XDG_CONFIG_HOME ?? path.join(home, ".config"),
  });
}

async function snapshotFile(file) {
  try {
    const [contents, metadata] = await Promise.all([
      readFile(file),
      stat(file, { bigint: true }),
    ]);
    return {
      exists: true,
      contents: contents.toString("base64"),
      size: metadata.size.toString(),
      mtime: metadata.mtimeNs.toString(),
    };
  } catch (error) {
    if (error.code === "ENOENT") return { exists: false };
    throw error;
  }
}

/**
 * The exit-derived fields `WayfernConfig.location` may hold. Anything else is
 * a device field, and a device field never belongs to the location.
 */
const LOCATION_KEYS = new Set([
  "timezone",
  "timezoneOffset",
  "language",
  "languages",
  "latitude",
  "longitude",
  "accuracy",
]);

/** `fingerprint` is the serialised fingerprint STRING, or null for a fresh one. */
async function createRealProfile(app, version, name, fingerprint = null) {
  return app.invoke("create_browser_profile_new", {
    name,
    browserStr: "wayfern",
    version,
    releaseType: "stable",
    proxyId: null,
    vpnId: null,
    wayfernConfig: {
      fingerprint,
      randomize_fingerprint_on_launch: false,
      geoip: false,
    },
    groupId: null,
    ephemeral: false,
    dnsBlocklist: null,
    launchHook: null,
  });
}

test("real Wayfern fingerprinting, terms, API automation, CDP, cookies, and process cleanup", async () => {
  assert.ok(process.env.WAYFERN_TEST_TOKEN, "WAYFERN_TEST_TOKEN is required");
  const realTermsFile = realWayfernTermsPath();
  const realTermsBefore = await snapshotFile(realTermsFile);
  const localWayfernVersion = cachedFixtureVersion(
    process.env.DONUT_E2E_PROJECT_ROOT,
  );
  const app = appFromEnvironment("browser-wayfern", {
    seedVersionCache: localWayfernVersion ?? false,
    wayfernTermsAccepted: false,
  });
  let cdp;
  let browserPid;
  try {
    const prepared = await prepareWayfern(
      app,
      process.env.DONUT_E2E_PROJECT_ROOT,
    );
    if (!app.session) await app.start();

    assert.equal(await app.invoke("check_wayfern_downloaded"), true);
    assert.equal(await app.invoke("check_wayfern_terms_accepted"), false);
    // The gate is a real modal until the terms are accepted, and acceptance
    // through the bridge (not the dialog's own button) must lift it too: the
    // frontend learns about the marker from the backend's event, not from a
    // restart.
    const termsDialogVisible = () =>
      app.execute(
        `return [...document.querySelectorAll('[role="dialog"]')].some(node => node.textContent.includes(arguments[0]));`,
        [en.wayfernTerms.title],
      );
    await app.waitFor(termsDialogVisible, {
      description: "the Wayfern terms dialog before acceptance",
    });
    await app.invoke("accept_wayfern_terms");
    assert.equal(await app.invoke("check_wayfern_terms_accepted"), true);
    await app.waitFor(async () => !(await termsDialogVisible()), {
      description: "the Wayfern terms dialog to close after acceptance",
    });
    assert.ok(
      (
        await app.invoke("get_downloaded_browser_versions", {
          browserStr: "wayfern",
        })
      ).includes(prepared.version),
    );
    assert.equal(
      await app.invoke("check_browser_exists", {
        browserStr: "wayfern",
        version: prepared.version,
      }),
      true,
    );
    assert.deepEqual(await app.invoke("check_missing_binaries"), []);
    assert.deepEqual(await app.invoke("ensure_all_binaries_exist"), []);
    assert.deepEqual(await app.invoke("ensure_active_browsers_downloaded"), []);
    assert.deepEqual(await app.invoke("get_supported_browsers"), ["wayfern"]);
    assert.equal(
      await app.invoke("is_browser_supported_on_platform", {
        browserStr: "wayfern",
      }),
      true,
    );
    assert.ok(
      (
        await app.invoke("fetch_browser_versions_cached_first", {
          browserStr: "wayfern",
        })
      ).some((item) => item.version === prepared.version),
    );
    assert.ok(
      (
        await app.invoke("fetch_browser_versions_with_count_cached_first", {
          browserStr: "wayfern",
        })
      ).versions.includes(prepared.version),
    );
    // A pinned build is not the published one, and the run is about that build.
    if (prepared.source !== "pinned fixture") {
      // The app's own resolver must agree with the release manifest the harness
      // read when it decided the cached fixture was current. If these two ever
      // diverge, the fixture check compares against a version the app will never
      // ask for, and the suite silently runs an old browser again.
      assert.ok(
        (
          await app.invoke("fetch_browser_versions_with_count", {
            browserStr: "wayfern",
          })
        ).versions.includes(prepared.version),
        "the app must resolve the same published version the fixture was chosen for",
      );
      assert.equal(
        (
          await app.invoke("get_browser_release_types", {
            browserStr: "wayfern",
          })
        ).stable,
        prepared.version,
      );
    }
    assert.match(
      await app.invokeError("cancel_download", {
        browserStr: "wayfern",
        version: prepared.version,
      }),
      /No active download/,
    );

    const sample = await app.invoke("generate_sample_fingerprint", {
      browser: "wayfern",
      version: prepared.version,
      configJson: JSON.stringify({ geoip: false }),
    });
    const fingerprint = JSON.parse(sample.fingerprint);
    assert.ok(
      Object.keys(fingerprint).length >= 10,
      "Wayfern returned an incomplete fingerprint",
    );
    // The browser hands back the profile's identity id. The device itself is a
    // view to show once and discard: the profile stores the id and the exit's
    // location, never the payload.
    assert.equal(
      typeof sample.identity_id,
      "string",
      "identity_id must be present",
    );
    assert.equal(
      sample.identity_baseline,
      undefined,
      "the sample must carry no identity_baseline",
    );
    assert.ok(
      sample.location === null || typeof sample.location === "string",
      "location is the exit-derived JSON object, or null when none resolved",
    );
    if (typeof sample.location === "string") {
      const locationKeys = Object.keys(JSON.parse(sample.location));
      assert.ok(locationKeys.length > 0, "a resolved location is never empty");
      for (const key of locationKeys) {
        assert.ok(
          LOCATION_KEYS.has(key),
          `${key} is a device field and must not travel in the location`,
        );
      }
    }

    const profile = await createRealProfile(
      app,
      prepared.version,
      `Real Wayfern (${prepared.source})`,
    );
    // A profile stores the identity and the location and never the device.
    assert.equal(
      typeof profile.wayfern_config.identity_id,
      "string",
      "a created profile must carry its identity",
    );
    assert.equal(
      profile.wayfern_config.fingerprint,
      undefined,
      "a profile must store no device payload",
    );
    assert.equal(await app.invoke("check_missing_geoip_database"), true);
    assert.equal(await app.invoke("is_geoip_database_available"), false);
    await app.invoke("download_geoip_database");
    assert.equal(await app.invoke("is_geoip_database_available"), true);
    assert.equal(await app.invoke("check_missing_geoip_database"), false);

    // The screen sizes a new profile can have. Android lists none.
    const hostOs =
      { darwin: "macos", win32: "windows" }[process.platform] ?? "linux";
    const screens = await app.invoke("get_wayfern_screen_options", {
      version: prepared.version,
      os: hostOs,
    });
    assert.equal(
      await app.invoke("get_wayfern_screen_options", {
        version: prepared.version,
        os: "android",
      }),
      null,
    );
    assert.ok(
      Array.isArray(screens) && screens.length > 0,
      `the published browser lists screen sizes: ${JSON.stringify(screens)}`,
    );
    for (const size of screens) {
      assert.deepEqual(Object.keys(size).sort(), ["height", "width"]);
      assert.ok(Number.isInteger(size.width) && size.width > 0);
      assert.ok(Number.isInteger(size.height) && size.height > 0);
    }

    // The new-profile form (which needs a downloaded browser and its release
    // types, so it renders here and not in the UI suite): session restore is
    // on by default and the checkbox is a live control. It sits under the
    // collapsed advanced options.
    await app.clickSelector('[aria-label="Profiles"]');
    await app.clickText("New");
    const screenPill = () =>
      app.execute(
        `const pill = document.querySelector("[role='dialog'] #profile-screen");
         return pill ? { busy: pill.getAttribute("aria-busy"), text: pill.textContent } : null;`,
      );
    await app.waitFor(async () => (await screenPill())?.busy === "false", {
      description: "the screen picker with its sizes",
    });
    assert.equal((await screenPill()).text, en.createProfile.screen.anyScreen);
    await app.clickSelector("#profile-screen");
    const firstScreen = en.createProfile.screen.size
      .replace("{{width}}", String(screens[0].width))
      .replace("{{height}}", String(screens[0].height));
    await app.clickText(firstScreen, { roles: ["option"] });
    await app.waitFor(async () => (await screenPill())?.text === firstScreen, {
      description: "the chosen screen on the picker",
    });
    // The closed menu must be gone before the next key: a hidden window runs
    // the end of its exit late, and until then it takes Escape.
    await app.waitFor(
      () =>
        app.execute(
          `return !document.querySelector('[data-slot="popover-content"]');`,
        ),
      { description: "the screen menu to close" },
    );
    await app.clickText(en.createProfile.advancedOptions, {
      roles: ["button"],
    });
    const restoreChecked = () =>
      app.execute(
        `return document.querySelector("#restore-session")?.getAttribute("aria-checked") ?? null;`,
      );
    await app.waitFor(async () => (await restoreChecked()) !== null, {
      description: "the session-restore checkbox in the new-profile form",
    });
    assert.equal(
      await restoreChecked(),
      "true",
      "a new profile must default to continuing its last session",
    );
    await app.clickSelector("#restore-session");
    await app.waitFor(async () => (await restoreChecked()) === "false", {
      description: "the session-restore checkbox to switch off",
    });
    await app.pressShortcut({ key: "Escape" });
    await app.waitFor(
      () =>
        app.execute(
          `return !document.querySelector("[role='dialog'] #restore-session");`,
        ),
      { description: "the new-profile dialog to close" },
    );
    // Closing the form lets its helper browser go; a second release is a no-op.
    await app.invoke("release_wayfern_screen_helper");
    // The created device has the chosen screen. The second size, when there
    // is one, so the default cannot pass.
    const chosen = screens[1] ?? screens[0];
    const minted = JSON.parse(
      (
        await app.invoke("generate_sample_fingerprint", {
          browser: "wayfern",
          version: prepared.version,
          configJson: JSON.stringify({
            geoip: false,
            os: hostOs,
            screen: chosen,
          }),
        })
      ).fingerprint,
    );
    assert.equal(minted.screenWidth, chosen.width);
    assert.equal(minted.screenHeight, chosen.height);
    assert.match(
      await app.invokeError("generate_sample_fingerprint", {
        browser: "wayfern",
        version: prepared.version,
        configJson: JSON.stringify({
          geoip: false,
          os: hostOs,
          screen: { width: 1001, height: 703 },
        }),
      }),
      /WAYFERN_SCREEN_NOT_OFFERED/,
    );

    await app.invoke("update_wayfern_config", {
      profileId: profile.id,
      config: profile.wayfern_config,
    });
    await app.invoke("match_profile_fingerprint_to_exit", {
      profileId: profile.id,
      exitIp: "8.8.8.8",
    });
    // Neither call above sends the identity id back, and both must keep it
    // unchanged: losing it would replace the device and the user's edits. The
    // exit re-match changes only the location and stores the exit's timezone.
    const stored = (await app.invoke("list_browser_profiles")).find(
      (p) => p.id === profile.id,
    );
    assert.equal(
      stored.wayfern_config.identity_id,
      profile.wayfern_config.identity_id,
      "the identity must survive update_wayfern_config and an exit re-match",
    );
    assert.equal(
      stored.wayfern_config.fingerprint,
      undefined,
      "neither call may leave a device payload behind",
    );
    assert.equal(
      typeof JSON.parse(stored.wayfern_config.location).timezone,
      "string",
      "an exit re-match stores the exit's timezone in the location",
    );
    // The session-restore switch is profile configuration and round-trips
    // like the rest of it; `undefined` (the default) reads as on.
    await app.invoke("update_wayfern_config", {
      profileId: profile.id,
      config: {
        ...(await app.invoke("list_browser_profiles")).find(
          (p) => p.id === profile.id,
        ).wayfern_config,
        restore_session: false,
      },
    });
    assert.equal(
      (await app.invoke("list_browser_profiles")).find(
        (p) => p.id === profile.id,
      ).wayfern_config.restore_session,
      false,
      "restore_session must persist through update_wayfern_config",
    );

    // The persona the browser will offer in its fill menu: stable for this
    // profile, unique to it, and never empty.
    const persona = await app.invoke("get_profile_persona", {
      profileId: profile.id,
    });
    assert.ok(
      persona.length >= 8,
      "a persona carries the fields to fill a form",
    );
    assert.deepEqual(
      await app.invoke("get_profile_persona", { profileId: profile.id }),
      persona,
      "the same profile presents the same person every time",
    );
    for (const entry of persona) {
      assert.ok(entry.id && entry.label && entry.value.trim());
    }
    const email = persona.find((entry) => entry.id === "email");
    assert.match(email.value, /@/);
    assert.match(
      await app.invokeError("get_profile_persona", {
        profileId: "00000000-0000-0000-0000-000000000000",
      }),
      /PROFILE_NOT_FOUND/,
    );
    // An edit replaces one value and leaves the rest as they were.
    await app.invoke("update_wayfern_config", {
      profileId: profile.id,
      config: {
        ...(await app.invoke("list_browser_profiles")).find(
          (p) => p.id === profile.id,
        ).wayfern_config,
        persona: JSON.stringify([
          { id: "email", label: "Email", value: "someone@example.com" },
        ]),
      },
    });
    const edited = await app.invoke("get_profile_persona", {
      profileId: profile.id,
    });
    assert.equal(
      edited.find((entry) => entry.id === "email").value,
      "someone@example.com",
    );
    assert.equal(
      edited.find((entry) => entry.id === "full_name").value,
      persona.find((entry) => entry.id === "full_name").value,
      "an edit to one field must not redraw the others",
    );
    // What "reset to generated" shows: the person before any edit.
    assert.deepEqual(
      await app.invoke("get_profile_persona", {
        profileId: profile.id,
        derivedOnly: true,
      }),
      persona,
    );

    // Pre-launch gate: local-only checks that must answer without starting a
    // proxy, an Xray worker or the browser.
    const checks = await app.invoke("get_profile_pre_launch_checks", {
      profileId: profile.id,
    });
    assert.ok(Array.isArray(checks.vpn_extensions));
    assert.equal(
      typeof checks.scan_state,
      "string",
      "the scan must report whether it saw the whole profile",
    );
    assert.equal(typeof checks.consistency, "object");
    assert.equal(typeof checks.exit_measurement_unreliable, "boolean");
    // A profile with no proxy or VPN has no route to check before launch.
    assert.equal(checks.route_unreachable, null);
    // The third consistency state: what no probe can ever verify for this
    // profile. Reported so a launch that compared nothing is never rendered as
    // a launch that compared everything and agreed.
    assert.ok(
      Array.isArray(checks.exit_unverified),
      "the pre-launch report must say what it cannot verify",
    );
    assert.ok(
      Array.isArray(checks.consistency.unverified),
      "a consistency result must carry the dimensions nothing compared",
    );
    // This profile has no VPN extension, so nothing may block its launch.
    assert.equal(
      checks.vpn_extensions.length,
      0,
      "a clean profile must not report a VPN extension",
    );
    assert.equal(
      checks.consent_token,
      null,
      "a consent token is only minted when a cached mismatch is blocking",
    );

    // Extension detection, against manifests written where Chromium puts
    // them. The three cases are the whole point of the classifier: a real VPN
    // is named as one, a known VPN with an unrevealing name is caught by its
    // id, and a download manager holding the same `proxy` permission is
    // reported as a capability and never as a VPN.
    // `DONUTBROWSER_DATA_ROOT` puts the data dir at <dataRoot>/data, so this
    // is app_dirs::profiles_dir() plus the layout Chromium itself uses.
    const extensionsDir = path.join(
      app.dataRoot,
      "data",
      "profiles",
      profile.id,
      "profile",
      "Default",
      "Extensions",
    );
    const seedExtension = async (id, version, manifest) => {
      const dir = path.join(extensionsDir, id, `${version}_0`);
      await mkdir(dir, { recursive: true });
      await writeFile(
        path.join(dir, "manifest.json"),
        JSON.stringify(manifest),
      );
    };
    const IDM_ID = "ngpampappnmepgilojfohadhhmbhlaek";
    const HOTSPOT_SHIELD_ID = "nlbejmccbhkncgokjcmghpfloaajcffj";
    const NAMED_VPN_ID = "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa";
    await seedExtension(IDM_ID, "6.43.1", {
      name: "IDM Integration Module",
      version: "6.43.1",
      description: "Download files with Internet Download Manager",
      permissions: ["downloads", "storage", "proxy", "nativeMessaging"],
    });
    await seedExtension(HOTSPOT_SHIELD_ID, "10.0.0", {
      name: "Hotspot Shield",
      version: "10.0.0",
      permissions: ["proxy"],
    });
    await seedExtension(NAMED_VPN_ID, "1.0.0", {
      name: "Turbo VPN Free",
      version: "1.0.0",
      permissions: ["proxy"],
    });

    const withExtensions = await app.invoke("get_profile_pre_launch_checks", {
      profileId: profile.id,
    });
    const detected = new Map(
      withExtensions.vpn_extensions.map((item) => [item.key, item]),
    );
    assert.equal(detected.size, 3, "every seeded extension must be reported");
    assert.equal(detected.get(`crx:${NAMED_VPN_ID}`).confidence, "confirmed");
    assert.equal(
      detected.get(`crx:${HOTSPOT_SHIELD_ID}`).confidence,
      "confirmed",
      "a known VPN id must be named even when its name gives nothing away",
    );
    assert.equal(
      detected.get(`crx:${IDM_ID}`).confidence,
      "capability",
      "a download manager holding the proxy permission is not a VPN",
    );
    assert.ok(
      detected.get(`crx:${IDM_ID}`).proxy_control,
      "it does still hold the permission, which is why it is listed at all",
    );
    assert.equal(
      withExtensions.exit_measurement_unreliable,
      true,
      "a proxy-capable extension makes the exit measurement a caveat",
    );

    // Acknowledgements are per-profile and must be accepted for both kinds.
    await app.invoke("ack_launch_gate", {
      profileId: profile.id,
      ackFingerprint: false,
      ackExtensionKeys: ["crx:e2e-nonexistent-extension"],
    });
    await app.invoke("ack_launch_gate", {
      profileId: profile.id,
      ackFingerprint: true,
      ackExtensionKeys: [`crx:${IDM_ID}`],
    });
    const afterAck = await app.invoke("get_profile_pre_launch_checks", {
      profileId: profile.id,
    });
    assert.deepEqual(
      afterAck.vpn_extensions.map((item) => item.key).sort(),
      [`crx:${HOTSPOT_SHIELD_ID}`, `crx:${NAMED_VPN_ID}`].sort(),
      "an acknowledged extension stops being reported, the others do not",
    );
    assert.match(
      await app.invokeError("get_profile_pre_launch_checks", {
        profileId: "00000000-0000-0000-0000-000000000000",
      }),
      /PROFILE_NOT_FOUND/,
    );

    const directProfile = (await app.invoke("list_browser_profiles")).find(
      (item) => item.id === profile.id,
    );
    const directLaunch = await app.invoke("launch_browser_profile", {
      profile: directProfile,
      url: `${fixtureUrl}/direct-command`,
    });
    assert.ok(directLaunch.process_id);
    await app.invoke("open_url_with_profile", {
      profileId: profile.id,
      url: `${fixtureUrl}/direct-open`,
    });
    await app.invoke("show_profile_window", { profileId: profile.id });
    const eye = `tr[data-table-row="${profile.id}"] [data-slot="row-window-eye"]`;
    await app.waitFor(
      () =>
        app.execute(`return Boolean(document.querySelector(arguments[0]));`, [
          eye,
        ]),
      { description: "the running row's window eye" },
    );
    await app.clickSelector(eye);
    assert.equal(
      await app.invoke("cancel_profile_launch", { profileId: profile.id }),
      false,
      "nothing is launching",
    );
    const running = await app.invoke("get_profile_activity", {
      profileId: profile.id,
    });
    assert.ok(running.launches >= 1, "the launch is counted");
    assert.ok(running.running_since, "the session is open while it runs");
    await app.invoke("kill_browser_profile", { profile: directLaunch });
    await waitForProcessExit(app, directLaunch.process_id);
    const stopped = await app.invoke("get_profile_activity", {
      profileId: profile.id,
    });
    assert.equal(stopped.launches, running.launches);
    assert.equal(stopped.running_since, undefined, "a stop closes the session");

    const settings = await app.invoke("get_app_settings");
    const saved = await app.invoke("save_app_settings", {
      settings: {
        ...settings,
        api_enabled: true,
        api_port: 0,
        api_token: null,
        onboarding_completed: true,
      },
    });
    const port = await app.invoke("start_api_server", { port: 0 });
    const base = `http://127.0.0.1:${port}`;
    const launched = await request(`${base}/v1/profiles/${profile.id}/run`, {
      method: "POST",
      token: saved.api_token,
      body: { url: `${fixtureUrl}/wayfern`, headless: true },
    });
    assert.equal(launched.response.status, 200, JSON.stringify(launched.value));
    assert.equal(launched.value.headless, true);

    cdp = await CdpClient.connect(launched.value.remote_debugging_port);
    await cdp.waitFor(`document.title === "Donut E2E Browser Fixture"`, {
      description: "fixture page title",
    });
    assert.equal(
      await cdp.evaluate("document.querySelector('#path').textContent"),
      "/wayfern",
    );
    assert.equal(
      await cdp.evaluate(
        "document.querySelector('#fixture-button').click(); document.querySelector('#fixture-button').dataset.clicked",
      ),
      "yes",
    );
    const echo = await cdp.evaluate(
      `fetch(${JSON.stringify(`${fixtureUrl}/api/echo`)}, {
        method: "POST",
        body: "wayfern-cdp-body"
      }).then((response) => response.json())`,
    );
    assert.equal(echo.method, "POST");
    assert.equal(echo.body, "wayfern-cdp-body");
    assert.ok(echo.userAgent.length > 20);
    assert.match(await cdp.evaluate("document.cookie"), /donut_e2e=browser-ok/);

    // A click that only changes the page ends a moment after the click, not
    // at the load timeout; a link click still waits for its load and says so.
    const agentClick = async (locator) => {
      const started = Date.now();
      const answer = await request(
        `${base}/v1/profiles/${profile.id}/agent/click`,
        { method: "POST", token: saved.api_token, body: { locator } },
      );
      assert.equal(answer.response.status, 200, JSON.stringify(answer.value));
      return { ...answer.value, ms: Date.now() - started };
    };
    const inPlace = await agentClick({ role: "button", name: "Clicked" });
    assert.equal(inPlace.navigated, false);
    assert.ok(inPlace.ms < 5000, `an in-place click took ${inPlace.ms} ms`);
    const link = await agentClick({
      role: "link",
      name: "Open the linked page",
    });
    assert.equal(link.navigated, true);
    assert.equal(
      await cdp.evaluate("document.querySelector('#path').textContent"),
      "/linked",
    );

    // The browser's own index never carries `id`, so the page applies this
    // locator; the node a resolution names is the element itself.
    const byIdLocator = {
      attributes: [{ name: "id", value: "fixture-button" }],
    };
    const resolved = await request(
      `${base}/v1/profiles/${profile.id}/agent/resolve-locator`,
      {
        method: "POST",
        token: saved.api_token,
        body: { locator: byIdLocator },
      },
    );
    assert.equal(resolved.response.status, 200, JSON.stringify(resolved.value));
    const resolvedNode = await cdp.command("DOM.describeNode", {
      backendNodeId: resolved.value.backendNodeId,
    });
    assert.equal(resolvedNode.node.nodeName, "BUTTON");
    assert.ok(
      resolvedNode.node.attributes.includes("fixture-button"),
      JSON.stringify(resolvedNode.node),
    );
    const byId = await agentClick(byIdLocator);
    assert.equal(byId.navigated, false);
    assert.equal(
      await cdp.evaluate(
        "document.querySelector('#fixture-button').dataset.clicked",
      ),
      "yes",
    );

    // The MCP browser tools, through the engine an agent reaches over the
    // remote bridge. Each action says where the page is afterwards.
    const { mcp, call, tool, toolJson, toolError } = await mcpClient(
      base,
      saved.api_token,
      profile.id,
    );

    // What a bug report attaches, as an agent reads it: the running profile
    // by alias, never by id, inside the size the agent asked for.
    const { diagnostics } = await toolJson("get_diagnostics", { max_kb: 16 });
    assert.ok(
      diagnostics.startsWith("===== facts =====\n"),
      diagnostics.slice(0, 400),
    );
    assert.match(diagnostics, /^profile-\d+ browser=wayfern .*running=true/m);
    assert.ok(!diagnostics.includes(profile.id));
    assert.ok(Buffer.byteLength(diagnostics) <= 16 * 1024);
    assert.match(
      (await toolError("get_diagnostics", { max_kb: 1 })).message,
      /max_kb/,
    );

    // The device the profile presents, through each way it is read: the
    // fingerprint form, REST and MCP. It is what the running page reports.
    const shown = JSON.parse(
      await app.invoke("get_profile_fingerprint", { profileId: profile.id }),
    );
    assert.ok(Object.keys(shown).length >= 10, JSON.stringify(shown));
    assert.equal(shown.platform, await cdp.evaluate("navigator.platform"));
    assert.equal(
      shown.hardwareConcurrency,
      await cdp.evaluate("navigator.hardwareConcurrency"),
    );
    const restFingerprint = await request(
      `${base}/v1/profiles/${profile.id}/fingerprint`,
      { token: saved.api_token },
    );
    assert.equal(
      restFingerprint.response.status,
      200,
      JSON.stringify(restFingerprint.value),
    );
    assert.deepEqual(JSON.parse(restFingerprint.value.fingerprint), shown);
    assert.deepEqual(
      JSON.parse((await toolJson("get_profile_fingerprint")).fingerprint),
      shown,
    );

    const back = await tool("go_back");
    assert.match(back.text, /^Went back/);
    assert.match(back.text, /Page: Donut E2E Browser Fixture <.*\/wayfern>/);
    assert.equal(
      await cdp.evaluate("document.querySelector('#path').textContent"),
      "/wayfern",
    );

    const scrolled = await toolJson("scroll", { direction: "down" });
    assert.equal(scrolled.moved, true, JSON.stringify(scrolled));
    assert.ok(scrolled.scroll_y > 0);
    assert.equal(scrolled.at_top, false);

    await cdp.evaluate("document.querySelector('#fixture-input').focus()");
    const pressed = await tool("press_key", { key: "Enter" });
    assert.match(pressed.text, /^Pressed Enter/);
    assert.equal(
      await cdp.evaluate(
        "document.querySelector('#fixture-input').dataset.entered",
      ),
      "yes",
    );

    const found = await toolJson("wait_for", { selector: "#fixture-end" });
    assert.equal(found.met, true);
    assert.equal(found.title, "Donut E2E Browser Fixture");
    const missing = await toolJson("wait_for", {
      text: "Text that is never on the fixture",
      timeout_ms: 300,
    });
    assert.equal(missing.met, false);

    // Each listed element carries an id that stays the same while it lives;
    // a batch acts on one by id and reports each step.
    const listing = (await tool("get_interactive_elements")).text;
    const buttonLine = listing
      .split("\n")
      .find((line) => line.includes('id="fixture-button"'));
    const elementId = /^\[\d+ (e\d+)/.exec(buttonLine ?? "")?.[1];
    assert.ok(elementId, listing);
    assert.doesNotMatch(
      (await tool("get_interactive_elements")).text,
      / new[\] ]/,
      "nothing is new on a second listing of the same page",
    );
    await cdp.evaluate(
      "delete document.querySelector('#fixture-button').dataset.clicked; true",
    );
    const batch = await toolJson("run_actions", {
      actions: [
        { tool: "click_by_index", arguments: { element_id: elementId } },
        { tool: "get_page_info" },
      ],
    });
    assert.equal(batch.completed, 2, JSON.stringify(batch));
    assert.equal(batch.stopped, null);
    assert.equal(
      await cdp.evaluate(
        "document.querySelector('#fixture-button').dataset.clicked",
      ),
      "yes",
    );

    // Form tools on a native select and a hidden file input added to the page.
    await cdp.evaluate(`(() => {
      const form = document.createElement('form');
      form.innerHTML = '<label for="fixture-country">Country</label>'
        + '<select id="fixture-country"><option value="">Pick one</option>'
        + '<option value="de">Germany</option><option value="fr">France</option></select>'
        + '<select id="fixture-langs" multiple><option value="en">English</option>'
        + '<option value="de">German</option></select>'
        + '<label id="fixture-upload-label">Attach'
        + '<input id="fixture-file" type="file" style="display: none"></label>';
      document.body.prepend(form);
      const country = form.querySelector('#fixture-country');
      country.addEventListener('change', () => { country.dataset.changed = country.value; });
      form.querySelector('#fixture-file').addEventListener('change', (event) => {
        event.target.dataset.trusted = String(event.isTrusted);
      });
      return true;
    })()`);
    const picked = await toolJson("select_option", {
      selector: "#fixture-country",
      option: "France",
    });
    assert.deepEqual(
      picked.selected.map((option) => option.value),
      ["fr"],
      JSON.stringify(picked),
    );
    assert.equal(picked.changed, true);
    assert.equal(
      await cdp.evaluate(
        "document.querySelector('#fixture-country').dataset.changed",
      ),
      "fr",
    );
    const byLocator = await toolJson("select_option", {
      locator: { attributes: [{ name: "id", value: "fixture-country" }] },
      option: "de",
    });
    assert.equal(byLocator.selected[0].label, "Germany");
    const unchanged = await toolJson("select_option", {
      selector: "#fixture-country",
      option: "Germany",
    });
    assert.equal(unchanged.changed, false);
    const both = await toolJson("select_option", {
      selector: "#fixture-langs",
      options: ["English", "de"],
    });
    assert.deepEqual(
      both.selected.map((option) => option.value),
      ["en", "de"],
    );
    const noSuchOption = await toolError("select_option", {
      selector: "#fixture-country",
      option: "Mars",
    });
    assert.match(noSuchOption.message, /No option matches.*Germany/s);
    const notSelect = await toolError("select_option", {
      selector: "#fixture-button",
      option: "x",
    });
    assert.match(notSelect.message, /not a <select>/);

    const uploaded = await toolJson("file_upload", {
      selector: "#fixture-upload-label",
      files: [{ name: "notes.txt", text: "Donut upload" }],
    });
    assert.deepEqual(uploaded.files, [{ name: "notes.txt", bytes: 12 }]);
    assert.equal(
      await cdp.evaluate(
        "document.querySelector('#fixture-file').files[0].text()",
      ),
      "Donut upload",
    );
    assert.equal(
      await cdp.evaluate(
        "document.querySelector('#fixture-file').dataset.trusted",
      ),
      "true",
      "the page sees the files arrive as a person's pick",
    );
    const replaced = await toolJson("file_upload", {
      selector: "#fixture-file",
      files: [
        {
          name: "bytes.bin",
          content_base64: Buffer.from([0, 1, 2]).toString("base64"),
        },
      ],
    });
    assert.deepEqual(replaced.files, [{ name: "bytes.bin", bytes: 3 }]);
    const stagedUploads = path.join(
      app.dataRoot,
      "cache",
      "agent-uploads",
      profile.id,
    );
    assert.equal(existsSync(stagedUploads), true);
    const oneFileOnly = await toolError("file_upload", {
      selector: "#fixture-file",
      files: [
        { name: "a.txt", text: "a" },
        { name: "b.txt", text: "b" },
      ],
    });
    assert.match(oneFileOnly.message, /takes one file/);

    // Downloads: what the page saved, without a path on this computer.
    const firstList = await call("list_downloads", {});
    assert.equal(firstList.error, undefined, JSON.stringify(firstList));
    const firstDownloads = JSON.parse(firstList.result.content[0].text);
    assert.deepEqual(Object.keys(firstDownloads).sort(), [
      "awaiting",
      "downloads",
      "truncated",
    ]);
    await cdp.evaluate(`(() => {
      const link = document.createElement('a');
      link.href = '/download/donut-report.bin';
      link.download = 'donut-report.bin';
      document.body.append(link);
      link.click();
    })()`);
    let lastListed = null;
    const listedWhere = async (match, description) =>
      app
        .waitFor(
          async () => {
            lastListed = await toolJson("list_downloads");
            return lastListed.downloads.find(match) ?? null;
          },
          { timeoutMs: 15_000, description },
        )
        .catch((error) => {
          throw new Error(`${error.message}: ${JSON.stringify(lastListed)}`);
        });
    const started = await listedWhere(
      (download) => download.file_name === "donut-report.bin",
      "the started download",
    );
    // The browser asks where to save and waits for that answer; the agent
    // gives it as a name, and the file goes in the suggested folder.
    assert.equal(started.awaiting, "location", JSON.stringify(started));
    assert.equal(lastListed.awaiting, 1, JSON.stringify(lastListed));
    assert.deepEqual(
      (await toolJson("list_downloads", { awaiting_only: true })).downloads.map(
        (download) => download.id,
      ),
      [started.id],
    );
    const decided = await tool("confirm_download", {
      id: started.id,
      accept: true,
      file_name: "donut-saved.bin",
    });
    assert.match(decided.text, /list_downloads/);
    const finished = await listedWhere(
      (download) =>
        download.id === started.id && download.state === "completed",
      "the saved download",
    );
    assert.equal(finished.file_name, "donut-saved.bin");
    assert.equal(finished.received_bytes, 15);
    assert.equal(typeof finished.tab_id, "string");
    assert.equal(finished.awaiting, undefined);
    for (const key of Object.keys(finished)) {
      assert.ok(
        [
          "id",
          "url",
          "file_name",
          "state",
          "received_bytes",
          "total_bytes",
          "tab_id",
        ].includes(key),
        `${key} must not reach the agent`,
      );
    }
    const nothingToDecide = await call("confirm_download", {
      id: finished.id,
      accept: true,
    });
    assert.ok(nothingToDecide.error, JSON.stringify(nothingToDecide));
    assert.equal(nothingToDecide.error.data, undefined);
    const pathRefused = await call("confirm_download", {
      id: "none",
      accept: true,
      file_name: "../escape.bin",
    });
    assert.equal(pathRefused.error?.code, -32602, JSON.stringify(pathRefused));

    // Network capture: what the page fetches, with its bodies and without its
    // credentials, and nothing while the person holds the profile.
    const capture = await toolJson("start_network_capture");
    assert.equal(capture.capturing, true, JSON.stringify(capture));
    assert.ok(capture.tabs >= 1, JSON.stringify(capture));
    assert.equal(
      (await toolJson("start_network_capture")).already_running,
      true,
    );
    const echoBody = JSON.stringify({ hello: "capture" });
    await cdp.evaluate(
      `fetch('/api/echo?capture=1', { method: 'POST', headers: { 'content-type': 'application/json', authorization: 'Bearer e2e-secret' }, body: ${JSON.stringify(echoBody)} }).then((response) => response.text())`,
    );
    const echoed = await app.waitFor(
      async () => {
        const listed = await toolJson("list_network_requests", {
          url_contains: "/api/echo?capture=1",
        });
        const entry = listed.requests[0];
        return entry?.body === "kept" ? entry : null;
      },
      { timeoutMs: 10_000, description: "the captured echo request" },
    );
    assert.equal(echoed.method, "POST");
    assert.equal(echoed.status, 200);
    assert.equal(echoed.type, "Fetch");
    const captured = await toolJson("get_network_request", {
      request_id: echoed.id,
    });
    assert.equal(captured.post_data, echoBody);
    assert.equal(JSON.parse(captured.body.text).body, echoBody);
    const header = (headers, name) =>
      Object.entries(headers).find(([key]) => key.toLowerCase() === name)?.[1];
    assert.equal(
      header(captured.request_headers, "authorization"),
      "[redacted]",
    );
    const setCookie = header(captured.response_headers, "set-cookie");
    assert.ok(setCookie === undefined || setCookie === "[redacted]", setCookie);
    const byBody = await toolJson("list_network_requests", {
      body_contains: "CAPTURE",
      type: "fetch",
    });
    assert.ok(
      byBody.requests.some((entry) => entry.id === echoed.id),
      JSON.stringify(byBody),
    );
    await app.invoke("take_over_profile", {
      profileId: profile.id,
      note: null,
    });
    await cdp.evaluate(
      "fetch('/api/echo?while-held=1').then((response) => response.text())",
    );
    // The capture reads the browser's events on its own task.
    await new Promise((resolve) => setTimeout(resolve, 500));
    await app.invoke("hand_back_profile", {
      profileId: profile.id,
      note: null,
    });
    const whileHeld = await toolJson("list_network_requests", {
      url_contains: "while-held",
    });
    assert.equal(whileHeld.requests.length, 0, JSON.stringify(whileHeld));
    assert.ok(whileHeld.withheld >= 1, JSON.stringify(whileHeld));
    assert.equal((await toolJson("stop_network_capture")).stopped, true);
    assert.equal(
      (await toolError("list_network_requests")).data.code,
      "NETWORK_CAPTURE_NOT_RUNNING",
    );
    // Left running, so the browser's stop is what ends it.
    await toolJson("start_network_capture");

    const shot = await tool("screenshot");
    assert.equal(shot.mimeType, "image/jpeg");
    const jpeg = Buffer.from(shot.data, "base64");
    assert.equal(jpeg.readUInt16BE(0), 0xffd8, "a JPEG by default");

    const visited = await tool("navigate", { url: `${fixtureUrl}/again` });
    assert.match(visited.text, /Page: Donut E2E Browser Fixture <.*\/again>/);

    // A running browser is taken over as it is: a second run hands back the
    // same DevTools port with the URL in a new tab, and never restarts it.
    const takeover = await request(`${base}/v1/profiles/${profile.id}/run`, {
      method: "POST",
      token: saved.api_token,
      body: { url: `${fixtureUrl}/taken-over` },
    });
    assert.equal(takeover.response.status, 200, JSON.stringify(takeover.value));
    assert.equal(takeover.value.attached, true);
    assert.equal(
      takeover.value.remote_debugging_port,
      launched.value.remote_debugging_port,
    );
    const listed = await toolJson("list_tabs");
    const takenTab = listed.tabs.find((tab) => tab.url.endsWith("/taken-over"));
    assert.ok(takenTab, JSON.stringify(listed));
    assert.equal(
      takenTab.selected,
      true,
      "the new tab is the one the tools drive",
    );
    const otherTab = listed.tabs.find((tab) => tab.id !== takenTab.id);
    const switched = await toolJson("switch_tab", { tab_id: otherTab.id });
    assert.equal(switched.selected, true);
    assert.match((await tool("get_page_info")).text, /again/);
    await tool("close_tab", { tab_id: takenTab.id });
    assert.equal(
      (await toolJson("list_tabs")).tabs.some((tab) => tab.id === takenTab.id),
      false,
    );

    const runningProfile = (await app.invoke("list_browser_profiles")).find(
      (item) => item.id === profile.id,
    );
    browserPid = runningProfile.process_id;
    assert.equal(
      await app.invoke("check_browser_status", { profile: runningProfile }),
      true,
    );
    assertIdleResourceBounds(browserPid);
    if (process.platform !== "win32") {
      const command = execFileSync(
        "ps",
        ["-ww", "-o", "command=", "-p", String(browserPid)],
        {
          encoding: "utf8",
        },
      );
      assert.match(
        command,
        new RegExp(app.dataRoot.replace(/[.*+?^${}()|[\]\\]/g, "\\$&")),
      );
      // An automation run starts clean: it never reopens a person's session.
      assert.doesNotMatch(command, /--restore-last-session/);
      assert.doesNotMatch(command, /--disable-session-crashed-bubble/);
    }

    // The window's DevTools endpoint and network inspector reach the same
    // browser the automation port does, and the capture the agent left
    // running.
    const endpoint = await app.invoke("get_profile_debug_endpoint", {
      profileId: profile.id,
    });
    assert.equal(endpoint.port, launched.value.remote_debugging_port);
    assert.match(
      endpoint.ws_url,
      /^ws:\/\/127\.0\.0\.1:\d+\/devtools\/browser\//,
    );
    const windowCapture = await app.invoke("start_network_capture", {
      profileId: profile.id,
    });
    assert.equal(windowCapture.capturing, true);
    assert.equal(windowCapture.already_running, true);

    const opened = await request(`${base}/v1/profiles/${profile.id}/open-url`, {
      method: "POST",
      token: saved.api_token,
      body: { url: `${fixtureUrl}/opened-via-api` },
    });
    assert.equal(opened.response.status, 200);
    const openedTarget = await app.waitFor(
      async () => {
        const targets = await fetch(
          `http://127.0.0.1:${launched.value.remote_debugging_port}/json`,
        ).then((response) => response.json());
        return (
          targets.find(
            (target) =>
              target.type === "page" && target.url.includes("/opened-via-api"),
          ) ?? false
        );
      },
      { timeoutMs: 20_000, description: "API-opened Wayfern target" },
    );
    // The tab's document request starts before the tab exists as a target, so
    // the capture cannot see it; what the tab sends once it is open is
    // captured, under the tab's own id.
    const openedTab = await CdpClient.connect(
      launched.value.remote_debugging_port,
      { match: (target) => target.id === openedTarget.id },
    );
    try {
      await openedTab.evaluate(
        "fetch('/api/echo?from=opened-via-api').then((response) => response.text())",
      );
    } finally {
      openedTab.close();
    }
    const capturedRequest = await app.waitFor(
      async () => {
        const listed = await app.invoke("list_network_requests", {
          profileId: profile.id,
        });
        assert.equal(listed.capturing, true);
        return (
          listed.requests.find((item) =>
            item.url.includes("/api/echo?from=opened-via-api"),
          ) ?? false
        );
      },
      { timeoutMs: 20_000, description: "captured API-opened request" },
    );
    assert.equal(
      capturedRequest.tab,
      openedTarget.id,
      JSON.stringify(capturedRequest),
    );
    const capturedDetail = await app.invoke("get_network_request", {
      profileId: profile.id,
      requestId: capturedRequest.id,
    });
    assert.equal(capturedDetail.id, capturedRequest.id);
    assert.equal(typeof capturedDetail.request_headers, "object");

    const killed = await request(`${base}/v1/profiles/${profile.id}/kill`, {
      method: "POST",
      token: saved.api_token,
    });
    assert.equal(killed.response.status, 204);
    cdp.close();
    cdp = null;
    await waitForProcessExit(app, browserPid);
    assert.equal(
      existsSync(stagedUploads),
      false,
      "an agent's uploads go with the browser",
    );
    assert.equal(
      (await toolError("list_network_requests")).data.code,
      "NETWORK_CAPTURE_NOT_RUNNING",
    );
    assert.deepEqual(
      await app.invoke("list_network_requests", { profileId: profile.id }),
      { capturing: false },
    );
    assert.deepEqual(
      await app.invoke("stop_network_capture", { profileId: profile.id }),
      { stopped: false },
    );
    const stoppedProfile = (await app.invoke("list_browser_profiles")).find(
      (item) => item.id === profile.id,
    );
    assert.equal(
      await app.invoke("check_browser_status", { profile: stoppedProfile }),
      false,
    );
    assert.equal(
      await app.invoke("get_profile_debug_endpoint", { profileId: profile.id }),
      null,
    );

    const batchProfile = await createRealProfile(
      app,
      prepared.version,
      "Wayfern Batch Automation",
      // The fingerprint STRING, not the envelope `generate_sample_fingerprint`
      // returns it in. `WayfernConfig.fingerprint` is an `Option<String>`
      // (wayfern_manager.rs), so passing `sample` made the whole command fail
      // to deserialise with "invalid type: map, expected a string", before any
      // of the automation this test exists to check could run.
      sample.fingerprint,
    );
    const batchRun = await request(`${base}/v1/profiles/batch/run`, {
      method: "POST",
      token: saved.api_token,
      body: {
        profile_ids: [batchProfile.id],
        url: `${fixtureUrl}/batch`,
        headless: true,
        delay_ms: 0,
        concurrency: 1,
      },
    });
    assert.equal(batchRun.response.status, 200);
    // A profile made from a whole supplied device launches in a batch.
    assert.equal(
      batchRun.value.results[0].ok,
      true,
      batchRun.value.results[0].error,
    );
    const batchCdp = await CdpClient.connect(
      batchRun.value.results[0].remote_debugging_port,
    );
    assert.equal(
      await batchCdp.waitFor("window.__fixtureReady === true"),
      true,
    );
    batchCdp.close();
    const batchStop = await request(`${base}/v1/profiles/batch/stop`, {
      method: "POST",
      token: saved.api_token,
      body: { profile_ids: [batchProfile.id] },
    });
    assert.equal(batchStop.response.status, 200);
    // Stopping is idempotent: a profile that never launched is already
    // stopped, so the batch endpoint reports success either way.
    assert.equal(
      batchStop.value.results[0].ok,
      true,
      `batch stop reported ${JSON.stringify(batchStop.value.results[0])}`,
    );

    // The recipe recorder's refusals: what it will not start on, and that an
    // idle recorder answers rather than throwing. The capture itself is tested
    // where that feature lives.
    assert.deepEqual(await app.invoke("get_recipe_recording"), {
      profile_id: null,
      steps: [],
      recording: false,
    });
    assert.deepEqual(await app.invoke("stop_recipe_recording"), {
      profile_id: null,
      steps: [],
      recording: false,
    });
    assert.match(
      await app.invokeError("start_recipe_recording", {
        profileId: "00000000-0000-0000-0000-000000000000",
      }),
      /PROFILE_NOT_FOUND/,
    );
    assert.match(
      await app.invokeError("start_recipe_recording", {
        profileId: profile.id,
      }),
      /PROFILE_NOT_RUNNING/,
      "a recording needs a live browser to attach to",
    );

    // Export and import: a profile is moved to another machine as one archive
    // and comes back as a NEW profile, owing nothing to the machine that wrote
    // it. Exercised here because this is the suite with a real profile
    // directory to carry.
    const exportPath = path.join(app.dataRoot, "exported.donutprofile");
    const exported = await app.invoke("export_profile", {
      profileId: profile.id,
      destination: exportPath,
      includeData: true,
    });
    assert.equal(exported.profile_name, profile.name);
    assert.equal(exported.browser, "wayfern");
    assert.ok((await stat(exportPath)).size > 0);
    const archivePreview = await app.invoke("preview_profile_archive", {
      path: exportPath,
    });
    assert.equal(archivePreview.manifest.profile_name, profile.name);
    assert.deepEqual(archivePreview.tags, []);
    const importedProfile = await app.invoke("import_profile_archive", {
      path: exportPath,
    });
    assert.notEqual(importedProfile.id, profile.id);
    assert.equal(importedProfile.version, profile.version);
    assert.equal(
      importedProfile.process_id,
      null,
      "an imported profile is not running on this machine",
    );
    assert.equal(
      importedProfile.proxy_id ?? null,
      null,
      "a proxy id belongs to the machine that assigned it",
    );
    assert.equal(
      importedProfile.wayfern_config.identity_id,
      profile.wayfern_config.identity_id,
      "the device travels: the same identity rebuilds the same browser",
    );
    // Twice from one archive gives two profiles, under distinct names.
    const importedAgain = await app.invoke("import_profile_archive", {
      path: exportPath,
    });
    assert.notEqual(importedAgain.id, importedProfile.id);
    assert.notEqual(importedAgain.name, importedProfile.name);
    assert.match(
      await app.invokeError("preview_profile_archive", {
        path: path.join(app.dataRoot, "not-an-archive"),
      }),
      /PROFILE_IMPORT_FAILED/,
    );
    for (const created of [importedProfile, importedAgain]) {
      await app.invoke("delete_profile", {
        profileId: created.id,
        permanent: true,
      });
    }

    // A temporary profile: created over REST for one run, gone once its
    // browser stops. Nothing else in the app removes it, so this is the
    // whole contract an automation client depends on.
    const temporary = await request(`${base}/v1/profiles`, {
      method: "POST",
      token: saved.api_token,
      body: {
        name: "Temporary Run",
        browser: "wayfern",
        version: prepared.version,
        temporary: true,
        tags: ["e2e-rest-tag"],
      },
    });
    assert.equal(
      temporary.response.status,
      200,
      JSON.stringify(temporary.value),
    );
    // Tags given on create are stored, not only echoed: the handler once
    // looked the new profile up by name where an id was needed, and every
    // create with tags answered 500.
    const storedTemporary = await request(
      `${base}/v1/profiles/${temporary.value.profile.id}`,
      { token: saved.api_token },
    );
    assert.deepEqual(storedTemporary.value.profile.tags, ["e2e-rest-tag"]);
    assert.equal(temporary.value.profile.temporary, true);
    assert.equal(
      temporary.value.profile.ephemeral,
      true,
      "a temporary profile keeps its browsing data in memory only",
    );
    const temporaryId = temporary.value.profile.id;
    const temporaryRun = await request(
      `${base}/v1/profiles/${temporaryId}/run`,
      {
        method: "POST",
        token: saved.api_token,
        body: { url: `${fixtureUrl}/temporary`, headless: true },
      },
    );
    assert.equal(
      temporaryRun.response.status,
      200,
      JSON.stringify(temporaryRun.value),
    );
    const temporaryPid = (await app.invoke("list_browser_profiles")).find(
      (item) => item.id === temporaryId,
    )?.process_id;
    assert.ok(
      temporaryPid,
      "the temporary profile must report the browser it started",
    );
    // The browser runs from the profile's RAM directory, and the tools must
    // find it there: they once looked only under the profiles dir.
    const ephemeralPage = await mcp("tools/call", {
      name: "get_page_info",
      arguments: { profile_id: temporaryId },
    });
    assert.notEqual(ephemeralPage.isError, true, JSON.stringify(ephemeralPage));
    assert.match(ephemeralPage.content[0].text, /temporary/);
    await request(`${base}/v1/profiles/${temporaryId}/kill`, {
      method: "POST",
      token: saved.api_token,
    });
    await waitForProcessExit(app, temporaryPid);
    await app.waitFor(
      async () =>
        !(await app.invoke("list_browser_profiles")).some(
          (item) => item.id === temporaryId,
        ),
      { description: "the temporary profile to delete itself" },
    );
    assert.deepEqual(
      (await app.invoke("list_trashed_profiles")).filter(
        (entry) => entry.id === temporaryId,
      ),
      [],
      "a disposable profile must not land in the trash",
    );

    await app.invoke("stop_api_server");
    await app.invoke("delete_profile", { profileId: profile.id });
    await app.invoke("delete_profile", { profileId: batchProfile.id });
  } catch (error) {
    await app.capture("failure");
    throw error;
  } finally {
    cdp?.close();
    if (app.session && browserPid && processExists(browserPid)) {
      const profile = (
        await app.invoke("list_browser_profiles").catch(() => [])
      ).find((item) => item.process_id === browserPid);
      if (profile)
        await app.invoke("kill_browser_profile", { profile }).catch(() => {});
    }
    await app.close();
    assert.deepEqual(
      await snapshotFile(realTermsFile),
      realTermsBefore,
      "the browser suite modified the real Wayfern terms marker",
    );
  }
});

// People install the `donut` command by itself, so an old one must keep working
// with each new app: this runs its commands against the app as it is now.
test("the donut command drives a profile of the app", async () => {
  assert.ok(process.env.WAYFERN_TEST_TOKEN, "WAYFERN_TEST_TOKEN is required");
  const projectRoot = process.env.DONUT_E2E_PROJECT_ROOT;
  const app = appFromEnvironment("browser-donut-command", {
    seedVersionCache: cachedFixtureVersion(projectRoot) ?? false,
    wayfernTermsAccepted: false,
  });
  try {
    await prepareWayfern(app, projectRoot);
    if (!app.session) await app.start();
    if (!(await app.invoke("check_wayfern_terms_accepted"))) {
      await app.invoke("accept_wayfern_terms");
    }
    const settings = await app.invoke("get_app_settings");
    const saved = await app.invoke("save_app_settings", {
      settings: {
        ...settings,
        api_enabled: true,
        api_port: 0,
        api_token: null,
        onboarding_completed: true,
      },
    });
    const port = await app.invoke("start_api_server", { port: 0 });
    const donut = async (...args) => {
      const { stdout } = await promisify(execFile)(
        process.execPath,
        [path.join(projectRoot, "sdk/node/src/cli/main.mts"), ...args],
        {
          env: {
            PATH: process.env.PATH,
            HOME: app.dataRoot,
            DONUT_API_PORT: String(port),
            DONUT_API_KEY: saved.api_token,
          },
        },
      );
      return JSON.parse(stdout);
    };

    assert.equal((await donut("check", "--json")).ready, true);
    const proxy = await donut(
      "proxy",
      "Office",
      "--type",
      "socks5",
      "--host",
      "127.0.0.1",
      "--port",
      "1080",
    );
    assert.ok((await donut("proxies")).some(({ id }) => id === proxy.id));

    const { profile } = await donut(
      "create",
      "Command",
      "--tag",
      "command",
      "--temporary",
    );
    const { profiles } = await donut("profiles", "--tag", "command", "--json");
    assert.deepEqual(
      profiles.map(({ id }) => id),
      [profile.id],
    );
    const run = await donut(
      "run",
      profile.id,
      "--url",
      `${fixtureUrl}/wayfern`,
    );
    assert.ok(run.remote_debugging_port > 0);
    assert.equal(run.headless, true);
    await app.waitFor(
      async () => (await donut("read", profile.id)).text.includes("/wayfern"),
      { description: "the text of the page" },
    );
    await donut("stop", profile.id);
    await app.waitFor(
      async () =>
        (await donut("api", "GET", "/v1/profiles")).profiles.every(
          ({ id }) => id !== profile.id,
        ),
      { description: "the temporary profile to delete itself" },
    );
  } catch (error) {
    await app.capture("failure");
    throw error;
  } finally {
    await app.close();
  }
});

// What MCP agents reported on real forms, on a local page that has each kind
// of field: a locator by id finds a search input and a search textarea, a click
// lands on what a person sees (a radio drawn by its label, a day cell, a
// textarea beside a fixed banner, never the banner), a name that two fields
// share settles on the exact one, and typing either leaves the text in the
// field, through the input events a framework listens to, or fails and says so.
test("MCP locators and typing act on the field a person sees", async () => {
  assert.ok(process.env.WAYFERN_TEST_TOKEN, "WAYFERN_TEST_TOKEN is required");
  const localWayfernVersion = cachedFixtureVersion(
    process.env.DONUT_E2E_PROJECT_ROOT,
  );
  const app = appFromEnvironment("browser-mcp-forms", {
    seedVersionCache: localWayfernVersion ?? false,
    wayfernTermsAccepted: false,
  });
  let cdp;
  let browserPid;
  try {
    const prepared = await prepareWayfern(
      app,
      process.env.DONUT_E2E_PROJECT_ROOT,
    );
    if (!app.session) await app.start();
    if (!(await app.invoke("check_wayfern_terms_accepted"))) {
      await app.invoke("accept_wayfern_terms");
    }
    const profile = await createRealProfile(app, prepared.version, "MCP Forms");
    const settings = await app.invoke("get_app_settings");
    const saved = await app.invoke("save_app_settings", {
      settings: {
        ...settings,
        api_enabled: true,
        api_port: 0,
        api_token: null,
        onboarding_completed: true,
      },
    });
    const port = await app.invoke("start_api_server", { port: 0 });
    const base = `http://127.0.0.1:${port}`;
    const launched = await request(`${base}/v1/profiles/${profile.id}/run`, {
      method: "POST",
      token: saved.api_token,
      body: { url: `${fixtureUrl}/mcp-forms`, headless: true },
    });
    assert.equal(launched.response.status, 200, JSON.stringify(launched.value));
    browserPid = (await app.invoke("list_browser_profiles")).find(
      (item) => item.id === profile.id,
    )?.process_id;
    cdp = await CdpClient.connect(launched.value.remote_debugging_port);
    await cdp.waitFor("window.__formsReady === true", {
      description: "the MCP forms fixture",
    });
    const { tool, toolJson, toolError } = await mcpClient(
      base,
      saved.api_token,
      profile.id,
    );
    const valueOf = (selector) =>
      cdp.evaluate(`document.querySelector(${JSON.stringify(selector)}).value`);
    const byId = (id) => ({ attributes: [{ name: "id", value: id }] });

    // An id the browser's own index does not carry: a search input and a
    // search textarea.
    const searched = await toolJson("type_locator", {
      locator: byId("searchInput"),
      text: "Donut Browser",
    });
    assert.equal(searched.typed, true, JSON.stringify(searched));
    assert.equal(searched.verified, true, JSON.stringify(searched));
    assert.equal(await valueOf("#searchInput"), "Donut Browser");
    const asked = await toolJson("type_locator", {
      locator: byId("sb_form_q"),
      text: "weather today",
    });
    assert.equal(asked.verified, true, JSON.stringify(asked));
    assert.equal(await valueOf("#sb_form_q"), "weather today");

    // A controlled field keeps only what real input events gave it: a value
    // assigned by a script is put back on the next render.
    const controlled = await toolJson("type_locator", {
      locator: { role: "textbox", name: "Full name" },
      text: "Jane Doe",
    });
    assert.equal(controlled.verified, true, JSON.stringify(controlled));
    await new Promise((resolve) => setTimeout(resolve, 300));
    assert.equal(await valueOf("#react-name"), "Jane Doe");
    assert.equal(
      await cdp.evaluate("document.querySelector('#react-name').dataset.state"),
      "Jane Doe",
      "the page's own state took the text",
    );
    // Replaced, not appended, and still through input events.
    assert.match(
      (
        await tool("type_text", {
          selector: "#react-name",
          text: "John Roe",
        })
      ).text,
      /the field holds the text/,
    );
    await new Promise((resolve) => setTimeout(resolve, 300));
    assert.equal(await valueOf("#react-name"), "John Roe");
    assert.equal(
      await cdp.evaluate("document.querySelector('#react-name').dataset.state"),
      "John Roe",
    );

    // An autocomplete whose input is transparent and one pixel wide: the click
    // goes to its control, and the text reaches the input.
    const subject = await toolJson("type_locator", {
      locator: byId("subjectsInput"),
      text: "Mat",
    });
    assert.equal(subject.verified, true, JSON.stringify(subject));
    assert.equal(await valueOf("#subjectsInput"), "Mat");
    assert.match(
      await cdp.evaluate(
        "document.querySelector('#subjects-menu').textContent",
      ),
      /Maths/,
    );
    const batch = await toolJson("run_actions", {
      actions: [
        {
          tool: "type_text",
          arguments: { selector: "#subjectsInput", text: "Phy" },
        },
      ],
    });
    assert.equal(batch.completed, 1, JSON.stringify(batch));
    assert.equal(await valueOf("#subjectsInput"), "Phy");

    // Two names that differ by a suffix: the exact one is meant, and a
    // locator that really is ambiguous says what it matched.
    const first = await toolJson("type_locator", {
      locator: { nameContains: "First Name" },
      text: "Ada",
    });
    assert.equal(first.match.name, "First Name", JSON.stringify(first));
    assert.equal(await valueOf("#first-name"), "Ada");
    assert.equal(await valueOf("#first-name-optional"), "");
    const ambiguous = await toolError("resolve_locator", {
      locator: { role: "textbox", nameContains: "First" },
    });
    assert.equal(ambiguous.data.code, "LOCATOR_AMBIGUOUS");
    assert.deepEqual(
      ambiguous.data.candidates.map((candidate) => candidate.name).sort(),
      ["First Name", "First Name (optional)"],
    );
    assert.match(ambiguous.message, /First Name \(optional\)/);

    // Radios drawn by their labels: a text locator matches the label, a role
    // and name locator matches the radio, and both click through the label.
    const checked = () =>
      cdp.evaluate("document.querySelector('input[name=gender]:checked')?.id");
    const female = await toolJson("click_locator", {
      locator: { text: "Female" },
    });
    assert.equal(female.clicked, true, JSON.stringify(female));
    assert.equal(await checked(), "gender-radio-2");
    await toolJson("click_locator", {
      locator: { role: "radio", name: "Male" },
    });
    assert.equal(await checked(), "gender-radio-1");

    // A day cell of a date grid.
    await toolJson("click_locator", { locator: { text: "18" } });
    assert.equal(
      await cdp.evaluate("document.querySelector('#days').dataset.picked"),
      "18",
    );

    // The same grid by a point taken from a cell's bounds, and a point
    // outside the viewport refused.
    const cell = await cdp.evaluate(`(() => {
      const day = document.querySelector('[data-day="19"]');
      day.scrollIntoView({ block: "center" });
      const box = day.getBoundingClientRect();
      return { x: box.x + box.width / 2, y: box.y + box.height / 2 };
    })()`);
    const at = await toolJson("click_at", cell);
    assert.equal(at.clicked, true, JSON.stringify(at));
    assert.deepEqual(at.point, cell);
    assert.equal(
      await cdp.evaluate("document.querySelector('#days').dataset.picked"),
      "19",
    );
    const outside = await toolError("click_at", { x: cell.x, y: -1 });
    assert.equal(
      outside.data?.code,
      "INVALID_ARGUMENT",
      JSON.stringify(outside),
    );

    // A field the page will not change: typing fails, and says what it holds.
    const locked = await toolError("type_locator", {
      locator: byId("locked"),
      text: "nothing changes",
    });
    assert.equal(locked.data.code, "TYPE_NOT_APPLIED", JSON.stringify(locked));
    assert.equal(locked.data.reason, "value");
    assert.match(locked.message, /holds nothing/);

    // A textarea at the bottom of the window, half under a fixed banner: the
    // click and the typing land on the textarea, never on the banner.
    const underBanner = `(() => {
      const box = document.querySelector('#currentAddress').getBoundingClientRect();
      window.scrollBy(0, box.top - (window.innerHeight - 140));
      document.activeElement?.blur();
      return true;
    })()`;
    await cdp.evaluate(underBanner);
    await toolJson("click_locator", { locator: byId("currentAddress") });
    assert.equal(
      await cdp.evaluate("document.activeElement?.id"),
      "currentAddress",
    );
    await cdp.evaluate(underBanner);
    const address = await toolJson("type_locator", {
      locator: { role: "textbox", name: "Current Address" },
      text: "221B Baker Street",
    });
    assert.equal(address.verified, true, JSON.stringify(address));
    assert.equal(await valueOf("#currentAddress"), "221B Baker Street");
    assert.equal(
      await cdp.evaluate("document.querySelector('#fixedban').dataset.clicks"),
      undefined,
      "nothing struck the banner",
    );

    // By index from a listing, with the same read-back.
    const listing = (await tool("get_interactive_elements")).text;
    const line = listing
      .split("\n")
      .find((entry) => entry.includes('id="sb_form_q"'));
    const elementId = /^\[\d+ (e\d+)/.exec(line ?? "")?.[1];
    assert.ok(elementId, listing);
    assert.match(
      (
        await tool("type_by_index", {
          element_id: elementId,
          text: "by index",
        })
      ).text,
      /the field holds the text/,
    );
    assert.equal(await valueOf("#sb_form_q"), "by index");

    // A schema alone finds the repeated cards past the menu, reads each key,
    // and follows a Next button that swaps the cards in place.
    await tool("navigate", { url: `${fixtureUrl}/mcp-items` });
    const items = await toolJson("extract_structured", {
      schema: { title: "", price: { type: "number" }, href: "" },
      next_page: { role: "button", name: "Next" },
      max_pages: 2,
      time_budget_ms: 20_000,
    });
    assert.equal(items.stopReason, "page-cap", JSON.stringify(items));
    assert.equal(items.rowCount, 6, JSON.stringify(items));
    assert.deepEqual(items.rows[0].values, {
      title: "Blue Mug",
      price: 12.99,
      href: `${fixtureUrl}/p/1`,
    });
    assert.equal(items.rows[1].values.price, 8.5);
    assert.equal(items.rows[2].values.price, 1299);
    assert.equal(items.rows[5].page, 1);
    assert.equal(items.rows[5].values.title, "Black Pot");
    assert.equal(items.container.count, 3);
    assert.equal(items.fields.href, "link");

    // A checkbox in a cross-origin frame inside a closed shadow root, as a
    // captcha draws it: the listing names it with a point, and click_at there
    // checks it.
    await tool("navigate", { url: `${fixtureUrl}/mcp-frames` });
    await cdp.waitFor("window.__framesReady === true", {
      description: "the cross-origin frame",
    });
    const framed = (await tool("get_interactive_elements")).text;
    const control =
      /^<checkBox>Verify you are human<\/checkBox> in localhost x=(\d+) y=(\d+)$/m.exec(
        framed,
      );
    assert.ok(control, framed);
    assert.match(framed, /In cross-origin frames/);
    await tool("click_at", { x: Number(control[1]), y: Number(control[2]) });
    await cdp.waitFor("document.body.dataset.checked === 'yes'", {
      description: "the framed checkbox checked",
    });
    // A press-and-hold button there takes a hold at its point.
    const holdButton =
      /^<button>Press and hold<\/button> in localhost x=(\d+) y=(\d+)$/m.exec(
        framed,
      );
    assert.ok(holdButton, framed);
    const point = { x: Number(holdButton[1]), y: Number(holdButton[2]) };
    assert.match(
      (await toolError("press_and_hold", { ...point, selector: "body" }))
        .message,
      /one way/,
    );
    const held = await toolJson("press_and_hold", {
      ...point,
      duration_ms: 1200,
    });
    assert.equal(held.held, true, JSON.stringify(held));
    assert.ok(held.held_ms >= 1200, JSON.stringify(held));
    await cdp.waitFor("Number(document.body.dataset.held) >= 1100", {
      description: "the framed button held",
    });
    // A slide-to-verify handle takes a drag from its point.
    const slider =
      /^<slider>Slide to verify<\/slider> in localhost x=(\d+) y=(\d+)$/m.exec(
        framed,
      );
    assert.ok(slider, framed);
    const handle = { x: Number(slider[1]), y: Number(slider[2]) };
    assert.match((await toolError("drag", handle)).message, /one way/);
    const dragged = await toolJson("drag", { ...handle, by_x: 150 });
    assert.equal(dragged.dragged, true, JSON.stringify(dragged));
    assert.equal(dragged.to.x, handle.x + 150, JSON.stringify(dragged));
    await cdp.waitFor(
      "Math.abs(Number(document.body.dataset.slid) - 150) <= 1",
      {
        description: "the framed slider at its end",
      },
    );

    await request(`${base}/v1/profiles/${profile.id}/kill`, {
      method: "POST",
      token: saved.api_token,
    });
    if (browserPid) await waitForProcessExit(app, browserPid);
    await app.invoke("stop_api_server");
    await app.invoke("delete_profile", { profileId: profile.id });
  } catch (error) {
    await app.capture("failure");
    throw error;
  } finally {
    cdp?.close();
    if (app.session && browserPid && processExists(browserPid)) {
      const running = (
        await app.invoke("list_browser_profiles").catch(() => [])
      ).find((item) => item.process_id === browserPid);
      if (running)
        await app
          .invoke("kill_browser_profile", { profile: running })
          .catch(() => {});
    }
    await app.close();
  }
});

/** A page that moves until told to stop, and reports what it sees of itself. */
function selfWatchingPage(name) {
  return `<!doctype html><title>${name}</title>
<body style="margin:0;background:#c00"><script>
let shade = 0, frames = 0, ticks = 0, events = [], moving = false, last = performance.now();
for (const name of ["visibilitychange", "blur", "focus", "resize"])
  (name === "visibilitychange" ? document : window).addEventListener(name, () => events.push(name));
(function frame() {
  frames++;
  if (moving) document.body.style.background = "rgb(200," + (shade++ % 199) + ",0)";
  requestAnimationFrame(frame);
})();
setInterval(() => ticks++, 20);
new Worker(URL.createObjectURL(new Blob(["setInterval(() => postMessage(0), 500)"]))).onmessage = async () => {
  const now = performance.now(), took = now - last;
  last = now;
  const seen = {
    visible: document.visibilityState, focus: document.hasFocus(), events,
    frames: frames * 1000 / took, ticks: ticks * 1000 / took,
    size: [innerWidth, innerHeight, outerWidth, outerHeight, devicePixelRatio].join(),
  };
  frames = ticks = 0; events = [];
  const answer = await fetch("/seen/${name}", { method: "POST", body: JSON.stringify(seen) });
  const order = await answer.text();
  moving = order === "move";
  if (order === "rest") document.body.style.background = "rgb(0,160,0)";
};
</script>`;
}

test("a running window streams into the app, and its page cannot tell", async () => {
  assert.ok(process.env.WAYFERN_TEST_TOKEN, "WAYFERN_TEST_TOKEN is required");
  const app = appFromEnvironment("browser-live-pictures", {
    seedVersionCache:
      cachedFixtureVersion(process.env.DONUT_E2E_PROJECT_ROOT) ?? false,
    wayfernTermsAccepted: false,
    // The grid would ask for its own pictures beside the test.
    settings: { profiles_view: "table" },
  });
  const seen = { one: [], two: [] };
  let order = "stay";
  const pages = http.createServer((incoming, answer) => {
    const name = Object.keys(seen).find((page) =>
      incoming.url.endsWith(`/${page}`),
    );
    if (!name) {
      answer.writeHead(404).end();
      return;
    }
    if (incoming.method !== "POST") {
      answer.setHeader("content-type", "text/html");
      answer.end(selfWatchingPage(name));
      return;
    }
    let body = "";
    incoming.on("data", (part) => {
      body += part;
    });
    incoming.on("end", () => {
      seen[name].push(JSON.parse(body));
      answer.end(order);
    });
  });
  await new Promise((resolve) => pages.listen(0, "127.0.0.1", resolve));
  const site = `http://127.0.0.1:${pages.address().port}`;
  const pause = (ms) => new Promise((resolve) => setTimeout(resolve, ms));
  /** What the page saw of itself during the next `ms`. */
  const watchPage = async (name, ms) => {
    seen[name].length = 0;
    await pause(ms);
    // The first report began before this.
    return seen[name].slice(1);
  };
  const cdps = [];
  let browserPid;
  try {
    const prepared = await prepareWayfern(
      app,
      process.env.DONUT_E2E_PROJECT_ROOT,
    );
    if (!app.session) await app.start();
    if (!(await app.invoke("check_wayfern_terms_accepted"))) {
      await app.invoke("accept_wayfern_terms");
    }
    const profile = await createRealProfile(app, prepared.version, "Live");
    const launched = await app.invoke("launch_browser_profile", {
      profile,
      url: `${site}/one`,
    });
    browserPid = launched.process_id;
    await app.waitFor(() => seen.one.length > 3, {
      description: "the page to report",
    });
    order = "move";
    await pause(700);
    const alone = await watchPage("one", 4_000);

    assert.deepEqual(
      await app.invoke("get_live_picture_settings"),
      { shown: true, hiddenProfileIds: [] },
      "on until the person turns them off",
    );
    // The page of the app has a channel of its own. This one takes its place.
    await app.execute(
      `window.__live = [];
       const { transformCallback, invoke } = window.__TAURI_INTERNALS__;
       const id = transformCallback(({ message }) => {
         if (!message) return;
         void invoke("live_pictures_drawn", { count: 1 });
         const bytes = new Uint8Array(message);
         const view = new DataView(message);
         const end = 28 + view.getUint16(26, true);
         window.__live.push({
           at: Date.now(), kind: bytes[0], live: bytes[25] === 1,
           width: view.getUint16(17, true),
           host: new TextDecoder().decode(bytes.subarray(28, end)),
           jpeg: bytes[0] === 1 ? btoa(String.fromCharCode(...bytes.subarray(end))) : null,
         });
       });
       return invoke("open_live_pictures", { channel: "__CHANNEL__:" + id });`,
    );
    const show = (priority, visible = true) =>
      app.invoke("watch_live_pictures", {
        tiles: priority
          ? [{ profileId: profile.id, width: 320, height: 200, priority }]
          : [],
        visible,
      });
    const messages = () => app.execute("return window.__live;");
    const pictures = async () =>
      (await messages()).filter((message) => message.kind === 1);
    const forget = () => app.execute("window.__live = [];");
    /** The color in the middle of the newest picture. */
    const color = async () => {
      const newest = (await pictures()).at(-1);
      return app.session.executeAsync(
        `const [jpeg, done] = arguments;
         const image = new Image();
         image.onload = () => {
           const canvas = document.createElement("canvas");
           canvas.width = image.width; canvas.height = image.height;
           const context = canvas.getContext("2d");
           context.drawImage(image, 0, 0);
           done([...context.getImageData(image.width >> 1, image.height >> 1, 1, 1).data]);
         };
         image.src = "data:image/jpeg;base64," + jpeg;`,
        [newest.jpeg],
      );
    };

    await show("rest");
    await app.waitFor(async () => (await pictures()).length > 0, {
      description: "the first picture",
    });
    const [first] = await pictures();
    const size = jpegSize(first.jpeg);
    assert.ok(
      size.width > 200 && size.width <= 320,
      `as large as the tile: ${JSON.stringify(size)}`,
    );
    assert.ok(first.width > 320, "it names the size of the page");
    assert.equal((await pictures()).at(-1).host, "127.0.0.1");

    // What the page sees with the stream is what it saw without it.
    await forget();
    const streamed = await watchPage("one", 4_000);
    const rest = (await pictures()).length;
    assert.ok(rest >= 5 && rest <= 11, `two pictures a second: ${rest} in 4 s`);
    for (const reports of [alone, streamed]) {
      assert.ok(reports.length >= 5, "the page kept reporting");
      for (const report of reports) {
        assert.equal(report.visible, "visible");
        assert.deepEqual(report.events, []);
        assert.equal(report.size, alone[0].size);
        assert.equal(report.focus, alone[0].focus);
      }
    }
    const mean = (reports, key) =>
      reports.reduce((sum, report) => sum + report[key], 0) / reports.length;
    for (const key of ["frames", "ticks"]) {
      const [before, during] = [mean(alone, key), mean(streamed, key)];
      assert.ok(
        Math.abs(during - before) <= before * 0.15,
        `${key} a second: ${before} without, ${during} with the stream`,
      );
    }

    await show("watched");
    await pause(1_200);
    await forget();
    await pause(2_000);
    const watched = (await pictures()).length;
    assert.ok(watched >= 8, `more for the tile in use: ${watched} in 2 s`);

    // The last state of a page that stopped moving is shown, then nothing is
    // sent any more.
    await show("rest");
    order = "rest";
    await app.waitFor(
      async () => {
        const [red, green] = await color();
        return green > 120 && red < 60;
      },
      { description: "the picture of the page at rest" },
    );
    await pause(2_500);
    await forget();
    await pause(3_000);
    assert.equal((await pictures()).length, 0, "a still page costs nothing");

    // The person opens another tab: the stream follows, and the old tab
    // sleeps as it does without a stream.
    const debugging = await CdpClient.connect(
      Number(
        processCommandLine(browserPid).match(/remote-debugging-port=(\d+)/)[1],
      ),
      { match: (item) => item.url.startsWith(site) },
    );
    cdps.push(debugging);
    order = "move";
    await debugging.command("Target.createTarget", { url: `${site}/two` });
    await app.waitFor(
      () => seen.two.length > 2 && seen.one.at(-1)?.visible === "hidden",
      { description: "the second tab in front" },
    );
    await app.waitFor(async () => (await pictures()).length > 2, {
      description: "pictures of the second tab",
    });
    await pause(4_000);
    const asleep = await watchPage("one", 4_000);
    assert.ok(
      asleep.every(
        (report) => report.visible === "hidden" && report.frames < 2,
      ),
      `the tab in the back sleeps: ${JSON.stringify(asleep)}`,
    );

    // Out of sight, the app keeps a picture and no more.
    await show("rest", false);
    await pause(1_500);
    await forget();
    await pause(6_000);
    const kept = (await pictures()).length;
    assert.ok(kept >= 1 && kept <= 3, `one in five seconds: ${kept} in 6 s`);

    await show("rest");
    assert.equal(
      await app.invoke("live_view_input", {
        profileId: profile.id,
        input: {
          kind: "wheel",
          x: 0.5,
          y: 0.5,
          deltaX: 0,
          deltaY: 40,
          modifiers: 0,
        },
      }),
      true,
      "input reaches a live picture",
    );
    const still = await app.invoke("capture_profile_preview", {
      profileId: profile.id,
    });
    assert.match(still.image, /^data:image\/jpeg;base64,/);
    assert.equal(still.host, "127.0.0.1");

    // A hidden picture is gone at once and stays away.
    await app.invoke("set_profile_picture_hidden", {
      profileId: profile.id,
      hidden: true,
    });
    assert.deepEqual(await app.invoke("get_live_picture_settings"), {
      shown: true,
      hiddenProfileIds: [profile.id],
    });
    await app.waitFor(async () => (await messages()).at(-1)?.kind === 3, {
      description: "the picture to go",
    });
    await forget();
    await pause(2_000);
    assert.equal((await pictures()).length, 0);
    assert.equal(
      await app.invoke("capture_profile_preview", { profileId: profile.id }),
      null,
    );
    await app.invoke("set_profile_picture_hidden", {
      profileId: profile.id,
      hidden: false,
    });
    await app.waitFor(async () => (await pictures()).length > 0, {
      description: "the picture to come back",
    });
    await app.invoke("set_live_pictures_shown", { shown: false });
    await app.waitFor(async () => (await messages()).at(-1)?.kind === 3, {
      description: "all pictures to go",
    });
    await app.invoke("set_live_pictures_shown", { shown: true });
    await forget();
    await app.waitFor(async () => (await pictures()).length > 0, {
      description: "all pictures to come back",
    });

    // A browser that streams closes as fast as any.
    debugging.close();
    const closing = Date.now();
    await app.invoke("kill_browser_profile", { profile: launched });
    await waitForProcessExit(app, browserPid);
    assert.ok(Date.now() - closing < 8_000, "the stream does not hold it");
    await app.waitFor(async () => (await messages()).at(-1)?.kind === 3, {
      description: "the tile to be cleared",
    });
    await show(null);
  } catch (error) {
    await app.capture("failure");
    throw error;
  } finally {
    if (app.session && browserPid && processExists(browserPid)) {
      const running = (
        await app.invoke("list_browser_profiles").catch(() => [])
      ).find((item) => item.process_id === browserPid);
      if (running)
        await app
          .invoke("kill_browser_profile", { profile: running })
          .catch(() => {});
    }
    await app.close();
    pages.closeAllConnections();
    await new Promise((resolve) => pages.close(resolve));
  }
});

test("a help request ends when the person closes the profile's window", async () => {
  assert.ok(process.env.WAYFERN_TEST_TOKEN, "WAYFERN_TEST_TOKEN is required");
  const localWayfernVersion = cachedFixtureVersion(
    process.env.DONUT_E2E_PROJECT_ROOT,
  );
  const app = appFromEnvironment("browser-help-hold", {
    seedVersionCache: localWayfernVersion ?? false,
    wayfernTermsAccepted: false,
  });
  let browserPid;
  try {
    const prepared = await prepareWayfern(
      app,
      process.env.DONUT_E2E_PROJECT_ROOT,
    );
    if (!app.session) await app.start();
    if (!(await app.invoke("check_wayfern_terms_accepted"))) {
      await app.invoke("accept_wayfern_terms");
    }
    const profile = await createRealProfile(app, prepared.version, "Help");
    const settings = await app.invoke("get_app_settings");
    const saved = await app.invoke("save_app_settings", {
      settings: {
        ...settings,
        api_enabled: true,
        api_port: 0,
        api_token: null,
        onboarding_completed: true,
      },
    });
    const port = await app.invoke("start_api_server", { port: 0 });
    const base = `http://127.0.0.1:${port}`;
    const launched = await request(`${base}/v1/profiles/${profile.id}/run`, {
      method: "POST",
      token: saved.api_token,
      body: { url: `${fixtureUrl}/help`, headless: true },
    });
    assert.equal(launched.response.status, 200, JSON.stringify(launched.value));
    browserPid = (await app.invoke("list_browser_profiles")).find(
      (item) => item.id === profile.id,
    )?.process_id;
    const { toolJson, toolError } = await mcpClient(
      base,
      saved.api_token,
      profile.id,
    );

    const asked = await toolJson("request_human_help", {
      reason: "Pass the check",
      wait_seconds: 0,
    });
    assert.equal(asked.status, "pending", JSON.stringify(asked));
    const held = await toolJson("get_human_updates");
    assert.deepEqual(
      held.held_profiles.map((hold) => [hold.profile_id, hold.request_id]),
      [[profile.id, asked.request_id]],
    );
    assert.equal(
      (await toolError("navigate", { url: `${fixtureUrl}/again` })).data.code,
      "PROFILE_HELD_BY_HUMAN",
    );

    // The hold ends only after its window was seen open.
    await new Promise((resolve) => setTimeout(resolve, 7_000));
    assert.equal((await toolJson("get_human_updates")).held_profiles.length, 1);
    const debugging = `http://127.0.0.1:${launched.value.remote_debugging_port}`;
    const targets = await (await fetch(`${debugging}/json/list`)).json();
    for (const target of targets.filter((item) => item.type === "page")) {
      await fetch(`${debugging}/json/close/${target.id}`).catch(() => {});
    }

    const outcome = await toolJson("wait_for_human", {
      request_id: asked.request_id,
      wait_seconds: 20,
    });
    assert.equal(outcome.status, "done", JSON.stringify(outcome));
    assert.deepEqual((await toolJson("get_human_updates")).held_profiles, []);

    await request(`${base}/v1/profiles/${profile.id}/kill`, {
      method: "POST",
      token: saved.api_token,
    });
    if (browserPid) await waitForProcessExit(app, browserPid);
    await app.invoke("stop_api_server");
    await app.invoke("delete_profile", { profileId: profile.id });
  } catch (error) {
    await app.capture("failure");
    throw error;
  } finally {
    if (app.session && browserPid && processExists(browserPid)) {
      const running = (
        await app.invoke("list_browser_profiles").catch(() => [])
      ).find((item) => item.process_id === browserPid);
      if (running)
        await app
          .invoke("kill_browser_profile", { profile: running })
          .catch(() => {});
    }
    await app.close();
  }
});

test("MCP answers native dialogs and types into a background tab", async (t) => {
  assert.ok(process.env.WAYFERN_TEST_TOKEN, "WAYFERN_TEST_TOKEN is required");
  const localWayfernVersion = cachedFixtureVersion(
    process.env.DONUT_E2E_PROJECT_ROOT,
  );
  const app = appFromEnvironment("browser-mcp-dialogs", {
    seedVersionCache: localWayfernVersion ?? false,
    wayfernTermsAccepted: false,
  });
  // On Linux the browser window opens on the suite's own display, where a tab
  // in the background behaves as on a desktop. Elsewhere it stays headless,
  // so no window shows on the desktop.
  const headless = process.platform !== "linux";
  let cdp;
  let browserPid;
  try {
    const prepared = await prepareWayfern(
      app,
      process.env.DONUT_E2E_PROJECT_ROOT,
    );
    if (!app.session) await app.start();
    if (!(await app.invoke("check_wayfern_terms_accepted"))) {
      await app.invoke("accept_wayfern_terms");
    }
    const profile = await createRealProfile(
      app,
      prepared.version,
      "MCP Dialogs",
    );
    const settings = await app.invoke("get_app_settings");
    const saved = await app.invoke("save_app_settings", {
      settings: {
        ...settings,
        api_enabled: true,
        api_port: 0,
        api_token: null,
        onboarding_completed: true,
      },
    });
    const port = await app.invoke("start_api_server", { port: 0 });
    const base = `http://127.0.0.1:${port}`;
    const launched = await request(`${base}/v1/profiles/${profile.id}/run`, {
      method: "POST",
      token: saved.api_token,
      body: { url: `${fixtureUrl}/mcp-dialogs`, headless },
    });
    assert.equal(launched.response.status, 200, JSON.stringify(launched.value));
    const debugPort = launched.value.remote_debugging_port;
    browserPid = (await app.invoke("list_browser_profiles")).find(
      (item) => item.id === profile.id,
    )?.process_id;
    cdp = await CdpClient.connect(debugPort);
    await cdp.waitFor("window.__dialogsReady === true", {
      description: "the MCP dialogs fixture",
    });
    const { tool, toolJson, toolError } = await mcpClient(
      base,
      saved.api_token,
      profile.id,
    );
    const timed = async (call) => {
      const started = Date.now();
      const value = await call();
      return { value, ms: Date.now() - started };
    };

    assert.equal((await toolJson("get_dialog")).open, false);

    // An inline Save link that answers with a validation alert. The click
    // says what opened, and every page tool after it fails at once.
    const clicked = await timed(() =>
      tool("click_element", { selector: "#save" }),
    );
    assert.match(
      clicked.value.text,
      /An alert dialog that says "Validation error: name is required" is open on the page/,
    );
    assert.ok(clicked.ms < 20_000, `the click took ${clicked.ms} ms`);
    for (const [name, args] of [
      ["evaluate_javascript", { expression: "1 + 1" }],
      ["get_page_info", {}],
      [
        "type_locator",
        { locator: { role: "textbox", name: "Later" }, text: "x" },
      ],
    ]) {
      const refused = await timed(() => toolError(name, args));
      assert.equal(
        refused.value.data?.code,
        "DIALOG_OPEN",
        JSON.stringify(refused.value),
      );
      assert.equal(refused.value.data.dialog.type, "alert");
      assert.equal(
        refused.value.data.dialog.message,
        "Validation error: name is required",
      );
      assert.match(refused.value.message, /get_dialog.*handle_dialog/);
      assert.ok(refused.ms < 5_000, `${name} waited ${refused.ms} ms`);
    }
    const read = await toolJson("get_dialog");
    assert.equal(read.open, true, JSON.stringify(read));
    assert.equal(read.dialog.type, "alert");
    assert.equal(read.dialog.message, "Validation error: name is required");
    const answered = await tool("handle_dialog", { accept: true });
    assert.match(
      answered.text,
      /^Accepted an alert dialog that says "Validation error: name is required"\./,
    );
    assert.match(answered.text, /Page: Donut E2E MCP Dialogs/);
    assert.equal(
      await cdp.evaluate("document.body.dataset.saved"),
      "after-alert",
    );
    assert.equal(
      (await toolJson("get_page_info")).title,
      "Donut E2E MCP Dialogs",
    );
    const none = await toolError("handle_dialog", { accept: true });
    assert.equal(none.data?.code, "NO_DIALOG_OPEN", JSON.stringify(none));

    // A confirm dismissed, and a prompt answered with text.
    await tool("click_locator", {
      locator: { role: "button", name: "Delete" },
    });
    const confirm = await toolJson("get_dialog");
    assert.equal(confirm.dialog.type, "confirm", JSON.stringify(confirm));
    assert.match(
      (await tool("handle_dialog", { accept: false })).text,
      /^Dismissed a confirm dialog that says "Delete it\?"/,
    );
    assert.equal(await cdp.evaluate("document.body.dataset.deleted"), "false");
    await tool("click_element", { selector: "#rename" });
    const prompt = await toolJson("get_dialog");
    assert.equal(prompt.dialog.type, "prompt", JSON.stringify(prompt));
    assert.equal(prompt.dialog.default_prompt, "Ann");
    await tool("handle_dialog", { accept: true, prompt_text: "Bob" });
    assert.equal(await cdp.evaluate("document.body.dataset.renamed"), "Bob");

    // The same over REST: reading is never refused, every other agent call is
    // refused at once, and the answer reports what it answered.
    const agentUrl = (action) =>
      `${base}/v1/profiles/${profile.id}/agent/${action}`;
    await tool("click_locator", {
      locator: { role: "button", name: "Delete" },
    });
    const restRead = await request(agentUrl("dialog"), {
      token: saved.api_token,
    });
    assert.equal(restRead.response.status, 200, JSON.stringify(restRead.value));
    assert.equal(restRead.value.open, true);
    assert.equal(restRead.value.dialog.type, "confirm");
    const restRefused = await timed(() =>
      request(agentUrl("type"), {
        method: "POST",
        token: saved.api_token,
        body: { locator: { role: "textbox", name: "Later" }, text: "x" },
      }),
    );
    assert.equal(
      restRefused.value.response.status,
      409,
      JSON.stringify(restRefused.value.value),
    );
    assert.equal(restRefused.value.value.code, "DIALOG_OPEN");
    assert.equal(restRefused.value.value.dialog.message, "Delete it?");
    assert.ok(restRefused.ms < 5_000, `REST type waited ${restRefused.ms} ms`);
    const restAnswered = await request(agentUrl("handle-dialog"), {
      method: "POST",
      token: saved.api_token,
      body: { accept: true },
    });
    assert.equal(
      restAnswered.response.status,
      200,
      JSON.stringify(restAnswered.value),
    );
    assert.equal(restAnswered.value.accepted, true);
    assert.equal(restAnswered.value.dialog.message, "Delete it?");
    assert.equal(await cdp.evaluate("document.body.dataset.deleted"), "true");
    const restNone = await request(agentUrl("handle-dialog"), {
      method: "POST",
      token: saved.api_token,
      body: { accept: true },
    });
    assert.equal(restNone.response.status, 409);
    assert.equal(restNone.value.code, "NO_DIALOG_OPEN");

    // A dialog that opens while a call runs ends the call, whichever tool it is.
    const openLater = (text) =>
      tool("evaluate_javascript", {
        expression: `void setTimeout(() => alert(${scriptLiteral(text)}), 1000)`,
      });
    for (const [name, args] of [
      [
        "evaluate_javascript",
        {
          expression: "new Promise((done) => setTimeout(done, 60000))",
          await_promise: true,
        },
      ],
      ["wait_for", { selector: "#never", timeout_ms: 60_000 }],
    ]) {
      await openLater(`while ${name} runs`);
      const ended = await timed(() => toolError(name, args));
      assert.equal(
        ended.value.data?.code,
        "DIALOG_OPEN",
        JSON.stringify(ended.value),
      );
      assert.equal(ended.value.data.dialog.message, `while ${name} runs`);
      assert.ok(ended.ms < 10_000, `${name} waited ${ended.ms} ms`);
      await tool("handle_dialog", { accept: true });
    }

    // The rows already read stay in the answer, beside the dialog that the
    // next page put in the way.
    await tool("evaluate_javascript", {
      expression: `void document.body.insertAdjacentHTML("beforeend",
        '<ul id="mugs">' + ["Blue", "Red", "Green"].map((name, i) =>
          '<li><a href="/p/' + i + '">' + name + ' Mug</a> <span>$' + (i + 1) + '.00</span></li>').join("") +
        '</ul><button onclick="setTimeout(() => alert(&quot;Sign in&quot;), 700)">Next</button>')`,
    });
    const rows = await timed(() =>
      toolJson("extract_structured", {
        schema: { title: "", price: { type: "number" } },
        next_page: { role: "button", name: "Next" },
        max_pages: 2,
        time_budget_ms: 40_000,
      }),
    );
    assert.equal(rows.value.stopReason, "dialog-open", JSON.stringify(rows));
    assert.equal(rows.value.dialog.message, "Sign in");
    assert.equal(rows.value.rowCount, 3, JSON.stringify(rows));
    assert.ok(rows.ms < 15_000, `extract_structured waited ${rows.ms} ms`);
    await tool("handle_dialog", { accept: true });

    // "Leave this page?", which the browser asks only after the page was used.
    // Dismissed, the page stays; accepted, it goes.
    await tool("click_element", { selector: "#later" });
    await tool("evaluate_javascript", {
      expression:
        "void addEventListener('beforeunload', (event) => event.preventDefault())",
    });
    for (const accept of [false, true]) {
      const leaving = await timed(() =>
        toolError("navigate", { url: `${fixtureUrl}/mcp-dialogs?left` }),
      );
      assert.equal(
        leaving.value.data?.code,
        "DIALOG_OPEN",
        JSON.stringify(leaving.value),
      );
      assert.equal(leaving.value.data.dialog.type, "beforeunload");
      assert.ok(leaving.ms < 10_000, `navigate waited ${leaving.ms} ms`);
      await tool("handle_dialog", { accept });
      assert.equal(
        await cdp
          .waitFor("location.search === '?left'", { timeoutMs: 3_000 })
          .then(
            () => true,
            () => false,
          ),
        accept,
      );
    }

    // The person brings another tab to the front, and the agent's tab loads
    // again behind it. The text still reaches the field, and the answer says
    // how.
    const { tabs } = await toolJson("list_tabs");
    const agentTab = tabs.find((tab) => tab.url.includes("/mcp-dialogs"));
    assert.ok(agentTab, JSON.stringify(tabs));
    await toolJson("switch_tab", { tab_id: agentTab.id });
    const front = await fetch(
      `http://127.0.0.1:${debugPort}/json/new?about:blank`,
      { method: "PUT" },
    );
    assert.equal(front.status, 200);
    await tool("navigate", { url: `${fixtureUrl}/mcp-dialogs?again` });
    // A tab an agent drives stays a foreground page behind the other tab, so
    // it reads visible and its timers keep running.
    assert.equal(
      (
        await toolJson("evaluate_javascript", {
          expression: "document.visibilityState",
        })
      ).value,
      "visible",
    );
    const typed = await toolJson("type_locator", {
      locator: { role: "textbox", name: "Later" },
      text: "typed behind",
    });
    assert.equal(typed.verified, true, JSON.stringify(typed));
    assert.ok(
      ["browser_keyboard", "key_events"].includes(typed.typed_with),
      JSON.stringify(typed),
    );
    t.diagnostic(
      `background tab typed_with=${typed.typed_with} headless=${headless}`,
    );
    assert.equal(
      (
        await toolJson("evaluate_javascript", {
          expression: "document.querySelector('#later').value",
        })
      ).value,
      "typed behind",
    );

    // A menu that closes when its page loses focus stays open after the click
    // that opened it: the page keeps its focus between the agent's commands.
    await tool("click_locator", {
      locator: { role: "button", name: "Actions" },
    });
    await new Promise((resolve) => setTimeout(resolve, 1_000));
    assert.equal(
      (
        await toolJson("evaluate_javascript", {
          expression: "document.querySelector('#actions').ariaExpanded",
        })
      ).value,
      "true",
    );
    await tool("click_locator", {
      locator: { role: "menuitem", name: "Edit" },
    });
    assert.equal(
      (
        await toolJson("evaluate_javascript", {
          expression: "document.body.dataset.menu",
        })
      ).value,
      "edit",
    );

    // A tab that opens an alert while it loads, before anything watched it.
    // A browser that announces an open dialog to a new watcher shows it; an
    // older one answers nothing until a navigation ends the dialog.
    await toolJson("open_tab", {
      url: `${fixtureUrl}/mcp-dialogs?alert-on-load`,
    });
    await new Promise((resolve) => setTimeout(resolve, 2_000));
    const early = await toolJson("get_dialog");
    const stuck = await timed(() => toolError("get_page_info"));
    assert.ok(stuck.ms < 10_000, `get_page_info waited ${stuck.ms} ms`);
    if (early.open === true) {
      assert.equal(early.dialog?.type, "alert", JSON.stringify(early));
      assert.equal(
        stuck.value.data?.code,
        "DIALOG_OPEN",
        JSON.stringify(stuck.value),
      );
      await tool("handle_dialog", { accept: true });
    } else {
      assert.equal(early.page_responding, false, JSON.stringify(early));
      assert.equal(
        stuck.value.data?.code,
        "PAGE_NOT_RESPONDING",
        JSON.stringify(stuck.value),
      );
    }
    t.diagnostic(`alert on load seen=${early.open === true}`);
    await tool("navigate", { url: `${fixtureUrl}/mcp-dialogs` });
    assert.equal(
      (await toolJson("get_page_info")).title,
      "Donut E2E MCP Dialogs",
    );
    assert.equal((await toolJson("get_dialog")).open, false);

    await request(`${base}/v1/profiles/${profile.id}/kill`, {
      method: "POST",
      token: saved.api_token,
    });
    if (browserPid) await waitForProcessExit(app, browserPid);
    await app.invoke("stop_api_server");
    await app.invoke("delete_profile", { profileId: profile.id });
  } catch (error) {
    await app.capture("failure");
    throw error;
  } finally {
    cdp?.close();
    if (app.session && browserPid && processExists(browserPid)) {
      const running = (
        await app.invoke("list_browser_profiles").catch(() => [])
      ).find((item) => item.process_id === browserPid);
      if (running)
        await app
          .invoke("kill_browser_profile", { profile: running })
          .catch(() => {});
    }
    await app.close();
  }
});

/// Read every donut-proxy worker config the app has on disk.
async function readWorkerConfigs(app) {
  const dir = path.join(app.dataRoot, "cache", "proxy_workers");
  let entries;
  try {
    entries = await readdir(dir);
  } catch (error) {
    if (error.code === "ENOENT") return [];
    throw error;
  }
  const configs = [];
  for (const entry of entries) {
    if (!entry.endsWith(".json")) continue;
    try {
      configs.push(JSON.parse(await readFile(path.join(dir, entry), "utf8")));
    } catch {
      // A worker rewriting its config mid-read is not a failure.
    }
  }
  return configs;
}

async function waitForCondition(check, description, timeoutMs = 30_000) {
  const started = Date.now();
  while (Date.now() - started < timeoutMs) {
    if (await check()) return;
    await new Promise((resolve) => setTimeout(resolve, 200));
  }
  throw new Error(`Timed out after ${timeoutMs}ms waiting for ${description}`);
}

async function assertWorkerRoute(port) {
  const target = new URL(fixtureUrl);
  const socket = net.createConnection({ host: "127.0.0.1", port });
  socket.setTimeout(5_000, () =>
    socket.destroy(new Error("Proxy request timed out")),
  );
  const chunks = socket[Symbol.asyncIterator]();
  let buffered = Buffer.alloc(0);
  const read = async (length) => {
    while (buffered.length < length) {
      const { value, done } = await chunks.next();
      assert.equal(done, false, "Proxy closed before its reply");
      buffered = Buffer.concat([buffered, value]);
    }
    const value = buffered.subarray(0, length);
    buffered = buffered.subarray(length);
    return value;
  };
  try {
    socket.write(Buffer.from([5, 1, 0]));
    assert.deepEqual(await read(2), Buffer.from([5, 0]));
    const host = Buffer.from(target.hostname);
    const targetPort = Number(target.port || 80);
    socket.write(
      Buffer.concat([
        Buffer.from([5, 1, 0, 3, host.length]),
        host,
        Buffer.from([targetPort >> 8, targetPort & 255]),
      ]),
    );
    assert.deepEqual(await read(4), Buffer.from([5, 0, 0, 1]));
    await read(6);
    socket.write(
      `GET /worker-recovery HTTP/1.1\r\nHost: ${target.host}\r\nConnection: close\r\n\r\n`,
    );
    const response = [buffered];
    for await (const chunk of chunks) response.push(chunk);
    assert.match(Buffer.concat(response).toString(), /^HTTP\/1\.1 200 /);
  } finally {
    socket.destroy();
  }
}

/// Launch a real profile and return it together with the worker serving it,
/// asserting the worker is pinned to that exact browser process.
async function launchWithWorker(app, version, name) {
  const profile = await createRealProfile(app, version, name);
  const launched = await app.invoke("launch_browser_profile", {
    profile,
    url: `${fixtureUrl}/worker-lifecycle`,
  });
  const browserPid = launched.process_id;
  assert.ok(browserPid, "Wayfern must report a process id");

  const worker = await app.waitFor(
    async () =>
      (await readWorkerConfigs(app)).find(
        (config) => config.profile_id === profile.id,
      ),
    { description: `the proxy worker config for ${name}` },
  );
  assert.ok(worker.pid, "the worker must record its own pid");
  assert.equal(
    worker.browser_pid,
    browserPid,
    "the worker must record the browser it serves",
  );
  // Without the start time a recycled PID reads as a live browser forever,
  // which is exactly how workers ended up outliving everything.
  assert.equal(
    typeof worker.browser_pid_start_time,
    "number",
    "the owning browser must be pinned to a start time, not just a pid",
  );
  return { profile, browserPid, workerPid: worker.pid, workerId: worker.id };
}

// The reported orphan, reproduced end to end with a real Wayfern. A detached
// donut-proxy has to notice its browser is gone and exit on its own — before it
// recorded a verified owner identity it just kept running and users killed it
// by hand. Phase one covers closing the browser; phase two covers the reported
// order (app closed first, so nothing is left to reap anything).
test("a proxy worker recovers for a live browser and dies with its browser", async () => {
  assert.ok(process.env.WAYFERN_TEST_TOKEN, "WAYFERN_TEST_TOKEN is required");
  const localWayfernVersion = cachedFixtureVersion(
    process.env.DONUT_E2E_PROJECT_ROOT,
  );
  const app = appFromEnvironment("browser-worker-lifecycle", {
    seedVersionCache: localWayfernVersion ?? false,
    // Let the app run the real acceptance flow below.
    wayfernTermsAccepted: false,
    // The worker polls its owner every 15s in production; shorten it so a reap
    // is observable without padding the suite by minutes.
    extraEnv: { DONUT_PROXY_WATCHDOG_INTERVAL_MS: "500" },
  });

  const strays = new Set();
  try {
    const prepared = await prepareWayfern(
      app,
      process.env.DONUT_E2E_PROJECT_ROOT,
    );
    if (!app.session) await app.start();
    if (!(await app.invoke("check_wayfern_terms_accepted"))) {
      await app.invoke("accept_wayfern_terms");
    }

    // Phase one: the app is up, the browser goes away.
    const first = await launchWithWorker(app, prepared.version, "Worker Reap");
    strays.add(first.browserPid).add(first.workerPid);
    let worker = (await readWorkerConfigs(app)).find(
      (config) => config.id === first.workerId,
    );
    await assertWorkerRoute(worker.local_port);
    for (const afterRestart of [false, true]) {
      if (afterRestart) await app.restart();
      process.kill(worker.pid, "SIGKILL");
      await waitForCondition(
        () => !processExists(worker.pid),
        "failed worker to exit",
      );
      const recovered = await app.waitFor(
        async () => {
          const current = (await readWorkerConfigs(app)).find(
            (config) => config.id === worker.id,
          );
          return current?.pid !== worker.pid && processExists(current?.pid)
            ? current
            : false;
        },
        {
          timeoutMs: 45_000,
          description: "automatic proxy recovery on the original port",
        },
      );
      strays.add(recovered.pid);
      assert.deepEqual(recovered, { ...worker, pid: recovered.pid });
      assert.ok(
        processExists(first.browserPid),
        "recovery must keep the browser running",
      );
      await assertWorkerRoute(worker.local_port);
      worker = recovered;
    }
    first.workerPid = worker.pid;
    process.kill(first.browserPid, "SIGKILL");
    await waitForCondition(
      () => !processExists(first.browserPid),
      `Wayfern ${first.browserPid} to exit`,
    );
    await waitForCondition(
      () => !processExists(first.workerPid),
      `donut-proxy ${first.workerPid} to exit after its browser did`,
    );
    assert.equal(
      (await readWorkerConfigs(app)).find(
        (config) => config.id === first.workerId,
      ),
      undefined,
      "the worker must delete its config on the way out",
    );

    // Phase two: the reported order — close the app while the browser is still
    // running, then close the browser. Nothing but the worker is left alive.
    const second = await launchWithWorker(
      app,
      prepared.version,
      "Worker Reap After Quit",
    );
    strays.add(second.browserPid).add(second.workerPid);
    await app.close();

    // The app is expected to leave a live browser and its route alone on quit.
    // If the harness tears the session's whole process group down instead, the
    // orphan case cannot be observed here — say so rather than asserting on it.
    if (!processExists(second.browserPid) || !processExists(second.workerPid)) {
      console.warn(
        "Skipping the app-closed orphan check: the driver terminated the browser and/or worker along with the app",
      );
      return;
    }

    process.kill(second.browserPid, "SIGKILL");
    await waitForCondition(
      () => !processExists(second.browserPid),
      `Wayfern ${second.browserPid} to exit`,
    );
    await waitForCondition(
      () => !processExists(second.workerPid),
      `orphaned donut-proxy ${second.workerPid} to reap itself with no app running`,
    );
  } finally {
    for (const pid of strays) {
      if (pid && processExists(pid)) {
        try {
          process.kill(pid, "SIGKILL");
        } catch {
          // Already gone.
        }
      }
    }
    await app.close();
  }
});

// A browser that closes takes its proxy worker with it as soon as the app sees
// the exit. The worker's own watchdog (15 s polls, two misses) and the app's
// sweep (30 s, two misses) each take half a minute or more, so the 12 s budget
// below holds only through the app's immediate stop. An ephemeral profile's
// in-memory directory never outlives its browser either, not even one that
// exits while the app is closed: a directory left behind keeps the macOS RAM
// disk mounted after Donut quits, so macOS lists Donut as running in the
// background, and keeps the Windows RAM volume's host process running.
test("a closed browser takes its proxy worker and in-memory profile with it", async () => {
  assert.ok(process.env.WAYFERN_TEST_TOKEN, "WAYFERN_TEST_TOKEN is required");
  const name = "browser-exit-cleanup";
  const ephemeralRoot = path.join(
    process.env.DONUT_E2E_RUN_ROOT,
    "sessions",
    name,
    "ephemeral",
  );
  const app = appFromEnvironment(name, {
    seedVersionCache:
      cachedFixtureVersion(process.env.DONUT_E2E_PROJECT_ROOT) ?? false,
    wayfernTermsAccepted: false,
    extraEnv: { DONUTBROWSER_EPHEMERAL_ROOT: ephemeralRoot },
  });

  const strays = new Set();
  const launchEphemeral = async (version, profileName) => {
    const profile = await app.invoke("create_browser_profile_new", {
      name: profileName,
      browserStr: "wayfern",
      version,
      releaseType: "stable",
      proxyId: null,
      vpnId: null,
      wayfernConfig: {
        fingerprint: null,
        randomize_fingerprint_on_launch: false,
        geoip: false,
      },
      groupId: null,
      ephemeral: true,
      dnsBlocklist: null,
      launchHook: null,
    });
    const launched = await app.invoke("launch_browser_profile", {
      profile,
      url: `${fixtureUrl}/worker-lifecycle`,
    });
    const browserPid = launched.process_id;
    assert.ok(browserPid, "Wayfern must report a process id");
    strays.add(browserPid);
    const worker = await app.waitFor(
      async () =>
        (await readWorkerConfigs(app)).find(
          (config) => config.profile_id === profile.id && config.pid,
        ),
      { description: `the proxy worker of ${profileName}` },
    );
    strays.add(worker.pid);
    const dir = path.join(ephemeralRoot, profile.id);
    assert.ok(
      existsSync(dir),
      "an ephemeral profile runs from its in-memory directory",
    );
    return { profile, browserPid, workerPid: worker.pid, dir };
  };
  const killBrowser = async (pid) => {
    if (processExists(pid)) process.kill(pid, "SIGKILL");
    await waitForCondition(() => !processExists(pid), `Wayfern ${pid} to exit`);
  };

  try {
    const prepared = await prepareWayfern(
      app,
      process.env.DONUT_E2E_PROJECT_ROOT,
    );
    if (!app.session) await app.start();
    if (!(await app.invoke("check_wayfern_terms_accepted"))) {
      await app.invoke("accept_wayfern_terms");
    }

    // The app is up and the browser goes away.
    const first = await launchEphemeral(prepared.version, "Closed Beside App");
    await killBrowser(first.browserPid);
    await waitForCondition(
      () => !processExists(first.workerPid),
      `donut-proxy ${first.workerPid} to stop with its browser`,
      12_000,
    );
    await waitForCondition(
      () => !existsSync(first.dir),
      `the in-memory directory of ${first.profile.id} to be erased`,
      12_000,
    );

    // The browser goes away while the app is closed. What it leaves behind
    // is put back in place, so the next start must erase it whatever the
    // harness did to the browser when it closed the app.
    const second = await launchEphemeral(prepared.version, "Closed After App");
    await app.close();
    await killBrowser(second.browserPid);
    await mkdir(second.dir, { recursive: true });
    await writeFile(path.join(second.dir, "Cookies"), "left behind");
    await app.start();
    await waitForCondition(
      () => !existsSync(second.dir),
      `the next start to erase the directory ${second.profile.id} left behind`,
    );
    const left = await readdir(ephemeralRoot);
    assert.deepEqual(left, [], "no in-memory profile outlives its browser");
  } finally {
    for (const pid of strays) {
      if (pid && processExists(pid)) {
        try {
          process.kill(pid, "SIGKILL");
        } catch {
          // Already gone.
        }
      }
    }
    await app.close();
  }
});

// Two things nothing else covers. First, that an assigned extension group
// actually reaches Wayfern: a loaded MV3 extension registers a
// `chrome-extension://<id>/background.js` service-worker target, so CDP can see
// it from outside. Second, that staging is per profile. It used to be one
// shared `extensions/unpacked` directory wiped on every launch, and because
// Chromium records the absolute staging path and reads those files lazily for
// the life of the process instead of copying them into the profile, launching a
// second profile broke the extension in every browser already running.
test("an assigned extension group reaches Wayfern and each profile stages its own copy", async () => {
  assert.ok(process.env.WAYFERN_TEST_TOKEN, "WAYFERN_TEST_TOKEN is required");
  const localWayfernVersion = cachedFixtureVersion(
    process.env.DONUT_E2E_PROJECT_ROOT,
  );
  const app = appFromEnvironment("browser-extensions", {
    seedVersionCache: localWayfernVersion ?? false,
    wayfernTermsAccepted: false,
  });
  const launched = [];
  try {
    const prepared = await prepareWayfern(
      app,
      process.env.DONUT_E2E_PROJECT_ROOT,
    );
    if (!app.session) await app.start();
    if (!(await app.invoke("check_wayfern_terms_accepted"))) {
      await app.invoke("accept_wayfern_terms");
    }

    const extension = await app.invoke("add_unpacked_extension", {
      name: "Donut Launch Fixture",
      path: await writeUnpackedExtension(
        path.join(app.root, "fixtures", "loaded-extension"),
        { name: "Donut Launch Fixture", version: "1.0.0" },
      ),
      link: false,
    });
    const group = await app.invoke("create_extension_group", {
      name: "Launch Extensions",
    });
    await app.invoke("add_extension_to_group", {
      groupId: group.id,
      extensionId: extension.id,
    });

    const settings = await app.invoke("get_app_settings");
    const saved = await app.invoke("save_app_settings", {
      settings: {
        ...settings,
        api_enabled: true,
        api_port: 0,
        api_token: null,
        onboarding_completed: true,
      },
    });
    const base = `http://127.0.0.1:${await app.invoke("start_api_server", { port: 0 })}`;

    const stagedManifest = (profileId) =>
      path.join(
        app.dataRoot,
        "data",
        "extensions",
        "unpacked",
        profileId,
        extension.id,
        "manifest.json",
      );
    // Wayfern 158 runs a component extension of its own (`thunk.js`), so
    // only the assigned extension's worker counts.
    const extensionWorkers = async (debuggingPort) => {
      const targets = await fetch(
        `http://127.0.0.1:${debuggingPort}/json`,
      ).then((response) => response.json());
      return targets.filter(
        (target) =>
          target.type === "service_worker" &&
          /^chrome-extension:\/\/\w+\/background\.js$/.test(String(target.url)),
      );
    };
    const launchWithExtension = async (name) => {
      const profile = await createRealProfile(app, prepared.version, name);
      assert.equal(
        (
          await app.invoke("assign_extension_group_to_profile", {
            profileId: profile.id,
            extensionGroupId: group.id,
          })
        ).extension_group_id,
        group.id,
      );
      const run = await request(`${base}/v1/profiles/${profile.id}/run`, {
        method: "POST",
        token: saved.api_token,
        body: { url: `${fixtureUrl}/extension-launch`, headless: true },
      });
      assert.equal(run.response.status, 200, JSON.stringify(run.value));
      const record = {
        profile,
        debuggingPort: run.value.remote_debugging_port,
      };
      launched.push(record);
      const workers = await app.waitFor(
        async () => {
          const found = await extensionWorkers(record.debuggingPort);
          return found.length > 0 ? found : null;
        },
        {
          timeoutMs: 60_000,
          description: `the extension's service worker in ${name}`,
        },
      );
      assert.match(
        workers[0].url,
        /^chrome-extension:\/\/\w+\/background\.js$/,
      );
      return record;
    };

    const first = await launchWithExtension("Extension Launch One");
    assert.ok(
      existsSync(stagedManifest(first.profile.id)),
      "the first profile must stage the extension under its own id",
    );
    if (process.platform !== "win32") {
      // The staged path is what Chromium was handed, and it is per profile.
      const running = (await app.invoke("list_browser_profiles")).find(
        (item) => item.id === first.profile.id,
      );
      const command = execFileSync(
        "ps",
        ["-ww", "-o", "command=", "-p", String(running.process_id)],
        { encoding: "utf8" },
      );
      assert.ok(
        command.includes(
          `--load-extension=${path.dirname(stagedManifest(first.profile.id))}`,
        ),
        "Wayfern must be pointed at this profile's own staged copy",
      );
    }
    await launchWithExtension("Extension Launch Two");

    // The regression itself: the second launch must not have taken the first
    // profile's files with it. The staged manifest is what its running browser
    // is still reading from.
    for (const { profile } of launched) {
      assert.ok(
        existsSync(stagedManifest(profile.id)),
        `${profile.name} lost its staged extension to another profile's launch`,
      );
    }

    for (const { profile } of launched) {
      const running = (await app.invoke("list_browser_profiles")).find(
        (item) => item.id === profile.id,
      );
      await app.invoke("kill_browser_profile", { profile: running });
      await waitForProcessExit(app, running.process_id);
    }
    await app.invoke("stop_api_server");
  } catch (error) {
    await app.capture("failure");
    throw error;
  } finally {
    if (app.session) {
      const running = await app.invoke("list_browser_profiles").catch(() => []);
      for (const { profile } of launched) {
        const record = running.find((item) => item.id === profile.id);
        if (record?.process_id && processExists(record.process_id)) {
          await app
            .invoke("kill_browser_profile", { profile: record })
            .catch(() => {});
        }
      }
    }
    await app.close();
  }
});

/// The browser's remote-debugging port, read off its own command line: an
/// interactive launch does not hand the port back the way an API run does.
function debuggingPortOf(pid) {
  const command = execFileSync(
    "ps",
    ["-ww", "-o", "command=", "-p", String(pid)],
    { encoding: "utf8" },
  );
  const match = command.match(/--remote-debugging-port=(\d+)/);
  assert.ok(match, `no debugging port on the command line: ${command}`);
  return { port: Number(match[1]), command };
}

async function targetUrls(port) {
  const targets = await fetch(`http://127.0.0.1:${port}/json`).then((r) =>
    r.json(),
  );
  return targets
    .filter((target) => target.type === "page")
    .map((target) => target.url);
}

test("an interactive launch continues the last session", async () => {
  assert.ok(process.env.WAYFERN_TEST_TOKEN, "WAYFERN_TEST_TOKEN is required");
  const localWayfernVersion = cachedFixtureVersion(
    process.env.DONUT_E2E_PROJECT_ROOT,
  );
  const app = appFromEnvironment("browser-session", {
    seedVersionCache: localWayfernVersion ?? false,
    wayfernTermsAccepted: false,
  });
  let browserPid;
  try {
    const prepared = await prepareWayfern(
      app,
      process.env.DONUT_E2E_PROJECT_ROOT,
    );
    if (!app.session) await app.start();
    await app.invoke("accept_wayfern_terms");

    const profile = await createRealProfile(
      app,
      prepared.version,
      "Session Restore",
    );
    // The geoip match stores the exit's timezone.
    await app.invoke("download_geoip_database");
    await app.invoke("match_profile_fingerprint_to_exit", {
      profileId: profile.id,
      exitIp: "8.8.8.8",
    });
    const stored = (await app.invoke("list_browser_profiles")).find(
      (p) => p.id === profile.id,
    );
    const location = JSON.parse(stored.wayfern_config.location);
    assert.equal(typeof location.timezone, "string");
    const userDataDir = path.join(
      app.dataRoot,
      "data",
      "profiles",
      profile.id,
      "profile",
    );

    const launch = async (url) => {
      const current = (await app.invoke("list_browser_profiles")).find(
        (p) => p.id === profile.id,
      );
      const launched = await app.invoke("launch_browser_profile", {
        profile: current,
        url,
      });
      assert.ok(launched.process_id);
      browserPid = launched.process_id;
      return launched;
    };
    const stop = async () => {
      const current = (await app.invoke("list_browser_profiles")).find(
        (p) => p.id === profile.id,
      );
      await app.invoke("kill_browser_profile", { profile: current });
      await waitForProcessExit(app, browserPid);
    };
    const waitForTargets = async (port, expected) => {
      let seen = [];
      await app
        .waitFor(
          async () => {
            seen = await targetUrls(port).catch(() => []);
            return expected.every((needle) =>
              seen.some((url) => url.includes(needle)),
            );
          },
          { timeoutMs: 30_000, description: `targets ${expected.join(", ")}` },
        )
        .catch(() => {
          // The URLs it did see are the whole diagnosis: a restore that
          // dropped one tab looks identical to one that never ran.
          assert.fail(
            `waiting for ${expected.join(", ")} but the browser had ${
              seen.length ? seen.join(", ") : "no page targets"
            }`,
          );
        });
    };

    // First session: two tabs.
    const first = await launch(`${fixtureUrl}/session-a`);
    const { port: firstPort, command } = debuggingPortOf(first.process_id);
    assert.match(command, /--restore-last-session/);
    assert.match(command, /--wayfern-identity-file=/);
    const identityFile = JSON.parse(
      await readFile(path.join(userDataDir, "wayfern-identity.json"), "utf8"),
    );
    assert.equal(identityFile.identityId, stored.wayfern_config.identity_id);
    assert.equal(identityFile.timezone, location.timezone);
    // A profile with no OS set names the host OS.
    assert.equal(
      identityFile.operatingSystem,
      stored.wayfern_config.os ?? currentHostOs(),
    );
    await waitForTargets(firstPort, ["/session-a"]);
    await app.invoke("open_url_with_profile", {
      profileId: profile.id,
      url: `${fixtureUrl}/session-b`,
    });
    await waitForTargets(firstPort, ["/session-a", "/session-b"]);
    await stop();
    const preferences = JSON.parse(
      await readFile(path.join(userDataDir, "Default", "Preferences"), "utf8"),
    );
    assert.equal(
      preferences.profile?.exit_type,
      "Normal",
      "a stop must run the browser's own shutdown so the session is written",
    );

    // Second session: both tabs come back, and the launch URL gets its own
    // tab instead of replacing a restored one.
    const second = await launch(`${fixtureUrl}/session-c`);
    const { port: secondPort } = debuggingPortOf(second.process_id);
    await waitForTargets(secondPort, [
      "/session-a",
      "/session-b",
      "/session-c",
    ]);

    // A browser that died hard still comes back, with no bubble to answer.
    // Chromium commits a tab change to the session file on a short delay, so a
    // kill in the same second loses the newest tab through no fault of the
    // launcher; wait for the write before pulling the plug.
    await new Promise((resolve) => setTimeout(resolve, 6_000));
    process.kill(second.process_id, "SIGKILL");
    await waitForProcessExit(app, second.process_id);
    await app.waitFor(
      async () =>
        !(await app.invoke("check_browser_status", {
          profile: (
            await app.invoke("list_browser_profiles")
          ).find((p) => p.id === profile.id),
        })),
      { description: "the app to notice the killed browser" },
    );
    const third = await launch(null);
    const { port: thirdPort } = debuggingPortOf(third.process_id);
    await waitForTargets(thirdPort, ["/session-a", "/session-b", "/session-c"]);
    await stop();

    // Switched off, the profile starts on a fresh tab.
    await app.invoke("update_wayfern_config", {
      profileId: profile.id,
      config: { ...stored.wayfern_config, restore_session: false },
    });
    const fourth = await launch(`${fixtureUrl}/session-d`);
    const { port: fourthPort, command: fourthCommand } = debuggingPortOf(
      fourth.process_id,
    );
    assert.doesNotMatch(fourthCommand, /--restore-last-session/);
    await waitForTargets(fourthPort, ["/session-d"]);
    assert.ok(
      !(await targetUrls(fourthPort)).some((url) => url.includes("/session-a")),
      "a profile with restore switched off must not reopen the old session",
    );
    await stop();
    await app.invoke("delete_profile", { profileId: profile.id });
  } catch (error) {
    await app.capture("failure");
    throw error;
  } finally {
    if (app.session && browserPid && processExists(browserPid)) {
      const profile = (
        await app.invoke("list_browser_profiles").catch(() => [])
      ).find((item) => item.process_id === browserPid);
      if (profile)
        await app.invoke("kill_browser_profile", { profile }).catch(() => {});
    }
    await app.close();
  }
});

test("a profile an older app version stored still launches", async () => {
  assert.ok(process.env.WAYFERN_TEST_TOKEN, "WAYFERN_TEST_TOKEN is required");
  const localWayfernVersion = cachedFixtureVersion(
    process.env.DONUT_E2E_PROJECT_ROOT,
  );
  const app = appFromEnvironment("browser-legacy-payload", {
    seedVersionCache: localWayfernVersion ?? false,
    wayfernTermsAccepted: false,
  });
  let browserPid;
  try {
    const prepared = await prepareWayfern(
      app,
      process.env.DONUT_E2E_PROJECT_ROOT,
    );
    if (!app.session) await app.start();
    await app.invoke("accept_wayfern_terms");

    const profile = await createRealProfile(
      app,
      prepared.version,
      "Stored By 0.30",
    );

    // The file as v0.30 wrote it: the whole device payload, no identity, and
    // none of the fields added since.
    const metadataFile = path.join(
      app.dataRoot,
      "data",
      "profiles",
      profile.id,
      "metadata.json",
    );
    const stored = JSON.parse(await readFile(metadataFile, "utf8"));
    // Set, so listing the profiles never rewrites the file in the new shape.
    assert.equal(typeof stored.host_os, "string");
    delete stored.temporary;
    for (const key of [
      "webrtc_mode",
      "persona",
      "camera_file",
      "camera_crop",
      "restore_session",
      "identity_overrides",
      "location",
    ]) {
      delete stored.wayfern_config[key];
    }
    stored.wayfern_config.identity_id = null;
    stored.wayfern_config.fingerprint = JSON.stringify({
      userAgent:
        "Mozilla/5.0 (Macintosh; Intel Mac OS X 10_15_7) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/151.0.0.0 Safari/537.36",
      platform: "MacIntel",
      vendor: "Google Inc.",
      hardwareConcurrency: 8,
      deviceMemory: 8,
      maxTouchPoints: 0,
      screenWidth: 1512,
      screenHeight: 982,
      screenAvailWidth: 1512,
      screenAvailHeight: 944,
      screenColorDepth: 30,
      devicePixelRatio: 2,
      language: "en-US",
      languages: ["en-US", "en"],
      timezone: "Europe/Berlin",
      timezoneOffset: -120,
    });
    await writeFile(metadataFile, JSON.stringify(stored, null, 2));

    const legacy = (await app.invoke("list_browser_profiles")).find(
      (p) => p.id === profile.id,
    );
    assert.equal(legacy.wayfern_config.identity_id, null);
    const launched = await app.invoke("launch_browser_profile", {
      profile: legacy,
    });
    assert.ok(launched.process_id);
    browserPid = launched.process_id;

    const converted = (await app.invoke("list_browser_profiles")).find(
      (p) => p.id === profile.id,
    );
    assert.equal(
      typeof converted.wayfern_config.identity_id,
      "string",
      "the launch must give the profile an identity id",
    );
    assert.equal(
      converted.wayfern_config.fingerprint,
      undefined,
      "after the launch the profile must store no device payload",
    );
    await app.invoke("kill_browser_profile", { profile: converted });
    await waitForProcessExit(app, browserPid);
    await app.invoke("delete_profile", { profileId: profile.id });
  } catch (error) {
    await app.capture("failure");
    throw error;
  } finally {
    if (app.session && browserPid && processExists(browserPid)) {
      const profile = (
        await app.invoke("list_browser_profiles").catch(() => [])
      ).find((item) => item.process_id === browserPid);
      if (profile)
        await app.invoke("kill_browser_profile", { profile }).catch(() => {});
    }
    await app.close();
  }
});

test("a profile asked for on a build too old to run is created on the newest one", async () => {
  assert.ok(process.env.WAYFERN_TEST_TOKEN, "WAYFERN_TEST_TOKEN is required");
  const localWayfernVersion = cachedFixtureVersion(
    process.env.DONUT_E2E_PROJECT_ROOT,
  );
  const app = appFromEnvironment("browser-older-build", {
    seedVersionCache: localWayfernVersion ?? false,
    wayfernTermsAccepted: false,
  });
  try {
    const prepared = await prepareWayfern(
      app,
      process.env.DONUT_E2E_PROJECT_ROOT,
    );
    if (!app.session) await app.start();
    await app.invoke("accept_wayfern_terms");

    // The create dialog sends an older build when that is the one it lists.
    const profile = await createRealProfile(
      app,
      "156.0.8078.80",
      "Asked For 156",
    );
    assert.equal(profile.version, prepared.version);
    assert.equal(typeof profile.wayfern_config.identity_id, "string");
    await app.invoke("delete_profile", { profileId: profile.id });
  } catch (error) {
    await app.capture("failure");
    throw error;
  } finally {
    await app.close();
  }
});

test("start pages open on a launch from the app, and a given URL replaces them", async () => {
  assert.ok(process.env.WAYFERN_TEST_TOKEN, "WAYFERN_TEST_TOKEN is required");
  const app = appFromEnvironment("browser-start-pages", {
    seedVersionCache:
      cachedFixtureVersion(process.env.DONUT_E2E_PROJECT_ROOT) ?? false,
    wayfernTermsAccepted: false,
  });
  let browserPid;
  try {
    const prepared = await prepareWayfern(
      app,
      process.env.DONUT_E2E_PROJECT_ROOT,
    );
    if (!app.session) await app.start();
    await app.invoke("accept_wayfern_terms");
    const profile = await createRealProfile(
      app,
      prepared.version,
      "Start Pages",
    );
    const one = `${fixtureUrl}/start-page-one`;
    const two = `${fixtureUrl}/start-page-two`;
    const withPages = await app.invoke("update_profile_start_urls", {
      profileId: profile.id,
      startUrls: [one, " ", two],
    });
    assert.deepEqual(withPages.start_urls, [one, two]);

    const openPages = async (pid) => {
      const port = processCommandLine(pid).match(
        /--remote-debugging-port=(\d+)/,
      )?.[1];
      if (!port) return [];
      const targets = await fetch(`http://127.0.0.1:${port}/json`)
        .then((response) => response.json())
        .catch(() => []);
      return targets
        .filter((target) => target.type === "page")
        .map((target) => target.url);
    };
    const stop = async () => {
      const current = (await app.invoke("list_browser_profiles")).find(
        (p) => p.id === profile.id,
      );
      await app.invoke("kill_browser_profile", { profile: current });
      await waitForProcessExit(app, current.process_id);
      browserPid = undefined;
    };

    const launched = await app.invoke("launch_browser_profile", {
      profile: withPages,
    });
    browserPid = launched.process_id;
    const pages = await app.waitFor(
      async () => {
        const urls = await openPages(browserPid);
        return urls.includes(one) && urls.includes(two) ? urls : false;
      },
      { timeoutMs: 30_000, description: "both start pages open" },
    );
    assert.equal(pages.length, 2, `only the start pages: ${pages}`);
    await stop();

    const given = `${fixtureUrl}/given-url`;
    const relaunched = await app.invoke("launch_browser_profile", {
      profile: (await app.invoke("list_browser_profiles")).find(
        (p) => p.id === profile.id,
      ),
      url: given,
    });
    browserPid = relaunched.process_id;
    const replaced = await app.waitFor(
      async () => {
        const urls = await openPages(browserPid);
        return urls.includes(given) ? urls : false;
      },
      { timeoutMs: 30_000, description: "the given URL open" },
    );
    assert.ok(
      !replaced.includes(one) && !replaced.includes(two),
      `a given URL replaces the start pages: ${replaced}`,
    );
    await stop();
    await app.invoke("delete_profile", { profileId: profile.id });
  } catch (error) {
    await app.capture("failure");
    throw error;
  } finally {
    if (app.session && browserPid && processExists(browserPid)) {
      const running = (
        await app.invoke("list_browser_profiles").catch(() => [])
      ).find((item) => item.process_id === browserPid);
      if (running)
        await app
          .invoke("kill_browser_profile", { profile: running })
          .catch(() => {});
    }
    await app.close();
  }
});

test("a profile from a table gets its device at its first launch and has its cookies", async () => {
  assert.ok(process.env.WAYFERN_TEST_TOKEN, "WAYFERN_TEST_TOKEN is required");
  const app = appFromEnvironment("browser-table-row", {
    seedVersionCache:
      cachedFixtureVersion(process.env.DONUT_E2E_PROJECT_ROOT) ?? false,
    wayfernTermsAccepted: false,
  });
  let cdp;
  let running;
  try {
    await prepareWayfern(app, process.env.DONUT_E2E_PROJECT_ROOT);
    if (!app.session) await app.start();
    await app.invoke("accept_wayfern_terms");

    const site = new URL(fixtureUrl).hostname;
    const cookies = JSON.stringify([
      {
        name: "from_table",
        value: "kept",
        domain: site,
        path: "/",
        expirationDate: Math.floor(Date.now() / 1000) + 86_400,
      },
    ]);
    const settings = { defaultName: "Profile {n}" };
    const { tableId, rows } = await app.invoke("open_profile_table", {
      source: {
        kind: "text",
        text: `Name\tCookies\tID\nFrom A Table\t"${cookies.replaceAll('"', '""')}"\trow-1`,
      },
      settings,
    });
    assert.equal(rows[0].outcome, "create", JSON.stringify(rows[0]));
    const [made] = await app.invoke("import_profile_table", {
      tableId,
      settings,
    });
    assert.equal(made.status, "created", JSON.stringify(made));
    await app.invoke("close_profile_table", { tableId });

    const stored = async () =>
      (await app.invoke("list_browser_profiles")).find(
        (profile) => profile.external_id === "row-1",
      );
    const imported = await stored();
    assert.equal(imported.wayfern_config.identity_id ?? null, null);

    running = await app.invoke("launch_browser_profile", {
      profile: imported,
      url: `${fixtureUrl}/table`,
    });
    const port = Number(
      processCommandLine(running.process_id).match(
        /--remote-debugging-port=(\d+)/,
      )[1],
    );
    cdp = await CdpClient.connect(port);
    await cdp.waitFor(`document.title === "Donut E2E Browser Fixture"`, {
      description: "fixture page title",
    });
    assert.match(await cdp.evaluate("document.cookie"), /from_table=kept/);
    cdp.close();
    cdp = null;

    const first = (await stored()).wayfern_config.identity_id;
    assert.equal(typeof first, "string", "the first launch makes the device");
    await app.invoke("kill_browser_profile", { profile: await stored() });
    await waitForProcessExit(app, running.process_id);

    running = await app.invoke("launch_browser_profile", {
      profile: await stored(),
    });
    assert.equal(
      (await stored()).wayfern_config.identity_id,
      first,
      "the next launch keeps the device",
    );
    await app.invoke("kill_browser_profile", { profile: await stored() });
    await waitForProcessExit(app, running.process_id);
    await app.invoke("delete_profile", { profileId: imported.id });
  } catch (error) {
    await app.capture("failure");
    throw error;
  } finally {
    cdp?.close();
    if (app.session && running && processExists(running.process_id)) {
      await app
        .invoke("kill_browser_profile", { profile: running })
        .catch(() => {});
    }
    await app.close();
  }
});

test("a batch from a template and a copy each get their own device", async () => {
  assert.ok(process.env.WAYFERN_TEST_TOKEN, "WAYFERN_TEST_TOKEN is required");
  const app = appFromEnvironment("browser-template-batch", {
    seedVersionCache:
      cachedFixtureVersion(process.env.DONUT_E2E_PROJECT_ROOT) ?? false,
    wayfernTermsAccepted: false,
  });
  try {
    const prepared = await prepareWayfern(
      app,
      process.env.DONUT_E2E_PROJECT_ROOT,
    );
    if (!app.session) await app.start();
    await app.invoke("accept_wayfern_terms");
    // A profile that already holds the name, so numbering continues after it.
    await createRealProfile(app, prepared.version, "Real Batch 1");
    const template = await app.invoke("create_profile_template", {
      name: "Real",
      settings: {
        tags: ["batch"],
        start_urls: ["shop.example"],
        wayfern_config: {
          geoip: false,
          randomize_fingerprint_on_launch: false,
        },
      },
    });

    const result = await app.invoke("bulk_create_profiles", {
      settings: template.settings,
      name: "Real Batch",
      count: 2,
    });
    assert.equal(result.error, null);
    assert.equal(result.cancelled, false);
    assert.deepEqual(
      result.created.map((p) => p.name),
      ["Real Batch 2", "Real Batch 3"],
    );
    const stored = (await app.invoke("list_browser_profiles")).filter((p) =>
      result.created.some((made) => made.id === p.id),
    );
    assert.equal(stored.length, 2);
    for (const profile of stored) {
      assert.deepEqual(profile.tags, ["batch"]);
      assert.deepEqual(profile.start_urls, ["https://shop.example/"]);
      assert.equal(profile.version, prepared.version);
    }
    const devices = stored.map(
      (p) => p.wayfern_config?.identity_id ?? p.wayfern_config?.fingerprint,
    );
    assert.ok(devices.every(Boolean), "every profile got a device");
    assert.notEqual(devices[0], devices[1], "no two profiles share a device");

    // A copy gets its own device when it is made, not at its first launch.
    const copy = await app.invoke("clone_profile", {
      profileId: stored[0].id,
      name: null,
    });
    assert.equal(copy.name, `${stored[0].name} (Copy)`);
    assert.equal(typeof copy.wayfern_config.identity_id, "string");
    assert.ok(
      !devices.includes(copy.wayfern_config.identity_id),
      "a copy does not share its source's device",
    );
    assert.deepEqual(copy.tags, ["batch"]);

    for (const profile of await app.invoke("list_browser_profiles")) {
      await app.invoke("delete_profile", {
        profileId: profile.id,
        permanent: true,
      });
    }
  } catch (error) {
    await app.capture("failure");
    throw error;
  } finally {
    await app.close();
  }
});

test("Local Storage that Donut writes, Wayfern reads, and what Wayfern writes exports", async () => {
  assert.ok(process.env.WAYFERN_TEST_TOKEN, "WAYFERN_TEST_TOKEN is required");
  const app = appFromEnvironment("browser-local-storage", {
    seedVersionCache:
      cachedFixtureVersion(process.env.DONUT_E2E_PROJECT_ROOT) ?? false,
    wayfernTermsAccepted: false,
  });
  let browserPid;
  try {
    const prepared = await prepareWayfern(
      app,
      process.env.DONUT_E2E_PROJECT_ROOT,
    );
    if (!app.session) await app.start();
    await app.invoke("accept_wayfern_terms");
    const profile = await createRealProfile(
      app,
      prepared.version,
      "Local Storage",
    );
    const origin = new URL(fixtureUrl).origin;
    const imported = await app.invoke("import_profile_storage_state", {
      profileId: profile.id,
      content: JSON.stringify({
        origins: [
          {
            origin,
            localStorage: [
              { name: "imported", value: "from Donut" },
              { name: "unicode", value: "日本語 🍩" },
            ],
            // Playwright's shape: a store with an in-line key and an index,
            // and one with out-of-line keys and an encoded (Date) value.
            indexedDB: [
              {
                name: "shop",
                version: 2,
                stores: [
                  {
                    name: "cart",
                    autoIncrement: false,
                    keyPath: "id",
                    records: [{ value: { id: 1, item: "donut" } }],
                    indexes: [
                      {
                        name: "by_item",
                        keyPath: "item",
                        multiEntry: false,
                        unique: false,
                      },
                    ],
                  },
                  {
                    name: "kv",
                    autoIncrement: false,
                    records: [
                      {
                        key: "when",
                        valueEncoded: { d: "2026-10-12T00:00:00.000Z" },
                      },
                    ],
                    indexes: [],
                  },
                ],
              },
            ],
          },
        ],
      }),
    });
    assert.equal(imported.items, 2);
    assert.equal(imported.indexed_db_records, 2);

    const launched = await app.invoke("launch_browser_profile", {
      profile: (await app.invoke("list_browser_profiles")).find(
        (p) => p.id === profile.id,
      ),
      url: `${fixtureUrl}/local-storage`,
    });
    browserPid = launched.process_id;
    const port = processCommandLine(browserPid).match(
      /--remote-debugging-port=(\d+)/,
    )?.[1];
    assert.ok(port, "the launch exposes a debugging port");
    const cdp = await CdpClient.connect(Number(port));
    await cdp.waitFor(`location.pathname === "/local-storage"`, {
      description: "the fixture page",
    });
    assert.equal(
      await cdp.evaluate("localStorage.getItem('imported')"),
      "from Donut",
    );
    assert.equal(
      await cdp.evaluate("localStorage.getItem('unicode')"),
      "日本語 🍩",
    );
    await cdp.evaluate("localStorage.setItem('written', 'by Wayfern'); true");
    const inShop = (body) =>
      cdp.evaluate(`(async () => {
        const db = await new Promise((resolve, reject) => {
          const open = indexedDB.open("shop");
          open.onsuccess = () => resolve(open.result);
          open.onerror = () => reject(open.error);
        });
        const read = (store, key) => new Promise((resolve, reject) => {
          const get = db.transaction(store).objectStore(store).get(key);
          get.onsuccess = () => resolve(get.result);
          get.onerror = () => reject(get.error);
        });
        const result = await (${body})(db, read);
        db.close();
        return result;
      })()`);
    assert.equal(
      await inShop("async (db, read) => (await read('cart', 1)).item"),
      "donut",
    );
    assert.equal(
      await inShop(
        "async (db, read) => (await read('kv', 'when')) instanceof Date",
      ),
      true,
    );
    await inShop(`(db) => new Promise((resolve, reject) => {
      const tx = db.transaction("cart", "readwrite");
      tx.objectStore("cart").put({ id: 2, item: "cruller" });
      tx.oncomplete = () => resolve(true);
      tx.onerror = () => reject(tx.error);
    })`);
    // Chromium commits Local Storage to disk a few seconds after a change.
    await new Promise((resolve) => setTimeout(resolve, 8_000));
    cdp.close?.();

    const running = (await app.invoke("list_browser_profiles")).find(
      (p) => p.id === profile.id,
    );
    await app.invoke("kill_browser_profile", { profile: running });
    await waitForProcessExit(app, browserPid);
    browserPid = undefined;

    const exported = JSON.parse(
      await app.invoke("export_profile_storage_state", {
        profileId: profile.id,
        includeCookies: false,
      }),
    );
    const site = exported.origins.find((o) => o.origin === origin);
    assert.ok(
      site,
      `the fixture origin is exported: ${JSON.stringify(exported.origins)}`,
    );
    const items = Object.fromEntries(
      site.localStorage.map((i) => [i.name, i.value]),
    );
    assert.equal(items.imported, "from Donut");
    assert.equal(items.written, "by Wayfern");
    assert.equal(site.indexedDB, undefined, "IndexedDB only when asked for");

    // With IndexedDB the closed profile opens headless for a moment.
    const withDatabases = JSON.parse(
      await app.invoke("export_profile_storage_state", {
        profileId: profile.id,
        includeCookies: false,
        includeIndexedDb: true,
      }),
    );
    const shop = withDatabases.origins
      .find((o) => o.origin === origin)
      ?.indexedDB?.find((db) => db.name === "shop");
    assert.ok(shop, JSON.stringify(withDatabases.origins));
    assert.equal(shop.version, 2);
    const cart = shop.stores.find((store) => store.name === "cart");
    assert.equal(cart.keyPath, "id");
    assert.deepEqual(cart.records.map((record) => record.value.item).sort(), [
      "cruller",
      "donut",
    ]);
    assert.equal(cart.indexes[0].name, "by_item");
    const kv = shop.stores.find((store) => store.name === "kv");
    assert.deepEqual(kv.records, [
      { key: "when", valueEncoded: { d: "2026-10-12T00:00:00.000Z" } },
    ]);
    assert.equal(
      (await app.invoke("list_browser_profiles")).find(
        (p) => p.id === profile.id,
      ).process_id,
      null,
      "the headless browser is closed again",
    );
    await app.invoke("delete_profile", {
      profileId: profile.id,
      permanent: true,
    });
  } catch (error) {
    await app.capture("failure");
    throw error;
  } finally {
    if (app.session && browserPid && processExists(browserPid)) {
      const running = (
        await app.invoke("list_browser_profiles").catch(() => [])
      ).find((item) => item.process_id === browserPid);
      if (running)
        await app
          .invoke("kill_browser_profile", { profile: running })
          .catch(() => {});
    }
    await app.close();
  }
});

test("custom launch arguments reach only their Wayfern profile", async () => {
  assert.ok(process.env.WAYFERN_TEST_TOKEN, "WAYFERN_TEST_TOKEN is required");
  const app = appFromEnvironment("browser-launch-args", {
    seedVersionCache:
      cachedFixtureVersion(process.env.DONUT_E2E_PROJECT_ROOT) ?? false,
    wayfernTermsAccepted: false,
  });
  let cdp;
  try {
    const prepared = await prepareWayfern(
      app,
      process.env.DONUT_E2E_PROJECT_ROOT,
    );
    if (!app.session) await app.start();
    await app.invoke("accept_wayfern_terms");
    const profile = await createRealProfile(
      app,
      prepared.version,
      "Launch Arguments",
    );
    const other = await createRealProfile(
      app,
      prepared.version,
      "Default Arguments",
    );
    // Not --disable-gpu: headless Chromium on Linux swaps it for
    // --use-angle=swiftshader-webgl in the command line that ps shows.
    const custom = [
      "--mute-audio",
      "--ignore-gpu-blocklist",
      "--renderer-process-limit=4",
      "--disable-features=DonutLaunchArgsTest",
    ];
    await app.invoke("update_wayfern_config", {
      profileId: profile.id,
      config: { ...profile.wayfern_config, launch_args: custom },
    });
    const stored = (await app.invoke("list_browser_profiles")).find(
      (p) => p.id === profile.id,
    );
    const settings = await app.invoke("get_app_settings");
    const savedSettings = await app.invoke("save_app_settings", {
      settings: {
        ...settings,
        api_enabled: true,
        api_port: 0,
        api_token: null,
      },
    });
    const port = await app.invoke("start_api_server", { port: 0 });
    const launch = async () => {
      const result = await request(
        `http://127.0.0.1:${port}/v1/profiles/${profile.id}/run`,
        {
          method: "POST",
          token: savedSettings.api_token,
          body: { url: "about:blank", headless: true },
        },
      );
      assert.equal(result.response.status, 200, JSON.stringify(result.value));
      return result.value;
    };
    const stop = async () => {
      const current = (await app.invoke("list_browser_profiles")).find(
        (p) => p.id === profile.id,
      );
      await app.invoke("kill_browser_profile", { profile: current });
      await waitForProcessExit(app, current.process_id);
    };
    const launched = await launch();
    cdp = await CdpClient.connect(launched.remote_debugging_port);
    const running = (await app.invoke("list_browser_profiles")).find(
      (p) => p.id === profile.id,
    );
    // Browser.getBrowserCommandLine needs --enable-automation, which a profile
    // may not set, so the OS command line is what is checked.
    const processArgs = processCommandLine(running.process_id);
    for (const argument of custom.filter(
      (arg) => !arg.startsWith("--disable-features="),
    )) {
      assert.ok(processArgs.includes(argument), argument);
    }
    const disabled = processArgs.match(/--disable-features=(\S+)/g) ?? [];
    assert.equal(disabled.length, 1, "one merged --disable-features switch");
    assert.equal(disabled[0], "--disable-features=DonutLaunchArgsTest");
    assert.ok(
      processArgs.includes(
        `--user-data-dir=${path.join(app.dataRoot, "data", "profiles", profile.id, "profile")}`,
      ),
    );
    assert.match(
      await app.invokeError("update_wayfern_config", {
        profileId: profile.id,
        config: { ...stored.wayfern_config, launch_args: [] },
      }),
      /running|PROFILE_RUNNING/i,
    );
    cdp.close();
    cdp = null;
    await stop();
    assert.deepEqual(
      (await app.invoke("list_browser_profiles")).find((p) => p.id === other.id)
        .wayfern_config.launch_args ?? [],
      [],
    );

    await app.invoke("update_wayfern_config", {
      profileId: profile.id,
      config: {
        ...stored.wayfern_config,
        launch_args: ["--mute-audio"],
      },
    });
    const relaunched = await launch();
    cdp = await CdpClient.connect(relaunched.remote_debugging_port);
    const current = (await app.invoke("list_browser_profiles")).find(
      (p) => p.id === profile.id,
    );
    assert.ok(
      !processCommandLine(current.process_id).includes(
        "--ignore-gpu-blocklist",
      ),
    );
    assert.ok(processCommandLine(current.process_id).includes("--mute-audio"));
    cdp.close();
    cdp = null;
    await stop();
  } catch (error) {
    await app.capture("failure");
    throw error;
  } finally {
    cdp?.close();
    if (app.session) {
      const profiles = await app
        .invoke("list_browser_profiles")
        .catch(() => []);
      for (const profile of profiles.filter((p) => p.process_id)) {
        await app.invoke("kill_browser_profile", { profile }).catch(() => {});
      }
    }
    await app.close();
  }
});

// An HTTP proxy on loopback that tunnels CONNECT straight out, so the route's
// exit is this machine's own public address.
// `asked` gets each destination it is asked for.
async function startConnectProxy(asked = []) {
  const server = http.createServer((_request, response) => {
    response.writeHead(405);
    response.end();
  });
  server.on("connect", (request, client, head) => {
    asked.push(request.url);
    const [host, port] = request.url.split(":");
    const upstream = net.connect(Number(port) || 443, host, () => {
      client.write("HTTP/1.1 200 Connection Established\r\n\r\n");
      if (head.length) upstream.write(head);
      upstream.pipe(client);
      client.pipe(upstream);
    });
    upstream.on("error", () => client.destroy());
    client.on("error", () => upstream.destroy());
  });
  await new Promise((resolve) => server.listen(0, "127.0.0.1", resolve));
  return server;
}

// The site sees the last proxy, and nothing reaches that one past the first.
test("a profile reaches a site through both proxies of a chain", async () => {
  assert.ok(process.env.WAYFERN_TEST_TOKEN, "WAYFERN_TEST_TOKEN is required");
  const app = appFromEnvironment("browser-proxy-chain", {
    seedVersionCache:
      cachedFixtureVersion(process.env.DONUT_E2E_PROJECT_ROOT) ?? false,
    wayfernTermsAccepted: false,
  });
  const firstAsked = [];
  const secondAsked = [];
  const first = await startConnectProxy(firstAsked);
  const second = await startConnectProxy(secondAsked);
  try {
    const prepared = await prepareWayfern(
      app,
      process.env.DONUT_E2E_PROJECT_ROOT,
    );
    if (!app.session) await app.start();
    await app.invoke("accept_wayfern_terms");
    const save = (name, server, viaProxyId) =>
      app.invoke("create_stored_proxy", {
        name,
        proxySettings: {
          proxy_type: "http",
          host: "127.0.0.1",
          port: server.address().port,
        },
        viaProxyId,
      });
    const entry = await save("Entry", first);
    const exit = await save("Exit", second, entry.id);
    const checked = await app.invoke("check_proxy_validity", {
      proxyId: exit.id,
      proxySettings: null,
    });
    assert.equal(checked.is_valid, true);
    assert.equal(checked.udp, "no", "UDP would leave past the first proxy");

    const created = await createRealProfile(app, prepared.version, "Chained");
    await app.invoke("update_profile_proxy", {
      profileId: created.id,
      proxyId: exit.id,
    });
    const profile = (await app.invoke("list_browser_profiles")).find(
      (candidate) => candidate.id === created.id,
    );
    firstAsked.length = 0;
    secondAsked.length = 0;
    await app.invoke("launch_browser_profile", {
      profile,
      url: "https://example.com/",
    });
    await app.waitFor(() => secondAsked.includes("example.com:443"), {
      timeoutMs: 60_000,
      description: "the site at the second proxy",
    });
    const toSecond = `127.0.0.1:${second.address().port}`;
    assert.deepEqual(
      [...new Set(firstAsked)],
      [toSecond],
      "the first proxy is asked for the second one only",
    );
    assert.equal(
      firstAsked.length >= secondAsked.length,
      true,
      "each connection to the second proxy came through the first",
    );

    const relays = async () =>
      (await readWorkerConfigs(app)).filter(
        (config) => config.relay_for === profile.id,
      );
    const [relay] = await relays();
    assert.ok(processExists(relay.pid), "the launch has its relay");
    // Without its first proxy the profile reaches nothing.
    first.closeAllConnections();
    first.close();
    const reached = secondAsked.length;
    const worker = (await readWorkerConfigs(app)).find(
      (config) => config.profile_id === profile.id,
    );
    await assert.rejects(assertWorkerRoute(worker.local_port));
    assert.equal(secondAsked.length, reached);

    const running = (await app.invoke("list_browser_profiles")).find(
      (candidate) => candidate.id === profile.id,
    );
    await app.invoke("kill_browser_profile", { profile: running });
    await app.waitFor(async () => (await relays()).length === 0, {
      description: "the relay to end with the browser",
    });
    assert.equal(processExists(relay.pid), false);
  } catch (error) {
    await app.capture("failure");
    throw error;
  } finally {
    if (app.session) {
      const profiles = await app
        .invoke("list_browser_profiles")
        .catch(() => []);
      for (const profile of profiles.filter((p) => p.process_id)) {
        await app.invoke("kill_browser_profile", { profile }).catch(() => {});
      }
    }
    await app.close();
    first.close();
    second.close();
  }
});

// Wayfern reports the route's exit as the public WebRTC address. A launch from
// the API on a cold app must hand it over the way a launch from the app does,
// with nothing measured before.
test("a launch from the API gives WebRTC the proxy's exit on a cold app", async () => {
  assert.ok(process.env.WAYFERN_TEST_TOKEN, "WAYFERN_TEST_TOKEN is required");
  const app = appFromEnvironment("browser-webrtc-exit", {
    seedVersionCache:
      cachedFixtureVersion(process.env.DONUT_E2E_PROJECT_ROOT) ?? false,
    wayfernTermsAccepted: false,
  });
  const proxyServer = await startConnectProxy();
  let cdp;
  try {
    const exitIp = (await (await fetch("https://api.ipify.org")).text()).trim();
    assert.ok(net.isIP(exitIp), `this machine's exit: ${exitIp}`);
    const prepared = await prepareWayfern(
      app,
      process.env.DONUT_E2E_PROJECT_ROOT,
    );
    if (!app.session) await app.start();
    await app.invoke("accept_wayfern_terms");
    const proxy = await app.invoke("create_stored_proxy", {
      name: "Loopback CONNECT",
      proxySettings: {
        proxy_type: "http",
        host: "127.0.0.1",
        port: proxyServer.address().port,
      },
    });
    const created = await createRealProfile(
      app,
      prepared.version,
      "WebRTC Exit",
    );
    await app.invoke("update_profile_proxy", {
      profileId: created.id,
      proxyId: proxy.id,
    });
    const profile = (await app.invoke("list_browser_profiles")).find(
      (p) => p.id === created.id,
    );
    await app.invoke("update_wayfern_config", {
      profileId: profile.id,
      config: { ...profile.wayfern_config, webrtc_mode: "tcp_only" },
    });
    const settings = await app.invoke("get_app_settings");
    const savedSettings = await app.invoke("save_app_settings", {
      settings: {
        ...settings,
        api_enabled: true,
        api_port: 0,
        api_token: null,
      },
    });
    const port = await app.invoke("start_api_server", { port: 0 });
    const result = await request(
      `http://127.0.0.1:${port}/v1/profiles/${profile.id}/run`,
      {
        method: "POST",
        token: savedSettings.api_token,
        body: { url: "about:blank", headless: true },
      },
    );
    assert.equal(result.response.status, 200, JSON.stringify(result.value));
    cdp = await CdpClient.connect(result.value.remote_debugging_port);
    const running = (await app.invoke("list_browser_profiles")).find(
      (p) => p.id === profile.id,
    );
    const args = processCommandLine(running.process_id);
    assert.ok(args.includes("--wayfern-webrtc-mode=tcp_only"), args);
    assert.ok(args.includes(`--wayfern-webrtc-exit-ip=${exitIp}`), args);
  } catch (error) {
    await app.capture("failure");
    throw error;
  } finally {
    cdp?.close();
    if (app.session) {
      const profiles = await app
        .invoke("list_browser_profiles")
        .catch(() => []);
      for (const profile of profiles.filter((p) => p.process_id)) {
        await app.invoke("kill_browser_profile", { profile }).catch(() => {});
      }
    }
    await app.close();
    proxyServer.close();
  }
});

// Two proxies of their own, one public address behind both: only the measured
// exit can show that the profiles share it.
test("two proxies with one exit IP warn once the setting is on, until the pair is accepted", async () => {
  assert.ok(process.env.WAYFERN_TEST_TOKEN, "WAYFERN_TEST_TOKEN is required");
  const app = appFromEnvironment("browser-shared-exit", {
    seedVersionCache:
      cachedFixtureVersion(process.env.DONUT_E2E_PROJECT_ROOT) ?? false,
    wayfernTermsAccepted: false,
  });
  const servers = [await startConnectProxy(), await startConnectProxy()];
  try {
    const prepared = await prepareWayfern(
      app,
      process.env.DONUT_E2E_PROJECT_ROOT,
    );
    if (!app.session) await app.start();
    await app.invoke("accept_wayfern_terms");
    const ids = [];
    for (const [index, server] of servers.entries()) {
      const proxy = await app.invoke("create_stored_proxy", {
        name: `Loopback ${index}`,
        proxySettings: {
          proxy_type: "http",
          host: "127.0.0.1",
          port: server.address().port,
        },
      });
      const created = await createRealProfile(
        app,
        prepared.version,
        `Shared Exit ${index}`,
      );
      await app.invoke("update_profile_proxy", {
        profileId: created.id,
        proxyId: proxy.id,
      });
      ids.push(created.id);
    }
    const [first, second] = ids;
    const stored = async (id) =>
      (await app.invoke("list_browser_profiles")).find((p) => p.id === id);
    const launch = async (id, consentToken = null) => {
      const launched = await app.invoke("launch_browser_profile", {
        profile: await stored(id),
        url: "about:blank",
        consentToken,
      });
      assert.ok(launched.process_id);
    };
    const stop = async (id) => {
      const profile = await stored(id);
      if (!profile.process_id) return;
      await app.invoke("kill_browser_profile", { profile });
      await waitForProcessExit(app, profile.process_id);
    };
    const checks = (profileId) =>
      app.invoke("get_profile_pre_launch_checks", { profileId });
    const saveSettings = async (change) =>
      app.invoke("save_app_settings", {
        settings: { ...(await app.invoke("get_app_settings")), ...change },
      });
    const exitsFile = path.join(app.dataRoot, "data", "profile_exits.json");

    // Off: both run with one exit and nothing is said or kept. The location
    // block is off, so the only finding can be the shared exit.
    await saveSettings({ fingerprint_gate_disabled: true });
    await launch(first);
    await launch(second);
    assert.deepEqual((await checks(second)).shared_exits, []);
    assert.equal(existsSync(exitsFile), false);
    await stop(first);
    await stop(second);

    await saveSettings({ warn_shared_exit: true });
    await launch(first);
    const kept = JSON.parse(await readFile(exitsFile, "utf8"));
    assert.deepEqual(Object.keys(kept), [first]);

    const refused = await app.invokeError("launch_browser_profile", {
      profile: await stored(second),
      url: "about:blank",
      consentToken: null,
    });
    const error = JSON.parse(refused.slice(refused.indexOf("{")));
    assert.equal(error.code, "EXIT_IP_SHARED");
    const [found] = JSON.parse(error.params.sharedExits);
    assert.equal(found.profile_id, first);
    assert.equal(found.profile_name, "Shared Exit 0");
    assert.equal(found.evidence, "now");
    assert.equal((await stored(second)).process_id ?? null, null);
    // The exit is measured now, so the next click asks before any launch.
    assert.equal((await checks(second)).shared_exits[0].profile_id, first);

    // Launch anyway, and closed again the other profile is weaker evidence.
    await launch(second, error.params.token);
    await stop(second);
    await stop(first);
    assert.equal((await checks(second)).shared_exits[0].evidence, "earlier");

    // The accepted pair is quiet in both directions.
    await app.invoke("ack_launch_gate", {
      profileId: second,
      ackFingerprint: false,
      ackExtensionKeys: [],
      ackSharedExitProfiles: [first],
    });
    assert.deepEqual((await checks(second)).shared_exits, []);
    assert.deepEqual((await checks(first)).shared_exits, []);
    await launch(second);
    await launch(first);

    await saveSettings({ warn_shared_exit: false });
    assert.equal(existsSync(exitsFile), false);
  } catch (error) {
    await app.capture("failure");
    throw error;
  } finally {
    if (app.session) {
      const profiles = await app
        .invoke("list_browser_profiles")
        .catch(() => []);
      for (const profile of profiles.filter((p) => p.process_id)) {
        await app.invoke("kill_browser_profile", { profile }).catch(() => {});
      }
    }
    await app.close();
    for (const server of servers) server.close();
  }
});

test("a password-protected profile keeps what each session saved", async () => {
  assert.ok(process.env.WAYFERN_TEST_TOKEN, "WAYFERN_TEST_TOKEN is required");
  const app = appFromEnvironment("browser-sealed", {
    seedVersionCache:
      cachedFixtureVersion(process.env.DONUT_E2E_PROJECT_ROOT) ?? false,
    wayfernTermsAccepted: false,
  });
  const password = "sealed-sessions";
  let cdp;
  let browserPid;
  try {
    const prepared = await prepareWayfern(
      app,
      process.env.DONUT_E2E_PROJECT_ROOT,
    );
    if (!app.session) await app.start();
    await app.invoke("accept_wayfern_terms");
    const profile = await createRealProfile(
      app,
      prepared.version,
      "Sealed Sessions",
    );
    await app.invoke("set_profile_password", {
      profileId: profile.id,
      password,
    });
    const sealedDir = path.join(
      app.dataRoot,
      "data",
      "profiles",
      profile.id,
      "profile",
    );
    const current = async () =>
      (await app.invoke("list_browser_profiles")).find(
        (p) => p.id === profile.id,
      );

    const saved = [];
    for (let session = 0; session < 3; session++) {
      if (await app.invoke("is_profile_locked", { profileId: profile.id })) {
        await app.invoke("unlock_profile", { profileId: profile.id, password });
      }
      const launched = await app.invoke("launch_browser_profile", {
        profile: await current(),
        url: `${fixtureUrl}/sealed`,
      });
      browserPid = launched.process_id;
      const port = Number(
        processCommandLine(browserPid).match(
          /--remote-debugging-port=(\d+)/,
        )[1],
      );
      cdp = await CdpClient.connect(port);
      await cdp.waitFor(`document.title === "Donut E2E Browser Fixture"`, {
        description: "fixture page title",
      });
      const cookies = await cdp.evaluate("document.cookie");
      for (const name of saved) {
        assert.match(
          cookies,
          new RegExp(`${name}=kept`),
          `session ${session} lost the cookie session ${name} saved`,
        );
      }
      const name = `sealed_${session}`;
      await cdp.evaluate(
        `document.cookie = "${name}=kept; Max-Age=86400; Path=/"`,
      );
      saved.push(name);
      cdp.close();
      cdp = null;

      // The cookie store commits every 30 s or at a clean shutdown, and a
      // browser asked to close in its first seconds does not shut down.
      await new Promise((resolve) => setTimeout(resolve, 32_000));
      await app.invoke("kill_browser_profile", { profile: await current() });
      await waitForProcessExit(app, browserPid);
      browserPid = null;
      assert.equal(
        await app.invoke("is_profile_locked", { profileId: profile.id }),
        true,
        "a quit is sealed and its key forgotten before Stop returns",
      );
      const names = await readdir(sealedDir);
      assert.ok(
        names.every((n) => /^[\w-]{32}$/.test(n) || n === ".donut-pw-verify"),
        `only sealed files belong in the profile directory: ${names}`,
      );
    }

    const logDir = path.join(app.dataRoot, "logs");
    const logText = (
      await Promise.all(
        (
          await readdir(logDir)
        )
          .filter((n) => n.endsWith(".log"))
          .map((n) => readFile(path.join(logDir, n), "utf8")),
      )
    ).join("\n");
    assert.doesNotMatch(
      logText,
      /Cookie store before launch .*(undecryptable=[1-9]|newest_ok=false|key_changed=yes)/,
    );
    assert.doesNotMatch(logText, /Profile re-encryption failed/);
    assert.equal(
      logText.match(
        new RegExp(`Profile re-encrypted profile=${profile.id} `, "g"),
      )?.length,
      3,
      "each quit is sealed exactly once",
    );
    await app.invoke("delete_profile", { profileId: profile.id });
  } catch (error) {
    await app.capture("failure");
    throw error;
  } finally {
    cdp?.close();
    if (app.session && browserPid && processExists(browserPid)) {
      const profile = (
        await app.invoke("list_browser_profiles").catch(() => [])
      ).find((item) => item.process_id === browserPid);
      if (profile)
        await app.invoke("kill_browser_profile", { profile }).catch(() => {});
    }
    await app.close();
  }
});

/** Width and height from a JPEG's frame header. */
function jpegSize(base64) {
  const bytes = Buffer.from(base64, "base64");
  let at = 2;
  while (at + 9 < bytes.length) {
    const marker = bytes[at + 1];
    const length = bytes.readUInt16BE(at + 2);
    if (
      marker >= 0xc0 &&
      marker <= 0xcf &&
      ![0xc4, 0xc8, 0xcc].includes(marker)
    ) {
      return {
        height: bytes.readUInt16BE(at + 5),
        width: bytes.readUInt16BE(at + 7),
      };
    }
    at += 2 + length;
  }
  return { width: 0, height: 0 };
}

/** Every file under `root` that contains one of `needles`. */
async function filesWith(root, needles) {
  const found = [];
  for (const entry of await readdir(root, { withFileTypes: true }).catch(
    () => [],
  )) {
    const file = path.join(root, entry.name);
    if (entry.isDirectory()) found.push(...(await filesWith(file, needles)));
    else if (entry.isFile()) {
      const bytes = await readFile(file).catch(() => Buffer.alloc(0));
      if (needles.some((needle) => bytes.includes(needle))) found.push(file);
    }
  }
  return found;
}

/** What a page can read about the browser it is in. */
const PAGE_VIEW = `(async () => {
  const names = (object) => {
    const all = new Set();
    for (let o = object; o; o = Object.getPrototypeOf(o)) {
      for (const name of Object.getOwnPropertyNames(o)) all.add(name);
    }
    return [...all].sort();
  };
  return JSON.stringify({
    languages: [navigator.language, navigator.languages],
    userAgent: navigator.userAgent,
    window: names(window),
    navigator: names(navigator),
    chrome: names(window.chrome ?? {}),
    runtime: typeof window.chrome?.runtime,
    locale: Intl.DateTimeFormat().resolvedOptions(),
    html: document.documentElement.outerHTML,
    resources: performance.getEntriesByType("resource").map((e) => e.name),
    headers: await fetch("/headers").then((r) => r.json()),
  });
})()`;

test("a page is translated in the browser, and only the person can tell", async () => {
  assert.ok(process.env.WAYFERN_TEST_TOKEN, "WAYFERN_TEST_TOKEN is required");
  const projectRoot = process.env.DONUT_E2E_PROJECT_ROOT;
  const models = await startModelServer(projectRoot);
  const sentence = "Der Zwetschgenkuchen steht seit gestern im Kühlschrank.";
  const site = http.createServer((request, response) => {
    if (request.url === "/headers") {
      const headers = { ...request.headers, host: "" };
      response.setHeader("content-type", "application/json");
      response.end(JSON.stringify(headers));
      return;
    }
    response.setHeader("content-type", "text/html; charset=utf-8");
    response.setHeader("cache-control", "no-store");
    response.setHeader(
      "content-security-policy",
      "default-src 'none'; connect-src 'self'; require-trusted-types-for 'script'",
    );
    response.end(
      `<!doctype html><html lang="de"><title>Rezepte</title><body><p id="one">${sentence}</p><p id="two">Die Bundesregierung hat am <a href="/more" id="link">Mittwoch</a> beschlossen, dass die Preise <b>nicht weiter steigen</b> sollen.</p></body></html>`,
    );
  });
  await new Promise((resolve) => site.listen(0, "127.0.0.1", resolve));
  const siteUrl = `http://127.0.0.1:${site.address().port}`;
  const app = appFromEnvironment("browser-translation", {
    seedVersionCache: cachedFixtureVersion(projectRoot) ?? false,
    wayfernTermsAccepted: false,
    extraEnv: {
      DONUT_E2E_TRANSLATION_BASE_URL: models.url,
      DONUT_E2E_BROWSER_HEADLESS: "1",
    },
  });
  let browserPid;
  const sockets = [];
  try {
    const prepared = await prepareWayfern(app, projectRoot);
    if (!app.session) await app.start();
    await app.invoke("accept_wayfern_terms");
    const plain = await createRealProfile(app, prepared.version, "Reader");
    const current = async (id) =>
      (await app.invoke("list_browser_profiles")).find((p) => p.id === id);
    const launch = async (id, url) => {
      const launched = await app.invoke("launch_browser_profile", {
        profile: await current(id),
        url,
      });
      browserPid = launched.process_id;
      const { port, command } = debuggingPortOf(browserPid);
      const page = await CdpClient.connect(port, {
        match: (target) => target.url.startsWith(siteUrl),
      });
      sockets.push(page);
      await page.waitFor("document.readyState === 'complete'", {
        description: "the page",
      });
      return { port, command, page };
    };
    const stop = async (id) => {
      for (const socket of sockets.splice(0)) socket.close();
      const pid = browserPid;
      await app.invoke("kill_browser_profile", { profile: await current(id) });
      await waitForProcessExit(app, pid);
      browserPid = undefined;
    };

    // Off, which is the default: no extension, no file of a model.
    assert.equal((await app.invoke("get_translation_state")).enabled, false);
    const off = await launch(plain.id, `${siteUrl}/`);
    assert.ok(!off.command.includes("--load-extension"), off.command);
    const before = JSON.parse(await off.page.evaluate(PAGE_VIEW));
    await stop(plain.id);

    // On and unused: the page reads the same browser.
    const state = await app.invoke("set_translation_settings", {
      enabled: true,
      target: null,
    });
    assert.equal(state.enabled, true);
    const on = await launch(plain.id, `${siteUrl}/`);
    assert.match(on.command, /--load-extension=\S*translation/);
    const after = JSON.parse(await on.page.evaluate(PAGE_VIEW));
    assert.deepEqual(after, before);
    assert.equal(after.runtime, "undefined");
    assert.deepEqual(
      models.requests.filter((url) => url !== "/records"),
      [],
      "nothing is downloaded before a person translates",
    );
    await stop(plain.id);

    const hidden = await app.invoke("create_browser_profile_new", {
      name: "Hidden Reader",
      browserStr: "wayfern",
      version: prepared.version,
      releaseType: "stable",
      proxyId: null,
      vpnId: null,
      wayfernConfig: {
        fingerprint: null,
        randomize_fingerprint_on_launch: false,
        geoip: false,
      },
      groupId: null,
      ephemeral: true,
      dnsBlocklist: null,
      launchHook: null,
    });
    const { port, page } = await launch(hidden.id, `${siteUrl}/`);
    // The browser makes an extension's ID from the key in its manifest.
    const { key } = JSON.parse(
      await readFile(
        path.join(
          app.dataRoot,
          "data",
          "translation",
          "extension",
          "manifest.json",
        ),
        "utf8",
      ),
    );
    const extension = createHash("sha256")
      .update(Buffer.from(key, "base64"))
      .digest("hex")
      .slice(0, 32)
      .replace(/./g, (digit) =>
        String.fromCharCode(97 + Number.parseInt(digit, 16)),
      );
    const popupUrl = `chrome-extension://${extension}/popup.html`;
    await page.command("Target.createTarget", { url: popupUrl });
    const popup = await CdpClient.connect(port, {
      match: (target) => target.url === popupUrl,
    });
    sockets.push(popup);
    await popup.waitFor("document.querySelector('#message')?.textContent", {
      description: "the popup",
    });
    // A page in a hidden tab waits until a person sees it.
    await page.command("Page.bringToFront");
    const say = (text) =>
      Object.entries({ from: "German", to: "English" }).reduce(
        (all, [name, value]) => all.replace(`{{${name}}}`, value),
        text,
      );
    // The popup of a tab reads that tab. This one stands in for the page's.
    const tabId = await popup.evaluate(
      `chrome.tabs.query({}).then((tabs) => tabs.find((tab) => tab.url?.startsWith(${scriptLiteral(siteUrl)})).id)`,
    );
    const stateOf = `chrome.storage.session.get("tab:${tabId}").then((all) => all["tab:${tabId}"]?.step)`;
    const send = (type) =>
      popup.evaluate(
        `chrome.runtime.sendMessage({ type: "${type}", tabId: ${tabId} }).catch(() => {})`,
      );
    const original = await page.evaluate("document.body.innerHTML");
    await send("translate");
    await popup.waitFor(`${stateOf}.then((step) => step === "done")`, {
      description: "a translated page",
      timeoutMs: 60_000,
    });
    const text = await page.evaluate("document.body.innerText");
    assert.match(text, /refrigerator|fridge/i);
    assert.match(text, /Wednesday/);
    assert.equal(
      await page.evaluate("document.querySelector('#link').textContent"),
      "Wednesday",
      "a link keeps its words",
    );
    const languages = (await app.invoke("get_translation_state")).languages;
    assert.deepEqual(
      languages.map(({ code }) => code),
      ["de"],
      "the worker downloaded the language",
    );

    // The page: no request, no way to the extension, and an unknown name is
    // an unknown name.
    assert.deepEqual(
      JSON.parse(
        await page.evaluate(
          `Promise.all([
            fetch("chrome-extension://${extension}/page.js").then(() => "read", () => "refused"),
            Promise.resolve(typeof window.chrome?.runtime),
            Promise.resolve(performance.getEntriesByType("resource").filter((e) => !e.name.startsWith("chrome-extension:")).length),
          ]).then(JSON.stringify)`,
        ),
      ),
      ["refused", "undefined", 0],
    );
    const { channel } = JSON.parse(
      await readFile(
        path.join(app.dataRoot, "data", "translation", "settings.json"),
        "utf8",
      ),
    );
    const guesses = ["donut", "0".repeat(48), `${channel.slice(0, 47)}g`];
    const answers = await popup.evaluate(
      `Promise.all(${JSON.stringify(guesses)}.map((name) =>
        fetch("http://" + name + ".invalid/?from=de&to=en").then((r) => r.status, () => "failed")
      ))`,
    );
    assert.equal(new Set(answers).size, 1, `one answer for all: ${answers}`);
    assert.notEqual(answers[0], 200);

    // The popup's words come from the app, in its language.
    const strings = await popup.evaluate(
      `fetch("config.json").then((r) => r.json()).then((config) => config.strings)`,
    );
    assert.equal(
      strings.done.replace("{from}", "German").replace("{to}", "English"),
      say(en.pageTranslation.done),
    );

    // Text that arrives later is translated, and the original comes back.
    await page.evaluate(
      `(() => { const p = document.createElement("p"); p.id = "late"; p.textContent = "Dieser Satz kam später dazu."; document.body.append(p); })()`,
    );
    await page.waitFor(
      `/later/i.test(document.querySelector("#late").textContent)`,
      { description: "late text" },
    );
    await page.evaluate(`document.querySelector("#late").remove()`);

    // An ephemeral profile leaves neither text on the disk, nor in a log.
    const translated = await page.evaluate(
      "document.querySelector('#one').textContent",
    );
    const marks = [sentence, translated].map((mark) => Buffer.from(mark));
    assert.deepEqual(await filesWith(app.dataRoot, marks), []);
    const workerLogs = (await readWorkerConfigs(app)).map((config) =>
      path.join(app.root, "tmp", `donut-proxy-${config.id}.log`),
    );
    assert.ok(workerLogs.length > 0);
    for (const log of workerLogs) {
      const lines = await readFile(log, "utf8");
      assert.ok(!lines.includes(channel), "the channel's name is not logged");
      assert.ok(!lines.includes(translated) && !lines.includes(sentence));
    }

    await send("restore");
    await page.waitFor(
      `document.body.innerHTML === ${JSON.stringify(original)}`,
      { description: "the original page" },
    );
    await stop(hidden.id);

    const removed = await app.invoke("remove_translation_language", {
      language: "de",
    });
    assert.deepEqual(removed.languages, []);

    // From the settings page: a download, and texts in another language.
    await app.invoke("download_translation_language", { language: "de" });
    await app.waitFor(
      async () =>
        (await app.invoke("get_translation_state")).languages.length === 1,
      { description: "the language downloaded again" },
    );
    await app.invoke("set_translation_texts", {
      language: "de",
      strings: { menu: "Übersetzen" },
    });
    const config = JSON.parse(
      await readFile(
        path.join(
          app.dataRoot,
          "data",
          "translation",
          "extension",
          "config.json",
        ),
        "utf8",
      ),
    );
    assert.equal(config.target, "de", "the target follows the app");
    assert.equal(config.strings.menu, "Übersetzen");
  } catch (error) {
    await app.capture("failure");
    throw error;
  } finally {
    for (const socket of sockets) socket.close();
    if (app.session && browserPid && processExists(browserPid)) {
      const running = (
        await app.invoke("list_browser_profiles").catch(() => [])
      ).find((item) => item.process_id === browserPid);
      if (running)
        await app
          .invoke("kill_browser_profile", { profile: running })
          .catch(() => {});
    }
    await app.close();
    await models.close();
    site.closeAllConnections();
    await new Promise((resolve) => site.close(resolve));
  }
});
