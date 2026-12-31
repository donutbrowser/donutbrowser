/**
 * The guides of the website and the pictures each one needs. `run` is the
 * recorded task in `src/data/template-runs` of the website, and `at` is the
 * second of that task a picture shows. `site` says which page of the demo
 * sites a profile has open then: [site, sign-in, path].
 */
const TEAM = [
  ["Support inbox", "nl", "linux", "Team"],
  ["Price watch", "nl", "linux", "Research"],
  ["Supplier search", "pl", "macos", "Research"],
];

const slug = (label) =>
  label
    .toLowerCase()
    .normalize("NFD")
    .replaceAll(/\p{M}/gu, "")
    .replaceAll("&", "and")
    .replaceAll(" ", "-");

/** A guide without a recording shows rows that are invented, and says so. */
const sample = (labels, columns, rows) => ({
  seconds: 60,
  credits: 0,
  effort: "fast",
  profiles: labels.map((label) => ({ label, credits: 0 })),
  columns: columns.map((name) => ({ name, type: "text" })),
  rows,
  steps: labels.map((label) => ({ t: 1, text: "", profile: label })),
  pages: [],
});

const MENU = ["Cloudrow", "Paywell", "Insura"];
const GERMAN = ["Shiphaven", "Taxlio", "Powergrid"];

