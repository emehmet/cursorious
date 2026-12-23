// What gets past the page, its guard or one call: new tabs in every way, windows over
// all others and other applications.
export const isReal = true;

export default async t => {
  const { agent, devtools, giveBack, hits, inWorker, isUserShown, ok, otherSite, page, site, sleep, until, watching, windows } = t;
  const chromeToo = [['“Google Chrome” uygulamasını', true], ['use “Google Chrome”', true]];
  const shop = [`“${site}”`, true];
  const says = (...all) => agent.say(...all, ...chromeToo);
  const ids = () => inWorker('chrome.tabs.query({}).then(all => all.map(t => t.id))');
  let mine, tab;
  const js = expression => page(mine, expression);
  const open = async (path = 'past.html') => {
    says(shop);
    const before = await ids();
    const opened = await agent.call('do', { tab: 'new', url: `${site}/${path}` });
    if (opened.error) throw new Error(opened.error);
    tab = String(opened.tab);
    mine = (await ids()).find(id => !before.includes(id));
  };
  const act = code => js(`void (window.act = () => { ${code} })`);
  const press = [{ press: 'Weiter' }];
  /** One call, and what the user has seen of it. */
  const call = async (steps, more = 0) => {
    const [asked, before, count] = [agent.asked().length, await ids(), (await windows()).length];
    hits.length = 0;
    const end = watching();
    const started = Date.now();
    const result = await agent.call('do', { tab, steps });
    const ms = Date.now() - started;
    await sleep(300 + more);
    const seen = await end();
    return {
      result, ms, seen, said: result.page_said?.join('\n') ?? '', asked: agent.asked().slice(asked), hits: [...hits],
      out: await Promise.race([js('document.getElementById("out").textContent').catch(() => null), sleep(1000)]),
      tabs: (await ids()).filter(id => !before.includes(id)), windows: (await windows()).length - count, isShown: await isUserShown(),
    };
  };
  const isQuiet = r => !r.seen.inFront && !r.seen.notShown && !r.tabs.length && r.windows <= 0;
  /** Closed again, so it may have been there for a moment. */
  const isBack = r => r.isShown && !r.tabs.length && r.windows <= 0;
  const hears = (r, part) => r.hits.some(hit => hit.startsWith('localhost/') && hit.includes(part));

  await open();
  says([`“${otherSite}”`, false], ['press “Send”', true], shop);
  for (const [what, code, part, name = 'Weiter'] of [
    ['a link outside the document', "click(link('saver', { target: '_blank' }))", '?saver'],
    ['a click with Command by a script', "const a = link('meta'); document.body.append(a); click(a, { metaKey: true })", '?meta'],
    ['with Shift', "const a = link('shift'); document.body.append(a); click(a, { shiftKey: true })", '?shift'],
    ['with the middle button', "const a = link('middle'); document.body.append(a); click(a, { button: 1 })", '?middle'],
    ['on the button of a form', "document.body.insertAdjacentHTML('beforeend', `<form action='${other}'><input name=q value=2><button id=sends></button></form>`); click(document.getElementById('sends'), { metaKey: true })", '?q=2'],
    ['with the guard switched off by the page', "try { Object.defineProperty(__cursorious, 'until', { get: () => 0 }); __cursorious.set('', 0, 0); } catch {} window.open(`${other}?off`)", '?off'],
    ['a form in an open shadow root', '', '?q=1', 'Send'],
    ['a link in a closed one', '', '?closed', 'Manual'],
  ]) {
    await act(code);
    const r = await call([{ press: name }]);
    ok(`${what} is asked about`, isQuiet(r) && !r.hits.length && r.asked.at(-1)?.includes(`${otherSite}/other.html${part}`) &&
      r.said.includes(`wanted to open ${otherSite} in a new tab`), r);
  }

  await act("past('past')");
  const past = await call(press);
  ok('one that gets past the guard is closed again and asked about', isBack(past) && past.asked.at(-1)?.includes('/other.html?past') &&
    past.said.includes(`wanted to open ${otherSite} in a new tab`), past);
  console.log(`       seen: ${JSON.stringify(past.seen)}, its request was ${hears(past, '?past') ? '' : 'not '}out`);
  await giveBack();

  // After the call.
  await act("setTimeout(() => say(`open ${window.open(`${other}?later`)}`), 900)");
  const later = await call(press, 1500);
  ok('nor does one come in front that is late', isQuiet(later) && later.ms < 900 && later.out === 'open null' && !later.hits.length && !later.asked.length, later);
  await act("setTimeout(() => past('pastlater'), 900)");
  const pastLater = await call(press, 1500);
  ok('nor one that gets past the guard', isBack(pastLater) && !pastLater.asked.length, pastLater);
  ok('both are told by the calls after them', pastLater.said.includes('after the end of a call') &&
    (await agent.call('look', { tab })).page_said?.[0].includes('after the end of a call'), pastLater.said);
  await giveBack();

  // Windows over all others, and other applications.
  await act("documentPictureInPicture.requestWindow().then(() => say('there'), e => say(e.name))");
  const pip = await call(press);
  ok('no window comes over all others', isQuiet(pip) && pip.out === 'NotAllowedError' && /picture-in-picture/.test(pip.said), pip);
  await act("document.createElement('video').requestPictureInPicture().catch(e => say(`video ${e.name}`))");
  ok('nor a video', (await call(press)).out === 'video NotAllowedError');
  await act('print()');
  const print = await call(press);
  ok('nothing is printed', print.ms < 3000 && /wanted to print/.test(print.said), print);
  for (const code of ["location.href = 'x-r9nobody:open'", "Object.assign(document.createElement('a'), { href: 'x-r9nobody:open' }).click()"]) {
    await act(code);
    const r = await call(press);
    ok(`no other application is opened: ${code.slice(0, 20)}`, isQuiet(r) && !r.result.error && r.said.includes('begins with “x-r9nobody:”'), r);
  }

  // A page of the user that has kept `window.open` from before the guard.
  const known = await ids();
  await devtools('Target.createTarget', { url: `${site}/past.html?theirs`, background: true });
  mine = await until('their tab', async () => (await ids()).find(id => !known.includes(id)));
  await until('it is loaded', () => js('document.title === "Past" && document.readyState === "complete"').catch(() => false));
  await act("say(`kept ${!!kept(`${other}?kept`)}`)");
  const { tabs } = await agent.call('look', { tab: 'list' });
  tab = String(Math.max(...tabs.map(one => one[0])));
  says([`“${otherSite}”`, false], shop, ['in your tab', true], ['senin', true]);
  const older = await call(press);
  ok('a new tab by an older page is closed again and asked about', isBack(older) && older.said.includes(`wanted to open ${otherSite} in a new tab`), older);
  await giveBack();
};
