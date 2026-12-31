// What each clip shows. `setup` runs at full speed before the take and sets
// the frame; `run` is the recorded timeline, in virtual milliseconds.
// `length` is the loop the take is cut to and `fade` the crossfade from its
// end back into its start. A clip that fades ends with the cursor where it
// started, so only the content changes across the seam. The frame never
// moves during a take: a pan changes every pixel of every frame, which an
// animated WebP pays for in full.

// The browser takes this one from the system, not from the page.
const SELECT_ALL = process.platform === "darwin" ? "Meta+a" : "Control+a";

const SMALL = { width: 680, height: 420 };
// The agent's pages fill a wide window. In a narrow one the page beside the
// sidebar is about 560 px, so the frame shows it larger than life.
const AGENT_PAGE = { width: 840, height: 520 };
// A task at work needs its windows side by side: the page beside the sidebar
// is as wide as the frame, and not one pixel wider.
const AGENT_WORK = { width: 1086, height: 560 };

const tile = (page, name) =>
  page.locator("[data-slot=profile-tile]", {
    has: page.locator("[data-slot=tile-name]").getByText(name, { exact: true }),
  });
const picture = (page, name) =>
  tile(page, name).locator("[data-slot=tile-picture]");
const launchButton = (page, name) =>
  tile(page, name).locator("[data-slot=tile-launch]");
const popover = (page) =>
  page.locator("[data-radix-popper-content-wrapper]").last();
const dialog = (page) => page.locator("[role=dialog]").last();

/** A line of a management table. */
const row = (page, name) => page.locator("tbody tr", { hasText: name }).first();
const checkPill = (page, name) =>
  row(page, name).locator("[data-slot=check-pill]");

/** Opens a section of a profile's info page, scrolled to one of its parts. */
async function openProfileSection(page, name, section, part) {
  await tile(page, name).locator("[data-slot=tile-name]").click();
  await page
    .locator(`[data-slot=profile-info-section][data-section=${section}]`)
    .click();
  await page.waitForTimeout(700);
  if (!part) return;
  await part(page).evaluate((el) => {
    const pane = el.closest("[data-slot=profile-info-content]");
    // Room under the last part, so any part can reach the top.
    pane.firstElementChild.style.paddingBottom = `${pane.clientHeight}px`;
    pane.scrollTop +=
      el.getBoundingClientRect().top - pane.getBoundingClientRect().top - 16;
  });
  await page.waitForTimeout(300);
}

const clearSwitch = (page) =>
  page.getByRole("switch", { name: "Clear data on close" });

/** Opens something at full speed, measures it, and closes it again. */
async function measure(page, open, target, close = "Escape") {
  await open();
  await page.waitForTimeout(900);
  const box = await target().boundingBox();
  if (close) {
    await page.keyboard.press(close);
    await page.waitForTimeout(600);
    // The control has the focus back, and would show it.
    await page.evaluate(() => document.activeElement?.blur());
    await page.waitForTimeout(200);
  }
  return box;
}

/** The top of the window at the clip's aspect. */
const topOfWindow = (take) => ({
  x: 0,
  y: 0,
  width: take.viewport.width,
  height: take.viewport.width / take.aspect,
});

/**
 * The agent's page beside its sidebar, at the clip's aspect: from its top,
 * or from `from`, moved down by `shift`, when the page is taller than the
 * frame.
 */
async function agentPage(take, from, shift = 0) {
  const pane = await take.page
    .locator('[data-slot="agent-chat"]')
    .boundingBox();
  const gutter = 14;
  const width = pane.width + gutter * 2;
  return {
    x: pane.x - gutter,
    y: from ? (await from.boundingBox()).y - gutter + shift : pane.y,
    width,
    height: width / take.aspect,
  };
}

/** The smallest box that holds every box given. */
function union(...boxes) {
  const x = Math.min(...boxes.map((b) => b.x));
  const y = Math.min(...boxes.map((b) => b.y));
  return {
    x,
    y,
    width: Math.max(...boxes.map((b) => b.x + b.width)) - x,
    height: Math.max(...boxes.map((b) => b.y + b.height)) - y,
  };
}

/**
 * A fact of a profile's tile: the cursor opens its menu and picks an option,
 * then rests where it began. The frame holds the tile and the whole menu,
 * measured before the take.
 */
function pickInTile({
  profile,
  fact,
  option,
  search,
  viewport = { width: 720, height: 560 },
}) {
  const control = (page) =>
    tile(page, profile).locator(`[data-slot=tile-${fact}]`);
  return {
    viewport,
    async setup(take) {
      const { page } = take;
      const menu = await measure(
        page,
        async () => {
          await control(page).click();
          await page.getByRole("option", { name: option }).waitFor();
        },
        () => popover(page),
      );
      const box = await tile(page, profile).boundingBox();
      take.state.rest = { x: box.x + box.width * 0.7, y: box.y + 40 };
      await take.camera(union(menu, box), { dur: 0, pad: 14 });
      await take.place(take.state.rest);
    },
    async run(take) {
      const { page } = take;
      await take.wait(500);
      await take.click(control(page), { dur: 650 });
      await take.wait(700);
      if (search) {
        await take.type(search, { cps: 9 });
        await take.wait(400);
      }
      await take.click(page.getByRole("option", { name: option }), {
        dur: 550,
      });
      await take.wait(700);
      await take.move(take.state.rest, { dur: 800, hover: false });
    },
  };
}

/** Frames a box, rests the cursor beside a control, clicks it and returns. */
function clickOnce({ open, frame, control, settle = 1300, pad = 20 }) {
  return {
    async setup(take) {
      const { page } = take;
      if (open) await open(page);
      await page.waitForTimeout(900);
      const target = await control(page).boundingBox();
      await take.camera(union(await frame(page).boundingBox(), target), {
        dur: 0,
        pad,
      });
      take.state.rest = { x: target.x - 50, y: target.y + target.height + 50 };
      await take.place(take.state.rest);
    },
    async run(take) {
      const { page } = take;
      await take.wait(500);
      await take.click(control(page), { dur: 650 });
      await take.wait(settle);
      await take.move(take.state.rest, { dur: 700, hover: false });
    },
  };
}

