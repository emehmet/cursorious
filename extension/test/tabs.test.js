import assert from 'node:assert/strict';
import { test } from 'node:test';
import {
  USER, answers, ask, attached, calls, closePort, eventsSent, happens, hold, methods, openers, sent, settle, show, start, until,
} from './fake.js';

const count = (tab, method) => methods(tab).filter(m => m === method).length;
const opens = (type, tab = 7) =>
  happens(tab, 'Page.javascriptDialogOpening', { type, message: `${type}?` });
const pauses = (requestId, frameId = 'main 7', sessionId) =>
  happens(7, 'Fetch.requestPaused', { requestId, frameId, request: { url: 'https://b.example/' } }, sessionId);
const says = (what, name = 'cursoriousAsk', sessionId, executionContextId = 1) =>
  happens(7, 'Runtime.bindingCalled', {
    name, executionContextId, payload: typeof what === 'string' ? what : JSON.stringify(what),
  }, sessionId);
/** A frame of the page's own process, with a document in it. */
const hasFrame = (frameId, id) =>
  happens(7, 'Runtime.executionContextCreated', {
    context: { id, uniqueId: `c${id}`, auxData: { isDefault: true, frameId } },
  });
const passed = () => calls.filter(c => c.method === 'Fetch.continueRequest').map(c => c.params.requestId);
const held = async n => {
  await until(`${n} held`, () => eventsSent('held').length === n);
  return eventsSent('held').at(-1);
};
const answered = () =>
  calls.filter(c => c.method === 'Page.handleJavaScriptDialog').map(c => c.params.accept);

test('attach twice attaches once', async () => {
  await start();
  assert.deepEqual(await ask('attach', { tab: 7 }), { ok: {} });
  assert.deepEqual(await ask('attach', { tab: 7 }), { ok: {} });
  assert.equal(count(7, 'attach'), 1);
  assert.equal(count(7, 'Fetch.enable'), 1);
});

test('two attaches side by side attach once', async () => {
  await start();
  const both = await Promise.all([ask('attach', { tab: 7 }), ask('attach', { tab: 7 })]);
  assert.deepEqual(both, [{ ok: {} }, { ok: {} }]);
  assert.equal(count(7, 'attach'), 1);
});

test('a tab is held before anything can be loaded in it', async () => {
  await start();
  await ask('attach', { tab: 7 });
  const order = [
    'attach', 'Emulation.setFocusEmulationEnabled', 'Page.enable', 'Runtime.enable', 'Runtime.addBinding',
    'Page.addScriptToEvaluateOnNewDocument', 'Runtime.evaluate', 'Network.enable',
    'Network.setBypassServiceWorker', 'Fetch.enable', 'Target.setAutoAttach',
  ].map(method => methods(7).indexOf(method));
  assert.ok(!order.includes(-1));
  assert.deepEqual(order, order.toSorted((a, b) => a - b));
  const fetch = calls.find(c => c.method === 'Fetch.enable');
  assert.deepEqual(fetch.params, { patterns: [{ resourceType: 'Document' }] });
});

test('attach after idle only switches on again, in every session', async () => {
  await start();
  await ask('attach', { tab: 7 });
  happens(7, 'Target.attachedToTarget', { sessionId: 's', targetInfo: { type: 'iframe', targetId: 'f' } });
  await until('the frame is prepared', () => calls.some(c => c.session === 's' && c.method === 'Target.setAutoAttach'));
  await ask('idle', { tab: 7 });
  calls.length = 0;
  await ask('attach', { tab: 7 });
  assert.equal(count(7, 'attach'), 0);
  for (const session of [undefined, 's']) {
    const mine = calls.filter(c => c.session === session);
    const focus = mine.find(c => c.method === 'Emulation.setFocusEmulationEnabled');
    assert.deepEqual(focus.params, { enabled: true });
    assert.ok(mine.some(c => c.method === 'Fetch.enable'));
    assert.ok(mine.some(c => c.method === 'Runtime.evaluate' && /until = .*3000/.test(c.params.expression)));
  }
});

test('an idle that overtakes attach leaves nothing switched on', async () => {
  await start();
  await ask('attach', { tab: 7 });
  await ask('idle', { tab: 7 });
  const go = hold('Fetch.enable');
  const attach = ask('attach', { tab: 7 });
  await until('it switches on', () => count(7, 'Fetch.enable') === 2);
  await ask('idle', { tab: 7 });
  go();
  assert.ok((await attach).error);
  assert.equal(attached.size, 0);
});

