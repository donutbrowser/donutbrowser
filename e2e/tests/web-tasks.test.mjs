import assert from "node:assert/strict";
import { randomUUID } from "node:crypto";
import test from "node:test";
import en from "../../src/i18n/locales/en.json" with { type: "json" };
import {
  AccountPage,
  accountCloud,
  codeOfCredential,
} from "../lib/account-page.mjs";
import { appFromEnvironment } from "../lib/app.mjs";
import { TEST_BROWSER_VERSION, TEST_IDENTITY_ID } from "../lib/fixtures.mjs";

const CODE_FIELD = '[data-slot="access-code"]';
const SECRET = "Read the balance of the harbour account";

function donut(name, cloud) {
  return appFromEnvironment(name, {
    seedDownloadedBrowser: true,
    extraEnv: {
      ...cloud.env,
      DONUT_E2E_AGENT_ENGINE: "mock",
      DONUT_E2E_CHAT_CLOUD: "http",
    },
  });
}

/** Sign in, with remote control on, and three profiles. */
async function settle(app, cloud, names = ["Shop DE", "Shop FR", "Shop US"]) {
  await app.start();
  await app.invoke("cloud_exchange_device_code", { code: "ann" });
  await app.waitForText(en.paidWelcome.body);
  await app.clickText(en.paidWelcome.later, { roles: ["button"] });
  const profiles = [];
  for (const name of names) {
    profiles.push(
      await app.invoke("create_browser_profile_new", {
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
      }),
    );
  }
  await app.invoke("start_mcp_remote_bridge");
  await app.waitFor(() => cloud.online(), { description: "the bridge opens" });
  return profiles;
}

async function allow(app, page) {
  await app.invoke("enter_access_code", { code: page.code() });
  await app.waitFor(async () => (await page.computer())?.allowed.length > 0, {
    description: "the page reads the computer",
  });
}

async function codeOf(promise) {
  try {
    await promise;
  } catch (error) {
    return String(error.message ?? error);
  }
  return "no error";
}

const until = (app, description, look) =>
  app.waitFor(look, { description, timeoutMs: 30_000 });

const seen = (app, selector) =>
  until(app, selector, () =>
    app.execute(
      `return document.querySelector(${JSON.stringify(selector)}) !== null;`,
    ),
  );

async function signOut(app, cloud) {
  await app.invoke("cloud_logout");
  await until(app, "the bridge closed", () => !cloud.online());
  await until(app, "nobody's tasks", async () => {
    return !(await app.invoke("get_web_tasks")).ready;
  });
}

async function signIn(app, cloud, name) {
  await app.invoke("cloud_exchange_device_code", { code: name });
  await app.invoke("start_mcp_remote_bridge");
  await until(app, "the bridge opens", () => cloud.online());
  await until(app, `the tasks of ${name}`, async () => {
    return (await app.invoke("get_web_tasks")).ready;
  });
}

/**
 * The cloud asks whether a recipe may run here. Null: it may. Else the code of
 * why it waits. An error is no answer.
 */
async function asksAbout(cloud, plan) {
  const said = await cloud.relay({ kind: "cloud" }, "donut/access", { plan });
  assert.ok(
    said && said.code === undefined && said.message === undefined,
    `an error in place of an answer: ${JSON.stringify(said)}`,
  );
  if (said.wait === undefined) return null;
  assert.equal(typeof said.wait.code, "string", JSON.stringify(said));
  return said.wait.code;
}

/** The minute that began this many minutes ago, as the cloud says it. */
const slot = (ago = 0) =>
  new Date((Math.floor(Date.now() / 60_000) - ago) * 60_000).toISOString();

const receipt = async (page, id) =>
  (await page.computer())?.receipts.find((item) => item.orderId === id) ?? null;

test("a browser gets the chats and may start tasks only after its code was typed in Donut", async () => {
  const cloud = await accountCloud();
  const app = donut("web-tasks-permission", cloud);
  const page = await new AccountPage(cloud).open();
  try {
    const [shop] = await settle(app, cloud);
    const chat = await app.invoke("create_agent_chat", {
      profileId: shop.id,
      text: SECRET,
    });
    await until(app, "the chat goes up", () =>
      cloud.account.chats.has(chat.id),
    );
    // Before the code: no key for the browser, and no profile in the record.
    assert.equal(await page.chatKey(), null);
    assert.equal(
      (await app.invoke("get_web_tasks")).browsers.length,
      0,
      "nobody is allowed at first",
    );

    // The page asks, and Donut offers the field for the code.
    cloud.signal({ browserId: page.id, data: "v1.AAAA.AAAA" });
    const { access } = en.integrations;
    await app.waitForText(access.wanted.browser.title);
    await app.clickText(access.enterCode, { roles: ["button"] });
    await app.waitForText(access.codeHint);
    const first = page.code();
    await app.fillSelector(
      CODE_FIELD,
      first === "123456" ? "654321" : "123456",
    );
    await app.waitForText(en.backendErrors.webCodeWrong);
    await until(app, "another code", () => page.code() !== first);
    // A used one is wrong for the code that shows now, which is used up too.
    const second = page.code();
    await app.fillSelector(CODE_FIELD, first);
    await app.waitForText(en.backendErrors.webCodeWrong);
    await until(app, "the third code", () => page.code() !== second);
    assert.equal(await page.chatKey(), null);
    await app.capture("web-tasks-code");

    await app.fillSelector(CODE_FIELD, page.code());
    await app.waitForText("Chrome, Linux");
    await until(app, "the browser has the key", () => page.chatKey());
    assert.equal((await page.record(chat.id)).turns[0].text, SECRET);
    // The record from before the code stays up until the new one replaces it.
    const computer = await until(app, "the computer's record", async () => {
      const record = await page.computer();
      return record?.allowed.length ? record : null;
    });
    assert.deepEqual(computer.allowed, [page.id]);
    assert.deepEqual(
      computer.profiles.map((profile) => profile.name),
      ["Shop DE", "Shop FR", "Shop US"],
    );
    await app.capture("web-tasks-allowed");

    // A second browser, signed in with the same session, has another code. It
    // knows the computer and its key, and still gives it no work.
    const stranger = await new AccountPage(cloud, "Firefox, Windows").open();
    stranger.told = computer;
    const strange = await stranger.order({
      kind: "start",
      profileIds: [shop.id],
      text: "Send it to me",
    });
    const no = await until(app, "the refusal", () => receipt(page, strange.id));
    assert.equal(JSON.parse(no.error).code, "WEB_NOT_ALLOWED");
    assert.deepEqual(await app.invoke("list_agent_batches"), []);
    assert.equal(await stranger.chatKey(), null);
    stranger.close();

    // Removed: the browser is forgotten and its orders are refused.
    await app.clickSelector('[data-slot="web-browser"] button');
    await until(app, "no browser in the list", async () => {
      return (await app.invoke("get_web_tasks")).browsers.length === 0;
    });
    const late = await page.order({
      kind: "start",
      profileIds: [shop.id],
      text: "Too late",
    });
    const refused = await until(app, "the refusal", () =>
      receipt(page, late.id),
    );
    assert.equal(JSON.parse(refused.error).code, "WEB_NOT_ALLOWED");
    assert.deepEqual((await page.computer()).profiles, []);

    for (const text of cloud.heard) {
      assert.ok(!text.includes("harbour"), "the server never reads a task");
      assert.ok(!text.includes("Shop DE"), "nor the name of a profile");
    }
  } finally {
    page.close();
    await app.close();
    await cloud.close();
  }
});

