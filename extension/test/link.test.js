import assert from 'node:assert/strict';
import { test } from 'node:test';
import {
  alarms, application, ask, atStart, attached, calls, closePort, eventsSent, folder, happens, hold, leftAtStart, methods, port, sent, settle, show, start, stored, tabs, tooEarly, until, windowStates,
} from './fake.js';
import { VERSION } from '../renew.js';
import { SITE, aim, begin, holdPress } from './page.js';

test('a tab an earlier worker has left attached is let go', () => {
  const mine = atStart.filter(c => c.tab === 77).map(c => c.method);
  assert.ok(mine.includes('Page.stopLoading'));
  assert.equal(mine.at(-1), 'detach');
  assert.ok(!tooEarly, 'its guards are still on');
  assert.ok(!atStart.some(c => c.tab === 79));
  assert.deepEqual(leftAtStart, []);
});

test('the extension greets first and says which tab is shown', async () => {
  await start();
  assert.deepEqual(sent[0], { event: 'hello', protocol: 1, version: VERSION });
  assert.deepEqual(sent[1], { event: 'visible', tab: 1, before: null, focused: true, opener: null });
});

test('a command from before a stop is dropped', async () => {
  await start();
  await ask('stop', { stop: 3 });
  assert.deepEqual(await ask('activate', { stop: 2, tab: 5 }), { error: 'stopped' });
  assert.deepEqual(methods(5), []);
  assert.deepEqual(await ask('activate', { stop: 3, tab: 5 }), { ok: {} });
});

test('a tab the user wants to see comes with its window, also out of the Dock', async () => {
  await start();
  tabs[5] = { windowId: 40 };
  tabs[6] = { windowId: 41 };
  windowStates[41] = 'minimized';
  for (const tab of [5, 6]) assert.deepEqual(await ask('show', { tab }), { ok: {} });
  const updates = calls.filter(c => c.method === 'windows.update').map(c => c.params);
  assert.deepEqual(updates, [{ id: 40, focused: true }, { id: 41, focused: true, state: 'normal' }]);
  delete tabs[5];
  delete tabs[6];
});

test('after a disconnect one alarm is set', async () => {
  await start();
  closePort();
  await settle();
  assert.equal(alarms.length, 1);
  assert.equal(alarms[0].delayInMinutes, 0.5);
  // Whoever wakes it first, there is one port.
  const old = port;
  chrome.alarms.onAlarm.fire({ name: alarms[0].name });
  await settle();
  const next = port;
  assert.notEqual(next, old);
  chrome.alarms.onAlarm.fire({ name: alarms[0].name });
  chrome.runtime.onStartup.fire();
  chrome.runtime.onInstalled.fire({ reason: 'update' });
  await settle();
  assert.equal(port, next);
  assert.equal(alarms.length, 1);
});

test('a port that was answered is tried again soon, and only once', async () => {
  await start();
  // The ports that ended before this one are tried again too.
  await new Promise(done => setTimeout(done, 1100));
  const first = port;
  application.isThere = false;
  closePort();
  assert.equal(port, first, 'not at once');
  await until('a new port', () => port !== first);
  // Nobody has answered this one, so only the alarm is left.
  const second = port;
  closePort();
  await new Promise(done => setTimeout(done, 1300));
  assert.equal(port, second);
  assert.equal(alarms.length, 2);
  application.isThere = true;
});

test('nothing is sent before the application is there', async () => {
  application.isThere = false;
  await start();
  show(5);
  await settle();
  assert.deepEqual(sent, []);
  application.isThere = true;
  port.onMessage.fire({ event: 'connected' });
  await settle();
  assert.deepEqual(sent.map(m => m.event), ['hello', 'visible']);
});

test('code that is older than its folder begins anew, and only once', async () => {
  const reloads = () => calls.filter(c => c.method === 'reload').length;
  const { version } = folder;
  assert.equal(VERSION, version, 'renew.js and manifest.json have the same version');
  await start();
  assert.equal(reloads(), 0);

  folder.version = '9.0.0';
  calls.length = 0;
  closePort();
  await until('it begins anew', reloads);
  // No call comes to one that is about to end.
  assert.deepEqual(sent, []);
  // If that has not helped, it goes on as it is.
  const again = async () => {
    const old = port;
    closePort();
    calls.length = 0;
    chrome.alarms.onAlarm.fire({ name: 'reconnect' });
    await until('it greets', () => port !== old && sent.length);
  };
  await again();
  assert.deepEqual([reloads(), sent[0].event], [0, 'hello']);
  // Nor does it begin anew if it cannot note that, or it would do so for ever.
  folder.version = '9.0.1';
  const { set } = chrome.storage.local;
  chrome.storage.local.set = () => Promise.reject(new Error('The disk is full'));
  await again();
  chrome.storage.local.set = set;
  assert.deepEqual([reloads(), sent[0].event], [0, 'hello']);
  // A folder that cannot be read says nothing.
  folder.version = undefined;
  await again();
  assert.deepEqual([reloads(), stored.renewed], [0, '9.0.0']);
  // Once both are the same the next version has its try, also the same one again.
  folder.version = version;
  await again();
  assert.deepEqual([reloads(), stored.renewed], [0, undefined]);
});

