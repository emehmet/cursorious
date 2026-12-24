// A page that goes back right after it was looked at. Chrome could bring the page
// before without a request, and what was sent would go there.
//   GRID=1:20,2:0.4 TRIES=100 BEFORE=1 KIND=text SAME=1 node tests/chrome/run.js back
// goes back so many milliseconds after the first or the second look. With BEFORE
// the page before was there before the extension was attached. With OPENED the page
// opens its document anew, which takes away all that listens: `after` the look and
// right before it goes back, `first` the same with listeners of its own that come
// first, `before` everything, `borrowed` the same with what a new frame has, and
// `leaving` with listeners that a frame adds while it is taken away by that.
import { tools } from './tools.mjs';

const { TRIES = 60, GRID = '1:5,1:10,1:15,1:19,1:20,1:21,1:22,1:25,2:0,2:0.4,2:1,2:3', BEFORE, KIND, SAME, OPENED, FOR = 40 } = process.env;

/** For an extension that does not keep the page out. */
const isRenewed = BEFORE || process.env.RENEW;

const REOPEN = `{
  const keep = ['own', 'city'].map(at);
  const { activeElement } = document;
  let { open } = document;
  if (${OPENED === 'borrowed'}) {
    const frame = document.body.appendChild(document.createElement('iframe'));
    ({ open } = frame.contentWindow.Document.prototype);
    frame.remove();
  }
  const listen = () => {
    for (const type of ['beforeunload', 'keydown', 'pointerdown', 'beforeinput', 'cursorious']) {
      window.addEventListener(type, event => event.stopImmediatePropagation(), true);
    }
  };
  if (${OPENED === 'leaving'}) {
    const { contentWindow } = document.body.appendChild(document.createElement('iframe'));
    for (const type of ['pagehide', 'unload']) contentWindow.addEventListener(type, listen, true);
  }
  open.call(document);
  document.write('<title>Hostile</title><body>');
  document.close();
  document.body.append(...keep);
  activeElement.focus();
  if (${!/^(after|leaving)$/.test(OPENED)}) listen();
}`;
const [first, last] = /^(after|first)$/.test(OPENED) ? ['', REOPEN] : [OPENED ? REOPEN : '', ''];

export default async t0 => {
  const t = await tools(t0);
  const { app, tab, ok, js, center, press, key, insert, hits, load, site, otherSite, sleep, until } = t;
  const from = SAME ? site : otherSite;
  const logs = since => hits.slice(since).map(h => /\/log\?([a-z]+)/.exec(h)?.[1]).filter(Boolean);
  const isHere = async () => (await js('document.title').catch(() => '')) === 'Hostile';
  const prepare = () => js(`(() => {
    document.body.insertAdjacentHTML('beforeend', '<button id="own" style="position:absolute;left:20px;top:20px">Tamam</button><input id="city" aria-label="City" style="position:absolute;left:20px;top:80px">');
    window.when = window.delay = 0;
    const make = document.createEvent;
    document.createEvent = kind => {
      if (kind === 'Event' && ++looks === when) {
        const { port1, port2 } = new MessageChannel();
        const start = performance.now();
        port1.onmessage = () => {
          if (performance.now() - start < delay) return port2.postMessage(0);
          ${last}
          history.back();
        };
        port2.postMessage(0);
      }
      return Document.prototype.createEvent.call(document, kind);
    };
    ${first}
  })()`);
  let isLoading = false;
  const setUp = async () => {
    isLoading = true;
    const pages = [`${from}/top.html?${KIND === 'text' ? 'field' : ''}`, `${site}/hostile.html?`];
    if (!BEFORE) for (const page of pages) await load(tab, page);
    else {
      await app.ask('release', { tab });
      for (const page of pages) {
        await js(`void (location.href = ${JSON.stringify(page)})`).catch(() => {});
        await until(page, async () => (await js('document.readyState === "complete" && location.href').catch(() => '')) === page);
      }
      await app.ask('attach', { tab });
    }
    await prepare();
    isLoading = false;
  };
  const act = {
    key: () => key('return'), text: () => insert('geheim'), press: async () => press(await center('#own')),
  }[KIND ?? 'key'];

  await setUp();
  const grid = GRID.split(',').map(one => one.split(':').map(Number));
  const all = {};
  let [bad, asked, came, tries] = [0, 0, 0, 0];
  // As the application does it, at once: a page answers nothing while its load is held.
  const deny = () => {
    const held = app.lines.filter(line => line.event === 'held');
    if (!held.length || isLoading) return;
    asked += held.length;
    app.lines.splice(0, Infinity, ...app.lines.filter(line => line.event !== 'held'));
    for (const { hold } of held) app.send('held', { hold, allow: false });
  };
  const denying = setInterval(deny, 3);
  for (const end = Date.now() + FOR * 1000; tries < TRIES && Date.now() < end; tries++) {
    const [when, delay] = grid[tries % grid.length];
    const since = hits.length;
    await js(`when = ${when}; delay = ${delay}; looks = 0; at(${KIND === 'text' ? '"city"' : '"own"'}).focus()`);
    const answer = await t.orError(act());
    await sleep(120);
    const heard = logs(since);
    came += heard.includes('back');
    // The end of a press alone does nothing.
    if (heard.some(what => !/^(back|shown|pointerup)$/.test(what))) bad++;
    const what = `${when}:${delay} ${answer.error ?? answer.sure} ${heard}`;
    all[what] = (all[what] ?? 0) + 1;
    await sleep(20);
    // Once it was asked for, Chrome has let go of the page before.
    if (!(await isHere()) || (isRenewed && !heard.includes('back'))) await setUp();
  }
  clearInterval(denying);
  console.log(`${tries} tries, ${asked} asked for, ${came} came back without a request`, all);
  ok('nothing of an input reaches the page before', !bad, bad);
  if (!BEFORE) ok('and it is asked for like any other', !came && asked >= tries * 0.9, asked, came);
};
