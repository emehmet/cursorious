import fs from 'node:fs';
import path from 'node:path';
import { fileURLToPath } from 'node:url';

const EXTENSION = fileURLToPath(new URL('../../extension', import.meta.url));

/** An update brings another folder while Chrome goes on with the code it has. */
export default async t => {
  const { app, connectTo, devtools, downloads, endBridge, evaluate, ok, until } = t;
  const folder = path.join(downloads, '..', 'renewed');
  const { version } = JSON.parse(fs.readFileSync(path.join(EXTENSION, 'manifest.json')));
  /** Both files tell the version. */
  const put = as => {
    fs.rmSync(folder, { recursive: true, force: true });
    fs.cpSync(EXTENSION, folder, { recursive: true });
    for (const [file, before] of [['manifest.json', '"version": '], ['renew.js', 'VERSION = ']]) {
      const text = fs.readFileSync(path.join(folder, file), 'utf8');
      fs.writeFileSync(path.join(folder, file), text.replace(new RegExp(`${before}(["'])[^"']*`), `${before}$1${as}`));
    }
  };
  // Without it Chrome loads no folder again. The user has it on, see README.md.
  const { targetId } = await devtools('Target.createTarget', { url: 'chrome://extensions', background: true });
  const settings = await connectTo(targetId);
  await until('developer mode', () => evaluate(`chrome.developerPrivate.updateProfileConfiguration({ inDeveloperMode: true })
    .then(() => chrome.developerPrivate.getProfileConfiguration()).then(one => one.inDeveloperMode)`, settings).catch(() => false));

  put('0.0.1');
  let before = app.connections;
  const greets = async what => (await until(what, () => app.connections > before && app.events('hello')[0], 15_000)).version;
  await devtools('Extensions.loadUnpacked', { path: folder });
  const old = await greets('the old one greets');
  ok('the old code is connected', old === '0.0.1', old);

  put(version);
  before = app.connections;
  const began = Date.now();
  await endBridge();
  const now = await greets('the new one greets');
  ok('after an update the new code connects by itself', now === version, now);
  ok('within a few seconds', Date.now() - began < 5000, Date.now() - began);
  ok('and the old one has not greeted before', app.connections === before + 2, app.connections - before);
  // What the other tests use for this goes through the worker that has ended.
  const { tab } = await app.ask('open', { group: 'Claude' });
  await app.ask('attach', { tab });
  const page = await app.ask('read', { tab, sites: [] });
  ok('nobody is asked again and it works', Array.isArray(page.controls), page);
  await devtools('Target.closeTarget', { targetId });
};
