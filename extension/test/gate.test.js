// The gate alone, in a page of a few elements that behaves like Chrome when it
// gets input. What Chrome really does is measured in tests/chrome/typed.js.
import assert from 'node:assert/strict';
import { test } from 'node:test';

const { gate, HOLD = 0 } = await import(process.env.GATE ?? '../gate.js');

class Listens {
  all = [];
  addEventListener(type, f) {
    if (!this.all.some(one => one.type === type && one.f === f)) this.all.push({ type, f });
  }
  hears(event) {
    for (const { type, f } of this.all) if (type === event.type && !event.isStopped) f(event);
  }
  dispatchEvent(event) {
    this.hears(event);
  }
}
class Node extends Listens {
  get parentNode() {
    return this.parent ?? null;
  }
}
class Element extends Node {}
class HTMLElement extends Element {
  constructor(root, parent = null, { shadow = null, isEdited = false, ...more } = {}) {
    super();
    Object.assign(this, { root, parent, shadow, isEdited, value: '', ...more });
  }
  focus() {
    chrome.focus(this);
  }
  blur() {
    chrome.focus(chrome.body);
  }
}
class HTMLInputElement extends HTMLElement {}
class ShadowRoot extends Listens {
  active = null;
  constructor(host) {
    super();
    this.host = host;
  }
  getSelection = () => ({ anchorNode: this.at ?? null });
}
Object.assign(globalThis, { Node, Element, HTMLElement, HTMLInputElement, HTMLTextAreaElement: class {}, HTMLSelectElement: class {}, ShadowRoot });
globalThis.InputEvent = class {};
/** What Chrome tells of the document itself. */
let changes;
globalThis.MutationObserver = class {
  constructor(f) {
    changes = f;
  }
  observe() {}
};

const document = { active: null, hit: null };
let window;
const own = node => node.root === document;
const hostOf = node => (own(node) ? null : node.root.host);
/** Who hears of something at this node, from the outside in, and what it is called there. */
const pathOf = node => {
  const path = [];
  for (let one = node; one; one = one.parent ?? hostOf(one)) {
    path.push(one);
    if (!one.parent && one.root instanceof ShadowRoot) path.push(one.root);
  }
  return path;
};
const topmost = node => (own(node) ? node : topmost(hostOf(node)));

const said = [];
/** What Chrome does. `onPage` is what the page does when it hears of an event. */
const chrome = {
  onPage: () => {},
  isPassive: false,
  send(type, node, more = {}) {
    const event = Object.assign(new InputEvent(), {
      type, isTrusted: true, timeStamp: performance.now(), detail: 0, eventPhase: 1, defaultPrevented: false, isStopped: false,
      target: topmost(node),
      composedPath: () => pathOf(topmost(node)),
      preventDefault: () => chrome.isPassive || (event.defaultPrevented = true),
      stopImmediatePropagation: () => (event.isStopped = true),
      ...more,
    });
    window.hears(event);
    if (!event.isStopped) {
      chrome.isPassive = !!chrome.promises;
      chrome.onPage(event);
      chrome.isPassive = false;
    }
    event.eventPhase = 0;
    return !event.defaultPrevented;
  },
  focused: () => {
    let node = document.active;
    for (let root = node.shadow; root?.active; root = node.shadow) node = root.active;
    return node;
  },
  focus(node) {
    const before = chrome.focused();
    const event = { type: 'blur', isTrusted: true, target: before };
    // Nobody outside hears of what only moves inside of a shadow root.
    const outside = pathOf(node);
    const hearing = pathOf(before).filter(one => one instanceof ShadowRoot).filter(one => !outside.includes(one) || one === before.root);
    chrome.moving = node;
    if (before === node) return;
    if (topmost(before) !== topmost(node)) window.hears(event);
    hearing.forEach(root => root.hears(event));
    if (chrome.moving !== node) return;
    for (let one = node; one; one = hostOf(one)) one.root.active = one;
    if (node.shadow) node.shadow.active = null;
    document.at = own(node) ? node : hostOf(node).parent ?? {};
    const focused = { type: 'focus', isTrusted: true, target: node, composedPath: () => pathOf(topmost(node)) };
    pathOf(node).filter(one => one instanceof ShadowRoot).forEach(root => root.hears(focused));
    window.hears(focused);
  },
  /** As `Input.insertText` does it: it writes where the keyboard is at the end. */
  write(text) {
    // One that draws its text itself hears of nothing before. Measured.
    if (chrome.focused().context) {
      chrome.focused().value += text;
      return chrome.focused().context.hears({ type: 'textupdate', isTrusted: true });
    }
    for (const type of ['beforeinput', 'textInput']) if (!chrome.send(type, chrome.focused())) return;
    const node = chrome.focused();
    node.value += text;
    chrome.send('input', node);
  },
  type(text) {
    if (chrome.send('keydown', chrome.focused()) && chrome.send('keypress', chrome.focused())) chrome.write(text);
    chrome.send('keyup', chrome.focused());
  },
};

