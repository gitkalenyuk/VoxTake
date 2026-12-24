import { test, expect, type Page } from "@playwright/test";

async function settle(page: Page) {
  await page.evaluate(async () => {
    await document.fonts.ready;
    await Promise.all([...document.images].map(img => img.decode().catch(() => undefined)));
    await new Promise(resolve => requestAnimationFrame(() => requestAnimationFrame(resolve)));
  });
}

async function screen(page: Page, name: string) {
  await settle(page);
  if (process.env.VOXTAKE_SHOTS) {
    await page.screenshot({path: `logs/${name}.png`, animations: "disabled"});
  }
  const clipped = await page.evaluate(() => {
    const issues: string[] = [];
    const elements = document.querySelectorAll<HTMLElement>(".view.is-active, .app, .stage-main, .transport, .stage-config, .prompt-top, .view-head, .group, .drawer, .tk-head, .pr-bar, .welcome-copy, .panel, .meter, .row, .side-h, .tb-status, .rail, button");
    for (const el of elements) {
      if (!el.offsetWidth || el.closest("[hidden]")) continue;
      const r = el.getBoundingClientRect();
      if (r.right > innerWidth + 2 || r.left < -2 || (el.matches(".meter") && el.scrollHeight > el.clientHeight + 3) || (el.scrollWidth > el.clientWidth + 3 && !el.matches(".tb-project,.pill,.map-row,.rail-btn,.card,.recent-row,.ready-row,.chip"))) {
        issues.push(`${el.id || el.className} ${el.scrollWidth}/${el.clientWidth} @ ${r.left.toFixed()}..${r.right.toFixed()}`);
      }
    }
    return issues.slice(0, 10);
  });
  expect.soft(clipped, name).toEqual([]);
}

test("idle waves animate and stop when reduced motion is enabled", async ({ page }) => {
  await page.emulateMedia({ reducedMotion: "no-preference" });
  await page.goto("/?home");
  const bar = page.locator(".welcome-wave i").first();
  await expect(bar).toBeVisible();
  const moving = () => bar.evaluate(el => el.getAnimations().some(a => a.playState === "running"));
  await expect.poll(moving).toBe(true);
  await page.emulateMedia({ reducedMotion: "reduce" });
  await expect.poll(moving).toBe(false);
  await page.goto("/");
  await expect(page.locator("#stage-canvas")).toBeVisible();
  await settle(page);
  const waveChanged = () => page.locator("#stage-canvas").evaluate(async canvas => {
    const snapshot = () => (canvas as HTMLCanvasElement).toDataURL();
    const initial = snapshot();
    await new Promise(resolve => setTimeout(resolve, 180));
    return initial !== snapshot();
  });
  await expect.poll(waveChanged).toBe(false);
  await page.emulateMedia({ reducedMotion: "no-preference" });
  await expect.poll(waveChanged).toBe(true);
  await page.emulateMedia({ reducedMotion: "reduce" });
  await expect.poll(waveChanged).toBe(false);
});

test("dark take labels open with readable text when motion is reduced", async ({ page, browserName }) => {
  await page.addInitScript(() => localStorage.setItem("voxtake.theme", "dark"));
  await page.goto("/");
  await page.click("#b-prev");
  if (browserName === "webkit") await expect(page.locator("html")).toHaveClass(/\bmac\b/);
  const firstFrame = await page.locator(".t-id").first().evaluate(label => {
    const color = getComputedStyle(label);
    const root = getComputedStyle(document.documentElement);
    return {foreground: color.color, ink: root.color, transitions: color.transitionDuration};
  });
  expect(firstFrame.ink).toBe("rgb(240, 240, 251)");
  expect(firstFrame.foreground).toBe(firstFrame.ink);
  expect(firstFrame.transitions).toBe("0s");
});

test("minimum width accommodates desktop window controls and long device names", async ({ page }) => {
  await page.setViewportSize({width:920,height:620});
  await page.emulateMedia({ reducedMotion: "reduce" });
  await page.goto("/");
  await expect(page.locator("#phrase-map .map-row")).toHaveCount(3);
  await page.evaluate(() => {
    document.querySelector<HTMLElement>(".tb-win")!.hidden = false;
    document.querySelector("#pill-mic-text")!.textContent = "USB · Багатоканальний студійний мікрофон для тестування";
    document.querySelector("#tb-project b")!.textContent = "Довга назва робочого проєкту ".repeat(5);
  });
  await screen(page, "win-controls");
  await page.click("[data-view=models]");
  await expect(page.locator("#models-local .row").first()).toBeVisible();
  await screen(page,"win-controls-models");
  await page.evaluate(() => document.documentElement.classList.add("mac"));
  await screen(page,"mac-controls-models");
  await page.click("[data-view=projects]");
  await page.click("#b-archive");
  await expect(page.locator("#project-cards")).toContainText("Архів порожній");
  await screen(page,"empty-archive");
});

for (const [width, height] of [[1360, 880],[920,620],[1100,720],[1700,1020]]) {
  test(`layout ${width}`, async ({ page }) => {
    const errors: string[] = [];
    page.on("pageerror", e => errors.push(e.message));
    await page.setViewportSize({width,height});
    await page.goto("/");
    await expect(page.locator("#stage-grid")).toBeVisible();
    await expect(page.locator("#phrase-map .map-row")).toHaveCount(3);
    await screen(page, `stage-${width}`);
    await page.click("#b-prev");
    await expect(page.locator("#st-n")).toHaveText("01");
    await screen(page, `stage-take-${width}`);
    await page.click("#b-focus");
    await screen(page, `focus-${width}`);
    await page.keyboard.press("Escape");
    await page.click("#theme-toggle");
    await screen(page, `night-${width}`);
    await page.click("#theme-toggle");
    for (const name of ["script","projects","styles","models","settings"]) {
      await page.click(`.rail-btn[data-view=${name}]`);
      await expect(page.locator(`#view-${name}`)).toBeVisible();
      if (name === "styles") await page.locator("#style-cards button").first().click();
      if (name === "models") await expect(page.locator("#models-local .row").first()).toBeVisible();
      if (name === "settings") await expect(page.locator("#s-device")).toBeVisible();
      await screen(page, `${name}-${width}`);
    }
    await page.goto("/?home");
    await expect(page.locator("#try-demo")).toBeVisible();
    await screen(page, `home-${width}`);
    expect(errors).toEqual([]);
  });
}

for (const [name, width, height] of [["takes",1120,760],["takes",820,520],["prompter",960,300],["prompter",520,180]] as const) {
  test(`${name} ${width}`, async ({ page }) => {
    await page.setViewportSize({width,height});
    await page.goto(`/${name}.html`);
    await expect(page.locator(name === "takes" ? ".tk-take" : ".tp-cur").first()).toBeVisible();
    await screen(page, `${name}-${width}`);
  });
}
