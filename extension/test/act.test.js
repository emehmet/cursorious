import assert from 'node:assert/strict';
import { test } from 'node:test';
import { keyOf } from '../keys.js';
import { answers, ask, calls, happens, hold, methods, start, until } from './fake.js';
import { SITE, aim, begin, holdPress, page } from './page.js';

const inputs = () => calls.filter(c => /^Input\./.test(c.method) && c.params.type !== 'mouseMoved').map(c => c.params);
async function open() {
  await start();
  await ask('attach', { tab: 7 });
  begin();
}
const REF = { ref: 'main 7:L1:5', role: 'Button', name: 'Save' };

test('aim tells what a press would reach', async () => {
  await open();
  Object.assign(page, { around: [['link', 'More'], ['generic', '']] });
  Object.assign(page.facts, { around: ['Read more', 'City'], labels: [false, true], href: 'https://b.example/', submits: true });
  const { ok } = await aim();
  const { token, point, place, ...told } = ok;
  assert.ok(token);
  assert.equal(place, 'L1:main 7:5');
  assert.deepEqual(point, [50, 40]);
  assert.deepEqual(told, {
    page: SITE, site: SITE, under: null, role: 'Button', name: 'Save', text: 'Save', row: null,
    around: [['Link', 'More'], ['Link', 'Read more'], ['Label', ''], ['Label', 'City']],
    submits: true, search: false, secret: false, secret_form: false, editable: false, canvas: false,
    href: 'https://b.example/', download: false, action: null, disabled: false, opens: null, takes: 'text',
  });
  assert.deepEqual(inputs(), [], 'the pointer goes there, and nothing is pressed');
});

test('what cannot be found out is left out', async () => {
  await open();
  Object.assign(page, { marks: null, around: [['button', 'x']] });
  Object.assign(page.facts, { text: null, around: [null], labels: [false], isInput: true, hasInputs: true, isLost: true, href: 'x'.repeat(200_000) });
  const { ok } = await aim();
  for (const key of ['text', 'around', 'name', 'href']) assert.equal(ok[key], undefined, key);
  assert.equal(ok.secret, true, 'the guard cannot tell');
  assert.equal(ok.secret_form, true);
});

test('without a yes for its site nothing of a page is told', async () => {
  await open();
  const { ok } = await ask('aim', { tab: 7, sites: ['https://b.example'], x: 50, y: 40 });
  assert.deepEqual(ok, { page: SITE, site: SITE, under: null });
  assert.ok(!methods(7).includes('Input.dispatchMouseEvent'), 'not even the pointer goes there');
  assert.ok(!methods(7).includes('Accessibility.getPartialAXTree'));
});

test('no page is asked before a press whether it holds unsaved text', async () => {
  await open();
  // A frame that would not answer.
  const evaluate = answers['Runtime.evaluate'];
  let asked = 0;
  answers['Runtime.evaluate'] = params => (/wouldAsk/.test(params.expression) ? new Promise(() => asked++) : evaluate(params));
  Object.assign(page.facts, { submits: true, href: 'https://b.example/' });
  const { ok } = await aim(REF);
  assert.deepEqual(await ask('press', { tab: 7, aim: ok.token, count: 1 }), { ok: { sure: true } });
  assert.equal(asked, 0);
});

test('press compares every part of the token', async () => {
  const facts = change => () => Object.assign(page.facts, change);
  const changes = {
    document: () => (page.loader = 'L2'),
    node: () => (page.hit = 6),
    'active item': () => (page.item = 8),
    role: () => (page.role = 'link'),
    name: () => (page.name = 'Sil'),
    text: facts({ text: 'Sil' }),
    address: facts({ href: 'https://a.example/logout' }),
    around: () => {
      page.around = [['button', 'Sil']];
      Object.assign(page.facts, { around: [''], labels: [false] });
    },
    submits: facts({ submits: true }),
    download: facts({ download: true }),
    opens: facts({ opens: 'files' }),
    secret: () => (page.marks = [true, false]),
    'secret form': () => (page.marks = [false, true]),
    site: () => (page.url = 'https://b.example/'),
    'something meanwhile': () => (page.facts = null),
  };
  for (const [what, change] of Object.entries(changes)) {
    for (const query of [undefined, REF]) {
      await open();
      const { ok, error } = await aim(query);
      assert.ok(ok, `${what}: ${error}`);
      calls.length = 0;
      change();
      assert.deepEqual(await ask('press', { tab: 7, aim: ok.token, count: 1 }), { error: 'changed' }, what);
      assert.deepEqual(inputs(), [], what);
    }
  }
});