const later = (work, ms) => setTimeout(work, ms).unref();

function page() {
  window = new Listens();
  window.top = window;
  window.visualViewport = new Listens();
  window.getSelection = () => ({ anchorNode: document.at });
  said.length = 0;
  Object.assign(chrome, { onPage: () => {}, promises: false });
  const world = { cursoriousArrived: text => said.push(JSON.parse(text)) };
  const contains = (one, other) => !!other && (one === other || contains(one, other.parent));
  const dom = () => ({
    rootOf: node => node.root, activeOf: root => root.active, hitIn: root => root.hit ?? null, contains,
    shadowOf: node => (node.shadow?.isOpen ? node.shadow : null), editedOf: node => node.isEdited, contextOf: node => node.context ?? null, bodyOf: root => root.body ?? null, topOf: root => root.top ?? null,
  });
  // Every page has a world of its own.
  const names = ['globalThis', 'window', 'document', 'setTimeout', 'dom', 'hold'];
  const state = new Function(...names, `return (${gate})(dom, hold)`)(world, window, document, later, dom, HOLD);
  const body = (chrome.body = new HTMLElement(document));
  document.active = body;
  return {
    state, body,
    field: (parent = body, type = 'text') => new HTMLInputElement(parent.root ?? parent, parent.root ? parent : null, { type }),
    editor: () => new HTMLElement(document, body, { isEdited: true }),
    /** Something with a shadow root, and a field in it. */
    inside: (parent, isOpen, type = 'password') => {
      const host = parent.isEdited && parent.isHost ? parent : new HTMLElement(document, parent, { isEdited: true });
      host.shadow = Object.assign(new ShadowRoot(host), { isOpen });
      return new HTMLInputElement(host.shadow, null, { type });
    },
  };
}
/** Shuts it for an input, names the node and acts. Gives what was said at the end. */
let numbers = 0;
function during(state, kind, node, act, inside = null) {
  const number = ++numbers;
  state.shut(number, kind);
  if (node) assert.equal(state.expect(number, node, inside), true);
  act();
  const mine = said.filter(one => one.number === number);
  const isThere = state.isThere?.(number);
  state.open(number);
  return mine.length ? !mine.some(one => !one.isRight) && (kind !== 'text' || mine.at(-1).isWritten || isThere) : null;
}

const PHASES = ['keydown', 'keypress', 'beforeinput', 'textInput'];
const KINDS = { text: () => chrome.write('geheim'), key: () => chrome.type('a') };

for (const [kind, act] of Object.entries(KINDS)) {
  test(`no ${kind} follows the keyboard into a password, whenever it goes there`, () => {
    for (const where of ['beside the editor', 'in the editor', 'in an open root', 'in a closed root', 'from a field', 'from a field in the same root']) {
      for (const promises of [false, true]) {
        for (const phase of kind === 'text' ? PHASES.slice(2) : PHASES) {
          const { state, body, field, editor, inside } = page();
          let own = where.startsWith('from') ? field() : editor();
          let password = where.startsWith('in a') ? inside(own, where === 'in an open root') : field(where === 'in the editor' ? own : body, 'password');
          if (where === 'from a field in the same root') {
            password = inside(body, false);
            own = field(password.root);
          }
          chrome.focus(own);
          chrome.promises = promises;
          chrome.onPage = ({ type }) => type === phase && chrome.focus(password);
          const isSure = during(state, kind, own, act);
          const what = `${where}, ${phase}${promises ? ', promises not to prevent' : ''}`;
          assert.equal(password.value, '', what);
          assert.equal(isSure, false, what);
        }
      }
    }
  });
}

test('nor does one that was there before the input', () => {
  for (const isOpen of [true, false]) {
    const { state, editor, inside } = page();
    const own = editor();
    own.isHost = true;
    const password = inside(own, isOpen);
    chrome.focus(own);
    const isSure = during(state, 'text', own, () => {
      chrome.focus(password);
      chrome.write('geheim');
    }, own.shadow);
    assert.deepEqual([password.value, isSure], ['', false]);
  }
});

