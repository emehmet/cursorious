import assert from 'node:assert/strict';
import { test } from 'node:test';
import { USER, answers, ask, attached, calls, eventsSent, happens, settle, show, start, until } from './fake.js';
import { aim, begin, page, press } from './page.js';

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
  opens('confirm');
  happens(7, 'Page.javascriptDialogClosed', { result: false });
  assert.equal(eventsSent('closed')[1].accepted, false);
});

test('the answer says how a dialog was really closed', async () => {
  await ready();
  const answer = accept => ask('dialog', { tab: 7, dialog: eventsSent('dialog').at(-1).dialog, accept });
  opens('confirm');
  assert.deepEqual(await answer(true), { ok: { accepted: true } });
  for (const result of [true, false]) {
    opens('confirm');
    happens(7, 'Page.javascriptDialogClosed', { result });
    assert.deepEqual(await answer(!result), { ok: { accepted: result } });
    // Or while our answer is on its way.
    opens('confirm');
    answers['Page.handleJavaScriptDialog'] = async () => {
      happens(7, 'Page.javascriptDialogClosed', { result });
      throw new Error('No dialog is showing');
    };
    assert.deepEqual(await answer(!result), { ok: { accepted: result } });
    delete answers['Page.handleJavaScriptDialog'];
  }
  const old = eventsSent('dialog').at(-1).dialog;
  opens('confirm');
  assert.deepEqual(await ask('dialog', { tab: 7, dialog: old, accept: true }), { ok: { accepted: null } });
});

test('what was kept is told also when the tab is let go', async () => {
  for (const end of [() => ask('release', { tab: 7 }), () => chrome.debugger.onDetach.fire({ tabId: 7 }, 'target_closed')]) {
    await ready();
    await ask('idle', { tab: 7 });
    opens('alert');
    assert.deepEqual(eventsSent('dialog'), []);
    await end();
    assert.equal(eventsSent('dialog').length, 1);
    attached.delete(7);
  }
});

