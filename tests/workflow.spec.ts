import { test, expect, type Page } from "@playwright/test";

const errors = new Map<Page, string[]>();

test.beforeEach(async ({ page }) => {
  const messages: string[] = [];
  errors.set(page, messages);
  page.on("pageerror", e => messages.push(e.message));
  page.on("dialog", d => d.accept());
  await page.goto("/");
  await expect(page.locator("#stage-grid")).toBeVisible();
});
test.afterEach(async ({ page }) => {
  expect(errors.get(page)).toEqual([]);
  errors.delete(page);
});

test("edit, split, persist, restore and create with the selected language", async ({ page }) => {
  await page.click("[data-view=script]");
  await page.fill("#f-name", "Перевірка чернетки");
  await page.fill("#f-text", "Місто спить. Дерева шумлять.");
  await page.selectOption("#f-lang", "pl");
  const rows = page.locator(".ph-text");
  await expect(rows).toHaveCount(2);
  await rows.first().fill("Тихе місто спить.");
  await rows.first().press("Home");
  await page.keyboard.press("Control+ArrowRight");
  await page.keyboard.press("Enter");
  await expect(rows).toHaveCount(3);
  await expect(rows.nth(1)).toContainText("місто спить.");
  await page.keyboard.press("Backspace");
  await expect(rows).toHaveCount(2);
  await expect(page.locator("#draft-status")).toContainText("локально");
  await page.reload();
  await page.click("[data-view=script]");
  await expect(rows).toHaveCount(2);
  await expect(page.locator("#f-name")).toHaveValue("Перевірка чернетки");
  await expect(page.locator("#f-lang")).toHaveValue("pl");
  await page.click("#b-create");
  await expect(page.locator("#tb-project")).toContainText("Перевірка чернетки");
  await expect(page.locator("#st-lang")).toHaveValue("pl");
  await expect(page.locator(".tp-cur")).toContainText("Тихе місто спить.");
  await page.click("[data-view=projects]");
  await page.locator("#project-cards .card.link").first().click();
  await expect(page.locator("#st-lang")).toHaveValue("pl");
  await page.click("[data-view=script]");
  await expect(page.locator("#f-name")).toHaveValue("");
  await expect(page.locator("#f-text")).toHaveValue("");
});

test("a new draft typed while a project is being created survives completion", async ({ page }) => {
  await page.click("[data-view=script]");
  await page.fill("#f-text", "Попередній сценарій.");
  await page.evaluate(() => {
    document.querySelector<HTMLButtonElement>("#b-create")!.click();
    const text = document.querySelector<HTMLTextAreaElement>("#f-text")!;
    text.value = "Продовження сценарію.";
    text.dispatchEvent(new Event("input", { bubbles: true }));
  });
  await expect(page.locator("#b-create")).toBeEnabled();
  await expect(page.locator("#draft-status")).toContainText("локально");
  await expect(page.locator("#f-text")).toHaveValue("Продовження сценарію.");
  await page.click("[data-view=stage]");
  await expect(page.locator(".tp-cur")).toContainText("Попередній сценарій.");
  await page.reload();
  await page.click("[data-view=script]");
  await expect(page.locator("#f-text")).toHaveValue("Продовження сценарію.");
});

test("welcome trial fills a usable script and shows estimated time", async ({ page }) => {
  await page.goto("/?home");
  await page.click("#try-demo");
  await expect(page.locator("#f-name")).toHaveValue("Ранок у місті");
  await expect(page.locator("#f-lang")).toHaveValue("uk");
  await expect(page.locator(".ph-text")).toHaveCount(4);
  await expect(page.locator("#f-count")).toContainText("≈");
  await page.click("#clear-draft");
  await expect(page.locator(".ph-text")).toHaveCount(0);
});