test('nothing is pressed that has moved or that something lies on', async () => {
  for (const change of [() => (page.rect[1] += 30), () => (page.isReached = false), () => (page.rect = null)]) {
    await open();
    const { ok } = await aim(REF);
    calls.length = 0;
    change();
    assert.deepEqual(await ask('press', { tab: 7, aim: ok.token, count: 1 }), { error: 'changed' });
    assert.deepEqual(inputs(), []);
  }
  // Already before the question.
  await open();
  page.isReached = false;
  assert.match((await aim(REF)).error, /lies over it/);
  page.rect = null;
  assert.match((await aim(REF)).error, /no place/);
  assert.match((await aim({ x: 5000, y: 5 })).error, /outside/);
});

test('a ref counts only for what was read', async () => {
  for (const other of [{ ref: 'main 7:L0:5' }, { ref: 'other:L1:5' }, { ref: 'x' }, { role: 'Link' }, { name: 'Sil' }]) {
    await open();
    assert.deepEqual(await aim({ ...REF, ...other }), { error: 'changed' }, JSON.stringify(other));
  }
  // The name was not given out as it is.
  await open();
  assert.ok((await aim({ ...REF, name: 'Hi [hidden]' })).ok);
});

test('only the last token counts, and only in its tab', async () => {
  await open();
  const old = (await aim()).ok.token;
  const { token } = (await aim()).ok;
  for (const aim of [old, undefined, null, 0]) {
    assert.deepEqual(await ask('press', { tab: 7, aim, count: 1 }), { error: 'changed' });
  }
  await ask('attach', { tab: 8 });
  assert.deepEqual(await ask('press', { tab: 8, aim: token, count: 1 }), { error: 'changed' });
  assert.deepEqual(inputs(), []);
  assert.deepEqual(await ask('press', { tab: 7, aim: token, count: 1 }), { ok: { sure: true } });
});

test('a press is one press, and two are looked at twice', async () => {
  await open();
  const { ok } = await aim(REF);
  assert.deepEqual(await ask('press', { tab: 7, aim: ok.token, count: 2 }), { ok: { sure: true } });
  assert.deepEqual(inputs().map(p => [p.type, p.x, p.y, p.clickCount]), [
    ['mousePressed', 60, 40, 1], ['mouseReleased', 60, 40, 1], ['mousePressed', 60, 40, 2], ['mouseReleased', 60, 40, 2],
  ]);
  for (const count of [0, 3, 1.5, undefined]) assert.ok((await ask('press', { tab: 7, aim: ok.token, count })).error);
  assert.equal(inputs().length, 4);
  // The first one has changed it.
  let asked = 0;
  page.asked = name => name === 'askGuard' && ++asked === 2 && (page.name = 'Sil');
  assert.match((await ask('press', { tab: 7, aim: ok.token, count: 2 })).error, /after the first click/);
  assert.equal(inputs().length, 6);
});

test('a press that did not arrive is told and not repeated', async () => {
  for (const [arrives, from, last] of [[false, 9, [-1, -1]], [null, 9, [-1, -1]], [true, 1, [-1, -1]]]) {
    await open();
    Object.assign(page, { arrives, from });
    const { ok } = await aim();
    assert.deepEqual(await ask('press', { tab: 7, aim: ok.token, count: 2 }), { ok: { sure: false } });
    assert.deepEqual(inputs().map(p => p.type), ['mousePressed', 'mouseReleased']);
    assert.deepEqual([inputs()[1].x, inputs()[1].y], last, 'nothing else is let go on');
  }
});

/** What was said to the gates, with the session: shut or open. */
const gates = () => calls.flatMap(({ method, params, session }) => {
  const what = method === 'Runtime.evaluate' && /\)\.(shut|open)\(\d/.exec(params.expression)?.[1];
  return what ? [[what, session]] : method === 'Input.dispatchMouseEvent' && params.type === 'mousePressed' ? [['press', session]] : [];
});
const frame = (sessionId, more) =>
  happens(7, 'Target.attachedToTarget', { sessionId, targetInfo: { type: 'iframe', targetId: sessionId, url: SITE }, ...more });