export const GUIDES = {
  "check-orders-in-several-shops": {
    run: "check-shops",
    title: "Check my shops for new orders",
    text: "Open the seller dashboard of this profile's shop. Count the orders of the last 24 hours and note every order that has a problem, such as a missing address or a refund request. Do not change anything.",
    suggestion: "orders",
    columns: [
      { name: "New orders", type: "number" },
      { name: "Problems", type: "text", from: "Status" },
    ],
    words: { "All good": "None" },
    group: "Shops",
    routes: ["de", "gb", "fr", "jp", "it", "us", "se", "pl"],
    others: TEAM,
    site: (label, at) => [
      "market",
      `shop=${slug(label)}`,
      label === "Tidewear" && at > 60 ? "/health" : "/orders",
    ],
    views: [
      { view: "select", height: 530 },
      { view: "ask", height: 676 },
      { view: "watch", at: 55, height: 720 },
      { view: "result", height: 690 },
      { view: "page", name: "warning", of: "Tidewear", at: 90, height: 500 },
      { view: "repeat", height: 440 },
    ],
  },
  "download-invoices-from-supplier-portals": {
    run: "collect-invoices",
    title: "Download last month's invoices",
    text: "Open the supplier portal of this profile, where I am signed in. Open the billing page and find the invoice for November 2026. A credit note or an account statement is not an invoice. Click its download link once, then look in the list of downloads to see that the file is there.\nWrite the total as a number with a point for the cents, for example 1234.50.\nIf the site asks for a code or a captcha, stop and tell me. Do not pay an invoice and do not change billing details.",
    columns: [
      { name: "Invoice number", type: "text" },
      { name: "Total", type: "number" },
      { name: "Currency", type: "text" },
      { name: "Downloaded", type: "bool" },
    ],
    group: "Suppliers",
    routes: ["de"],
    others: TEAM,
    site: (label) => [
      slug(label),
      null,
      MENU.includes(label)
        ? "/documents"
        : GERMAN.includes(label)
          ? "/rechnungen"
          : ["Adlane", "Fleeto"].includes(label)
            ? "/billing?page=2"
            : "/billing",
    ],
    repeat: {
      cron: "0 9 5 * *",
      text: "Open the supplier portal of this profile, where I am signed in. Open the billing page and find the invoice of last month. A credit note or an account statement is not an invoice. Click its download link once, then look in the list of downloads to see that the file is there.\nWrite the total as a number with a point for the cents, for example 1234.50.\nIf the site asks for a code or a captcha, stop and tell me. Do not pay an invoice and do not change billing details.",
    },
    views: [
      { view: "select", height: 850 },
      { view: "ask", height: 720 },
      { view: "watch", at: 46, height: 720 },
      { view: "page", name: "portal", of: "Cloudrow", height: 430 },
      { view: "result", height: 1020 },
      { view: "repeat", height: 600 },
    ],
  },
  "post-for-several-clients": {
    run: "post-for-clients",
    title: "Post the new opening hours",
    text: "Open the social account of this profile. Read its last 5 posts. Write a new post about new opening hours from Monday: 9 to 18 in the same tone and language, under 280 characters. Use only the facts of this task: add no days, times, prices or offers. Show me the text and ask me before you post it. If the site asks for a code or a captcha, stop and tell me.",
    columns: [
      { name: "Post", type: "text" },
      { name: "Posted", type: "bool" },
    ],
    asks: {
      effect: "post",
      column: "Post",
      control: "Post",
      host: "social.example",
    },
    group: "Clients",
    routes: ["fr", "de", "nl", "de", "gb", "us"],
    others: TEAM,
    site: (label) => ["social", `as=${slug(label)}`, "/"],
    views: [
      { view: "select", height: 530 },
      { view: "ask", height: 640 },
      { view: "watch", at: 9, waits: true, height: 700 },
      { view: "page", name: "posts", of: "Café Orla", height: 460 },
      { view: "result", height: 600 },
    ],
  },

  "amazon-returns-report": {
    run: "amazon-returns-report",
    title: "Amazon returns report",
    template: "returnRequests",
    fields: { period: "1 October to 31 December 2026" },
    columns: ["Reason", "Returns", "Sellable again", "What buyers write"],
    group: "Shops",
    routes: ["us"],
    others: TEAM,
    site: () => ["seller", "account=us", "/returns"],
    views: [
      { view: "template", height: 620 },
      { view: "page", name: "report", height: 640 },
      { view: "result", height: 560 },
    ],
  },
  "amazon-account-health": {
    run: "amazon-account-health",
    title: "Amazon account health",
    template: "sellerAccountHealth",
    columns: [
      "Account",
      "Rating",
      "State",
      "Closest to its limit",
      "Open issues",
    ],
    group: "Amazon",
    routes: ["us", "gb", "de"],
    others: TEAM,
    site: (label) => [
      "seller",
      `account=${{ "United States": "us", "United Kingdom": "uk", Germany: "de" }[label]}`,
      "/health",
    ],
    views: [
      { view: "select", height: 380 },
      { view: "ask", height: 610 },
      { view: "watch", at: 5, height: 640 },
      { view: "page", name: "germany", of: "Germany", height: 580 },
      { view: "result", height: 450 },
      { view: "repeat", height: 690 },
    ],
  },
  "answer-amazon-buyer-messages": {
    run: "amazon-buyer-messages",
    title: "Amazon buyer messages",
    template: "buyerMessages",
    fields: {
      name: "Mia, Northlight Goods",
      rules: "Lost parcel after 7 days: new one. Returns 30 days",
    },
    columns: ["Topic", "Message", "Needs you", "Answer", "Hours left"],
    asks: {
      effect: "message",
      control: "Send the answer",
      host: "seller.example",
      content: `SM-7741: Your lamp is on its way. It is now at our depot in Leeds, arriving on Tuesday. I'm sorry for the wait. Mia, Northlight Goods

SM-7765: Your invoice for order 7765 is in the order details in your Sample Market account, where you can download it. Mia, Northlight Goods

SM-7718: Ja, die Mütze passt. Größe M ist für 57 bis 59 cm. Mia, Northlight Goods`,
    },
    group: "Support",
    routes: ["us"],
    others: TEAM,
    site: () => ["seller", "account=us", "/messages"],
    views: [
      { view: "template", height: 640 },
      { view: "page", name: "messages", height: 620 },
      { view: "watch", name: "approve", at: 55, waits: true, height: 760 },
      { view: "result", height: 560 },
    ],
  },
  "track-competitor-prices": {
    run: "competitor-price-tracker",
    title: "Competitor price tracker",
    template: "competitorPriceTracker",
    fields: {
      links:
        "https://bean-and-burr.example/p/hand-grinder-m2\nhttps://kaffeehaus.example/p/hand-grinder-m2\nhttps://brewroom.example/p/hand-grinder-m2",
      place: "Berlin, 10115",
      product: "Hand grinder M2, steel, 30 g",
    },
    columns: [
      "Shop",
      "Ours",
      "Price",
      "Shipping",
      "Total",
      "In stock",
      "Condition",
    ],
    group: "Research",
    routes: ["de"],
    others: TEAM.slice(0, 1),
    site: (_, at) => [
      at > 9 ? "brewroom" : "grindhaus",
      null,
      "/p/hand-grinder-m2",
    ],
    views: [
      { view: "template", height: 700 },
      { view: "watch", at: 11, height: 660 },
      { view: "page", name: "other", height: 480 },
      { view: "result", height: 560 },
      { view: "repeat", height: 770 },
    ],
  },
  "analyze-product-reviews": {
    run: "product-review-analysis",
    title: "Product review analysis",
    template: "reviewSummary",
    fields: {
      product: "https://kitchenry.example/hand-blender",
      number: "100",
    },
    columns: ["Sentence", "Theme", "Tone", "Stars", "Month"],
    group: "Research",
    routes: ["de"],
    others: TEAM,
    site: () => ["kitchenry", null, "/hand-blender/reviews?sort=newest"],
    views: [
      { view: "template", height: 640 },
      { view: "page", name: "reviews", height: 600 },
      { view: "result", height: 900 },
    ],
  },
  "reply-to-comments-for-clients": {
    run: "auto-reply-comments",
    title: "Comment replies",
    template: "replyComments",
    fields: {
      days: "2",
      facts:
        "Fits a 15 inch laptop. Ships to the EU and Norway, 3 to 5 days. Black is back in March",
    },
    columns: ["Comment", "Kind", "Needs you", "Draft"],
    asks: {
      effect: "post",
      control: "Post reply",
      host: "photos.example",
      content: `Does it fit a 15 inch laptop?
Yes, it fits a 15 inch laptop.

When is black back?
Black is back in March.

Do you ship to Norway?
Yes, we ship to Norway in 3 to 5 days.`,
    },
    group: "Clients",
    routes: ["de"],
    others: TEAM,
    site: () => ["photos", null, "/p/tote"],
    views: [
      { view: "template", height: 640 },
      { view: "page", name: "comments", height: 620 },
      { view: "watch", name: "approve", at: 34, waits: true, height: 760 },
      { view: "result", height: 560 },
    ],
  },
  "track-ad-spend": {
    run: "ad-spend-tracker",
    title: "Ad spend tracker",
    template: "adBudgetPacing",
    fields: { page: "the campaign page of this account", budget: "6000" },
    columns: ["Account", "Spent", "Budget", "Expected", "Problem"],
    group: "Ads",
    routes: ["de", "nl", "fr"],
    others: TEAM,
    site: (label) => ["ads", `account=${label.split(" ")[1]}`, "/campaigns"],
    views: [
      { view: "select", height: 380 },
      { view: "ask", height: 690 },
      { view: "watch", at: 80, height: 640 },
      { view: "page", name: "campaigns", of: "Account 6", height: 400 },
      { view: "result", height: 450 },
      { view: "repeat", height: 690 },
    ],
  },
  "find-disapproved-ads": {
    run: "disapproved-ads-checker",
    title: "Disapproved ads",
    template: "disapprovedAdsCheck",
    columns: ["Account", "Policy", "Days stopped", "Kind", "Suggested change"],
    // One row for each refused ad. The fourth account has none.
    rows: (label, rows) =>
      ({
        "Account 3": [rows[0]],
        "Account 7": [rows[1]],
        "Account 10": [rows[2]],
      })[label] ?? [],
    group: "Ads",
    routes: ["de", "nl", "fr", "gb"],
    others: TEAM,
    site: (label, at) => [
      "ads",
      `account=${label.split(" ")[1]}`,
      at ? "/ads" : "/ads/309",
    ],
    views: [
      { view: "select", height: 380 },
      { view: "ask", height: 690 },
      { view: "page", name: "ad", of: "Account 3", height: 480 },
      { view: "result", height: 500 },
      { view: "repeat", height: 690 },
    ],
  },
  "check-affiliate-links": {
    run: "affiliate-link-checker",
    title: "Affiliate link checker",
    template: "offerLinks",
    fields: {
      links:
        "vpn-us https://go.example/vpn-us\nshoes-de https://go.example/shoes-de\ncourse-de https://go.example/course-de",
      country: "Germany",
    },
    columns: ["Link", "Final page", "State", "Why"],
    group: "Research",
    routes: ["de"],
    others: TEAM,
    site: () => ["kontoo", null, "/bonus"],
    views: [
      { view: "template", height: 640 },
      { view: "watch", at: 24, height: 660 },
      { view: "result", height: 560 },
      { view: "repeat", height: 660 },
    ],
  },
  "check-landing-pages": {
    run: "landing-page-checker",
    title: "Landing page checker",
    template: "landingPageCheck",
    fields: {
      page: "https://tidewell.example/trial",
      ad: "Try it 14 days free, no card",
      email: "test@tidewell.example",
    },
    columns: ["Check", "Result", "What it saw"],
    group: "Ads",
    routes: ["de"],
    others: TEAM,
    site: () => ["tidewell", null, "/trial"],
    views: [
      { view: "template", height: 660 },
      { view: "page", name: "trial", height: 620 },
      { view: "watch", at: 45, height: 660 },
      { view: "result", height: 700 },
    ],
  },
  "google-rank-by-country": {
    sample: sample(
      ["Berlin", "London", "New York", "Paris", "Tokyo"],
      ["Country", "Position", "Our page", "Above us"],
      [
        ["Germany", "4", "/de/standing-desk", "office-nord.example"],
        ["United Kingdom", "7", "/standing-desk", "deskhouse.example"],
        ["United States", "12", "/standing-desk", "upright.example"],
        ["France", "not in top 20", "", "bureau.example, assis.example"],
        ["Japan", "18", "/standing-desk", "tsukue.example"],
      ],
    ),
    title: "Google rank by country",
    template: "rankByCountry",
    fields: { keyword: "standing desk", domain: "desks.example" },
    group: "Countries",
    routes: ["de", "gb", "us", "fr", "jp"],
    others: TEAM,
    views: [
      { view: "select", height: 530 },
      { view: "template", height: 620 },
      { view: "ask", height: 720 },
      { view: "result", height: 560, skip: 56 },
      { view: "repeat", height: 660 },
    ],
  },
  "google-maps-to-excel": {
    run: "google-maps-to-excel",
    title: "Google Maps to Excel",
    template: "googleMapsToExcel",
    fields: { search: "cafes with garden in Leipzig", number: "60" },
    columns: ["Name", "Rating", "Reviews", "Address", "Open today", "Website"],
    group: "Research",
    routes: ["de"],
    others: TEAM,
    site: () => ["maps", null, "/?q=cafes+with+garden+in+Leipzig"],
    views: [
      { view: "template", height: 620 },
      { view: "watch", at: 13, height: 660 },
      { view: "result", height: 620 },
    ],
  },
  "exhibitor-list-to-excel": {
    run: "exhibitor-list-to-excel",
    title: "Exhibitor list to Excel",
    template: "exhibitorListToTable",
    fields: {
      page: "https://packfair.example/exhibitors",
      fits: "makes packaging machines for small series",
    },
    columns: ["Company", "Booth", "Country", "What it does", "Fits"],
    group: "Research",
    routes: ["de"],
    others: TEAM,
    site: () => ["packfair", null, "/exhibitors?part=2"],
    views: [
      { view: "template", height: 640 },
      { view: "watch", at: 6, height: 660 },
      { view: "result", height: 900 },
    ],
  },
  "enrich-a-company-list": {
    run: "company-list-enrichment",
    title: "Company list enrichment",
    template: "enrichList",
    fields: {
      columns: "employees, what it sells, country, public prices yes or no",
      companies:
        "Fairphone, fairphone.com\nArturia, arturia.com\nElektron, elektron.se\nTrezor, trezor.io",
    },
    columns: ["Company", "What it sells", "People", "Country", "Public prices"],
    group: "Research",
    routes: ["de"],
    others: TEAM,
    views: [
      { view: "template", height: 640 },
      { view: "ask", height: 680 },
      { view: "result", height: 500 },
    ],
  },
  "back-in-stock-alerts": {
    run: "back-in-stock-alert",
    title: "Back in stock alert",
    template: "backInStock",
    fields: {
      links:
        "https://stride.example/runner-3\nhttps://pavement.example/runner-3",
      variant: "42 and 43, black",
    },
    columns: ["Version", "Shop", "State", "Note"],
    group: "Research",
    routes: ["de"],
    others: TEAM,
    site: (_, at) => [
      "stride",
      null,
      "/runner-3",
      (page) => page.selectOption("#size", at ? "42" : "43"),
    ],
    views: [
      { view: "template", height: 620 },
      { view: "watch", at: 9, height: 660 },
      { view: "page", name: "size", height: 460 },
      { view: "result", height: 520 },
      { view: "repeat", height: 660 },
    ],
  },
  "monitor-website-changes": {
    run: "website-change-monitor",
    title: "Page monitor",
    template: "websiteChangeMonitor",
    fields: {
      page: "https://supplier.example/prices",
      part: "the price table and the text above it",
      ignore: "dates, visitor counters, the order of reviews",
    },
    columns: ["Where", "Before", "Now", "Matters"],
    group: "Research",
    routes: ["de"],
    others: TEAM,
    site: () => ["supplier", null, "/prices"],
    views: [
      { view: "template", height: 660 },
      { view: "page", name: "prices", height: 520 },
      { view: "result", height: 520 },
      { view: "repeat", height: 660 },
    ],
  },
  "track-job-postings": {
    run: "job-posting-tracker",
    title: "Job posting tracker",
    template: "jobPostingMonitor",
    fields: {
      pages: "https://firm-one.example/careers\nhttps://firm-two.example/jobs",
      fit: "product design, Berlin or remote in the EU",
    },
    columns: [
      "Job",
      "First seen, days ago",
      "Gone, days ago",
      "State",
      "Place",
    ],
    group: "Research",
    routes: ["de"],
    others: TEAM,
    views: [
      { view: "template", height: 640 },
      { view: "result", height: 420 },
      { view: "repeat", height: 690 },
    ],
  },
  "property-listings-to-table": {
    sample: sample(
      ["Vienna homes"],
      ["Address", "Price", "Area", "Rooms", "Posted on"],
      [
        ["Sample Lane 4, Vienna", "€389,000", "71 m²", "3", "27 Dec 2026"],
        ["Garden Street 18, Vienna", "€412,000", "78 m²", "3", "22 Dec 2026"],
        ["Mill Road 9, Vienna", "€298,000", "52 m²", "2", "19 Dec 2026"],
        ["Station Square 2, Vienna", "€455,000", "84 m²", "4", "18 Dec 2026"],
        ["Harbour Way 31, Vienna", "€349,000", "63 m²", "2", "11 Dec 2026"],
      ],
    ),
    title: "Property listings to a table",
    template: "propertyListingsToTable",
    fields: {
      site: "homes.example",
      city: "Vienna",
      criteria: "2 to 4 rooms, with a balcony, close to the metro",
    },
    group: "Research",
    routes: ["de"],
    others: TEAM,
    views: [
      { view: "template", height: 640 },
      { view: "result", height: 560, skip: 56 },
    ],
  },
  "compare-hotel-prices-by-country": {
    sample: sample(
      ["From Germany", "From the US", "From Japan", "From Brazil"],
      ["Seen from", "Room", "Taxes and fees", "Total", "Offer"],
      [
        ["Germany", "$412", "$38", "$450", "none"],
        ["United States", "$428", "$41", "$469", "member price $441"],
        ["Japan", "$405", "$37", "$442", "mobile price"],
        ["Brazil", "$371", "$34", "$405", "none"],
      ],
    ),
    title: "Hotel price by country",
    template: "hotelPriceByCountry",
    fields: {
      hotel: "https://hotels.example/lisbon/harbour-inn",
      dates: "12 to 15 March",
      guests: "2 adults",
    },
    group: "Countries",
    routes: ["de", "us", "jp", "br"],
    others: TEAM,
    views: [
      { view: "select", height: 380 },
      { view: "template", height: 640 },
      { view: "ask", height: 690 },
      { view: "result", height: 510, skip: 56 },
    ],
  },
  "reply-to-google-reviews": {
    run: "google-review-reply",
    title: "Google review replies",
    template: "replyToGoogleReviews",
    fields: {
      business: "Cafe Linde, Leipzig",
      contact: "hello@linde.example",
      style: "short, warm, no exclamation marks",
    },
    columns: ["Stars", "Review", "Needs you", "Draft"],
    asks: {
      effect: "post",
      control: "Post answer",
      host: "places.example",
      content: `5 stars, plum cake: Thank you for the kind words about the plum cake. Good to hear the garden was a nice surprise.

4 stars, Sundays: Thank you for coming by. We hear you about Sundays being loud.`,
    },
    group: "Clients",
    routes: ["de"],
    others: TEAM,
    site: () => ["places", null, "/reviews?sort=newest"],
    views: [
      { view: "template", height: 660 },
      { view: "page", name: "reviews", height: 640 },
      { view: "watch", name: "approve", at: 47, waits: true, height: 760 },
      { view: "result", height: 600 },
    ],
  },
  "test-checkout-by-country": {
    run: "checkout-by-country",
    title: "Checkout by country",
    template: "checkoutTestByCountry",
    fields: {
      product: "https://mugshop.example/mug",
      address: [
        "United States: 500 Main Street, Austin, 78701",
        "Germany: Invalidenstrasse 1, Berlin, 10115",
        "Ireland: 1 Main Street, Dublin, D01 F5P2",
        "United Kingdom: 12 Mill Lane, Leeds, LS1 4AP",
        "Norway: Storgata 1, Oslo, 0155",
        "Japan: 1-1 Chiyoda, Tokyo, 100-0001",
      ].join("\n"),
    },
    columns: ["Country", "Stopped at", "Result", "Currency", "Payment methods"],
    group: "Countries",
    routes: ["us", "de", "ie", "gb", "no", "jp"],
    others: TEAM,
    site: (label, at) => {
      const from = {
        "United States": "us",
        Germany: "de",
        Ireland: "ie",
        "United Kingdom": "gb",
        Norway: "no",
        Japan: "jp",
      }[label];
      if (at) return ["mugshop", `from=${from}`, "/checkout"];
      return [
        "mugshop",
        `from=${from}`,
        "/checkout",
        async (page) => {
          await page.fill("#n", "Test User");
          await page.fill("#s", "1 Main Street");
          await page.fill("#z", "D01 F5P2");
          await page.fill("#c", "Dublin");
          await page.click("button.main");
          await page.waitForLoadState();
        },
      ];
    },
    views: [
      { view: "select", height: 530 },
      { view: "ask", height: 760 },
      { view: "watch", at: 77, height: 640 },
      { view: "page", name: "ireland", of: "Ireland", height: 560 },
      { view: "result", height: 570 },
    ],
  },
};
