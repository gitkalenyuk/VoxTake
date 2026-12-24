import { defineConfig, devices } from "@playwright/test";

const baseURL = "http://127.0.0.1:1439";
const includeMac = process.env.VOXTAKE_WEBKIT === "1";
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
  },
  projects: [
    { name:"chromium", use:{
      browserName:"chromium",
      launchOptions: process.env.VOXTAKE_CHROMIUM ? {executablePath:process.env.VOXTAKE_CHROMIUM} : {},
    }},
    ...(includeMac ? [{ name:"webkit-mac", use:{
      browserName:"webkit" as const, userAgent:devices["Desktop Safari"].userAgent,
    }}] : []),
  ],
  globalSetup: "./tests/server.ts",
});