test('a failed attach leaves nothing behind', async () => {
  await start();
  answers['Page.enable'] = () => Promise.reject(new Error('{"message":"Not allowed"}'));
  assert.deepEqual(await ask('attach', { tab: 7 }), { error: 'Not allowed' });
  assert.equal(attached.size, 0);
  assert.match((await ask('press', { tab: 7, x: 1, y: 1, count: 1 })).error, /not attached/);
});

test('release cancels an open dialog first', async () => {
  await start();
  await ask('attach', { tab: 7 });
  opens('confirm');
  calls.length = 0;
  await ask('release', { tab: 7 });
  assert.equal(calls[0].method, 'Page.handleJavaScriptDialog');
  assert.deepEqual(calls[0].params, { accept: false });
  assert.equal(calls.at(-1).method, 'detach');
  assert.equal(attached.size, 0);
});

test('release leaves the user a dialog that came after idle', async () => {
  await start();
  await ask('attach', { tab: 7 });
  await ask('idle', { tab: 7 });
  show(7);
  opens('confirm');
  await ask('release', { tab: 7 });
  assert.deepEqual(answered(), []);
  assert.deepEqual(eventsSent('dialog'), []);
  assert.equal(attached.size, 0);
});

test('a dialog between two calls is answered and told with the next command', async () => {
  await start();
  await ask('attach', { tab: 7 });
  await ask('idle', { tab: 7 });
  for (const kind of ['confirm', 'prompt', 'alert']) {
    opens(kind);
    happens(7, 'Page.javascriptDialogClosed', {});
  }
  await settle();
  assert.deepEqual(answered(), [false, false, true]);
  assert.deepEqual(eventsSent('dialog'), []);
  await ask('attach', { tab: 7 });
  const told = eventsSent('dialog');
  assert.deepEqual(told.map(d => [d.kind, d.text, d.answered]), [
    ['confirm', 'confirm?', true], ['prompt', 'prompt?', true], ['alert', 'alert?', true],
  ]);
  const answer = sent.findIndex(m => m.id && sent.indexOf(m) > sent.indexOf(told[2]));
  assert.equal(answer, sent.length - 1);
  // Once is enough.
  await ask('idle', { tab: 7 });
  assert.equal(eventsSent('dialog').length, 3);
});

test('between two calls the user answers in the tab they look at', async () => {
  await start();
  await ask('attach', { tab: 7 });
  await ask('idle', { tab: 7 });
  show(7);
  opens('confirm');
  await settle();
  assert.deepEqual(answered(), []);
  await ask('attach', { tab: 7 });
  const [dialog] = eventsSent('dialog');
  assert.equal(dialog.answered, false);
  await ask('dialog', { tab: 7, dialog: dialog.dialog, accept: true });
  assert.deepEqual(answered(), [true]);
});

test('leaving a page between two calls is left to the user', async () => {
  await start();
  await ask('attach', { tab: 7 });
  await ask('idle', { tab: 7 });
  opens('beforeunload');
  await settle();
  assert.deepEqual(answered(), []);
});

test('idle does not leave the page waiting for an open dialog', async () => {
  await start();
  await ask('attach', { tab: 7 });
  opens('confirm');
  await ask('idle', { tab: 7 });
  assert.deepEqual(answered(), [false]);
});

test('the number of an earlier dialog does nothing', async () => {
  await start();
  await ask('attach', { tab: 7 });
  opens('confirm');
  happens(7, 'Page.javascriptDialogClosed', {});
  opens('confirm');
  const [first, second] = eventsSent('dialog');
  assert.notEqual(first.dialog, second.dialog);
  assert.deepEqual(await ask('dialog', { tab: 7, dialog: first.dialog, accept: true }), { ok: {} });
  assert.deepEqual(answered(), []);
  await ask('dialog', { tab: 7, dialog: second.dialog, accept: true });
  await ask('dialog', { tab: 7, dialog: second.dialog, accept: true });
  assert.deepEqual(answered(), [true]);
});

