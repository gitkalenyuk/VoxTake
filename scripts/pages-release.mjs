// Make preview links from the project version. A production build also requires
// every public GitHub asset and the uploaded list of checksums to agree.
import {createHash} from 'node:crypto';

export function releaseValues(version, metadata, manifest) {
  if (!/^\d+\.\d+\.\d+$/.test(version)) throw Error('Expected numeric package version');
  const repo = 'https://github.com/gitkalenyuk/VoxTake';
  const tag = 'v' + version;
  const releases = repo + '/releases';
  const files = {
    arm: 'VoxTake_' + version + '_aarch64.dmg',
    intel: 'VoxTake_' + version + '_x64.dmg',
    win: 'VoxTake_' + version + '_x64-setup.exe',
    zip: 'VoxTake-' + version + '-portable-win64.zip',
    sha: 'SHA256SUMS.txt',
  };
  const values = {repo, version, tag, release: releases + '/tag/' + tag};
  const preview = metadata === undefined && manifest === undefined;
  if (!preview && (metadata?.tagName !== tag || metadata.isDraft !== false ||
      metadata.isPrerelease !== false || !Array.isArray(metadata.assets))) {
    throw Error('The requested release is not published');
  }
  const expected = new Set();
  for (const [id, name] of Object.entries(files)) {
    const link = releases + '/download/' + tag + '/' + name;
    values['url-' + id] = link;
    values['size-' + id] = '';
    if (preview) continue;
    const matches = metadata.assets.filter(item => item?.name === name);
    const file = matches[0];
    if (matches.length !== 1 || file.url !== link || !Number.isSafeInteger(file.size) || file.size <= 0 ||
        file.state !== 'uploaded' || !/^sha256:[\da-f]{64}$/.test(file.digest)) {
      throw Error('Expected release asset ' + name + ' is missing, ambiguous or incomplete');
    }
    values['size-' + id] = ' · ' + (file.size / 1048576).toFixed(1).replace('.', ',') + ' МіБ';
    if (id === 'sha') {
      if (!Buffer.isBuffer(manifest) || manifest.length !== file.size ||
          'sha256:' + createHash('sha256').update(manifest).digest('hex') !== file.digest) {
        throw Error('Uploaded SHA256SUMS.txt does not match GitHub metadata');
      }
    } else {
      expected.add(file.digest.slice(7) + '  ' + name);
    }
  }
  if (!preview) {
    for (const line of manifest.toString('utf8').replace(/\r?\n$/, '').split(/\r?\n/)) {
      if (!expected.delete(line)) throw Error('Unexpected or invalid checksum entry');
    }
    if (expected.size) throw Error('Missing checksum entry');
  }
  return values;
}
