import { test, expect, type Page } from "@playwright/test";
import { AxeBuilder } from "@axe-core/playwright";
import { createHash } from "node:crypto";
import { readFileSync } from "node:fs";
import { resolve } from "node:path";

const { version } = JSON.parse(readFileSync("package.json", "utf8"));
const release = "https://github.com/gitkalenyuk/VoxTake/releases/download/v" + version + "/";
const expected = [
  "VoxTake_" + version + "_aarch64.dmg", "VoxTake_" + version + "_x64.dmg",
  "VoxTake_" + version + "_x64-setup.exe", "VoxTake-" + version + "-portable-win64.zip",
];
const shots = process.env.VOXTAKE_SHOTS === "1";

async function open(page: Page) {
  const failures: string[] = [];
  page.on("pageerror", e => failures.push(e.message));
  page.on("response", r => { if (!r.ok()) failures.push(String(r.status()) + " " + r.url()); });
  await page.goto("./");
  await page.evaluate(() => document.fonts.ready);
  await expect(page.getByRole("heading", { level: 1 })).toBeVisible();
  expect(failures).toEqual([]);
}

for (const [width, height] of [[320,690],[390,844],[768,1024],[820,740],[1024,768],[1440,940],[1920,1080]]) {
  test("VoxTake Pages layout " + width, async ({ page, browserName }) => {
    await page.setViewportSize({width,height});
    await open(page);
    const layout = await page.evaluate(() => {
      const bad: string[] = [];
      const selector = "h1,h2,.hero-actions,.gallery-tools,.reader,.tabs,.systems,.package,.system,.choice,.tuning,.rate,.btn,.bar a,.pitch p,summary,.zoom-tools";
      for (const el of document.querySelectorAll<HTMLElement>(selector)) {
        const r = el.getBoundingClientRect();
        if (r.width < 1) continue;
        if (r.left < -1 || r.right > innerWidth+1 || el.scrollWidth > el.clientWidth+2)
          bad.push(el.className || el.tagName + " " + el.textContent?.slice(0,20));
      }
      const mic = document.querySelector<HTMLImageElement>(".mic")!;
      const current = document.querySelector<HTMLImageElement>("#screen-image")!;
      return {
        bad, width:document.documentElement.scrollWidth,
        mic:mic.naturalWidth, studio:current.naturalWidth,
        fonts:[...document.fonts].every(font => font.status === "loaded"),
        motion:document.getAnimations().length,
      };
    });
    expect(layout).toEqual({bad:[],width,mic:1219,studio:1360,fonts:true,motion:0});
    if (shots) await page.screenshot({path:resolve("logs/pages-" + browserName + "-" + width + ".png")});
    const tabs = page.getByRole("tab");
    for (const i of [1,2,3,0]) {
      await tabs.nth(i).click();
      await page.locator("#screen-image").evaluate((el: HTMLImageElement) => el.decode());
      const rect = await page.locator("#screen-image").boundingBox();
      const bounds = await page.locator("#screen").boundingBox();
      expect(rect!.x).toBeGreaterThanOrEqual(bounds!.x-1);
      expect(rect!.y).toBeGreaterThanOrEqual(bounds!.y-1);
      expect(rect!.height).toBeLessThanOrEqual(bounds!.height+1);
      expect(rect!.width).toBeLessThanOrEqual(bounds!.width+1);
    }
    await page.locator(".primary").click();
    await expect(page).toHaveURL(/#download$/);
    expect(await page.locator("#download-title").evaluate(el=>el.getBoundingClientRect().top)).toBeGreaterThan(64);
    expect(await page.locator(".package").evaluateAll(els=>els.map(el=>(el as HTMLAnchorElement).href)))
      .toEqual(expected.map(n=>release+n));
  });
}

test("all internal links, page metadata, release links and local fonts resolve under /VoxTake/", async ({page}) => {
  const external: string[] = [];
  page.on("request", r => { if (!r.url().startsWith("http://127.0.0.1:1445/VoxTake/")) external.push(r.url()); });
  await open(page);
  const links = await page.evaluate(() => [...document.querySelectorAll<HTMLAnchorElement>('a[href^="#"]')]
    .filter(a=>!document.getElementById(a.hash.slice(1))).map(a=>a.hash));
  expect(links).toEqual([]);
  for (const [selector,attribute,file] of [
    ['link[rel="stylesheet"]','href','styles.css'], ['script[defer]','src','main.js']
  ]) {
    const digest=createHash('sha256').update(readFileSync('dist-pages/'+file)).digest('hex').slice(0,12);
    await expect(page.locator(selector)).toHaveAttribute(attribute, './'+file+'?v='+digest);
  }
  expect(await page.locator('.edition').getAttribute("href")).toBe("https://github.com/gitkalenyuk/VoxTake/releases/tag/v"+version);
  for (const [platform, guide] of [["mac","mac-ua"],["windows","portable-ua"]]) {
    const file="docs/"+guide+".md";
    expect(readFileSync(file,"utf8")).toContain("VoxTake");
    await expect(page.locator("#"+platform+" .note a").first()).toHaveAttribute("href",
      "https://github.com/gitkalenyuk/VoxTake/blob/main/"+file);
  }
  await expect(page.locator('.build-info a').first()).toHaveAttribute("href",release+"SHA256SUMS.txt");
  const metadata=await page.locator('script[type="application/ld+json"]').textContent();
  expect(JSON.parse(metadata!).softwareVersion).toBe(version);
  await expect(page.locator('meta[property="og:image"]')).toHaveAttribute("content","https://gitkalenyuk.github.io/VoxTake/assets/preview.png");
  const preview=await page.evaluate(async () => {
    const image=new Image();
    image.src="./assets/preview.png";
    await image.decode();
    return [image.naturalWidth,image.naturalHeight];
  });
  expect(preview).toEqual([1200,630]);
  expect(external).toEqual([]);
});

test("mobile navigation, Escape, and link to macOS guidance", async ({page}) => {
  await page.setViewportSize({width:375,height:720});
  await open(page);
  const menu = page.locator(".menu-toggle");
  await menu.click();
  await expect(page.locator("#links")).toBeVisible();
  await expect(page.locator("#links a").first()).toBeFocused();
  await page.keyboard.press("Escape");
  await expect(menu).toBeFocused();
  await expect(page.locator("#links")).toBeHidden();
  await menu.click();
  await page.locator('#links a[href="#download"]').click();
  await expect(page.locator("#links")).toBeHidden();
  await page.locator('a[href="#install-mac"]').click();
  await expect(page.locator("#install-mac p")).toBeVisible();
  await page.locator("#install-mac summary").click();
  await page.locator('a[href="#install-mac"]').click();
  await expect(page.locator("#install-mac p")).toBeVisible();
  await page.reload();
  await expect(page.locator("#install-mac p")).toBeVisible();
});

test("gallery supports theme, keyboard, enlargement and returning focus", async ({page}) => {
  await open(page);
  await page.locator("#night").click();
  await expect(page.locator("#screen-image")).toHaveAttribute("src","./assets/night.png");
  await page.locator("#tab-stage").focus();
  await page.keyboard.press("ArrowRight");
  await expect(page.locator("#tab-takes")).toBeFocused();
  await expect(page.locator("#night")).toBeHidden();
  await page.keyboard.press("End");
  await expect(page.locator("#tab-export")).toHaveAttribute("aria-selected","true");
  await page.locator("#view-large").click();
  await expect(page.getByRole("dialog")).toBeVisible();
  await page.keyboard.press("ArrowRight");
  await expect(page.locator("#large-image")).toHaveAttribute("src",new URL("assets/night.png",page.url()).href);
  await page.locator("#zoom").click();
  await expect(page.locator("#zoom")).toHaveAttribute("aria-pressed","true");
  await expect.poll(()=>page.locator(".zoom-frame").evaluate(el=>el.scrollWidth-el.clientWidth)).toBeGreaterThan(20);
  await page.locator("#large-image").click();
  await expect(page.locator("#zoom")).toHaveAttribute("aria-pressed","false");
  await page.keyboard.press("Escape");
  await expect(page.getByRole("dialog")).toBeHidden();
  await expect(page.locator("#view-large")).toBeFocused();
  await page.locator("#expand").click();
  await page.locator("#close").click();
  await expect(page.locator("#expand")).toBeFocused();
  await page.locator("#expand").click();
  await page.setViewportSize({width:390,height:844});
  await page.keyboard.press("Escape");
  await expect(page.locator("#view-large")).toBeFocused();
});

test("gallery still opens the selected picture without native dialog support", async ({page}) => {
  await open(page);
  await page.evaluate(() => Object.defineProperty(document.getElementById("gallery")!, "showModal", {value:undefined}));
  await expect(page.locator("#gallery")).toBeHidden();
  await page.locator("#tab-trim").click();
  await page.locator("#view-large").click();
  await expect(page).toHaveURL(/\/VoxTake\/assets\/trim\.png$/);
});

test("demo uses project presets and changes pace, seeks, pauses and restarts", async ({page}) => {
  await open(page);
  await page.locator("#demo-link").click();
  await expect(page.locator("#play")).toHaveClass(/running/);
  await expect.poll(()=>page.locator("#script .read").count()).toBeGreaterThan(0);
  await page.locator("#play").click();
  await expect(page.locator("#play")).not.toHaveClass(/running/);
  const n=await page.locator("#script .read").count();
  const presets=JSON.parse(readFileSync("styles/builtin.json","utf8"));
  presets.push(JSON.parse(readFileSync("styles/dammer-true-crime.json","utf8")));
  await expect(page.locator("#preset option")).toHaveCount(presets.length);
  for (const preset of presets) {
    await page.selectOption("#preset",preset.id);
    await expect(page.locator("#pace")).toContainText(preset.tempo.words_per_min+" слів/хв");
    expect(await page.locator("#script .read").count()).toBe(n);
  }
  await page.locator("#position").press("End");
  await expect(page.locator("#play")).toHaveClass(/done/);
  await page.locator("#play").click();
  await expect(page.locator("#play")).toHaveClass(/running/);
  await page.locator("#restart").click();
  await expect(page.locator("#position")).toHaveValue("0");
  await expect(page.locator("#script .current")).toHaveText("Ще");
});

test("word navigation, keyboard rehearsal and fine pace changes preserve position", async ({page}) => {
  await page.setViewportSize({width:320,height:640});
  await open(page);
  const script=page.locator("#script");
  const current=page.locator("#script .current");
  await script.locator("span").nth(3).click();
  await expect(current).toHaveText("місто");
  const old=await page.locator("#position").inputValue();
  const normal=await page.locator("#clock").textContent();
  for (let i=0;i<6;i++) await page.locator("#faster").click();
  await expect(page.locator("#faster")).toBeDisabled();
  await expect(page.locator("#speed")).toHaveText("1,6×");
  await expect(page.locator("#position")).toHaveValue(old);
  await expect(current).toHaveText("місто");
  await expect(page.locator("#clock")).not.toHaveText(normal!);
  await page.locator("#speed").click();
  await expect(page.locator("#clock")).toHaveText(normal!);
  for (let i=0;i<4;i++) await page.locator("#slower").click();
  await expect(page.locator("#slower")).toBeDisabled();
  await expect(page.locator("#speed")).toHaveText("0,6×");
  await script.press("ArrowRight");
  await expect(current).toHaveText("прокинеться.");
  await script.press("ArrowLeft");
  await expect(current).toHaveText("місто");
  await script.press("End");
  await expect(current).toHaveText("трамвая.");
  await expect(current).toBeInViewport();
  await script.press("Home");
  await expect(current).toHaveText("Ще");
  await script.press("Space");
  await expect(page.locator("#play")).toHaveClass(/running/);
  await script.press("Space");
  await expect(page.locator("#play")).not.toHaveClass(/running/);
  await page.locator("#position").press("End");
  await page.locator("#speed").click();
  await expect(page.locator("#play")).toHaveClass(/done/);
  await expect(page.locator("#position")).toHaveValue("1000");
});

test("short phone shows playback controls before starting the demo", async ({page}) => {
  await page.setViewportSize({width:375,height:640});
  await page.emulateMedia({reducedMotion:"no-preference"});
  await open(page);
  await page.locator("#demo-link").click();
  await expect(page.locator("#play")).toHaveClass(/running/);
  await expect(page.locator("#play")).toBeFocused();
  await expect(page.locator("#play")).toBeInViewport({ratio:1});
  await expect(page.locator("#script .current")).toBeInViewport();
  await page.locator("#play").press("Space");
  await expect(page.locator("#play")).not.toHaveClass(/running/);
  await page.goBack();
  await expect(page).not.toHaveURL(/#styles$/);
});

test("pasted script stays local and is rendered as text, then discarded", async ({page}) => {
  await page.setViewportSize({width:360,height:720});
  await open(page);
  const hits:string[]=[];
  page.on("request",r=>hits.push(r.url()));
  const sample = await page.locator("#script").textContent();
  await page.locator("#edit-text").click();
  await page.fill("#draft","   ");
  await expect(page.locator("#apply")).toBeDisabled();
  const script = '<strong>Ранок</strong> ' + 'Трамвай повертає ліворуч. '.repeat(16);
  await page.fill("#draft",script);
  await page.locator("#apply").click();
  expect(await page.locator("#script").textContent()).toBe(script.trim());
  await expect(page.locator("#script strong")).toHaveCount(0);
  await page.locator("#position").press("End");
  await page.locator("#position").press("ArrowLeft");
  expect(await page.locator("#script").evaluate(el=>el.scrollTop)).toBeGreaterThan(0);
  await page.locator("#edit-text").click();
  await page.locator("#restore").click();
  await page.locator("#draft").press("Escape");
  expect(await page.locator("#script").textContent()).toBe(script.trim());
  await page.locator("#edit-text").click();
  await page.locator("#restore").click();
  await page.locator("#apply").click();
  expect(await page.locator("#script").textContent()).toBe(sample);
  expect(hits).toEqual([]);
  expect(await page.evaluate(()=>[localStorage.length,sessionStorage.length])).toEqual([0,0]);
});

test("motion can be reduced after loading and the waveform remains drawn", async ({page}) => {
  await page.emulateMedia({reducedMotion:"no-preference"});
  await open(page);
  await expect.poll(()=>page.evaluate(()=>document.getAnimations().length)).toBeGreaterThan(0);
  await page.emulateMedia({reducedMotion:"reduce"});
  await expect.poll(()=>page.evaluate(()=>document.getAnimations().length)).toBe(0);
  const ink=await page.locator("#ribbons").evaluate((el:HTMLCanvasElement)=>
    el.getContext("2d")!.getImageData(0,0,el.width,el.height).data.some(channel=>channel>0));
  expect(ink).toBe(true);
});

test("essential controls and all downloads remain available when scripting is disabled", async ({browser}) => {
  const page=await browser.newPage({javaScriptEnabled:false, viewport:{width:375,height:720}});
  await page.goto("./");
  await page.locator(".primary").click();
  await expect(page.locator("#dl-mac-arm")).toBeVisible();
  await expect(page.locator(".package")).toHaveCount(4);
  await page.locator("#install-mac summary").click();
  await expect(page.locator("#install-mac p")).toBeVisible();
  await page.close();
});

for (const width of [390,1360]) {
  test("accessibility checks " + width, async ({page}) => {
    test.setTimeout(80000);
    await page.setViewportSize({width,height:820});
    await open(page);
    async function check(name:string) {
      const result = await new AxeBuilder({page}).withTags(["wcag2a","wcag2aa","wcag21a","wcag21aa"]).analyze();
      const issues=result.violations.map(v=>[v.id,v.nodes.slice(0,4).map(n=>n.target.join(" ") + " " + n.failureSummary?.split("\n").slice(1).join(" ").trim())]);
      if (issues.length) console.log("AXE",name,JSON.stringify(issues));
      expect.soft(issues,name).toEqual([]);
    }
    await check("landing");
    if (width===390) {
      await page.locator(".menu-toggle").click();
      await check("navigation");
      await page.keyboard.press("Escape");
    }
    await page.locator("#view-large").click();
    await check("viewer");
    await page.keyboard.press("Escape");
    await page.locator("#edit-text").click();
    await check("edit");
    await page.locator("#apply").click();
    await page.locator("#install-mac summary").click();
    await check("answers");
  });
}
