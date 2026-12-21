import path from "node:path";
import tailwindcss from "@tailwindcss/vite";
import react from "@vitejs/plugin-react";
import { defineConfig } from "vitest/config";

// Where `pnpm dev` and `pnpm preview` send /api: a jft-server on this machine.
const apiTarget = process.env.JFT_API_URL ?? "http://127.0.0.1:8080";
const proxy = {
  "/api": { target: apiTarget, changeOrigin: false },
};

export default defineConfig({
  // Served at https://<JFT_DOMAIN>/admin/ (deploy/Caddyfile).
  base: "/admin/",
  plugins: [react(), tailwindcss()],
  resolve: {
    alias: { "@": path.resolve(import.meta.dirname, "src") },
  },
  define: {
    __APP_VERSION__: JSON.stringify(process.env.npm_package_version ?? "0.0.0"),
  },
  server: { host: "127.0.0.1", port: 5173, proxy },
  preview: { host: "127.0.0.1", port: 4173, proxy },
  build: {
    sourcemap: true,
    // The shared core (React, router, Zod, Query, i18next) is one ~700 kB
    // chunk (about 220 kB gzipped); every section is a chunk of its own.
    chunkSizeWarningLimit: 800,
  },
  test: {
    include: ["src/**/*.test.ts"],
    environment: "node",
  },
});
