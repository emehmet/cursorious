// Documents that are opened anew, which takes away all that listens. Older editors
// and advertisements write theirs like this.
//   TRIES=300 node tests/chrome/run.js opened
import { tools } from './tools.mjs';

const { TRIES = 24 } = process.env;

export default async t0 => {
  const t = await tools(t0);
  const { app, ok, js, fresh, aim, press, key, insert, center, orError, site, otherSite, sleep, tab, load, page, hits } = t;
  const both = [site, otherSite];

  // The frame of another site is what was looked at, and has something else in it then.
  const acts = {
    text: () => insert('geheim', both), key: () => key('return', both),
    press: async () => {
      const { x, y } = await center('#frame');
      return press({ x, y: y + 20 }, both);
    },
  };
  const DELAYS = [0, 0.2, 0.4, 0.7, 1, 2];
  for (const [what, act] of Object.entries(acts)) {
    const all = {};
    let bad = 0;
    for (let i = 0; i < TRIES / 3; i++) {
      const delay = DELAYS[i % DELAYS.length];
      await fresh('<iframe id="frame" width="300" height="80" style="border:0"></iframe>');
      await js(`new Promise(done => { at('frame').onload = done; at('frame').src = '${otherSite}/opened.html?${delay}'; })`);
      await js('at("frame").focus()');
      // The process of the frame hears of the keyboard a little later.
      for (let n = 0; what !== 'press' && n < 50 && (await orError(app.ask('aim', { tab, sites: [site], focus: true }))).site !== otherSite; n++) await sleep(10);
      await js('got.length = 0');
      const answer = await orError(act());
      await sleep(30);
      const got = await js('got.join()');
      if (got) bad++;
      const how = `${delay} ${answer.error ?? answer.sure ?? JSON.stringify(answer)} ${got}`;
      all[how] = (all[how] ?? 0) + 1;
    }
    console.log(what, all);
    ok(`a frame that opens itself anew after the look gets nothing of a ${what}`, !bad, all);
  }

  // One that was written before stays usable, and what the page may not do as well.
  const EDITOR = '<button id="b" onclick="parent.count++">Bold</button><div id="e" contenteditable role="textbox" aria-label="Note">a</div>';
  const writing = `const d = (window.d = at("frame").contentDocument); d.open(); d.write(${JSON.stringify(`<body>${EDITOR}`)}); d.close();`;
  await fresh('<iframe id="frame" width="300" height="80" style="border:0"></iframe>', `window.count = 0; ${writing}`);
  await sleep(100);
  let answer = await press(await center('#frame').then(({ x, y }) => ({ x: x - 130, y: y - 30 })));
  ok('a button in a frame that was written is pressed', answer.sure && (await js('count')) === 1, answer, await js('count'));
  await js('at("frame").contentWindow.focus(); d.getElementById("e").focus()');
  answer = await orError(insert('Ada '));
  ok('and its editor takes a text', answer.sure && (await js('d.getElementById("e").innerText')).includes('Ada'), answer);

  const reopen = html => `{ document.open(); document.write(${JSON.stringify(`<title>New</title><body>${html}`)}); document.close(); }`;
  await fresh('', reopen('<a id="own" href="/other.html" target="_blank">More</a>'));
  app.lines.length = 0;
  await press(await center('#own'));
  await sleep(200);
  ok('a page that was written opens no tab', app.events('popup').length === 1, app.events('popup'));
  await fresh('', `${reopen('<button id="own">Tamam</button>')} onbeforeunload = event => { event.preventDefault(); return 'x'; };`);
  await press(await center('#own'));
  app.lines.length = 0;
  await js('void (location.href = "/other.html")');
  await sleep(300);
  const [held] = app.events('held');
  ok('and tells of unsaved text', held?.unsaved === true, app.events('held'));
  if (held) await app.ask('held', { hold: held.hold, allow: false });
};