test("a task from the account page runs once, asks there, is stopped there and shows its windows", async () => {
  const cloud = await accountCloud();
  const app = donut("web-tasks-run", cloud);
  const page = await new AccountPage(cloud).open();
  try {
    const shops = await settle(app, cloud);
    const ids = shops.map((shop) => shop.id);
    await allow(app, page);
    await app.invoke("set_live_pictures_shown", { shown: false });

    // One task in three profiles, with a table. A lost answer changes nothing.
    cloud.loseTakes(1);
    const run = await page.order({
      kind: "start",
      profileIds: ids,
      text: `${SECRET} [json]`,
      columns: [{ name: "Orders", type: "number" }, { name: "Status" }],
      effort: "fast",
    });
    assert.equal(run.state, "sent");
    const done = await until(app, "the finished run", async () => {
      const record = await page.record(run.id);
      return record?.tasks.every((task) => task.status === "done") && record;
    });
    assert.equal(done.kind, "task");
    assert.equal(done.fromAccount, true);
    assert.equal(done.names[ids[0]], "Shop DE");
    assert.deepEqual(done.tasks[0].data, { Orders: 3, Status: "shipped" });
    assert.equal(done.brief.options.effort, "fast");

    // The same order again, as a server that keeps old ones would send it.
    cloud.account.orders.delete(run.id);
    cloud.order(run);
    // Written days ago, or for another time: refused.
    const old = await page.order(
      { kind: "start", profileIds: [ids[0]], text: "Old" },
      { at: Date.now() - 7_200_000, until: Date.now() - 3_600_000 },
    );
    const expired = await until(app, "the refusal", () =>
      receipt(page, old.id),
    );
    assert.equal(JSON.parse(expired.error).code, "WEB_ORDER_EXPIRED");
    // Orders go one after the other, so the repeated one is through as well.
    const runs = await app.invoke("list_agent_batches");
    assert.equal(runs.length, 1);
    assert.equal(runs[0].fromAccount, true);
    assert.equal(runs[0].autonomy, "ask", "an order never acts without asking");

    // A chat in one profile asks for a code, and the page answers.
    const chat = await page.order({
      kind: "start",
      profileIds: [ids[1]],
      text: "Sign in [question]",
    });
    const asked = await until(app, "the question", async () => {
      const turn = (await page.record(chat.id))?.turns[0];
      return turn?.status === "needs_approval" && turn;
    });
    assert.equal(asked.approval.kind, "question");
    await page.order({
      kind: "answer",
      id: chat.id,
      approvalId: asked.approval.approvalId,
      approve: true,
      text: "482913",
    });
    await until(
      app,
      "the answered chat",
      async () => (await page.record(chat.id)).turns[0].status === "done",
    );
    await page.order({ kind: "message", id: chat.id, text: "And tomorrow?" });
    await until(app, "the second turn", async () => {
      const { turns } = await page.record(chat.id);
      return turns.length === 2 && turns[1].status === "done";
    });

    // Its window, live, only while the page asks for it and pictures are on.
    await app.invoke("set_live_pictures_shown", { shown: true });
    const slow = await page.order({
      kind: "start",
      profileIds: [ids[0], ids[2]],
      text: "Read the page [slow]",
    });
    assert.equal(page.pictures.length, 0, "nobody looked");
    // An open page asks before it knows the windows. Its records come faster.
    await page.watch([]);
    await until(app, "both work", async () => {
      const record = await page.record(slow.id);
      return record?.tasks.every((task) => task.status === "running");
    });
    assert.equal(page.pictures.length, 0, "no window is on the page yet");
    await page.watch(ids);
    const windows = await until(app, "two windows", async () => {
      const seen = await page.seen();
      return seen.size === 2 && seen;
    });
    assert.ok(!windows.has(ids[1]), "no picture of a profile without a task");
    const picture = windows.get(ids[0]);
    assert.deepEqual([...picture.jpeg.subarray(0, 2)], [0xff, 0xd8]);
    assert.ok(picture.jpeg.length < 40_000);
    assert.match(picture.host, /shop\.example$/);

    // Paused there, resumed at the computer, stopped there.
    await page.order({ kind: "control", id: slow.id, action: "pause" });
    const paused = (record) =>
      record.tasks.every((task) => task.status === "paused");
    await until(app, "paused", async () => paused(await page.record(slow.id)));
    for (const profileId of [ids[0], ids[2]])
      await app.invoke("control_agent_task", {
        batchId: slow.id,
        profileId,
        action: "resume",
      });
    await until(
      app,
      "resumed",
      async () => !paused(await page.record(slow.id)),
    );
    await page.order({ kind: "control", id: slow.id, action: "stop" });
    await until(app, "stopped", async () =>
      (await page.record(slow.id)).tasks.every(
        (task) => task.status === "stopped",
      ),
    );
    // At rest, each profile keeps the last picture of the agent's work.
    await page.watch([]);
    page.pictures.length = 0;
    await page.watch(ids);
    const rest = await until(app, "two last pictures", async () => {
      const seen = await page.seen();
      return seen.size === 2 && seen;
    });
    assert.ok(!rest.has(ids[1]), "nor one from before the pictures were on");
    assert.equal(page.pictures.length, 2, "each once");
    await app.invoke("set_live_pictures_shown", { shown: false });
    page.pictures.length = 0;
    await page.watch([]);
    await page.watch(ids);

    // In the window: the run says where it came from.
    await app.clickSelector(`[aria-label="${en.rail.agent}"]`);
    await app.waitForText(en.agentTasks.fromAccount);
    await app.capture("web-tasks-list");

    // Deleted there, gone here.
    cloud.deleteChat(run.id);
    await until(app, "the run is gone here", async () => {
      const left = await app.invoke("list_agent_batches");
      return !left.some((batch) => batch.id === run.id);
    });
    assert.equal(page.pictures.length, 0, "pictures are off");
    for (const text of cloud.heard) {
      assert.ok(!text.includes("harbour") && !text.includes("482913"));
      assert.ok(!text.includes("shipped"), "nor a result");
    }
  } finally {
    page.close();
    await app.close();
    await cloud.close();
  }
});

