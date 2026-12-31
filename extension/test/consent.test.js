import assert from 'node:assert/strict';
import { once } from 'node:events';
import { test } from 'node:test';
import { Worker } from 'node:worker_threads';
import { application, ask, attached, calls, hold, looks, methods, port, sent, settle, start, stored, told, until } from './fake.js';

const say = agreed => chrome.storage.local.set({ agreed }).then(settle);
/** Everything that can wake the service worker. */
async function wake() {
  chrome.runtime.onInstalled.fire({ reason: 'update' });
  chrome.runtime.onStartup.fire();
  chrome.alarms.onAlarm.fire({ name: 'reconnect' });
  await settle();
}

test('without an answer nothing is connected, read or attached', async () => {
  const worker = new Worker(new URL('./undecided.js', import.meta.url));
  const [seen] = await once(worker, 'message');
  assert.ok(!seen.early);
  assert.deepEqual(seen.atStart, []);
  assert.deepEqual(seen.leftAtStart, [77], 'not even one that was left behind');
  assert.deepEqual(seen.withoutWindow, {}, 'it is asked once there is a window');
  assert.equal(seen.openedTooEarly, 0);
  assert.deepEqual(seen.openedMeanwhile, [{ url: 'welcome.html' }], 'also when the window comes during an attempt');
  assert.deepEqual(seen.opened, [{ url: 'welcome.html' }], 'the question opens once');
  assert.deepEqual(seen.stored, { agreed: false });
  assert.ok(!seen.undecided);
  assert.deepEqual(seen.looks, []);
  // And with the yes it begins.
  assert.ok(seen.isConnected);
  assert.equal(seen.hello.event, 'hello');
});

test('a yes from before connects a new service worker by itself', () => {
  // This one has begun with it, see fake.js.
  assert.deepEqual(stored, { agreed: true });
  assert.notEqual(port, null);
});

test('taking the yes back ends the connection and lets the tabs go', async () => {
  await start();
  await ask('attach', { tab: 7 });
  const go = hold('Page.navigate');
  const mine = port;
  mine.onMessage.fire({ id: 1, stop: 0, cmd: 'go', tab: 7, url: 'https://b.example/' });
  await until('the page load', () => methods(7).includes('Page.navigate'));
  await say(false);
  assert.ok(!mine.isOpen);
  // Or the application would wait for it to come back.
  assert.deepEqual(sent.at(-1), { event: 'bye' });
  await until('the tab is let go', () => !attached.has(7));
  go();
  // What still comes from it does nothing.
  calls.length = 0;
  mine.onMessage.fire({ id: 2, stop: 0, cmd: 'activate', tab: 5 });
  await settle();
  assert.deepEqual(methods(5), []);

  looks.length = 0;
  await wake();
  assert.equal(port, mine);
  assert.deepEqual(looks, []);
  assert.ok(!calls.some(c => c.method === 'tabs.create'), 'nobody is asked again');

  await say(true);
  assert.notEqual(port, mine);
  assert.equal(sent[0].event, 'hello');
  assert.deepEqual(await ask('activate', { tab: 5 }), { ok: {} });
});

test('only a real yes counts', async () => {
  await start();
  for (const no of [undefined, 'true', 1, null]) {
    await say(no);
    assert.ok(!port.isOpen, String(no));
    await wake();
    assert.ok(!port.isOpen, String(no));
    await say(true);
    assert.ok(port.isOpen);
  }
});

test('the page hears whether the application answers', async () => {
  application.isThere = false;
  await start();
  application.isThere = true;
  const state = () => {
    let answer;
    chrome.runtime.onMessage.fire('state', {}, value => (answer = value));
    return answer;
  };
  assert.deepEqual(state(), { isConnected: false });
  told.length = 0;
  port.onMessage.fire({ event: 'connected' });
  await settle();
  assert.deepEqual(state(), { isConnected: true });
  assert.deepEqual(told, [{ isConnected: true }]);
  assert.ok(!sent.some(m => 'id' in m), 'an event gets no answer');
  await say(false);
  assert.deepEqual(state(), { isConnected: false });
  assert.deepEqual(told.at(-1), { isConnected: false });
  await say(true);
});

test('the icon opens the page', () => {
  calls.length = 0;
  chrome.action.onClicked.fire({ id: 1 });
  assert.deepEqual(calls.map(c => c.method), ['openOptionsPage']);
});
