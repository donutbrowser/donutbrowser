import path from "node:path";
import { defineConfig, mergeConfig, type Plugin } from "vite";
import app from "../../vite.config.ts";

const root = path.join(import.meta.dirname, "../..");

/** The page starts with the demo, and the demo starts the app. */
const startWithDemo: Plugin = {
  name: "start-with-demo",
  transformIndexHtml: {
    order: "pre",
    handler: (html) =>
      html
        .replace("/src/main.tsx", "/scripts/web-demo/main.ts")
        .replace(
          "<head>",
          '<head>\n    <meta name="robots" content="noindex" />\n    <title>Donut Browser</title>',
        ),
  },
};

/**
 * How the task box starts in the play: with a number to bring back, as a
 * template of one's own asks for, and with "Act on its own", because the agent
 * sends the answers without a question. Both are choices of the box.
 */
const BOX: [from: string, to: string][] = [
  [
    "useState<AgentColumn[]>([])",
    "useState<AgentColumn[]>(() => window.donutColumns?.() ?? [])",
  ],
  [
    "useState<RunSettings>(DEFAULT_RUN_SETTINGS)",
    "useState<RunSettings>(() => ({ ...DEFAULT_RUN_SETTINGS, ...window.donutSettings?.() }))",
  ],
];
const fillBox: Plugin = {
  name: "fill-box",
  enforce: "pre",
  transform(code, id) {
    if (!id.endsWith("/agent-chat/composer.tsx")) return;
    let next = code;
    for (const [from, to] of BOX) {
      if (!next.includes(from)) this.error(`The task box has no "${from}"`);
      next = next.replace(from, () => to);
    }
    return { code: next, map: null };
  },
};

type Change = [from: string, to: string];
/**
 * The website goes on while the app starts and changes what it shows. So the
 * demo lets React build these views in small steps, next to the movement.
 */
const SMOOTH: Record<string, Change[]> = {
  "/src/main.tsx": [
    [
      "createRoot(root).render(",
      "const app = createRoot(root);\nstartTransition(() => app.render(",
    ],
    ["  </StrictMode>,\n);", "  </StrictMode>,\n));"],
  ],
  // A picture that stays in the memory of the page is not fetched back from the graphics card.
  "/src/components/live-picture.tsx": [
    [
      'getContext("2d", { alpha: false })',
      'getContext("2d", { alpha: false, willReadFrequently: true })',
    ],
  ],
  // Loaded on demand, the task page shows nothing first. Here it is there.
  "/src/app/page.tsx": [
    [
      'const AgentPage = lazyNamed(\n  () => import("@/components/agent-page"),\n  "AgentPage",\n);',
      'import { AgentPage } from "@/components/agent-page";',
    ],
  ],
  "/profile-grid/use-area-select.ts": [
    [
      "latest.current.onSelect(\n          paintedSelection(\n            before,\n            covered.map((index) => order[index]),\n          ),\n        );",
      "startTransition(() => latest.current.onSelect(paintedSelection(before, covered.map((index) => order[index]))));",
    ],
  ],
  "/profile-table/agent-task-menu.tsx": [
    ["onClick={onNewTask}", "onClick={() => startTransition(onNewTask)}"],
  ],
  "/agent-chat/workspace.tsx": [
    [
      'select({ kind: "run", id: batch.id });',
      'startTransition(() => select({ kind: "run", id: batch.id }));',
    ],
  ],
};
const buildInSteps: Plugin = {
  name: "build-in-steps",
  enforce: "pre",
  transform(code, id) {
    const file = Object.keys(SMOOTH).find((name) => id.endsWith(name));
    if (!file) return;
    let next = code;
    for (const [from, to] of SMOOTH[file] ?? []) {
      if (!next.includes(from))
        this.error(`${file} has changed: it has no "${from}"`);
      next = next.replace(from, () => to);
    }
    return {
      code: `import { startTransition } from "react";\n${next}`,
      map: null,
    };
  },
};

export default defineConfig((env) =>
  mergeConfig(app(env), {
    root,
    // The website serves it from a folder.
    base: "./",
    // Only the recordings of the tips are there, and the demo has no tips.
    publicDir: false,
    plugins: [startWithDemo, fillBox, buildInSteps],
    build: { outDir: process.argv.at(-1), emptyOutDir: true },
  }),
);