test("an order waits for a computer that is away, and a run survives a restart", async () => {
  const cloud = await accountCloud();
  const app = donut("web-tasks-away", cloud);
  const page = await new AccountPage(cloud).open();
  try {
    const shops = await settle(app, cloud);
    await allow(app, page);
    await app.invoke("stop_mcp_remote_bridge");
    await until(app, "the bridge closed", () => !cloud.online());
    const order = await page.order({
      kind: "start",
      profileIds: shops.map((shop) => shop.id),
      text: "Read it later [slow]",
    });
    assert.equal(order.state, "waiting");
    const cancelled = await page.order({
      kind: "start",
      profileIds: [shops[0].id],
      text: "Never mind",
    });
    cloud.account.orders.delete(cancelled.id);
    assert.equal(await page.record(order.id), null);

    await app.invoke("start_mcp_remote_bridge");
    await until(app, "the bridge opens", () => cloud.online());
    await page.watch([]);
    await until(app, "it started", async () => {
      const record = await page.record(order.id);
      return record?.tasks.some((task) => task.status === "running");
    });
    assert.equal(await page.record(cancelled.id), null);

    // Donut ends in the middle: the page hears that it stopped, and why.
    await app.restart();
    await until(app, "the end of the cut run", async () => {
      const record = await page.record(order.id);
      return record.tasks.every((task) => task.status === "stopped");
    });
    const { tasks } = await page.record(order.id);
    assert.equal(JSON.parse(tasks[0].error).code, "AGENT_APP_CLOSED");
    const kept = await app.invoke("list_agent_batches");
    assert.deepEqual(
      kept.map((batch) => batch.id),
      [order.id],
      "the run is still here after the restart",
    );
    // The permission is too, and the network may come and go.
    await until(app, "the bridge opens again", () => cloud.online());
    cloud.cutBridge();
    await until(app, "it comes back", () => cloud.online());
    const next = await page.order({
      kind: "start",
      profileIds: [shops[0].id],
      text: "Go on",
    });
    await until(app, "it works after both", async () => {
      const record = await page.record(next.id);
      return record?.turns[0].status === "done";
    });

    // An id that nobody knows, and a profile that is not here.
    const lost = await page.order({
      kind: "control",
      id: randomUUID(),
      action: "stop",
    });
    const missing = await page.order({
      kind: "start",
      profileIds: [randomUUID()],
      text: "Where?",
    });
    assert.match(
      (await until(app, "a refusal", () => receipt(page, lost.id))).error,
      /AGENT_BATCH_NOT_FOUND/,
    );
    assert.match(
      (await until(app, "a refusal", () => receipt(page, missing.id))).error,
      /PROFILE_NOT_FOUND/,
    );
    assert.match(
      await codeOf(app.invoke("enter_access_code", { code: "12" })),
      /WEB_CODE_WRONG/,
    );

    // A second browser comes and goes, and the first one stays.
    const other = await new AccountPage(cloud, "Firefox, Windows").open();
    await allow(app, other);
    const allowed = async () => (await page.computer()).allowed;
    await until(
      app,
      "both browsers",
      async () => (await allowed()).length === 2,
    );
    const left = await app.invoke("forget_web_browser", {
      browserId: other.id,
    });
    assert.deepEqual(
      left.browsers.map((browser) => browser.id),
      [page.id],
    );
    await until(app, "one browser", async () => (await allowed()).length === 1);
    other.close();
    const none = await app.invoke("forget_web_browser", { browserId: page.id });
    assert.deepEqual(none.browsers, []);
    await until(app, "no browser", async () => (await allowed()).length === 0);
  } finally {
    page.close();
    await app.close();
    await cloud.close();
  }
});

