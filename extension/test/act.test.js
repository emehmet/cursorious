import assert from 'node:assert/strict';
import { test } from 'node:test';
import { keyOf } from '../keys.js';
import { ask, calls, methods, start } from './fake.js';
import { SITE, aim, begin, page } from './page.js';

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
  const { token, point, ...told } = ok;
  assert.ok(token);
  assert.deepEqual(point, [50, 40]);
  assert.deepEqual(told, {
    page: SITE, site: SITE, under: null, role: 'Button', name: 'Save', text: 'Save',
    around: [['Link', 'More'], ['Link', 'Read more'], ['Label', ''], ['Label', 'City']],
    submits: true, search: false, secret: false, secret_form: false, editable: false, canvas: false,
    href: 'https://b.example/', download: false, would_ask: false, opens: null, takes: 'text',
  });
  assert.deepEqual(inputs(), [], 'the pointer goes there, and nothing is pressed');
});

test('what cannot be found out is left out', async () => {
  await open();
  Object.assign(page, { marks: null, around: [['button', 'x']], leaves: true });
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
  for (const [arrives, marks, last] of [[false, [false, false], [-1, -1]], [null, [false, false], [-1, -1]], [true, null, [50, 40]]]) {
    await open();
    Object.assign(page, { arrives, marks });
    const { ok } = await aim();
    assert.deepEqual(await ask('press', { tab: 7, aim: ok.token, count: 2 }), { ok: { sure: false } });
    assert.deepEqual(inputs().map(p => p.type), ['mousePressed', 'mouseReleased']);
    assert.deepEqual([inputs()[1].x, inputs()[1].y], last, 'nothing else is let go on');
  }
});

test('text goes only where the keyboard was', async () => {
  await open();
  Object.assign(page.facts, { isInput: true, editable: true });
  const { ok } = await aim({ focus: true });
  const insert = text => ask('insert', { tab: 7, aim: ok.token, text });
  assert.deepEqual(await insert('Ada'), { ok: {} });
  // Suggestions are no other field.
  Object.assign(page, { item: 8, name: 'Ada Lovelace' });
  assert.deepEqual(await insert(' L'), { ok: {} });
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

test('a field is filled in parts, each after a look at the keyboard', async () => {
  await open();
  Object.assign(page.facts, { isInput: true, editable: true });
  const set = async text => ask('set', { tab: 7, aim: (await aim({ ...REF, fill: true })).ok.token, text });
  const text = `${'x'.repeat(199)}😀${'y'.repeat(250)}`;
  assert.deepEqual(await set(text), { ok: { value: text } });
  assert.deepEqual(inputs().map(p => p.text.length), [199, 200, 52]);
  let looks = 0;
  page.value = '';
  page.asked = name => name === 'hasKeyboard' && ++looks === 3 && (page.keyboard = false);
  assert.deepEqual(await set(text), { error: 'changed' });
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
  assert.deepEqual(inputs(), []);
});

test('scroll turns lines into pixels', async () => {
  await open();
  await ask('scroll', { tab: 7, x: 5, y: 6, lines: 3 });
  assert.deepEqual(inputs(), [{ type: 'mouseWheel', x: 5, y: 6, deltaX: 0, deltaY: 120 }]);
  assert.ok((await ask('scroll', { tab: 7, x: 5, y: 6 })).error);
  assert.equal(inputs().length, 1);
});
