import assert from "node:assert/strict";
import { cp, mkdir, readFile, writeFile } from "node:fs/promises";
import path from "node:path";
import test from "node:test";
import en from "../../src/i18n/locales/en.json" with { type: "json" };
import { appFromEnvironment } from "../lib/app.mjs";
import { teamCloud } from "../lib/cloud.mjs";
import { TEST_BROWSER_VERSION, TEST_IDENTITY_ID } from "../lib/fixtures.mjs";
import { mcpClient } from "../lib/mcp.mjs";

const profilesDir = (app) => path.join(app.dataRoot, "data", "profiles");

/** A synced profile in both members' apps. It syncs with a stand-in, so the
 * copy is made here, while both apps are closed. */
async function share(from, to, profileId) {
  const file = path.join(profilesDir(from), profileId, "metadata.json");
  const metadata = JSON.parse(await readFile(file, "utf8"));
  await writeFile(file, JSON.stringify({ ...metadata, sync_mode: "Regular" }));
  await mkdir(profilesDir(to), { recursive: true });
  await cp(
    path.join(profilesDir(from), profileId),
    path.join(profilesDir(to), profileId),
    { recursive: true },
  );
}

async function openApi(app) {
  const settings = await app.invoke("get_app_settings");
  const saved = await app.invoke("save_app_settings", {
    settings: { ...settings, api_enabled: true, api_port: 0, api_token: null },
  });
  const port = await app.invoke("start_api_server", { port: 0 });
  return { base: `http://127.0.0.1:${port}`, token: saved.api_token };
}

