import {test} from 'node:test';
import assert from 'node:assert/strict';
import {createHash} from 'node:crypto';
import {releaseValues} from '../../scripts/pages-release.mjs';

const version = '2.7.12';
const root = 'https://github.com/gitkalenyuk/VoxTake/releases/download/v2.7.12/';
const names = ['VoxTake_2.7.12_aarch64.dmg', 'VoxTake_2.7.12_x64.dmg',
  'VoxTake_2.7.12_x64-setup.exe', 'VoxTake-2.7.12-portable-win64.zip'];
const hash = data => createHash('sha256').update(data).digest('hex');
const asset = (name, data, size) => ({
  name, url:root + name, size, state:'uploaded', digest:'sha256:' + hash(data),
});

function example(edit = lines => lines) {
  const lines = names.map(name => hash(name) + '  ' + name);
  const bytes = Buffer.from(edit(lines).join('\n') + '\n');
  const assets = names.map(name => asset(name, name, 1572864));
  assets.push(asset('SHA256SUMS.txt', bytes, bytes.length));
  return [{tagName:'v' + version, isDraft:false, isPrerelease:false, assets}, bytes];
}

test('preview has the same direct HTTPS links without inventing file sizes', () => {
  const page = releaseValues(version);
  assert.equal(page['url-arm'], root + names[0]);
  assert.equal(page['url-sha'], root + 'SHA256SUMS.txt');
  assert.equal(page['size-zip'], '');
  assert.throws(() => releaseValues('v2.7.12'), /numeric/);
});

test('a stable release must have four matching files and exact checksum entries', () => {
  const page = releaseValues(version, ...example(lines => lines.reverse()));
  ['arm','intel','win','zip'].forEach((id, i) => {
    assert.equal(page['url-' + id], root + names[i]);
    assert.equal(page['size-' + id], ' · 1,5 МіБ');
  });
});

test('unknown, draft, prerelease and wrong version uploads never become a preview', () => {
  const [meta, bytes] = example();
  for (const change of [{tagName:'v2.7.1'}, {isDraft:true}, {isPrerelease:true}, {assets:undefined}, {isDraft:undefined}]) {
    assert.throws(() => releaseValues(version, {...meta,...change}, bytes), /not published/);
  }
  assert.throws(() => releaseValues(version, null, bytes), /not published/);
  assert.throws(() => releaseValues(version, meta), /SHA256SUMS/);
});

test('every release file must be unique and fully uploaded at the right address', () => {
  for (let i=0; i<=names.length; ++i) {
    for (const change of [{size:0}, {size:null}, {size:'1'}, {url:'https://example.org/'},
      {state:'starter'}, {digest:null}, {name:'other'}, {digest:'sha256:1234'}]) {
      const [meta, bytes] = example();
      Object.assign(meta.assets[i], change);
      assert.throws(() => releaseValues(version, meta, bytes), /release asset/);
    }
    const [meta, bytes] = example();
    meta.assets.push(meta.assets[i]);
    assert.throws(() => releaseValues(version, meta, bytes), /release asset/);
  }
});

test('wrong, missing, duplicate and extra checksum lines fail closed', () => {
  for (const edit of [lines => lines.slice(1), lines => [...lines,lines[0]],
    lines => [...lines,hash('x') + '  x'], lines => [hash('x') + '  ' + names[0], ...lines.slice(1)]]) {
    assert.throws(() => releaseValues(version, ...example(edit)), /checksum entry/);
  }
  const [meta, bytes] = example();
  bytes[0] ^= 1;
  assert.throws(() => releaseValues(version, meta, bytes), /SHA256SUMS/);
});
