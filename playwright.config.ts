import { defineConfig } from "@playwright/test";

const baseURL = "http://127.0.0.1:1439";
export default defineConfig({
  testDir: "./tests",
  outputDir: "./logs/playwright",
  reporter: "line",
  workers: 2,
  use: {
    baseURL,
    viewport: { width: 1360, height: 880 },
    reducedMotion: "reduce",
    screenshot: "only-on-failure",
    launchOptions: process.env.VOXTAKE_CHROMIUM ? { executablePath: process.env.VOXTAKE_CHROMIUM } : {},
  },
  globalSetup: "./tests/server.ts",
});
