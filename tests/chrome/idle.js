// Holding page loads, and what a tab does between two calls and after Cancel.
export default async t => {
  const { app, devtools, dialogs, ok, page, press, quiet, load, sleep, until, site, otherSite, hits, inWorker } = t;
  const count = async () => (await app.ask('tabs')).length;
  const title = tab => page(tab, 'document.title');
  const isTitle = (tab, wanted) => until(wanted, async () => (await title(tab).catch(() => '')) === wanted);
  const seen = path => hits.filter(hit => hit === path).length;

  // A redirect in a new tab.
  const { tab } = await app.ask('open', { group: 'Claude' });
  await app.ask('attach', { tab });
  await quiet('a redirect to another site is held before that site hears of it', async () => {
    const going = app.ask('go', { tab, url: `${site}/redirect` }).catch(e => e.message);
    const first = await app.next('held');
    await app.ask('held', { hold: first.hold, allow: true });
    const second = await app.next('held');
    await sleep(200);
    const before = seen('localhost/other.html');
    await app.ask('held', { hold: second.hold, allow: false });
    return { first: first.url, second: second.url, before, error: await going };
  }, r => (r.first === `${site}/redirect` && r.second === `${otherSite}/other.html` && r.before === 0 &&
    !seen('localhost/other.html') && /ABORTED/.test(r.error)) || r);

  // A service worker that answers page loads.
  await load(tab, `${site}/worker.html`);
  await isTitle(tab, 'Controlled');
  await quiet('a page load a service worker would answer is held', async () => {
    await press(tab, '#leave');
    const held = await app.next('held');
    await app.ask('held', { hold: held.hold, allow: false });
    return held;
  }, async held => (held.url === `${site}/other.html` && (await title(tab)) === 'Controlled') || held);
  await page(tab, 'navigator.serviceWorker.getRegistration().then(r => r.unregister()).then(() => true)');

  // Between two calls.
  await load(tab, `${site}/agent.html`);
  await press(tab, '#asks');
  await app.ask('idle', { tab });
  await quiet('a question between two calls does not freeze the page', () => sleep(700), async () =>
    (await Promise.race([page(tab, 'document.getElementById("out").textContent'), sleep(1000)])) === 'answer false');
  await page(tab, 'document.getElementById("same").click()');
  await isTitle(tab, 'Other');
  ok('between two calls a link loads at once', !app.events('held').length);
  ok('nothing is told before the next call', !app.events('dialog').length);

  await app.ask('attach', { tab });
  const dialog = app.events('dialog');
  ok('the question is told with the next call', dialog.length === 1 && dialog[0].answered && dialog[0].kind === 'confirm' &&
    dialog[0].text === 'Sure?', dialog);
  await load(tab, `${site}/agent.html`);
  const tabs = await count();
  await app.ask('idle', { tab });
  await app.ask('attach', { tab });
  await quiet('after idle and attach a link to another site is held', async () => {
    await press(tab, '#away');
    const held = await app.next('held');
    await app.ask('held', { hold: held.hold, allow: false });
    return held;
  }, held => (held.url === `${otherSite}/other.html` && !held.unsaved) || held);
  await quiet('and a new tab is caught', () => press(tab, '#blank'), async () =>
    ((await count()) === tabs && app.events('popup').length === 1) || app.events('popup'));
  await app.ask('scroll', { tab, ...(await t.place(tab, '#box')), lines: 5 });
  await until('scrolled', () => page(tab, 'document.getElementById("box").scrollTop > 0'));
  ok('and scrolling works', true);

  // A frame of another site has a process and a session of its own.
  await load(tab, `${site}/frames.html`);
  await until('the frame is loaded', () => seen('localhost/framed.html'));
  await sleep(300);
  for (const what of ['a new tab from a frame of another site is caught', 'after idle and attach too']) {
    app.lines.length = 0;
    await quiet(what, () => press(tab, 'iframe'), async () => {
      const all = app.events('popup');
      return ((await count()) === tabs && all.length === 1 && all[0].url === `${otherSite}/other.html?framed`) || all;
    });
    await app.ask('idle', { tab });
    await app.ask('attach', { tab });
  }

  // Cancel in Chrome's bar: nothing of ours can reach the tab any more.
  await load(tab, `${site}/unsaved.html`);
  await press(tab, '#text');
  await page(tab, 'document.getElementById("text").value = "half"');
  await inWorker(`chrome.debugger.detach({ tabId: ${tab} })`);
  await sleep(3100);
  const session = await page(tab);
  await devtools('Page.enable', {}, session);
  await page(tab, 'void setTimeout(() => document.getElementById("leave").click())');
  await until('Chrome asks', () => dialogs.length);
  await devtools('Page.handleJavaScriptDialog', { accept: false }, session);
  ok('three seconds after Cancel Chrome asks for unsaved text again', dialogs[0] === 'beforeunload' &&
    (await page(tab, 'document.getElementById("text").value')) === 'half', dialogs);
  const point = { ...(await t.place(tab, '#blank')), button: 'left', clickCount: 1 };
  for (const type of ['mousePressed', 'mouseReleased']) await devtools('Input.dispatchMouseEvent', { type, ...point }, session);
  await until('a new tab', async () => (await count()) === tabs + 1);
  ok('and a link opens its tab again', true);
  await t.giveBack();
};
