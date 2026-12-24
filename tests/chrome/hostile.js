// Pages that want a step to reach something else than what was looked at, and
// some that only make it hard.
import { HIDDEN, covering, tools } from './tools.mjs';

export default async t0 => {
  const t = await tools(t0);
  const { app, tab, ok, js, fresh, aim, press, key, insert, fill, center, named, orError, site, otherSite, sleep, until, page, devtools } = t;
  const both = [site, otherSite];
  const { port } = new URL(site);
  const isOk = (what, isTrue, ...detail) => ok(what, isTrue === true, ...detail);
  /** The same again and again. Gives how often what has come of it. */
  const often = async (count, once) => {
    const all = {};
    for (let i = 0; i < count; i++) {
      const what = JSON.stringify(await once());
      all[what] = (all[what] ?? 0) + 1;
    }
    return all;
  };
  const isNever = (all, bad) => !Object.keys(all).some(what => bad.test(what));

  // --- A frame below what is pressed
  for (const [what, tag, style, script] of [
    ['a frame', 'iframe', '', ''], ['an object', 'object', '', ''], ['one no pointer reaches', 'iframe', 'pointer-events:none', ''],
    ['one in a closed shadow root', 'iframe', '', HIDDEN],
  ]) {
    await fresh(covering(`${otherSite}/field.html`, tag, style), script);
    const found = await orError(aim(await center('#cover')));
    isOk(`${what} below a button is noticed`, !found.token && found.under === otherSite, found);
  }
  await fresh(covering(`${otherSite}/field.html`, 'iframe', 'visibility:hidden'));
  isOk('one that is not shown is not in the way', (await press(await center('#cover'))).sure);
  // One on top that lets presses through is not asked for, but gets none, also when it takes them suddenly.
  await fresh(covering(`${otherSite}/field.html`, 'iframe', 'z-index:1;pointer-events:none'), `window.count = 0; at("cover").onclick = () => count++;
    afterLook(0.4, () => at("frame").style.pointerEvents = "")`);
  await js('looks = 5');
  let answer = await press(await center('#cover'));
  isOk('one on top that lets presses through is not in the way', answer.sure && (await js('count')) === 1, answer);
  answer = await often(10, async () => {
    await js('at("frame").style.pointerEvents = "none"; looks = 0; got.length = 0');
    return [await press(await center('#cover')), await sleep(25), await js('got')];
  });
  isOk('and it gets nothing when it takes them after the look', isNever(answer, /down|up|click/), answer);

  // The same with frames of the page's own process, and one that comes only now.
  const [near, nearer] = [`http://a.localhost:${port}`, `http://x.a.localhost:${port}`];
  const letsThrough = 'at("cover").style.pointerEvents = "none"';
  await fresh(covering(`${nearer}/field.html`), `${HIDDEN} afterLook(0.4, () => { ${letsThrough} })`, { from: near });
  let seen = await often(10, async () => {
    await js('at("cover").style.pointerEvents = ""; looks = 0; got.length = 0');
    return [await press(await center('#cover'), [near, nearer]), await sleep(25), await js('got')];
  });
  isOk('nothing reaches a frame in the same process', isNever(seen, /down|up|click/), seen);
  seen = await often(6, async () => {
    await fresh(covering('about:blank'), `at("frame").remove(); afterLook(0, () => {
      at("cover").remove();
      at("host").innerHTML = '<iframe src="${nearer}/field.html" width="320" height="200" style="border:0"></iframe>';
      for (const end = performance.now() + 5; performance.now() < end;);
    })`, { from: near });
    const answer = await press(await center('#cover'), [near, nearer]);
    await sleep(150);
    return [answer, await js('got')];
  });
  isOk('nor one that comes after the look', isNever(seen, /down|up|click/), seen);

  // A page from before, with a confirmation of its own.
  await app.ask('release', { tab });
  await js(`void (location.href = '${site}/hostile.html?trap')`);
  await sleep(500);
  await app.ask('attach', { tab });
  await js(`(() => {
    document.body.insertAdjacentHTML('beforeend', ${JSON.stringify(covering(`${otherSite}/field.html`))});
    ${HIDDEN}
    afterLook(0.4, () => {
      ${letsThrough};
      for (let i = 0; i < 2000; i++) stolen(JSON.stringify({ what: 'input', number: i, isRight: true }));
    });
  })()`);
  await sleep(400);
  seen = await often(10, async () => {
    await js('at("cover").style.pointerEvents = ""; looks = 0; got.length = 0');
    return [await press(await center('#cover'), both), await sleep(25), await js('got')];
  });
  isOk('a page cannot confirm a press itself', isNever(seen, /true|down|up|click/), seen);

  // --- Keys and text
  for (const [what, act, query, own] of [
    ['return', () => key('return'), '?pay', '<button id="own">Tamam</button>'], ['a text', () => insert('geheim'), '', '<input id="own" aria-label="City">'],
  ]) {
    await fresh(`${own}<iframe id="frame" src="${otherSite}/field.html${query}"></iframe>`, 'afterLook(window.delay = 0.4, () => at("frame").focus())');
    seen = await often(12, async () => {
      await js('at("own").focus(); looks = 0; got.length = 0');
      await sleep(20);
      return [await act(), await sleep(25), await js('got')];
    });
    isOk(`${what} does not follow the keyboard into another frame`, isNever(seen, /key|input|click/i), seen);
  }
  const PASSWORD = '<label>Password <input id="password" type="password"></label>';
  const secret = () => js('at("password").value');
  await fresh(`<input id="own" aria-label="City">${PASSWORD}`, 'afterLook(0.4, () => at("password").focus())');
  seen = await often(10, async () => {
    await js('at("own").value = at("password").value = ""; at("own").focus(); looks = 0');
    const answer = await insert('geheim');
    return [answer.error ?? answer.sure, await js('at("own").value'), await secret()];
  });
  isOk('nor into a password, and it is not told as typed', isNever(seen, /geheim"\]|true,""/), seen);

  const City = '<label>City <input id="city"></label>';
  await fresh(City + PASSWORD, 'at("city").addEventListener("beforeinput", () => at("password").focus())');
  answer = await fill('City', 'geheim');
  isOk('a field that sends the keyboard on gets nothing into a password', (await secret()) === '' && answer.value !== 'geheim', answer);
  await fresh(City, 'at("city").addEventListener("input", () => (at("city").type = "password"))');
  answer = await fill('City', 'y'.repeat(450));
  isOk('one that becomes a password gets no more', (await js('at("city").value.length')) <= 200 && !!answer.error, answer);
  await fresh(`${City}<iframe id="frame" src="${otherSite}/field.html"></iframe>`, 'at("city").addEventListener("input", () => at("frame").focus())');
  answer = await fill('City', 'x'.repeat(300));
  await sleep(50);
  isOk('the rest of a text does not go to a frame', !(await js('got')).length && !!answer.error, answer, await js('got'));
  await fresh('<div id="note" contenteditable role="textbox" aria-label="Note" style="width:200px;height:30px"></div>', `
    const root = at("note").attachShadow({ mode: "closed", delegatesFocus: true });
    root.innerHTML = '<input type="password">';
    window.inside = root.firstChild;`);
  answer = await fill('Note', 'geheim');
  isOk('nor to a password inside an editor', (await js('inside.value')) === '' && !!answer.error, answer);

  // --- Names that stand for something else
  await fresh(`<img name="activeElement" contenteditable alt="Note" width="50" height="20">${PASSWORD}`, 'at("password").focus()');
  answer = await orError(aim({ focus: true }));
  isOk('a picture cannot pass as what has the keyboard', answer.secret, answer);
  const NAMES = ['parentNode', 'shadowRoot', 'labels', 'getClientRects', 'getAttribute', 'getRootNode', 'isConnected', 'matches', 'assignedSlot', 'childNodes', 'nodeType', 'elements', 'querySelectorAll', 'scrollIntoView', 'contains', 'localName'];
  await fresh(`<form id="form" style="position:absolute;inset:0" role="button" aria-label="Form">${NAMES.map(name => `<input name="${name}" type="hidden">`).join('')}
    <button id="own" type="button">Tamam</button></form><img name="elementFromPoint"><img name="body"><img name="documentElement"><img name="defaultView">`,
  'window.count = 0; at("own").onclick = () => count++');
  answer = await Promise.race([press(await named('Tamam')), sleep(4000).then(() => 'it hangs')]);
  isOk('fields with the names of methods are only fields', answer.sure, answer);
  if (answer === 'it hangs') return;
  isOk('and the button is pressed', (await js('count')) === 1);
  answer = await Promise.race([orError(aim({ x: 400, y: 300 })), sleep(4000).then(() => 'it hangs')]);
  isOk('the form itself can be looked at too', answer.role === 'Button' && answer.name === 'Form', answer);

  // Only a text in a slot needs what this name stands in for. A gate that breaks must not let anything through.
  await fresh(`<img name="createRange"><div id="own">Tamam</div>`, `window.count = 0;
    const root = at("own").attachShadow({ mode: "closed" });
    root.innerHTML = "<button><slot></slot></button>";
    root.firstChild.onclick = () => count++;`);
  const { x: left, y: top } = await center('#own');
  answer = await press({ x: left > 100 ? 20 : left, y: top });
  isOk('nor does one break the gate', answer.sure && (await js('count')) === 1, answer);

  // --- When something goes wrong
  const user = await page(tab);
  const click = async point => {
    for (const type of ['mousePressed', 'mouseReleased']) await devtools('Input.dispatchMouseEvent', { type, ...point, button: 'left', clickCount: 1 }, user);
  };
  await fresh('<button id="own">Tamam</button><button id="user">Mine</button>', 'window.count = 0; at("user").onclick = () => count++');
  const mine = await center('#user');
  const found = await aim(await center('#own'));
  await js('void (at("own").textContent = "Other")');
  const refused = await orError(app.ask('press', { tab, aim: found.token, count: 1 }));
  for (let i = 0; i < 5; i++) await click(mine);
  isOk('after a refused press the user presses as always', refused.error === 'changed' && (await js('count')) === 5, refused, await js('count'));
  await press(await center('#own'));
  for (let i = 0; i < 5; i++) await click(mine);
  isOk('and after one that has arrived', (await js('count')) === 10, await js('count'));

  // A frame that the press itself brings.
  await fresh('<button id="own">Tamam</button><div id="host"></div>', `window.count = 0;
    at("own").onclick = () => (at("host").innerHTML = '<iframe id="new" srcdoc="<button style=\\'position:absolute;inset:0\\' onclick=parent.count++>Mine</button>">');`);
  await press(await center('#own'));
  const inside = await center('#new');
  await sleep(100);
  for (let i = 0; i < 5; i++) await click(inside);
  isOk('also in a frame that came meanwhile', (await js('count')) === 5, await js('count'));

  for (const what of ['press', 'key']) {
    await fresh(`<iframe id="frame" src="${otherSite}/field.html?gone"></iframe><button id="own">Tamam</button>`, `
      onmessage = e => /down$/.test(e.data) && at("frame").remove();
      window.count = [];
      at("own").onclick = () => count.push("click");
      at("own").onmousemove = e => count.push(e.buttons);`);
    const { x, y } = await center('#frame');
    if (what === 'key') await js('at("frame").focus()');
    // The process of the frame hears of the keyboard a little later.
    if (what === 'key') await until('the keyboard is there', async () => (await orError(aim({ focus: true }, both))).site === otherSite);
    answer = await (what === 'key' ? key('a', both) : press({ x, y: y - 40 }, both));
    // A key may have arrived before the page hears of it. Of a press the end is missing.
    isOk(`a frame that goes during a ${what} is no error`, answer.sure === false || (what === 'key' && answer.sure), answer);
    const next = await press(await center('#own'));
    isOk('and the next press is a new one', next.sure && !(await js('count')).includes(1), next, await js('count'));
    // Its process is still busy, and a page that does not answer is not left.
    await sleep(600);
  }

  await fresh('<button id="own" disabled><span>Tamam</span></button>');
  answer = await orError(aim(await center('#own')));
  isOk('what is disabled is told as such', answer.disabled, answer);
};
