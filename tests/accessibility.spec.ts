import { test, expect, type Page } from "@playwright/test";
import { AxeBuilder } from "@axe-core/playwright";

async function check(page: Page, view: string) {
  await page.evaluate(async () => {
    await document.fonts.ready;
    await new Promise(resolve => requestAnimationFrame(() => requestAnimationFrame(resolve)));
  });
  const result = await new AxeBuilder({ page })
    .withTags(["wcag2a", "wcag2aa", "wcag21a", "wcag21aa"])
    .analyze();
  const issues = result.violations.map(v => ({
    rule: v.id, count: v.nodes.length,
    nodes: v.nodes.slice(0, 15).map(n => [n.target.join(" "), n.failureSummary?.split("\n").slice(1).join(" ").trim()]),
  }));
  if (issues.length) console.log("AXE " + JSON.stringify({ view, issues }));
  expect.soft(issues, view).toEqual([]);
}

for (const theme of ["light", "dark"]) {
  test("desktop controls and reading contrast · " + theme, async ({ page }) => {
    test.setTimeout(80000);
    await page.addInitScript(color => localStorage.setItem("voxtake.theme", color), theme);
    await page.goto("/");
    await expect(page.locator("#stage-grid")).toBeVisible();
    await page.click("#b-prev");
    await check(page, theme + " studio");
    await page.click("#b-rec");
    await expect(page.locator("#onair-label")).toHaveText("Запис");
    await check(page, theme + " recording");
    await page.click("#b-rec");
    await page.click("#pill-help");
    await check(page, theme + " help");
    await page.keyboard.press("Escape");
    await page.click("#b-edit-phrase");
    await check(page, theme + " editor");
    await page.click("#pe-cancel");
    await page.click("#b-export");
    await check(page, theme + " export");
    await page.keyboard.press("Escape");
    await page.click("#b-edit-phrase");
    page.once("dialog", d => d.accept());
    await page.click("#pe-del");
    await page.click("#map-archive");
    await check(page, theme + " phrase archive");
    await page.click("[data-restore-line]");
    for (const view of ["script", "projects", "styles", "models", "settings"]) {
      await page.click(`.rail-btn[data-view=${view}]`);
      if (view === "script") {
        await page.fill("#f-text", "Місто спить. Дерева шумлять.");
        await page.click("#b-split");
        await expect(page.locator(".ph-text").first()).toBeVisible();
        if (process.env.VOXTAKE_SHOTS && theme === "light") {
          await page.screenshot({path:"logs/script-filled.png",animations:"disabled"});
        }
      }
      if (view === "styles") await page.locator("#style-cards button").first().click();
      if (view === "settings") await expect(page.locator("#s-device")).toBeVisible();
      if (view === "models") await expect(page.locator("#models-local .row").first()).toBeVisible();
      await check(page, theme + " " + view);
      if (view === "projects") {
        await page.click("#b-archive");
        await check(page, theme + " archive");
      }
      if (view === "models") {
        await page.click("[data-seg=cloud]");
        await check(page, theme + " cloud");
      }
    }
    await page.goto("/?home");
    await expect(page.locator("#try-demo")).toBeVisible();
    await check(page, theme + " home");
    await page.goto("/takes.html");
    await expect(page.locator("[data-trim]")).toBeVisible();
    await check(page, theme + " takes");
    await page.click("[data-trim]");
    await expect(page.locator("#trim-save")).toBeVisible();
    await check(page, theme + " trim");
    await page.keyboard.press("Escape");
    await page.click("#tk-recover");
    await expect(page.locator("#raw-next")).toBeVisible();
    await check(page, theme + " backups");
    await page.click("#raw-next");
    await expect(page.locator("#trim-save")).toBeVisible();
    await check(page, theme + " restore excerpt");
    await page.goto("/prompter.html");
    await expect(page.locator(".tp-cur")).toBeVisible();
    await check(page, theme + " prompter");
  });
}