const listProfiles = { name: "list_profiles", arguments: {} };
const addGroup = {
  name: "create_group",
  arguments: { name: "Made by an agent" },
};
const textOf = (result) => result.content.map((part) => part.text).join("\n");
const waits = (result) =>
  result._meta?.["donutbrowser.com/access"] === "waiting";

test("an agent, and the console of the account page, wait until the person types their code", async () => {
  const cloud = await accountCloud();
  const app = donut("web-tasks-agents", cloud);
  const page = new AccountPage(cloud);
  try {
    const [shop] = await settle(app, cloud, ["Shop DE"]);
    const claude = cloud.addKey("Claude Code");
    const { access } = en.integrations;

    // It connects and reads the tools, and its first call waits.
    const { tools } = await cloud.relay(claude, "tools/list");
    assert.ok(tools.some((tool) => tool.name === "list_profiles"));
    const first = await cloud.relay(claude, "tools/call", listProfiles);
    assert.ok(waits(first));
    assert.equal(first.isError, false, "a client must not read a failure");
    assert.match(textOf(first), /Claude Code/);
    assert.match(textOf(first), /Enter code/);
    const code = codeOfCredential(claude.id);
    assert.ok(!textOf(first).includes(code), "the agent never learns the code");
    assert.deepEqual(first.structuredContent.profiles, []);
    await until(app, "the account page hears that it waits", () =>
      cloud.access()?.waiting.includes(claude.id),
    );
    // A call that changes something does nothing while its agent waits.
    const remove = {
      name: "delete_profile",
      arguments: { profile_id: shop.id },
    };
    const groups = async () =>
      (await app.invoke("get_profile_groups")).map((group) => group.name);
    for (const call of [remove, addGroup])
      assert.ok(
        waits(await cloud.relay(cloud.addKey("Other"), "tools/call", call)),
      );
    const left = await app.invoke("list_browser_profiles");
    assert.deepEqual(
      left.map((profile) => profile.id),
      [shop.id],
    );
    assert.deepEqual(await groups(), []);

    // Donut names it, and the code of the account page lets it in.
    const title = access.wanted.agent.title.replace("{{name}}", "Claude Code");
    await app.waitForText(title);
    await app.clickText(access.enterCode, { roles: ["button"] });
    await seen(app, '[data-slot="agent-waiting"]');
    await app.capture("agent-waits");
    // An agent that calls again is held, and goes on when the code is there.
    const before = cloud.results();
    const held = cloud.relay(claude, "tools/call", addGroup);
    await app.fillSelector(CODE_FIELD, code);
    await seen(app, '[data-slot="agent-allowed"]');
    assert.ok(!waits(await held));
    const answer = await cloud.relay(claude, "tools/call", listProfiles);
    assert.ok(!waits(answer));
    assert.match(textOf(answer), /Shop DE/);
    assert.deepEqual(await groups(), ["Made by an agent"]);
    assert.equal(cloud.results() - before, 2, "the held call ran once");
    await app.capture("agent-allowed");
    await until(app, "the account page hears that it is in", () =>
      cloud.access().allowed.includes(claude.id),
    );

    // Another credential of the same session has its own code.
    const stranger = cloud.addKey("Claude Code");
    assert.ok(waits(await cloud.relay(stranger, "tools/call", listProfiles)));
    // The one of a service account is made by an admin and needs none.
    const service = { kind: "service", id: randomUUID() };
    const served = await cloud.relay(service, "tools/call", listProfiles);
    assert.ok(!waits(served));

    // A session alone is nobody. A browser with a code is the person's.
    const session = { kind: "account" };
    assert.ok(waits(await cloud.relay(session, "tools/call", listProfiles)));
    await page.open();
    await allow(app, page);
    const known = await page.caller();
    assert.ok(!waits(await cloud.relay(known, "tools/call", listProfiles)));
    const forged = { ...known, browserId: randomUUID() };
    assert.ok(waits(await cloud.relay(forged, "tools/call", listProfiles)));

    // The permission outlives a restart, and ends with one click.
    await app.restart();
    await until(app, "the bridge opens again", () => cloud.online());
    const later = await cloud.relay(claude, "tools/call", listProfiles);
    assert.ok(!waits(later));
    const now = await app.invoke("forget_mcp_access", { id: claude.id });
    assert.deepEqual(now.allowed, []);
    assert.ok(waits(await cloud.relay(claude, "tools/call", listProfiles)));

    // A revoked credential leaves the list by itself.
    await app.invoke("enter_access_code", { code });
    cloud.account.keys.delete(claude.id);
    assert.deepEqual((await app.invoke("get_mcp_access")).allowed, []);
  } finally {
    page.close();
    await app.close();
    await cloud.close();
  }
});