test("search, filter, jump, shortcuts, zoom and focus", async ({ page }) => {
  await page.keyboard.press("Control+f");
  await expect(page.locator("#map-search")).toBeFocused();
  await page.fill("#map-search", "схема");
  await expect(page.locator(".map-row")).toHaveCount(1);
  await page.keyboard.press("Enter");
  await expect(page.locator("#st-n")).toHaveText("03");
  await page.keyboard.press("Escape");
  await page.click("#map-filter");
  await expect(page.locator(".map-row")).toHaveCount(2);
  await page.click("#b-jump-todo");
  await expect(page.locator("#st-n")).toHaveText("02");
  await page.click("#font-more");
  await expect(page.locator("#stage-text")).toHaveCSS("--read-scale", "1.1");
  await page.keyboard.press("f");
  await expect(page.locator(".stage-side")).toBeHidden();
  await page.keyboard.press("Escape");
  await expect(page.locator(".stage-side")).toBeVisible();
  await page.click("#pill-help");
  await expect(page.locator("#hk-modal")).toBeVisible();
  await page.keyboard.press("ArrowRight");
  await expect(page.locator("#st-n")).toHaveText("02");
  await page.keyboard.press("Escape");
  await expect(page.locator("#hk-modal")).toBeHidden();
});

test("full script follows the selected phrase without rebuilding or scrolling the window", async ({ page }) => {
  await page.setViewportSize({ width: 920, height: 620 });
  await page.click("[data-view=script]");
  const text = Array.from({ length: 420 }, (_, i) => `Фраза номер ${i+1} стосується подорожей.`).join("\n");
  await page.fill("#f-text", text);
  await page.click("#b-create");
  await expect(page.locator(".map-row")).toHaveCount(120);
  await page.click("[data-v=full]");
  await expect(page.locator(".tp.full p")).toHaveCount(420);
  const first = await page.locator(".tp.full p").first().elementHandle();
  await page.keyboard.press("Control+f");
  await page.fill("#map-search", "номер 352 ");
  await page.keyboard.press("Enter");
  await expect(page.locator(".tp.full .cur")).toHaveAttribute("data-ph", "351");
  await expect(page.locator(".tp.full .cur")).toBeInViewport();
  expect(await first?.evaluate(el => el.isConnected)).toBe(true);
  expect(await page.evaluate(() => window.scrollY)).toBe(0);
  await page.keyboard.press("Escape");
  await page.click("#b-prev");
  await expect(page.locator(".tp.full .cur")).toHaveAttribute("data-ph", "350");
  await page.click("[data-v=line]");
  await expect(page.locator(".tp.line .tp-cur")).toContainText("351");
  await page.click("[data-v=teleprompter]");
  await expect(page.locator(".tp-cur")).toContainText("351");
});

test("phrase editor can add, edit and archive without markup injection", async ({ page }) => {
  await page.click("#b-edit-phrase");
  await page.click("#pe-add");
  await page.fill("#pe-text", "<b>Спроба</b> тест.");
  await page.keyboard.press("Control+Enter");
  await expect(page.locator(".map-row")).toHaveCount(4);
  await expect(page.locator(".tp-cur")).toContainText("<b>Спроба</b>");
  await expect(page.locator(".tp-cur b")).toHaveCount(0);
  await page.click("#b-edit-phrase");
  await page.fill("#pe-text", "Переписана фраза.");
  await page.click("#pe-save");
  await expect(page.locator(".tp-cur")).toContainText("Переписана фраза.");
  await page.click("#b-edit-phrase");
  await page.click("#pe-del");
  await expect(page.locator(".map-row")).toHaveCount(3);
  await page.click("#map-archive");
  await expect(page.locator(".archived-line")).toContainText("Переписана фраза.");
  await page.click("[data-purge-line]");
  await expect(page.locator("#phrase-archive")).not.toBeVisible();
  await expect(page.locator("#map-archive")).not.toBeVisible();
});