test('a shadow root that comes only then gets nothing before the page writes', () => {
  const { state, editor, inside } = page();
  const own = editor();
  own.isHost = true;
  chrome.focus(own);
  let password;
  chrome.onPage = ({ type }) => {
    if (type !== 'beforeinput') return;
    password = inside(own, false);
    chrome.focus(password);
  };
  assert.equal(during(state, 'text', own, () => chrome.write('geheim')), false);
  assert.equal(password.value, '');
});

test('a field that becomes a password gets nothing any more', () => {
  const { state, field } = page();
  const own = field();
  chrome.focus(own);
  chrome.onPage = ({ type }) => type === 'beforeinput' && (own.type = 'password');
  assert.equal(during(state, 'text', own, () => chrome.write('geheim')), false);
  assert.equal(own.value, '');
});

test('one that draws its text itself gets it, and no other one', () => {
  const { state, body, field } = page();
  const drawn = () => new HTMLElement(document, body, { context: new Listens() });
  const [own, other] = [drawn(), drawn()];
  chrome.focus(own);
  assert.equal(during(state, 'text', own, () => chrome.write('Ada')), true);
  assert.equal(own.value, 'Ada');
  for (const node of [own, field(), null]) {
    chrome.focus(node ?? body);
    const isSure = during(state, 'text', node, () => {
      chrome.focus(other);
      chrome.write('geheim');
    });
    assert.deepEqual([other.value, isSure], ['', false]);
  }
  // Without an input it is the page's own affair.
  chrome.focus(other);
  assert.equal(chrome.focused(), other);
});

test('what a field does with a text is its own affair', () => {
  for (const [what, script] of [
    ['nothing', () => {}],
    ['changes it', (event, own) => event.type === 'input' && (own.value = '1,234')],
    ['empties itself', (event, own) => event.type === 'input' && (own.value = '')],
    ['sends the keyboard on', (event, own, next) => event.type === 'input' && chrome.focus(next)],
    ['writes it itself and sends the keyboard on', (event, own, next) => {
      if (event.type !== 'beforeinput') return;
      event.preventDefault();
      own.value += 'x';
      chrome.focus(next);
    }],
  ]) {
    for (const [kind, act] of Object.entries(KINDS)) {
      const { state, field } = page();
      const [own, next] = [field(), field()];
      chrome.focus(own);
      chrome.onPage = event => script(event, own, next);
      assert.equal(during(state, kind, own, act), true, `${what}, ${kind}`);
      assert.equal(next.value, '');
    }
  }
});

test('what can only be the user’s goes on everywhere', () => {
  for (const isNamed of [true, false]) {
    const { state, field } = page();
    const [own, other] = [field(), field()];
    chrome.focus(other);
    const heard = [];
    chrome.onPage = ({ type, detail }) => heard.push(`${type}${detail || ''}`);
    document.hit = other;
    during(state, 'press', isNamed && own, () => chrome.type('a'));
    assert.deepEqual(heard.splice(0), ['keydown', 'keypress', 'beforeinput', 'textInput', 'input', 'keyup']);
    assert.equal(other.value, 'a');
    for (const kind of ['key', 'text']) {
      during(state, kind, isNamed && own, () => {
        for (const type of ['pointermove', 'pointerdown', 'pointerup']) chrome.send(type, other);
        chrome.send('click', other, { detail: 1 });
        // This one comes of a key, for example one that a button has for itself.
        chrome.send('click', other);
      });
      assert.deepEqual(heard.splice(0), ['pointermove', 'pointerdown', 'pointerup', 'click1']);
    }
    during(state, 'press', isNamed && own, () => chrome.send('pointerdown', other));
    assert.deepEqual(heard, []);
  }
});

test('what is let go because of a stop completes no press', () => {
  const { state, field } = page();
  const own = field();
  chrome.focus(own);
  const heard = [];
  chrome.onPage = ({ type }) => heard.push(type);
  const press = at => () => {
    for (const type of ['pointerdown', 'mousedown']) chrome.send(type, own, { clientX: 5, clientY: 5 });
    for (const type of ['pointerup', 'mouseup', 'click']) chrome.send(type, own, { ...at, detail: 1 });
  };
  during(state, 'press', own, press({ clientX: 5, clientY: 5 }));
  assert.deepEqual(heard.splice(0), ['pointerdown', 'mousedown', 'pointerup', 'mouseup', 'click']);
  // The page hears that the button is up, but of no click.
  // As it comes in a page at 500 %.
  during(state, 'press', own, press({ clientX: -6000, clientY: -5800 }));
  assert.deepEqual(heard.splice(0), ['pointerdown', 'mousedown', 'pointerup', 'mouseup']);
  during(state, 'key', own, () => {
    chrome.send('keydown', own);
    const all = { ctrlKey: true, altKey: true, metaKey: true, shiftKey: true };
    assert.equal(chrome.send('keyup', own, all), false, 'a button does nothing then');
  });
  assert.deepEqual(heard, ['keydown']);
});

