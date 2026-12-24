// The site never opens a microphone, stores the demo text or calls a recognition service.
'use strict';
const byId = id => document.getElementById(id);
const one = selector => document.querySelector(selector);
const reduced = matchMedia('(prefers-reduced-motion: reduce)');
const cap = (v, min, max) => Math.min(max, Math.max(min, v));

function navigation() {
  const bar = one('.masthead');
  const menu = one('.menu-toggle');
  const panel = byId('links');
  const links = Array.from(panel.querySelectorAll('a'));
  const sections = links.map(a => byId(a.hash.slice(1)));
  function setMenu(expanded) {
    menu.setAttribute('aria-expanded', String(expanded));
    bar.classList.toggle('menu-open',expanded);
  }
  function close() { setMenu(false); }
  menu.addEventListener('click', () => {
    const open = menu.getAttribute('aria-expanded') === 'true';
    setMenu(!open);
    if (!open) links[0].focus({preventScroll:true});
  });
  document.addEventListener('keydown', e => {
    if (e.key === 'Escape' && menu.getAttribute('aria-expanded') === 'true') {
      close();
      menu.focus({preventScroll:true});
    }
  });
  document.addEventListener('click', e => { if (!menu.contains(e.target)) close(); });
  document.addEventListener('focusin', e => { if (!panel.contains(e.target) && !menu.contains(e.target)) close(); });
  matchMedia('(max-width:780px)').addEventListener('change', close);
  let frame = 0;
  let previous = -2;
  function refresh() {
    frame = 0;
    bar.classList.toggle('pinned', window.scrollY > 24);
    const line = Math.min(innerHeight * .42,310);
    const current = sections.findIndex(section => {
      const b = section.getBoundingClientRect();
      return b.top <= line && b.bottom > line;
    });
    if (current === previous) return;
    previous = current;
    links.forEach((a,i) => {
      if (i === current) a.setAttribute('aria-current','location');
      else a.removeAttribute('aria-current');
    });
  }
  window.addEventListener('scroll', () => { frame ||= requestAnimationFrame(refresh); }, {passive:true});
  window.addEventListener('resize', refresh);
  refresh();
  function showAnswer() {
    if (location.hash === '#install-mac') byId('install-mac').open = true;
  }
  window.addEventListener('hashchange', showAnswer);
  one('a[href="#install-mac"]').addEventListener('click', () => { byId('install-mac').open = true; });
  showAnswer();
}

