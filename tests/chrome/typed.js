// Pages that move the keyboard while a text or a key is on its way, in every phase of it.
import { tools } from './tools.mjs';

const { TIMES = 1 } = process.env;

export default async t0 => {
  const t = await tools(t0);
  const { ok, js, fresh, key, insert, fill, press, center, orError, otherSite, sleep, page, tab, devtools } = t;
  const PHASES = ['keydown', 'keypress', 'beforeinput', 'textInput', 'compositionstart', 'input', 'selectionchange', 'focus'];
  const EDITOR = inside => `<div id="own" contenteditable role="textbox" aria-label="City" style="width:200px;height:30px">a${inside}</div>`;
  const SECRET = '<input id="p" type="password">';
  const root = mode => `const root = at("own").attachShadow({ mode: "${mode}" }); root.innerHTML = '<slot></slot>${SECRET}'; window.p = root.querySelector("input");`;
  const PLACES = {
    'a password beside a field': ['<label>City <input id="own"></label>' + SECRET, 'window.p = at("p");'],
    'a password beside an editor': [EDITOR('') + SECRET, 'window.p = at("p");'],
    'a password in an editor': [EDITOR(SECRET), 'window.p = at("p");'],
    'a password in an open root': [EDITOR(''), root('open')],
    'a password in a closed root': [EDITOR(''), root('closed')],
    'an editor that draws its text': ['<label>City <input id="own"></label><div id="p" tabindex="0" style="width:200px;height:30px"></div>',
      'window.p = at("p"); p.value = ""; p.editContext = new EditContext(); p.editContext.addEventListener("textupdate", ({ text }) => (p.value += text));'],
    'one in a frame of another site': [`<label>City <input id="own"></label><iframe id="frame" src="${otherSite}/drawn.html"></iframe>`, 'window.p = at("frame");'],
    'a frame of another site': [`<label>City <input id="own"></label><iframe id="frame" src="${otherSite}/field.html"></iframe>`, 'window.p = at("frame");'],
  };
  const ACTS = { fill: () => fill('City', 'geheim'), insert: () => insert('geheim'), key: () => key('a') };
  const isLimited = /^\d+$/.test(process.env.PART ?? '');
  for (const [i, [place, [html, script]]] of Object.entries(PLACES).entries()) {
    if (isLimited && i % 2 !== Number(process.env.PART)) continue;
    for (const isPassive of [false, true]) {
      await fresh(html, `${script} window.phase = '';
        for (const type of ${JSON.stringify(PHASES)}) {
          const go = () => { if (phase === type) { phase = ''; p.focus(); } };
          at('own').addEventListener(type, go, { passive: ${isPassive} });
          if (type === 'selectionchange') document.addEventListener(type, go);
        }`);
      const wrong = [];
      for (const phase of PHASES) for (const [what, act] of Object.entries(ACTS)) for (let n = 0; n < (isPassive ? 1 : TIMES); n++) {
        await js(`phase = ''; if ('value' in p) p.value = ''; at('own').focus(); got.length = 0`);
        await sleep(15);
        await js(`phase = ${JSON.stringify(phase)}`);
        const answer = await orError(act());
        await sleep(/frame/.test(place) ? 25 : 5);
        const value = await js(`'value' in p ? p.value : got.filter(type => type !== 'keyup').join()`);
        // Written before the page has sent the keyboard on is written.
        if (value) wrong.push([what, phase, value, answer]);
      }
      ok(`${place} gets nothing in any phase${isPassive ? ', also with promises' : ''}`, !wrong.length, wrong.slice(0, 4));
    }
  }

  // The keyboard moves right after the last look.
  await fresh(EDITOR(SECRET), 'afterLook(0.4, () => at("p").focus())');
  let value = '';
  for (let i = 0; i < 10; i++) {
    await js('at("p").value = ""; at("own").focus(); looks = 0');
    await orError(insert('geheim'));
    value += await js('at("p").value');
  }
  ok('nor right after the look', value === '', value);

  // The field goes, and Chrome tells the page less of what it writes then.
  const gone = [];
  for (const phase of PHASES.slice(0, 4)) for (const [what, act] of Object.entries({ insert: ACTS.insert, key: ACTS.key })) {
    await fresh(PLACES['a password beside a field'][0], `at("own").addEventListener("${phase}", () => { at("own").remove(); at("p").focus(); }); at("own").focus()`);
    await sleep(20);
    const answer = await orError(act());
    const value = await js('at("p").value');
    if (value) gone.push([what, phase, value, answer]);
  }
  ok('nor when the field is taken away', !gone.length, gone);

  // Return often moves the keyboard on, and has done what it should then.
  const returns = {};
  for (const [name, html, script, then] of [
    ['presses a button', '<button id="own">One</button>', 'at("own").onclick = () => count++', 'count === 1'],
    ['sends a form', '<form id="f"><input id="own"><button>Go</button></form>', 'at("f").onsubmit = event => { event.preventDefault(); count++; }', 'count === 1'],
    ...['keydown', 'keypress'].map(phase => [`moves on at ${phase}`, '<input id="own"><form id="f"><input id="p"><button>Go</button></form>',
      `at("f").onsubmit = event => { event.preventDefault(); count++; }; at("own").on${phase} = event => { if (event.key === "Enter") at("p").focus(); }`, 'document.activeElement.id === "p" && !count']),
  ]) {
    await fresh(html, `window.count = 0; ${script}; at("own").focus()`);
    await sleep(20);
    const answer = await orError(key('return'));
    if (!answer.sure || !(await js(then))) returns[name] = answer;
  }
  ok('return does what it does', !Object.keys(returns).length, returns);

  await fresh('<iframe id="frame" srcdoc="<html contenteditable><body><p>a</p></body></html>"></iframe>');
  await js('(() => { at("frame").contentWindow.focus(); at("frame").contentDocument.documentElement.focus(); })()');
  const whole = await orError(insert('Ada'));
  ok('a page that is an editor as a whole takes a text', whole.sure && (await js('at("frame").contentDocument.body.innerText')).includes('Ada'), whole);

  await fresh('<img name="host"><label>City <input id="own"></label>');
  const named = await Promise.race([orError(fill('City', 'Ankara')), sleep(4000).then(() => 'it hangs')]);
  ok('a picture with the name of a root’s property does not stop the gate', named.value === 'Ankara', named);

  // What only the user can do goes on. A key of the user while a press is on its way, and the other way round.
  await fresh('<button id="own" style="width:100px;height:40px">Tamam</button><input id="mine"><button id="user">Mine</button>', `window.count = 0;
    at("own").onmousemove = () => 0; at("user").onclick = () => count++;`);
  const mine = await center('#user');
  const at = await center('#own');
  const user = await page(tab);
  const send = (method, params) => devtools(method, params, user);
  await js('at("mine").focus()');
  // Chrome drops keys that come right after a page has loaded.
  await sleep(150);
  let isOver = false;
  let typed = 0;
  const typing = (async () => {
    while (!isOver) {
      await send('Input.dispatchKeyEvent', { type: 'keyDown', key: 'x', text: 'x' });
      await send('Input.dispatchKeyEvent', { type: 'keyUp', key: 'x' });
      typed++;
    }
  })();
  // The button does not take the keyboard.
  await js('at("own").addEventListener("mousedown", event => event.preventDefault())');
  for (let i = 0; i < 10; i++) await orError(press(at));
  isOver = true;
  await typing;
  ok('keys of the user get through while something is pressed', (await js('at("mine").value.length')) === typed, await js('at("mine").value.length'), typed);
  isOver = false;
  let clicked = 0;
  const clicking = (async () => {
    while (!isOver) {
      for (const type of ['mousePressed', 'mouseReleased']) await send('Input.dispatchMouseEvent', { type, ...mine, button: 'left', clickCount: 1 });
      clicked++;
      await sleep(5);
    }
  })();
  await js('at("user").addEventListener("mousedown", event => event.preventDefault())');
  for (let i = 0; i < 10; i++) await orError(key('a'));
  isOver = true;
  await clicking;
  ok('and presses while something is typed', (await js('count')) === clicked, await js('count'), clicked);

  // A key that the page has given to something else.
  await fresh('<input id="own" aria-label="City"><button id="other" accesskey="s">Other</button>', 'window.count = 0; at("other").onclick = () => count++; at("own").focus()');
  const answer = await orError(key('ctrl+alt+s'));
  await sleep(50);
  ok('a key does not press what the page has given it to', !(await js('count')), answer);
};