test('what comes while the tab is let go is told too', async () => {
  await ready();
  answers['Fetch.disable'] = () => opens('alert');
  await ask('release', { tab: 7 });
  delete answers['Fetch.disable'];
  assert.equal(eventsSent('dialog').length, 1);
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

test('files go to the field that has asked for them, once Chrome lets the extension read any', async () => {
  await ready();
  begin();
  answers['DOM.resolveNode'] = ({ backendNodeId }) => ({ object: { objectId: `field ${backendNodeId}` } });
  happens(7, 'Page.fileChooserOpened', { frameId: 'main 7', mode: 'selectMultiple', backendNodeId: 5 });
  assert.equal(eventsSent('files')[0].takes, true);
  answers.isAllowedFileSchemeAccess = false;
  assert.deepEqual(await ask('wanted', { tab: 7 }), { error: 'no access' });
  delete answers.isAllowedFileSchemeAccess;
  const { ok } = await ask('wanted', { tab: 7 });
  assert.deepEqual({ ...ok, number: 0 }, { number: 0, several: true, page: 'https://a.example', site: 'https://a.example' });
  assert.deepEqual(await ask('give', { tab: 7, number: ok.number + 1, files: ['/a'] }), { error: 'changed' });
  assert.deepEqual(await ask('give', { tab: 7, number: ok.number, files: ['/a'] }), { ok: {} });
  const given = calls.filter(c => c.method === 'DOM.setFileInputFiles');
  assert.deepEqual(given.map(c => c.params), [{ files: ['/a'], objectId: 'field 5' }]);
  delete answers['DOM.resolveNode'];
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
  assert.deepEqual(eventsSent('files'), [{ event: 'files', tab: 7, takes: false }]);
  assert.deepEqual(await ask('wanted', { tab: 7 }), { ok: {} });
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
  // It cannot answer now, and what was found in it still counts.
  const { 'Page.getFrameTree': tree } = answers;
  answers['Page.getFrameTree'] = () => new Promise(() => {});
  const inTime = async () => {
    const started = Date.now();
    const all = await hide();
    assert.ok(Date.now() - started < 200);
    return all;
  };
  opens('alert');
  assert.deepEqual(await inTime(), [told, 'Saved']);
  happens(7, 'Page.javascriptDialogClosed', { result: true });
  answers['Page.getFrameTree'] = tree;
  page.secrets = null;
  assert.deepEqual(await hide(), [null, null], 'nobody knows what is secret');
  page.secrets = [];
  page.loader = 'next';
  assert.deepEqual(await hide(), [null, null], 'the page is another one');
  opens('alert');
  assert.deepEqual(await inTime(), [null, null]);
});

/** What is told while the page shows its next dialog. */
async function whileStuck(text, sites = ['https://a.example']) {
  const { 'Page.getFrameTree': tree } = answers;
  answers['Page.getFrameTree'] = () => new Promise(() => {});
  opens('alert');
  const { ok } = await ask('hide', { tab: 7, sites, page: 'first', texts: [text] });
  happens(7, 'Page.javascriptDialogClosed', { result: true });
  answers['Page.getFrameTree'] = tree;
  return ok[0];
}
test('what became secret after the last look is known from the next input on', async () => {
  for (const query of [{ focus: true }, { x: 50, y: 40 }]) {
    await ready();
    begin();
    page.loader = 'first';
    await ask('read', { tab: 7, sites: ['https://a.example'] });
    assert.equal(await whileStuck('Code 482913'), 'Code 482913');
    // The user types it.
    page.secrets = ['482913'];
    assert.ok((await aim(query)).ok.token);
    assert.ok(!(await whileStuck('Code 482913')).includes('482913'));
    page.secrets = null;
    await aim(query);
    assert.equal(await whileStuck('Code 482913'), null, 'nobody knows what is secret now');
  }
});
test('a page that is only busy is not told of from before', async t => {
  await ready();
  begin();
  page.loader = 'first';
  await ask('read', { tab: 7, sites: ['https://a.example'] });
  answers['Page.getFrameTree'] = () => new Promise(() => {});
  const work = ask('hide', { tab: 7, sites: ['https://a.example'], page: 'first', texts: ['Code 482913'] });
  const now = Date.now();
  t.mock.method(Date, 'now', () => now + 2000);
  assert.deepEqual((await work).ok, [null]);
});
test('the secrets of a page count whatever else is asked about', async () => {
  await ready();
  begin();
  page.loader = 'first';
  page.secrets = ['hunter22'];
  // With the questions switched off only the site of the file is named.
  const { ok } = await ask('hide', { tab: 7, sites: ['https://cdn.example'], page: 'first', texts: ['hunter22.txt'] });
  assert.ok(!ok[0].includes('hunter22'), ok[0]);
  assert.ok(!(await whileStuck('It is hunter22')).includes('hunter22'));
});
test('what is found in the next page is not taken for this one', async () => {
  await ready();
  begin();
  page.loader = 'first';
  page.secrets = ['hunter22'];
  const { 'Page.getFrameTree': tree } = answers;
  const hide = () => ask('hide', { tab: 7, sites: ['https://a.example'], page: 'first', texts: ['hunter22'] });
  await hide();
  page.secrets = [];
  let looks = 0;
  answers['Page.getFrameTree'] = () => {
    if (++looks > 1) page.loader = 'next';
    return tree();
  };
  assert.deepEqual((await hide()).ok, [null]);
  answers['Page.getFrameTree'] = tree;
  assert.ok(!(await whileStuck('It is hunter22')).includes('hunter22'));
});
test('a secret in the name of a download is found as Chrome writes it', async () => {
  await ready();
  begin();
  page.loader = 'first';
  page.secrets = ['ab/cd:ef99'];
  const { ok } = await ask('hide', { tab: 7, sites: ['https://a.example'], page: 'first', texts: ['key ab_cd_ef99.txt', 'ab/cd:ef99'] });
  assert.ok(ok.every(text => !text.includes('ef99')), ok);
});
