import assert from 'node:assert/strict';
import { test } from 'node:test';
import {
  USER, answers, ask, attached, calls, closePort, eventsSent, happens, hold, methods, sent, tabs, settle, show, start, until,
} from './fake.js';
import { GUARD } from '../guard.js';
import { isLeaving } from '../windows.js';
import { press } from './page.js';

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
    assert.ok(mine.some(c => c.method === 'Runtime.evaluate' && /, 3000, 0\)$/.test(c.params.expression)));
  }
});

test('the gate comes before the guard, which keeps things from whoever listens later', async () => {
  await start();
  await ask('attach', { tab: 7 });
  const order = calls.flatMap(({ method, params }) => {
    const source = method === 'Page.addScriptToEvaluateOnNewDocument' ? params.source : method === 'Runtime.evaluate' ? params.expression : '';
    const what = /function (gate|guard)\(/.exec(source)?.[1];
    return what ? [`${method} ${what}`] : [];
  });
  for (const method of ['Page.addScriptToEvaluateOnNewDocument', 'Runtime.evaluate']) {
    const mine = order.filter(one => one.startsWith(method));
    assert.match(mine[0], /gate$/);
    assert.ok(mine.some(one => one.endsWith('guard')), order.join());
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
      const { ok } = await press();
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
    assert.ok(calls.some(c => /, 0, \d+\)$/.test(c.params?.expression)), end);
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

test('a tab is closed only behind the user and with nothing unsaved', async () => {
  await start();
  await ask('attach', { tab: 7 });
  answers['Runtime.evaluate'] = () => ({ result: { value: true } });
  assert.deepEqual(await ask('close', { tab: 7 }), { error: 'unsaved' });
  answers['Runtime.evaluate'] = () => ({ result: { value: false } });
  show(7);
  await settle();
  assert.deepEqual(await ask('close', { tab: 7 }), { error: 'shown' });
  assert.equal(count(7, 'tabs.remove'), 0);
  show(USER);
  await settle();
  assert.deepEqual(await ask('close', { tab: 7 }), { ok: {} });
  assert.equal(count(7, 'tabs.remove'), 1);
  delete answers['Runtime.evaluate'];
});

test('an empty tab is closed without a look at it, also when it is not attached', async () => {
  await start();
  const { ok: { tab } } = await ask('open', { group: 'Empty' });
  // One that has shown a page before, or is of somebody else, is looked at.
  tabs[tab] = { url: 'https://b.example/' };
  tabs[7] = { url: 'about:blank' };
  for (const one of [tab, 7]) assert.deepEqual(await ask('close', { tab: one }), { error: 'The tab is not attached.' });
  // The user has sent it elsewhere, and that page has not come yet.
  for (const url of [undefined, 'about:blank']) {
    tabs[tab] = { url, pendingUrl: 'https://b.example/' };
    assert.deepEqual(await ask('close', { tab }), { error: 'leaving' });
  }
  tabs[tab] = { pendingUrl: 'about:blank' };
  show(tab);
  await settle();
  assert.deepEqual(await ask('close', { tab }), { error: 'shown' });
  show(USER);
  await settle();
  assert.deepEqual(await ask('close', { tab }), { ok: {} });
  assert.deepEqual([count(tab, 'tabs.remove'), count(tab, 'attach')], [1, 0]);
  delete tabs[tab];
  delete tabs[7];
});

test('an empty tab need not answer before it is left', async () => {
  await start();
  const { ok: { tab } } = await ask('open', { group: 'Empty' });
  await ask('attach', { tab });
  // It goes on being empty when the first address was a download.
  const urls = remembers('about:blank');
  answers['Page.navigate'] = () => ({ errorText: 'net::ERR_ABORTED' });
  assert.deepEqual(await ask('go', { tab, url: 'https://b.example/file' }), { error: 'net::ERR_ABORTED' });
  const go = hold('Runtime.evaluate');
  // Where the agent goes itself is nothing of the user.
  assert.deepEqual([{ pendingUrl: 'https://b.example/file' }, { pendingUrl: 'https://c.example/' }].map(one => isLeaving({ id: tab, ...one })), [false, true]);
  answers['Page.navigate'] = ({ url }) => void setTimeout(() => urls.push(url), 30);
  assert.deepEqual(await ask('go', { tab, url: 'https://b.example/' }), { ok: {} });
  // The page that has come has to answer.
  assert.deepEqual(await ask('go', { tab, url: 'https://c.example/' }), { error: 'The page does not answer.' });
  go();
  assert.deepEqual(urls, ['https://b.example/']);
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
    const added = scripts.filter(c => c.method.startsWith('Page.add') && /, 3000, 0\)$/.test(c.params.source)).length;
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

test('a page that is only slow is left', async () => {
  await start();
  await ask('attach', { tab: 7 });
  const go = hold('Runtime.evaluate');
  setTimeout(go, 800);
  assert.equal((await ask('go', { tab: 7, url: 'https://b.example/' })).error, undefined);
  assert.equal(count(7, 'Page.navigate'), 1);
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
  assert.match((await press()).error, /not attached/);
});

test('a tab that is asleep is not attached', async () => {
  await start();
  for (const asleep of [{ discarded: true }, { status: 'unloaded' }]) {
    tabs[7] = asleep;
    assert.deepEqual(await ask('attach', { tab: 7 }), { error: 'This tab is asleep. Open its address in a new tab, or ask the user to open this one.' });
    assert.equal(count(7, 'attach'), 0);
  }
  tabs[7] = { discarded: false, status: 'complete' };
  assert.deepEqual(await ask('attach', { tab: 7 }), { ok: {} });
  delete tabs[7];
});

test('a page that is attached again is not kept for going back either', async () => {
  await start();
  const stays = () => calls.filter(c => c.method === 'Runtime.evaluate' && /\.stay\(\)$/.test(c.params.expression)).length;
  answers['Page.createIsolatedWorld'] = () => ({ executionContextId: 5 });
  for (const times of [1, 2]) {
    await ask('attach', { tab: 7 });
    assert.equal(stays(), times);
    await ask('release', { tab: 7 });
  }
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
  assert.deepEqual(await ask('dialog', { tab: 7, dialog: first.dialog, accept: true }), { ok: { accepted: null } });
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

test('when the port closes what is held fails at once, also while a page is busy', async () => {
  await start();
  await ask('attach', { tab: 7 });
  await ask('attach', { tab: 8 });
  pauses('a');
  await held(1);
  opens('confirm', 8);
  for (const method of ['Fetch.failRequest', 'Page.handleJavaScriptDialog', 'Runtime.evaluate']) hold(method);
  calls.length = 0;
  const started = Date.now();
  closePort();
  await until('both have an answer', () => answered().length && methods(8).includes('Page.handleJavaScriptDialog'));
  assert.ok(Date.now() - started < 100);
  assert.deepEqual(answered(), [false]);
  // The guard of a busy page may still be on, and then nobody else would ask.
  await new Promise(done => setTimeout(done, 1500));
  assert.equal(count(7, 'Fetch.disable') + count(7, 'detach'), 0);
  await until('both tabs are let go', () => attached.size === 0);
  assert.ok(Date.now() - started > 2900 && Date.now() - started < 5000);
});

test('only the page itself is held', async () => {
  await start();
  await ask('attach', { tab: 7 });
  happens(7, 'Target.attachedToTarget', { sessionId: 's', targetInfo: { type: 'iframe', targetId: 's' } });
  pauses('frame', 'other frame');
  pauses('target', 'main 7', 's');
  await settle();
  assert.deepEqual(passed(), ['frame', 'target']);
  pauses('page');
  assert.deepEqual(await held(1), {
    event: 'held', hold: eventsSent('held')[0].hold, tab: 7, url: 'https://b.example/', unsaved: false, from: 'https://a.example',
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
  await press();
  says({ what: 'popup', url: 'about:blank', sized: true });
  assert.deepEqual(eventsSent('popup'), [
    { event: 'popup', tab: 7, url: 'about:blank', sized: true, post: false, page: 'first', extra: false, late: false },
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

test('a pop-up counts once and only soon after a press, and the others are only told', async t => {
  await start();
  await ask('attach', { tab: 7 });
  const popup = { what: 'popup', url: 'https://b.example/', sized: false, post: false };
  const extra = () => eventsSent('popup').map(p => p.extra);
  says(popup);
  await press();
  says(popup);
  says(popup);
  const { what, ...told } = popup;
  assert.deepEqual(eventsSent('popup')[1], { event: 'popup', tab: 7, ...told, page: 'first', extra: false, late: false });
  assert.deepEqual(extra(), [true, false, true]);
  await press();
  const now = Date.now();
  t.mock.method(Date, 'now', () => now + 3100);
  for (let i = 0; i < 10; i++) says(popup);
  assert.deepEqual(extra().slice(3), [true, true, true], 'five in all');
  t.mock.restoreAll();
  await ask('idle', { tab: 7 });
  await ask('attach', { tab: 7 });
  assert.equal(eventsSent('more').reduce((sum, { count }) => sum + count, 0), 7);
});

test('new tabs are caught until the last input is over', async t => {
  await start();
  await ask('attach', { tab: 7 });
  const popup = url => says({ what: 'popup', url, sized: false, post: false });
  const lastOff = () => Number(/, 0, (\d+)\)$/.exec(calls.findLast(c => /, 0, \d+\)$/.test(c.params?.expression)).params.expression)[1]);
  await ask('idle', { tab: 7 });
  assert.equal(lastOff(), 0, 'without an input');
  popup('https://b.example/0');
  await ask('attach', { tab: 7 });
  await press();
  await ask('idle', { tab: 7 });
  assert.ok(lastOff() > 4000 && lastOff() <= 5000, lastOff());
  popup('https://b.example/1');
  says({ what: 'pip' });
  // The page cannot end it for others by saying so.
  says({ what: 'user' });
  popup('https://b.example/2');
  show(7);
  says({ what: 'user' });
  assert.equal(lastOff(), 0);
  popup('https://b.example/3');
  show(USER);
  await ask('attach', { tab: 7 });
  assert.deepEqual(eventsSent('popup').map(p => [p.url.at(-1), p.late, p.extra]), [['1', true, true], ['2', true, true]]);
  assert.deepEqual(eventsSent('refused'), [{ event: 'refused', tab: 7, what: 'pip', late: true }]);
  await press();
  await ask('idle', { tab: 7 });
  const now = Date.now();
  t.mock.method(Date, 'now', () => now + 5100);
  popup('https://b.example/4');
  t.mock.restoreAll();
  await ask('attach', { tab: 7 });
  assert.equal(eventsSent('popup').length, 2);
});

test('a tab that got past the guard is closed and wanted like any other', async () => {
  await start();
  await ask('attach', { tab: 7 });
  let id = 200;
  const url = 'https://b.example/x';
  const byOpen = { windowFeatures: ['menubar', 'toolbar'] };
  const comes = async tab => {
    const now = { id: ++id, windowId: 10, active: true, ...tab };
    tabs[id] = { active: true, ...tabs[id] };
    chrome.tabs.onCreated.fire(now);
    await new Promise(done => setTimeout(done, 40));
    return calls.splice(0).filter(c => c.method.startsWith('tabs.')).map(c => [c.method, c.tab === now.id ? 'new' : c.tab]);
  };
  const closed = [['tabs.update', USER], ['tabs.remove', 'new']];
  for (const [method, params, tab, told] of [
    ['Page.windowOpen', byOpen, { pendingUrl: url }, {}],
    ['Page.windowOpen', { windowFeatures: ['width=300'] }, { url }, { sized: true }],
    ['Page.frameRequestedNavigation', { disposition: 'newTab', reason: 'anchorClick' }, { pendingUrl: url }, {}],
    ['Page.frameRequestedNavigation', { disposition: 'newWindow', reason: 'formSubmissionPost' }, { pendingUrl: url }, { post: true }],
  ]) {
    await press();
    calls.length = 0;
    happens(7, method, { url, ...params });
    assert.deepEqual(await comes(tab), closed);
    assert.deepEqual(eventsSent('popup').at(-1), {
      event: 'popup', tab: 7, url, sized: false, post: false, page: 'first', extra: false, late: false, ...told,
    });
  }
  // One that has no address yet.
  await press();
  happens(7, 'Page.windowOpen', { url, ...byOpen });
  calls.length = 0;
  tabs[id + 1] = { pendingUrl: url };
  assert.deepEqual(await comes({}), closed);
  // Those of the user, and where they look at the page it may have been them.
  assert.deepEqual(await comes({ pendingUrl: url }), []);
  happens(7, 'Page.windowOpen', { url, ...byOpen });
  assert.deepEqual(await comes({ pendingUrl: 'chrome://newtab/' }), []);
  happens(7, 'Page.frameRequestedNavigation', { url, disposition: 'currentTab', reason: 'anchorClick' });
  show(7);
  await comes({ pendingUrl: url });
  happens(7, 'Page.windowOpen', { url, ...byOpen });
  assert.deepEqual(await comes({ pendingUrl: url }), []);
  assert.equal(eventsSent('popup').length, 6);
  show(USER);
});

test('a tab that is not for certain of the page is not closed', async () => {
  const url = 'https://b.example/x';
  const done = async (asked, tab, { isActive = true, after = 0, later } = {}) => {
    await start();
    await ask('attach', { tab: 7 });
    happens(7, 'Page.windowOpen', { url: asked, windowFeatures: [] });
    await new Promise(end => setTimeout(end, after));
    calls.length = 0;
    tabs[400] = { active: isActive, ...later };
    chrome.tabs.onCreated.fire({ id: 400, windowId: 10, active: true, ...tab });
    await new Promise(end => setTimeout(end, 300));
    delete tabs[400];
    return calls.filter(c => c.method.startsWith('tabs.')).map(c => [c.method, c.tab]);
  };
  const back = [['tabs.update', USER]];
  // Chrome may have blocked the one that was asked for long ago.
  assert.deepEqual(await done(url, { pendingUrl: url }, { after: 600 }), []);
  // An empty one can be anybody's, so only the user is back where they were.
  assert.deepEqual(await done('', { pendingUrl: 'about:blank' }, { later: { url: 'about:blank' } }), back);
  assert.deepEqual(await done('', {}, { later: { url: 'https://c.example/' } }), back);
  assert.deepEqual(await done(url, {}), back);
  // They have gone elsewhere meanwhile.
  assert.deepEqual(await done(url, {}, { isActive: false }), []);
  assert.deepEqual(await done(url, { pendingUrl: url }, { isActive: false }), [['tabs.remove', 400]]);
  // It is of somebody else.
  assert.deepEqual(await done(url, {}, { later: { url: 'https://c.example/' } }), []);
  chrome.tabs.onActivated.fire({ tabId: 400, windowId: 10 });
  assert.equal(eventsSent('visible').at(-1).opener, null);
});
test('an empty tab opened here is not taken for one of the page', async () => {
  await start();
  await ask('attach', { tab: 7 });
  happens(7, 'Page.windowOpen', { url: '', windowFeatures: [] });
  const go = hold('tabs.create');
  const opening = ask('open', { group: 'Another' });
  await settle();
  chrome.tabs.onCreated.fire({ id: 300, windowId: 10, active: false, pendingUrl: 'about:blank' });
  go();
  assert.ok((await opening).ok);
  assert.ok(!calls.some(c => c.method === 'tabs.remove'));
});

test('a page that closes itself or goes back is asked by Chrome', async () => {
  await start();
  await ask('attach', { tab: 7 });
  happens(7, 'Target.attachedToTarget', { sessionId: 's', targetInfo: { type: 'iframe', targetId: 'f' } });
  await until('the frame is prepared', () => calls.some(c => c.session === 's' && c.method === 'Target.setAutoAttach'));
  calls.length = 0;
  says({ what: 'leaves' });
  says({ what: 'leaves' });
  await until('the guards are on again', () => calls.some(c => /, 3000, 0\)$/.test(c.params?.expression)));
  const said = calls.filter(c => c.method === 'Runtime.evaluate').map(c => [c.session ?? null, /leave\(\)|(?<=, )\d+(?=, \d+\)$)/.exec(c.params.expression)[0]]);
  assert.deepEqual(said, [[null, '0'], ['s', '0'], [null, 'leave()'], [null, '3000'], ['s', '3000']]);
});

/** What the guards were told, in order. */
const toldGuards = () => calls.filter(c => c.method === 'Runtime.evaluate').flatMap(c => /leave\(\)|(?<=, )\d+(?=, \d+\)$)/.exec(c.params.expression) ?? []);
test('until a page has left nothing switches the guards on', async () => {
  const opens = () => happens(7, 'Page.javascriptDialogOpening', { type: 'alert', message: 'Bye', url: 'https://a.example/' });
  const closes = () => happens(7, 'Page.javascriptDialogClosed', { result: true });
  const context = { id: 5, uniqueId: 'new', auxData: { isDefault: true, frameId: 'f' } };
  for (const [what, act, expected] of [
    ['a message is closed', () => (opens(), closes()), ['0', 'leave()']],
    // Its script has switched its own guard on.
    ['a frame comes', () => happens(7, 'Runtime.executionContextCreated', { context }), ['0', '0', 'leave()']],
  ]) {
    await start();
    await ask('attach', { tab: 7 });
    calls.length = 0;
    // The page stands still.
    const go = hold('Runtime.evaluate');
    says({ what: 'leaves' });
    await act();
    await new Promise(done => setTimeout(done, 50));
    go();
    await until('the page may leave', () => toldGuards().includes('leave()'));
    assert.deepEqual(toldGuards(), expected, what);
    await until('the guards are on again', () => toldGuards().at(-1) === '3000');
  }
});
test('nor does the next call, as closing takes a moment', async () => {
  await start();
  await ask('attach', { tab: 7 });
  calls.length = 0;
  says({ what: 'leaves' });
  await until('the page may leave', () => toldGuards().includes('leave()'));
  const left = Date.now();
  await ask('idle', { tab: 7 });
  await ask('attach', { tab: 7 });
  await until('the guards are on again', () => toldGuards().at(-1) === '3000');
  assert.ok(Date.now() - left >= 290, `${Date.now() - left}`);
});
test('nor does a page from those Chrome keeps, that leaves again', async () => {
  await start();
  await ask('attach', { tab: 7 });
  calls.length = 0;
  happens(7, 'Page.frameNavigated', { frame: { id: 'main 7', loaderId: 'r', url: 'https://a.example/' }, type: 'BackForwardCacheRestore' });
  await waits(100);
  says({ what: 'leaves' });
  await until('the page may leave', () => toldGuards().includes('leave()'));
  await waits(250);
  assert.equal(toldGuards().at(-1), 'leave()');
  await until('the guards are on again', () => toldGuards().at(-1) === '3000');
});
/** A frame of another site that says it leaves and is busy from then on. Gives what lets it go on. */
async function hangs() {
  await start();
  await ask('attach', { tab: 7 });
  happens(7, 'Target.attachedToTarget', { sessionId: 's', targetInfo: { type: 'iframe', targetId: 'f' } });
  await until('the frame is prepared', () => calls.some(c => c.session === 's' && c.method === 'Target.setAutoAttach'));
  await settle();
  calls.length = 0;
  const busy = [];
  answers['Runtime.evaluate'] = ({ expression }, tab, session) =>
    (session === 's' && /\?\.leave\(/.test(expression) ? new Promise(done => busy.push(value => done({ result: { value } }))) : {});
  says({ what: 'leaves' }, undefined, 's');
  await until('the frame may leave', () => busy.length === 1);
  return busy;
}
const mayLeave = () => calls.filter(c => c.session === 's' && /\?\.leave\(/.test(c.params?.expression)).map(c => Number(/leave\((\d*)\)/.exec(c.params.expression)[1]));
const isOnAgain = () => calls.some(c => !c.session && /, 3000, 0\)$/.test(c.params?.expression));
test('a frame that hangs while it leaves does not keep the guards off', async () => {
  await hangs();
  await until('the guards are on again', isOnAgain, 5000);
  // What it hears too late does nothing any more.
  assert.ok(mayLeave()[0] < Date.now());
});
test('but the user has their time for its message', async () => {
  const busy = await hangs();
  opens('alert');
  await waits(3800);
  assert.ok(!isOnAgain());
  happens(7, 'Page.javascriptDialogClosed', { result: true });
  // It was too late for the frame only because of the message.
  busy[0](false);
  await until('it may leave once more', () => busy.length === 2);
  assert.ok(mayLeave()[1] > Date.now());
  assert.ok(!isOnAgain());
  busy[1](true);
  await until('the guards are on again', isOnAgain);
});
test('every call puts the guard in anew, as a page can take it over between two', async () => {
  await start();
  await ask('attach', { tab: 7 });
  await ask('idle', { tab: 7 });
  calls.length = 0;
  await ask('attach', { tab: 7 });
  const [{ params }] = calls.filter(c => c.method === 'Runtime.evaluate' && / 3000, 0\)$/.test(c.params.expression));
  assert.ok(params.expression.startsWith(GUARD));
});

test('the time of a dialog does not count after a press', async t => {
  await start();
  await ask('attach', { tab: 7 });
  await press();
  opens('confirm');
  const now = Date.now();
  t.mock.method(Date, 'now', () => now + 20_000);
  calls.length = 0;
  happens(7, 'Page.javascriptDialogClosed', {});
  // Frames that did not open it have missed their time meanwhile.
  assert.match(calls[0].params.expression, /, 3000, 0\)$/);
  says({ what: 'popup', url: 'https://b.example/' });
  assert.equal(eventsSent('popup').length, 1);
});

test('what the page says is only data', async () => {
  await start();
  await ask('attach', { tab: 7 });
  await press();
  const popup = { what: 'popup', url: 'https://b.example/' };
  for (const bad of [
    '', 'null', '5', '{', '[]', { what: 'press' }, { what: 'popup' }, { ...popup, url: 5 },
    { ...popup, url: 'nonsense' }, { ...popup, url: `https://b.example/${'x'.repeat(70000)}` },
  ]) says(bad);
  says(popup, 'otherBinding');
  happens(9, 'Runtime.bindingCalled', { name: 'cursoriousAsk', payload: JSON.stringify(popup) });
  assert.deepEqual(eventsSent('popup'), []);
  says({ ...popup, sized: 'yes', post: 1, more: 'x' });
  assert.deepEqual(eventsSent('popup'), [
    { event: 'popup', tab: 7, url: 'https://b.example/', sized: false, post: false, page: 'first', extra: false, late: false },
  ]);
});

test('a tab that is let go by Chrome is told', async () => {
  await start();
  await ask('attach', { tab: 7 });
  attached.delete(7);
  chrome.debugger.onDetach.fire({ tabId: 7 }, 'canceled_by_user');
  assert.deepEqual(eventsSent('detached'), [{ event: 'detached', tab: 7, reason: 'canceled_by_user' }]);
  assert.match((await press()).error, /not attached/);
});

test('which tab is shown is always told', async () => {
  await start();
  await ask('attach', { tab: 7 });
  sent.length = 0;
  // Not known for certain, as it has no address yet.
  happens(7, 'Page.windowOpen', { url: 'https://b.example/', windowFeatures: [] });
  chrome.tabs.onCreated.fire({ id: 9, windowId: 10, active: true });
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
    ok: [{ tab: USER, window: 10, url: 'https://user.example/', title: 'User', active: true, leaving: false }],
  });
});
