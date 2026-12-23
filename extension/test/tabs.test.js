import assert from 'node:assert/strict';
import { test } from 'node:test';
import {
  USER, answers, ask, attached, calls, closePort, eventsSent, happens, hold, methods, openers, sent, settle, show, start, until,
} from './fake.js';

const count = (tab, method) => methods(tab).filter(m => m === method).length;
const opens = (type, tab = 7) =>
  happens(tab, 'Page.javascriptDialogOpening', { type, message: `${type}?` });
const pauses = (requestId, frameId = 'main 7', sessionId, more) =>
  happens(7, 'Fetch.requestPaused', { requestId, frameId, request: { url: 'https://b.example/' }, ...more }, sessionId);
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
const failed = () => calls.filter(c => c.method === 'Fetch.failRequest').map(c => c.params.requestId);
const waits = ms => new Promise(done => setTimeout(done, ms));
/** What a tab was told last: `gone`, or whether page loads are held. */
const now = tab => {
  if (!attached.has(tab)) return 'gone';
  return calls.findLast(c => c.tab === tab && /^Fetch\.(en|dis)able$/.test(c.method)).method === 'Fetch.enable' ? 'on' : 'idle';
};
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

test('with a frame the frames inside it go', async () => {
  await start();
  await ask('attach', { tab: 7 });
  for (const [sessionId, around] of [['s', undefined], ['inside', 's'], ['t', undefined]]) {
    happens(7, 'Target.attachedToTarget', { sessionId, targetInfo: { type: 'iframe', targetId: sessionId } }, around);
    await until('it is prepared', () => calls.some(c => c.session === sessionId && c.method === 'Target.setAutoAttach'));
  }
  // Chrome does not say so for those inside.
  happens(7, 'Target.detachedFromTarget', { sessionId: 's' });
  calls.length = 0;
  await ask('idle', { tab: 7 });
  const told = calls.filter(c => c.method === 'Fetch.disable').map(c => c.session);
  assert.deepEqual(told, [undefined, 't']);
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

test('whatever crosses, the last command counts', async () => {
  const all = ['attach', 'idle', 'release'];
  for (const before of ['on', 'idle', 'gone']) {
    for (const a of all) for (const b of all) for (const c of all) {
      const order = `${before}: ${a}, ${b}, ${c}`;
      await start();
      if (before !== 'gone') await ask('attach', { tab: 7 });
      if (before === 'idle') await ask('idle', { tab: 7 });
      if (before === 'on') {
        pauses('r');
        says({ what: 'unload', asks: false });
        await held(1);
      }
      for (const method of ['attach', 'Page.enable', 'Fetch.failRequest', 'Fetch.enable', 'Fetch.disable']) {
        answers[method] = () => waits(2);
      }
      const done = [a, b, c].map(cmd => ask(cmd, { tab: 7 }));
      const last = (await Promise.all(done))[2];
      assert.ok(last.ok, `${order}: ${last.error}`);
      await waits(10);
      // An idle that finds an attach which has not ended lets the tab go.
      const allowed = { attach: ['on'], idle: ['idle', 'gone'], release: ['gone'] }[c];
      assert.ok(allowed.includes(now(7)), `${order}: ${now(7)}`);
      const { ok } = await ask('press', { tab: 7, x: 1, y: 1, count: 1 });
      assert.equal(!!ok, c === 'attach', order);
    }
  }
});

test('a slow idle does not switch off what comes after it', async () => {
  await start();
  await ask('attach', { tab: 7 });
  pauses('a');
  await held(1);
  const go = hold('Fetch.failRequest');
  const idle = ask('idle', { tab: 7 });
  await settle();
  const attach = ask('attach', { tab: 7 });
  await settle();
  go();
  assert.deepEqual([await idle, await attach], [{ ok: {} }, { ok: {} }]);
  assert.equal(now(7), 'on');
});

test('the guard is off before page loads are let through', async () => {
  for (const end of ['idle', 'release']) {
    await start();
    await ask('attach', { tab: 7 });
    calls.length = 0;
    const go = hold('Runtime.evaluate');
    const done = ask(end, { tab: 7 });
    await settle();
    assert.ok(calls.some(c => /until = 0/.test(c.params?.expression)), end);
    assert.equal(count(7, 'Fetch.disable'), 0, end);
    go();
    await done;
    assert.equal(count(7, 'Fetch.disable'), 1, end);
  }
});

test('a page load that crosses the end is not let through', async () => {
  for (const end of ['idle', 'release', 'stop']) {
    await start();
    await ask('attach', { tab: 7 });
    hasFrame('draft', 2);
    hasFrame('other', 3);
    calls.length = 0;
    const go = hold('Runtime.evaluate');
    const done = ask(end, { tab: 7, stop: 1 });
    await settle();
    says({ what: 'unload', asks: true });
    pauses('page');
    await settle();
    says({ what: 'unload', asks: true }, undefined, undefined, 2);
    pauses('draft', 'draft');
    go();
    await done;
    assert.deepEqual(failed().toSorted(), ['draft', 'page'], end);
    assert.deepEqual(passed(), [], end);
    const last = calls.findLastIndex(c => c.method === 'Fetch.failRequest');
    assert.ok(last < calls.findIndex(c => c.method === 'Fetch.disable'), end);
    assert.deepEqual(eventsSent('held'), [], end);
  }
});

test('a page that has been left without a request yet is waited for', async () => {
  for (const end of ['idle', 'release', 'stop']) {
    for (const frame of ['main 7', 'draft']) {
      const order = `${end}, ${frame}`;
      await start();
      await ask('attach', { tab: 7 });
      hasFrame('draft', 2);
      calls.length = 0;
      says({ what: 'unload', asks: true }, undefined, undefined, frame === 'draft' ? 2 : 1);
      const done = ask(end, { tab: 7, stop: 1 });
      await waits(50);
      assert.equal(count(7, 'Fetch.disable'), 0, order);
      pauses('late', frame);
      await done;
      assert.deepEqual([failed(), passed()], [['late'], []], order);
      assert.ok(methods(7).indexOf('Fetch.failRequest') < methods(7).indexOf('Fetch.disable'), order);
    }
  }
});

test('but not for ever, whatever the page says', async () => {
  for (const end of ['idle', 'release', 'stop']) {
    await start();
    await ask('attach', { tab: 7 });
    const speak = () => says({ what: 'unload', asks: true });
    speak();
    const again = setInterval(speak, 20);
    const started = Date.now();
    await ask(end, { tab: 7, stop: 1 });
    clearInterval(again);
    assert.ok(Date.now() - started < 450, end);
  }
});

test('a request Chrome has let go with idle is not told by the next call', async () => {
  await start();
  await ask('attach', { tab: 7 });
  const go = hold('Fetch.disable');
  const idle = ask('idle', { tab: 7 });
  await until('it is let through', () => count(7, 'Fetch.disable'));
  pauses('late');
  go();
  await idle;
  await ask('attach', { tab: 7 });
  await waits(350);
  assert.deepEqual(eventsSent('held'), []);
});

test('one without unsaved text goes on when the tab becomes idle, but not after a stop', async () => {
  for (const [end, wanted] of [['idle', []], ['stop', ['page']]]) {
    await start();
    await ask('attach', { tab: 7 });
    const go = hold('Runtime.evaluate');
    const done = ask(end, { tab: 7, stop: 1 });
    await settle();
    pauses('page');
    says({ what: 'unload', asks: false });
    await settle();
    go();
    await done;
    assert.deepEqual(failed(), wanted, end);
  }
});

test('a request that is still being checked is not let through by a stop', async () => {
  await start();
  await ask('attach', { tab: 7 });
  hasFrame('draft', 2);
  const go = hold('Runtime.evaluate');
  pauses('draft', 'draft');
  pauses('page');
  await settle();
  const stop = ask('stop', { stop: 1 });
  await settle();
  go();
  await stop;
  assert.deepEqual(failed().toSorted(), ['draft', 'page']);
  assert.deepEqual(passed(), []);
});

test('a stop right after go lets nothing through', async () => {
  await start();
  await ask('attach', { tab: 7 });
  const done = hold('Page.navigate');
  const go = ask('go', { tab: 7, url: 'https://b.example/' });
  await until('it loads', () => count(7, 'Page.navigate'));
  const stop = ask('stop', { stop: 1 });
  pauses('r');
  await stop;
  assert.deepEqual([failed(), passed()], [['r'], []]);
  done();
  await go;
});

test('the script that switches on never stays behind', async () => {
  const left = () => {
    const scripts = calls.filter(c => c.session === 's' && /AddScript|Script/.test(c.method));
    const added = scripts.filter(c => c.method.startsWith('Page.add') && /^if .*3000/.test(c.params.source)).length;
    return added - scripts.filter(c => c.method.startsWith('Page.remove')).length;
  };
  for (const method of ['Network.enable', 'Fetch.enable']) {
    await start();
    await ask('attach', { tab: 7 });
    let go;
    const gate = new Promise(done => (go = done));
    answers[method] = (_, tab, session) => session && gate;
    happens(7, 'Target.attachedToTarget', { sessionId: 's', targetInfo: { type: 'iframe', targetId: 'f' } });
    await until(method, () => calls.some(c => c.session === 's' && c.method === method));
    await ask('idle', { tab: 7 });
    go();
    await waits(20);
    assert.equal(left(), 0, `${method}, idle`);
    await ask('attach', { tab: 7 });
    assert.equal(left(), 1, `${method}, on`);
    await ask('idle', { tab: 7 });
    // An attach while a frame is being prepared.
    await start();
    await ask('attach', { tab: 7 });
    await ask('idle', { tab: 7 });
    const slow = hold('Network.enable');
    happens(7, 'Target.attachedToTarget', { sessionId: 's', targetInfo: { type: 'iframe', targetId: 'f' } });
    await settle();
    const attach = ask('attach', { tab: 7 });
    await settle();
    slow();
    await attach;
    await settle();
    assert.equal(left(), 1, 'once');
  }
});

test('nothing waits for the extension while the tab is idle', async () => {
  await start();
  const isWaiting = () => calls.findLast(c => c.method === 'Target.setAutoAttach').params.waitForDebuggerOnStart;
  await ask('attach', { tab: 7 });
  assert.equal(isWaiting(), true);
  await ask('idle', { tab: 7 });
  assert.equal(isWaiting(), false);
  await ask('attach', { tab: 7 });
  assert.equal(isWaiting(), true);
});

test('a page load waits only for what the guard says', async () => {
  await start();
  await ask('attach', { tab: 7 });
  hasFrame('draft', 2);
  hold('Runtime.evaluate');
  const lasts = async (n, act) => {
    const started = Date.now();
    act();
    await held(n);
    return Date.now() - started;
  };
  // Every frame says something.
  assert.ok((await lasts(1, () => {
    says({ what: 'unload', asks: false });
    pauses('a');
    setTimeout(() => says({ what: 'unload', asks: true }, undefined, undefined, 2), 20);
  })) < 150);
  assert.equal(eventsSent('held')[0].unsaved, true);
  await ask('held', { hold: eventsSent('held')[0].hold, allow: true });
  assert.ok((await lasts(2, () => pauses('b', undefined, undefined, { redirectedRequestId: 'a' }))) < 150);
  assert.equal(eventsSent('held')[1].unsaved, false);
  // Nobody has said anything.
  assert.ok((await lasts(3, () => pauses('c'))) >= 290);
});

test('a page that does not answer is no unsaved text', async () => {
  await start();
  await ask('attach', { tab: 7 });
  const go = hold('Runtime.evaluate');
  assert.deepEqual(await ask('go', { tab: 7, url: 'https://b.example/' }), { error: 'The page does not answer.' });
  go();
  assert.equal(count(7, 'Page.navigate'), 0);
});

/** A history as Chrome keeps it. The new page is noted only after `go` has ended. */
function remembers(...urls) {
  const now = [...urls];
  answers['Page.getNavigationHistory'] = () => ({ currentIndex: now.length - 1, entries: now.map(url => ({ url })) });
  answers['Page.navigate'] = ({ url }) => void setTimeout(() => now.push(url), 30);
  answers['Page.resetNavigationHistory'] = () => void now.splice(0, now.length - 1);
  return now;
}

test('the empty page a new tab begins with is nothing to go back to', async () => {
  await start();
  const { ok: { tab } } = await ask('open', { group: 'History' });
  await ask('attach', { tab });
  const urls = remembers('about:blank');
  await ask('go', { tab, url: 'https://b.example/' });
  assert.deepEqual(urls, ['https://b.example/']);
  await ask('go', { tab, url: 'https://c.example/' });
  await waits(50);
  assert.deepEqual(urls, ['https://b.example/', 'https://c.example/']);
});

test('nor is it after a first page that could not be loaded', async () => {
  await start();
  const { ok: { tab } } = await ask('open', { group: 'History' });
  await ask('attach', { tab });
  const urls = remembers('about:blank');
  answers['Page.navigate'] = ({ url }) => (urls.push(url), { errorText: 'net::ERR_CONNECTION_REFUSED' });
  assert.deepEqual(await ask('go', { tab, url: 'https://b.example/' }), { error: 'net::ERR_CONNECTION_REFUSED' });
  assert.deepEqual(urls, ['https://b.example/']);
});

test('go keeps the history of a tab', async () => {
  const pages = ['https://x.example/', 'https://y.example/', 'https://z.example/'];
  for (const isOurs of [false, true]) {
    for (const before of [['about:blank', ...pages], ['about:blank', pages[0]], pages, ...(isOurs ? [] : [['about:blank']])]) {
      await start();
      const tab = isOurs ? (await ask('open', { group: 'History' })).ok.tab : 7;
      await ask('attach', { tab });
      const urls = remembers(...before);
      assert.deepEqual(await ask('go', { tab, url: 'https://b.example/' }), { ok: {} });
      await waits(50);
      assert.deepEqual(urls, [...before, 'https://b.example/'], `${isOurs}`);
    }
  }
});

test('when Chrome has detached nothing is held any more', async () => {
  await start();
  await ask('attach', { tab: 7 });
  pauses('a');
  chrome.debugger.onDetach.fire({ tabId: 7 }, 'target_closed');
  attached.delete(7);
  await waits(350);
  assert.deepEqual(eventsSent('held'), []);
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

test('the text of a dialog is never cut in the middle of a character', async () => {
  await start();
  await ask('attach', { tab: 7 });
  happens(7, 'Page.javascriptDialogOpening', { type: 'alert', message: `${'x'.repeat(9999)}😀` });
  const { text } = eventsSent('dialog')[0];
  assert.ok(text.isWellFormed() && text.length === 10_000);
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
  pauses('a');
  await settle();
  says({ what: 'unload', asks: true });
  assert.equal((await held(1)).unsaved, true);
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
    says({ what: 'unload', asks: true }, undefined, undefined, context);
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
  answers['Runtime.evaluate'] = () => says({ what: 'unload', asks: true }, undefined, undefined, 2);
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
