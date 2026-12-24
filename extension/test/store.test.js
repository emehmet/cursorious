import assert from 'node:assert/strict';
import { execFileSync, spawnSync } from 'node:child_process';
import fs from 'node:fs';
import os from 'node:os';
import path from 'node:path';
import { test } from 'node:test';

const root = path.resolve(import.meta.dirname, '../..');
const script = path.join(root, 'scripts/store.sh');

test('store.sh refuses what the store or its users should not get', t => {
  const folder = fs.mkdtempSync(path.join(os.tmpdir(), 'cu-store-'));
  t.after(() => fs.rmSync(folder, { recursive: true }));
  let count = 0;
  /** What the check says of a zip with everything but the tests, once `change` was at it. */
  const check = change => {
    const mine = path.join(folder, `${++count}`);
    fs.cpSync(path.join(root, 'extension'), mine, { recursive: true, filter: from => !/\/test$|\.DS_Store$/.test(from) });
    const file = path.join(mine, 'manifest.json');
    const manifest = JSON.parse(fs.readFileSync(file));
    const { key } = manifest;
    delete manifest.key;
    change({ mine, manifest, key });
    fs.writeFileSync(file, JSON.stringify(manifest));
    execFileSync('zip', ['-qr', `${mine}.zip`, '.'], { cwd: mine });
    const { status, stdout } = spawnSync(script, ['--check', `${mine}.zip`], { encoding: 'utf8' });
    return status ? stdout.trim() : 'good';
  };
  assert.equal(check(() => {}), 'good');
  for (const [reason, change] of [
    [/"key"/, ({ manifest, key }) => (manifest.key = key)],
    [/description/, ({ manifest }) => delete manifest.description],
    [/description/, ({ manifest }) => (manifest.description = 'x'.repeat(133))],
    [/version/, ({ manifest }) => (manifest.version = '0.0.1')],
    [/icon/, ({ manifest }) => delete manifest.icons],
    [/icon/, ({ mine }) => fs.rmSync(path.join(mine, 'icons/128.png'))],
    [/test/, ({ mine }) => fs.mkdirSync(path.join(mine, 'test')) ?? fs.writeFileSync(path.join(mine, 'test/a.js'), '')],
    [/DS_Store/, ({ mine }) => fs.writeFileSync(path.join(mine, 'icons/.DS_Store'), '')],
  ]) assert.match(check(change), reason);
});