test('Chrome opens no tab and no menu for a click of the agent, and the user keeps theirs', () => {
  const { state, body } = page();
  const at = { clientX: 5, clientY: 5, detail: 1 };
  const node = localName => new HTMLElement(document, body, { localName });
  const click = (own, more, type = 'click') => {
    document.hit = own;
    let goesOn;
    during(state, 'press', own, () => {
      for (const one of ['pointerdown', 'mousedown', 'pointerup', 'mouseup']) chrome.send(one, own, { ...at, ...more });
      goesOn = chrome.send(type, own, { ...at, ...more });
    });
    return goesOn;
  };
  const link = node('a');
  const inLink = new HTMLElement(document, link, { localName: 'span' });
  for (const own of [link, inLink, node('button')]) {
    for (const more of [{ metaKey: true }, { shiftKey: true }]) assert.equal(click(own, more), false, own.localName);
    assert.equal(click(own, {}), true, own.localName);
  }
  assert.equal(click(node('div'), { metaKey: true }), true);
  assert.equal(click(node('div'), {}, 'contextmenu'), false);
  // Long after the input.
  const later = { ...at, timeStamp: performance.now() + 60000 };
  assert.equal(chrome.send('click', link, { ...later, metaKey: true }), true);
  assert.equal(chrome.send('contextmenu', link, later), true);
});

test('Return in a field presses the button of its form', () => {
  const { state, field } = page();
  const [own, button, other] = [field(), field(), field()];
  own.form = button.form = {};
  chrome.focus(own);
  const heard = [];
  chrome.onPage = ({ type, target }) => type === 'click' && heard.push(target);
  assert.equal(during(state, 'key', own, () => {
    chrome.send('keydown', own);
    chrome.send('click', button);
  }), true);
  during(state, 'key', own, () => chrome.send('click', other));
  assert.deepEqual(heard, [button]);
});

test('a character is not written once its field has gone', () => {
  const { state, field } = page();
  const [own, password] = [field(), field(document, 'password')];
  chrome.focus(own);
  let pressed;
  chrome.onPage = event => {
    if (event.type !== 'keypress') return;
    pressed = event;
    chrome.focus(password);
  };
  // Measured: of a field that the page has removed Chrome tells nothing after this, and writes.
  const write = () => chrome.send('keypress', own, { key: 'a' }) && (chrome.focused().value += 'a');
  assert.equal(during(state, 'key', own, () => (chrome.send('keydown', own, { key: 'a' }), write())), false);
  assert.deepEqual([pressed.defaultPrevented, password.value], [true, '']);
});

test('Return that moves the keyboard on has arrived, and does nothing there', () => {
  for (const phase of ['keydown', 'keypress']) {
    const { state, field } = page();
    const [own, next] = [field(), field()];
    chrome.focus(own);
    const heard = [];
    chrome.onPage = ({ type }) => {
      if (chrome.focused() === next) heard.push(type);
      if (type === phase) chrome.focus(next);
    };
    const enter = () => {
      for (const type of ['keydown', 'keypress', 'beforeinput']) chrome.send(type, chrome.focused(), { key: 'Enter' });
      chrome.send('keyup', chrome.focused(), { key: 'Enter' });
    };
    assert.equal(during(state, 'key', own, enter), true, phase);
    assert.deepEqual(heard, [], phase);
    assert.equal(during(state, 'key', own, enter), false, 'it was elsewhere before');
  }
});

test('the keyboard of the whole page may go to its body', () => {
  const { state, body } = page();
  const top = new HTMLElement(document, null, { isEdited: true });
  Object.assign(body, { parent: top, isEdited: true });
  Object.assign(document, { top, body });
  chrome.focus(top);
  chrome.onPage = ({ type }) => type === 'input' && chrome.focus(body);
  assert.equal(during(state, 'text', top, () => {
    for (const type of ['beforeinput', 'textInput']) chrome.send(type, top);
    chrome.focus(body);
    chrome.send('input', body);
  }), true);
  Object.assign(document, { top: null, body: null });
});