const isRunning = session => () => calls.some(c => c.session === session && c.method === 'Runtime.runIfWaitingForDebugger');

test('every frame is shut before a press and open after it', async () => {
  await open();
  frame('s');
  await until('it is prepared', isRunning('s'));
  answers['DOM.getFrameOwner'] = () => ({ backendNodeId: 99 });
  const { ok } = await aim();
  calls.length = 0;
  assert.ok((await ask('press', { tab: 7, aim: ok.token, count: 1 })).ok);
  const all = gates().map(([what, session]) => `${what} ${session ?? 'page'}`);
  assert.deepEqual(all.slice(0, 2).toSorted(), ['shut page', 'shut s']);
  assert.deepEqual([all[2], ...all.slice(3).toSorted()], ['press page', 'open page', 'open s']);
  // Documents that come only now are shut as well, and later ones are not.
  const scripts = method => calls.filter(c => c.method === `Page.${method}ScriptToEvaluateOnNewDocument`).length;
  assert.deepEqual([scripts('add'), scripts('remove')], [2, 2]);
});

test('without a gate that is shut nothing is sent, and it is opened again', async () => {
  await open();
  const { ok } = await aim();
  calls.length = 0;
  page.left = null;
  assert.deepEqual(await ask('press', { tab: 7, aim: ok.token, count: 1 }), { error: 'changed' });
  assert.deepEqual(inputs(), []);
  assert.equal(gates().at(-1)[0], 'open');
  // A page that stands still.
  const evaluate = answers['Runtime.evaluate'];
  answers['Runtime.evaluate'] = params => (/\.shut\(/.test(params.expression) ? new Promise(() => {}) : evaluate(params));
  assert.match((await ask('press', { tab: 7, aim: ok.token, count: 1 }, 5000)).error, /does not answer, so nothing was sent/);
  assert.deepEqual(inputs(), []);
});

test('a frame that comes during a press waits for its end', async () => {
  await open();
  const { ok } = await aim();
  const answer = answers['Input.dispatchMouseEvent'];
  let goOn;
  answers['Input.dispatchMouseEvent'] = async params => {
    if (params.type === 'mousePressed') await new Promise(done => (goOn = done));
    return answer(params);
  };
  const press = ask('press', { tab: 7, aim: ok.token, count: 1 });
  await until('it is pressed', () => goOn);
  frame('new', { waitingForDebugger: true });
  await until('it is prepared', () => calls.some(c => c.session === 'new' && c.method === 'Target.setAutoAttach'));
  await new Promise(done => setTimeout(done, 20));
  assert.ok(!isRunning('new')());
  goOn();
  assert.deepEqual(await press, { ok: { sure: true } });
  await until('it goes on', isRunning('new'));
});

test('an error after a press was sent only leaves it open', async () => {
  await open();
  const { ok } = await aim();
  const answer = answers['Input.dispatchMouseEvent'];
  answers['Input.dispatchMouseEvent'] = params => {
    if (params.type === 'mousePressed') throw new Error('Session with given id not found.');
    return answer(params);
  };
  assert.deepEqual(await ask('press', { tab: 7, aim: ok.token, count: 2 }), { ok: { sure: false } });
  const { type, x, y } = inputs().at(-1);
  assert.deepEqual([type, x, y], ['mouseReleased', -1, -1], 'no button stays down');
});

test('what is asked of a frame that goes fails with it', async () => {
  await open();
  frame('s');
  await until('it is prepared', isRunning('s'));
  answers['Page.getFrameTree'] = (_, tab, session) => {
    if (session) return new Promise(() => {});
    return { frameTree: { frame: { id: 'main 7', url: page.url, securityOrigin: SITE, loaderId: page.loader } } };
  };
  const from = Date.now();
  const aimed = aim();
  happens(7, 'Target.detachedFromTarget', { sessionId: 's' });
  assert.ok((await aimed).ok);
  assert.ok(Date.now() - from < 250);
});

test('text goes only where the keyboard was', async () => {
  await open();
  Object.assign(page.facts, { isInput: true, editable: true });
  const { ok } = await aim({ focus: true });
  const insert = text => ask('insert', { tab: 7, aim: ok.token, text });
  assert.deepEqual(await insert('Ada'), { ok: { sure: true, value: null, changed: false } });
  // Suggestions are no other field.
  Object.assign(page, { item: 8, name: 'Ada Lovelace' });
  assert.deepEqual(await insert(' L'), { ok: { sure: true, value: null, changed: false } });
  assert.equal(page.value, 'Ada L');
  assert.ok((await insert('x'.repeat(201))).error);
  for (const change of [() => (page.hit = 6), () => (page.loader = 'L2'), () => (page.marks = [true, false]), () => (page.facts.editable = false)]) {
    begin();
    Object.assign(page.facts, { isInput: true, editable: true });
    const { ok } = await aim({ focus: true });
    change();
    assert.deepEqual(await ask('insert', { tab: 7, aim: ok.token, text: 'x' }), { error: 'changed' });
    assert.equal(page.value, '');
  }
});

test('what a field makes of a text is told, unless it is secret', async () => {
  await open();
  const insert = async change => {
    begin();
    Object.assign(page.facts, { isInput: true, editable: true });
    change?.();
    const { ok } = await aim({ focus: true });
    return (await ask('insert', { tab: 7, aim: ok.token, text: '1234567' })).ok;
  };
  const becomes = value => () => (page.asked = name => name === 'valueOf' && (page.value = value));
  assert.deepEqual(await insert(becomes('1,234,567')), { sure: true, value: '1,234,567', changed: true });
  assert.deepEqual(await insert(becomes('')), { sure: true, value: '', changed: true });
  // Only the aim looks for secrets, what was typed needs no look.
  calls.length = 0;
  assert.deepEqual(await insert(becomes('Nr. 123 45 67')), { sure: true, value: null, changed: false });
  assert.equal(methods(7).filter(one => one === 'DOMSnapshot.captureSnapshot').length, 1);
  // The page shows a secret there, or in the name that is told with it.
  const shows = (value, more) => () => {
    becomes(value)();
    Object.assign(page, { secrets: ['hunter22secret'] }, more);
  };
  assert.deepEqual(await insert(shows('It is hunter22secret.')), { sure: true, value: 'It is [hidden].', changed: true });
  assert.deepEqual(await insert(shows('1,234,567', { name: 'Not hunter22secret' })), { sure: true, value: null, changed: true });
  // It cannot be found out, or the field is a secret one by now.
  assert.deepEqual(await insert(shows('hunter22secret', { secrets: null })), { sure: true, value: null, changed: true });
  assert.deepEqual(await insert(shows('1,234,567', { isSecretNow: true })), { sure: true, value: null, changed: true });
  // The page has made a password of it, or it is too long to be told as a whole.
  assert.deepEqual(await insert(becomes(null)), { sure: true, value: null, changed: false });
  assert.deepEqual(await insert(becomes('x'.repeat(5000))), { sure: true, value: null, changed: false });
  assert.deepEqual(await insert(() => (page.facts.secret = true)), { sure: true, value: null, changed: false });
  // It has sent the keyboard on, after it was written or before.
  assert.equal((await insert(() => (page.keyboard = null))).sure, true);
  assert.equal((await insert(() => Object.assign(page, { keyboard: null, isWritten: false }))).sure, false);
  // An editor that writes everything itself.
  assert.equal((await insert(() => (page.isWritten = false))).sure, true);
});

test('what was aimed at is named without secrets', async () => {
  await open();
  const secrets = ['hunter22secret'];
  const show = 'Copy hunter22secret';
  Object.assign(page, { secrets, name: show, around: [['link', show]] });
  Object.assign(page.facts, { text: show, row: `Of ${secrets[0]}`, around: [show], labels: [false], href: 'https://a.example/?q=hunter22secret', action: null });
  const { ok } = await aim();
  const named = () => ask('named', { tab: 7, aim: ok.token });
  assert.deepEqual(await named(), { ok: {
    name: 'Copy [hidden]', text: 'Copy [hidden]', row: 'Of [hidden]', around: [['Link', 'Copy [hidden]']], href: 'https://a.example/?q=[hidden]', action: null,
  } });
  page.secrets = null;
  assert.deepEqual(await named(), { ok: {} }, 'it cannot be found out');
  assert.deepEqual(await ask('named', { tab: 7, aim: ok.token + 1 }), { error: 'changed' });
});

test('the row has to stay the same only once the user was asked about it', async () => {
  await open();
  page.facts.row = 'Report 45 %';
  const aimed = async () => (await aim()).ok;
  const press = token => ask('press', { tab: 7, aim: token, count: 1 });
  const first = await aimed();
  assert.equal(first.row, 'Report 45 %');
  page.facts.row = 'Report 46 %';
  assert.deepEqual(await press(first.token), { ok: { sure: true } }, 'nobody was asked');
  const { token } = await aimed();
  await ask('named', { tab: 7, aim: token });
  page.facts.row = 'Letter';
  assert.deepEqual(await press(token), { error: 'changed' });
});

test('a key that the page sends elsewhere is not told as typed', async () => {
  await open();
  const { ok } = await aim({ focus: true });
  const evaluate = answers['Runtime.evaluate'];
  answers['Runtime.evaluate'] = params => {
    const [, isThere, number] = /\.(isThere)\((\d+)/.exec(params.expression) ?? [];
    // It has arrived, and then the page has moved the keyboard. That is told a little later.
    const payload = JSON.stringify({ number: Number(number), isRight: false });
    if (isThere) happens(7, 'Runtime.bindingCalled', { name: 'cursoriousArrived', executionContextId: 9, payload });
    return evaluate(params);
  };
  assert.deepEqual(await ask('key', { tab: 7, aim: ok.token, key: 'a' }), { ok: { sure: false } });
});

test('a page that is being left gets no input until it is clear where it goes', async () => {
  await open();
  const { ok } = await aim();
  const press = () => ask('press', { tab: 7, aim: ok.token, count: 1 }, 5000);
  page.left = 700;
  page.asked = name => name === 'find' && (page.left = 5000);
  const from = Date.now();
  const pressed = press();
  await until('it is opened again', () => gates().at(-1)?.[0] === 'open');
  assert.deepEqual(inputs(), []);
  page.left = 1000;
  assert.deepEqual(await pressed, { ok: { sure: true } });
  assert.ok(Date.now() - from >= 300);
  // One that is left again and again.
  calls.length = 0;
  page.left = 950;
  assert.deepEqual(await press(), { error: 'changed' });
  assert.deepEqual(inputs(), []);
  // One that is left while it is looked at, at once or because that takes long.
  for (const ms of [0, 200]) {
    Object.assign(page, { left: 1e6, stays: ms > 0 });
    const evaluate = answers['Runtime.callFunctionOn'];
    answers['Runtime.callFunctionOn'] = async params => {
      if (ms && /^function askGuard/.test(params.functionDeclaration)) {
        await new Promise(done => setTimeout(done, ms));
        page.stays = false;
      }
      return evaluate(params);
    };
    assert.deepEqual(await press(), { error: 'changed' }, `${ms} ms`);
    assert.deepEqual(inputs(), []);
    answers['Runtime.callFunctionOn'] = evaluate;
  }
});

test('the next page does not count as the one that was shut', async () => {
  await open();
  const { ok } = await aim();
  const evaluate = answers['Runtime.evaluate'];
  const call = answers['Runtime.callFunctionOn'];
  let world = 9;
  answers['Runtime.evaluate'] = params => {
    if (params.contextId !== undefined && params.contextId !== world) throw new Error('Cannot find context with specified id');
    return evaluate(params);
  };
  answers['Page.createIsolatedWorld'] = () => ({ executionContextId: world });
  answers['Runtime.callFunctionOn'] = async params => {
    if (/^function askGuard/.test(params.functionDeclaration)) {
      // It comes back while this takes its time, and has shut itself too.
      await new Promise(done => setTimeout(done, 200));
      world = 10;
    }
    return call(params);
  };
  assert.deepEqual(await ask('press', { tab: 7, aim: ok.token, count: 1 }), { error: 'changed' });
  assert.deepEqual(inputs(), []);
});

/** The page answers, and this frame as `work` says. */
const sessionAnswers = work => {
  for (const method of ['Page.getFrameTree', 'Page.createIsolatedWorld', 'Runtime.evaluate', 'Page.addScriptToEvaluateOnNewDocument']) {
    const answer = answers[method];
    answers[method] = (params, tab, session) => (session === 's' ? work(method, () => answer?.(params, tab, session)) : answer?.(params, tab, session)) ?? {};
  }
};

test('a busy frame is waited for, and named if it takes too long', async () => {
  await open();
  const url = 'https://busy.example/x?secret';
  happens(7, 'Target.attachedToTarget', { sessionId: 's', targetInfo: { type: 'iframe', targetId: 's', url } });
  await until('it is prepared', isRunning('s'));
  const { ok } = await aim();
  const press = () => ask('press', { tab: 7, aim: ok.token, count: 1 }, 5000);
  let until0 = Infinity;
  const isBusy = async (method, answer) => {
    while (Date.now() < until0) await new Promise(done => setTimeout(done, 10));
    return method === 'Page.getFrameTree'
      ? { frameTree: { frame: { id: 's', url, securityOrigin: 'https://busy.example', loaderId: 'S' } } }
      : answer();
  };
  sessionAnswers(isBusy);
  let from = Date.now();
  const { error } = await press();
  assert.match(error, /from https:\/\/busy\.example does not answer, so nothing was sent/);
  const time = Date.now() - from;
  assert.ok(time >= 2900 && time < 4000, `${time}`);
  assert.deepEqual(inputs(), []);
  // Nobody was kept from pressing anything there meanwhile.
  assert.deepEqual(gates().filter(([what]) => what === 'shut'), []);
  from = Date.now();
  until0 = from + 1500;
  assert.deepEqual(await press(), { ok: { sure: true } });
  assert.ok(Date.now() - from >= 1500);
  assert.ok(gates().some(([what, session]) => what === 'shut' && session === 's'));
});

test('frames inside of one that answers slowly are shut too', async () => {
  await open();
  frame('s');
  await until('it is prepared', isRunning('s'));
  const { ok } = await aim();
  const of = id => ({ frame: { id, url: SITE, securityOrigin: SITE, loaderId: id } });
  sessionAnswers(async (method, answer) => {
    await new Promise(done => setTimeout(done, 400));
    return method === 'Page.getFrameTree' ? { frameTree: { ...of('s'), childFrames: [of('inner')] } } : answer();
  });
  assert.deepEqual(await ask('press', { tab: 7, aim: ok.token, count: 1 }, 5000), { ok: { sure: true } });
  const before = gates().slice(0, gates().findIndex(([what]) => what === 'press'));
  assert.equal(before.filter(([what, session]) => what === 'shut' && session === 's').length, 2);
});

test('a frame that has crashed is left out, and keeps nobody waiting', async () => {
  await open();
  frame('s');
  await until('it is prepared', isRunning('s'));
  const { ok } = await aim();
  sessionAnswers(() => new Promise(() => {}));
  const from = Date.now();
  // While something waits for it, and before.
  const pressed = ask('press', { tab: 7, aim: ok.token, count: 1 });
  await new Promise(done => setTimeout(done, 20));
  happens(7, 'Inspector.targetCrashed', {}, 's');
  assert.deepEqual(await pressed, { ok: { sure: true } });
  assert.deepEqual(await ask('press', { tab: 7, aim: ok.token, count: 1 }), { ok: { sure: true } });
  await ask('idle', { tab: 7 });
  assert.deepEqual(await ask('attach', { tab: 7 }), { ok: {} });
  assert.ok(Date.now() - from < 1500, `${Date.now() - from}`);
  // It is loaded again, and has missed the last attach.
  calls.length = 0;
  happens(7, 'Inspector.targetReloadedAfterCrash', {}, 's');
  await until('it is watched again', () => calls.some(c => c.session === 's' && c.method === 'Fetch.enable'));
});

test('a page that comes back without a request gets its guard and its gate', async () => {
  await open();
  const { ok } = await aim();
  const back = () => happens(7, 'Page.frameNavigated', { frame: { id: 'main 7', url: `${SITE}/old` }, type: 'BackForwardCacheRestore' });
  const said = part => calls.some(c => c.method === 'Runtime.evaluate' && c.params.expression.includes(part));
  calls.length = 0;
  back();
  await until('both are there', () => said('function guard(') && said('function gate('));
  const order = ['gate', 'guard'].map(name => calls.findIndex(c => c.method === 'Runtime.evaluate' && c.params.expression.includes(`function ${name}(`)));
  assert.ok(order[0] < order[1], 'the guard keeps things from whoever listens later');
  // While an input is on its way the gate is shut at once.
  const answer = answers['Input.dispatchMouseEvent'];
  let shuts;
  answers['Input.dispatchMouseEvent'] = async params => {
    if (params.type === 'mousePressed') {
      const count = () => gates().filter(([what]) => what === 'shut').length;
      shuts = count();
      back();
      await until('it is shut', () => count() > shuts);
    }
    return answer(params);
  };
  await ask('press', { tab: 7, aim: ok.token, count: 1 });
  assert.ok(shuts);
});

test('a frame on top that lets presses through is not in the way', async () => {
  await open();
  frame('s');
  await until('it is prepared', isRunning('s'));
  const answer = answers['Page.getFrameTree'];
  answers['Page.getFrameTree'] = (params, tab, session) => {
    if (session) return { frameTree: { frame: { id: 's', url: 'https://ad.example/', securityOrigin: 'https://ad.example', loaderId: 'S', parentId: 'main 7' } } };
    return answer(params, tab, session);
  };
  const evaluate = answers['Runtime.callFunctionOn'];
  answers['Runtime.callFunctionOn'] = params => (/^function isShown/.test(params.functionDeclaration) ? { result: { value: true } } : evaluate(params));
  answers['DOM.getFrameOwner'] = () => ({ backendNodeId: 99 });
  answers['DOM.getBoxModel'] = () => ({ model: { content: [0, 0, 500, 0, 500, 500, 0, 500], border: [0, 0, 500, 0, 500, 500, 0, 500], width: 500, height: 500 } });
  answers['Page.getLayoutMetrics'] = () => ({ cssLayoutViewport: { pageX: 0, pageY: 1000 } });
  answers['DOM.getNodeForLocation'] = ({ x, y }) => ({ backendNodeId: x === 50 && y === 1040 ? 99 : 1, frameId: 'main 7' });
  assert.ok((await aim()).ok.token);
  // Below the button it is still asked for.
  answers['DOM.getNodeForLocation'] = () => ({ backendNodeId: 5, frameId: 'main 7' });
  assert.deepEqual((await aim()).ok, { page: SITE, site: SITE, under: 'https://ad.example' });
  // Where that cannot be told as well.
  answers['DOM.getNodeForLocation'] = () => {
    throw new Error('No node found at given location');
  };
  assert.equal((await aim()).ok.under, 'https://ad.example');
});

test('a field is filled in parts, each after a look at the keyboard', async () => {
  await open();
  Object.assign(page.facts, { isInput: true, editable: true });
  const set = async text => ask('set', { tab: 7, aim: (await aim({ ...REF, fill: true })).ok.token, text });
  const text = `${'x'.repeat(199)}😀${'y'.repeat(250)}`;
  assert.deepEqual(await set(text), { ok: { value: text } });
  assert.deepEqual(inputs().map(p => p.text.length), [199, 200, 52]);
  // The same words, and what the page has made of them.
  const becomes = async (value, secrets = []) => {
    Object.assign(page, { value: '', secrets, asked: name => name === 'valueOf' && (page.value = value) });
    const { ok } = await set('Ada');
    page.asked = null;
    return ok.value;
  };
  assert.equal(await becomes(' Ada\u00a0'), 'Ada');
  assert.equal(await becomes('ADA'), 'ADA');
  assert.equal(await becomes('hunter22secret', ['hunter22secret']), '[hidden]');
  assert.equal(await becomes('hunter22secret', null), null);
  page.value = '';
  const answer = answers['Input.insertText'];
  answers['Input.insertText'] = params => {
    answer(params);
    page.hit = 6;
  };
  assert.match((await set(text)).error, /only a part/);
  assert.equal(page.value.length, 199);
  begin();
  Object.assign(page.facts, { isInput: true, editable: true });
  page.value = 'old';
  calls.length = 0;
  await set('');
  assert.deepEqual(inputs().map(p => [p.type, p.key]), [['rawKeyDown', 'Backspace'], ['keyUp', 'Backspace']]);
});

test('an option is chosen, not typed', async () => {
  await open();
  Object.assign(page, { option: 'Peru' });
  page.facts.takes = 'option';
  const set = async text => ask('set', { tab: 7, aim: (await aim({ ...REF, fill: true })).ok.token, text });
  assert.deepEqual(await set('Peru'), { ok: { value: 'Peru' } });
  const { error } = await set('Secret words');
  assert.match(error, /option/);
  assert.ok(!error.includes('Secret words'));
  assert.deepEqual(inputs(), []);
});

test('keys do what they do on a Mac', async () => {
  const of = combo => {
    const { key, code, windowsVirtualKeyCode, modifiers, text, commands } = keyOf(combo);
    return [key, code, windowsVirtualKeyCode, modifiers, text, commands?.[0]];
  };
  assert.deepEqual(of('return'), ['Enter', 'Enter', 13, 0, '\r', undefined]);
  assert.deepEqual(of('cmd+a'), ['a', 'KeyA', 65, 4, undefined, 'selectAll']);
  assert.deepEqual(of('Cmd+Shift+Z'), ['Z', 'KeyZ', 90, 12, undefined, 'redo']);
  assert.deepEqual(of('shift+left'), ['ArrowLeft', 'ArrowLeft', 37, 8, undefined, 'moveLeftAndModifySelection']);
  assert.deepEqual(of('alt+shift+right'), ['ArrowRight', 'ArrowRight', 39, 9, undefined, 'moveWordRightAndModifySelection']);
  assert.deepEqual(of('space'), [' ', 'Space', 32, 0, ' ', undefined]);
  assert.deepEqual(of('5'), ['5', 'Digit5', 53, 0, '5', undefined]);
  assert.deepEqual(of('tab'), ['Tab', 'Tab', 9, 0, undefined, undefined]);
  assert.throws(() => keyOf('hyper'), /Unknown key/);
  await open();
  const { ok } = await aim({ focus: true });
  assert.deepEqual(await ask('key', { tab: 7, aim: ok.token, key: 'return' }), { ok: { sure: true } });
  assert.deepEqual(inputs().map(p => [p.type, p.key]), [['keyDown', 'Enter'], ['keyUp', 'Enter']]);
  page.name = 'Sil';
  assert.deepEqual(await ask('key', { tab: 7, aim: ok.token, key: 'return' }), { error: 'changed' });
  assert.equal(inputs().length, 2);
});

test('a stop while it is looked at sends nothing', async () => {
  await open();
  const { ok } = await aim();
  calls.length = 0;
  let stop;
  page.asked = name => name === 'askGuard' && (stop = ask('stop', { stop: 1 }));
  assert.deepEqual(await ask('press', { tab: 7, aim: ok.token, count: 1 }), { error: 'stopped' });
  await stop;
  page.asked = null;
  assert.deepEqual(inputs(), []);
});

for (const [end, fields, says] of [['stop', { stop: 1 }, { error: 'stopped' }], ['idle', { tab: 7 }, { ok: { sure: false } }]]) {
  test(`${end} lets go at once of a button and a key that are down, and completes neither`, async () => {
    await open();
    let { ok } = await aim();
    // The page is busy with the press, so there is no answer yet.
    let goOn = holdPress();
    const pressing = ask('press', { tab: 7, aim: ok.token, count: 2 });
    await until('the press', () => inputs().length);
    const ending = ask(end, fields);
    await until('the release', () => inputs().length > 1);
    goOn();
    assert.deepEqual(await pressing, says);
    assert.ok((await ending).ok);
    assert.deepEqual(inputs().map(p => [p.type, p.x, p.y]), [['mousePressed', 50, 40], ['mouseReleased', -30000, -30000]]);

    await open();
    ({ ok } = await aim({ focus: true }));
    goOn = hold('Input.dispatchKeyEvent');
    const typing = ask('key', { tab: 7, aim: ok.token, key: 'space' });
    await until('the key', () => inputs().length);
    const over = ask(end, fields);
    await until('the key goes up', () => inputs().length > 1);
    goOn();
    assert.deepEqual(await typing, says);
    assert.ok((await over).ok);
    assert.deepEqual(inputs().map(p => [p.type, p.key, p.modifiers]), [['keyDown', ' ', 0], ['keyUp', ' ', 15]]);
  });
}

test('scroll turns lines into pixels', async () => {
  await open();
  await ask('scroll', { tab: 7, x: 5, y: 6, lines: 3 });
  assert.deepEqual(inputs(), [{ type: 'mouseWheel', x: 5, y: 6, deltaX: 0, deltaY: 120 }]);
  assert.ok((await ask('scroll', { tab: 7, x: 5, y: 6 })).error);
  assert.equal(inputs().length, 1);
});
