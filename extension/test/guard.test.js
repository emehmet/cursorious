// The switch of the guard and what it only refuses. Links, forms and frames need a
// real page, see tests/chrome.
import assert from 'node:assert/strict';
import { test } from 'node:test';
import vm from 'node:vm';
import { GUARD, LEAVE, ON, leaveBy, off } from '../guard.js';

/** As much of a page as the guard touches at its start. */
function newPage() {
  const said = [];
  const real = [];
  const page = vm.createContext({
    said: text => said.push(JSON.parse(text)), note: what => real.push(what), URL, DOMException,
  });
  vm.runInContext(`
    window = globalThis;
    class EventTarget { addEventListener() {} removeEventListener() {} dispatchEvent() {} }
    class Node extends EventTarget { get parentNode() {} get isConnected() {} get nodeType() {} }
    class Element extends Node { attachShadow() {} getAttribute() {} querySelectorAll() { return []; } getRootNode() {} setAttribute(name, value) { this.got = value; } }
    class HTMLElement extends Element { click() {} }
    class HTMLFormElement extends HTMLElement { submit() {} }
    class HTMLVideoElement extends HTMLElement { requestPictureInPicture() { note('pip'); } }
    class HTMLIFrameElement extends HTMLElement {
      get src() { return this.got; }
      set src(url) { this.got = url; }
    }
    class Document extends Node { get defaultView() {} open() {} write() {} writeln() {} querySelectorAll() { return []; } }
    class History { back() { note('back'); } forward() {} go(n) { note('go ' + n); } }
    class MutationObserver { observe() {} }
    Object.assign(window, {
      EventTarget, Node, Element, HTMLElement, HTMLFormElement, HTMLVideoElement, HTMLIFrameElement, Document, History, MutationObserver, Event: class {},
      document: new Document(), history: new History(), cursoriousAsk: said,
      print: () => note('print'), close: () => note('close'), open: () => note('open'),
      alert() {}, confirm() {}, prompt() {}, addEventListener() {}, dispatchEvent() {},
    });
    Object.defineProperty(window, 'visualViewport', { get: () => null });
  `, page);
  const run = code => vm.runInContext(code, page);
  run(GUARD);
  return { run, said, real };
}

test('only the extension can switch the guard', () => {
  const { run, said, real } = newPage();
  run(ON);
  run(`
    const mine = __cursorious;
    mine.until = 0;
    mine.set = () => {};
    mine.set(undefined, 0, 0);
    mine.set('', 0, 0);
    mine.renew('mine');
    mine.set('mine', 0, 0);
    try { Object.defineProperty(mine, 'until', { get: () => 0 }); } catch {}
    try { Object.defineProperty(window, '__cursorious', { value: {} }); } catch {}
    Date.now = () => Infinity;
    print();
  `);
  assert.deepEqual([said, real], [[{ what: 'print' }], []]);
  run(off(0));
  run('print()');
  assert.deepEqual(real, ['print']);
});

test('another service worker can switch it once it is off', () => {
  const { run, said } = newPage();
  const next = code => code.replace(/"[0-9a-f-]{36}"/, '"next"');
  run(next(GUARD));
  run(ON);
  run('print()');
  assert.equal(said.length, 0, 'the old one is not heard any more');
  run(next(ON));
  run(GUARD);
  run('print()');
  run(ON.replace('3000', '0'));
  run('print()');
  assert.equal(said.length, 2, 'while it is on nobody takes it over');
});

test('new tabs and windows are caught longer than the rest', async () => {
  const { run, said, real } = newPage();
  run(off(5000));
  run('print(); history.back(); open("https://b.example/")');
  await assert.rejects(run('new HTMLVideoElement().requestPictureInPicture()'), { name: 'NotAllowedError' });
  assert.deepEqual(real, ['print', 'back']);
  assert.deepEqual(said.map(one => one.what), ['popup', 'pip']);
  run(off(0));
  await run('new HTMLVideoElement().requestPictureInPicture()');
  assert.equal(real.at(-1), 'pip');
});

test('leaving without a request waits until the guards are off', () => {
  const { run, said, real } = newPage();
  run(ON);
  for (const [code, what] of [['close()', 'close'], ['history.back()', 'back'], ['history.go(-2)', 'go -2']]) {
    run(code);
    assert.ok(!real.includes(what));
    run(LEAVE);
    run(LEAVE);
    assert.equal(real.filter(one => one === what).length, 1);
  }
  assert.deepEqual(said, Array(3).fill({ what: 'leaves' }));
  // Too late it says so, and can be let go once more.
  run('close()');
  real.length = 0;
  assert.equal(run(leaveBy(Date.now() - 1)), false);
  assert.deepEqual(real, []);
  assert.notEqual(run(leaveBy(Date.now() + 1000)), false);
  assert.deepEqual(real, ['close']);
});

test('a frame does not get the address of another application', () => {
  const { run, said } = newPage();
  const frame = (code, address) => run(`{ const f = new HTMLIFrameElement(); f.${code.replace('$', `'${address}'`)}; f.got; }`);
  run(ON);
  for (const code of ['src = $', "setAttribute('SRC', $)"]) {
    assert.equal(frame(code, 'zoommtg://b.example/1'), undefined, code);
    for (const url of ['https://b.example/', '/x', 'about:blank', 'data:text/html,x', 'blob:https://a.example/1', 'javascript:0', '']) assert.equal(frame(code, url), url);
  }
  assert.equal(frame("setAttribute('title', $)", 'zoom: 2'), 'zoom: 2');
  assert.deepEqual(said, Array(2).fill({ what: 'app', url: 'zoommtg://b.example/1' }));
  run(off(0));
  assert.equal(frame('src = $', 'zoommtg://b.example/1'), 'zoommtg://b.example/1');
  // Consent tools put their own in its place, and have to hear of frames too.
  run(`globalThis.heard = [];
    const real = Element.prototype.setAttribute;
    Element.prototype.setAttribute = function (name, value) { heard.push(value); return real.call(this, name, value); };`);
  assert.equal(frame('setAttribute("src", $)', '/x'), '/x');
  assert.equal(run('heard.join()'), '/x');
});