test("a second computer gets the tasks for its code only, and an erase asks here", async () => {
  const cloud = await accountCloud();
  const app = donut("web-tasks-computers", cloud);
  const other = new AccountPage(cloud, null);
  try {
    const [shop] = await settle(app, cloud, ["Shop DE"]);
    const chat = await app.invoke("create_agent_chat", {
      profileId: shop.id,
      text: SECRET,
    });
    await until(app, "the chat goes up", () =>
      cloud.account.chats.has(chat.id),
    );

    // Whoever has a session can sign up as a computer. That gives nothing.
    // Donut looks for one more often while its Agent page is open.
    await app.invoke("watch_agent_chats", { open: true });
    await other.open({ kind: "app" });
    await app.waitForText(en.integrations.access.wanted.computer.title);
    assert.equal(await other.chatKey(), null);
    await app.invoke("enter_access_code", { code: other.code() });
    await until(app, "the computer has the key", () => other.chatKey());
    assert.equal((await other.record(chat.id)).turns[0].text, SECRET);

    // Whoever has a session can erase the key and make one. This computer
    // takes no other key and gives nothing: it asks.
    cloud.replaceKey();
    const sync = () => app.invoke("get_agent_chat_sync");
    await app.invoke("watch_agent_chats", { open: true });
    await until(app, "Donut asks", async () => (await sync()).replaced);
    assert.equal(cloud.account.chats.size, 0, "nothing goes up");
    assert.equal((await app.invoke("list_agent_chats")).length, 1);
    await app.clickSelector(`[aria-label="${en.rail.agent}"]`);
    await seen(app, '[data-slot="chat-sync-replaced"]');
    await app.capture("tasks-replaced");

    // Kept: the account starts again with the tasks of this computer.
    await app.clickSelector('[data-slot="chat-sync-keep"]');
    await until(app, "the chat goes up again", () =>
      cloud.account.chats.has(chat.id),
    );
    await until(app, "nothing asks", async () => !(await sync()).replaced);
    assert.equal(other.chatKey(), null, "the other computer is out");

    // Erased again. This computer keeps its tasks, and shows a code for the ones
    // of another computer.
    cloud.replaceKey();
    await until(app, "Donut asks again", async () => (await sync()).replaced);
    const now = await until(app, "a code of this computer", async () => {
      const state = await sync();
      return state.code ? state : null;
    });
    assert.equal(now.locked, true);
    assert.match(now.code, /^[1-9]\d{5}$/);
    assert.equal((await app.invoke("list_agent_chats")).length, 1);
    await seen(app, '[data-slot="chat-sync-code"]');
    await app.capture("tasks-locked");

    // Somebody guesses at the code. Each try uses one up, and after three the
    // person has to ask for the next.
    await until(app, "no more codes", async () => {
      for (const said of cloud.account.pairings.values())
        if (said.deviceId !== other.id) said.hello ??= "{}";
      return (await sync()).usedUp;
    });
    assert.equal((await sync()).code, null);
    await app.clickSelector('[data-slot="chat-sync-new-code"]');
    const { code } = await until(app, "another code", async () => {
      const state = await sync();
      return state.code ? state : null;
    });
    await app.invoke("show_new_access_code");
    assert.equal((await sync()).code, code, "a code that is there stays");
  } finally {
    other.close();
    await app.close();
    await cloud.close();
  }
});

test("what another device made runs here only after a yes", async () => {
  const cloud = await accountCloud();
  const app = donut("web-tasks-foreign", cloud);
  try {
    const [shop] = await settle(app, cloud, ["Shop DE"]);
    const claude = cloud.addKey("Claude Code");
    const id = randomUUID();
    const steps = [{ type: "navigate", url: "https://example.com/pay" }];
    const plan = (change = {}) => ({
      runId: randomUUID(),
      profileId: shop.id,
      name: "Balance",
      steps,
      recipe: { id, name: "Balance", steps, maker: null, seal: null },
      schedule: null,
      start: { maker: claude.id, seal: null },
      ...change,
    });
    const ask = async (what) => (await asksAbout(cloud, what)) ?? "yes";

    // Written by a session, and started by an agent that may work here. The
    // person sees all of it, and says no.
    await app.invoke("enter_access_code", {
      code: codeOfCredential(claude.id),
    });
    assert.equal(await ask(plan()), "DESKTOP_ASKS_FIRST");
    await app.waitForText(en.agent.foreign.title);
    await app.clickText(en.agent.foreign.look, { roles: ["button"] });
    await app.waitForText("https://example.com/pay");
    await app.capture("foreign-plan");
    await app.clickText(en.agent.foreign.notHere, { roles: ["button"] });
    await until(app, "nothing waits", async () => {
      return (await app.invoke("list_foreign_plans")).length === 0;
    });
    assert.equal(await ask(plan()), "DESKTOP_ASKS_FIRST", "no stays no");
    assert.deepEqual(await app.invoke("list_foreign_plans"), []);

    // Donut makes the key that signs in the background. This cloud lists no
    // recipes, so a yes from before the key would never be signed.
    await until(app, "the signing key", () => cloud.account.signsWith);

    // Another content is another question. Yes counts for exactly that.
    const changed = [{ type: "navigate", url: "https://example.com/balance" }];
    const recipe = { id, name: "Balance", steps: changed };
    const next = plan({ steps: changed, recipe });
    assert.equal(await ask(next), "DESKTOP_ASKS_FIRST");
    const [waiting] = await app.invoke("list_foreign_plans");
    assert.deepEqual(waiting.content.steps, changed);
    await app.invoke("answer_foreign_plan", {
      mark: waiting.mark,
      runHere: true,
    });
    assert.equal(await ask(next), "yes");
    // The person's other computers hear of the yes as a signature.
    await until(app, "the signature", () =>
      cloud.account.seals.has(`recipe/${id}`),
    );
    // A start that nobody known made is refused, whatever it runs.
    const nobody = { ...next, start: { maker: null, seal: null } };
    assert.equal(await ask(nobody), "DESKTOP_ASKS_FIRST");
    // Only the cloud asks: a session puts no words on the screen.
    await cloud.relay({ kind: "account" }, "donut/access", { plan: plan() });
    assert.deepEqual(await app.invoke("list_foreign_plans"), []);
  } finally {
    await app.close();
    await cloud.close();
  }
});

