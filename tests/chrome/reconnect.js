// Cursorious ends in the middle of a call and comes back.
export default async t => {
  const { app, ok, page, press, load, sleep, until, site, inWorker } = t;
  const { tab } = await app.ask('open', { group: 'Claude' });
  await app.ask('attach', { tab });
  await load(tab, `${site}/unsaved.html`);
  await page(tab, 'document.getElementById("text").value = "half"');
  await press(tab, '#leave');
  await app.next('held');
  const isAttached = `chrome.debugger.getTargets().then(all => all.find(t => t.tabId === ${tab}).attached)`;
  app.socket.destroy();
  const ended = Date.now();
  await until('the tab is let go', async () => !(await inWorker(
    `chrome.debugger.sendCommand({ tabId: ${tab} }, 'Page.enable').then(() => true, () => false)`)), 2000);
  ok('the tab is let go within a second', Date.now() - ended < 1000, Date.now() - ended);
  await sleep(500);
  ok('and what was held is not loaded', (await page(tab, 'document.getElementById("text")?.value')) === 'half');
  await until('a second connection', () => app.connections === 2 && app.events('visible').length, 35_000);
  ok('it greets again', app.lines[0].bridge.pid > 0 && app.lines[1].event === 'hello', app.lines.slice(0, 2));
  ok('after about 30 seconds', Date.now() - ended > 25_000, Date.now() - ended);
  await app.ask('attach', { tab });
  ok('and works', await inWorker(isAttached));
};
