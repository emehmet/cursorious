// What a tab holds is not lost when it is let go, at whatever moment.
import fs from 'node:fs';

export default async t => {
  const { app, devtools, downloads, ok, page, press, load, sleep, until, site, hits } = t;
  const seen = path => hits.some(hit => hit === path);
  const open = async () => {
    const { tab } = await app.ask('open', { group: 'Claude' });
    await app.ask('attach', { tab });
    return tab;
  };
  const write = tab => page(tab, 'document.getElementById("text").value = "half"');
  /** Null when another page is there or it does not answer. */
  const text = tab => Promise.race([page(tab, 'document.getElementById("text")?.value ?? null'), sleep(1000).then(() => null)]);

  // An export while there is unsaved text.
  let tab = await open();
  await load(tab, `${site}/unsaved.html`);
  await write(tab);
  for (const [name, address] of [['blob', 'URL.createObjectURL(new Blob(["export"]))'], ['data', '"data:text/plain,export"']]) {
    await page(tab, `Object.assign(document.createElement('a'), { href: ${address}, download: '${name}.txt' }).click()`);
    await until(`the ${name} is saved`, () => fs.existsSync(`${downloads}/${name}.txt`)).then(
      () => ok(`a download from a ${name} address works beside unsaved text`, true), e => ok(e.message, false));
  }
  ok('and the text stays', (await text(tab)) === 'half');

  // Going back to where the tab began.
  await page(tab, 'void setTimeout(() => history.back())');
  await sleep(400);
  ok('there is no empty page to go back to', (await text(tab)) === 'half',
    await page(tab, '[location.href, history.length]'));

  // Every end crosses a page that leaves, at slightly different moments. Once the
  // guard is off the page is asked by Chrome itself, and nothing is lost by us.
  let byChrome = 0;
  const lost = [];
  const isAsked = () => page(tab, 'sessionStorage.asked === "true"');
  for (const end of ['idle', 'release', 'stop']) {
    for (const delay of [0, 1, 2, 4, 8, 16]) {
      app.lines.length = 0;
      hits.length = 0;
      await app.ask('attach', { tab });
      await page(tab, 'sessionStorage.asked = ""');
      // Not with a timer of the page, as a hidden one may be a second late.
      page(tab, 'document.getElementById("leave").click()').catch(() => {});
      await sleep(delay);
      if (end === 'stop') app.stop++;
      await app.ask(end, { tab });
      await sleep(150);
      if ((await text(tab)) !== 'half' || seen('127.0.0.1/other.html')) {
        if (await isAsked()) byChrome++;
        else lost.push([end, delay]);
        await app.ask('attach', { tab });
        await load(tab, `${site}/unsaved.html`);
        await write(tab);
      }
    }
  }
  ok('no end loses the text of a page that is leaving', !lost.length && byChrome < 15, lost, byChrome);

  // A page that is busy hears late that its guard is off.
  const left = [];
  for (const end of ['idle', 'release', 'stop']) {
    for (const busy of [500, 1500]) {
      app.lines.length = 0;
      hits.length = 0;
      await app.ask('attach', { tab });
      await page(tab, 'sessionStorage.asked = ""');
      page(tab, `(() => { for (const end = Date.now() + ${busy}; Date.now() < end; ); document.getElementById("leave").click(); })()`).catch(() => {});
      await sleep(100);
      if (end === 'stop') app.stop++;
      await app.ask(end, { tab });
      await sleep(300);
      if ((await text(tab)) === 'half' && !seen('127.0.0.1/other.html')) continue;
      if (!(await isAsked())) left.push([end, busy]);
      await app.ask('attach', { tab });
      await load(tab, `${site}/unsaved.html`);
      await write(tab);
    }
  }
  ok('nor does one while the page is busy', !left.length, left);

  await app.ask('attach', { tab });
  hits.length = 0;
  const going = app.ask('go', { tab, url: `${site}/other.html` }).catch(e => e.message);
  await sleep(2);
  app.stop++;
  await app.ask('stop');
  await going;
  await sleep(300);
  ok('a stop right after go loads nothing', !seen('127.0.0.1/other.html') && (await text(tab)) === 'half', hits);

  // The service worker ends in the middle of a call.
  await app.ask('attach', { tab });
  await press(tab, '#leave');
  await app.next('held');
  const { connections } = app;
  const worker = (await devtools('Target.getTargets')).targetInfos.find(i => i.type === 'service_worker' && i.attached);
  await devtools('Target.closeTarget', { targetId: worker.targetId });
  await sleep(500);
  // Any event of a tab starts it again.
  const extra = await devtools('Target.createTarget', { url: 'about:blank' });
  await until('it is back', () => app.connections > connections && app.events('hello').length);
  await until('the page answers', async () => (await text(tab)) !== null);
  ok('a new service worker does not let through what the last one held', (await text(tab)) === 'half' &&
    !seen('127.0.0.1/other.html'), hits);
  await app.ask('attach', { tab });
  const point = await t.place(tab, '#leave');
  await t.pressAt(tab, point);
  const held = await app.next('held');
  ok('and holds the tab as before', held.unsaved, held);
  await app.ask('held', { hold: held.hold, allow: false });
  await devtools('Target.closeTarget', { targetId: extra.targetId });
};
