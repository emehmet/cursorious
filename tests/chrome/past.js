// What gets past the page, its guard or one call: new tabs in every way, windows over
// all others and other applications.
import { acting } from './past-page.js';

export const isReal = true;

export default async t => {
  const { agent, devtools, giveBack, hits, inWorker, isUserShown, ok, otherSite, site, until } = t;
  const { act, at, call, ids, js, open, press, says, shop } = acting(t);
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

  // How long after its event a tab comes, for the time in opened.js.
  await inWorker(`void (self.gaps = [], self.asked = 0,
    chrome.debugger.onEvent.addListener((_, method) => { if (/windowOpen|frameRequestedNavigation/.test(method)) self.asked ||= Date.now(); }),
    chrome.tabs.onCreated.addListener(() => { if (self.asked) self.gaps.push(Date.now() - self.asked); self.asked = 0; }))`);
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
    (await agent.call('look', { tab: at.tab })).page_said?.[0].includes('after the end of a call'), pastLater.said);
  await giveBack();

  // Windows over all others, and other applications.
  await act("documentPictureInPicture.requestWindow().then(() => say('there'), e => say(e.name))");
  const pip = await call(press);
  ok('no window comes over all others', isQuiet(pip) && pip.out === 'NotAllowedError' && /picture-in-picture/.test(pip.said), pip);
  // Between two calls the page takes over the switch.
  await js("void __cursorious.renew('mine')");
  const renewed = await call(press);
  ok('nor after the page has taken over the guard', isQuiet(renewed) && /picture-in-picture/.test(renewed.said), renewed);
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

  for (const [what, code] of [
    ['its address', "Object.assign(document.createElement('iframe'), { src: 'x-r9nobody:open' })"],
    ['an attribute', "Object.assign(document.createElement('iframe'), { hidden: true })", "f.setAttribute('src', 'x-r9nobody:open')"],
  ].map(([what, make, then = '']) => [what, `const f = ${make}; document.body.append(f); ${then}`])) {
    await act(code);
    const r = await call([...press, { wait_ms: 500 }]);
    ok(`nor by a new frame with ${what}`, isQuiet(r) && !r.result.error && r.said.includes('begins with “x-r9nobody:”'), r);
  }

  // A page of the user that has kept `window.open` from before the guard.
  const known = await ids();
  await devtools('Target.createTarget', { url: `${site}/past.html?theirs`, background: true });
  at.mine = await until('their tab', async () => (await ids()).find(id => !known.includes(id)));
  await until('it is loaded', () => js('document.title === "Past" && document.readyState === "complete"').catch(() => false));
  await act("say(`kept ${!!kept(`${other}?kept`)}`)");
  const { tabs } = await agent.call('look', { tab: 'list' });
  at.tab = String(Math.max(...tabs.map(one => one[0])));
  says([`“${otherSite}”`, false], shop, ['in your tab', true], ['senin', true]);
  const older = await call(press);
  ok('a new tab by an older page is closed again and asked about', isBack(older) && older.said.includes(`wanted to open ${otherSite} in a new tab`), older);
  await giveBack();
  // An empty tab can be anybody's, so it stays.
  await act("setTimeout(() => kept(''), 900)");
  const empty = await call(press, 1500);
  // It is known only after a while that the tab stays empty.
  const isBackThen = await until('their tab is shown', isUserShown).catch(() => false);
  ok('of an empty one after the call only the front is taken', isBackThen && empty.tabs.length === 1, empty);
  await giveBack();
  console.log(`       the tabs came after ${JSON.stringify(await inWorker('self.gaps'))} ms`);
};