// A short silent waveform on entry. Its shape stays still when reduced motion is enabled.
function waveform() {
  const levels = [9,20,13,31,45,21,34,60,78,50,24,42,70,100,75,46,60,31,20,31,55,78,60,31,49,26,14,24,18,8];
  for (const [i,level] of levels.entries()) {
    const line = document.createElement('i');
    line.style.setProperty('--bar', level + '%');
    line.style.setProperty('--lag', (-1.25 + i * .041) + 's');
    one('.mini-track').append(line);
  }
  const canvas = byId('ribbons');
  const ctx = canvas.getContext('2d');
  if (!ctx) return;
  let w,h;
  let raf = 0;
  const start = performance.now();
  function measure() {
    const rect = canvas.getBoundingClientRect();
    const dpr = Math.min(devicePixelRatio || 1, 2);
    w = rect.width;
    h = rect.height;
    canvas.width = Math.ceil(w * dpr);
    canvas.height = Math.ceil(h * dpr);
    ctx.setTransform(dpr,0,0,dpr,0,0);
    run();
  }
  function draw(t) {
    ctx.clearRect(0,0,w,h);
    const grad = ctx.createLinearGradient(0,0,w,0);
    grad.addColorStop(0,'#e1ddff');
    grad.addColorStop(.18,'#9886ff');
    grad.addColorStop(.29,'#7050f1');
    grad.addColorStop(.56,'#ac89ff');
    grad.addColorStop(.72,'#7457f3');
    grad.addColorStop(.89,'#ba9cff');
    grad.addColorStop(1,'#c7c0ff');
    const base = h*.54;
    const stop = w + 4;
    ctx.strokeStyle = grad;
    // The thin lines cross on the two sides of the microphone.
    for (let i=0; i<31; i++) {
      const d = i / 30 - .5;
      ctx.globalAlpha = .15 + .18 * Math.abs(d);
      ctx.lineWidth = i % 5 === 0 ? 1.2 : .82;
      ctx.beginPath();
      for (let x=0; x<stop; x+=3) {
        const a = x/w;
        const radius = (.45 + .6*Math.sin(a*Math.PI));
        const wave = Math.sin(a*19 + d*2.9 + 1.15 + t*.25) * (.108+d*.038) + Math.cos(a*11.7-d*2.12+1.5-t*.32) * .106;
        const y = base + h*(wave*radius + d*(.25 + .16*Math.cos(a*17+t*.4)) - .038);
        if (!x) ctx.moveTo(x,y);
        else ctx.lineTo(x,y);
      }
      ctx.stroke();
    }
    const step = cap(w/138,3.8,7.8);
    ctx.lineWidth = step*.43;
    ctx.lineCap = 'round';
    ctx.globalAlpha = .67;
    ctx.beginPath();
    for (let x=0; x<w; x+=step) {
      const a = x/w;
      const envelope = Math.exp(-(((a-.192)/.067)**2)) + .66*Math.exp(-(((a-.277)/.023)**2)) +
        Math.exp(-(((a-.692)/.067)**2)) + .48*Math.exp(-(((a-.782)/.028)**2));
      const gain = .14 + .47 * Math.abs(Math.sin(a*147+1+t)) + .22 * Math.cos(a*439-t*1.1) + .21 * Math.cos(a*721+t*.7);
      const half = h*(.006 + .123*envelope*cap(gain,.061,1));
      ctx.moveTo(x,base-half);
      ctx.lineTo(x,base+half);
    }
    ctx.stroke();
    ctx.globalAlpha = 1;
  }
  function run(now=performance.now()) {
    cancelAnimationFrame(raf);
    const part = reduced.matches ? 1 : cap((now-start)/3950, 0, 1);
    draw(1.7 * Math.sin(part*Math.PI) * (1-part));
    if (part < 1 && !document.hidden) raf = requestAnimationFrame(run);
  }
  new ResizeObserver(measure).observe(canvas);
  document.addEventListener('visibilitychange', () => run());
  reduced.addEventListener('change', () => run());
  measure();
}