test("archived text and the selected take return together", async ({ page }) => {
  await page.setViewportSize({ width: 920, height: 620 });
  await page.click("#b-prev");
  await expect(page.locator("#takes .best")).toHaveCount(1);
  const first = await page.locator(".map-text").first().innerText();
  await page.click("#b-edit-phrase");
  await page.click("#pe-del");
  await expect(page.locator("#b-export")).toBeDisabled();
  await expect(page.locator(".map-row")).toHaveCount(2);
  await page.click("#b-edit-phrase");
  await page.click("#pe-del");
  await expect(page.locator(".map-row")).toHaveCount(1);
  await page.click("#map-archive");
  await expect(page.locator(".archived-line")).toHaveCount(2);
  await expect(page.locator(".archived-line").first()).toContainText(first);
  await expect(page.locator(".archived-line").first()).toContainText("Дублі 1");
  await page.keyboard.press("r");
  await expect(page.locator("#onair-label")).toHaveText("Готово");
  if (process.env.VOXTAKE_SHOTS) await page.screenshot({path:"logs/phrase-archive.png",animations:"disabled"});
  await page.locator("[data-restore-line]").last().click();
  await expect(page.locator(".map-row")).toHaveCount(2);
  await page.click("#map-archive");
  await page.click("[data-restore-line]");
  await expect(page.locator(".map-row")).toHaveCount(3);
  await expect(page.locator(".map-row.current")).toContainText(first);
  await expect(page.locator("#takes .best")).toHaveCount(1);
  await expect(page.locator("#b-export")).toBeEnabled();
  await expect(page.locator("#map-archive")).not.toBeVisible();
});

test("rewritten audio stays available but needs review before export", async ({ page }) => {
  await page.click("#b-prev");
  await expect(page.locator("#takes .best")).toHaveCount(1);
  await page.click("#b-edit-phrase");
  await page.fill("#pe-text", "Це зовсім інша фраза.");
  await page.click("#pe-save");
  await expect(page.locator("#takes .t-why")).toContainText("Текст змінено");
  await expect(page.locator("#takes [data-play]")).toBeEnabled();
  await expect(page.locator("#b-export")).toBeDisabled();
  await page.click("#takes [data-pick]");
  await expect(page.locator("#takes .best")).toHaveCount(1);
  await expect(page.locator("#b-export")).toBeEnabled();
  await expect(page.locator("#takes [data-pick]")).toHaveAttribute("title", /кошик/);
  await page.click("#b-rec");
  await expect(page.locator("#takes [data-pick]")).toBeDisabled();
  await expect(page.locator("#takes [data-play]")).toBeDisabled();
  await page.click("#b-rec");
  await expect(page.locator("#takes [data-pick]")).toBeEnabled();
});

test("record, pause, resume, stop and cancel countdown when leaving", async ({ page }) => {
  await page.keyboard.press("Space");
  await expect(page.locator("#b-rec-label")).toHaveText("Стоп");
  await expect(page.locator("#b-edit-phrase")).toBeDisabled();
  await expect(page.locator("#b-export")).toBeDisabled();
  await page.click("#b-pause");
  await expect(page.locator("#b-pause b")).toHaveText("Продовжити");
  await page.keyboard.press("p");
  await expect(page.locator("#onair-label")).toHaveText("Запис");
  await page.click("#b-rec");
  await expect(page.locator("#b-edit-phrase")).toBeEnabled();
  await page.click("[data-view=settings]");
  await page.selectOption("#s-countdown","2");
  await page.click("[data-view=stage]");
  await page.click("#b-rec");
  await expect(page.locator("#countdown-overlay")).toBeVisible();
  await page.click("[data-view=projects]");
  await page.waitForTimeout(2100);
  await page.click("[data-view=stage]");
  await expect(page.locator("#b-rec-label")).toHaveText("Запис");
});