test('a picture with the name of a method does not make the gate hang', () => {
  const { state, field } = page();
  const [own, other] = [field(), field()];
  document.host = field();
  chrome.focus(other);
  assert.equal(during(state, 'text', own, () => chrome.write('x')), false);
  delete document.host;
});

/** As `document.open` does it. `listens` is what the page adds before anybody else can. */
const TOLD = {
  'by the guard': () => window.visualViewport.dispatchEvent(new Event('cursorious')),
  'by Chrome': () => changes(),
};
const reopen = (tell, listens = () => {}) => {
  window.all = [];
  listens();
  tell();
};

test('a document that is opened anew has its gate at once', () => {
  for (const [how, tell] of Object.entries(TOLD)) {
    for (const [kind, act] of Object.entries({ ...KINDS, press: () => chrome.send('pointerdown', chrome.focused()) })) {
      // Before the input it is a page like any other.
      const { state, field } = page();
      const own = field();
      chrome.focus(own);
      document.hit = own;
      reopen(tell);
      const other = field();
      chrome.focus(other);
      assert.equal(during(state, kind, own, act), false, `${kind}, ${how}`);
      assert.equal(other.value, '');
      chrome.focus(own);
      assert.equal(during(state, kind, own, act), true, `${kind}, ${how}`);

      // After the look nothing of it counts any more.
      state.shut(++numbers, kind);
      reopen(tell);
      assert.ok(!state.stays(numbers));
      assert.equal(state.expect(numbers, own, null), false);
      state.open(numbers);
      const heard = [];
      own.value = '';
      const isSure = during(state, kind, own, () => {
        reopen(tell);
        chrome.onPage = ({ type }) => heard.push(type);
        act();
      });
      assert.deepEqual([isSure, own.value, heard], [false, '', []], `${kind}, ${how}`);
    }
  }
});

test('one that a press itself opens anew has got it', () => {
  const { state, field } = page();
  const own = field();
  chrome.focus(own);
  chrome.onPage = ({ type }) => type === 'click' && reopen(TOLD['by the guard']);
  assert.equal(during(state, 'key', own, () => {
    chrome.send('keydown', own);
    chrome.send('click', own);
    chrome.send('keyup', own);
  }), true);
});

test('a page is not left before an input that is on its way is here', async () => {
  const { state, field } = page();
  const own = field();
  chrome.focus(own);
  const leave = (isTrusted = true) => {
    const from = performance.now();
    window.hears({ type: 'beforeunload', isTrusted });
    return performance.now() - from;
  };
  // Nothing is on its way.
  assert.ok(leave() < HOLD / 2);
  assert.equal(state.shut(1000, 'key'), 0, 'it is just being left');
  state.open(1000);
  await new Promise(done => setTimeout(done, 60));
  const since = state.shut(1001, 'key');
  assert.ok(since > 0 && since < 1000, since);
  assert.ok(state.stays(1001) && state.expect(1001, own, null));
  // Only asked by a script what would happen, as the guard does.
  assert.ok(leave(false) < HOLD / 2);
  assert.ok(state.stays(1001));
  const time = leave();
  assert.ok(time >= HOLD && time < HOLD * 3, time);
  assert.ok(!state.stays(1001));
  state.open(1001);
  // Also when the page has just taken away all that listens.
  state.shut(1003, 'key');
  reopen(TOLD['by the guard']);
  assert.ok(leave() >= HOLD);
  state.open(1003);
  // Once it is here nobody waits.
  state.shut(1002, 'key');
  state.expect(1002, own, null);
  chrome.send('keydown', own);
  assert.ok(leave() < HOLD / 2);
  state.open(1002);
});

test('Chrome keeps no page for going back while the tab is attached, also the second time', () => {
  let kept = 0;
  globalThis.RTCPeerConnection = class {
    constructor() {
      kept++;
    }
    addIceCandidate = async () => {};
    close = () => kept--;
  };
  try {
    const { state } = page();
    assert.equal(kept, 1);
    state.free();
    // What still comes while the tab is let go, and what the page does later.
    state.open(1);
    state.listen();
    assert.equal(kept, 0);
    for (let i = 0; i < 2; i++) state.stay();
    assert.equal(kept, 1);
    state.free();
    assert.equal(kept, 0);
  } finally {
    delete globalThis.RTCPeerConnection;
  }
});