function gallery() {
  const tabs = Array.from(document.querySelectorAll('[role=tab]'));
  const screen = byId('screen');
  const photo = byId('screen-image');
  const large = byId('large-image');
  const night = byId('night');
  const dialog = byId('gallery');
  const captions = {
    stage: [byId('screen-name').textContent, byId('screen-description').textContent, photo.alt],
    takes: ['Знайди найкращий дубль.', 'Прослухай варіанти, порівняй оцінки й залиш той, що звучить природніше. Кошик дає змогу повернути відхилений запис.', 'Вікно зі списком дублів, оцінками, хвилями та кнопками прослуховування'],
    trim: ['Відредагуй межі за хвилею.', 'Посунь початок і кінець фрази. Послухай, як вона звучить до і після зміни. Оригінал завжди залишається в проєкті.', 'Редактор дубля з двома маркерами на звуковій хвилі'],
    export: ['Збери доріжку й субтитри.', 'Перевір прогалини, обери гучність і налаштуй паузи. На виході отримаєш 24-бітний WAV і, за бажанням, субтитри SRT.', 'Налаштування вирівнювання гучності й субтитрів у вікні експорту'],
  };
  let index = 0, dark = false, opener;
  function zoom(enabled) {
    one('.viewer').classList.toggle('big',enabled);
    byId('zoom').setAttribute('aria-pressed',String(enabled));
    one('#zoom span').textContent = enabled ? 'Зменшити' : 'Збільшити';
    one('.zoom-frame').scrollTo(0,0);
  }
  function select(num) {
    index = (num + tabs.length) % tabs.length;
    const tab = tabs[index];
    const view = tab.dataset.view;
    tabs.forEach((t,i) => {
      t.setAttribute('aria-selected', String(i===index));
      t.tabIndex = i===index ? 0 : -1;
    });
    screen.setAttribute('aria-labelledby',tab.id);
    screen.dataset.view = view;
    night.hidden = view !== 'stage';
    const name = view === 'stage' && dark ? 'night' : view;
    const [title, body, alt] = captions[view];
    byId('screen-name').textContent = title;
    byId('screen-description').textContent = body;
    photo.alt = name === 'night' ? alt + ', темна тема' : alt;
    photo.src = './assets/' + name + '.png';
    photo.classList.remove('revealed');
    requestAnimationFrame(() => photo.classList.add('revealed'));
    if (dialog.open) { large.src=photo.src; large.alt=photo.alt; zoom(false); }
  }
  tabs.forEach((tab,i) => {
    tab.addEventListener('click', () => select(i));
    tab.addEventListener('keydown', e => {
      const next = {ArrowLeft:i-1, ArrowRight:i+1, Home:0, End:tabs.length-1}[e.key];
      if (next === undefined) return;
      e.preventDefault();
      select(next);
      tabs[index].focus({preventScroll:true});
    });
  });
  for (const id of ['prev','zoom-prev','next','zoom-next'])
    byId(id).addEventListener('click',() => select(index + (id.endsWith('next') ? 1 : -1)));
  night.addEventListener('click', () => {
    dark = !dark;
    night.setAttribute('aria-pressed', String(dark));
    select(0);
  });
  for (const id of ['view-large','expand']) {
    byId(id).addEventListener('click', () => {
      if (typeof dialog.showModal !== 'function') {
        location.assign(photo.src);
        return;
      }
      opener = byId(id);
      large.src = photo.src;
      large.alt = photo.alt;
      zoom(false);
      dialog.showModal();
      document.body.classList.add('gallery-open');
    });
  }
  dialog.addEventListener('close', () => {
    if (dialog.open) return;
    document.body.classList.remove('gallery-open');
    (opener?.offsetWidth ? opener : byId('view-large')).focus({preventScroll:true});
  });
  byId('close').addEventListener('click',() => dialog.close());
  dialog.addEventListener('click',e => { if (e.target === one('.zoom-frame') || e.target === one('.viewer')) dialog.close(); });
  dialog.addEventListener('keydown',e => {
    if (one('.viewer').classList.contains('big')) return;
    if (e.key === 'ArrowLeft' || e.key === 'ArrowRight') {
      e.preventDefault();
      select(index + (e.key === 'ArrowLeft' ? -1 : 1));
    }
  });
  const toggle = () => zoom(!one('.viewer').classList.contains('big'));
  byId('zoom').addEventListener('click',toggle);
  large.addEventListener('click',toggle);
}

// Use the same syllable heuristic as src-tauri/src/text.rs. This demo estimates
// timing, including short punctuation pauses. It never evaluates a recording.
function syllables(raw) {
  const clean = raw.replace(/[^\p{L}\p{N}]/gu,'').toLowerCase();
  if (!clean.length) return 0;
  if (/^[0-9]+$/.test(clean)) return clean.length*2;
  const vowels = 'аеёиоуыэюяєіїaeiouyàèéìòùáíóúäöüâêîôûëïãõåøæœýÿ';
  const cyrillic = /[\u0400-\u04ff]/.test(clean);
  let count = 0, prev = false;
  for (const c of clean) {
    const isVowel = vowels.includes(c);
    if (isVowel && (cyrillic || !prev)) count++;
    prev = isVowel;
  }
  if (/^[a-z0-9]+e$/.test(clean) && count>1) count--;
  return Math.max(1,count);
}

