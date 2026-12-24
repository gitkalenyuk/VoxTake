// Render a demonstration project in a private, headless web preview. No native
// window, microphone, system keys or user project files are accessed.
import {chromium} from 'playwright';
import {createServer} from 'vite';
import {mkdir} from 'node:fs/promises';

const out = 'website/assets/screens';
await mkdir(out, {recursive:true});
await mkdir('logs', {recursive:true});
const server=await createServer({server:{host:'127.0.0.1',port:1447,strictPort:true,hmr:false},logLevel:'error'});
await server.listen();
let browser;
try {
  browser = await chromium.launch({executablePath:process.env.VOXTAKE_CHROMIUM || undefined, headless:true});
  async function demo(takes=false) {
    const page = await browser.newPage({
      reducedMotion:'reduce',
      viewport:takes ? {width:1120,height:760} : {width:1360,height:880},
      deviceScaleFactor:1,
    });
    page.setDefaultTimeout(7500);
    page.on('pageerror',err=>console.error(err.message));
    await page.goto('http://127.0.0.1:1447/' + (takes ? 'takes.html' : ''));
    await page.locator(takes ? '[data-trim]' : '#phrase-map .map-row').first().waitFor();
    await page.evaluate(async () => {
      const {api,isTauri}=await import('/src/api.ts');
      if (isTauri) throw Error('Only the preview may be used for demonstrations');
      const p=await api.current();
      const sentences=[
        'Ще мить, і місто прокинеться.',
        'А поки що в тихому дворі чути лише дощ і далекий гуркіт першого трамвая.',
        'Біля вікна пахне свіжою кавою.',
        'На зупинці хтось розгортає парасолю.',
        'Краплі на склі збираються в тонкі струмки.',
      ];
      p.name='Ранковий трамвай';
      p.dir='~/Documents/VoxTake/Ранковий трамвай';
      p.style_id='natural-voice';
      p.text=sentences.join(' ');
      p.phrases=await api.markPhrases(sentences,p.style_id);
      const source=p.takes[0];
      const clips=[[0,1,93],[1,1,84],[1,2,96],[2,1,92],[3,1,85],[4,1,94]];
      p.takes=clips.map(([idx,number,score])=>{
        const t=structuredClone(source);
        t.id='p'+String(idx+1).padStart(3,'0')+'-t'+String(number).padStart(2,'0');
        t.file=t.id+'-s'+score+'.wav';
        t.phrase=idx;
        t.verdict.score=score;
        t.heard=sentences[idx];
        t.metrics.target_rate=5.5;
        t.metrics.rate=score>90 ? 5.4 : 6.1;
        t.metrics.speech_end=p.phrases[idx].est_sec+.12;
        return t;
      });
      const state=await api.state();
      state.phrases=sentences.length;
      state.project_dir=p.dir;
      await api.action('goto',1);
      await api.setTakeGood(p.dir,p.takes[2].id,true,true);
      await document.fonts.ready;
    });
    return page;
  }
  async function shot(page,name) {
    await page.evaluate(()=>new Promise(r=>requestAnimationFrame(()=>requestAnimationFrame(r))));
    await page.screenshot({path:out+'/'+name+'.png',animations:'disabled'});
    if (name==='trim' || name==='export') {
      await page.locator('#'+name+'-dialog').screenshot({path:'logs/'+name+'-detail.png',animations:'disabled'});
    }
    console.log('Saved',name);
  }
  const main=await demo();
  await main.locator('#phrase-map .map-row').nth(4).waitFor();
  await main.click('#b-rehearse');
  await main.waitForFunction(()=>document.querySelector('#onair-label')?.textContent==='Репетиція');
  await main.waitForTimeout(1300);
  await shot(main,'stage');
  await main.keyboard.press('Escape');
  await main.click('#theme-toggle');
  await shot(main,'night');
  await main.click('#theme-toggle');
  await main.click('#b-export');
  await main.locator('#export-dialog').waitFor();
  await shot(main,'export');
  await main.close();

  const editor=await demo(true);
  await editor.locator('[data-trim]').nth(2).waitFor();
  await shot(editor,'takes');
  await editor.locator('[data-trim]').nth(1).click();
  await editor.locator('#trim-start').fill('0.34');
  await editor.locator('#trim-start').press('Tab');
  await editor.locator('#trim-end').fill('3.78');
  await editor.locator('#trim-end').press('Tab');
  await editor.evaluate(()=>document.activeElement?.blur());
  await shot(editor,'trim');
  await editor.close();
} finally {
  if (browser) await browser.close();
  await server.close();
}