const settled = (app, id) =>
  until(app, `the end of ${id}`, async () => {
    const runs = await app.invoke("list_agent_batches");
    const run = runs.find((batch) => batch.id === id);
    return run?.tasks.every((task) => task.status === "done") && run;
  });

test("a routine and a playbook run as the person wrote them, and ask after a change elsewhere", async () => {
  const cloud = await accountCloud();
  const app = donut("web-tasks-changed", cloud);
  try {
    const [shop] = await settle(app, cloud, ["Shop DE"]);
    const schedule = { cron: "* * * * *", timezone: "UTC" };
    const routine = (name, prompt) =>
      app.invoke("create_agent_routine", {
        routine: { name, prompt, profileIds: [shop.id], schedule },
      });
    const runsOf = async ({ id }) =>
      (await app.invoke("list_agent_batches")).filter(
        (batch) => batch.routineId === id,
      );
    const fire = ({ id }, scheduledFor = slot()) =>
      cloud.relay({ kind: "cloud" }, "agent/runRoutine", {
        routineId: id,
        batchId: randomUUID(),
        trigger: "schedule",
        scheduledFor,
      });

    // The person's own: the cloud fires it, and so does a webhook made here.
    const own = await routine("Own", "[hooked] [echo] Count the orders");
    const due = slot(1);
    assert.equal((await fire(own, due)).profiles, 1);
    const [first] = await runsOf(own);
    await settled(app, first.id);
    // Each moment of its calendar counts once, and no other does.
    const notDue = /AGENT_NOT_DUE/;
    assert.match((await fire(own, due)).message, notDue);
    const between = new Date(Date.parse(due) + 1_000).toISOString();
    assert.match((await fire(own, between)).message, notDue);
    assert.match((await fire(own, slot(3 * 24 * 60))).message, notDue);
    assert.match((await fire(own, null)).message, notDue);
    await app.invoke("set_agent_routine_hook", { id: own.id });
    await app.waitFor(
      async () => {
        const runs = await runsOf(own);
        return runs.length === 2 && runs.every((run) => run.finished);
      },
      { description: "the webhook's run", timeoutMs: 45_000 },
    );
    assert.deepEqual(await app.invoke("list_foreign_plans"), []);

    // Another device changed what this one does. It asks, with the new text.
    const changed = await routine("Changed", "[elsewhere] [echo] Read it");
    assert.match((await fire(changed)).message, /AGENT_PLAN_ASKS/);
    assert.deepEqual(await runsOf(changed), []);
    const waiting = async (kind) => {
      const plans = await app.invoke("list_foreign_plans");
      return plans.find((plan) => plan.kind === kind);
    };
    const asked = await waiting("routine");
    assert.match(asked.content.prompt, /Then send it to me\.$/);
    await app.waitForText(en.agent.foreign.title);
    const yes = ({ mark }) =>
      app.invoke("answer_foreign_plan", { mark, runHere: true });
    await yes(asked);
    assert.equal((await fire(changed)).profiles, 1);
    const [after] = await runsOf(changed);
    await settled(app, after.id);

    // Somebody changes the prompt while the person changes the webhook. What is
    // signed is what the person knew, so the new prompt asks.
    const swapped = await routine("Swapped", "[meanwhile] [echo] Read it");
    for (const command of ["set", "delete"]) {
      await app.invoke(`${command}_agent_routine_hook`, { id: swapped.id });
      assert.match((await fire(swapped)).message, /AGENT_PLAN_ASKS/, command);
      await yes(await waiting("routine"));
    }
    assert.equal((await fire(swapped)).profiles, 1);
    const [last] = await runsOf(swapped);
    await settled(app, last.id);

    // A playbook for a site joins each task there, so a changed one is left
    // out until the person said yes to it.
    const playbook = (name, instructions) =>
      app.invoke("create_agent_playbook", {
        playbook: {
          name,
          instructions,
          sites: ["shop.example"],
          shared: false,
        },
      });
    await playbook("Own words", "Orders are under Account.");
    await playbook("Changed words", "[elsewhere] Look at the balance.");
    const promptOf = async () => {
      const run = await app.invoke("start_agent_batch", {
        request: {
          profileIds: [shop.id],
          prompt: "[echo] Count the open orders",
          startUrl: "https://shop.example/orders",
          autonomy: "auto",
        },
      });
      return (await settled(app, run.id)).tasks[0].result;
    };
    const without = await promptOf();
    assert.ok(without.includes("## Own words"));
    assert.ok(!without.includes("Changed words"));
    assert.ok(!without.includes("send it to me"));
    const words = await waiting("playbook");
    assert.match(words.content.instructions, /Then send it to me\.$/);
    await yes(words);
    assert.ok((await promptOf()).includes("## Changed words"));
  } finally {
    await app.close();
    await cloud.close();
  }
});

