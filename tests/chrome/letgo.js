// Chrome lets a tab go for what is in its page: a frame of another extension, such
// as one for passwords, or a PDF.
import fs from 'node:fs';
import path from 'node:path';

export const isReal = true;

export default async ({ agent, devtools, downloads, inWorker, ok, page, site, sleep, until }) => {
  agent.say(['“Google Chrome” uygulamasını', true], ['use “Google Chrome”', true], [`“${site}”`, true]);
  let mine, tab;
  const js = expression => page(mine, expression);
  const run = (...steps) => agent.call('do', { tab, steps });
  const ids = () => inWorker('chrome.tabs.query({}).then(all => all.map(t => t.id))');
  const open = async () => {
    const before = await ids();
    const opened = await agent.call('do', { tab: 'new', url: `${site}/wants.html` });
    if (opened.error) throw new Error(opened.error);
    tab = String(opened.tab);
    mine = (await ids()).find(id => !before.includes(id));
  };
  const LET_GO = /Chrome let the tab go\. .* another extension has put a frame into it\./;
  const folder = path.join(downloads, '..', 'x');
  fs.mkdirSync(folder);
  fs.writeFileSync(`${folder}/manifest.json`, JSON.stringify({
    manifest_version: 3, name: 'Other', version: '1', web_accessible_resources: [{ resources: ['x.html'], matches: ['<all_urls>'] }],
  }));
  fs.writeFileSync(`${folder}/x.html`, 'Fill in');
  const { id } = await devtools('Extensions.loadUnpacked', { path: folder });
  const frame = address => js(`void document.body.append(Object.assign(document.createElement('iframe'), { id: 'f', src: ${address} }))`);
  const PDF = '%PDF-1.1\\n1 0 obj<</Type/Catalog/Pages 2 0 R>>endobj 2 0 obj<</Type/Pages/Kids[3 0 R]/Count 1>>endobj 3 0 obj<</Type/Page/MediaBox[0 0 99 99]/Parent 2 0 R>>endobj trailer<</Root 1 0 R>>';
  for (const [what, isRefused, address] of [
    ['a frame of another extension', true, `'chrome-extension://${id}/x.html'`],
    ['a PDF', false, `URL.createObjectURL(new Blob(["${PDF}"], { type: 'application/pdf' }))`],
  ]) {
    await open();
    const acting = run({ wait_ms: 3000 }, { press: 'Notice' });
    await sleep(500);
    await frame(address);
    const { error } = await acting;
    ok(`${what} ends the call`, LET_GO.test(error) && !/Stopped/.test(error), error);
    // Chrome lets the tab go before that extension has started, and once more after.
    if (isRefused) await until('its frame', async () => (await devtools('Target.getTargets')).targetInfos.some(one => one.url.includes(`${id}/x.html`)));
    const next = await agent.call('look', { tab });
    ok(isRefused ? 'the next one says why' : 'the next one works', isRefused ? LET_GO.test(next.error) : next.title === 'Wants', next);
    await js('document.getElementById("f").remove()');
    // Chrome takes a moment.
    await sleep(300);
    const without = await agent.call('look', { tab });
    ok('and without it all works', without.title === 'Wants', without);
  }
  await devtools('Extensions.uninstall', { id });

  // Chrome puts a tab of the user to sleep, for example to save memory.
  const before = await ids();
  await devtools('Target.createTarget', { url: `${site}/other.html?sleeps`, background: true });
  const theirs = await until('their tab', async () => (await ids()).find(id => !before.includes(id)));
  const of = id => inWorker(`chrome.tabs.get(${id}).then(({ status, discarded }) => ({ status, discarded }))`);
  await until('it is loaded', async () => (await of(theirs)).status === 'complete');
  const asleep = await inWorker(`chrome.tabs.discard(${theirs}).then(tab => tab.id)`);
  const { tabs } = await agent.call('look', { tab: 'list' });
  const sleeping = await agent.call('look', { tab: String(Math.max(...tabs.map(one => one[0]))) });
  ok('a tab that is asleep is told and sleeps on', /This tab is asleep\. Open its address in a new tab, or ask the user to open this one\./.test(sleeping.error) && (await of(asleep)).discarded, sleeping, await of(asleep));
};
