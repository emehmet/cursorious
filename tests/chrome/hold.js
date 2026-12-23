// The agent works in a tab the user does not see.
export default async t => {
  const { app, ok, page, press, quiet, load, until, site, otherSite, hits, inWorker } = t;
  const count = async () => (await app.ask('tabs')).length;
  const { tab } = await app.ask('open', { group: 'Claude' });
  const tabs = await count();
  await app.ask('attach', { tab });
  await load(tab, `${site}/agent.html`);
  const said = () => page(tab, 'document.getElementById("out").textContent');
  /** Exactly one pop-up, and no tab. */
  const popup = async expected => {
    const all = app.events('popup').map(({ event, tab, page, ...rest }) => rest);
    app.lines.splice(0, Infinity, ...app.lines.filter(line => line.event !== 'popup'));
    const isRight = JSON.stringify(all) === JSON.stringify(expected ? [{ sized: false, post: false, ...expected }].map(
      ({ url, ...rest }) => ({ url: url[0] === '?' ? `${site}/other.html${url}` : url, ...rest })) : []);
    return (isRight && (await count()) === tabs) || all;
  };

  await quiet('a press counts as real', () => press(tab, '#button'), async () =>
    (await said()) === 'pressed true');
  for (const [what, selector, expected] of [
    ['a link for a new tab opens nothing', '#blank', { url: '?blank' }],
    ['one that stops the event neither', '#stopped', { url: '?stopped' }],
    ['one the page has prevented is not told', '#prevented', null],
    ['nor one it prevents after stopping it', '#late', null],
    ['window.open opens nothing', '#open', { url: '?open' }],
    ['a second one for the same press is not told', '#twice', { url: '?1' }],
    ['window.open without an address is told', '#empty', { url: 'about:blank' }],
    ['and with an empty one', '#nothing', { url: 'about:blank' }],
    ['a window is told as one', '#sized', { url: '?sized', sized: true }],
    ['document.open opens nothing', '#written', { url: '?written' }],
    ['a link outside the document opens nothing', '#detached', { url: '?detached' }],
    ['a form comes with its address', '#getter', { url: '?q=a+b%26c&b=1' }],
    ['a form with a body is only named', '#poster', { url: '?post', post: true }],
    ['form.submit() opens nothing', '#submits', { url: '?q=a+b%26c' }],
  ]) await quiet(what, () => press(tab, selector), () => popup(expected));

  await quiet('a link into a frame goes there', () => press(tab, '#inframe'), async () =>
    ((await popup(null)) === true && hits.includes('127.0.0.1/other.html?inner') && !app.events('held').length));
  const box = await t.place(tab, '#box');
  await app.ask('scroll', { tab, ...box, lines: 5 });
  await until('scrolled', () => page(tab, 'document.getElementById("box").scrollTop > 0'));
  ok('scrolling works', true);

  // Something the guard has missed. The application sends the user's tab back.
  app.lines.length = 0;
  const missed = await inWorker(`chrome.tabs.create({ active: true, openerTabId: ${tab}, url: 'about:blank' }).then(t => t.id)`);
  const up = await app.next('visible');
  ok('a tab that comes up names its opener', up.tab === missed && up.before === t.user && up.opener === tab, up);
  await app.ask('activate', { tab: up.before });
  ok('the user\'s tab is back', await t.isUserShown());
  await inWorker(`chrome.tabs.remove(${missed})`);

  const secret = await page(tab, `(async () => {
    const [field, plain] = ['password', 'text'].map(type => Object.assign(document.createElement('input'), { type }));
    document.body.append(field, plain);
    await new Promise(done => setTimeout(done));
    field.type = 'text';
    await new Promise(done => setTimeout(done));
    return [field, plain].map(__cursorious.isSecret);
  })()`);
  ok('a password that is shown stays secret', secret[0] && !secret[1], secret);

  // Leaving a page with unsaved text.
  await load(tab, `${site}/unsaved.html`);
  await page(tab, 'document.getElementById("text").value = "half"');
  const text = () => page(tab, 'document.getElementById("text")?.value');
  const leave = (act, allow) => async () => {
    // A refused `go` ends with an error.
    const acting = act().catch(() => {});
    const held = await app.next('held');
    await app.ask('held', { hold: held.hold, allow });
    await acting;
    return held;
  };
  const isHeld = held => held.unsaved && held.tab === tab && held.url === `${site}/other.html`;
  for (const [what, act] of [
    ['a link away from unsaved text is held', () => press(tab, '#leave')],
    ['a script that leaves too', () => press(tab, '#script')],
    ['and go', () => app.ask('go', { tab, url: `${site}/other.html` })],
  ]) await quiet(what, leave(act, false), async held => (isHeld(held) && (await text()) === 'half') || held);
  for (const [what, address] of [
    ['about:blank', '"about:blank"'],
    ['a blob', 'URL.createObjectURL(new Blob(["blob"], { type: "text/html" }))'],
  ]) await quiet(`${what}, which nobody can hold, is not loaded over it`, () =>
    page(tab, `void setTimeout(() => (location.href = ${address}))`), async () => (await text()) === 'half');
  await quiet('once allowed the new page is there', leave(() => press(tab, '#leave'), true), async held =>
    (isHeld(held) && (await page(tab, 'document.title')) === 'Other') || held);
  await load(tab, `${site}/unsaved.html`);
  await page(tab, 'void setTimeout(() => (location.href = "about:blank"))');
  await until('without text it is', () => page(tab, 'location.href === "about:blank"').catch(() => false));
  ok('about:blank is loaded when there is nothing to lose', true);

  // A frame that leaves by itself.
  await load(tab, `${site}/drafts.html`);
  const draft = id => page(tab, `text('${id}')`);
  for (const [what, id, from] of [['a frame', 'near', site], ['a frame of another site', 'far', otherSite]]) {
    await until('its text', async () => (await draft(id)) === 'half');
    const go = () => page(tab, `at('${id}').contentWindow.postMessage('leave', '*')`);
    const isOfFrame = held => held.unsaved && held.tab === tab && held.url === `${from}/other.html?framed`;
    await quiet(`${what} that leaves unsaved text is held`, leave(go, false), async held =>
      (isOfFrame(held) && (await draft(id)) === 'half') || held);
    await quiet(`${what} leaves once allowed`, leave(go, true), async held =>
      (isOfFrame(held) && (await draft(id)) === null && hits.includes(`${new URL(from).hostname}/other.html?framed`)) || held);
  }
  ok('no question of Chrome has come', !app.events('dialog').length, app.events('dialog'));

  // A page that is older than the guard.
  await app.ask('release', { tab });
  await page(tab, `location.href = '${site}/unsaved.html'`);
  await until('loaded', () => page(tab, 'document.title === "Unsaved" && document.readyState === "complete"'));
  await page(tab, 'document.getElementById("text").value = "old"');
  await app.ask('attach', { tab });
  await quiet('go does not leave unsaved text in an older page', () =>
    app.ask('go', { tab, url: `${site}/other.html` }).catch(e => e.message), async error =>
    (error === 'unsaved' && (await text()) === 'old' && !app.events('held').length) || error);
  await quiet('the guard works there as well', () => press(tab, '#blank'), () => popup({ url: '?blank' }));
  // The guard of this page has been through a release already.
  await app.ask('release', { tab });
  await app.ask('attach', { tab });
  await quiet('also after release and attach', () => press(tab, '#blank'), () => popup({ url: '?blank' }));
};
