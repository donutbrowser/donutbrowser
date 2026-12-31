import assert from "node:assert/strict";
import test from "node:test";
import en from "../../src/i18n/locales/en.json" with { type: "json" };
import { writeLiveMessage } from "../../src/lib/live-picture-message.ts";
import { withApp } from "../lib/app.mjs";
import { TEST_BROWSER_VERSION, TEST_IDENTITY_ID } from "../lib/fixtures.mjs";
import { restoreStubs, stubCommand } from "../lib/stubs.mjs";

const GRID = { settings: { profiles_view: "grid" } };
const modifier =
  process.platform === "darwin" ? { meta: true } : { ctrl: true };
const slot = (name) => `[data-slot="${name}"]`;
const tile = (id) => `#tile-${id}`;
const part = (id, name) => `${tile(id)} ${slot(name)}`;
const pause = (ms) => new Promise((resolve) => setTimeout(resolve, ms));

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

/** Profiles in the order of the tiles, once all of them show. */
async function createTiles(app, count) {
  for (let index = 0; index < count; index++) {
    await createProfile(app, `Tile ${String(index + 1).padStart(2, "0")}`);
  }
  return app.waitFor(
    async () => {
      const ids = await app.execute(
        `return [...document.querySelectorAll('[data-slot="profile-tile"]')].map((tile) => tile.dataset.profileId);`,
      );
      return ids.length === count ? ids : null;
    },
    { description: `${count} tiles` },
  );
}

function has(app, selector) {
  return app.execute(`return Boolean(document.querySelector(arguments[0]));`, [
    selector,
  ]);
}

function waitForSelector(app, selector, present = true) {
  return app.waitFor(async () => (await has(app, selector)) === present, {
    description: `${selector} ${present ? "present" : "gone"}`,
  });
}

function waitForState(app, id, state) {
  return app.waitFor(
    async () =>
      (await app.execute(
        `return document.querySelector(arguments[0])?.dataset.state;`,
        [tile(id)],
      )) === state,
    { description: `the tile is ${state}` },
  );
}

function selectedTiles(app) {
  return app.execute(
    `return [...document.querySelectorAll('[data-slot="profile-tile"][aria-selected="true"]')].map((tile) => tile.dataset.profileId);`,
  );
}

function waitForSelection(app, ids, description) {
  return app.waitFor(
    async () =>
      JSON.stringify((await selectedTiles(app)).sort()) ===
      JSON.stringify([...ids].sort()),
    { description },
  );
}

/** The middle of the picture, where no button of the tile is while it rests. */
function pictureOf(app, id) {
  return app.execute(
    `const rect = document.querySelector(arguments[0]).getBoundingClientRect();
     return { x: Math.round(rect.left + rect.width * 0.25), y: Math.round(rect.top + rect.height * 0.8) };`,
    [part(id, "tile-picture")],
  );
}

async function pointer(app, actions) {
  await app.session.command("POST", "/actions", {
    actions: [
      {
        type: "pointer",
        id: "grid-pointer",
        parameters: { pointerType: "mouse" },
        actions,
      },
    ],
  });
}

const release = (app) => app.session.command("DELETE", "/actions");
const move = ({ x, y }, duration = 0) => ({
  type: "pointerMove",
  x: Math.round(x),
  y: Math.round(y),
  duration,
  origin: "viewport",
});
const down = { type: "pointerDown", button: 0 };
const up = { type: "pointerUp", button: 0 };
const hold = (duration) => ({ type: "pause", duration });

async function click(app, point) {
  await pointer(app, [move(point), down, up]);
}

function savedView(app) {
  return app.invoke("get_profiles_view");
}

function calls(app, command) {
  return app.execute(
    `return (window.__donutStubbedCalls ?? []).filter((call) => call.command === arguments[0]);`,
    [command],
  );
}

async function setRunning(app, id, isRunning) {
  await app.invoke("plugin:event|emit", {
    event: "profile-running-changed",
    payload: { id, is_running: isRunning },
  });
}

