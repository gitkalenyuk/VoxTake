// Render a self-contained link card from the same layout as the Pages site.
// Build dist-pages first. This opens a private headless process on loopback.
import {chromium} from 'playwright';
import {serve} from '../website/tests/server.mjs';

const server = await serve();
let browser;
try {
  browser = await chromium.launch({executablePath:process.env.VOXTAKE_CHROMIUM || undefined, headless:true});
  const page = await browser.newPage({viewport:{width:1200,height:630},reducedMotion:'reduce'});
  await page.goto(server.url);
  await page.evaluate(()=>{
    document.querySelector('.pitch').prepend(document.querySelector('.brand'));
    document.querySelector('.brand').insertAdjacentHTML('beforeend','<b>2.0</b>');
    document.querySelector('.pitch p').textContent='Студія озвучення для Mac і Windows';
    document.querySelector('.systems').textContent='gitkalenyuk.github.io/VoxTake/';
  });
  await page.addStyleTag({content:`
    .masthead, .edition, .hero-actions, .studio {display:none}
    .intro {width:1090px;min-height:630px;padding:0;gap:0}
    .pitch {margin:0 0 0 6px}
    .pitch h1 {font-size:76px;font-weight:665;letter-spacing:-.043em;line-height:1.07}
    .pitch p {font-size:27px;color:#444563;margin-top:24px;width:auto;max-width:none;letter-spacing:-.025em}
    .brand {font-size:42px;font-weight:735;gap:13px;margin:0 0 50px -4px}
    .brand img {width:62px}
    .brand b {font-weight:620;font-size:23px;background:#ede9ff;color:#5d41d1;padding:7px 12px;border-radius:12px;letter-spacing:-.02em}
    .systems {margin-top:62px;font-weight:570;font-size:20px;letter-spacing:-.01em;color:#6042ce}
    .instrument {height:480px}
    .mic {height:104%}
    .take-badge {width:162px;top:66%}
    .take-name {font-size:16px}
    .mini-track {height:33px}
  `});
  await page.evaluate(async () => {
    await document.fonts.ready;
    await new Promise(resolve=>requestAnimationFrame(()=>requestAnimationFrame(resolve)));
  });
  await page.screenshot({path:'website/preview.png',animations:'disabled'});
} finally {
  if (browser) await browser.close();
  server.close();
}