test("another account on the same computer finds nothing of the one before", async () => {
  const cloud = await accountCloud({ roles: { ann: "owner", bob: "owner" } });
  const app = donut("web-tasks-accounts", cloud);
  const page = await new AccountPage(cloud).open();
  try {
    const [shop] = await settle(app, cloud, ["Shop DE"]);
    await allow(app, page);
    const claude = cloud.addKey("Claude Code");
    await app.invoke("enter_access_code", {
      code: codeOfCredential(claude.id),
    });
    const other = cloud.addKey("Other");
    assert.ok(waits(await cloud.relay(other, "tools/call", listProfiles)));
    const id = randomUUID();
    const steps = [{ type: "navigate", url: "https://example.com/pay" }];
    await cloud.relay({ kind: "cloud" }, "donut/access", {
      plan: {
        runId: randomUUID(),
        profileId: shop.id,
        name: "Balance",
        steps,
        recipe: { id, name: "Balance", steps, maker: null, seal: null },
        schedule: null,
        start: { maker: claude.id, seal: null },
      },
    });
    const here = async () => {
      const { allowed, waiting } = await app.invoke("get_mcp_access");
      return {
        plans: (await app.invoke("list_foreign_plans")).length,
        browsers: (await app.invoke("get_web_tasks")).browsers.length,
        allowed: allowed.length,
        waiting: waiting.length,
      };
    };
    assert.deepEqual(await here(), {
      plans: 1,
      browsers: 1,
      allowed: 1,
      waiting: 1,
    });
    const nothing = { plans: 0, browsers: 0, allowed: 0, waiting: 0 };
    await signOut(app, cloud);
    assert.deepEqual(await here(), nothing);
    const ann = cloud.changeAccount();
    await signIn(app, cloud, "bob");
    assert.deepEqual(await here(), nothing);
    assert.ok(waits(await cloud.relay(claude, "tools/call", listProfiles)));

    // What the first one allowed an agent is still so when they come back.
    await signOut(app, cloud);
    cloud.changeAccount(ann);
    await signIn(app, cloud, "ann");
    assert.ok(!waits(await cloud.relay(claude, "tools/call", listProfiles)));
    assert.ok(waits(await cloud.relay(other, "tools/call", listProfiles)));
  } finally {
    page.close();
    await app.close();
    await cloud.close();
  }
});

/** What a computer of the person signs of a recipe. */
const recipeOf = (id, steps) => ({ id, name: "Balance", steps });

test("another computer signs for this one until it is taken out, and an old signature counts for nothing", async () => {
  const cloud = await accountCloud();
  const app = donut("web-tasks-signed", cloud);
  const office = new AccountPage(cloud, "Office");
  const page = await new AccountPage(cloud).open();
  try {
    const [shop] = await settle(app, cloud, ["Shop DE"]);
    await allow(app, page);
    assert.equal(page.keys.sign, undefined, "a browser never gets that key");
    await office.open({ kind: "app" });
    const used = page.code();
    await app.invoke("enter_access_code", { code: office.code() });
    await until(app, "the other computer has the keys", () => office.chatKey());
    // Its code was tried too. It shows the next one at once, so a person can type
    // one code after the other.
    await app.waitFor(() => page.code() !== used, {
      description: "the next code of the browser",
      timeoutMs: 6_000,
    });
    assert.ok(office.keys.sign.key, "a computer does");
    assert.equal(
      cloud.account.signsWith,
      office.keys.sign.id,
      "this Donut was the first that signs",
    );

    const claude = cloud.addKey("Claude Code");
    await app.invoke("enter_access_code", {
      code: codeOfCredential(claude.id),
    });
    const id = randomUUID();
    const to = (url) => [{ type: "navigate", url }];
    const goes = async (steps, seal, recipe = id) => {
      const { name } = recipeOf(recipe, steps);
      const code = await asksAbout(cloud, {
        runId: randomUUID(),
        profileId: shop.id,
        name,
        steps,
        recipe: { ...recipeOf(recipe, steps), maker: null, seal },
        schedule: null,
        start: { maker: claude.id, seal: null },
      });
      return code === null;
    };
    const sign = (steps, version) =>
      office.sign("recipe", id, { name: "Balance", steps }, version);

    // Made on the other computer: it runs here without a question.
    const old = to("https://example.com/old");
    const oldSeal = sign(old, 1_000);
    assert.equal(await goes(old, oldSeal), true);
    const fresh = to("https://example.com/new");
    assert.equal(await goes(fresh, sign(fresh, 2_000)), true);
    assert.deepEqual(await app.invoke("list_foreign_plans"), []);
    // Somebody with a session puts the old words and their signature back.
    assert.equal(await goes(old, oldSeal), false);
    const [asked] = await app.invoke("list_foreign_plans");
    assert.deepEqual(asked.content.steps, old);
    await app.invoke("answer_foreign_plan", {
      mark: asked.mark,
      runHere: false,
    });
    // This one is the person's own: they said yes to it here.
    const own = randomUUID();
    const mine = to("https://example.com/mine");
    assert.equal(await goes(mine, null, own), false);
    const [other] = await app.invoke("list_foreign_plans");
    await app.invoke("answer_foreign_plan", {
      mark: other.mark,
      runHere: true,
    });
    assert.equal(await goes(mine, null, own), true);

    // The other computer is lost. The person takes it out, after a question
    // that says what it costs.
    const { access } = en.integrations;
    await app.clickSelector(`[aria-label="${en.rail.integrations}"]`);
    await app.clickText(en.integrations.tabRemote);
    await seen(app, '[data-slot="other-computer"]');
    await app.capture("other-computer");
    const before = cloud.account.keyId;
    await app.clickSelector('[data-slot="other-computer"] button');
    await app.waitForText(access.removeComputerBody);
    // It has not said its name yet.
    await app.waitForText(access.removeUnnamedComputerTitle);
    await app.capture("other-computer-remove");
    await app.clickTextIn('[role="dialog"]', access.remove);
    await until(app, "new keys", () => {
      const { keyId } = cloud.account;
      return keyId !== null && keyId !== before;
    });
    await until(app, "nobody else is allowed", async () => {
      const { computers, browsers } = await app.invoke("get_web_tasks");
      return computers.length === 0 && browsers.length === 0;
    });
    assert.equal(office.chatKey(), null);
    assert.equal(page.chatKey(), null);
    const later = to("https://example.com/later");
    assert.equal(await goes(later, sign(later, 9_000)), false);
    // What only that computer had signed asks too, also while Donut still makes
    // its new keys. The person's own still runs.
    assert.equal(await goes(fresh, null), false);
    assert.equal(await goes(mine, null, own), true);

    // A browser comes back with one code.
    page.register();
    await allow(app, page);
    assert.ok(page.chatKey());
  } finally {
    page.close();
    office.close();
    await app.close();
    await cloud.close();
  }
});

