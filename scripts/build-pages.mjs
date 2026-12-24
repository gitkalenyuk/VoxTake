// Assemble only public assets. No network calls, local profiles or files from release/.
import { readFile, mkdir, writeFile, copyFile, readdir } from 'node:fs/promises';
import { readFileSync } from 'node:fs';
import { createHash } from 'node:crypto';
import { fileURLToPath } from 'node:url';
import { resolve } from 'node:path';
import { releaseValues } from './pages-release.mjs';

const root = fileURLToPath(new URL('../', import.meta.url));
const dir = resolve(root, 'dist-pages');
const read = async f => (await readFile(resolve(root, f), 'utf8')).replaceAll('\r\n', '\n');
const readJson = async f => JSON.parse(await read(f));
const { version } = await readJson('package.json');
const [metadataPath, manifestPath, ...extra] = process.argv.slice(2);
if (extra.length || !!metadataPath !== !!manifestPath) throw Error('Expected [release.json SHA256SUMS.txt]');
const meta = metadataPath ? await readJson(metadataPath) : undefined;
const manifest = manifestPath ? await readFile(resolve(root, manifestPath)) : undefined;
const values = releaseValues(version, meta, manifest);
// The previous Pages site also used these filenames. Invalidate browser caches
// whenever the contents change, including small fixes within the same release.
for (const [id, file] of [['css', 'styles.css'], ['js', 'main.js']]) {
  const data = await read('website/' + file);
  values[id] = createHash('sha256').update(data).digest('hex').slice(0,12);
}

const presets = [...await readJson('styles/builtin.json'), await readJson('styles/dammer-true-crime.json')];
const esc = s => String(s).replaceAll('&', '&amp;').replaceAll('<', '&lt;').replaceAll('>', '&gt;').replaceAll('"','&quot;');
values.presets = presets.map(p => {
  const { syllables_per_sec: speed, words_per_min: words } = p.tempo;
  const pause = p.pauses.between_phrases_max_sec;
  if (![speed, words, pause].every(x => Number.isFinite(x) && x > 0)) throw Error('Invalid tempo for ' + p.id);
  return `<option value="${esc(p.id)}" data-speed="${speed}" data-words="${words}" data-pause="${pause}">${esc(p.name)}</option>`;
}).join('\n');
values.count = String(presets.length);
const graphics = {
  windows: '<path fill="currentColor" d="M2 3h9v8H2zm10 0h10v8H12zM2 12h9v9H2zm10 0h10v9H12z"/>',
  mac: '<path fill="currentColor" d="M16.5 1a5 5 0 0 1-4.4 5 4.9 4.9 0 0 1 4.4-5Zm2.9 11.7c.1 2.7 2.3 3.8 2.4 3.9-1 3-3.1 6.4-5 6.4-1.6 0-2.2-1-4.1-1-2 0-2.6 1-4.1 1-2.9 0-6.1-6-6.1-10.3C2.5 8.6 5.2 6 8.2 6c1.7 0 3.4 1.1 4.5 1.1C13.8 7.1 15.6 6 17.4 6c1.8 0 3.4.8 4.4 2.3-1.7 1.2-2.4 2.6-2.4 4.4Z"/>',
  github: '<path fill="currentColor" d="M12 .7a11.5 11.5 0 0 0-3.6 22.4c.6.1.8-.3.8-.6v-2.2c-3.2.7-3.9-1.4-3.9-1.4-.5-1.4-1.3-1.7-1.3-1.7-1.1-.7.1-.7.1-.7 1.1.1 1.7 1.2 1.7 1.2 1 1.8 2.8 1.3 3.5 1 .1-.7.4-1.2.7-1.5-2.5-.3-5.2-1.3-5.2-5.7 0-1.3.4-2.3 1.2-3.1-.1-.3-.5-1.5.1-3.1 0 0 1-.3 3.2 1.2a11 11 0 0 1 5.8 0c2.2-1.5 3.2-1.2 3.2-1.2.6 1.6.2 2.8.1 3.1.8.8 1.2 1.8 1.2 3.1 0 4.4-2.7 5.4-5.3 5.7.4.4.8 1.1.8 2.2v3.1c0 .3.2.7.8.6A11.5 11.5 0 0 0 12 .7Z"/>',
};
function icon(name) {
  if (Object.hasOwn(graphics, name)) return `<svg aria-hidden="true" class="icon i-${name}" viewBox="0 0 24 24">${graphics[name]}</svg>`;
  const raw = readFileSync(resolve(root, 'node_modules/lucide-static/icons', name + '.svg'), 'utf8');
  return raw.slice(raw.indexOf('<svg')).trim().replace(/class="[^"]+"/, `class="icon i-${name}" aria-hidden="true"`).replace('stroke-width="2"', 'stroke-width="1.85"');
}
const page = (await read('website/index.html')).replace(/\{\{([a-z0-9:-]+)\}\}/g, (_, key) => {
  if (key.startsWith('i:')) return icon(key.slice(2));
  if (!Object.hasOwn(values, key)) throw Error('Unknown template token ' + key);
  return values[key];
});
if (page.includes('{{')) throw Error('Invalid template marker');
const assets = {
  '.nojekyll': 'website/.nojekyll',
  'main.js': 'website/main.js', 'styles.css': 'website/styles.css',
  'assets/logo.svg': 'src/assets/voxtake.svg',
  'assets/touch.png': 'src-tauri/icons/studio/128x128@2x.png',
  'assets/microphone.webp': 'website/assets/microphone.webp',
  'assets/styles.png': 'docs/styles.png',
  'assets/preview.png': 'website/preview.png',
  'assets/license.txt': 'LICENSE', 'assets/credits.txt': 'THIRD_PARTY.txt',
};
for (const s of ['stage','night','takes','trim','export']) assets['assets/' + s + '.png'] = 'website/assets/screens/' + s + '.png';
for (const lang of ['latin', 'cyrillic']) {
  assets['assets/geist-' + lang + '.woff2'] = 'node_modules/@fontsource-variable/geist/files/geist-' + lang + '-wght-normal.woff2';
}
await mkdir(resolve(dir, 'assets'), {recursive:true});
for (const [dest, src] of Object.entries(assets)) {
  if (src === 'website/preview.png' && !meta && !(await readdir(resolve(root, 'website'))).includes('preview.png')) continue;
  if (/\.(css|js|svg|txt)$/.test(dest)) await writeFile(resolve(dir, dest), await read(src));
  else await copyFile(resolve(root, src), resolve(dir, dest));
}
await writeFile(resolve(dir, 'index.html'), page, 'utf8');
const output = await readdir(dir, {recursive:true, withFileTypes:true});
for (const f of output) {
  const target = resolve(f.parentPath, f.name);
  if (f.isSymbolicLink() || ![...Object.keys(assets), 'index.html', 'assets'].some(n => resolve(dir, n) === target))
    throw Error('Unexpected public asset ' + target);
}
console.log('VoxTake', version, presets.length, 'styles, release metadata', meta ? 'verified' : 'preview', '→ dist-pages');