export const CLIPS = {
  commandPalette: {
    length: 5400,
    poster: 0.45,
    viewport: SMALL,
    async setup(take) {
      await take.camera(topOfWindow(take), { dur: 0, pad: 0 });
      take.hideCursor({ dur: 0 });
    },
    async run(take) {
      await take.wait(500);
      await take.keys("Meta+k", ["⌘", "K"]);
      await take.wait(500);
      await take.type("netw", { cps: 9 });
      await take.wait(600);
      await take.keys("Enter", ["↵"]);
      await take.wait(1200);
      await take.keys("Escape", ["esc"]);
    },
  },
  searchSyntax: {
    length: 5600,
    fade: 250,
    poster: 0.6,
    viewport: SMALL,
    async setup(take) {
      await take.camera(topOfWindow(take), { dur: 0, pad: 0 });
      take.state.rest = { x: 420, y: 200 };
      await take.place(take.state.rest);
    },
    async run(take) {
      const { page } = take;
      await take.wait(400);
      await take.click(page.getByPlaceholder(/Search profiles/), {
        dur: 600,
        at: [0.4, 0.5],
      });
      await take.wait(300);
      await take.type("proxy:none", { cps: 11 });
      await take.wait(1600);
      await take.press("Escape", { after: 300 });
      await take.keys(SELECT_ALL, [], { show: 0, after: 40 });
      await take.press("Backspace", { after: 60 });
      await take.press("Escape", { after: 60 });
      await page.evaluate(() => document.activeElement?.blur());
      await take.move(take.state.rest, { dur: 700, hover: false });
    },
  },
  shortcuts: {
    length: 4200,
    poster: 0.5,
    viewport: SMALL,
    async setup(take) {
      await take.camera(topOfWindow(take), { dur: 0, pad: 0 });
      take.hideCursor({ dur: 0 });
    },
    async run(take) {
      await take.wait(500);
      await take.keys("Meta+/", ["⌘", "/"]);
      await take.wait(2200);
      await take.keys("Escape", ["esc"]);
    },
  },
  groups: {
    length: 4200,
    poster: 0.3,
    viewport: SMALL,
    async setup(take) {
      await take.camera(topOfWindow(take), { dur: 0, pad: 0 });
      take.hideCursor({ dur: 0 });
    },
    async run(take) {
      await take.wait(500);
      await take.keys("Meta+2", ["⌘", "2"]);
      await take.wait(700);
      await take.keys("Meta+3", ["⌘", "3"]);
      await take.wait(700);
      await take.keys("Meta+5", ["⌘", "5"]);
      await take.wait(700);
      await take.keys("Meta+1", ["⌘", "1"]);
    },
  },
  livePictures: {
    length: 6400,
    fade: 400,
    fps: 12,
    // Tiles that move and pages change most of the frame.
    webp: ["-lossy", "-q", "82", "-m", "6"],
    poster: 0.25,
    viewport: { width: 760, height: 460 },
    demo: {
      running: [1, 2, 3, 5],
      quiet: true,
      tileSize: 200,
      pages: ["home", "orders", "order"],
    },
    async setup(take) {
      const { page } = take;
      await take.camera(topOfWindow(take), { dur: 0, pad: 0 });
      const p = await take.point(picture(page, "Shop · US"));
      take.state.rest = { x: p.x + 60, y: p.y + 120 };
      await take.place(take.state.rest);
    },
    async run(take) {
      const { page } = take;
      const turn = () => page.evaluate(() => window.__clipTurnPages());
      await take.wait(700);
      await turn();
      await take.wait(900);
      await take.click(picture(page, "Shop · US"), {
        dur: 650,
        at: [0.4, 0.5],
      });
      await take.wait(700);
      await turn();
      await take.wait(1100);
      await take.click(page.locator("[data-slot=live-window-back]"), {
        dur: 600,
      });
      await turn();
      await take.move(take.state.rest, { dur: 700, hover: false });
    },
  },
  longPress: {
    length: 5000,
    fade: 400,
    poster: 0.6,
    fps: 16,
    // The bar of the selection lies at the bottom.
    viewport: { width: 680, height: 340 },
    async setup(take) {
      const { page } = take;
      await take.camera(topOfWindow(take), { dur: 0, pad: 0 });
      const p = await take.point(picture(page, "Shop · US"));
      take.state.rest = { x: p.x + 40, y: p.y + 120 };
      await take.place(take.state.rest);
    },
    async run(take) {
      const { page } = take;
      const at = [0.5, 0.35];
      await take.wait(300);
      await take.move(picture(page, "Shop · US"), { dur: 600, at });
      await take.hold(620);
      await take.move(picture(page, "Shop · UK"), { dur: 450, at });
      await take.move(picture(page, "Ads 01"), { dur: 400, at });
      await take.release();
      await take.wait(1500);
      await take.press("Escape", { after: 200 });
      await take.move(take.state.rest, { dur: 600, hover: false });
    },
  },
  tileSize: {
    length: 5000,
    fade: 300,
    fps: 10,
    // Tiles that move and pages change most of the frame.
    webp: ["-lossy", "-q", "82", "-m", "6"],
    poster: 0.5,
    viewport: { width: 760, height: 460 },
    demo: { running: [1, 2, 5], quiet: true },
    async setup(take) {
      await take.camera(topOfWindow(take), { dur: 0, pad: 0 });
      const slider = await take.page
        .locator("input[data-slot=tile-size]")
        .boundingBox();
      take.state.slider = slider;
      take.state.rest = { x: slider.x - 60, y: slider.y + 120 };
      await take.place(take.state.rest);
    },
    async run(take) {
      const { x, y, width, height } = take.state.slider;
      // The knob is 12 px wide, so its middle never reaches the ends.
      const knob = (size) => ({
        x: x + 6 + ((size - 118) / (300 - 118)) * (width - 12),
        y: y + height / 2,
      });
      await take.wait(300);
      await take.move(knob(150), { dur: 600 });
      await take.hold(150);
      await take.move(knob(290), { dur: 1100 });
      await take.wait(500);
      await take.move(knob(118), { dur: 1200 });
      await take.wait(400);
      await take.move(knob(150), { dur: 300 });
      await take.release();
      await take.move(take.state.rest, { dur: 400, hover: false });
    },
  },
  sortGroups: {
    length: 6000,
    fade: 400,
    fps: 12,
    // A dialog and new tiles change most of the frame.
    webp: ["-lossy", "-q", "82", "-m", "6"],
    poster: 0.5,
    viewport: { width: 760, height: 380 },
    demo: {
      ungrouped: true,
      suggestions: [
        {
          group_id: null,
          name: { kind: "topic", value: "shops" },
          reason: { kind: "tagged", value: "store" },
          of: [1, 2],
        },
        {
          group_id: null,
          name: { kind: "topic", value: "ads" },
          reason: { kind: "names_start", value: "Ads" },
          of: [3, 4],
        },
        {
          group_id: null,
          name: { kind: "topic", value: "social" },
          reason: { kind: "names_topic", value: "social" },
          of: [5, 6, 7],
        },
      ],
    },
    async setup(take) {
      const { page } = take;
      await take.camera(topOfWindow(take), { dur: 0, pad: 0 });
      const review = page
        .locator("[data-slot=group-suggestions][data-open=true]")
        .getByRole("button", { name: "Review" });
      await review.waitFor({ timeout: 20_000 });
      await page.waitForTimeout(500);
      const p = await take.point(review);
      take.state.rest = { x: p.x - 90, y: p.y + 150 };
      await take.place(take.state.rest);
    },
    async run(take) {
      const { page } = take;
      await take.wait(500);
      await take.click(
        page
          .locator("[data-slot=group-suggestions]")
          .getByRole("button", { name: "Review" }),
        { dur: 650 },
      );
      await take.wait(1500);
      await take.click(dialog(page).getByRole("button", { name: /^Move/ }), {
        dur: 700,
      });
      await take.wait(1800);
      await take.move(take.state.rest, { dur: 600, hover: false });
    },
  },
  statuses: {
    length: 4700,
    fade: 450,
    poster: 0.6,
    ...pickInTile({ profile: "Ads 02", fact: "status", option: /Active/ }),
  },
  templates: {
    length: 6000,
    fade: 250,
    fps: 10,
    poster: 0.85,
    viewport: SMALL,
    demo: { tablePrefs: { sorting: [{ id: "name", desc: false }] } },
    async setup(take) {
      await take.camera(topOfWindow(take), { dur: 0, pad: 0 });
      take.hideCursor({ dur: 0 });
    },
    async run(take) {
      const { page } = take;
      await take.wait(300);
      await take.keys("Meta+n", ["⌘", "N"]);
      await take.wait(400);
      const pick = page.getByRole("button", { name: /Template/ });
      const p = await take.point(pick);
      await take.place({ x: p.x - 40, y: p.y + 60 });
      await take.click(pick, { dur: 500 });
      await take.wait(400);
      await take.click(page.locator("[data-slot=template-option]").first(), {
        dur: 500,
      });
      await take.wait(300);
      await take.click(
        dialog(page).locator("[data-slot=profile-count-stepper] input"),
        {
          dur: 600,
        },
      );
      await take.keys(SELECT_ALL, [], { show: 0, after: 60 });
      await take.type("5", { cps: 8 });
      await take.wait(300);
      await take.click(dialog(page).getByRole("button", { name: /^Create/ }), {
        dur: 500,
      });
      await take.wait(300);
      take.hideCursor();
      await take.wait(1400);
    },
  },
  extensionGroups: {
    length: 4700,
    fade: 450,
    poster: 0.6,
    demo: { facts: { 4: { extension_group_id: "eg-shops" } } },
    ...pickInTile({
      profile: "Ads 02",
      fact: "extensions",
      option: "Work kit",
    }),
  },
  importProfiles: {
    length: 6200,
    fps: 15,
    fade: 300,
    poster: 0.85,
    viewport: SMALL,
    async setup(take) {
      const { page } = take;
      await page.keyboard.press("Meta+o");
      await page.waitForTimeout(900);
      await take.camera(topOfWindow(take), { dur: 0, pad: 0 });
      take.state.rest = { x: 520, y: 300 };
      await take.place(take.state.rest);
    },
    async run(take) {
      const { page } = take;
      await take.wait(400);
      await take.click(page.getByText("Work", { exact: true }), { dur: 650 });
      await take.wait(350);
      await take.click(page.getByRole("button", { name: "Next" }), {
        dur: 600,
      });
      await take.wait(600);
      await take.click(page.getByRole("button", { name: /^Import/ }), {
        dur: 600,
      });
      await take.wait(1800);
    },
  },
  proxyCheck: {
    length: 5400,
    fade: 300,
    poster: 0.8,
    viewport: { width: 760, height: 520 },
    demo: { unchecked: ["px-tor"] },
    async setup(take) {
      const { page } = take;
      await page.keyboard.press("Meta+Shift+n");
      await page.waitForTimeout(900);
      const tokyo = await checkPill(page, "Tokyo").boundingBox();
      const card = await measure(
        page,
        () => checkPill(page, "Tokyo").click(),
        () => popover(page),
      );
      const s = await checkPill(page, "Toronto").boundingBox();
      const opened = {
        x: card.x,
        y: card.y + (s.y - tokyo.y),
        width: card.width,
        height: card.height,
      };
      const top = Math.max(0, Math.min(opened.y, s.y) - 12);
      await take.camera(
        {
          x: 0,
          y: top,
          width: take.viewport.width,
          height: take.viewport.width / 2,
        },
        { dur: 0, pad: 0 },
      );
      take.state.rest = { x: s.x + 70, y: s.y - 40 };
      await take.place(take.state.rest);
    },
    async run(take) {
      const { page } = take;
      await take.wait(500);
      await take.click(checkPill(page, "Toronto"), { dur: 650 });
      await take.wait(2500);
      await take.press("Escape", { after: 300 });
      await take.move(take.state.rest, { dur: 600, hover: false });
    },
  },
  vpn: {
    length: 4700,
    fade: 450,
    poster: 0.6,
    ...pickInTile({
      profile: "Shop · UK",
      fact: "proxy",
      option: /Zurich/,
      search: "zur",
      viewport: { width: 680, height: 560 },
    }),
  },
  dnsBlocklist: {
    length: 4700,
    fade: 450,
    poster: 0.6,
    demo: { facts: { 4: { dns_blocklist: "light" } } },
    ...pickInTile({ profile: "Ads 02", fact: "dns", option: "Pro++" }),
  },
  fingerprintGate: {
    length: 7000,
    fps: 18,
    fade: 400,
    poster: 0.35,
    viewport: { width: 680, height: 600 },
    demo: {
      facts: { 5: { proxy_id: "px-tok" } },
      mismatch: ["Social · Main"],
    },
    async setup(take) {
      const { page } = take;
      const match = page.getByRole("button", {
        name: "Match and launch",
      });
      await launchButton(page, "Social · Main").click();
      await match.waitFor();
      await page.waitForTimeout(600);
      const text = await page
        .locator('[data-slot="gate-mismatch"]')
        .boundingBox();
      const buttons = union(
        await match.boundingBox(),
        await page.getByRole("button", { name: "Launch anyway" }).boundingBox(),
      );
      await dialog(page).getByRole("button", { name: "Cancel" }).click();
      await page.waitForTimeout(800);
      await take.camera(union(text, buttons), { dur: 0, pad: 16 });
      const p = await take.point(launchButton(page, "Social · Main"));
      take.state.rest = { x: p.x + 150, y: p.y + 40 };
      await take.place(take.state.rest);
    },
    async run(take) {
      const { page } = take;
      await take.wait(400);
      await take.click(launchButton(page, "Social · Main"), { dur: 650 });
      await take.wait(1400);
      await take.click(page.getByRole("button", { name: "Match and launch" }), {
        dur: 700,
      });
      await take.wait(300);
      // Off the tile, or its tooltip covers the window that opens.
      await take.move(take.state.rest, { dur: 700, hover: false });
      await take.wait(2300);
    },
  },
  requireRoute: {
    // The refusal is what this clip shows.
    showsError: true,
    length: 4400,
    fade: 400,
    poster: 0.7,
    viewport: { width: 680, height: 340 },
    demo: {
      settings: { require_route_for_launch: true },
    },
    async setup(take) {
      const { page } = take;
      await page.keyboard.press("Meta+5");
      await page.waitForTimeout(700);
      await take.camera(topOfWindow(take), { dur: 0, pad: 0 });
      const p = await take.point(launchButton(page, "Throwaway"));
      take.state.rest = { x: p.x + 200, y: p.y + 60 };
      await take.place(take.state.rest);
    },
    async run(take) {
      const { page } = take;
      await take.wait(400);
      await take.click(launchButton(page, "Throwaway"), { dur: 650 });
      await take.wait(2400);
      await take.move(take.state.rest, { dur: 700, hover: false });
    },
  },
  profilePassword: {
    length: 6000,
    fade: 500,
    poster: 0.85,
    viewport: SMALL,
    async setup(take) {
      const { page } = take;
      await tile(page, "Ads 02").locator("[data-slot=tile-name]").click();
      await page.waitForTimeout(800);
      await page.getByText("Security", { exact: true }).first().click();
      await page.waitForTimeout(700);
      await take.camera(topOfWindow(take), { dur: 0, pad: 0 });
      const input = await page
        .getByPlaceholder("New password")
        .first()
        .boundingBox();
      take.state.rest = { x: input.x + input.width * 0.6, y: input.y + 120 };
      await take.place(take.state.rest);
    },
    async run(take) {
      const { page } = take;
      await take.wait(400);
      await take.click(page.getByPlaceholder("New password").first(), {
        dur: 600,
      });
      await take.type("correct-horse", { cps: 16 });
      await take.click(page.getByPlaceholder(/Confirm/).first(), { dur: 400 });
      await take.type("correct-horse", { cps: 16 });
      await take.click(
        dialog(page).getByRole("button", { name: "Set", exact: true }),
        {
          dur: 500,
        },
      );
      await take.wait(1500);
      await take.move(take.state.rest, { dur: 700, hover: false });
    },
  },
  clearOnClose: {
    length: 3800,
    fade: 500,
    poster: 0.6,
    viewport: SMALL,
    async setup(take) {
      const { page } = take;
      await tile(page, "Ads 02").locator("[data-slot=tile-name]").click();
      await page.waitForTimeout(900);
      const label = page.getByText("Clear data on close").first();
      await label.evaluate((el) => el.scrollIntoView({ block: "center" }));
      await page.waitForTimeout(400);
      const box = await label.boundingBox();
      const toggle = await clearSwitch(page).boundingBox();
      await take.camera(
        union(box, toggle, {
          x: box.x - 30,
          y: box.y - 110,
          width: 10,
          height: 10,
        }),
        { dur: 0, pad: 16 },
      );
      take.state.rest = { x: toggle.x - 90, y: toggle.y - 50 };
      await take.place(take.state.rest);
    },
    async run(take) {
      const { page } = take;
      await take.wait(500);
      await take.click(clearSwitch(page), { dur: 650 });
      await take.wait(1200);
      await take.move(take.state.rest, { dur: 700, hover: false });
    },
  },
  totp: {
    length: 5400,
    poster: 0.8,
    viewport: SMALL,
    async setup(take) {
      await take.camera(topOfWindow(take), { dur: 0, pad: 0 });
      take.hideCursor({ dur: 0 });
    },
    async run(take) {
      await take.wait(400);
      await take.keys("Meta+Shift+o", ["⌘", "⇧", "O"]);
      await take.wait(500);
      await take.type("JBSWY3DPEHPK3PXP", { cps: 16 });
      await take.wait(2000);
      await take.keys("Escape", ["esc"]);
    },
  },
  trash: {
    length: 4200,
    fade: 500,
    poster: 0.25,
    viewport: SMALL,
    demo: { trash: true },
    async setup(take) {
      const { page } = take;
      await page.keyboard.press("Meta+Shift+t");
      await page.waitForTimeout(900);
      await take.camera(topOfWindow(take), { dur: 0, pad: 0 });
      const restore = page
        .locator("tbody tr")
        .first()
        .getByRole("button")
        .first();
      const p = await take.point(restore);
      take.state.rest = { x: p.x - 120, y: p.y + 90 };
      await take.place(take.state.rest);
    },
    async run(take) {
      const { page } = take;
      await take.wait(500);
      await take.click(
        page.locator("tbody tr").first().getByRole("button").first(),
        {
          dur: 700,
        },
      );
      await take.wait(1500);
      await take.move(take.state.rest, { dur: 700, hover: false });
    },
  },
  selfHostedSync: {
    length: 7000,
    fps: 18,
    fade: 500,
    poster: 0.9,
    viewport: { width: 760, height: 420 },
    demo: { paid: false },
    async setup(take) {
      const { page } = take;
      await page.route("https://sync.example.org/**", (route) =>
        route.fulfill({
          status: 200,
          contentType: "application/json",
          body: '{"status":"ok"}',
        }),
      );
      await page.keyboard.press("Meta+Shift+a");
      await page.waitForTimeout(800);
      await page.getByText("Self-hosted", { exact: true }).first().click();
      await page.waitForTimeout(800);
      const form = await page
        .getByText("Self-hosted sync server")
        .first()
        .boundingBox();
      const test = await page
        .getByRole("button", { name: "Test connection" })
        .boundingBox();
      await take.camera(union(form, test, { ...form, x: form.x - 30 }), {
        dur: 0,
        pad: 26,
      });
      take.state.rest = { x: test.x - 40, y: test.y + 50 };
      await take.place(take.state.rest);
    },
    async run(take) {
      const { page } = take;
      await take.wait(300);
      await take.click(page.getByPlaceholder("https://sync.example.com"), {
        dur: 600,
      });
      await take.type("https://sync.example.org", { cps: 22 });
      await take.click(page.getByPlaceholder(/sync token/i), { dur: 500 });
      await take.type("dsk_7f3a9c2e41b8d605", { cps: 22 });
      await take.click(page.getByRole("button", { name: "Test connection" }), {
        dur: 500,
      });
      await take.wait(1600);
      await take.move(take.state.rest, { dur: 600, hover: false });
    },
  },
  defaultBrowser: {
    length: 3800,
    fps: 16,
    fade: 500,
    poster: 0.75,
    viewport: SMALL,
    ...clickOnce({
      open: async (page) => {
        await page.keyboard.press("Meta+,");
        await page.waitForTimeout(800);
        await page
          .locator("[data-slot=settings-nav-item][data-section=system]")
          .click();
      },
      frame: (page) => page.locator("[data-slot=settings-default-browser]"),
      control: (page) =>
        page.locator("[data-slot=settings-default-browser] button"),
    }),
  },
  localApi: {
    length: 4400,
    fade: 500,
    poster: 0.75,
    viewport: SMALL,
    async setup(take) {
      const { page } = take;
      await page.keyboard.press("Meta+i");
      await page.waitForTimeout(900);
      await take.camera(topOfWindow(take), { dur: 0, pad: 0 });
      const t = await page.getByRole("switch").first().boundingBox();
      take.state.rest = { x: t.x - 70, y: t.y + 70 };
      await take.place(take.state.rest);
    },
    async run(take) {
      const { page } = take;
      await take.wait(500);
      await take.click(page.getByRole("switch").first(), { dur: 650 });
      await take.wait(1700);
      await take.move(take.state.rest, { dur: 700, hover: false });
    },
  },
  feedback: {
    length: 6000,
    fade: 250,
    poster: 0.75,
    viewport: SMALL,
    async setup(take) {
      await take.camera(topOfWindow(take), { dur: 0, pad: 0 });
      take.hideCursor({ dur: 0 });
    },
    async run(take) {
      const { page } = take;
      await take.wait(300);
      await take.keys("Meta+Shift+f", ["⌘", "⇧", "F"]);
      await take.wait(500);
      const idea = dialog(page).getByText("Idea", { exact: true });
      const p = await take.point(idea);
      await take.place({ x: p.x + 50, y: p.y + 70 });
      await take.click(idea, { dur: 500 });
      await take.wait(300);
      await take.click(dialog(page).locator("textarea").first(), { dur: 500 });
      await take.type("Let me pin a group to the top.", { cps: 18 });
      await take.wait(1000);
      take.hideCursor();
      await take.keys("Escape", ["esc"]);
    },
  },
  newProfile: {
    length: 5000,
    fade: 500,
    poster: 0.85,
    viewport: SMALL,
    output: { width: 864, height: 288 },
    demo: {
      // Small tiles, so that their names are in this low frame.
      tileSize: 118,
      tablePrefs: { sorting: [{ id: "name", desc: false }] },
    },
    async setup(take) {
      await take.camera(topOfWindow(take), { dur: 0, pad: 0 });
      const p = await take.point(
        take.page.getByRole("button", { name: "New", exact: true }),
      );
      take.state.rest = { x: p.x - 110, y: p.y + 120 };
      await take.place(take.state.rest);
    },
    async run(take) {
      const { page } = take;
      await take.wait(300);
      await take.click(page.getByRole("button", { name: "New", exact: true }), {
        dur: 650,
      });
      await take.wait(500);
      await take.type("Ads 03", { cps: 10 });
      await take.wait(200);
      await take.click(dialog(page).getByRole("button", { name: /^Create/ }), {
        dur: 600,
      });
      await take.wait(1300);
      await take.move(take.state.rest, { dur: 600, hover: false });
    },
  },
  welcome: {
    length: 5200,
    fps: 12,
    // Each window that opens changes a third of the frame.
    webp: ["-lossy", "-q", "82", "-m", "6"],
    fade: 600,
    poster: 0.8,
    viewport: SMALL,
    output: { width: 864, height: 288 },
    demo: { quiet: true },
    async setup(take) {
      const { page } = take;
      await take.camera(
        union(
          await tile(page, "Shop · US").boundingBox(),
          await tile(page, "Ads 01").boundingBox(),
        ),
        { dur: 0, pad: 10 },
      );
      take.state.rest = await take.point(tile(page, "Shop · UK"), {
        at: [0.5, 0.75],
      });
      await take.place(take.state.rest);
    },
    async run(take) {
      const { page } = take;
      await take.wait(300);
      await take.click(launchButton(page, "Shop · US"), { dur: 600 });
      await take.wait(500);
      await take.click(launchButton(page, "Shop · UK"), { dur: 450 });
      await take.wait(500);
      await take.click(launchButton(page, "Ads 01"), { dur: 450 });
      await take.wait(1300);
      await take.move(take.state.rest, { dur: 700, hover: false });
    },
  },
  crossOs: {
    length: 5200,
    fps: 18,
    fade: 250,
    poster: 0.55,
    viewport: { width: 680, height: 560 },
    async setup(take) {
      const { page } = take;
      await page.keyboard.press("Meta+n");
      await page.waitForTimeout(900);
      const os = () =>
        page.getByRole("combobox").filter({ hasText: /macOS/ }).first();
      const menu = await measure(
        page,
        () => os().click(),
        () => popover(page),
      );
      await take.camera(union(await dialog(page).boundingBox(), menu), {
        dur: 0,
        pad: 12,
      });
      const box = await os().boundingBox();
      take.state.rest = { x: box.x - 60, y: box.y + 70 };
      await take.place(take.state.rest);
    },
    async run(take) {
      const { page } = take;
      const os = () =>
        page
          .getByRole("combobox")
          .filter({ hasText: /macOS|Windows|Linux/ })
          .first();
      await take.wait(400);
      await take.click(os(), { dur: 600 });
      await take.wait(500);
      await take.click(page.getByRole("option", { name: /Windows/ }), {
        dur: 500,
      });
      await take.wait(900);
      await take.click(os(), { dur: 500 });
      await take.wait(500);
      await take.click(page.getByRole("option", { name: /macOS/ }), {
        dur: 500,
      });
      await take.wait(500);
      await take.move(take.state.rest, { dur: 700, hover: false });
    },
  },
  team: {
    length: 5400,
    fade: 500,
    poster: 0.3,
    viewport: SMALL,
    demo: {
      locks: [{ profile: 3, email: "sam@example.com" }],
    },
    async setup(take) {
      const { page } = take;
      await take.camera(topOfWindow(take), { dur: 0, pad: 0 });
      const p = await take.point(picture(page, "Ads 01"));
      take.state.rest = { x: p.x - 120, y: p.y + 110 };
      await take.place(take.state.rest);
    },
    async run(take) {
      const { page } = take;
      await take.wait(300);
      await take.move(picture(page, "Ads 01"), { dur: 650 });
      await take.wait(1500);
      await page.evaluate(() => {
        window.__CLIP_DATA__.locks = [];
        window.__clipEmit("profile-lock-changed", {
          profileId: null,
          action: "released",
        });
      });
      await take.wait(800);
      await take.click(null);
      await take.wait(1300);
      await take.move(take.state.rest, { dur: 600, hover: false });
    },
  },
  cloudBackup: {
    length: 4600,
    fade: 500,
    poster: 0.8,
    viewport: SMALL,
    async setup(take) {
      const { page } = take;
      await openProfileSection(page, "Ads 02", "data", (p) =>
        p
          .locator("[data-slot=profile-info-content] h3")
          .getByText("Sync", { exact: true }),
      );
      await take.camera(topOfWindow(take), { dur: 0, pad: 0 });
      const select = await page
        .getByRole("combobox", { name: /Sync mode/i })
        .boundingBox();
      take.state.rest = { x: select.x + select.width * 0.5, y: select.y + 110 };
      await take.place(take.state.rest);
    },
    async run(take) {
      const { page } = take;
      await take.wait(400);
      await take.click(page.getByRole("combobox", { name: /Sync mode/i }), {
        dur: 600,
        at: [0.3, 0.5],
      });
      await take.wait(500);
      await take.click(page.getByRole("option", { name: "Regular sync" }), {
        dur: 500,
      });
      await take.wait(1900);
      await take.move(take.state.rest, { dur: 600, hover: false });
    },
  },
  cookieBot: {
    length: 7200,
    fade: 300,
    poster: 0.7,
    viewport: { width: 900, height: 640 },
    demo: { synced: ["Ads 01", "Shop · UK", "Social · Main"] },
    async setup(take) {
      const { page } = take;
      await page.keyboard.press("Meta+b");
      await page.waitForTimeout(900);
      const enrol = page.getByRole("button", { name: "Enroll a profile" });
      const box = await measure(
        page,
        () => enrol.click(),
        () => dialog(page),
      );
      await take.camera(
        // The plan is lower than the list before it, on the same center.
        { ...box, y: box.y + box.height / 2 - 190, height: 380 },
        {
          dur: 0,
          pad: 8,
        },
      );
      const p = await enrol.boundingBox();
      take.state.rest = { x: p.x + p.width + 60, y: p.y - 40 };
      await take.place(take.state.rest);
    },
    async run(take) {
      const { page } = take;
      await take.wait(300);
      await take.click(page.getByRole("button", { name: "Enroll a profile" }), {
        dur: 600,
      });
      await take.wait(500);
      await take.click(dialog(page).getByText("Ads 01", { exact: true }), {
        dur: 500,
      });
      await take.click(dialog(page).getByText("Shop · UK", { exact: true }), {
        dur: 400,
      });
      await take.wait(200);
      await take.click(
        dialog(page).getByRole("button", { name: /Continue with/ }),
        { dur: 500 },
      );
      await take.wait(700);
      await take.click(
        page.locator('[data-slot="cookie-bot-plan"] [data-value="14"]'),
        { dur: 600 },
      );
      await take.wait(1900);
      take.hideCursor();
      await take.press("Escape", { after: 600 });
    },
  },
  synchronizer: {
    length: 5600,
    fade: 500,
    poster: 0.7,
    viewport: { width: 760, height: 520 },
    async setup(take) {
      const { page } = take;
      await openProfileSection(page, "Ads 02", "launch");
      await page.locator("[data-slot=profile-start-synchronizer]").click();
      await page.waitForTimeout(900);
      const box = await dialog(page).boundingBox();
      await take.camera(box, { dur: 0, pad: 10 });
      take.state.rest = {
        x: box.x + box.width * 0.75,
        y: box.y + box.height * 0.55,
      };
      await take.place(take.state.rest);
    },
    async run(take) {
      const { page } = take;
      await take.wait(400);
      await take.click(dialog(page).getByText("Shop · US", { exact: true }), {
        dur: 650,
      });
      await take.click(dialog(page).getByText("Shop · UK", { exact: true }), {
        dur: 400,
      });
      await take.wait(300);
      await take.click(
        dialog(page).getByRole("button", { name: /Send example click/ }),
        {
          dur: 600,
        },
      );
      await take.wait(1800);
      await take.move(take.state.rest, { dur: 600, hover: false });
    },
  },
  automation: {
    length: 5200,
    fps: 18,
    fade: 500,
    poster: 0.8,
    viewport: SMALL,
    async setup(take) {
      const { page } = take;
      await openProfileSection(page, "Ads 02", "launch", (p) =>
        p.locator("[data-slot=profile-debug-endpoint]"),
      );
      await take.camera(topOfWindow(take), { dur: 0, pad: 0 });
      const launch = await dialog(page)
        .getByRole("button", { name: "Launch Ads 02" })
        .boundingBox();
      take.state.rest = { x: launch.x - 120, y: launch.y + 140 };
      await take.place(take.state.rest);
    },
    async run(take) {
      const { page } = take;
      await take.wait(400);
      await take.click(
        dialog(page).getByRole("button", { name: "Launch Ads 02" }),
        {
          dur: 700,
        },
      );
      await take.wait(2200);
      await take.move(take.state.rest, { dur: 700, hover: false });
    },
  },
  remoteControl: {
    length: 4400,
    fps: 18,
    fade: 500,
    poster: 0.8,
    viewport: SMALL,
    async setup(take) {
      const { page } = take;
      await page.keyboard.press("Meta+i");
      await page.waitForTimeout(800);
      await page.getByText("Remote MCP", { exact: true }).first().click();
      await page.waitForTimeout(800);
      await take.camera(topOfWindow(take), { dur: 0, pad: 0 });
      const toggle = await page.getByRole("switch").first().boundingBox();
      take.state.rest = { x: toggle.x - 80, y: toggle.y + 80 };
      await take.place(take.state.rest);
    },
    async run(take) {
      const { page } = take;
      await take.wait(500);
      await take.click(page.getByRole("switch").first(), { dur: 650 });
      await take.wait(1800);
      await take.move(take.state.rest, { dur: 700, hover: false });
    },
  },
  agent: {
    length: 5200,
    fps: 18,
    fade: 300,
    poster: 0.1,
    viewport: { width: 820, height: 520 },
    demo: { agents: true, settings: { mcp_remote_enabled: true } },
    async setup(take) {
      const { page } = take;
      const alerts = page.locator('[data-testid="agent-alerts"]');
      await alerts.waitFor();
      await page.waitForTimeout(600);
      const box = await alerts.boundingBox();
      const below = await tile(page, "Shop · UK").boundingBox();
      await take.camera(union(box, below), { dur: 0, pad: 6 });
      take.state.rest = {
        x: box.x + box.width * 0.35,
        y: below.y + below.height / 2,
      };
      await take.place(take.state.rest);
    },
    async run(take) {
      const { page } = take;
      await take.wait(700);
      await take.click(
        page.getByRole("button", { name: "The billing address" }),
        { dur: 700 },
      );
      await take.wait(1700);
      await take.move(take.state.rest, { dur: 700, hover: false });
    },
  },
  "agent-table": {
    length: 6400,
    fps: 18,
    fade: 500,
    poster: 0.3,
    viewport: { width: 900, height: 560 },
    demo: {
      agentPlan: true,
      table: true,
      tablePrefs: {
        density: "compact",
        sizing: { agent: 260 },
        // Only the agent's column, so the clip stays readable.
        visibility: Object.fromEntries(
          [
            "launched",
            "profileId",
            "state",
            "tags",
            "note",
            "proxy",
            "ext",
            "dns",
            "bot",
            "system",
            "sync",
          ].map((id) => [id, false]),
        ),
      },
    },
    async setup(take) {
      const { page } = take;
      const agentCell = (name) =>
        row(page, name).locator('[data-slot="profile-agent-cell"]');
      await agentCell("Social · Main").waitFor();
      await page.waitForTimeout(600);
      const peek = await measure(
        page,
        () => agentCell("Social · Main").click(),
        () => page.locator('[data-slot="profile-agent-peek"]'),
      );
      await page.evaluate(() => document.activeElement?.blur());
      await take.camera(
        union(
          await row(page, "Shop · US")
            .getByText("Shop · US", { exact: true })
            .boundingBox(),
          await page.locator('[data-tip-anchor="column-agent"]').boundingBox(),
          await agentCell("Forum").boundingBox(),
          peek,
        ),
        { dur: 0, pad: 12 },
      );
      const box = await agentCell("Shop · UK").boundingBox();
      take.state.rest = { x: box.x - 60, y: box.y + 10 };
      await take.place(take.state.rest);
    },
    async run(take) {
      const { page } = take;
      await page.evaluate(() => window.__agentDemo.play({ every: 850 }));
      await take.wait(1300);
      await take.click(
        row(page, "Social · Main").locator('[data-slot="profile-agent-cell"]'),
        { dur: 700, at: [0.3, 0.5] },
      );
      await take.wait(2300);
      // A click outside closes it without a focus ring on the cell.
      await take.click(page.getByText(/of \d+ rows/).first(), {
        dur: 700,
      });
      await take.wait(300);
      await take.move(take.state.rest, { dur: 600, hover: false });
    },
  },
  "agent-chat": {
    length: 7000,
    fps: 14,
    fade: 600,
    poster: 0.5,
    viewport: { ...AGENT_WORK, height: 500 },
    demo: { agentPlan: true, shops: "watch" },
    async setup(take) {
      const { page } = take;
      await page.keyboard.press("Meta+j");
      await page
        .locator('[data-slot="chat-list-item"][data-chat-id="chat-comments"]')
        .click();
      await page.locator('[data-slot="agent-window"]').waitFor();
      await page.waitForTimeout(900);
      const frame = await agentPage(take);
      await take.camera(frame, { dur: 0, pad: 0 });
      // The agent has a pointer of its own in the window.
      take.state.rest = {
        x: frame.x + frame.width * 0.9,
        y: frame.y + frame.height * 0.82,
      };
      await take.place(take.state.rest);
    },
    async run(take) {
      const { page } = take;
      await page.evaluate(() =>
        window.__agentDemo.play({ every: 1000, run: false, steps: 5 }),
      );
      await take.wait(6200);
    },
  },
  "agent-run": {
    length: 7000,
    fps: 14,
    fade: 500,
    poster: 0.35,
    viewport: { ...AGENT_WORK, height: 640 },
    demo: { agentPlan: true, shops: "watch" },
    async setup(take) {
      const { page } = take;
      await page.keyboard.press("Meta+j");
      await page
        .locator('[data-slot="agent-run-item"][data-batch-id="run-shops"]')
        .click();
      await page.locator('[data-slot="agent-window"]').nth(3).waitFor();
      await page.waitForTimeout(900);
      const frame = await agentPage(take);
      await take.camera(frame, { dur: 0, pad: 0 });
      take.state.rest = {
        x: frame.x + frame.width * 0.62,
        y: frame.y + frame.height * 0.92,
      };
      await take.place(take.state.rest);
    },
    async run(take) {
      const { page } = take;
      await page.evaluate(() =>
        window.__agentDemo.play({ every: 1000, chat: false, steps: 6 }),
      );
      await take.wait(1500);
      await take.move(page.locator('[data-slot="agent-window"]').nth(1), {
        dur: 900,
        at: [0.4, 0.75],
      });
      await take.wait(2600);
      await take.move(take.state.rest, { dur: 700, hover: false });
    },
  },
  "agent-list": {
    length: 6400,
    fps: 14,
    fade: 500,
    poster: 0.1,
    viewport: { ...AGENT_WORK, height: 640 },
    demo: { agentPlan: true, places: true },
    async setup(take) {
      const { page } = take;
      await page.keyboard.press("Meta+j");
      await page
        .locator('[data-slot="agent-run-item"][data-batch-id="run-places"]')
        .click();
      await page.locator('[data-slot="agent-result-row"]').nth(8).waitFor();
      await page.waitForTimeout(900);
      const frame = await agentPage(take);
      await take.camera(frame, { dur: 0, pad: 0 });
      take.state.rest = {
        x: frame.x + frame.width * 0.7,
        y: frame.y + frame.height * 0.3,
      };
      await take.place(take.state.rest);
    },
    async run(take) {
      const { page } = take;
      const rating = page.locator('[data-slot="agent-sort"]').nth(3);
      await take.wait(1200);
      await take.click(rating, { dur: 700 });
      await take.wait(500);
      await take.click(rating, { dur: 200 });
      await take.wait(1800);
      await take.move(take.state.rest, { dur: 700, hover: false });
    },
  },
  "agent-routine": {
    length: 5600,
    fps: 18,
    fade: 500,
    poster: 0.6,
    viewport: AGENT_PAGE,
    demo: { agentPlan: true },
    async setup(take) {
      const { page } = take;
      await page.keyboard.press("Meta+j");
      await page
        .locator('[data-slot="agent-list-switch"] [role="radio"]')
        .nth(1)
        .click();
      await page
        .locator(
          '[data-slot="agent-routine-item"][data-routine-id="routine-daily"]',
        )
        .click();
      await page.locator('[data-slot="agent-routine-batch"]').nth(2).waitFor();
      await page.waitForTimeout(900);
      // Only the run with a failure opens in the take.
      const batches = page.locator(
        '[data-slot="agent-routine-batch"] > button',
      );
      await batches.first().click();
      await page.waitForTimeout(600);
      const runs = page
        .locator('[data-slot="agent-routine"]')
        .getByText("Runs", { exact: true });
      await take.camera(await agentPage(take, runs), {
        dur: 0,
        pad: 0,
      });
      const box = await batches.nth(2).boundingBox();
      take.state.rest = { x: box.x + box.width * 0.6, y: box.y + 90 };
      await take.place(take.state.rest);
    },
    async run(take) {
      const { page } = take;
      // The run with a failure opens and closes.
      const toggle = page
        .locator('[data-slot="agent-routine-batch"] > button')
        .nth(2);
      await take.wait(500);
      await take.click(toggle, { dur: 650, at: [0.2, 0.5] });
      await take.wait(2600);
      await take.click(toggle, { dur: 400, at: [0.2, 0.5] });
      await take.wait(500);
      await take.move(take.state.rest, { dur: 700, hover: false });
    },
  },
  "agent-templates": {
    length: 7000,
    fps: 12,
    fade: 500,
    poster: 0.95,
    viewport: AGENT_PAGE,
    demo: { agentPlan: true },
    async setup(take) {
      const { page } = take;
      await page.keyboard.press("Meta+j");
      await page.locator('[data-slot="agent-templates-all"]').click();
      await page.locator('[data-slot="agent-templates"]').waitFor();
      await page.waitForTimeout(900);
      await take.camera(await agentPage(take), { dur: 0, pad: 0 });
      const search = await page
        .locator('[data-slot="agent-templates-search"]')
        .boundingBox();
      take.state.rest = { x: search.x + search.width * 0.7, y: search.y + 90 };
      await take.place(take.state.rest);
    },
    async run(take) {
      const { page } = take;
      await take.wait(400);
      await take.click(page.locator('[data-slot="agent-templates-search"]'), {
        dur: 600,
      });
      await take.type("price tracker", { cps: 12 });
      await take.wait(600);
      await take.click(page.locator('[data-slot="agent-template"]').first(), {
        dur: 600,
      });
      const field = page.locator('[data-slot="agent-template-field"]').first();
      await field.waitFor();
      await take.wait(400);
      await take.click(field, { dur: 400 });
      await take.type("shop.example/m2", { cps: 14 });
      await take.wait(900);
    },
  },
};