test("an install from before the grid keeps its table, is asked once, and keeps the answer", async () => {
  await withApp(
    "grid-offer",
    async (app) => {
      await createProfile(app, "Older Install");
      await waitForSelector(app, "tr[data-profile-id]");
      assert.deepEqual(
        await savedView(app).then(({ view, undecided }) => [view, undecided]),
        ["table", true],
      );
      await app.waitForText(en.profileGrid.offer.title);
      assert.equal(
        await app.execute(
          `return document.querySelector('[data-slot="profile-view-option"][aria-checked="true"]')?.dataset.value;`,
        ),
        "grid",
        "the grid is the choice that is offered",
      );
      await app.capture("grid-offer");
      await app.clickText(en.profileGrid.offer.use, { roles: ["button"] });
      await waitForSelector(app, slot("profile-tile"));
      await waitForSelector(app, '[role="dialog"]', false);

      await app.restart();
      await waitForSelector(app, slot("profile-tile"));
      await pause(6_000);
      assert.equal(await has(app, '[role="dialog"]'), false, "asked one time");
      assert.deepEqual(
        await savedView(app).then(({ view, undecided }) => [view, undecided]),
        ["grid", false],
      );
    },
    { settings: { profiles_view: null } },
  );
});

test("the view and the size of the tiles change by click and by key, and stay after a restart", async () => {
  await withApp(
    "grid-view",
    async (app) => {
      const [first] = await createTiles(app, 6);
      const width = () =>
        app.execute(
          `return document.querySelector(arguments[0])?.getBoundingClientRect().width ?? 0;`,
          [part(first, "tile-picture")],
        );

      await app.pressShortcut({ key: "g", shift: true, ...modifier });
      await waitForSelector(app, "tr[data-profile-id]");
      await app.waitFor(async () => (await savedView(app)).view === "table", {
        description: "the table is saved",
      });
      await app.clickSelector(`${slot("profile-view-switch")} button`);
      await waitForSelector(app, slot("profile-tile"));
      await app.waitFor(async () => (await savedView(app)).view === "grid", {
        description: "the grid is saved",
      });

      const before = await width();
      assert.ok(before >= 150, `a tile is at least its size: ${before}`);
      await app.pressShortcut({ key: "=", ...modifier });
      await app.waitFor(async () => (await width()) > before + 10, {
        description: "larger tiles",
      });
      await app.pressShortcut({ key: "0", ...modifier });
      await app.waitFor(async () => Math.abs((await width()) - before) < 1, {
        description: "the standard size",
      });

      await app.execute(
        `const slider = document.querySelector('[data-slot="tile-size"]');
         Object.getOwnPropertyDescriptor(HTMLInputElement.prototype, "value").set.call(slider, 260);
         slider.dispatchEvent(new Event("input", { bubbles: true }));`,
      );
      await app.waitFor(async () => (await savedView(app)).tileSize === 260, {
        description: "the size is saved",
      });
      assert.ok((await width()) >= 260);
      await app.capture("grid-large-tiles");

      await app.restart();
      await waitForSelector(app, tile(first));
      await app.waitFor(async () => (await width()) >= 260, {
        description: "the size after a restart",
      });
    },
    GRID,
  );
});