test('undecided requests fail before the end', async () => {
  for (const end of ['release', 'idle', 'stop']) {
    await start();
    await ask('attach', { tab: 7 });
    pauses('a');
    pauses('b');
    await held(2);
    calls.length = 0;
    const slow = hold('Fetch.failRequest');
    const done = ask(end, { tab: 7, stop: 1 });
    await settle();
    assert.equal(count(7, 'Fetch.disable'), 0, end);
    slow();
    await done;
    const failed = calls.filter(c => c.method === 'Fetch.failRequest').map(c => c.params);
    assert.deepEqual(failed, [
      { requestId: 'a', errorReason: 'Aborted' }, { requestId: 'b', errorReason: 'Aborted' },
    ], end);
    assert.equal(count(7, 'Fetch.disable'), 1, end);
    // Decided is decided.
    calls.length = 0;
    await ask('held', { hold: eventsSent('held')[0].hold, allow: true, stop: 1 });
    assert.deepEqual(calls, []);
  }
});

test('when the port closes everything is let go within a second', async () => {
  await start();
  await ask('attach', { tab: 7 });
  await ask('attach', { tab: 8 });
  pauses('a');
  await held(1);
  opens('confirm', 8);
  // Not even a page that does not answer can delay it.
  for (const method of ['Fetch.failRequest', 'Page.handleJavaScriptDialog', 'Runtime.evaluate']) hold(method);
  calls.length = 0;
  const started = Date.now();
  closePort();
  await until('both tabs are let go', () => attached.size === 0);
  assert.ok(Date.now() - started < 1000);
  assert.deepEqual(answered(), [false]);
  assert.ok(methods(7).indexOf('Fetch.failRequest') < methods(7).indexOf('Fetch.disable'));
});

test('only the page itself is held', async () => {
  await start();
  await ask('attach', { tab: 7 });
  pauses('frame', 'other frame');
  pauses('target', 'main 7', 's');
  await settle();
  assert.deepEqual(passed(), ['frame', 'target']);
  pauses('page');
  assert.deepEqual(await held(1), {
    event: 'held', hold: eventsSent('held')[0].hold, tab: 7, url: 'https://b.example/', unsaved: false,
  });
  await ask('idle', { tab: 7 });
  calls.length = 0;
  pauses('late');
  await settle();
  assert.equal(calls[0].method, 'Fetch.continueRequest');
});

test('unsaved text is told with the request, once', async () => {
  await start();
  await ask('attach', { tab: 7 });
  // What the guard says may overtake the request or come right after it.
  answers['Runtime.evaluate'] = () => says({ what: 'unload' });
  pauses('a');
  assert.equal((await held(1)).unsaved, true);
  delete answers['Runtime.evaluate'];
  pauses('redirect');
  assert.equal((await held(2)).unsaved, false);
});

test('a frame is held only when its guard has just spoken', async () => {
  await start();
  await ask('attach', { tab: 7 });
  hasFrame('draft', 2);
  hasFrame('inner', 3);
  hasFrame('other', 4);
  const child = (id, parentId, childFrames) => ({ frame: { id, parentId, url: 'https://a.example/' }, childFrames });
  answers['Page.getFrameTree'] = () => ({
    frameTree: child('main 7', undefined, [child('draft', 'main 7', [child('inner', 'draft')]), child('other', 'main 7')]),
  });
  // Its own text, then that of a frame inside it. Another frame loads meanwhile.
  for (const [n, context] of [[1, 2], [2, 3]]) {
    says({ what: 'unload' }, undefined, undefined, context);
    pauses(`other ${n}`, 'other');
    await until('it goes on', () => passed().includes(`other ${n}`));
    pauses(`draft ${n}`, 'draft');
    assert.equal((await held(n)).unsaved, true);
  }
  pauses('redirect', 'draft');
  await until('once is enough', () => passed().includes('redirect'));
  assert.equal(eventsSent('held').length, 2);
  await ask('held', { hold: eventsSent('held')[0].hold, allow: false });
  assert.deepEqual(calls.at(-1).params, { requestId: 'draft 1', errorReason: 'Aborted' });
});

test('a report that comes after the request of the frame still counts', async () => {
  await start();
  await ask('attach', { tab: 7 });
  hasFrame('draft', 2);
  answers['Runtime.evaluate'] = () => says({ what: 'unload' }, undefined, undefined, 2);
  pauses('a', 'draft');
  assert.equal((await held(1)).unsaved, true);
});

