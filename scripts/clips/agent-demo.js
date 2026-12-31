// The agent for recorded clips: chats, runs and routines over the demo
// profiles, and pictures of the pages it works on. Loaded after demo-data.js
// when a clip sets `agentPlan`. `window.__agentDemo.play()` starts the live
// part (steps, a run moving on) on the page's clock, so it plays at the
// take's pace. Every name, page and number here is invented.
(() => {
  const options = window.__CLIP_DEMO__ || {};
  if (!options.agentPlan) return;
  const data = window.__CLIP_DATA__;
  const handlers = window.__HANDLERS__;
  const user = data.user;
  if (user) {
    user.entitlements.agent = true;
    user.entitlements.scheduledAutomation = true;
  }
  if (options.shops || options.places) {
    // Six more shops, each in its own country, before the other profiles.
    const model = data.profiles[0];
    const extra = [
      ["DE", "px-ber", "macos", "Berlin"],
      ["FR", "px-par", "windows", "Paris"],
      ["JP", "px-tok", "windows", "Tokyo"],
      ["CA", "px-tor", "macos", "Toronto"],
      ["ES", "px-mad", "windows", "Madrid"],
      ["AU", "px-syd", "macos", "Sydney"],
    ];
    for (const [code, proxyId, , city] of extra) {
      if (data.proxies.some((proxy) => proxy.id === proxyId)) continue;
      data.proxies.push({
        ...data.proxies[0],
        id: proxyId,
        name: city,
        geo_country: code,
        geo_city: city,
      });
    }
    data.profiles.splice(
      2,
      0,
      ...extra.map(([code, proxyId, os], n) => ({
        ...model,
        id: `5d0a01${n}0-41c2-4e6b-8a1f-0000000001${n}0`,
        name: `Shop · ${code}`,
        proxy_id: proxyId,
        wayfern_config: { os },
      })),
    );
  }
  const id = (name) =>
    data.profiles.find((profile) => profile.name === name)?.id;
  const nowMs = Date.now();
  const MIN = 60_000;
  const emit = (event, payload) => window.__clipEmit?.(event, payload);

  // Pages the agent looks at, drawn as SVG.
  // Dark pages: a drawn page never glares beside the app.
  const ink = "#f4f4f5";
  const soft = "#a1a1aa";
  const block = "#2b2b30";
  const line = (x, y, w, color = "#3f3f46", h = 8) =>
    `<rect x="${x}" y="${y}" width="${w}" height="${h}" rx="${h / 2}" fill="${color}"/>`;
  const text = (x, y, value, size = 13, color = ink, weight = 500) =>
    `<text x="${x}" y="${y}" font-family="-apple-system,Segoe UI,Helvetica,Arial" font-size="${size}" font-weight="${weight}" fill="${color}">${value}</text>`;
  const box = (x, y, w, h, r = 10, color = block) =>
    `<rect x="${x}" y="${y}" width="${w}" height="${h}" rx="${r}" fill="${color}"/>`;
  const frame = (body) =>
    `<svg xmlns="http://www.w3.org/2000/svg" width="640" height="400" viewBox="0 0 640 400"><rect width="640" height="400" fill="#1d1d20"/>${body}</svg>`;
  /** A shop's order list; `mark` is the row the agent reads. */
  const orders = (shop, rows, mark) =>
    frame(
      `${box(0, 0, 148, 400, 0, "#232327")}${text(20, 36, shop, 15, ink, 700)}${[
        0, 1, 2, 3, 4,
      ]
        .map((n) =>
          line(
            20,
            72 + n * 30,
            [70, 88, 60, 96, 74][n],
            n === 1 ? "#a1a1aa" : "#3f3f46",
          ),
        )
        .join("")}${text(176, 44, "Orders", 24, ink, 700)}${rows
        .map(
          ([id, name, state], n) =>
            `${box(176, 66 + n * 62, 436, 52, 10, n === mark ? "#3b3b41" : block)}${text(194, 97 + n * 62, id, 15, ink, 600)}${text(268, 97 + n * 62, name, 15, "#d4d4d8", 400)}${text(488, 97 + n * 62, state, 14, state === "Paid" ? soft : ink, state === "Paid" ? 400 : 700)}`,
        )
        .join("")}`,
    );
  /** One order with its address and a button. */
  const order = (shop, id, note) =>
    frame(
      `${text(32, 40, shop, 15, soft, 600)}${text(32, 84, `Order ${id}`, 26, ink, 700)}${box(32, 104, 372, 166, 14)}${box(52, 122, 72, 72, 10, "#3b3b41")}${line(144, 132, 180, "#71717a", 10)}${line(144, 156, 120)}${line(52, 216, 300)}${line(52, 240, 240)}${box(424, 104, 184, 166, 14)}${text(442, 140, "Shipping", 15, ink, 700)}${text(442, 172, note, 14, ink, 400)}${line(442, 200, 130)}${line(442, 222, 96)}${box(458, 56, 150, 38, 10, "#3b3b41")}${text(484, 80, "Contact buyer", 14, ink, 600)}`,
    );
  /** A shop's front desk: sales by day and two totals. */
  const desk = (shop, bars) =>
    frame(
      `${text(32, 44, shop, 24, ink, 700)}${[0, 1, 2]
        .map(
          (n) =>
            `${box(32 + n * 196, 68, 180, 84, 12)}${line(50 + n * 196, 90, 70)}${text(50 + n * 196, 134, ["12", "3", "€418"][n], 26, ink, 700)}`,
        )
        .join("")}${box(32, 170, 576, 200, 14)}${bars
        .map((h, n) =>
          box(
            60 + n * 54,
            346 - h,
            30,
            h,
            5,
            n === bars.length - 1 ? "#d4d4d8" : "#52525b",
          ),
        )
        .join("")}`,
    );
  const PAGES = {
    ipinfo: frame(
      [
        ["ip", "192.0.2.204"],
        ["city", "Toronto"],
        ["region", "Ontario"],
        ["country", "CA"],
        ["org", "AS64500 Residential ISP"],
        ["timezone", "America/Toronto"],
      ]
        .map(
          ([key, value], index) =>
            text(56, 92 + index * 38, `"${key}":`, 19, soft, 400) +
            text(190, 92 + index * 38, `"${value}",`, 19, ink, 500),
        )
        .join("") + text(32, 56, "{", 19, ink, 400),
    ),
    shop: orders(
      "Northbay",
      [
        ["#1042", "Ana Costa", "Paid"],
        ["#1043", "R. Haas", "No address"],
        ["#1044", "Mia Lind", "Paid"],
        ["#1045", "Jon Berg", "Paid"],
        ["#1046", "K. Abe", "Paid"],
      ],
      1,
    ),
    social: frame(
      `${text(40, 56, "Comments", 24, ink, 700)}${[0, 1, 2]
        .map(
          (row) =>
            `${box(40, 80 + row * 100, 560, 86, 14)}<circle cx="80" cy="${123 + row * 100}" r="18" fill="#52525b"/>${line(114, 106 + row * 100, 120, "#a1a1aa")}${line(114, 128 + row * 100, 420)}${line(114, 146 + row * 100, 300)}`,
        )
        .join("")}`,
    ),
    news: frame(
      `${text(40, 60, "Morning briefing", 26, ink, 700)}${box(40, 84, 350, 170, 14)}${[
        0, 1, 2, 3, 4, 5,
      ]
        .map((row) => line(412, 94 + row * 28, 188 - (row % 3) * 30))
        .join(
          "",
        )}${[0, 1, 2, 3].map((row) => line(40, 284 + row * 26, 540 - row * 70)).join("")}`,
    ),
    prices: frame(
      `${text(40, 56, "Headphones", 24, ink, 700)}${[0, 1, 2]
        .map(
          (col) =>
            `${box(40 + col * 190, 80, 176, 150, 14)}${line(40 + col * 190, 250, 130)}${text(40 + col * 190, 300, ["€89", "€104", "€131"][col], 24, ink, 700)}`,
        )
        .join("")}`,
    ),
  };
  const HOSTS = {
    ipinfo: "ipinfo.io",
    shop: "northbay.example",
    social: "social.example.net",
    news: "news.example.org",
    prices: "store.example.com",
  };
  /** A page and its address. */
  const shot = (page) => {
    const own = typeof page === "string" ? null : page;
    return {
      image: `data:image/svg+xml;utf8,${encodeURIComponent(own ? own.svg : PAGES[page])}`,
      host: own ? own.host : HOSTS[page],
    };
  };
  const pageOf = new Map();
  /** A place on the page, 0 to 1 from the top left, as a step names it. */
  const point = (x, y) => ({
    x: Math.round(x * 1280),
    y: Math.round(y * 800),
    width: 1280,
    height: 800,
  });

  const step = (index, kind, value, url, at) => ({
    index,
    kind,
    text: value,
    ...(url ? { url } : {}),
    at,
  });
  const turn = (profileId, prompt, status, steps, result, extra = {}) => ({
    id: `turn-${profileId}-${prompt.length}`,
    text: prompt,
    kind: "start",
    steers: [],
    hostCalls: [],
    profileId,
    taskId: `task-${profileId}`,
    status,
    steps,
    approval: null,
    result,
    error: null,
    creditsUsed: steps.length * 2,
    creditUnit: 2,
    startedAt: nowMs - 9 * MIN,
    finishedAt: status === "done" ? nowMs - 6 * MIN : null,
    ...extra,
  });

  const MATCH =
    "| IP | Country | IP time zone | Browser time zone | Language | Match |\n|---|---|---|---|---|---|\n| 192.0.2.204 | CA | America/Toronto | America/Toronto | en-CA | yes |";
  const chats = [
    {
      id: "chat-orders",
      title: "Check today's orders",
      profileId: id("Shop · US"),
      createdAt: nowMs - 50 * MIN,
      updatedAt: nowMs - 40 * MIN,
      turns: [
        turn(
          id("Shop · US"),
          "Check today's orders and tell me which ones need attention.",
          "done",
          [
            step(
              0,
              "act",
              "Opening the orders page",
              "https://northbay.example/orders",
              nowMs - 45 * MIN,
            ),
            step(
              1,
              "observe",
              "Five orders today; one has no shipping address",
              null,
              nowMs - 44 * MIN,
            ),
          ],
          "**5 orders** today. Order #1043 needs a shipping address. The rest are shipped.",
          { startedAt: nowMs - 41 * MIN, finishedAt: nowMs - 40 * MIN },
        ),
      ],
    },
    {
      id: "chat-match",
      title: "Proxy and fingerprint match",
      profileId: id("Ads 01"),
      createdAt: nowMs - 30 * MIN,
      updatedAt: nowMs - 25 * MIN,
      turns: [
        turn(
          id("Ads 01"),
          "Open https://ipinfo.io/json in this profile and compare it with the browser's time zone and languages.",
          "done",
          [
            step(
              0,
              "act",
              "Opening ipinfo.io/json",
              "https://ipinfo.io/json",
              nowMs - 29 * MIN,
            ),
            step(
              1,
              "observe",
              "The exit is in Toronto, America/Toronto",
              null,
              nowMs - 28 * MIN,
            ),
          ],
          MATCH,
          { startedAt: nowMs - 27 * MIN, finishedAt: nowMs - 25 * MIN },
        ),
      ],
    },
    {
      id: "chat-comments",
      title: "Reply to new comments",
      profileId: id("Social · Main"),
      createdAt: nowMs - 4 * MIN,
      updatedAt: nowMs - MIN,
      turns: [
        turn(
          id("Social · Main"),
          "Read the new comments on yesterday's post and like the friendly ones. Ask me before you reply to anyone.",
          "running",
          [
            step(
              0,
              "think",
              "Planning: notifications first, then the post",
              null,
              nowMs - 3 * MIN,
            ),
            step(
              1,
              "act",
              "Opening the notifications",
              "https://social.example.net/notifications",
              nowMs - 2 * MIN,
            ),
          ],
          null,
          { startedAt: nowMs - 3 * MIN },
        ),
      ],
    },
  ];
  pageOf.set(id("Social · Main"), "social");
  pageOf.set(id("Shop · US"), "shop");
  pageOf.set(id("Ads 01"), "ipinfo");

  // The task the page is shown with: eight shops, one result table.
  const SHOPS = [
    ["Shop · US", "Northbay", "northbay.example", 5, "1 without address"],
    ["Shop · UK", "Fernhill", "fernhill.example", 2, "None"],
    ["Shop · DE", "Kontor 9", "kontor9.example", 7, "2 refund requests"],
    ["Shop · FR", "Maison Lune", "maisonlune.example", 1, "None"],
    ["Shop · JP", "Kumo Goods", "kumo.example", 4, "None"],
    ["Shop · CA", "Tall Pine", "tallpine.example", 0, "None"],
    ["Shop · ES", "Azahar", "azahar.example", 3, "1 late parcel"],
    ["Shop · AU", "Saltbush", "saltbush.example", 1, "None"],
  ];
  const task = (name, status, extra = {}) => ({
    profileId: id(name),
    taskId: `task-run-${id(name)}`,
    runId: null,
    status,
    lastStep: null,
    stepCount: 0,
    approval: null,
    result: null,
    error: null,
    creditsUsed: 0,
    startedAt: status === "queued" ? null : nowMs - 5 * MIN,
    finishedAt: null,
    ...extra,
  });
  const runNames = [
    "Shop · UK",
    "Ads 02",
    "Social · Brand",
    "Forum",
    "Market research",
    "Price watch",
    "Travel deals",
    "Throwaway",
  ];
  const batch = {
    id: "run-warmup",
    routineId: null,
    prompt:
      "Browse the news for a few minutes, read two articles, and note anything about our brand.",
    startUrl: "https://news.example.org",
    autonomy: "ask",
    maxCredits: null,
    headless: false,
    concurrency: 4,
    createdAt: nowMs - 6 * MIN,
    stopping: false,
    finished: false,
    tasks: [],
    tally: {},
  };
  const READING = [
    "Opening the news site",
    "Reading the top story",
    "Scrolling the business section",
    "Reading an article on retail",
    "Noting two mentions of the brand",
  ];
  const RESULTS = [
    "Two articles read; no brand mentions",
    "Read three stories; one brand mention in retail news",
    "Two articles read; nothing about the brand",
  ];
  let readingIndex = 0;
  const reading = (_name, n) => ({
    lastStep: step(
      n,
      "act",
      READING[n % READING.length],
      "https://news.example.org",
      nowMs,
    ),
    stepCount: n + 1,
    creditsUsed: (n + 1) * 2,
    pointer: point(0.3 + (n % 4) * 0.12, 0.35 + (n % 3) * 0.15),
  });
  batch.tasks = [
    task("Shop · UK", "done", {
      result: RESULTS[0],
      finishedAt: nowMs - 2 * MIN,
      stepCount: 6,
      creditsUsed: 9,
    }),
    task("Ads 02", "running", reading("Ads 02", 3)),
    task("Social · Brand", "running", reading("Social · Brand", 1)),
    task("Forum", "needs_approval", {
      ...reading("Forum", 2),
      approval: {
        approvalId: "ap-1",
        question: "The site asks to accept cookies. Accept them?",
        kind: "approval",
      },
    }),
    task("Market research", "running", reading("Market research", 0)),
    task("Price watch", "queued"),
    task("Travel deals", "queued"),
    task("Throwaway", "queued"),
  ];
  for (const name of runNames) pageOf.set(id(name), "news");
  pageOf.set(id("Price watch"), "prices");
  const tallyOf = (tasks) => {
    const tally = {
      queued: 0,
      active: 0,
      done: 0,
      failed: 0,
      stopped: 0,
      creditsUsed: 0,
    };
    for (const item of tasks) {
      tally.creditsUsed += item.creditsUsed;
      if (item.status === "queued") tally.queued += 1;
      else if (item.status === "done") tally.done += 1;
      else if (item.status === "failed") tally.failed += 1;
      else if (item.status === "stopped") tally.stopped += 1;
      else tally.active += 1;
    }
    return tally;
  };
  if (options.shops) {
    const over = options.shops === "result";
    // Where each shop is at the start of the picture.
    const now = [
      ["done"],
      ["done"],
      [
        "running",
        "Opens the refund request of order #2207",
        (shop) => order(shop, "#2207", "Refund asked"),
        { x: 0.9, y: 0.2 },
      ],
      [
        "running",
        "Reads the orders of the last 24 hours",
        (shop) =>
          orders(
            shop,
            [
              ["#318", "Léa Petit", "Paid"],
              ["#317", "Hugo M.", "Sent"],
              ["#316", "C. Roux", "Sent"],
              ["#315", "Inès D.", "Sent"],
            ],
            0,
          ),
        { x: 0.62, y: 0.25 },
      ],
      [
        "needs_approval",
        "Signs in to the seller page",
        (shop) => desk(shop, [60, 92, 48, 110, 84, 130, 72, 118, 96, 140]),
        null,
        "Kumo Goods wants a code from your phone. Which code did you get?",
      ],
      [
        "running",
        "Opens the orders",
        (shop) => desk(shop, [80, 52, 98, 70, 120, 66, 104, 88, 132, 60]),
        { x: 0.12, y: 0.32 },
      ],
      [
        "running",
        "Checks the parcel of order #764",
        (shop) => order(shop, "#764", "2 days late"),
        { x: 0.76, y: 0.42 },
      ],
      ["queued"],
    ];
    Object.assign(batch, {
      id: "run-shops",
      prompt: "Check my shops for new orders",
      startUrl: null,
      concurrency: 6,
      createdAt: nowMs - 134_000,
      finished: over,
      columns: [
        { name: "New orders", type: "number" },
        { name: "Problems", type: "text" },
      ],
      tasks: SHOPS.map(([name, shop, host, count, problems], n) => {
        const [status, words, page, pointer, question] = now[n];
        const done = over || status === "done";
        if (page)
          pageOf.set(id(name), {
            svg: page(shop),
            host,
          });
        return task(name, done ? "done" : status, {
          lastStep: words
            ? step(4 + n, "act", words, `https://${host}/orders`, nowMs - 4000)
            : null,
          stepCount: status === "queued" ? 0 : 4 + n,
          creditsUsed: status === "queued" ? 0 : 3 + (n % 3),
          pointer: pointer ? point(pointer.x, pointer.y) : null,
          result: done ? `${count} new orders. ${problems}.` : null,
          data: done ? { "New orders": count, Problems: problems } : null,
          startedAt: nowMs - 130_000,
          finishedAt: done ? nowMs - 20_000 + n * 1000 : null,
          approval:
            question && !done
              ? { approvalId: "ap-shop", question, kind: "question" }
              : null,
        });
      }),
    });
  }
  // A finished list: many rows for each profile.
  if (options.places) {
    const PLACES = {
      "Shop · DE": [
        ["Blume & Bean", "Kastanienallee 41, Berlin", 4.7, 812],
        ["Rösterei Nord", "Torstraße 129, Berlin", 4.6, 1240],
        ["Café Morgenrot", "Oderberger Str. 8, Berlin", 4.4, 356],
        ["Hafen Kaffee", "Reichenberger Str. 60, Berlin", 4.8, 298],
        ["Kleine Pause", "Weserstraße 17, Berlin", 4.5, 174],
      ],
      "Shop · FR": [
        ["Atelier Moka", "12 Rue des Martyrs, Paris", 4.6, 933],
        ["Le Petit Grain", "7 Rue Oberkampf, Paris", 4.3, 415],
        ["Café du Canal", "88 Quai de Valmy, Paris", 4.5, 1507],
        ["Maison Noisette", "23 Rue Saint-Maur, Paris", 4.9, 262],
      ],
    };
    Object.assign(batch, {
      id: "run-places",
      prompt: "List the cafés of the city on the map",
      startUrl: null,
      createdAt: nowMs - 190_000,
      finished: true,
      columns: [
        { name: "Name", type: "text" },
        { name: "Address", type: "text" },
        { name: "Rating", type: "number" },
        { name: "Reviews", type: "number" },
      ],
      tasks: Object.entries(PLACES).map(([name, places], n) =>
        task(name, "done", {
          stepCount: 14 + n,
          creditsUsed: 9 + n,
          result: "The cafés are in the table.",
          data: places.map(([place, address, rating, reviews]) => ({
            Name: place,
            Address: address,
            Rating: rating,
            Reviews: reviews,
          })),
          startedAt: nowMs - 188_000,
          finishedAt: nowMs - 40_000 + n * 1000,
        }),
      ),
    });
  }
  batch.tally = tallyOf(batch.tasks);

  const day = (offset, hour) => {
    const date = new Date(nowMs);
    date.setDate(date.getDate() - offset);
    date.setHours(hour, 0, 0, 0);
    return date;
  };
  const routines = [
    {
      id: "routine-daily",
      name: "Daily account check",
      prompt:
        "Sign in check: open the account page, confirm it is signed in, and report any notice or warning.",
      startUrl: "https://shop.example.com/account",
      profileIds: [
        id("Shop · US"),
        id("Shop · UK"),
        id("Ads 01"),
        id("Social · Main"),
      ],
      schedule: {
        cron: "0 9 * * *",
        timezone: Intl.DateTimeFormat().resolvedOptions().timeZone,
      },
      maxCreditsPerRun: 20,
      concurrency: 2,
      enabled: true,
      nextRunAt: new Date(day(-1, 9)).toISOString(),
      createdAt: day(9, 9).toISOString(),
      updatedAt: day(9, 9).toISOString(),
    },
    {
      id: "routine-match",
      name: "Proxy and fingerprint match",
      prompt: chats[1].turns[0].text,
      startUrl: null,
      profileIds: [id("Ads 01"), id("Ads 02")],
      schedule: null,
      maxCreditsPerRun: null,
      concurrency: null,
      enabled: true,
      nextRunAt: null,
      createdAt: day(3, 14).toISOString(),
      updatedAt: day(3, 14).toISOString(),
    },
    {
      id: "routine-prices",
      name: "Weekly price report",
      prompt:
        "Search the store for headphones and list the three lowest prices.",
      startUrl: "https://store.example.com",
      profileIds: [id("Price watch"), id("Market research")],
      schedule: {
        cron: "0 8 * * 1",
        timezone: Intl.DateTimeFormat().resolvedOptions().timeZone,
      },
      maxCreditsPerRun: null,
      concurrency: null,
      enabled: true,
      nextRunAt: new Date(day(-3, 8)).toISOString(),
      createdAt: day(20, 8).toISOString(),
      updatedAt: day(20, 8).toISOString(),
    },
  ];
  const SUMMARIES = {
    "Shop · US": "Signed in. No notices.",
    "Shop · UK": "Signed in. A new policy notice about returns.",
    "Ads 01": "Signed in. Billing method expires next month.",
    "Social · Main": "Signed in. No notices.",
  };
  const routineRuns = [0, 1, 2, 3].flatMap((offset) =>
    routines[0].profileIds.map((profileId) => {
      const name = data.profiles.find((p) => p.id === profileId).name;
      // By the age, not the hour: today's 9:00 may still be ahead.
      const ranAt = nowMs - (6 + offset * 24) * 60 * MIN;
      const failed = offset === 2 && name === "Social · Main";
      return {
        runId: `rr-${offset}-${profileId}`,
        batchId: `rb-${offset}`,
        profileId,
        status: failed ? "failed" : "done",
        summary: failed ? null : SUMMARIES[name],
        creditsUsed: 4 + ((offset * 7 + name.length) % 6),
        error: failed ? "The page did not load" : null,
        createdAt: new Date(ranAt).toISOString(),
        finishedAt: new Date(ranAt + 3 * MIN).toISOString(),
      };
    }),
  );

  const summary = (chat) => ({
    id: chat.id,
    title: chat.title,
    profileId: chat.profileId,
    profileName:
      data.profiles.find((p) => p.id === chat.profileId)?.name ?? null,
    createdAt: chat.createdAt,
    updatedAt: chat.updatedAt,
    status: chat.turns.at(-1)?.status ?? null,
    turns: chat.turns.length,
  });
  const copy = (value) => JSON.parse(JSON.stringify(value));

  // Fields a routine gained later; null keeps each at its default.
  for (const routine of routines) {
    Object.assign(routine, {
      effort: null,
      pace: null,
      caps: null,
      autonomy: "ask",
      output: null,
      playbookIds: [],
      hook: null,
    });
  }

  Object.assign(handlers, {
    list_agent_inbox: [],
    list_agent_playbooks: [],
    list_agent_templates: { templates: [], canShare: false },
    take_template_link: null,
    list_agent_subscriptions: [],
    list_agent_chats: () =>
      chats.map(summary).sort((a, b) => b.updatedAt - a.updatedAt),
    get_agent_chat: (args) =>
      copy(chats.find((chat) => chat.id === args.chatId)),
    list_agent_batches: () => [copy(batch)],
    get_agent_task_steps: (args) => {
      const item = batch.tasks.find((t) => t.profileId === args.profileId);
      if (!item?.lastStep) return [];
      return options.shops
        ? [
            step(
              0,
              "act",
              "Opens the seller page",
              item.lastStep.url,
              nowMs - 90_000,
            ),
            step(1, "observe", "Signed in, two notices", null, nowMs - 80_000),
            step(
              2,
              "act",
              "Opens the orders",
              item.lastStep.url,
              nowMs - 60_000,
            ),
            step(
              3,
              "observe",
              "Orders of the last 24 hours are on one page",
              null,
              nowMs - 40_000,
            ),
            copy(item.lastStep),
          ]
        : [copy(item.lastStep)];
    },
    list_agent_routines: () => copy(routines),
    list_agent_routine_runs: (args) =>
      args.id === "routine-daily" ? copy(routineRuns) : [],
    capture_profile_preview: (args) => {
      const page = pageOf.get(args.profileId);
      return page && page !== "blank" ? shot(page) : null;
    },
    run_agent_routine: (args) => {
      const routine = routines.find((item) => item.id === args.id);
      const started = {
        ...copy(batch),
        id: `run-${Date.now()}`,
        routineId: routine.id,
        prompt: routine.prompt,
        tasks: (args.profileIds || routine.profileIds).map((profileId) => ({
          ...task(data.profiles.find((p) => p.id === profileId).name, "queued"),
        })),
      };
      started.tally = tallyOf(started.tasks);
      return started;
    },
  });

  // The live part: a chat that keeps working and a run that moves on.
  const CHAT_STEPS = [
    ["observe", "Seven new comments on yesterday's post"],
    ["act", "Liking the comment from @nora.k"],
    ["act", "Liking the comment from @tomas_r"],
    ["observe", "One comment asks about shipping to Canada"],
    ["think", "That one needs a reply; asking first"],
  ];
  const CHAT_RESULT =
    "Liked **5** friendly comments. One asks about shipping to Canada; I left it for you.";
  const chatTick = (index) => {
    const chat = chats[2];
    const current = chat.turns[0];
    const at = Date.now();
    if (index < CHAT_STEPS.length) {
      const [kind, value] = CHAT_STEPS[index];
      current.steps = [
        ...current.steps,
        {
          ...step(
            current.steps.length,
            kind,
            value,
            index === 0 ? "https://social.example.net/posts/2207" : null,
            at,
          ),
          point: point(0.3, [0.46, 0.33, 0.54, 0.76, 0.76][index]),
        },
      ];
      current.creditsUsed += 2;
    } else {
      current.status = "done";
      current.result = CHAT_RESULT;
      current.finishedAt = at;
    }
    chat.updatedAt = at;
    emit("agent-chat-turn", {
      chatId: chat.id,
      index: 0,
      updatedAt: at,
      turn: copy(current),
    });
  };
  // What the shops do next: a step, the end with its row, or a start.
  const SHOP_TICKS = [
    ["Shop · DE", "Notes the refund request", [0.3, 0.34]],
    ["Shop · FR", null],
    ["Shop · CA", "Counts the orders of the last 24 hours", [0.44, 0.2]],
    ["Shop · AU", "Opens the seller page", null],
    ["Shop · DE", null],
    ["Shop · ES", "Opens the message of the buyer", [0.86, 0.2]],
  ];
  const shopTick = (index) => {
    const [name, words, place] = SHOP_TICKS[index % SHOP_TICKS.length];
    const at = Date.now();
    const item = batch.tasks.find((t) => t.profileId === id(name));
    const [, , host, count, problems] = SHOPS.find((s) => s[0] === name);
    if (words) {
      if (item.status === "queued") pageOf.set(item.profileId, "blank");
      item.status = "running";
      item.lastStep = step(
        20 + index,
        "act",
        words,
        `https://${host}/orders`,
        at,
      );
      item.creditsUsed += 1;
      if (place) item.pointer = point(place[0], place[1]);
    } else {
      item.status = "done";
      item.finishedAt = at;
      item.result = `${count} new orders. ${problems}.`;
      item.data = { "New orders": count, Problems: problems };
    }
    batch.tally = tallyOf(batch.tasks);
    emit("agent-batch", copy(batch));
  };
  const runTick = (index) => {
    if (options.shops) {
      shopTick(index);
      return;
    }
    const at = Date.now();
    const order = [
      ["Ads 02", "done"],
      ["Price watch", "running"],
      ["Social · Brand", "step"],
      ["Market research", "step"],
      ["Travel deals", "running"],
      ["Social · Brand", "done"],
    ];
    const [name, change] = order[index % order.length];
    const item = batch.tasks.find((t) => t.profileId === id(name));
    readingIndex += 1;
    if (change === "done") {
      item.status = "done";
      item.result = RESULTS[readingIndex % RESULTS.length];
      item.finishedAt = at;
    } else {
      if (item.status === "queued") item.startedAt = at;
      item.status = "running";
      Object.assign(item, reading(name, item.stepCount));
    }
    batch.tally = tallyOf(batch.tasks);
    emit("agent-batch", copy(batch));
  };

  window.__agentDemo = {
    /** Starts the live part on the page's clock: steps every `every` ms. */
    play({ every = 900, chat = true, run = true, steps = 6 } = {}) {
      for (let n = 0; n < steps; n += 1) {
        window.setTimeout(
          () => {
            if (chat) chatTick(n);
            if (run) runTick(n);
          },
          every * (n + 1),
        );
      }
    },
  };
})();