test('a new port counts stops from the beginning', async () => {
  await start();
  await ask('stop', { stop: 3 });
  await start();
  assert.deepEqual(await ask('activate', { stop: 0, tab: 5 }), { ok: {} });
});

test('what an earlier port asked for ends with it', async () => {
  await start();
  await ask('attach', { tab: 7, stop: 3 });
  begin();
  const { ok } = await ask('aim', { tab: 7, sites: [SITE], x: 1, y: 1, stop: 3 });
  const go = holdPress();
  calls.length = 0;
  port.onMessage.fire({ id: 1, stop: 3, cmd: 'press', tab: 7, aim: ok.token, count: 1 });
  await until('the press', () => methods(7).includes('Input.dispatchMouseEvent'));
  await start();
  await ask('attach', { tab: 7 });
  go();
  await settle();
  assert.ok(!methods(7).includes('Input.dispatchMouseEvent'));
  // The application counts its ids from the beginning too.
  assert.ok(!sent.some(m => m.id === 1));
});

test('a dialog is answered while a press waits', async () => {
  await start();
  await ask('attach', { tab: 7 });
  begin();
  const { ok } = await aim();
  const go = holdPress();
  calls.length = 0;
  const press = ask('press', { tab: 7, aim: ok.token, count: 1 });
  await until('the press', () => methods(7).includes('Input.dispatchMouseEvent'));
  happens(7, 'Page.javascriptDialogOpening', { type: 'confirm', message: 'Sure?' });
  const [{ dialog }] = eventsSent('dialog');
  assert.deepEqual(await ask('dialog', { tab: 7, dialog, accept: true }), { ok: { accepted: true } });
  assert.deepEqual(calls.at(-1).params, { accept: true });
  go();
  assert.deepEqual(await press, { ok: { sure: true } });
});

test('a held request is decided while go waits', async () => {
  await start();
  await ask('attach', { tab: 7 });
  const done = hold('Page.navigate');
  const go = ask('go', { tab: 7, url: 'https://b.example/' });
  await settle();
  happens(7, 'Fetch.requestPaused', {
    requestId: 'r', frameId: 'main 7', request: { url: 'https://b.example/' },
  });
  await until('held', () => eventsSent('held').length);
  assert.deepEqual(await ask('held', { hold: eventsSent('held')[0].hold, allow: true }), { ok: {} });
  assert.equal(calls.at(-1).method, 'Fetch.continueRequest');
  done();
  assert.deepEqual(await go, { ok: {} });
});

test('a stop in the middle of attach leaves no tab attached', async () => {
  for (const method of ['attach', 'Page.enable', 'Fetch.enable', 'Target.setAutoAttach']) {
    await start();
    const go = hold(method);
    const attach = ask('attach', { tab: 7 });
    await until(method, () => methods(7).includes(method));
    const stop = ask('stop', { stop: 1 });
    await settle();
    go();
    assert.deepEqual(await attach, { error: 'stopped' }, method);
    assert.deepEqual(await stop, { ok: {} });
    assert.equal(attached.size, 0, method);
    // Nothing of the old one gets in the way of the next.
    assert.deepEqual(await ask('attach', { tab: 7, stop: 1 }), { ok: {} }, method);
    assert.ok(attached.has(7));
  }
});

test('an error always has a text', async () => {
  await start();
  assert.deepEqual(await ask('eval'), { error: 'Unknown command: eval' });
  assert.deepEqual(await ask('toString'), { error: 'Unknown command: toString' });
  await ask('attach', { tab: 7 });
  const fail = error => (chrome.tabs.update = () => Promise.reject(error));
  const { update } = chrome.tabs;
  for (const [error, text] of [
    [undefined, 'Chrome gave no reason.'],
    [new Error(''), 'Chrome gave no reason.'],
    [new Error('{"code":-32000,"message":"No such tab"}'), 'No such tab'],
    [new Error('Plain'), 'Plain'],
  ]) {
    fail(error);
    assert.deepEqual(await ask('activate', { tab: 1 }), { error: text });
  }
  chrome.tabs.update = update;
});