test('a frame of another site waits for its guard, but never for ever', async () => {
  for (const isBroken of [false, true]) {
    await start();
    await ask('attach', { tab: 7 });
    assert.equal(calls.find(c => c.method === 'Target.setAutoAttach').params.waitForDebuggerOnStart, true);
    if (isBroken) answers['Page.enable'] = (_, tab, session) => session && Promise.reject(new Error('gone'));
    happens(7, 'Target.attachedToTarget', { sessionId: 's', targetInfo: { type: 'iframe', targetId: 'f' } });
    happens(7, 'Target.attachedToTarget', { sessionId: 'w', targetInfo: { type: 'worker', targetId: 'w' } });
    const mine = session => calls.filter(c => c.session === session).map(c => c.method);
    await until('it runs', () => mine('s').includes('Runtime.runIfWaitingForDebugger'));
    assert.equal(mine('s').at(-1), 'Runtime.runIfWaitingForDebugger');
    assert.equal(mine('s').includes('Fetch.enable'), !isBroken);
    assert.deepEqual(mine('w'), ['Runtime.runIfWaitingForDebugger']);
  }
});

test('a window without an address is told', async () => {
  await start();
  await ask('attach', { tab: 7 });
  await ask('press', { tab: 7, x: 1, y: 1, count: 1 });
  says({ what: 'popup', url: 'about:blank', sized: true });
  assert.deepEqual(eventsSent('popup'), [
    { event: 'popup', tab: 7, url: 'about:blank', sized: true, post: false },
  ]);
});

test('go loads nothing when an older page would ask', async () => {
  await start();
  await ask('attach', { tab: 7 });
  const asks = value => p => (/wouldAsk/.test(p.expression) ? { result: { value } } : {});
  answers['Runtime.evaluate'] = asks(true);
  assert.deepEqual(await ask('go', { tab: 7, url: 'https://b.example/' }), { error: 'unsaved' });
  assert.equal(count(7, 'Page.navigate'), 0);
  answers['Runtime.evaluate'] = asks(false);
  for (const url of ['file:///etc/hosts', 'javascript:1', 'about:blank', 'nonsense', undefined]) {
    assert.match((await ask('go', { tab: 7, url })).error, /http/);
  }
  assert.equal(count(7, 'Page.navigate'), 0);
  answers['Page.navigate'] = () => ({ errorText: 'net::ERR_ABORTED' });
  assert.deepEqual(await ask('go', { tab: 7, url: 'https://b.example/' }), { error: 'net::ERR_ABORTED' });
});

test('a pop-up counts once and only soon after a press', async t => {
  await start();
  await ask('attach', { tab: 7 });
  const popup = { what: 'popup', url: 'https://b.example/', sized: false, post: false };
  says(popup);
  assert.deepEqual(eventsSent('popup'), []);
  await ask('press', { tab: 7, x: 1, y: 1, count: 1 });
  says(popup);
  says(popup);
  const { what, ...told } = popup;
  assert.deepEqual(eventsSent('popup'), [{ event: 'popup', tab: 7, ...told }]);
  await ask('press', { tab: 7, x: 1, y: 1, count: 1 });
  const now = Date.now();
  t.mock.method(Date, 'now', () => now + 3100);
  says(popup);
  assert.equal(eventsSent('popup').length, 1);
});

test('the time of a dialog does not count after a press', async t => {
  await start();
  await ask('attach', { tab: 7 });
  await ask('press', { tab: 7, x: 1, y: 1, count: 1 });
  opens('confirm');
  const now = Date.now();
  t.mock.method(Date, 'now', () => now + 20_000);
  calls.length = 0;
  happens(7, 'Page.javascriptDialogClosed', {});
  // Frames that did not open it have missed their time meanwhile.
  assert.match(calls[0].params.expression, /until = Date/);
  says({ what: 'popup', url: 'https://b.example/' });
  assert.equal(eventsSent('popup').length, 1);
});

