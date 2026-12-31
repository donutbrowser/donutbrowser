import assert from "node:assert/strict";
import { mkdir, rm, writeFile } from "node:fs/promises";
import path from "node:path";
import test from "node:test";
import Color from "color";
import en from "../../src/i18n/locales/en.json" with { type: "json" };
import { withApp } from "../lib/app.mjs";
import {
  extensionZipBase64,
  TEST_BROWSER_VERSION,
  TEST_IDENTITY_ID,
} from "../lib/fixtures.mjs";
import { stubCommand } from "../lib/stubs.mjs";

const slot = (name) => `[data-slot="${name}"]`;
const profileRow = (id) => `tr[data-profile-id="${id}"]`;
const inspectTrigger = (id) =>
  `${slot("profile-inspect-trigger")}[data-profile-id="${id}"]`;
const dragHandle = (id) =>
  `${slot("profile-drag-handle")}[data-profile-id="${id}"]`;
const tableScroll = `${slot("profile-workspace")} > .scroll-fade`;
const modifier =
  process.platform === "darwin" ? { meta: true } : { ctrl: true };

async function createProfile(app, name) {
  return app.invoke("create_browser_profile_new", {
    name,
    browserStr: "wayfern",
    version: TEST_BROWSER_VERSION,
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

async function waitForSelector(app, selector, present = true) {
  return app.waitFor(
    () =>
      app.execute(
        `return Boolean(document.querySelector(arguments[0])) === arguments[1];`,
        [selector, present],
      ),
    { description: `${present ? "present" : "absent"} ${selector}` },
  );
}

async function resize(app, width, height) {
  const before = await app.session.command("GET", "/window/rect");
  const viewport = await app.execute(
    "return { width: innerWidth, height: innerHeight };",
  );
  const contentWidth = width - Math.max(0, before.width - viewport.width);
  const contentHeight = height - Math.max(0, before.height - viewport.height);
  await app.session.command("POST", "/window/rect", { width, height });
  // The native resize response precedes WebKit layout and painting. A capture
  // before those complete crops the previous frame to the new window size.
  await app.waitFor(
    () =>
      app.execute(
        // A scaled display rounds the size by a pixel or two.
        "return Math.abs(innerWidth - arguments[0]) <= 2 && Math.abs(innerHeight - arguments[1]) <= 2;",
        [contentWidth, contentHeight],
      ),
    { description: `WebView resized to ${contentWidth} by ${contentHeight}` },
  );
  await app.execute(
    "return new Promise(resolve => requestAnimationFrame(() => requestAnimationFrame(() => resolve(true))));",
  );
}

async function tabForward(app) {
  // tauri-wd's /actions dispatches an untrusted Tab event without its default.
  // /element/value implements focus traversal, and honors a canceled keydown
  // before moveFocus(), including Radix's modal boundary trap.
  const active = await app.execute("return document.activeElement;");
  await app.session.sendKeys(active, "\uE004");
}

async function activateFocusedByKeyboard(app, key = "\uE006") {
  // tauri-wd 0.1.11 does not implement Enter/Space's default button click in
  // either keyboard endpoint. Exercise the handlers, then supply only the
  // uncanceled missing HTML activation. This is keyboard-path simulation;
  // pointer activation is covered separately through actual WebDriver clicks.
  await app.execute(`
    const state = { target: document.activeElement, events: [], clicks: 0 };
    state.recordKey = (event) => state.events.push(event);
    state.recordClick = (event) => { if (state.target === event.target || state.target.contains(event.target)) state.clicks++; };
    document.addEventListener("keydown", state.recordKey, true);
    document.addEventListener("keyup", state.recordKey, true);
    document.addEventListener("click", state.recordClick, true);
    window.__donutMotionKeyboard = state;
  `);
  try {
    await app.pressShortcut({ key });
    await app.execute(`
      const state = window.__donutMotionKeyboard;
      if (!state.clicks && !state.events.some((event) => event.defaultPrevented) && state.target.isConnected) state.target.click();
    `);
  } finally {
    await app.execute(`
      const state = window.__donutMotionKeyboard;
      if (!state) return;
      document.removeEventListener("keydown", state.recordKey, true);
      document.removeEventListener("keyup", state.recordKey, true);
      document.removeEventListener("click", state.recordClick, true);
      delete window.__donutMotionKeyboard;
    `);
  }
}

async function emit(app, event, payload) {
  await app.invoke("plugin:event|emit", { event, payload });
}

async function assertContained(app, selector) {
  const bounds = await app.execute(
    `
    const element = document.querySelector(arguments[0]);
    if (!element) return null;
    const rect = element.getBoundingClientRect();
    return { left: rect.left, top: rect.top, right: rect.right, bottom: rect.bottom,
      width: innerWidth, height: innerHeight };
  `,
    [selector],
  );
  assert.ok(bounds, selector);
  assert.ok(
    bounds.left >= -1 && bounds.right <= bounds.width + 1,
    JSON.stringify(bounds),
  );
  assert.ok(
    bounds.top >= -1 && bounds.bottom <= bounds.height + 1,
    JSON.stringify(bounds),
  );
}

test("the welcome shows its recording whole on a tall window and drops it on a short one", async () => {
  await withApp(
    "motion-first-run",
    async (app) => {
      await app.waitForText(en.welcome.title);
      await resize(app, 1080, 900);
      const clip = () =>
        app.execute(`
          const panel = document.querySelector('[data-slot="welcome-clip-panel"]');
          if (!panel?.offsetParent) return null;
          const rect = panel.getBoundingClientRect();
          return { id: panel.querySelector('[data-slot="feature-clip"]')?.dataset.clip, ratio: rect.width / rect.height };
        `);
      const tall = await clip();
      assert.equal(tall?.id, "welcome");
      assert.ok(Math.abs(tall.ratio - 3) < 0.05, `uncropped: ${tall.ratio}`);
      await app.capture("onboarding-intro-wide");
      for (const [width, height] of [
        [880, 500],
        [640, 400],
      ]) {
        await resize(app, width, height);
        assert.equal(await clip(), null, `no clip at ${width}x${height}`);
        await assertContained(app, '[role="dialog"]');
      }
      await app.capture("onboarding-intro-short");
      await app.clickText(en.welcome.next, { roles: ["button"] });
      await app.waitForText(en.welcome.license.title);
      await assertContained(app, '[role="dialog"]');
    },
    { onboardingCompleted: false },
  );
});

async function assertPopupReadable(app, selector) {
  await app.waitFor(
    () =>
      app.execute(
        `
        const content = document.querySelector(arguments[0]);
        if (!content || content.getBoundingClientRect().height <= 0) return false;
        for (let node = content; node instanceof Element; node = node.parentElement) {
          const style = getComputedStyle(node);
          if (Number(style.opacity) < 0.99 || style.visibility === "hidden" || style.display === "none") return false;
        }
        return true;
      `,
        [selector],
      ),
    { timeoutMs: 2000, description: `fully readable popup ${selector}` },
  );
}

test("paused CSS animations cannot retain dismissed selects or dropdowns", async () => {
  await withApp(
    "motion-popup-dismissal",
    async (app) => {
      await resize(app, 1100, 760);
      await createProfile(app, "Motion popup Alpha");
      await createProfile(app, "Motion popup Beta");
      await app.clickSelector(`[aria-label="${en.rail.network}"]`);
      await app.clickSelector('[data-slot="new-button"][data-kind="proxy"]');
      await app.waitFor(
        () =>
          app.execute(`
            const trigger = document.querySelector('#proxy-type');
            if (!trigger || trigger.matches(':disabled')) return false;
            trigger.focus();
            return document.activeElement === trigger;
          `),
        { description: "enabled proxy type select" },
      );
      await app.pressShortcut({ key: "\uE007" });
      await assertPopupReadable(app, slot("select-content"));

      // Freeze CSS only after the first menu is fully open. A closed Radix
      // Presence must not wait for animationend, which cannot arrive here.
      await app.execute(`
        const style = document.createElement("style");
        style.id = "donut-motion-paused-css";
        style.textContent = "*, *::before, *::after { animation-play-state: paused !important; }";
        document.head.append(style);
        window.__donutPausedSelect = document.querySelector('[data-slot="select-content"]');
      `);
      try {
        assert.equal(
          await app.execute(
            `return getComputedStyle(window.__donutPausedSelect).animationPlayState;`,
          ),
          "paused",
        );
        await app.clickText(en.proxies.types.socks5, { roles: ["option"] });
        await app.waitFor(
          () =>
            app.execute(
              `return !window.__donutPausedSelect.isConnected && !document.querySelector('[data-slot="select-content"]');`,
            ),
          {
            timeoutMs: 2000,
            description:
              "selected menu to unmount without a CSS animationend event",
          },
        );

        // The next popup also opens under the paused clock: both its content
        // and its pointer targets must be available at the initial frame.
        await app.clickSelector("#proxy-type");
        await assertPopupReadable(app, slot("select-content"));
        await app.capture("paused-css-proxy-type-select");
        await app.clickText(en.proxies.types.http, { roles: ["option"] });
        await waitForSelector(app, slot("select-content"), false);
        assert.equal(
          await app.execute(
            `return document.querySelector("#proxy-type")?.textContent.trim();`,
          ),
          en.proxies.types.http,
        );
        await app.pressShortcut({ key: "\uE00C" });
        await waitForSelector(app, "#proxy-type", false);
        await app.clickSelector(`[aria-label="${en.rail.profiles}"]`);

        const openSort = () =>
          app.clickTextIn("thead", en.common.labels.name, {
            roles: ["button"],
          });
        await openSort();
        await assertPopupReadable(app, slot("dropdown-menu-content"));
        await app.capture("paused-css-profile-sort");
        await app.clickText(en.profiles.sort.nameDesc, {
          roles: ["menuitem"],
        });
        await waitForSelector(app, slot("dropdown-menu-content"), false);
        await app.waitFor(
          () =>
            app.execute(
              `return document.querySelector('tr[data-profile-id]')?.textContent.includes("Motion popup Beta");`,
            ),
          { description: "pointer-selected descending profile order" },
        );
        await openSort();
        await assertPopupReadable(app, slot("dropdown-menu-content"));
        await app.clickText(en.profiles.sort.nameAsc, {
          roles: ["menuitem"],
        });
        await waitForSelector(app, slot("dropdown-menu-content"), false);

        await app.clickSelector(`[aria-label="${en.rail.more.label}"]`);
        await assertPopupReadable(app, '[role="menu"]');
        await app.clickText(en.rail.more.about, {
          exact: false,
          roles: ["menuitem"],
        });
        await waitForSelector(app, '[role="menu"]', false);
        await assertPopupReadable(app, slot("about-diagnostics"));
        await app.capture("paused-css-about");
      } finally {
        await app.execute(`
          document.getElementById("donut-motion-paused-css")?.remove();
          delete window.__donutPausedSelect;
        `);
      }
    },
    { seedDownloadedBrowser: true },
  );
});

async function clickVisible(app, selector) {
  // tauri-wd's element click always scrollIntoView(center), including a raw
  // session.click. Pointer actions preserve the position of an in-view row.
  const point = await pointIn(app, selector);
  try {
    await pointerActions(app, [
      { type: "pointerMove", x: point.x, y: point.y, origin: "viewport" },
      { type: "pointerDown", button: 0 },
      { type: "pointerUp", button: 0 },
    ]);
  } finally {
    await app.session.command("DELETE", "/actions");
  }
}

async function visibleProfileIds(app, count = 3) {
  return app.waitFor(
    () =>
      app.execute(
        `
    const scroller = document.querySelector(arguments[0]);
    if (!scroller) return null;
    const bounds = scroller.getBoundingClientRect();
    const rows = [...scroller.querySelectorAll('tr[data-profile-id]')].filter((row) => {
      const rect = row.getBoundingClientRect();
      return rect.top > bounds.top + 45 && rect.bottom < bounds.bottom - 110;
    });
    return rows.length >= arguments[1] ? rows.slice(0, arguments[1]).map((row) => row.dataset.profileId) : null;
  `,
        [tableScroll, count],
      ),
    { description: `${count} fully visible profile rows` },
  );
}

async function toggleProfile(app, id) {
  const selector = `${profileRow(id)} [role="checkbox"], ${profileRow(id)} [aria-label="${en.common.aria.selectProfile}"]`;
  await clickVisible(app, selector);
}

async function pointIn(app, selector) {
  const point = await app.execute(
    `
    const node = document.querySelector(arguments[0]);
    if (!node) return null;
    const rect = node.getBoundingClientRect();
    const x = Math.round(rect.left + rect.width / 2);
    const y = Math.round(rect.top + rect.height / 2);
    const hit = document.elementFromPoint(x, y);
    return hit && (hit === node || node.contains(hit)) ? { x, y, left: rect.left, top: rect.top } : null;
  `,
    [selector],
  );
  assert.ok(point, `pointer-interactable ${selector}`);
  return point;
}

async function pointerActions(app, actions) {
  await app.session.command("POST", "/actions", {
    actions: [
      {
        type: "pointer",
        id: "motion-profile-pointer",
        parameters: { pointerType: "mouse" },
        actions,
      },
    ],
  });
}

async function beginDrag(app, id) {
  const start = await pointIn(app, dragHandle(id));
  await pointerActions(app, [
    { type: "pointerMove", x: start.x, y: start.y, origin: "viewport" },
    { type: "pointerDown", button: 0 },
    { type: "pause", duration: 50 },
    {
      type: "pointerMove",
      x: start.x + 16,
      y: start.y + 10,
      duration: 100,
      origin: "viewport",
    },
  ]);
  await waitForSelector(
    app,
    `${slot("profile-drag-preview")}[data-phase="dragging"]`,
  );
  // The preview takes the last pointer move on its next frame; a busy
  // machine can be a frame or two behind.
  const readPreview = () =>
    app.execute(`
    const rect = document.querySelector('[data-slot="profile-drag-preview"]').getBoundingClientRect();
    return { left: rect.left, top: rect.top };
  `);
  let preview = await readPreview();
  const deadline = Date.now() + 2_000;
  while (
    Date.now() < deadline &&
    (Math.abs(preview.left - start.left - 16) > 3 ||
      Math.abs(preview.top - start.top - 10) > 3)
  ) {
    await new Promise((resolve) => setTimeout(resolve, 50));
    preview = await readPreview();
  }
  assert.ok(
    Math.abs(preview.left - start.left - 16) <= 3,
    "drag preserves the horizontal grab offset",
  );
  assert.ok(
    Math.abs(preview.top - start.top - 10) <= 3,
    "drag preserves the vertical grab offset",
  );
}

async function groupAssignments(app) {
  const profiles = await app.invoke("list_browser_profiles");
  return Object.fromEntries(
    profiles.map((profile) => [profile.id, profile.group_id ?? null]),
  );
}

async function installSynchronizerFixture(app) {
  // This test supplies a paid user's UI state without changing authentication,
  // entitlement checks, or synchronizer state in the backend. The only
  // operation being simulated is the readiness promise of start_sync_session.
  // Tauri defines invoke/ipc/postMessage as non-writable. Like the native folder
  // picker fixture in ui.test.mjs, this wraps only their IPC fetch transport.
  await app.execute(`
    const fixture = { originalFetch: window.fetch, requests: [], pending: [] };
    window.__donutMotionSynchronizer = fixture;
    const response = (value, ok = true) => new Response(JSON.stringify(value), {
      status: 200, headers: { "content-type": "application/json", "Tauri-Response": ok ? "ok" : "error" }
    });
    window.fetch = function (input, init) {
      let command = "";
      try {
        const url = new URL(typeof input === "string" ? input : input.url);
        if ((url.protocol === "ipc:" && url.hostname === "localhost") ||
          (["http:", "https:"].includes(url.protocol) && url.hostname === "ipc.localhost")) {
          command = decodeURIComponent(url.pathname.split("/").pop() || "");
        }
      } catch {}
      if (command === "cloud_get_user") return Promise.resolve(response({
        logged_in_at: "2026-09-01T00:00:00Z",
        user: {
          id: "motion-ui-fixture", email: "motion@example.test", plan: "pro",
          planPeriod: "monthly", subscriptionStatus: "active", profileLimit: 50,
          cloudProfilesUsed: 0, proxyBandwidthLimitMb: 0, proxyBandwidthUsedMb: 0,
          proxyBandwidthExtraMb: 0, isPrimaryDevice: true
        }
      }));
      if (command === "start_sync_session") {
        fixture.requests.push(JSON.parse(init.body));
        return new Promise((resolve) => fixture.pending.push({
          resolve: (value) => resolve(response(value)),
          // Reject at the Tauri response layer. Rejecting fetch itself would
          // trigger its native-transport fallback and launch real browsers.
          reject: (error) => resolve(response(error, false))
        }));
      }
      return fixture.originalFetch.apply(window, arguments);
    };
  `);
  assert.equal(
    (await app.invoke("cloud_get_user")).user?.id,
    "motion-ui-fixture",
    "scoped IPC fixture is active before opening paid UI",
  );
  await emit(app, "cloud-auth-changed", null);
}

async function restoreSynchronizerFixture(app) {
  await app.execute(`
    const fixture = window.__donutMotionSynchronizer;
    if (!fixture) return;
    window.fetch = fixture.originalFetch;
    for (const pending of fixture.pending) pending.reject("Motion fixture disposed");
    delete window.__donutMotionSynchronizer;
  `);
  await emit(app, "cloud-auth-expired", null);
}

test("synchronizer rehearsal targets selected profiles and waits for actual command readiness", async () => {
  await withApp(
    "motion-synchronizer",
    async (app) => {
      await resize(app, 1080, 900);
      const leader = await createProfile(app, "Motion rehearsal leader");
      const first = await createProfile(app, "Motion rehearsal follower one");
      const second = await createProfile(
        app,
        "Motion rehearsal follower with a longer profile name",
      );
      await installSynchronizerFixture(app);
      const session = {
        id: "motion-ui-rehearsal-session",
        leader_profile_id: leader.id,
        leader_profile_name: leader.name,
        followers: [
          {
            profile_id: first.id,
            profile_name: first.name,
            failed_at_url: null,
          },
        ],
      };
      try {
        await app.clickSelector(inspectTrigger(leader.id));
        await app.clickSelector(
          `${slot("profile-info-section")}[data-section="launch"]`,
        );
        await app.waitFor(
          () =>
            app.execute(
              `return document.querySelector('[data-slot="profile-start-synchronizer"]')?.disabled === false;`,
            ),
          {
            description:
              "paid fixture can open the real synchronizer selection interface",
          },
        );
        await app.clickSelector(slot("profile-start-synchronizer"));
        await waitForSelector(app, slot("synchronizer-follower-dialog"));
        const option = (id) =>
          `${slot("synchronizer-follower-option")}[data-profile-id="${id}"]`;
        const checkbox = (id) => `${option(id)} [role="checkbox"]`;
        const checked = (id, value) =>
          app.waitFor(
            () =>
              app.execute(
                `return document.querySelector(arguments[0])?.getAttribute("aria-checked") === arguments[1];`,
                [checkbox(id), String(value)],
              ),
            {
              description: `${id} checkbox becomes ${value}`,
            },
          );
        await app.clickSelector(`${option(first.id)} > span`);
        await checked(first.id, true);
        await app.clickSelector(checkbox(first.id));
        await checked(first.id, false);
        await app.execute(`document.querySelector(arguments[0]).focus();`, [
          checkbox(first.id),
        ]);
        await activateFocusedByKeyboard(app, "\uE00D");
        await checked(first.id, true);
        await app.clickSelector(`${option(second.id)} > span`);
        await checked(second.id, true);
        await app.clickSelector(slot("synchronizer-preview-send"));
        const received = () =>
          app.execute(
            `return [...document.querySelectorAll('[data-slot="synchronizer-preview-follower"][data-received="true"]')].map((node) => node.dataset.profileId).sort();`,
          );
        await app.waitFor(
          async () =>
            JSON.stringify(await received()) ===
            JSON.stringify([first.id, second.id].sort()),
          {
            description:
              "example click reaches exactly the two selected real profile names",
          },
        );
        assert.equal(
          await app.execute(
            `return window.__donutMotionSynchronizer.requests.length;`,
          ),
          0,
          "rehearsal never starts browsers",
        );
        await app.capture("synchronizer-rehearsal-wide");
        await app.clickSelector(checkbox(second.id));
        await checked(second.id, false);
        assert.deepEqual(
          await received(),
          [],
          "changing selection resets the previous rehearsal result",
        );
        await app.execute(
          `document.querySelector('[data-slot="synchronizer-preview-send"]').focus();`,
        );
        await activateFocusedByKeyboard(app);
        await app.waitFor(
          async () =>
            JSON.stringify(await received()) === JSON.stringify([first.id]),
          {
            description:
              "keyboard rehearsal acknowledges only the selected follower",
          },
        );
        assert.equal(
          await app.execute(
            `return document.querySelectorAll('[data-slot="synchronizer-rehearsal"] path[stroke-width="2.5"]').length;`,
          ),
          0,
          "keyboard preview is static",
        );
        await resize(app, 640, 700);
        await assertContained(app, '[role="dialog"]');
        await app.capture("synchronizer-rehearsal-narrow");

        await app.clickSelector(slot("synchronizer-start"));
        await waitForSelector(app, slot("synchronizer-starting"));
        assert.deepEqual(
          await app.execute(
            `return window.__donutMotionSynchronizer.requests;`,
          ),
          [
            {
              leaderProfileId: leader.id,
              followerProfileIds: [first.id],
            },
          ],
        );
        await emit(app, "sync-session-changed", session);
        await waitForSelector(app, slot("synchronizer-starting"));
        assert.equal(
          await app.execute(
            `return document.querySelector('[data-slot="synchronizer-start"]')?.disabled;`,
          ),
          true,
        );
        await assert.rejects(
          app.session.click(
            await app.session.findCss(slot("synchronizer-start")),
          ),
          /element does not receive pointer events/,
        );
        await app.pressShortcut({ key: "Escape" });
        assert.equal(
          await app.execute(
            `return window.__donutMotionSynchronizer.requests.length;`,
          ),
          1,
          "pending startup cannot be duplicated",
        );
        await waitForSelector(app, slot("synchronizer-follower-dialog"));
        await app.capture("synchronizer-awaiting-readiness");
        await app.execute(
          `window.__donutMotionSynchronizer.pending.shift().reject(JSON.stringify({ code: "PROFILE_RUNNING" }));`,
        );
        await waitForSelector(app, slot("synchronizer-start-error"));
        await checked(first.id, true);
        await checked(second.id, false);
        assert.equal(
          await app.execute(
            `return document.querySelector('[data-slot="synchronizer-start"]')?.disabled;`,
          ),
          false,
          "failed startup can be retried",
        );
        await app.capture("synchronizer-retry");
        await emit(app, "sync-session-ended", session.id);
        await app.clickSelector(slot("synchronizer-start"));
        await waitForSelector(app, slot("synchronizer-starting"));
        assert.equal(
          await app.execute(
            `return window.__donutMotionSynchronizer.requests.length;`,
          ),
          2,
        );
        await app.execute(
          `window.__donutMotionSynchronizer.pending.shift().resolve(arguments[0]);`,
          [session],
        );
        await waitForSelector(app, slot("synchronizer-follower-dialog"), false);
        assert.deepEqual(
          await app.invoke("get_sync_sessions"),
          [],
          "the readiness fixture never creates a backend session",
        );
        const profiles = await app.invoke("list_browser_profiles");
        assert.ok(
          profiles.every((profile) => profile.process_id == null),
          "rehearsal and simulated readiness launch no browser processes",
        );
      } finally {
        await emit(app, "sync-session-ended", session.id);
        await restoreSynchronizerFixture(app);
      }
    },
    { seedDownloadedBrowser: true },
  );
});

async function freezeAnimations(app) {
  // Motion captures requestAnimationFrame at module initialization, so replacing
  // the global afterward does not stall its engine. Its JS batcher reads
  // performance.now on every batch; native animations need a separate pause.
  await app.execute(`
    const state = {
      now: performance.now(),
      nowDescriptor: Object.getOwnPropertyDescriptor(performance, "now"),
      animateDescriptor: Object.getOwnPropertyDescriptor(Element.prototype, "animate"),
      animations: []
    };
    window.__donutFrozenMotion = state;
    Object.defineProperty(performance, "now", { configurable: true, value: () => state.now });
    if (state.animateDescriptor?.value) {
      Object.defineProperty(Element.prototype, "animate", {
        ...state.animateDescriptor,
        value: function (...args) {
          const animation = state.animateDescriptor.value.apply(this, args);
          const play = animation.play;
          const pause = animation.pause;
          state.animations.push({ animation, play, playDescriptor: Object.getOwnPropertyDescriptor(animation, "play") });
          // NativeAnimation may explicitly play after construction. Keep that
          // path paused too, so its first keyframe remains the rendered frame.
          Object.defineProperty(animation, "play", {
            configurable: true,
            value: function () { play.call(this); pause.call(this); this.currentTime = 0; }
          });
          pause.call(animation);
          animation.currentTime = 0;
          return animation;
        }
      });
    }
  `);
}

async function resumeAnimations(app) {
  await app.execute(`
    const state = window.__donutFrozenMotion;
    if (!state) return;
    if (state.nowDescriptor) Object.defineProperty(performance, "now", state.nowDescriptor);
    else delete performance.now;
    if (state.animateDescriptor) Object.defineProperty(Element.prototype, "animate", state.animateDescriptor);
    for (const { animation, play, playDescriptor } of state.animations) {
      if (playDescriptor) Object.defineProperty(animation, "play", playDescriptor);
      else delete animation.play;
      if (animation.playState === "paused") play.call(animation);
    }
    delete window.__donutFrozenMotion;
  `);
}

test("the offer to sort profiles waits until it gets in nobody's way", async () => {
  await withApp("motion-group-offer", async (app) => {
    await resize(app, 1280, 860);
    const ids = [];
    for (let index = 1; index <= 8; index += 1) {
      ids.push((await createProfile(app, `Harbor ${index}`)).id);
    }
    await stubCommand(app, "suggest_groups", [
      {
        group_id: null,
        name: { kind: "text", value: "Harbor" },
        reason: { kind: "names_start", value: "Harbor" },
        profile_ids: ids.slice(0, 6),
      },
    ]);
    const line = slot("group-suggestions");
    const isOpen = () =>
      app.execute(
        `return document.querySelector(arguments[0])?.dataset.open === "true";`,
        [line],
      );
    const asked = () =>
      app.execute(
        `return window.__donutStubbedCalls.some((call) => call.command === "suggest_groups");`,
      );
    const top = () =>
      app.execute(
        `return document.querySelector(arguments[0]).getBoundingClientRect().top;`,
        [slot("profile-workspace")],
      );
    const moveTo = (x, y) =>
      pointerActions(app, [{ type: "pointerMove", x, y, origin: "viewport" }]);
    const over = await app.execute(
      `
      const box = document.querySelector(arguments[0]).getBoundingClientRect();
      return { x: Math.round(box.left + box.width / 2), y: Math.round(box.top + 60) };
    `,
      [slot("profile-workspace")],
    );
    await moveTo(over.x, over.y);
    await app.waitFor(asked, { description: "the suggestions are asked for" });
    const before = await top();
    // The answer is there, and the pointer is over the profiles.
    await new Promise((resolve) => setTimeout(resolve, 2500));
    assert.equal(await isOpen(), false);
    assert.equal(await top(), before);

    await moveTo(over.x, 6);
    await app.waitFor(isOpen, { description: "the line comes" });
    assert.ok((await top()) > before);

    // A group that goes takes two of its profiles out of the line, which would
    // change it: not while one is selected.
    const text = () =>
      app.execute(`return document.querySelector(arguments[0]).innerText;`, [
        line,
      ]);
    const said = await text();
    const row = '[data-slot="profile-workspace"] [role="checkbox"]';
    await app.execute(
      `[...document.querySelectorAll(arguments[0])].at(-1).click();`,
      [row],
    );
    await app.waitFor(
      () =>
        app.execute(
          `return Boolean(document.querySelector('[data-slot="profile-workspace"] [aria-checked="true"]'));`,
        ),
      { description: "a selected profile" },
    );
    await app.invoke("delete_profile", { profileId: ids[0] });
    await new Promise((resolve) => setTimeout(resolve, 4500));
    assert.equal(await text(), said);
    await app.execute(
      `for (const one of document.querySelectorAll('[data-slot="profile-workspace"] [role="checkbox"][aria-checked="true"]')) one.click();`,
    );
    await app.waitFor(async () => (await text()) !== said, {
      description: "the line tells the new number",
    });
  });
});

test("profile inspector, group gestures, and remote handoff preserve context", async () => {
  await withApp(
    "motion-workspace",
    async (app) => {
      await resize(app, 1480, 900);
      // Profiles with such names get the offer to sort them into groups. Its line
      // comes in when the page is quiet, and moves the rows under the pointer.
      await stubCommand(app, "suggest_groups", []);

      const group = await app.invoke("create_profile_group", {
        name: "Motion research group",
      });
      const proxy = await app.invoke("create_stored_proxy", {
        name: "Motion inspector proxy",
        proxySettings: {
          proxy_type: "http",
          host: "127.0.0.1",
          port: 9,
          username: null,
          password: null,
        },
      });
      for (let index = 0; index < 36; index += 1) {
        await createProfile(
          app,
          `Motion profile ${String(index + 1).padStart(2, "0")}`,
        );
      }
      await app.waitFor(
        async () => (await app.invoke("list_browser_profiles")).length === 36,
        { description: "all motion fixture profiles" },
      );
      await waitForSelector(app, slot("profile-inspect-trigger"));
      await app.execute(
        `document.querySelector(arguments[0]).scrollTop = 250;`,
        [tableScroll],
      );
      const [first, second] = await visibleProfileIds(app, 2);
      await toggleProfile(app, first);
      const scrollBefore = await app.execute(
        `return document.querySelector(arguments[0]).scrollTop;`,
        [tableScroll],
      );
      assert.ok(scrollBefore > 0);
      try {
        await freezeAnimations(app);
        await clickVisible(app, inspectTrigger(first));
        await waitForSelector(
          app,
          `${slot("profile-inspector")}[data-profile-id="${first}"]`,
        );
        assert.equal(
          await app.execute(`
          const content = document.querySelector('[data-slot="profile-info-content"]');
          const control = document.querySelector('[data-slot="profile-info-section"][data-section="network"]');
          return [content, control].every((element) => {
            if (!element || element.getBoundingClientRect().height <= 0) return false;
            for (let node = element; node instanceof Element; node = node.parentElement) {
              const style = getComputedStyle(node);
              if (Number(style.opacity) === 0 || style.visibility === "hidden" || style.display === "none") return false;
            }
            return true;
          });
        `),
          true,
          "inspector text and controls remain visible with the animation clock frozen at its initial frame",
        );
        assert.equal(
          await app.execute(
            `return performance.now() === window.__donutFrozenMotion.now && window.__donutFrozenMotion.animations.every(({ animation }) => animation.playState !== "running" && (animation.currentTime === null || animation.currentTime === 0));`,
          ),
          true,
          "both JavaScript and newly created native animations remain frozen",
        );
        await app.capture("profile-inspector-animation-frozen");
      } finally {
        await resumeAnimations(app);
      }
      assert.equal(
        await app.execute(
          `return document.querySelector('[data-slot="dialog-overlay"]') === null;`,
        ),
        true,
        "wide inspector is nonmodal",
      );
      await app.clickSelector(
        `${slot("profile-info-section")}[data-section="network"]`,
      );
      await clickVisible(app, inspectTrigger(second));
      await waitForSelector(
        app,
        `${slot("profile-info-content")}[data-profile-id="${second}"][data-section="network"]`,
      );
      assert.equal(
        await app.execute(
          `return document.querySelector(arguments[0]).scrollTop;`,
          [tableScroll],
        ),
        scrollBefore,
        "profile switching preserves table scroll",
      );
      assert.equal(
        await app.execute(
          `return document.querySelector(arguments[0])?.getAttribute("data-state");`,
          [profileRow(first)],
        ),
        "selected",
        "profile switching preserves selection",
      );
      await app.capture("profile-inspector-wide");
      await app.pressShortcut({ key: "Escape" });
      await waitForSelector(app, slot("profile-inspector"), false);
      assert.equal(
        await app.execute(`return document.activeElement?.dataset.profileId;`),
        second,
        "Escape restores the last inspection trigger",
      );

      await activateFocusedByKeyboard(app);
      await waitForSelector(app, slot("profile-inspector"));
      await app.clickSelector(
        `${slot("profile-info-section")}[data-section="network"]`,
      );
      await app.clickSelector(
        `${slot("profile-info-content")}[data-section="network"] [role="combobox"]`,
      );
      await app.waitFor(
        () =>
          app.execute(`
          const popup = document.querySelector('[data-slot="select-content"]');
          return popup?.contains(document.activeElement) && !popup.closest('[aria-hidden="true"]');
        `),
        {
          description: "focused, accessibility-visible inspector proxy picker",
        },
      );
      // Radix Select intentionally closes on window.resize. Its ownership
      // cleanup must restore the inspector's accessibility exposure.
      await resize(app, 720, 600);
      await waitForSelector(app, slot("profile-inspector"), false);
      await waitForSelector(app, slot("select-content"), false);
      const inspectorAccessible = () =>
        app.execute(`
        const content = document.querySelector('[data-slot="profile-info-content"]');
        return content && !content.closest('[aria-hidden="true"]');
      `);
      await app.waitFor(inspectorAccessible, {
        description: "inspector is accessible after Select closes on resize",
      });
      await app.clickSelector(
        `${slot("profile-info-content")}[data-section="network"] [role="combobox"]`,
      );
      await app.clickText(proxy.name, { roles: ["option"] });
      await waitForSelector(app, slot("select-content"), false);
      await app.waitFor(
        async () =>
          (await app.invoke("list_browser_profiles")).find(
            (profile) => profile.id === second,
          )?.proxy_id === proxy.id,
        { description: "real pointer selection persists the proxy assignment" },
      );
      // The proxy is an inert local fixture. Selecting it neither starts a
      // browser nor claims the endpoint is reachable.
      await resize(app, 1480, 900);
      await waitForSelector(app, slot("profile-inspector"));
      await app.clickSelector(
        `${slot("profile-info-section")}[data-section="overview"]`,
      );
      const colorTrigger = `[aria-label="${en.profileInfo.fields.windowColor}"]`;
      await app.clickSelector(colorTrigger);
      await assertPopupReadable(app, slot("popover-content"));
      await app.clickSelector(`${slot("popover-content")} input`);
      const colorBefore = await app.execute(`
        const popup = document.querySelector('[data-slot="popover-content"]');
        window.__donutMotionOwnedPopup = { popup, focused: document.activeElement };
        return popup.querySelector('input').value;
      `);
      assert.equal(
        await app.execute(
          `return document.querySelector(arguments[0]).getAttribute('aria-controls') === window.__donutMotionOwnedPopup.popup.id;`,
          [colorTrigger],
        ),
        true,
        "the color trigger identifies its actual owned portal",
      );
      try {
        await resize(app, 720, 600);
        await waitForSelector(app, slot("profile-inspector"), false);
        await assertPopupReadable(app, slot("popover-content"));
        assert.deepEqual(
          await app.execute(`
          const popup = document.querySelector('[data-slot="popover-content"]');
          return {
            samePopup: popup === window.__donutMotionOwnedPopup.popup,
            sameFocus: document.activeElement === window.__donutMotionOwnedPopup.focused,
            focusInside: popup?.contains(document.activeElement),
            accessible: Boolean(popup && !popup.closest('[aria-hidden="true"]'))
          };
        `),
          {
            samePopup: true,
            sameFocus: true,
            focusInside: true,
            accessible: true,
          },
          "wide-to-narrow resize preserves the owned portal, focus, and accessibility exposure",
        );
        await app.capture("profile-inspector-owned-popup-narrow");
        const colorPoint = await pointIn(
          app,
          `${slot("popover-content")} .h-32`,
        );
        try {
          await pointerActions(app, [
            {
              type: "pointerMove",
              x: colorPoint.x,
              y: colorPoint.y,
              origin: "viewport",
            },
            { type: "pointerDown", button: 0 },
            {
              type: "pointerMove",
              x: colorPoint.x + 20,
              y: colorPoint.y + 10,
              duration: 120,
              origin: "viewport",
            },
            { type: "pointerUp", button: 0 },
          ]);
        } finally {
          await app.session.command("DELETE", "/actions");
        }
        await app.waitFor(
          () =>
            app.execute(
              `return document.querySelector('[data-slot="popover-content"] input').value !== arguments[0];`,
              [colorBefore],
            ),
          {
            description:
              "resized color popup responds to real pointer selection",
          },
        );
        // The picker renders its HSL input separately from its effect-driven
        // onColorChange, and each step of the drag reaches the swatch a few
        // renders later, so the first new swatch color is not yet the final
        // selection.
        await app.waitFor(
          () =>
            app.execute(
              `
              const color = getComputedStyle(document.querySelector(arguments[0])).backgroundColor;
              const before = document.createElement('span').style;
              before.backgroundColor = arguments[1];
              return color !== before.backgroundColor;
            `,
              [colorTrigger, colorBefore],
            ),
          {
            description: "selected color reaches the controlled profile swatch",
          },
        );
        await app.clickSelector(colorTrigger);
        await waitForSelector(app, slot("popover-content"), false);
        // With the picker gone, the swatch shows the color committed on close.
        const chosenColor = Color(
          await app.execute(
            "return getComputedStyle(document.querySelector(arguments[0])).backgroundColor;",
            [colorTrigger],
          ),
        ).hex();
        assert.notEqual(
          chosenColor.toLowerCase(),
          Color(colorBefore).hex().toLowerCase(),
          "the swatch keeps the selected color after the popup closes",
        );
        await app.waitFor(
          async () =>
            (await app.invoke("list_browser_profiles"))
              .find((profile) => profile.id === second)
              ?.window_color?.toLowerCase() === chosenColor.toLowerCase(),
          {
            description:
              "closing the color popup persists its real selected color",
          },
        );
        await app.waitFor(inspectorAccessible, {
          description:
            "inspector remains accessible after its owned popup closes",
        });
      } finally {
        await app.execute(`delete window.__donutMotionOwnedPopup;`);
      }
      await resize(app, 1480, 900);
      await waitForSelector(app, slot("profile-inspector"));
      await app.clickSelector(
        `${slot("profile-info-section")}[data-section="launch"]`,
      );
      const draft = "https://example.com/inspector-draft";
      await app.fillSelector(slot("profile-launch-hook-input"), draft);
      await app.execute(
        `window.__donutMotionDraftInput = document.querySelector('[data-slot="profile-launch-hook-input"]');`,
      );
      await resize(app, 720, 600);
      await waitForSelector(app, slot("profile-inspector"), false);
      await waitForSelector(
        app,
        `${slot("profile-info-content")}[data-profile-id="${second}"][data-section="launch"]`,
      );
      assert.deepEqual(
        await app.execute(`
        const input = document.querySelector('[data-slot="profile-launch-hook-input"]');
        return { value: input?.value, sameNode: input === window.__donutMotionDraftInput };
      `),
        { value: draft, sameNode: true },
        "wide-to-narrow transition preserves the actual unsaved editor",
      );
      await assertContained(app, '[role="dialog"]');
      await app.capture("profile-inspector-narrow");
      assert.equal(
        await app.execute(
          `return document.activeElement === document.querySelector('[data-slot="profile-launch-hook-input"]');`,
        ),
        true,
        "resizing keeps focus in the unsaved editor",
      );
      for (let index = 0; index < 14; index += 1) {
        await tabForward(app);
        assert.equal(
          await app.execute(
            `return document.querySelector('[role="dialog"]')?.contains(document.activeElement);`,
          ),
          true,
          "compact inspector traps keyboard focus inside the modal",
        );
      }
      await resize(app, 1480, 900);
      await waitForSelector(app, slot("profile-inspector"));
      assert.deepEqual(
        await app.execute(`
        const input = document.querySelector('[data-slot="profile-launch-hook-input"]');
        return { value: input?.value, sameNode: input === window.__donutMotionDraftInput };
      `),
        { value: draft, sameNode: true },
        "narrow-to-wide transition also preserves the unsaved editor",
      );
      await app.execute(`delete window.__donutMotionDraftInput;`);
      await resize(app, 720, 600);
      await waitForSelector(app, slot("profile-inspector"), false);
      await app.pressShortcut({ key: "Escape" });
      // The unsaved launch hook asks before the panel closes.
      await waitForSelector(app, slot("leave-prompt-discard"));
      await app.clickSelector(slot("leave-prompt-discard"));
      await waitForSelector(app, slot("profile-info-content"), false);
      await app.pressShortcut({ key: "k", ...modifier });
      await waitForSelector(app, "[cmdk-input]");
      await app.session.sendKeys(
        await app.session.findCss("[cmdk-input]"),
        en.rail.settings,
      );
      assert.equal(await app.visibleTextIncludes(en.rail.settings), true);
      await app.pressShortcut({ key: "Escape" });
      await waitForSelector(app, "[cmdk-input]", false);

      await resize(app, 1480, 900);
      await app.execute(`document.querySelector(arguments[0]).scrollTop = 0;`, [
        tableScroll,
      ]);
      // Clear any earlier selection through the actual table checkbox.
      const selected = await app.execute(
        `return [...document.querySelectorAll('tr[data-state="selected"]')].map((row) => row.dataset.profileId);`,
      );
      if (selected.includes(first)) await toggleProfile(app, first);
      else {
        // The selected profile may be virtualized outside the top of the table.
        await app.clickSelector(`[aria-label="${en.common.aria.selectAll}"]`);
        await app.clickSelector(`[aria-label="${en.common.aria.selectAll}"]`);
      }
      const [moveFirst, moveSecond, cancelId] = await visibleProfileIds(app);
      await toggleProfile(app, moveFirst);
      await toggleProfile(app, moveSecond);
      try {
        await beginDrag(app, moveFirst);
        const groupTab = `[data-profile-group-drop="${group.id}"]`;
        // The "No group" target opens beside the tabs, and they glide aside.
        await app.waitFor(
          () =>
            app.execute(
              `return getComputedStyle(document.querySelector(arguments[0])).transform === "none";`,
              [groupTab],
            ),
          { description: "the group tab at rest" },
        );
        const target = await pointIn(app, groupTab);
        await pointerActions(app, [
          {
            type: "pointerMove",
            x: target.x,
            y: target.y,
            duration: 180,
            origin: "viewport",
          },
        ]);
        await waitForSelector(app, `${groupTab}[data-drop-state="target"]`);
        await app.capture("profile-group-drag");
        await pointerActions(app, [{ type: "pointerUp", button: 0 }]);
        await app.waitFor(
          async () => {
            const assignments = await groupAssignments(app);
            return (
              assignments[moveFirst] === group.id &&
              assignments[moveSecond] === group.id
            );
          },
          {
            description:
              "both selected profiles persisted into the drop target group",
          },
        );
      } finally {
        await app.session.command("DELETE", "/actions");
      }
      await waitForSelector(app, slot("profile-drag-preview"), false);

      const beforeCancel = await groupAssignments(app);
      try {
        await beginDrag(app, cancelId);
        await app.pressShortcut({ key: "Escape" });
      } finally {
        await app.session.command("DELETE", "/actions");
      }
      await waitForSelector(app, slot("profile-drag-preview"), false);
      assert.deepEqual(
        await groupAssignments(app),
        beforeCancel,
        "Escape never writes a group assignment",
      );
      await app.execute(`document.querySelector(arguments[0]).focus();`, [
        dragHandle(cancelId),
      ]);
      await activateFocusedByKeyboard(app);
      await app.waitForText(en.groupAssignment.title);
      await app.pressShortcut({ key: "Escape" });
      await waitForSelector(app, '[role="dialog"]', false);

      await clickVisible(app, inspectTrigger(cancelId));
      await app.clickSelector(
        `${slot("profile-info-section")}[data-section="overview"]`,
      );
      const handoff = `${slot("profile-handoff-detail")}[data-profile-id="${cancelId}"]`;
      // These are frontend event-contract checks. No remote browser or real
      // sync transfer is started, and no networking success is inferred.
      await emit(app, "remote-handoff-changed", { [cancelId]: "running" });
      await waitForSelector(app, `${handoff}[data-handoff-state="running"]`);
      await emit(app, "remote-handoff-changed", {});
      await waitForSelector(app, handoff, false);
      await emit(app, "remote-handoff-changed", { [cancelId]: "pending_sync" });
      await waitForSelector(
        app,
        `${handoff}[data-handoff-state="pending_sync"]`,
      );
      await emit(app, "profile-sync-status", {
        profile_id: cancelId,
        status: "error",
        error: "Motion fixture sync failure",
      });
      await app.waitFor(
        () =>
          app.execute(
            `return document.querySelector(arguments[0])?.textContent.includes(arguments[1]);`,
            [handoff, en.profileMotion.handoffError],
          ),
        {
          description:
            "failed return keeps its pending state and explains the error",
        },
      );
      await waitForSelector(
        app,
        `${handoff}[data-handoff-state="pending_sync"]`,
      );
      await app.capture("profile-handoff-retry");
      await emit(app, "profile-sync-status", {
        profile_id: cancelId,
        status: "synced",
      });
      await waitForSelector(
        app,
        `${handoff}[data-handoff-state="pending_sync"]`,
      );
      await emit(app, "remote-handoff-changed", {});
      await waitForSelector(app, `${handoff}[data-handoff-state="returned"]`);
      await app.capture("profile-handoff-returned");
      await app.clickTextIn(handoff, en.common.buttons.close, {
        roles: ["button"],
      });
      await waitForSelector(app, handoff, false);
    },
    { seedDownloadedBrowser: true },
  );
});

test("settings save a RAM-only edit at once and keep the search", async () => {
  await withApp("motion-settings-feedback", async (app) => {
    await resize(app, 1000, 720);
    await app.clickSelector(`[aria-label="${en.rail.settings}"]`);
    await waitForSelector(app, slot("settings-search"));
    await app.fillSelector(slot("settings-search"), "decrypted");
    assert.deepEqual(
      await app.execute(
        `return [...document.querySelectorAll('[data-settings-section]')].filter(node => !node.hidden).map(node => node.dataset.settingsSection);`,
      ),
      ["advanced"],
    );
    const initial = await app.invoke("get_app_settings");
    await app.clickSelector("#keep-decrypted-profiles-in-ram");
    await app.waitFor(
      async () =>
        (await app.invoke("get_app_settings"))
          .keep_decrypted_profiles_in_ram !==
        Boolean(initial.keep_decrypted_profiles_in_ram),
      { description: "RAM preference saved without a save button" },
    );
    assert.equal(
      await app.execute(`return document.querySelector(arguments[0]).value;`, [
        slot("settings-search"),
      ]),
      "decrypted",
    );
    assert.equal(
      await app.visibleTextIncludes(en.appFeedback.saveFailed),
      false,
    );
    await resize(app, 780, 580);
    await app.capture("settings-small-saved");

    await app.pressShortcut({ ...modifier, key: "/" });
    await waitForSelector(app, slot("shortcuts-search"));
    await app.fillSelector(slot("shortcuts-search"), en.shortcuts.goProfiles);
    assert.equal(await app.visibleTextIncludes(en.shortcuts.goProfiles), true);
    assert.equal(await app.visibleTextIncludes(en.shortcuts.goGroups), false);
    assert.equal(
      await app.execute(
        `return document.querySelectorAll('[data-shortcut-row="goProfiles"] mark').length > 0;`,
      ),
      true,
      "the matched words are marked",
    );
    await app.capture("shortcuts-search");

    // Held modifiers press their keycaps and fade the rows that do not use
    // them; letting go brings every row back.
    await app.clickSelector(slot("shortcuts-search"));
    await app.pressShortcut({ key: "Escape" });
    await app.execute("document.activeElement?.blur();");
    await waitForSelector(app, '[data-shortcut-row="goGroups"]');
    const modKey = process.platform === "darwin" ? "\uE03D" : "\uE009";
    await app.session.command("POST", "/actions", {
      actions: [
        {
          type: "key",
          id: "keyboard",
          actions: [
            { type: "keyDown", value: modKey },
            { type: "keyDown", value: "\uE008" },
          ],
        },
      ],
    });
    try {
      await app.waitFor(
        () =>
          app.execute(`
            const row = (id) => document.querySelector('[data-shortcut-row="' + id + '"]');
            return row("goProfiles")?.dataset.dimmed === "true" &&
              !row("goTrash")?.dataset.dimmed &&
              row("goTrash").querySelectorAll('[data-slot="kbd"][data-pressed="true"]').length === 2;
          `),
        { description: "held modifiers fade the rows without them" },
      );
      await app.capture("shortcuts-held-modifiers");
    } finally {
      await app.session.command("DELETE", "/actions");
    }
    await app.waitFor(
      () =>
        app.execute(
          `return !document.querySelector('[data-shortcut-row][data-dimmed]');`,
        ),
      { description: "released modifiers bring every row back" },
    );
  });
});

test("settings sections stay on one row that scrolls, drags, and follows the page", async () => {
  await withApp("motion-settings-nav", async (app) => {
    await resize(app, 640, 580);
    await app.clickSelector(`[aria-label="${en.rail.settings}"]`);
    // The sections fit the minimum window at 100 %; the largest interface
    // size makes the row overflow.
    await app.clickSelector(
      `${slot("settings-interface-size-option")}[data-value="150"]`,
    );
    const strip = slot("settings-nav");
    const scroller = slot("settings-scroller");
    await waitForSelector(app, strip);
    const layout = () =>
      app.execute(
        `
        const strip = document.querySelector(arguments[0]);
        const items = [...strip.querySelectorAll('[data-slot="settings-nav-item"]')];
        const bounds = strip.getBoundingClientRect();
        const active = strip.querySelector('[aria-current="location"]');
        const box = active?.getBoundingClientRect();
        return {
          rows: new Set(items.map((item) => Math.round(item.getBoundingClientRect().top))).size,
          overflow: strip.scrollWidth - strip.clientWidth,
          left: strip.scrollLeft,
          fadeLeft: strip.dataset.fadeLeft,
          fadeRight: strip.dataset.fadeRight,
          active: active?.dataset.section ?? null,
          activeVisible: box ? box.left >= bounds.left - 1 && box.right <= bounds.right + 1 : false,
        };
      `,
        [strip],
      );
    const pageTop = () =>
      app.execute(`return document.querySelector(arguments[0]).scrollTop;`, [
        scroller,
      ]);

    // The strip sets its fades from a ResizeObserver, a frame after the size
    // change lays the row out again.
    await app.waitFor(async () => (await layout()).fadeRight === "true", {
      description: "the row's right fade after the size change",
    });
    const start = await layout();
    assert.equal(start.rows, 1, "section badges never wrap");
    assert.ok(start.overflow > 0, "a narrow window overflows the row");
    assert.equal(start.fadeLeft, "false");
    assert.equal(start.fadeRight, "true");

    // The last section becomes active at the bottom of the page, and the row
    // brings its badge into view.
    await app.execute(
      `const el = document.querySelector(arguments[0]); el.scrollTop = el.scrollHeight;`,
      [scroller],
    );
    await app.waitFor(
      async () => {
        const state = await layout();
        return (
          state.active === "advanced" &&
          state.activeVisible &&
          state.fadeLeft === "true" &&
          state.fadeRight === "false"
        );
      },
      { description: "the row follows the active section" },
    );
    await app.capture("settings-nav-follows");

    // A drag scrolls the row and is not a click on the badge under it.
    const followed = await layout();
    const top = await pageTop();
    const point = await pointIn(app, strip);
    await pointerActions(app, [
      { type: "pointerMove", x: point.x, y: point.y, origin: "viewport" },
      { type: "pointerDown", button: 0 },
      { type: "pause", duration: 50 },
      {
        type: "pointerMove",
        x: point.x + 160,
        y: point.y,
        duration: 150,
        origin: "viewport",
      },
      { type: "pointerUp", button: 0 },
    ]);
    await app.session.command("DELETE", "/actions");
    const dragged = await layout();
    assert.ok(
      dragged.left < followed.left,
      `dragging right scrolls back (${followed.left} -> ${dragged.left})`,
    );
    assert.equal(await pageTop(), top, "the drag did not jump the page");

    // The chevron pages the row forward again.
    await app.clickSelector(
      `[aria-label="${en.settings.scrollSectionsRight}"]`,
    );
    await app.waitFor(async () => (await layout()).left > dragged.left, {
      description: "the chevron scrolls the row",
    });

    // A badge click still jumps to its section.
    await app.clickSelector(
      `${slot("settings-nav-item")}[data-section="privacy"]`,
    );
    await app.waitFor(async () => (await layout()).active === "privacy", {
      description: "the privacy badge is active after a click",
    });
    assert.equal(
      await app.visibleTextIncludes(en.settings.privacy.recordSites),
      true,
    );
    await app.capture("settings-privacy");
  });
});

test("the launch kill switch refuses a profile that would connect directly", async () => {
  await withApp("motion-kill-switch", async (app) => {
    await resize(app, 1200, 800);
    const profile = await createProfile(app, "Direct profile");
    // The launch receipt lives in the inspector.
    await waitForSelector(app, inspectTrigger(profile.id));
    await app.clickSelector(inspectTrigger(profile.id));
    const settings = await app.invoke("get_app_settings");
    assert.equal(settings.require_route_for_launch, false);
    assert.equal(settings.record_traffic_domains, true);
    assert.equal(settings.trash_retention_days, 30);

    await app.invoke("save_app_settings", {
      settings: { ...settings, require_route_for_launch: true },
    });
    const error = await app.invokeError("launch_browser_profile", {
      profile,
      url: null,
    });
    assert.match(String(error), /PROFILE_ROUTE_REQUIRED/);
    await waitForSelector(
      app,
      `${slot("profile-launch-activity")}[data-stage="failed"]`,
    );

    await app.invoke("save_app_settings", {
      settings: { ...settings, require_route_for_launch: false },
    });
  });
});

test("profile notes save through the inspector and real launch failures retain a receipt", async () => {
  await withApp("motion-profile-feedback", async (app) => {
    await resize(app, 1200, 800);
    const profile = await createProfile(app, "Feedback profile");
    await waitForSelector(app, inspectTrigger(profile.id));
    await app.clickSelector(inspectTrigger(profile.id));
    await app.clickSelector(slot("profile-edit-note"));
    await app.fillSelector(
      `textarea[aria-label="${en.profileInfo.fields.note}"]`,
      "Remember the launch context",
    );
    await app.clickTextIn(slot("popover-content"), en.common.buttons.save, {
      roles: ["button"],
    });
    await app.waitFor(
      async () =>
        (await app.invoke("list_browser_profiles")).find(
          (item) => item.id === profile.id,
        )?.note === "Remember the launch context",
      { description: "note saved" },
    );
    // A profile of another browser bound to another OS is rejected before
    // starting any process.
    const otherOs = process.platform === "darwin" ? "linux" : "macos";
    await app.invokeError("launch_browser_profile", {
      profile: { ...profile, browser: "camoufox", host_os: otherOs },
      url: null,
    });
    await waitForSelector(
      app,
      `${slot("profile-launch-activity")}[data-stage="failed"]`,
    );
    await app.clickSelector(`${slot("profile-launch-activity")} summary`);
    assert.equal(
      await app.visibleTextIncludes(en.appFeedback.launch.preparing),
      true,
    );
    assert.equal(
      await app.visibleTextIncludes(en.appFeedback.launch.failed),
      true,
    );
    await app.capture("profile-launch-receipt");
  });
});

test("schedule displays every timezone and slot, and skipped run details work by keyboard", async () => {
  await withApp("motion-schedule-feedback", async (app) => {
    await resize(app, 1200, 800);
    const profile = await createProfile(app, "Two daily slots");
    const other = await createProfile(app, "Separate timezone");
    const schedule = (item, timezone, slots) => ({
      profile_id: item.id,
      profile_name: item.name,
      owner_user_id: "motion-ui-fixture",
      enabled: true,
      timezone,
      slots,
      run_at_minute: slots[0].run_at_minute,
      days_mask: slots[0].days_mask,
      max_minutes: 30,
      platform: "linux",
      preset: "light",
      sites: [],
      template_id: null,
      next_run_at: "2026-09-09T02:00:00Z",
      last_run_at: null,
    });
    const schedules = [
      schedule(profile, "UTC", [
        { days_mask: 127, run_at_minute: 120 },
        { days_mask: 127, run_at_minute: 720 },
      ]),
      schedule(other, "Asia/Yerevan", [{ days_mask: 127, run_at_minute: 120 }]),
    ];
    // The last check of each profile's exit from this computer.
    schedules[0].exit_check = {
      checked_at: 1_788_000_000,
      ok: true,
      alive: true,
    };
    schedules[1].exit_check = {
      checked_at: 1_788_000_000,
      ok: false,
      alive: true,
    };
    await app.execute(
      `
      const schedules = arguments[0], id = arguments[1];
      const previous = window.fetch;
      window.__donutScheduleCalls = [];
      window.__donutRemainingHours = 199.8;
      const response = value => Promise.resolve(new Response(JSON.stringify(value), { status: 200, headers: { "content-type": "application/json", "Tauri-Response": "ok" } }));
      window.fetch = function(input, init) {
        let command = "";
        try { const url = new URL(typeof input === "string" ? input : input.url); if (url.hostname === "localhost" && url.protocol === "ipc:" || url.hostname === "ipc.localhost") command = decodeURIComponent(url.pathname.split("/").pop() || ""); } catch {}
        if (command === "get_cookie_bot_schedules") return response({ schedules });
        if (command === "start_remote_session_events") { window.__donutScheduleCalls.push(command); return response(null); }
        if (command === "get_remote_hours_quota") return response({ granted_hours: 200, remaining_hours: window.__donutRemainingHours, used_hours: 200 - window.__donutRemainingHours, seats: 1, per_seat_hours: 200, members: [] });
        if (command === "get_cookie_bot_runs") return response({ runs: [{ id: "skipped-fixture", profile_id: id, profile_name: "Two daily slots", status: "skipped", scheduled_for: "2026-09-08T02:00:00Z", max_minutes: 30, chunks_total: 1, chunk_index: 0, sites_total: 0, sites_visited: 0, sites_failed: 0, consent_dismissed: 0, billed_seconds: 0, outcome_code: "profile_locked" }], next_before: null });
        return previous.apply(window, arguments);
      };
    `,
      [schedules, profile.id],
    );
    // After the schedule stubs, not before: the fixture signs in a paid user,
    // and the app fetches the schedules the moment it sees one. On a slow
    // start that fetch reached the backend before the stubs were in place.
    await installSynchronizerFixture(app);
    await app.pressShortcut({ ...modifier, key: "b" });
    await waitForSelector(app, slot("cookie-bot-usage-chart"));
    assert.equal(
      await app.visibleTextIncludes(en.cookieBot.chart.machineTime),
      true,
    );
    // Both start times of one profile show on its row, under the day cadence.
    assert.equal(
      await app.execute(
        `return document.querySelector('[data-slot="cookie-bot-enrolled-row"][data-profile-id="' + arguments[0] + '"] [data-slot="cookie-bot-times"]')?.textContent ?? "";`,
        [profile.id],
      ),
      "02:00 · 12:00",
    );
    assert.equal(
      await app.visibleTextIncludes(en.cookieBot.enrol.cadenceNightly),
      true,
    );
    // A passed check is a quiet line; a failed one warns on its row.
    const [passedRow, failedRow] = await app.execute(
      `const row = (id) => document.querySelector('[data-slot="cookie-bot-enrolled-row"][data-profile-id="' + id + '"]')?.innerText ?? "";
       return [row(arguments[0]), row(arguments[1])];`,
      [profile.id, other.id],
    );
    assert.ok(
      passedRow.includes(en.cookieBot.exitCheck.passed.split("{{time}}")[0]),
      passedRow,
    );
    assert.ok(
      failedRow.includes(en.cookieBot.exitCheck.failed.split("{{time}}")[0]),
      failedRow,
    );
    await app.clickText(en.cookieBot.tabs.schedule, { roles: ["tab"] });
    await waitForSelector(app, slot("schedule-lane"));
    assert.deepEqual(
      await app.execute(
        `return [...document.querySelectorAll('[data-slot="schedule-lane"]')].map(node => Number(node.dataset.minute)).sort((a, b) => a - b);`,
      ),
      [120, 120, 720],
    );
    assert.equal(await app.visibleTextIncludes("Asia/Yerevan"), true);
    await app.waitForText("199.8");
    await app.execute("window.__donutRemainingHours = 199.7;");
    await emit(app, "remote-session-snapshot", { sessions: [] });
    await app.waitForText("199.7");
    const connections = await app.execute(
      "return window.__donutScheduleCalls.length;",
    );
    await app.execute(`
      window.__donutRemainingHours = 199.6;
      window.dispatchEvent(new Event("online"));
    `);
    await app.waitForText("199.6");
    assert.ok(
      (await app.execute("return window.__donutScheduleCalls.length;")) >
        connections,
      "network recovery wakes the remote session connection",
    );
    await app.capture("every-schedule-slot");
    await app.clickText(en.cookieBot.tabs.activity, { roles: ["tab"] });
    await app.clickSelector('[role="combobox"]');
    await app.clickText(en.cookieBot.runStatus.skipped, { roles: ["option"] });
    await waitForSelector(app, slot("run-details-toggle"));
    await app.execute(`document.querySelector(arguments[0]).focus();`, [
      slot("run-details-toggle"),
    ]);
    await activateFocusedByKeyboard(app);
    assert.equal(
      await app.execute(
        `return document.querySelector(arguments[0]).getAttribute("aria-expanded");`,
        [slot("run-details-toggle")],
      ),
      "true",
    );
    await app.capture("skipped-run-details");
    await restoreSynchronizerFixture(app);
  });
});

test("a new enrolment starts at a random time that the dice can change", async () => {
  await withApp("motion-cookie-bot-random-time", async (app) => {
    await resize(app, 1200, 800);
    const created = await createProfile(app, "Fresh enrolment");
    const profile = {
      ...created,
      sync_mode: "Regular",
      host_os: "linux",
      proxy_id: "motion-fixture-proxy",
    };
    await app.execute(
      `
      const profile = arguments[0];
      const previous = window.fetch;
      const response = value => Promise.resolve(new Response(JSON.stringify(value), { status: 200, headers: { "content-type": "application/json", "Tauri-Response": "ok" } }));
      window.fetch = function(input, init) {
        let command = "";
        try { const url = new URL(typeof input === "string" ? input : input.url); if (url.hostname === "localhost" && url.protocol === "ipc:" || url.hostname === "ipc.localhost") command = decodeURIComponent(url.pathname.split("/").pop() || ""); } catch {}
        if (command === "list_browser_profiles") return response([profile]);
        if (command === "get_cookie_bot_schedules") return response({ schedules: [] });
        if (command === "get_cookie_bot_runs") return response({ runs: [], next_before: null });
        if (command === "get_remote_hours_quota") return response({ granted_hours: 200, remaining_hours: 200, used_hours: 0, seats: 1, per_seat_hours: 200, members: [] });
        return previous.apply(window, arguments);
      };
    `,
      [profile],
    );
    await emit(app, "profiles-changed", null);
    await installSynchronizerFixture(app);
    await app.pressShortcut({ ...modifier, key: "b" });
    await app.clickText(en.cookieBot.empty.cta);
    await app.clickSelector(`#cookie-bot-pick-${profile.id}`);
    // A fixed draw makes the default time known without making it 02:00.
    await app.execute(
      "window.__donutRandom = Math.random; Math.random = () => 0.9;",
    );
    await app.clickText(
      en.cookieBot.picker.continue_one.replace("{{count}}", "1"),
    );
    await app.clickSelector(`${slot("cookie-bot-times-setting")} button`);
    await waitForSelector(app, slot("cookie-bot-slot-time"));
    const minutesOf = (value) => {
      const [hours, minutes] = value.split(":").map(Number);
      return hours * 60 + minutes;
    };
    const apart = (a, b) => {
      const distance = Math.abs(a - b) % 1440;
      return Math.min(distance, 1440 - distance);
    };
    const times = () =>
      app.execute(
        `return [...document.querySelectorAll('[data-slot="cookie-bot-slot-time"]')].map(input => input.value);`,
      );
    const [first] = await times();
    assert.match(first, /^\d\d:\d\d$/);
    const start = minutesOf(first);
    assert.ok(start >= 0 && start < 1440, `default time ${first}`);
    assert.notEqual(start, 120, "a new enrolment does not default to 02:00");
    assert.ok(
      (
        await app.execute(
          `return document.querySelector('[data-slot="cookie-bot-enrol-summary"]').textContent;`,
        )
      ).includes(first),
      "the summary names the drawn time",
    );
    await app.execute("Math.random = window.__donutRandom;");

    await app.clickSelector(slot("cookie-bot-shuffle-time"));
    await app.waitFor(async () => (await times())[0] !== first, {
      description: "the dice draw another time",
    });
    const [shuffled] = await times();
    assert.ok(
      apart(minutesOf(shuffled), start) >= 60,
      `shuffled to ${shuffled}`,
    );

    await app.clickSelector(slot("cookie-bot-add-slot"));
    await app.waitFor(async () => (await times()).length === 2, {
      description: "a second start time",
    });
    const [one, two] = (await times()).map(minutesOf);
    assert.ok(apart(one, two) >= 60, "an added time keeps an hour clear");
    await app.capture("cookie-bot-random-time");
    await restoreSynchronizerFixture(app);
  });
});

test("Cookie Bot asks for a plan and says its price before the start", async () => {
  await withApp("motion-cookie-bot-plan", async (app) => {
    await resize(app, 1200, 800);
    const profiles = [];
    for (const name of ["Shop one", "Shop two"])
      profiles.push({
        ...(await createProfile(app, name)),
        sync_mode: "Regular",
        host_os: "linux",
        proxy_id: "motion-fixture-proxy",
      });
    await app.execute(
      `
      const profiles = arguments[0];
      const previous = window.fetch;
      window.__donutSaved = [];
      const response = value => Promise.resolve(new Response(JSON.stringify(value), { status: 200, headers: { "content-type": "application/json", "Tauri-Response": "ok" } }));
      const run = { id: "run-1", profile_id: profiles[0].id, profile_name: "Shop one", trigger: "schedule", status: "succeeded", scheduled_for: "2026-12-28T02:00:00Z", started_at: "2026-12-28T02:01:00Z", ended_at: "2026-12-28T02:22:00Z", max_minutes: 60, chunks_total: 1, chunk_index: 1, sites_total: 32, sites_visited: 12, sites_failed: 0, consent_dismissed: 3, billed_seconds: 1260, brought: { cookies_gained: 214, pages_read: 38, sites_new: 1, seconds_in_session: 1260 } };
      const weeks = Array.from({ length: 12 }, (_, index) => ({ week: new Date(Date.UTC(2026, 9, 5 + index * 7)).toISOString().slice(0, 10), visits: index ? 5 : 0, minutes: 74, cookies_gained: index * 100, pages_read: 141, sites_new: 9 }));
      window.fetch = function(input, init) {
        let command = "", args = null;
        try { const url = new URL(typeof input === "string" ? input : input.url); if (url.hostname === "localhost" && url.protocol === "ipc:" || url.hostname === "ipc.localhost") command = decodeURIComponent(url.pathname.split("/").pop() || ""); args = JSON.parse(init.body); } catch {}
        if (command === "list_browser_profiles") return response(profiles);
        if (command === "get_cookie_bot_schedules") return response({ schedules: window.__donutSaved.map(({ profileId, schedule }) => ({ ...schedule, profile_id: profileId, jitter_seconds: 0, warmup: schedule.warmup_days ? { days: schedule.warmup_days, day: 3, state: "active", plan: [] } : null })) });
        if (command === "get_cookie_bot_runs") return response({ runs: [run], next_before: null });
        if (command === "get_cookie_bot_progress") return response({ weeks });
        if (command === "get_cookie_bot_user_templates") return response([]);
        if (command === "check_cookie_bot_conflicts") return response([]);
        if (command === "get_cookie_bot_presets") return response({ presets: [{ id: "balanced", typical_minutes: 35, recommended: true }], default_preset: "balanced", templates: [{ id: "shopping", site_count: 32, name: "Shopping" }], limits: { min_minutes: 5, max_minutes: 480, min_sites: 1, max_sites: 200, max_slots: 14 }, lengths: [{ id: "short", minutes: 20, credits: 10 }, { id: "standard", minutes: 60, credits: 30 }, { id: "long", minutes: 180, credits: 90 }], warmups: [7, 14, 30] });
        if (command === "estimate_cookie_bot") { const { max_minutes, warmup_days } = args.schedule; return response(warmup_days ? { warmup_credits: warmup_days * 10 } : { credits_per_visit: max_minutes / 2, visits_per_month: 26, credits_per_month: max_minutes * 13 }); }
        if (command === "save_cookie_bot_schedule") { window.__donutSaved.push(args); return response({ schedule: { ...args.schedule, profile_id: args.profileId }, conflicts: [] }); }
        if (command === "get_credits") return response({ plan: "pro", unlimited: false, monthly: { granted: 12000, used: 0, left: 1500, resetsAt: null }, extra: 0, left: 1500, rates: { cloudBrowserHour: 30 }, canBuy: true });
        return previous.apply(window, arguments);
      };
    `,
      [profiles],
    );
    await emit(app, "profiles-changed", null);
    await installSynchronizerFixture(app);
    await app.pressShortcut({ ...modifier, key: "b" });
    await app.clickText(en.cookieBot.empty.cta);
    for (const { id } of profiles)
      await app.clickSelector(`#cookie-bot-pick-${id}`);
    await app.clickText(
      en.cookieBot.picker.continue_other.replace("{{count}}", "2"),
    );
    // Everything is set at once: a list of sites, a time and a length.
    const price = () =>
      app.execute(
        `return document.querySelector('[data-slot="cookie-bot-price"]')?.innerText ?? "";`,
      );
    await app.waitFor(async () => /1,560 credits a month/.test(await price()), {
      description: "an hour a visit, for both profiles",
    });
    assert.match(await price(), /1,500 credits left/);
    await app.capture("cookie-bot-plan");
    await app.clickSelector(`${slot("cookie-bot-length")} [data-value="20"]`);
    await app.waitFor(async () => /520 credits a month/.test(await price()), {
      description: "the price of a shorter visit",
    });
    await app.clickSelector(`${slot("cookie-bot-plan")} [data-value="14"]`);
    await app.waitFor(
      async () => /280 credits for the plan/.test(await price()),
      { description: "the price of the whole plan" },
    );
    await app.capture("cookie-bot-warmup");
    await app.clickText(en.cookieBot.plan.start);
    await app.waitFor(
      async () =>
        (await app.execute("return window.__donutSaved.length;")) === 2,
      { description: "both profiles saved" },
    );
    const saved = await app.execute("return window.__donutSaved;");
    for (const { schedule } of saved) {
      assert.equal(schedule.warmup_days, 14);
      assert.equal(schedule.max_minutes, 20);
      assert.equal(schedule.template_id, "shopping");
      assert.ok(!("preset" in schedule), "the length says it all");
    }
    // What came out of it: the weeks as a line, and the plan on its row.
    await app.waitForText(
      en.cookieBot.plan.warmupDay
        .replace("{{day}}", "3")
        .replace("{{days}}", "14"),
    );
    await waitForSelector(app, slot("cookie-bot-progress"));
    assert.match(
      await app.execute(
        `return document.querySelector('[data-slot="cookie-bot-progress-week"]').innerText;`,
      ),
      /1,100 cookies, 141 pages, 5 visits/,
    );
    await app.capture("cookie-bot-progress");
    await app.clickText(en.cookieBot.tabs.activity, { roles: ["tab"] });
    await app.clickSelector(slot("run-details-toggle"));
    await app.waitForText("214 cookies, 38 pages, 1 new site");
    await app.capture("cookie-bot-brought");
    await restoreSynchronizerFixture(app);
  });
});

test("connection diagnostics and extension impact expose real assigned profiles", async () => {
  await withApp("motion-connection-impact", async (app) => {
    await resize(app, 1120, 800);
    const profile = await createProfile(app, "Assigned feedback profile");
    const proxy = await app.invoke("create_stored_proxy", {
      name: "Unavailable local route",
      proxySettings: {
        proxy_type: "http",
        host: "127.0.0.1",
        port: 9,
        username: null,
        password: null,
      },
    });
    await app.invoke("update_profile_proxy", {
      profileId: profile.id,
      proxyId: proxy.id,
    });
    await app.pressShortcut({ ...modifier, shift: true, key: "n" });
    await waitForSelector(app, slot("profile-usage"));
    await app.clickSelector(slot("profile-usage"));
    await app.waitForText(profile.name);
    await app.capture("proxy-assignment-list");
    await app.pressShortcut({ key: "Escape" });
    await app.clickSelector(`[aria-label="${en.proxyCheck.tooltipDefault}"]`);
    await waitForSelector(app, slot("proxy-route-details"));
    await app.waitFor(
      () => app.visibleTextIncludes(en.proxyCheck.tooltipFailedTitle),
      { description: "actual failed proxy check" },
    );
    assert.equal(
      await app.visibleTextIncludes(en.appFeedback.notVerified),
      true,
    );
    await app.capture("proxy-route-failure");
    await app.pressShortcut({ key: "Escape" });
    await app.invoke("update_stored_proxy", {
      proxyId: proxy.id,
      name: proxy.name,
      proxySettings: { ...proxy.proxy_settings, port: 19 },
    });
    assert.equal(
      await app.invoke("get_cached_proxy_check", { proxyId: proxy.id }),
      null,
    );

    const extension = await app.invoke("add_extension", {
      name: "Fixture",
      fileName: "fixture.zip",
      fileData: [...Buffer.from(extensionZipBase64(), "base64")],
    });
    const group = await app.invoke("create_extension_group", {
      name: "Feedback extensions",
    });
    await app.invoke("add_extension_to_group", {
      groupId: group.id,
      extensionId: extension.id,
    });
    await app.invoke("assign_extension_group_to_profile", {
      profileId: profile.id,
      extensionGroupId: group.id,
    });
    await app.invoke("update_extension", {
      extensionId: extension.id,
      name: "My chosen name",
      fileName: null,
      fileData: null,
    });
    await app.pressShortcut({ ...modifier, key: "e" });
    await app.clickText("My chosen name", { roles: ["button"], exact: false });
    await waitForSelector(app, slot("assignment-impact"));
    const disclosures = await app.execute(
      `return [...document.querySelectorAll('[data-slot="assignment-impact"] summary')].map(node => node.textContent.trim());`,
    );
    assert.ok(disclosures.some((text) => text.includes("1")));
    await app.clickSelector(
      `${slot("assignment-impact")} li:last-child summary`,
    );
    await app.waitForText(profile.name);
    await app.waitFor(
      () =>
        app.execute(`
        const impact = document.querySelector('[data-slot="assignment-impact"]');
        const marker = impact.querySelector('[data-slot="operation-marker"]')?.getBoundingClientRect();
        const label = impact.querySelector('li[aria-current="step"]')?.getBoundingClientRect();
        if (!marker || !label || Math.abs(marker.left + marker.width / 2 - label.left - label.width / 2) > 1) return false;
        let node = impact;
        while (node && node !== document.body) {
          if (node.scrollLeft || node.scrollWidth > node.clientWidth + 1) return false;
          node = node.parentElement;
        }
        return true;
      `),
      { description: "extension flow aligned without horizontal overflow" },
    );
    await app.capture("extension-assignment-impact");
    await app.clickText(en.appFeedback.useManifestName, { roles: ["button"] });
    await app.clickTextIn('[role="dialog"]', en.common.buttons.save, {
      roles: ["button"],
    });
    await app.waitFor(
      async () =>
        (await app.invoke("list_extensions"))[0].name === extension.name,
      { description: "explicit manifest-name choice persists" },
    );

    await app.pressShortcut({ ...modifier, key: "i" });
    await waitForSelector(app, slot("integration-diagnostics"));
    const receipt = () =>
      app.execute(
        `const panel = document.querySelector('[data-slot="integration-diagnostics"]');
         const flow = panel.querySelector('[data-slot="operation-flow"]');
         return {
           flow: flow ? [flow.dataset.variant, flow.dataset.state] : null,
           status: panel.querySelector('[role="status"]')?.textContent ?? "",
           problem: panel.querySelector('[data-slot="integration-diagnostics-problem"]')?.textContent ?? null,
           text: panel.innerText,
         };`,
      );
    const untested = await receipt();
    assert.equal(untested.flow, null, "no stations before the first test");
    assert.ok(!untested.text.includes(en.appFeedback.notVerified));
    await app.clickTextIn(
      slot("integration-diagnostics"),
      en.appFeedback.testConnection,
      { roles: ["button"] },
    );
    await app.waitFor(
      async () =>
        (await receipt()).status.includes(
          en.proxyCheck.tooltipChecked.split("{{")[0],
        ),
      { description: "real local API probe receipt" },
    );
    // One compact line of stations; a test that did not pass says why.
    const tested = await receipt();
    assert.equal(tested.flow[0], "compact");
    assert.equal(
      tested.flow[1] === "failed",
      tested.problem !== null,
      JSON.stringify(tested),
    );
    await app.capture("integration-connection-receipt");
  });
});

test("partial import receipts survive retry without duplicating successful profiles", async () => {
  await withApp(
    "motion-import-receipts",
    async (app) => {
      const root = path.join(app.root, "import-sources");
      const sources = [
        path.join(root, "Default"),
        path.join(root, "Profile 1"),
      ];
      async function writeSource(index) {
        await mkdir(sources[index], { recursive: true });
        await writeFile(
          path.join(sources[index], "Preferences"),
          JSON.stringify({ profile: { name: `Receipt source ${index + 1}` } }),
        );
        await writeFile(
          path.join(sources[index], "Bookmarks"),
          JSON.stringify({
            roots: {
              bookmark_bar: {
                type: "folder",
                children: [
                  { type: "url", name: "Example", url: "https://example.com/" },
                ],
              },
            },
          }),
        );
      }
      await writeSource(0);
      await writeSource(1);
      // Only fingerprint generation is fixed for this offline UI suite. Scanning,
      // file copying, reports, progress events and retries run through real IPC.
      await app.execute(`
      window.__donutImportFetch = window.fetch;
      window.__donutImportBatches = [];
      window.fetch = function(input, init) {
        let command = "";
        try { const url = new URL(typeof input === "string" ? input : input.url); if (url.hostname === "localhost" && url.protocol === "ipc:" || url.hostname === "ipc.localhost") command = decodeURIComponent(url.pathname.split("/").pop() || ""); } catch {}
        if (command === "import_browser_profiles") {
          const body = JSON.parse(init.body);
          window.__donutImportBatches.push(body.items.map(item => item.source_path));
          body.wayfernConfig = { identity_id: ${JSON.stringify(TEST_IDENTITY_ID)} };
          return window.__donutImportFetch.call(this, input, { ...init, body: JSON.stringify(body) });
        }
        return window.__donutImportFetch.apply(this, arguments);
      };
    `);
      try {
        await app.pressShortcut({ ...modifier, key: "o" });
        await app.clickText(en.importProfile.manualImport, { roles: ["tab"] });
        await app.fillSelector("#manual-profile-path", root);
        await app.clickText(en.importProfile.scanButton, { roles: ["button"] });
        await app.waitFor(
          () =>
            app.execute(
              `return document.querySelectorAll('[role="checkbox"][data-state="checked"]').length === 3;`,
            ),
          { description: "both scanned sources selected" },
        );
        await app.clickText(en.importProfile.nextButton, { roles: ["button"] });
        await rm(sources[1], { recursive: true, force: true });
        await app.clickText(
          en.importProfile.importButtonCount.replace("{{count}}", "2"),
          { roles: ["button"], exact: false },
        );
        await app.waitFor(
          () =>
            app.execute(
              `return document.querySelectorAll('[data-slot="import-receipt"][data-status="imported"]').length === 1 && document.querySelectorAll('[data-slot="import-receipt"][data-status="failed"]').length === 1;`,
            ),
          { description: "real partial-import receipts" },
        );
        const first = await app.invoke("list_browser_profiles");
        assert.equal(first.length, 1);
        await app.capture("partial-import-receipts");
        await writeSource(1);
        await app.clickSelector(slot("import-retry"));
        await app.waitFor(
          () =>
            app.execute(
              `return document.querySelectorAll('[data-slot="import-receipt"][data-status="imported"]').length === 2;`,
            ),
          { description: "both import receipts after retry" },
        );
        const profiles = await app.invoke("list_browser_profiles");
        assert.equal(profiles.length, 2);
        assert.ok(profiles.some((profile) => profile.id === first[0].id));
        await app.waitFor(
          () =>
            app.execute(
              `return [...document.querySelectorAll('[data-sonner-toast]')].some(node => node.getAttribute('data-type') === 'success' && node.textContent.includes(arguments[0]));`,
              [
                en.importProfile.resultsSummary
                  .replace("{{imported}}", "2")
                  .replace("{{skipped}}", "0")
                  .replace("{{failed}}", "0"),
              ],
            ),
          { description: "retry toast agrees with the cumulative receipts" },
        );
        const batches = await app.execute(
          `return window.__donutImportBatches;`,
        );
        assert.equal(batches[0].length, 2);
        assert.deepEqual(batches[1], [sources[1]]);
        await resize(app, 760, 620);
        await assertContained(app, slot("import-receipts"));
        await app.capture("import-retry-receipts-small");
      } finally {
        await app.execute(
          `window.fetch = window.__donutImportFetch; delete window.__donutImportFetch; delete window.__donutImportBatches;`,
        );
      }
    },
    { seedDownloadedBrowser: true },
  );
});

test("About shows diagnostics and hides a donut lab that takes bites inside the dialog", async () => {
  await withApp("motion-donut-lab", async (app) => {
    await resize(app, 760, 620);
    const openAbout = async () => {
      await app.clickSelector(`[aria-label="${en.rail.more.label}"]`);
      await app.clickText(en.rail.more.about, {
        roles: ["menuitem"],
        exact: false,
      });
      await waitForSelector(app, slot("about-logo"));
    };
    const openLab = () =>
      app.execute(`
        const logo = document.querySelector('[data-slot="about-logo"]');
        logo.click();
        logo.click();
        logo.click();
      `);
    const lab = () =>
      app.execute(`
        const node = document.querySelector('[data-slot="donut-lab"]');
        return node ? { bites: Number(node.dataset.bites), state: node.dataset.state } : null;
      `);
    // Captures show the finished donut, not the reveal out of the logo.
    const labReady = () =>
      app.waitFor(
        () =>
          app.execute(
            `return document.querySelector('[data-slot="donut-lab"]')?.dataset.phase === "ready";`,
          ),
        { description: "the donut at rest after its reveal" },
      );

    await openAbout();
    const system = await app.invoke("get_system_info");
    await app.waitFor(
      () =>
        app.execute(
          `return document.querySelector('[data-slot="about-build"]')?.textContent.includes(arguments[0]);`,
          [`${system.os} ${system.arch}`],
        ),
      { description: "the build line" },
    );
    const updateState = await app.waitFor(
      () =>
        app.execute(`
          const state = document.querySelector('[data-slot="about-update-status"]')?.dataset.state;
          return state && state !== "loading" && state !== "checking" ? state : null;
        `),
      { description: "a settled update status" },
    );
    assert.ok(
      ["development", "current", "failed", "available"].includes(updateState),
      updateState,
    );
    await assertContained(app, '[role="dialog"]');
    await app.capture("about-wide");

    // Copy details gives a plain block for a bug report, with nothing private.
    await app.execute(`
      window.__copied = [];
      navigator.clipboard.writeText = async (text) => { window.__copied.push(text); };
    `);
    await app.clickSelector(slot("about-copy-details"));
    const [details] = await app.waitFor(
      async () => {
        const copied = await app.execute("return window.__copied;");
        return copied.length === 1 ? copied : null;
      },
      { description: "copied details" },
    );
    assert.ok(details.startsWith(`Donut Browser ${system.app_version}\n`));
    assert.ok(details.includes(`System: ${system.os} ${system.arch}`));
    assert.ok(details.includes("Wayfern: "));
    assert.doesNotMatch(details, /@|\/Users\/|\/home\/|\\Users\\/);
    await app.waitFor(
      () =>
        app.execute(
          `return document.querySelector('[data-slot="about-copy-details"]')?.textContent.includes(arguments[0]);`,
          [en.common.buttons.copied],
        ),
      { description: "the copied state" },
    );

    // One click is only a press; three quick ones open the lab.
    await app.clickSelector(slot("about-logo"));
    await waitForSelector(app, slot("donut-lab"), false);
    await openLab();
    await waitForSelector(app, slot("donut-lab"));
    assert.equal(
      await app.execute(
        `return Boolean(document.querySelector('[data-slot="dialog-content"] > [data-slot="donut-lab"] canvas[role="img"]'));`,
      ),
      true,
      "the lab is drawn inside the dialog",
    );
    await assertContained(app, slot("donut-lab"));
    assert.equal(
      await app.execute(`
        const box = document.querySelector('[data-slot="dialog-content"]').getBoundingClientRect();
        const hit = document.elementFromPoint(box.left + box.width / 2, box.top + box.height / 2);
        return Boolean(hit?.closest('[data-slot="donut-lab"]'));
      `),
      true,
      "the lab covers the About content",
    );
    assert.deepEqual(await lab(), { bites: 0, state: "whole" });
    await labReady();
    await app.capture("donut-lab");

    await app.clickSelector(`${slot("donut-lab")} canvas`);
    await app.waitFor(async () => (await lab()).bites === 1, {
      description: "a bite from a click on the middle",
    });
    await app.execute(
      `document.querySelector('[data-slot="donut-lab"] canvas').focus();`,
    );
    await app.pressShortcut({ key: "\uE007" });
    await app.waitFor(async () => (await lab()).bites === 2, {
      description: "a bite from Enter",
    });
    await freezeAnimations(app);
    try {
      await app.pressShortcut({ key: "\uE007" });
      await app.waitFor(async () => (await lab()).bites === 3, {
        description: "a bite under a frozen clock",
      });
      await assertPopupReadable(app, slot("donut-lab"));
    } finally {
      await resumeAnimations(app);
    }
    await app.capture("donut-lab-bitten");
    assert.deepEqual(
      await app.invoke("list_browser_profiles"),
      [],
      "the donut never touches profiles",
    );

    // Escape puts the donut away and gives the focus back to the logo.
    await app.pressShortcut({ key: "Escape" });
    await waitForSelector(app, slot("donut-lab"), false);
    await waitForSelector(app, slot("about-diagnostics"));
    assert.equal(
      await app.execute(`return document.activeElement?.dataset.slot;`),
      "about-logo",
    );

    // Closing About bakes a fresh donut for next time.
    await openLab();
    await waitForSelector(app, slot("donut-lab"));
    await app.pressShortcut({ key: "Escape" });
    await waitForSelector(app, slot("donut-lab"), false);
    await app.pressShortcut({ key: "Escape" });
    await waitForSelector(app, '[role="dialog"]', false);
    await openAbout();
    await waitForSelector(app, slot("donut-lab"), false);
    await openLab();
    await waitForSelector(app, slot("donut-lab"));
    assert.deepEqual(await lab(), { bites: 0, state: "whole" });

    await resize(app, 640, 400);
    await assertContained(app, '[role="dialog"]');
    await assertContained(app, slot("donut-lab"));
    await labReady();
    await app.capture("donut-lab-small");
  });
});

test("the rail logo opens the game and always comes home", async () => {
  await withApp("motion-rail-logo-game", async (app) => {
    await resize(app, 900, 620);
    await waitForSelector(app, slot("rail-logo"));
    // Pointer clicks (detail 1): Enter on the logo never feeds the streak.
    const clickLogo = (times, alt = false) =>
      app.execute(
        `
          const logo = document.querySelector('[data-slot="rail-logo"]');
          for (let i = 0; i < arguments[0]; i += 1) {
            logo.dispatchEvent(new MouseEvent("click", { bubbles: true, detail: 1, altKey: arguments[1] }));
          }
        `,
        [times, alt],
      );
    const logoShown = () =>
      app.execute(
        `return getComputedStyle(document.querySelector('[data-slot="rail-logo"] > span:nth-child(2)')).visibility === "visible";`,
      );
    const reduced = await app.execute(
      `return matchMedia("(prefers-reduced-motion: reduce)").matches;`,
    );

    await clickLogo(4);
    assert.equal(
      await app.execute(
        `return Boolean(document.querySelector('[data-slot="donut-game"]'));`,
      ),
      false,
      "four clicks only swell the logo",
    );
    await clickLogo(1);
    if (reduced) {
      await waitForSelector(app, slot("donut-game"), false);
    } else {
      await waitForSelector(app, slot("donut-game"));
      assert.equal(await logoShown(), false, "the logo left the rail");
      await app.capture("rail-logo-game");
      // Escape flies the donut home and closes the game.
      await app.pressShortcut({ key: "Escape" });
      await waitForSelector(app, slot("donut-game"), false);
    }
    assert.equal(await logoShown(), true, "the logo is back in the rail");

    await clickLogo(1, true);
    await waitForSelector(app, slot("donut-disguise"));
    await clickLogo(1, true);
    await waitForSelector(app, slot("donut-disguise"), false);

    assert.deepEqual(
      await app.invoke("list_browser_profiles"),
      [],
      "the game never touches profiles",
    );
  });
});

test("the Wayfern terms gate lifts when the backend announces acceptance", async () => {
  // The stand-in Wayfern takes the acceptance the backend sends, as REST and
  // automation sessions do. The dialog must close on the backend's
  // announcement alone: those acceptances never press the dialog's own button.
  await withApp(
    "motion-terms-gate",
    async (app) => {
      const termsDialogVisible = () =>
        app.execute(
          `return [...document.querySelectorAll('[role="dialog"]')].some(node => node.textContent.includes(arguments[0]));`,
          [en.wayfernTerms.title],
        );
      await app.waitFor(termsDialogVisible, {
        description: "the Wayfern terms dialog before acceptance",
      });
      await app.capture("terms-gate-closed");
      await app.invoke("accept_wayfern_terms");
      assert.equal(await app.invoke("check_wayfern_terms_accepted"), true);
      await app.waitFor(async () => !(await termsDialogVisible()), {
        description: "the Wayfern terms dialog to close on the event",
      });
    },
    { wayfernTermsAccepted: false, seedDownloadedBrowser: true },
  );
});

test("the cheat code pays out sprinkles and never touches a profile", async () => {
  await withApp("motion-cheat-code", async (app) => {
    await resize(app, 1000, 700);
    // Up, up, down, down, left, right, left, right (WebDriver key codes), b, a.
    const code = [
      "\uE013",
      "\uE013",
      "\uE015",
      "\uE015",
      "\uE012",
      "\uE014",
      "\uE012",
      "\uE014",
      "b",
      "a",
    ];
    const toastVisible = () =>
      app.execute(
        `return [...document.querySelectorAll('[data-sonner-toast]')].some(node => node.textContent.includes(arguments[0]));`,
        [en.easterEgg.konami.title],
      );
    // Arrow keys type nothing; the letters land in a focused field as text.
    const typedLetters = code.filter((key) => /^[a-z]$/.test(key)).join("");
    // Typed into a field, the code is text, not a command.
    await app.pressShortcut({ ...modifier, key: "/" });
    await waitForSelector(app, slot("shortcuts-search"));
    await app.clickSelector(slot("shortcuts-search"));
    for (const key of code) await app.pressShortcut({ key });
    assert.equal(await toastVisible(), false);
    assert.equal(
      await app.execute(`return document.querySelector(arguments[0]).value;`, [
        slot("shortcuts-search"),
      ]),
      typedLetters,
    );
    // Escape empties the filter first; only an empty filter lets it through.
    await app.pressShortcut({ key: "Escape" });
    assert.equal(
      await app.execute(`return document.querySelector(arguments[0]).value;`, [
        slot("shortcuts-search"),
      ]),
      "",
    );
    await app.execute("document.activeElement?.blur();");
    for (const key of code) await app.pressShortcut({ key });
    await app.waitFor(toastVisible, { description: "the cheat-code toast" });
    await app.capture("cheat-code");
    assert.deepEqual(
      await app.invoke("list_browser_profiles"),
      [],
      "the cheat code creates nothing",
    );
  });
});