test("export review lists missing phrases and respects one-off SRT choice", async ({ page }) => {
  await page.click("#b-export");
  await expect(page.locator(".export-warning")).toContainText("2, 3");
  if (process.env.VOXTAKE_SHOTS) await page.screenshot({path:"logs/export.png"});
  await page.click("#export-return");
  await expect(page.locator("#export-dialog")).toBeHidden();
  await page.click("#b-export");
  await page.uncheck("#export-srt");
  await page.selectOption("#export-lufs", "-19");
  await page.click("#export-render");
  await expect(page.locator(".export-success")).toContainText("-19.0 LUFS");
  await page.keyboard.press("Escape");
  await expect(page.locator("#b-final-srt")).toHaveCount(0);
  await page.click("#b-export");
  await expect(page.locator("#export-srt")).toBeChecked();
});

test("export reports progress, supports cancel and can retry the same options", async ({ page }) => {
  await page.click("#b-export");
  await page.selectOption("#export-lufs", "-19");
  await page.click("#export-render");
  await expect(page.locator("#export-running")).toBeVisible();
  await expect(page.locator("#export-progress")).not.toHaveAttribute("value", "0");
  if (process.env.VOXTAKE_SHOTS) await page.screenshot({path:"logs/export-progress.png"});
  await page.click("#export-cancel");
  await expect(page.locator("#export-error")).toContainText("скасовано");
  await expect(page.locator("#export-lufs")).toHaveValue("-19");
  await page.click("#export-render");
  await expect(page.locator("#export-running")).toBeVisible();
  await page.keyboard.press("Escape");
  await expect(page.locator("#export-render")).toBeEnabled();
  await page.click("#export-render");
  await expect(page.locator(".export-success")).toContainText("-19.0 LUFS");
  await expect(page.locator(".export-success")).toContainText("final.srt");
});

test("copy and customize a profile, find it and apply it", async ({ page }) => {
  await page.click("[data-view=styles]");
  await page.locator("#style-cards .card").first().click();
  await page.fill("#ed-name","Короткий тест");
  await page.click("#ed-save");
  await expect(page.locator("#style-cards-user .card")).toHaveCount(1);
  await page.click("#ed-close");
  await page.fill("#style-search","Короткий");
  await expect(page.locator("#style-cards-user")).toContainText("Короткий тест");
  await page.click("[data-view=stage]");
  await page.selectOption("#st-style",{ label:"Короткий тест" });
  await expect(page.locator("#st-style option:checked")).toHaveText("Короткий тест");
});

test("project rename, filter, archive, restore and permanent deletion", async ({ page }) => {
  await page.click("[data-view=projects]");
  await page.click("[data-rename]");
  await page.fill(".card-rename-input","Новий заголовок");
  await page.keyboard.press("Enter");
  await expect(page.locator("#project-cards")).toContainText("Новий заголовок");
  await page.fill("#project-search","невідомий");
  await expect(page.locator("#project-cards .link")).toHaveCount(0);
  await page.fill("#project-search","заголовок");
  await expect(page.locator("[data-del]")).toHaveCount(0);
  await page.click("[data-move]");
  await expect(page.locator(".card.link")).toHaveCount(0);
  await page.click("[data-view=stage]");
  await expect(page.locator("#onboard")).toBeVisible();
  await expect(page.locator("#transport")).toBeHidden();
  await expect(page.locator("#stage-grid")).toBeHidden();
  await page.click("[data-view=projects]");
  await page.click("#b-archive");
  await expect(page.locator(".card.archived")).toContainText("Новий заголовок");
  await expect(page.locator(".card.archived")).toContainText("1 з 3");
  if (process.env.VOXTAKE_SHOTS) await page.screenshot({path:"logs/archive.png"});
  await page.click(".archived [data-move]");
  await expect(page.locator(".card.link")).toContainText("Новий заголовок");
  await page.click(".card-open");
  await expect(page.locator("#tb-project")).toContainText("Новий заголовок");
  await page.click("[data-view=projects]");
  await page.click("[data-move]");
  await expect(page.locator(".card.link")).toHaveCount(0);
  await page.click("#b-archive");
  await page.click("[data-del]");
  await expect(page.locator("#project-cards")).toContainText("Архів порожній");
});