test('what the page says is only data', async () => {
  await start();
  await ask('attach', { tab: 7 });
  await ask('press', { tab: 7, x: 1, y: 1, count: 1 });
  const popup = { what: 'popup', url: 'https://b.example/' };
  for (const bad of [
    '', 'null', '5', '{', '[]', { what: 'press' }, { what: 'popup' }, { ...popup, url: 5 },
    { ...popup, url: 'javascript:alert(1)' }, { ...popup, url: 'file:///etc/hosts' },
    { ...popup, url: 'about:blank#x' }, { ...popup, url: 'about:srcdoc' }, { ...popup, url: ' about:blank' },
    { ...popup, url: `https://b.example/${'x'.repeat(70000)}` },
  ]) says(bad);
  says(popup, 'otherBinding');
  happens(9, 'Runtime.bindingCalled', { name: 'cursoriousAsk', payload: JSON.stringify(popup) });
  assert.deepEqual(eventsSent('popup'), []);
  says({ ...popup, sized: 'yes', post: 1, more: 'x' });
  assert.deepEqual(eventsSent('popup'), [
    { event: 'popup', tab: 7, url: 'https://b.example/', sized: false, post: false },
  ]);
});

test('a tab that is let go by Chrome is told', async () => {
  await start();
  await ask('attach', { tab: 7 });
  attached.delete(7);
  chrome.debugger.onDetach.fire({ tabId: 7 }, 'canceled_by_user');
  assert.deepEqual(eventsSent('detached'), [{ event: 'detached', tab: 7, reason: 'canceled_by_user' }]);
  assert.match((await ask('press', { tab: 7, x: 1, y: 1, count: 1 })).error, /not attached/);
});

test('which tab is shown is always told', async () => {
  await start();
  sent.length = 0;
  openers[9] = 7;
  show(9);
  chrome.windows.onFocusChanged.fire(-1);
  chrome.windows.onFocusChanged.fire(10);
  chrome.tabs.onActivated.fire({ tabId: 30, windowId: 11 });
  await settle();
  assert.deepEqual(eventsSent('visible').map(({ event, ...rest }) => rest), [
    { tab: 9, before: USER, focused: true, opener: 7 },
    { tab: 9, before: null, focused: false, opener: 7 },
    { tab: 9, before: null, focused: true, opener: 7 },
    { tab: 30, before: null, focused: false, opener: null },
  ]);
  chrome.windows.onRemoved.fire(11);
});

test('open keeps to one group with the name of the agent', async () => {
  await start();
  const first = (await ask('open', { group: 'Claude' })).ok.tab;
  const second = (await ask('open', { group: 'Claude' })).ok.tab;
  const made = calls.filter(c => c.method === 'tabs.create').map(c => c.params);
  assert.deepEqual(made, Array(2).fill({ windowId: 10, url: 'about:blank', active: false }));
  const [one, two] = calls.filter(c => c.method === 'tabs.group').map(c => c.params);
  assert.deepEqual(one, { tabIds: [first], createProperties: { windowId: 10 } });
  const { id, title } = calls.find(c => c.method === 'tabGroups.update').params;
  assert.equal(title, 'Claude');
  assert.deepEqual(two, { tabIds: [second], groupId: id });
  // Another agent has its own.
  await ask('open', { group: 'Codex' });
  assert.ok(calls.findLast(c => c.method === 'tabs.group').params.createProperties);
});

test('the list has what the application needs', async () => {
  await start();
  assert.deepEqual(await ask('tabs'), {
    ok: [{ tab: USER, window: 10, url: 'https://user.example/', title: 'User', active: true }],
  });
});

test('press and scroll send whole numbers of clicks at a real point', async () => {
  await start();
  await ask('attach', { tab: 7 });
  await ask('press', { tab: 7, x: 5, y: 6, count: 2 });
  const input = () => calls.filter(c => c.method === 'Input.dispatchMouseEvent').map(c => c.params);
  assert.deepEqual(input().map(p => [p.type, p.x, p.y, p.clickCount]), [
    ['mousePressed', 5, 6, 1], ['mouseReleased', 5, 6, 1], ['mousePressed', 5, 6, 2], ['mouseReleased', 5, 6, 2],
  ]);
  calls.length = 0;
  await ask('scroll', { tab: 7, x: 5, y: 6, lines: 3 });
  assert.deepEqual(input(), [{ type: 'mouseWheel', x: 5, y: 6, deltaX: 0, deltaY: 120 }]);
  calls.length = 0;
  for (const bad of [{ x: null }, { y: 'a' }, { count: 0 }, { count: 9 }, { count: 1.5 }]) {
    assert.ok((await ask('press', { tab: 7, x: 5, y: 6, count: 1, ...bad })).error);
  }
  assert.ok((await ask('scroll', { tab: 7, x: 5, y: 6 })).error);
  assert.deepEqual(input(), []);
});
