import path from "node:path";
import { defineConfig } from "vite";

/** The windows of the demo as one file with a fixed name, for the page around the app. */
export default defineConfig({
  root: import.meta.dirname,
  publicDir: false,
  build: {
    outDir: process.argv.at(-1),
    emptyOutDir: false,
    assetsInlineLimit: 100_000,
    lib: {
      entry: path.join(import.meta.dirname, "main.ts"),
      formats: ["es"],
      fileName: () => "stage.js",
    },
  },
});