test("a tile launches its profile, shows its live picture, its trouble and its large window", async () => {
  await withApp(
    "grid-states",
    async (app) => {
      const [first, second] = await createTiles(app, 2);
      try {
        for (const [command, reply] of [
          ["open_live_pictures", null],
          ["watch_live_pictures", null],
          ["live_pictures_drawn", null],
          ["show_profile_window", null],
        ]) {
          await stubCommand(app, command, reply);
        }

        await stubCommand(app, "launch_browser_profile", {
          __error: JSON.stringify({ code: "PROXY_UPSTREAM_TIMEOUT" }),
        });
        await app.clickSelector(part(second, "tile-launch"));
        await waitForState(app, second, "failed");
        assert.ok(
          await app.execute(
            `return document.querySelector(arguments[0])?.innerText.trim().length > 0;`,
            [part(second, "tile-label")],
          ),
          "the tile says why",
        );

        assert.equal(await has(app, part(first, "tile-stop")), false);
        await setRunning(app, first, true);
        await waitForState(app, first, "running");
        await waitForSelector(app, part(first, "tile-stop"));

        // The page asks for the pictures of the open profile, and only of it.
        const channel = await app.waitFor(
          async () => (await calls(app, "open_live_pictures"))[0],
          { description: "the way for the pictures" },
        );
        await app.waitFor(
          async () => {
            const [last] = (await calls(app, "watch_live_pictures")).slice(-1);
            return (
              last?.payload.tiles.length === 1 &&
              JSON.stringify(last.payload.tiles).includes(first)
            );
          },
          { description: "pictures wanted for the open profile" },
        );
        const jpeg = await app.execute(
          `const canvas = document.createElement("canvas");
           canvas.width = 320; canvas.height = 200;
           const paint = canvas.getContext("2d");
           paint.fillStyle = "rgb(20, 160, 90)"; paint.fillRect(0, 0, 320, 200);
           return canvas.toDataURL("image/jpeg").split(",")[1];`,
        );
        const message = writeLiveMessage({
          kind: "picture",
          profileId: first,
          width: 1280,
          height: 800,
          ageMs: 0,
          live: true,
          host: "shop.example",
          jpeg: new Uint8Array(Buffer.from(jpeg, "base64")),
        });
        await app.execute(
          `const bytes = Uint8Array.from(atob(arguments[1]), (char) => char.charCodeAt(0));
           const id = Number(arguments[0].split(":").at(-1));
           window.__TAURI_INTERNALS__.runCallback(id, { index: 0, message: bytes.buffer });`,
          [
            JSON.stringify(channel.payload).match(/__CHANNEL__:\d+/)[0],
            Buffer.from(message).toString("base64"),
          ],
        );
        await app.waitFor(
          () =>
            app.execute(
              `const canvas = document.querySelector(arguments[0] + " canvas");
               if (!canvas?.width) return false;
               const [red, green] = canvas.getContext("2d").getImageData(canvas.width / 2, canvas.height / 4, 1, 1).data;
               return green > 120 && red < 80;`,
              [tile(first)],
            ),
          { description: "the picture on the tile" },
        );
        await app.waitFor(
          async () =>
            (
              await app.execute(
                `return document.querySelector(arguments[0]).innerText;`,
                [tile(first)],
              )
            ).includes("shop.example"),
          { description: "the site under the picture" },
        );
        await app.waitFor(
          async () => (await calls(app, "live_pictures_drawn")).length > 0,
          { description: "the backend hears that the picture is drawn" },
        );
        await app.waitFor(
          () =>
            app.execute(
              `return getComputedStyle(document.querySelector(arguments[0] + " canvas")).opacity === "1";`,
              [tile(first)],
            ),
          { description: "the picture faded in" },
        );
        await pause(300);
        await app.capture("grid-running");

        await click(app, await pictureOf(app, first));
        await waitForSelector(app, slot("window-view"));
        await app.clickText(en.profileTable.menu.showWindow, {
          roles: ["button"],
        });
        await app.waitFor(
          async () => (await calls(app, "show_profile_window")).length === 1,
          { description: "the real window comes to the front" },
        );
        await app.pressShortcut({ key: "Escape" });
        await waitForSelector(app, slot("window-view"), false);

        await setRunning(app, first, false);
        await waitForState(app, first, "stopped");
        assert.equal(await has(app, `${tile(first)} canvas[data-live]`), false);
      } finally {
        await release(app);
        await restoreStubs(app);
      }
    },
    GRID,
  );
});

test("live pictures are on from the start, and turned off they stay off while an open tile still leads to its window", async () => {
  await withApp(
    "grid-pictures-switch",
    async (app) => {
      const [first] = await createTiles(app, 1);
      const labelOf = () =>
        app.execute(
          `return document.querySelector(arguments[0])?.innerText.trim() ?? "";`,
          [part(first, "tile-label")],
        );
      const openTile = async () => {
        for (const command of [
          "open_live_pictures",
          "watch_live_pictures",
          "show_profile_window",
        ]) {
          await stubCommand(app, command, null);
        }
        await setRunning(app, first, true);
        await waitForState(app, first, "running");
      };
      try {
        assert.deepEqual(await app.invoke("get_live_picture_settings"), {
          shown: true,
          hiddenProfileIds: [],
        });
        await openTile();
        await waitForSelector(app, `${tile(first)} canvas`);

        await app.clickSelector(`[aria-label="${en.rail.settings}"]`);
        await waitForSelector(app, "#live-pictures");
        assert.equal(
          (await app.bodyText()).includes(
            en.settings.appearance.livePicturesDescription,
          ),
          true,
        );
        await app.clickSelector("#live-pictures");
        await app.waitFor(
          async () =>
            (await app.invoke("get_live_picture_settings")).shown === false,
          { description: "the switch to turn the pictures off" },
        );
        await app.clickSelector(`[aria-label="${en.rail.profiles}"]`);
        await waitForSelector(app, `${tile(first)} canvas`, false);

        await release(app);
        await app.restart();
        await waitForSelector(app, tile(first));
        await openTile();
        assert.equal(
          (await app.invoke("get_live_picture_settings")).shown,
          false,
          "the choice outlives the app",
        );
        assert.equal(await labelOf(), en.common.status.running);
        assert.equal(await has(app, `${tile(first)} canvas`), false);
        await click(app, await pictureOf(app, first));
        await app.waitFor(
          async () => (await calls(app, "show_profile_window")).length === 1,
          { description: "the real window comes to the front" },
        );
        assert.equal(await has(app, slot("window-view")), false);
      } finally {
        await release(app);
        await restoreStubs(app);
      }
    },
    GRID,
  );
});

