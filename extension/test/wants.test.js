import assert from 'node:assert/strict';
import { test } from 'node:test';
import { USER, answers, ask, calls, eventsSent, happens, settle, show, start, until } from './fake.js';
import { begin, page, press } from './page.js';

const ready = async () => {
  await start();
  await ask('attach', { tab: 7 });
};
const says = what => happens(7, 'Runtime.bindingCalled', { name: 'cursoriousAsk', executionContextId: 1, payload: JSON.stringify(what) });
const opens = (type, more) => happens(7, 'Page.javascriptDialogOpening', { type, message: `${type}?`, url: 'https://a.example/x', ...more });
const downloads = (url, more) => happens(7, 'Page.downloadWillBegin', { url, suggestedFilename: 'all.csv', frameId: 'main 7', ...more });
const catching = () => calls.filter(c => c.method === 'Page.setInterceptFileChooserDialog').map(c => [c.session, c.params.enabled]);
const isInput = c => /^Input\.dispatchMouseEvent$/.test(c.method) && c.params.type === 'mousePressed';

test('a dialog names the site of its frame, and otherwise that of the page', async () => {
  await ready();
  for (const url of ['https://b.example/x', 'about:srcdoc', undefined]) opens('confirm', { url });
  assert.deepEqual(eventsSent('dialog').map(d => d.site), ['https://b.example', 'https://a.example', 'https://a.example']);
  assert.equal(eventsSent('dialog')[0].page, 'first');
});

test('a dialog the user has answered in the tab is told, and one of ours not', async () => {
  await ready();
  opens('confirm');
  happens(7, 'Page.javascriptDialogClosed', { result: true });
  const [{ dialog }] = eventsSent('dialog');
  assert.deepEqual(eventsSent('closed'), [{ event: 'closed', tab: 7, dialog, accepted: true }]);
  opens('confirm');
  await ask('dialog', { tab: 7, dialog: eventsSent('dialog')[1].dialog, accept: true });
  happens(7, 'Page.javascriptDialogClosed', { result: true });
  assert.equal(eventsSent('closed').length, 1);
});

test('of what comes between two calls the newest is kept and the rest counted', async () => {
  await ready();
  await ask('idle', { tab: 7 });
  for (let n = 0; n < 1000; n++) {
    opens('alert', { message: `${n}` });
    happens(7, 'Page.javascriptDialogClosed', { result: true });
  }
  await ask('attach', { tab: 7 });
  assert.deepEqual(eventsSent('dialog').map(d => d.text), Array.from({ length: 20 }, (_, i) => `${980 + i}`));
  assert.deepEqual(eventsSent('more'), [{ event: 'more', tab: 7, count: 980 }]);
  await ask('idle', { tab: 7 });
  await ask('attach', { tab: 7 });
  assert.equal(eventsSent('more').length, 1);
});

test('of an address that is not of the web only the kind is told', async () => {
  await ready();
  for (const [url, told] of [
    ['data:text/html,secret', 'data:'], ['mailto:ada@b.example', 'mailto:'], ['blob:https://a.example/1', 'blob:'],
    ['javascript:alert(1)', 'javascript:'], ['about:srcdoc', 'about:'], ['zoommtg://b.example/1', 'zoommtg:'],
  ]) {
    await press();
    says({ what: 'popup', url });
    assert.equal(eventsSent('popup').at(-1).url, told);
  }
  assert.equal(eventsSent('popup').length, 6);
});

test('a download is told with its name and its site, and nothing of what is in it', async () => {
  await ready();
  for (const [url, site, frameId] of [
    ['https://b.example/1?key=2', 'https://b.example'], ['blob:https://a.example/1', 'https://a.example'],
    ['data:text/csv,1', 'https://a.example'], ['data:text/csv,1', null, 'other'],
  ]) {
    downloads(url, frameId && { frameId });
    assert.deepEqual(eventsSent('download').at(-1), { event: 'download', tab: 7, site, name: 'all.csv', page: 'first', late: false });
  }
});

test('one that comes after the call is told with the next, but not what the user does', async () => {
  await ready();
  await ask('idle', { tab: 7 });
  downloads('https://a.example/1');
  show(7);
  downloads('https://a.example/2', { suggestedFilename: 'theirs.csv' });
  show(USER);
  assert.deepEqual(eventsSent('download'), []);
  await ask('attach', { tab: 7 });
  assert.deepEqual(eventsSent('download').map(d => [d.name, d.late]), [['all.csv', true]]);
});

test('files are caught from just before an input until the call rests', async () => {
  await ready();
  happens(7, 'Target.attachedToTarget', { sessionId: 's', targetInfo: { type: 'iframe', targetId: 'f' } });
  await until('the frame is prepared', () => calls.some(c => c.session === 's' && c.method === 'Target.setAutoAttach'));
  assert.deepEqual(catching(), []);
  begin();
  await ask('aim', { tab: 7, sites: ['https://a.example'], x: 50, y: 40 });
  assert.deepEqual(catching(), [], 'nothing was sent yet');
  await press();
  await press();
  assert.deepEqual(catching(), [[undefined, true], ['s', true]]);
  assert.ok(calls.findIndex(c => c.method === 'Page.setInterceptFileChooserDialog') < calls.findIndex(isInput));
  // One that comes with what the input has done.
  happens(7, 'Target.attachedToTarget', { sessionId: 't', targetInfo: { type: 'iframe', targetId: 'g' } });
  await until('the new frame is prepared', () => catching().length === 3);
  happens(7, 'Page.fileChooserOpened', { frameId: 'main 7', mode: 'selectSingle' });
  assert.deepEqual(eventsSent('files'), [{ event: 'files', tab: 7 }]);
  await ask('idle', { tab: 7 });
  assert.deepEqual(catching().slice(3), [[undefined, false], ['s', false], ['t', false]]);
  await ask('attach', { tab: 7 });
  await settle();
  assert.equal(catching().length, 6, 'the next call begins without');
});

test('what a page has said is told without its secrets, and only as long as it is there', async () => {
  await ready();
  begin();
  page.loader = 'first';
  page.secrets = ['hunter22'];
  const hide = async () => (await ask('hide', { tab: 7, sites: ['https://a.example'], page: 'first', texts: ['Your password is hunter22', 'Saved'] })).ok;
  const [told, plain] = await hide();
  assert.ok(!told.includes('hunter22') && told.startsWith('Your password is'), told);
  assert.equal(plain, 'Saved');
  page.secrets = null;
  assert.deepEqual(await hide(), [null, null], 'nobody knows what is secret');
  page.secrets = [];
  page.loader = 'next';
  assert.deepEqual(await hide(), [null, null], 'the page is another one');
  answers['Page.getFrameTree'] = () => new Promise(() => {});
  assert.deepEqual(await hide(), [null, null], 'it does not answer');
});