test("an owner sets a member's rules, and the member's app holds to them at once", async () => {
  const cloud = await teamCloud({ roles: { ann: "owner", bob: "member" } });
  const options = { extraEnv: cloud.env, seedDownloadedBrowser: true };
  const ann = appFromEnvironment("team-rules-ann", options);
  const bob = appFromEnvironment("team-rules-bob", options);
  try {
    await ann.start();
    const create = (name) =>
      ann.invoke("create_browser_profile_new", {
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
    const shop = await create("Shared Shop");
    const vault = await create("Hidden Vault");
    await ann.close();
    await share(ann, bob, shop.id);
    await share(ann, bob, vault.id);
    await Promise.all([ann.start(), bob.start()]);
    for (const [app, code] of [
      [ann, "ann"],
      [bob, "bob"],
    ]) {
      await app.invoke("cloud_exchange_device_code", { code });
      await app.waitForText(en.paidWelcome.body);
      await app.clickText(en.paidWelcome.later, { roles: ["button"] });
    }
    const named = async (app) =>
      (await app.invoke("list_browser_profiles")).map((item) => item.name);
    assert.deepEqual((await named(bob)).sort(), [
      "Hidden Vault",
      "Shared Shop",
    ]);
    assert.equal(await bob.invoke("get_team_rights"), null);

    // Ann refuses Bob some rights on one profile, and hides the other.
    await ann.clickSelector(`[aria-label="${en.rail.account}"]`);
    await ann.clickText(en.account.tabs.teamAccess, { roles: ["tab"] });
    await ann.clickSelector('[data-member="user-bob"] button');
    const rule = (n) => `[data-slot="team-rule"]:nth-of-type(${n})`;
    const addRule = async (n, place, rights) => {
      await ann.clickSelector('[data-testid="team-rule-add"]');
      await ann.clickSelector(`${rule(n)} [data-slot="team-rule-place"]`);
      await ann.clickText(place, { roles: ["option"] });
      // The list goes away with a motion, over the rights it covered.
      await ann.waitFor(
        () => ann.execute(`return !document.querySelector('[role="option"]');`),
        { description: "the list of places closed" },
      );
      for (const right of rights)
        await ann.clickSelector(`${rule(n)} [data-right="${right}"]`);
    };
    // The heading is the first block of the editor.
    await addRule(2, "Shared Shop", [
      "start",
      "edit",
      "delete",
      "cookies",
      "takeOut",
    ]);
    await addRule(3, "Hidden Vault", ["see"]);
    await ann.capture("rules-editor");
    await ann.clickSelector('[data-testid="team-access-save"]');
    await ann.waitForText(en.teamAccess.saved);
    const sent = cloud.calls.find((call) => call.path.endsWith("/rules"));
    assert.deepEqual(sent.body.rules, [
      {
        scope: "profile",
        id: shop.id,
        allow: [],
        deny: ["start", "edit", "delete", "cookies", "takeOut"],
      },
      { scope: "profile", id: vault.id, allow: [], deny: ["see"] },
    ]);

    // Bob's app hears of it, hides one profile and offers less on the other.
    const row = (id) => `[data-table-row="${id}"]`;
    const shows = (selector) =>
      bob.execute("return Boolean(document.querySelector(arguments[0]));", [
        selector,
      ]);
    await bob.waitFor(async () => !(await shows(row(vault.id))), {
      description: "the hidden profile leaves the table",
    });
    await bob.waitFor(
      () =>
        bob.execute(
          "return document.querySelector(arguments[0])?.disabled === true;",
          [`[data-launch-control="${shop.id}"]`],
        ),
      { description: "Bob cannot launch the profile" },
    );
    await bob.execute(
      `document.querySelector(arguments[0]).dispatchEvent(
         new MouseEvent("contextmenu", { bubbles: true, clientX: 200, clientY: 200 }),
       );`,
      [row(shop.id)],
    );
    const menu = await bob.waitFor(
      () =>
        bob.execute(
          `return document.querySelector('[data-slot="profile-row-menu"]')?.innerText ?? null;`,
        ),
      { description: "the row menu" },
    );
    assert.ok(menu.includes(en.profileTable.menu.openDetails));
    for (const label of [
      en.profileTable.menu.moveToTrash,
      en.profileTable.menu.moveToGroup,
      en.profileInfo.duplicate,
    ])
      assert.ok(!menu.includes(label), label);
    await bob.capture("ruled-row-menu");
    await bob.pressShortcut({ key: "Escape" });

    // What is not offered is refused too.
    const profile = (await bob.invoke("list_browser_profiles"))[0];
    assert.equal(profile.id, shop.id);
    const refused = async (command, args, right) => {
      const error = await bob.invokeError(command, args);
      assert.match(error, /"code":"TEAM_RIGHT_DENIED"/, command);
      assert.match(error, new RegExp(`"right":"${right}"`), command);
    };
    const profileId = shop.id;
    await refused("launch_browser_profile", { profile, url: null }, "start");
    await refused("rename_profile", { profileId, newName: "Mine" }, "edit");
    await refused("delete_profile", { profileId }, "delete");
    await refused(
      "export_profile_cookies",
      { profileId, format: "json" },
      "cookies",
    );
    await refused("clone_profile", { profileId, name: "Copy" }, "takeOut");
    await refused(
      "set_profile_sync_mode",
      { profileId, syncMode: "Disabled" },
      "delete",
    );
    await refused(
      "update_profile_note",
      { profileId: vault.id, note: "x" },
      "see",
    );

    const { base, token } = await openApi(bob);
    const mcp = await mcpClient(base, token, shop.id);
    const listed = await mcp.toolJson("list_profiles", {});
    assert.ok(!JSON.stringify(listed).includes("Hidden Vault"));
    const run = await mcp.toolError("run_profile", {});
    assert.match(run.message, /TEAM_RIGHT_DENIED/);
    const api = (method, route, body) =>
      fetch(`${base}/v1${route}`, {
        method,
        headers: {
          authorization: `Bearer ${token}`,
          "content-type": "application/json",
        },
        body: body && JSON.stringify(body),
      });
    const deleted = await api("DELETE", `/profiles/${shop.id}`);
    assert.equal(deleted.status, 403);
    assert.equal((await deleted.json()).params.right, "delete");
    assert.equal((await api("GET", `/profiles/${vault.id}`)).status, 403);
    assert.equal((await api("GET", `/profiles/${shop.id}`)).status, 200);
    const made = await api("POST", "/groups", { name: "Bob's group" });
    assert.ok(made.ok, `a right no rule speaks about stays: ${made.status}`);

    // Without rules, everything is as before.
    await ann.clickSelector('[data-member="user-bob"] button');
    for (const name of ["Hidden Vault", "Shared Shop"])
      await ann.clickSelector(
        `[aria-label="${en.teamAccess.rules.removeAria.replace("{{place}}", name)}"]`,
      );
    await ann.clickSelector('[data-testid="team-access-save"]');
    await bob.waitFor(() => shows(row(vault.id)), {
      description: "the profile comes back",
    });
    assert.equal(await bob.invoke("get_team_rights"), null);
  } finally {
    cloud.finishUploads();
    await Promise.allSettled([ann.close(), bob.close()]);
    await cloud.close();
  }
});
