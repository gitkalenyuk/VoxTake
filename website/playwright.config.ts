import {defineConfig} from "@playwright/test";

export default defineConfig({
  testDir: "./tests",
  outputDir: "../logs/pages-tests",
  reporter: "line",
  workers: 2,
  use: {
    baseURL: "http://127.0.0.1:1445/VoxTake/",
    reducedMotion: "reduce",
    screenshot: "only-on-failure",
  },
  projects: [
    {name: "chromium", use: {
      browserName:"chromium",
      launchOptions: process.env.VOXTAKE_CHROMIUM ? {executablePath: process.env.VOXTAKE_CHROMIUM} : {},
    }},
    {name: "webkit", use: {browserName:"webkit"}},
    {name: "firefox", use: {browserName:"firefox"}},
  ],
  globalSetup: "./tests/server.mjs",
});