test("while a tile is selected a click selects and never launches, and Escape ends it", async () => {
  await withApp(
    "grid-selection",
    async (app) => {
      const ids = await createTiles(app, 6);
      try {
        await stubCommand(app, "launch_browser_profile", null);
        await app.clickSelector(part(ids[0], "tile-check"));
        await waitForSelection(app, [ids[0]], "the check box selects");
        await waitForSelector(app, slot("table-action-bar"));

        await click(app, await pictureOf(app, ids[2]));
        await waitForSelection(app, [ids[0], ids[2]], "a click adds");
        await click(app, await pictureOf(app, ids[2]));
        await waitForSelection(app, [ids[0]], "a click takes out");
        // The middle of the tile, where the launch button is otherwise.
        const middle = await app.execute(
          `const rect = document.querySelector(arguments[0]).getBoundingClientRect();
           return { x: Math.round(rect.left + rect.width / 2), y: Math.round(rect.top + rect.height * 0.47) };`,
          [part(ids[3], "tile-picture")],
        );
        await click(app, middle);
        await waitForSelection(
          app,
          [ids[0], ids[3]],
          "also where the launch button is",
        );
        assert.deepEqual(await calls(app, "launch_browser_profile"), []);
        await app.capture("grid-selection");

        await app.pressShortcut({ key: "Escape" });
        await waitForSelection(app, [], "Escape ends it");
        await click(app, middle);
        await app.waitFor(
          async () => (await calls(app, "launch_browser_profile")).length === 1,
          { description: "the launch button launches again" },
        );
      } finally {
        await release(app);
        await restoreStubs(app);
      }
    },
    GRID,
  );
});

test("a long press selects, holding on paints, a short one does not, and an early move drags", async () => {
  await withApp(
    "grid-long-press",
    async (app) => {
      const ids = await createTiles(app, 6);
      const at = await Promise.all(
        ids.slice(0, 4).map((id) => pictureOf(app, id)),
      );
      try {
        // Short: nothing is selected.
        await pointer(app, [move(at[0]), down, hold(150), up]);
        await pause(500);
        assert.deepEqual(await selectedTiles(app), []);

        // Long: selected before the release, and the release does nothing more.
        await pointer(app, [move(at[0]), down, hold(700)]);
        await waitForSelection(app, [ids[0]], "selected while it is held");
        await pointer(app, [up]);
        await pause(200);
        assert.deepEqual(await selectedTiles(app), [ids[0]]);
        await app.pressShortcut({ key: "Escape" });
        await waitForSelection(app, [], "Escape");

        // On from there: every tile on the way, and back takes them out.
        await pointer(app, [move(at[0]), down, hold(700), move(at[3], 300)]);
        await waitForSelection(app, ids.slice(0, 4), "painted");
        await pointer(app, [move(at[1], 200)]);
        await waitForSelection(
          app,
          ids.slice(0, 2),
          "taken out on the way back",
        );
        await pointer(app, [up]);
        await app.pressShortcut({ key: "Escape" });
        await waitForSelection(app, [], "Escape after painting");

        // Moved before its time: a drag, and nothing is selected.
        await pointer(app, [
          move(at[0]),
          down,
          hold(100),
          move({ x: at[0].x + 40, y: at[0].y + 20 }, 100),
        ]);
        await waitForSelector(app, slot("profile-drag-preview"));
        await pause(700);
        assert.deepEqual(await selectedTiles(app), []);
      } finally {
        await release(app);
      }
      await waitForSelector(app, slot("profile-drag-preview"), false);
    },
    GRID,
  );
});