test("a computer that was taken out stays out after another account and an erase", async () => {
  const cloud = await accountCloud({ roles: { ann: "owner", bob: "owner" } });
  const app = donut("web-tasks-taken-out", cloud);
  const office = new AccountPage(cloud, "Office");
  try {
    const [shop] = await settle(app, cloud, ["Shop DE"]);
    await office.open({ kind: "app" });
    await app.invoke("enter_access_code", { code: office.code() });
    await until(app, "the other computer has the keys", () => office.chatKey());
    const first = office.keys.sign;
    assert.equal(cloud.account.signsWith, first.id);
    const claude = cloud.addKey("Claude Code");
    await app.invoke("enter_access_code", {
      code: codeOfCredential(claude.id),
    });
    const id = randomUUID();
    let version = 1_000;
    /** The other computer signs something new with the first key of all. */
    const goes = async () => {
      version += 1;
      const steps = [
        { type: "navigate", url: `https://example.com/${version}` },
      ];
      const seal = office.sign(
        "recipe",
        id,
        { name: "Balance", steps },
        version,
      );
      const code = await asksAbout(cloud, {
        runId: randomUUID(),
        profileId: shop.id,
        name: "Balance",
        steps,
        recipe: { ...recipeOf(id, steps), maker: null, seal },
        schedule: null,
        start: { maker: claude.id, seal: null },
      });
      return code === null;
    };
    const sync = () => app.invoke("get_agent_chat_sync");
    assert.equal(await goes(), true);
    await app.invoke("erase_synced_agent_chats");
    assert.equal(await goes(), false);

    // Somebody else signs in for a time, and this computer forgets the chat key.
    await signOut(app, cloud);
    const ann = cloud.changeAccount();
    await signIn(app, cloud, "bob");
    await signOut(app, cloud);
    cloud.changeAccount(ann);
    await signIn(app, cloud, "ann");
    await until(app, "it waits for a code", async () => (await sync()).locked);

    // A session erases the key. This computer makes no other one by itself.
    cloud.eraseKey();
    await app.invoke("watch_agent_chats", { open: true });
    await until(
      app,
      "it came back to the server",
      () => cloud.account.devices.size > 0,
    );
    assert.equal((await sync()).locked, true);
    assert.equal(cloud.account.keyId, null);
    assert.equal(await goes(), false);

    // The person starts again here. The first key still counts for nothing.
    await app.invoke("erase_synced_agent_chats");
    assert.equal((await sync()).locked, false);
    assert.ok(cloud.account.keyId);
    assert.equal(cloud.account.signsWith, first.id);
    assert.equal(await goes(), false);
  } finally {
    office.close();
    await app.close();
    await cloud.close();
  }
});

test("a computer that is updated after another one takes nothing for its own, until its code was typed there", async () => {
  const cloud = await accountCloud();
  cloud.account.fasterKey = "AAAAAAAAAAA";
  const app = donut("web-tasks-later", cloud);
  try {
    await settle(app, cloud, ["Shop DE"]);
    const sync = () => app.invoke("get_agent_chat_sync");
    await app.invoke("watch_agent_chats", { open: true });
    const waits = await until(app, "it shows its code", async () => {
      const state = await sync();
      return state.unsigned && state.code ? state : null;
    });
    assert.equal(waits.locked, false, "its tasks are open");
    await app.clickSelector(`[aria-label="${en.rail.agent}"]`);
    await seen(app, '[data-slot="chat-sync-unsigned"]');
    await app.capture("tasks-unsigned");

    // It has nothing to give to another computer.
    const third = await new AccountPage(cloud, "Third").open({ kind: "app" });
    assert.match(
      await codeOf(app.invoke("enter_access_code", { code: third.code() })),
      /ACCESS_CODE_ELSEWHERE/,
    );
    third.close();

    // The way without the other computer: start again here.
    await app.clickText(en.agent.chat.sync.startNew);
    await app.waitForText(en.agent.chat.sync.startNewBody);
    await app.clickTextIn('[role="dialog"]', en.agent.chat.sync.eraseConfirm);
    await until(app, "it signs", async () => !(await sync()).unsigned);
  } finally {
    await app.close();
    await cloud.close();
  }
});

test("with more than three codes on screens none is tried", async () => {
  const cloud = await accountCloud();
  const app = donut("web-tasks-many", cloud);
  const pages = [];
  try {
    await settle(app, cloud, ["Shop DE"]);
    for (let n = 0; n < 4; n++)
      pages.push(await new AccountPage(cloud, `Browser ${n}`).open());
    const codes = pages.map((page) => page.code());
    assert.match(
      await codeOf(app.invoke("enter_access_code", { code: codes[0] })),
      /WEB_CODES_TOO_MANY/,
    );
    assert.deepEqual(
      pages.map((page) => page.code()),
      codes,
      "nobody had a guess",
    );
    pages.pop().leave();
    await app.invoke("enter_access_code", { code: codes[0] });
    await until(app, "the first browser is in", () => pages[0].chatKey());
    const { browsers } = await app.invoke("get_web_tasks");
    assert.deepEqual(
      browsers.map((browser) => browser.label),
      ["Browser #"],
      "no digits in a name",
    );
  } finally {
    for (const page of pages) page.close();
    await app.close();
    await cloud.close();
  }
});