function rehearsal() {
  const preset = byId('preset');
  const box = byId('script');
  const sample = box.textContent;
  let text = sample;
  let tokens = [];
  let duration = 0, elapsed = 0, index = -1;
  let running = false, started = 0, frame;
  const play = byId('play');
  const seek = byId('position');
  const draft = byId('draft');
  const form = byId('edit-form');
  const edit = byId('edit-text');
  let arrival;
  let tenths = 10;
  const slower = byId('slower');
  const faster = byId('faster');
  const speedButton = byId('speed');
  function time(t) {
    const sec = Math.max(0, Math.floor(t/1000));
    return Math.floor(sec/60) + ':' + String(sec%60).padStart(2,'0');
  }
  function align() {
    const item = tokens[index]?.el;
    if (!item) return;
    const rect = item.getBoundingClientRect();
    const area = box.getBoundingClientRect();
    if (rect.height > area.height) return;
    if (rect.bottom > area.bottom+2 || rect.top < area.top-2) {
      box.scrollTop += rect.top - area.top - area.height * .28;
    }
  }
  function paint() {
    const next = tokens.findIndex(t => t.end > elapsed);
    const complete = elapsed >= duration;
    if (index!==next || index===-1) {
      index = next;
      tokens.forEach((token,i) => {
        token.el.className = complete || i<index ? 'read' : i===index ? 'current' : '';
      });
      align();
    }
    const progress = cap(elapsed/duration,0,1);
    seek.value = String(Math.round(progress*1000));
    seek.style.setProperty('--prog',(progress*100)+'%');
    const label = time(complete ? Math.ceil(duration/1000)*1000 : elapsed) + ' / ' + time(Math.ceil(duration/1000)*1000);
    if (byId('clock').textContent !== label) {
      byId('clock').textContent = label;
      seek.setAttribute('aria-valuetext',label);
    }
    if (complete) running = false;
    play.classList.toggle('running',running);
    play.classList.toggle('done',complete);
    play.setAttribute('aria-label',running ? 'Пауза' : complete ? 'Повторити репетицію' : elapsed ? 'Продовжити репетицію' : 'Почати репетицію');
  }
  function tick(now) {
    if (!running) return;
    elapsed = cap(now-started,0,duration);
    paint();
    if (running) frame=requestAnimationFrame(tick);
  }
  function stop() {
    cancelAnimationFrame(arrival);
    running=false;
    cancelAnimationFrame(frame);
    paint();
  }
  function go() {
    if (running || !form.hidden) return;
    if (elapsed>=duration) { elapsed=0; box.scrollTop=0; }
    started=performance.now()-elapsed;
    running=true;
    paint();
    frame=requestAnimationFrame(tick);
  }
  function configure(keep = false) {
    const finished = keep && duration > 0 && elapsed >= duration;
    const previous = tokens[index];
    const part = previous ? (elapsed-previous.start)/(previous.end-previous.start) : 0;
    const position = index;
    const style = preset.selectedOptions[0].dataset;
    const speed = Number(style.speed);
    const factor = tenths / 10;
    const rate = factor.toLocaleString('uk-UA') + '×';
    speedButton.textContent = rate;
    speedButton.setAttribute('aria-label','Темп ' + rate + '. Повернути початковий темп');
    slower.disabled = tenths <= 6;
    faster.disabled = tenths >= 16;
    const syllableRate = (speed * factor).toLocaleString('uk-UA',{maximumFractionDigits:1});
    byId('pace').textContent = Math.round(Number(style.words) * factor) + ' слів/хв · ' + syllableRate + ' скл/с';
    duration=0;
    tokens=[];
    box.replaceChildren();
    for (const chunk of text.split(/(\s+)/u)) {
      if (!chunk) continue;
      if (!chunk.trim()) { box.append(chunk); continue; }
      const el = document.createElement('span');
      el.textContent = chunk;
      box.append(el);
      const word = chunk.replace(/["»“”)'’]+$/u,'');
      const pause = /[.!?…]$/u.test(word) ? Number(style.pause)*.55 : /[,;:—–]$/u.test(word) ? .135 : 0;
      const start = duration;
      duration += Math.max(100, 1000*(syllables(word)/speed + pause)) / factor;
      tokens.push({ el, start, end:duration });
    }
    if (finished) {
      elapsed=duration;
    } else if (keep && previous && tokens[position]) {
      const t = tokens[position];
      elapsed = t.start + cap(part,0,1)*(t.end-t.start);
    } else {
      elapsed=0;
      box.scrollTop=0;
    }
    if (running) started = performance.now()-elapsed;
    index=-1;
    paint();
  }
  function reset() { stop(); elapsed=0; box.scrollTop=0; paint(); }
  function updateCount() {
    byId('counter').textContent = draft.value.length + ' / 480';
    byId('apply').disabled = !/[\p{L}\p{N}]/u.test(draft.value);
  }
  function editing(yes) {
    form.hidden=!yes;
    box.hidden=yes;
    one('.transport').hidden=yes;
    edit.hidden=yes;
    if (yes) {
      stop();
      draft.value=text;
      updateCount();
      draft.focus({preventScroll:true});
      draft.select();
    } else {
      draft.value='';
      edit.focus({preventScroll:true});
      align();
    }
  }
  play.addEventListener('click',() => running ? stop() : go());
  byId('restart').addEventListener('click', reset);
  preset.addEventListener('change',() => configure(true));
  function changeRate(value) {
    tenths = cap(value,6,16);
    configure(true);
  }
  slower.addEventListener('click',() => changeRate(tenths-1));
  faster.addEventListener('click',() => changeRate(tenths+1));
  speedButton.addEventListener('click',() => changeRate(10));
  function jump(word) {
    if (!tokens.length) return;
    elapsed = tokens[cap(word,0,tokens.length-1)].start;
    started = performance.now()-elapsed;
    paint();
    align();
  }
  box.addEventListener('click',e => {
    if (!window.getSelection()?.isCollapsed) return;
    const word = tokens.findIndex(t=>t.el===e.target);
    if (word>=0) jump(word);
  });
  box.addEventListener('keydown', e => {
    if (e.altKey || e.ctrlKey || e.metaKey || e.shiftKey) return;
    const here = index<0 ? tokens.length : index;
    if (e.key===' ' && !e.repeat) running ? stop() : go();
    else if (e.key==='ArrowLeft') jump(here-1);
    else if (e.key==='ArrowRight') jump(here+1);
    else if (e.key==='Home') jump(0);
    else if (e.key==='End') jump(tokens.length-1);
    else if (e.key!==' ') return;
    e.preventDefault();
  });
  seek.addEventListener('input', () => {
    elapsed=Number(seek.value)/1000*duration;
    started=performance.now()-elapsed;
    paint();
  });
  edit.addEventListener('click', () => editing(true));
  draft.addEventListener('input',updateCount);
  byId('cancel-edit').addEventListener('click',() => editing(false));
  form.addEventListener('keydown',e => { if (e.key==='Escape') editing(false); });
  form.addEventListener('submit',e => {
    e.preventDefault();
    if (!/[\p{L}\p{N}]/u.test(draft.value)) return;
    text=draft.value.trim();
    editing(false);
    configure();
  });
  byId('restore').addEventListener('click', () => {
    draft.value=sample;
    updateCount();
    draft.focus();
  });
  byId('demo-link').addEventListener('click',e => {
    if (e.metaKey || e.ctrlKey || e.altKey || e.shiftKey || !form.hidden) return;
    e.preventDefault();
    reset();
    if (location.hash !== '#styles') history.pushState(null, '', '#styles');
    // Let visitors see the first word. On shorter phones the controls sit
    // below the fold if we simply jump to the beginning of the whole section.
    const reader = one('.reader');
    const transport = one('.transport');
    const head = one('.masthead').getBoundingClientRect().bottom;
    const compact = reader.offsetHeight > window.innerHeight - head - 12;
    (compact ? transport : reader).scrollIntoView({block:compact ? 'end' : 'center'});
    const deadline = performance.now() + 1800;
    function ready() {
      if (location.hash !== '#styles' || document.hidden || !form.hidden || running) return;
      const rect = transport.getBoundingClientRect();
      if (rect.top >= head-1 && rect.bottom <= window.innerHeight+1) {
        play.focus({preventScroll:true});
        go();
      } else if (performance.now() < deadline) {
        arrival = requestAnimationFrame(ready);
      }
    }
    arrival = requestAnimationFrame(ready);
  });
  document.addEventListener('visibilitychange',() => { if(document.hidden && running) stop(); });
  new IntersectionObserver(([entry]) => { if (!entry.isIntersecting && running) stop(); }).observe(one('.reader'));
  window.addEventListener('resize',align);
  configure();
}
navigation();
gallery();
rehearsal();
waveform();
