import { defineConfig, devices } from "@playwright/test";

// Run through `pnpm e2e` (e2e/run.mjs): it starts PostgreSQL, jft-server and
// `vite preview`, then sets E2E_BASE_URL and the Super Administrator's
// credentials for these tests.
export default defineConfig({
  testDir: "e2e",
  timeout: 60_000,
  expect: { timeout: 10_000 },
  fullyParallel: false,
  workers: 1,
  retries: 0,
  reporter: [["list"]],
  use: {
    baseURL: process.env.E2E_BASE_URL,
    locale: "ru-RU",
    trace: "retain-on-failure",
    screenshot: "only-on-failure",
  },
  projects: [
    {
      name: "chromium",
      use: {
        ...devices["Desktop Chrome"],
        viewport: { width: 1440, height: 1000 },
        // A system-wide HTTP proxy must not catch requests to 127.0.0.1.
        launchOptions: { args: ["--no-proxy-server"] },
      },
    },
  ],
});