test("a box from an empty place selects the tiles it touches, and from outside the grid only while something is selected", async () => {
  await withApp(
    "grid-area",
    async (app) => {
      const ids = await createTiles(app, 6);
      const places = await app.execute(
        `const box = (element) => {
           const { left, top, right, bottom } = element.getBoundingClientRect();
           return { left, top, right, bottom };
         };
         const toolbar = box(document.querySelector('[data-slot="profile-toolbar"]'));
         const last = box(document.querySelector('[data-slot="profile-toolbar"] > div').lastElementChild);
         return {
           tiles: arguments[0].map((id) => box(document.getElementById("tile-" + id))),
           outside: { x: (toolbar.left + last.left) / 2, y: toolbar.bottom + 4 },
         };`,
        [ids],
      );
      const [first, second, third] = places.tiles;
      const gap = { x: first.right + 6, y: first.top + 30 };
      const inSecond = { x: second.left + 40, y: second.top + 70 };
      const inThird = { x: third.left + 40, y: third.top + 70 };
      try {
        // Outside the grid it is nothing while nothing is selected.
        await pointer(app, [move(places.outside), down, move(inThird, 200)]);
        assert.deepEqual(await selectedTiles(app), []);
        await pointer(app, [up]);

        // From between the tiles it always is.
        await pointer(app, [move(gap), down, move(inSecond, 200)]);
        await waitForSelection(app, [ids[1]], "one tile under the box");
        await waitForSelector(
          app,
          `${slot("selection-area")}[data-state="open"]`,
        );
        await pointer(app, [move(inThird, 200)]);
        await waitForSelection(app, [ids[1], ids[2]], "two tiles");
        await pointer(app, [move(inSecond, 200), up]);
        await pause(200);
        assert.deepEqual(await selectedTiles(app), [ids[1]]);

        // Now also from outside, and what was selected stays.
        await pointer(app, [move(places.outside), down, move(inThird, 200)]);
        await waitForSelection(app, [ids[1], ids[2]], "from outside the grid");
        await app.pressShortcut({ key: "Escape" });
        await waitForSelection(app, [ids[1]], "Escape while it is drawn");
      } finally {
        await release(app);
      }
    },
    GRID,
  );
});

test("each fact of a tile changes in place, and a tile dropped on a group tab moves there", async () => {
  await withApp(
    "grid-facts",
    async (app) => {
      const group = await app.invoke("create_profile_group", {
        name: "Shops",
      });
      const [first, second] = await createTiles(app, 2);
      try {
        // One step in the menu, then the tile has the icon.
        await app.execute(
          `const { x, y } = arguments[1];
           document.querySelector(arguments[0]).dispatchEvent(
             new MouseEvent("contextmenu", { bubbles: true, cancelable: true, button: 2, clientX: x, clientY: y }),
           );`,
          [part(first, "tile-picture"), await pictureOf(app, first)],
        );
        await waitForSelector(app, slot("profile-row-menu"));
        await app.capture("grid-tile-menu");
        await app.clickSelector(
          `${slot("profile-row-menu")} [data-change="dns"]`,
        );
        await app.clickText(en.dnsBlocklist.light, { roles: ["option"] });
        await waitForSelector(app, part(first, "tile-dns"));

        await app.clickSelector(part(first, "tile-name"));
        // This window is too narrow for the panel beside the grid.
        await waitForSelector(app, '[role="dialog"]');
        await app.pressShortcut({ key: "Escape" });
        await waitForSelector(app, '[role="dialog"]', false);

        const from = await pictureOf(app, second);
        await pointer(app, [
          move(from),
          down,
          hold(60),
          move({ x: from.x + 20, y: from.y - 10 }, 100),
        ]);
        // "No group" opens beside the tabs, and they glide aside.
        const tab = await app.waitFor(
          () =>
            app.execute(
              `const tab = document.querySelector(arguments[0]);
               if (!document.querySelector('[data-slot="profile-drag-preview"]')) return null;
               if (getComputedStyle(tab).transform !== "none") return null;
               const rect = tab.getBoundingClientRect();
               return { x: Math.round(rect.left + rect.width / 2), y: Math.round(rect.top + rect.height / 2) };`,
              [`[data-profile-group-drop="${group.id}"]`],
            ),
          { description: "the group tab at rest" },
        );
        await pointer(app, [move(tab, 300)]);
        await waitForSelector(
          app,
          `[data-profile-group-drop="${group.id}"][data-drop-state="target"]`,
        );
        await app.capture("grid-drag-to-group");
        await pointer(app, [up]);
        await app.waitFor(
          async () =>
            (await app.invoke("list_browser_profiles")).find(
              ({ id }) => id === second,
            )?.group_id === group.id,
          { description: "the dropped profile is in the group" },
        );
      } finally {
        await release(app);
      }
    },
    GRID,
  );
});
