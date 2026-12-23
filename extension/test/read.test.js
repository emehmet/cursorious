import assert from 'node:assert/strict';
import { test } from 'node:test';
import { answers, ask, calls, happens, hold, start, tabs, until } from './fake.js';
import { boxesOf, compact } from '../read.js';

const LIMITS = { controls: 600, texts: 2000, characters: 30_000, areas: 40 };
const VIEW = [0, 0, 1000, 800];

/** The answer of `DOMSnapshot.captureSnapshot` for one document per frame. */
function snapshot(frames) {
  const strings = [];
  const at = text => {
    const found = strings.indexOf(text);
    return found < 0 ? strings.push(text) - 1 : found;
  };
  const documents = Object.entries(frames).map(([frame, { nodes, scroll = [0, 0] }]) => {
    const rare = key => {
      const all = nodes.map((n, i) => [i, n[key]]).filter(([, value]) => value !== undefined);
      return { index: all.map(([i]) => i), value: all.map(([, value]) => at(value)) };
    };
    const shown = nodes.map((n, i) => [i, n]).filter(([, n]) => n.bounds);
    return {
      frameId: at(frame), scrollOffsetX: scroll[0], scrollOffsetY: scroll[1],
      nodes: {
        backendNodeId: nodes.map(n => n.id),
        nodeName: nodes.map(n => at(n.tag ?? 'DIV')),
        nodeValue: nodes.map(n => (n.text === undefined ? -1 : at(n.text))),
        attributes: nodes.map(n => Object.entries(n.attributes ?? {}).flat().map(at)),
        inputValue: rare('input'), textValue: rare('area'),
      },
      layout: {
        nodeIndex: shown.map(([i]) => i),
        bounds: shown.map(([, n]) => n.bounds),
        styles: shown.map(([, n]) => [at(n.security ?? 'none')]),
      },
    };
  });
  return { documents, strings };
}
/** Nodes of the accessibility tree, from nested `[role, name, id, more, children]`. */
function tree(...roots) {
  const all = [];
  const add = ([role, name, id, { value, ignored = false, ...properties } = {}, children = []], parentId) => {
    const nodeId = String(all.length + 1);
    const node = {
      nodeId, parentId, ignored, backendDOMNodeId: id, role: { value: role }, name: { value: name },
      value: value === undefined ? undefined : { value },
      properties: Object.entries(properties).map(([key, v]) => ({ name: key, value: { value: v } })),
    };
    all.push(node);
    node.childIds = children.map(child => add(child, nodeId));
    return nodeId;
  };
  roots.forEach(root => add(root));
  return all;
}
const PLACE = { x: 0, y: 0, scale: [1, 1] };
const short = (nodes, ax, { marked = [], limits = LIMITS, ratio = 1 } = {}) => {
  const boxes = boxesOf(snapshot({ f: { nodes } }), 'f', PLACE, ratio, marked && new Set(marked));
  return compact(new Map([['f', ax]]), new Map([['f', boxes]]), new Map([['f', VIEW]]), limits);
};
const names = list => list.map(item => item.name);

test('names meet their boxes', () => {
  const shot = snapshot({
    other: { nodes: [{ id: 2, bounds: [9, 9, 9, 9] }] },
    f: { scroll: [0, 200], nodes: [{ id: 2, bounds: [100, 300, 50, 20] }, { id: 3, bounds: [0, 200, 10, 10], text: 'Total' }] },
  });
  const boxes = boxesOf(shot, 'f', { x: 10, y: 20, scale: [2, 2] }, 2, new Set());
  const ax = tree(['RootWebArea', 'Page', 1, {}, [['button', 'Save', 2, { disabled: true }], ['StaticText', ' Total ', 3]]]);
  const page = compact(new Map([['f', ax]]), new Map([['f', boxes]]), new Map([['f', VIEW]]), LIMITS);
  assert.deepEqual(page, {
    controls: [{ ref: 'f:2', role: 'Button', name: 'Save', value: null, rect: [110, 120, 50, 20], enabled: false, secret: false }],
    texts: [{ ref: 'f:3', role: 'StaticText', name: 'Total', value: null, rect: [10, 20, 10, 10], enabled: true, secret: false }],
    areas: [], left_out: 0,
  });
});

test('controls are named and valued as in windows', () => {
  const all = [
    ['textbox', 'Name', { value: 'Ada', editable: 'plaintext' }, 'TextField', 'Ada'],
    ['textbox', 'Note', { value: '', multiline: true }, 'TextArea', ''],
    ['combobox', 'Country', { value: 'Peru' }, 'PopUpButton', 'Peru'],
    ['combobox', 'City', { value: 'Lima', editable: 'plaintext' }, 'ComboBox', 'Lima'],
    ['checkbox', 'News', { checked: 'true' }, 'CheckBox', 'on'],
    ['switch', 'Dark', { checked: 'false' }, 'CheckBox', 'off'],
    ['tab', 'First', { selected: true }, 'RadioButton', 'on'],
    ['button', 'Bold', { pressed: 'true' }, 'Button', 'on'],
    ['slider', 'Volume', { value: 7 }, 'Slider', '7'],
    ['link', 'Home', {}, 'Link', null],
    ['image', 'Logo', {}, 'Image', null],
  ];
  const { controls } = short(all.map((_, i) => ({ id: i })), tree(...all.map(([role, name, more], i) => [role, name, i, more])));
  assert.deepEqual(controls.map(c => [c.name, c.role, c.value]), all.map(([, name, , role, value]) => [name, role, value]));
});

test('what a control already says is no text of its own', () => {
  const nodes = [1, 2, 3, 4, 5, 6, 7, 8, 9].map(id => ({ id, bounds: [0, 0, 9, 9] }));
  const { controls, texts, areas } = short(nodes, tree(
    ['button', 'Next', 1, {}, [['StaticText', 'Next', 2], ['StaticText', 'Sil', 3]]],
    ['combobox', 'Country', 4, { value: 'Peru' }, [['MenuListPopup', '', 99, {}, [['option', 'Norway', 5]]]]],
    // Something Chrome draws itself, which the snapshot does not know, around something of the page.
    ['none', '', 98, { ignored: true }, [['StaticText', 'Details', 6], ['StaticText', 'Unknown', 97]]],
    ['navigation', 'Main menu', 7],
    // The application shows only the beginning of such a name.
    ['link', `${'x'.repeat(200)} Price`, 8, {}, [['StaticText', 'Price', 9]]],
  ));
  assert.deepEqual([names(controls).slice(0, 2), names(texts), names(areas)], [['Next', 'Country'], ['Sil', 'Details', 'Price'], ['Main menu']]);
});

test('what is in view comes first', () => {
  const nodes = [[1, 2000], [2, 10], [3, -50], [4, 700]].map(([id, y]) => ({ id, bounds: [0, y, 10, 10] }));
  const ax = tree(...nodes.map(({ id }) => ['button', `b${id}`, id]), ...nodes.map(({ id }) => ['StaticText', `t${id}`, id]));
  const page = short(nodes, ax);
  assert.deepEqual(names(page.controls), ['b2', 'b4', 'b1', 'b3']);
  assert.deepEqual(names(page.texts), ['t2', 't4', 't1', 't3']);
  assert.deepEqual(names(short(nodes, ax, { limits: { ...LIMITS, controls: 2 } }).controls), ['b2', 'b4']);
});

test('a large page is cut and says so', () => {
  const nodes = [];
  const ax = [];
  for (let id = 1; id <= 40_000; id++) {
    nodes.push({ id, bounds: [0, id, 10, 10] });
    ax.push(id % 2 ? ['button', `Button ${id}`, id] : ['StaticText', `${id} `.padEnd(100, 'x'), id]);
  }
  const started = Date.now();
  const page = short(nodes, tree(...ax));
  assert.equal(page.controls.length, 600);
  assert.equal(page.texts.length, 300);
  assert.equal(page.left_out, 40_000 - 900);
  assert.ok(Date.now() - started < 2000);
  // Neither one endless name nor very many short texts.
  const long = short([{ id: 1 }, { id: 2 }], tree(['button', 'x'.repeat(1e6), 1], ['StaticText', 'y'.repeat(1e6), 2]));
  assert.ok(JSON.stringify(long).length < 6000);
  const many = short(nodes, tree(...nodes.map(({ id }) => ['StaticText', 'z', id])));
  assert.deepEqual([many.texts.length, many.left_out], [2000, 38_000]);
});

test('a deep page does not end the reading', () => {
  let node = ['StaticText', 'Bottom', 1];
  const all = tree(node);
  for (let i = 2; i < 50_000; i++) {
    all.at(-1).parentId = String(i);
    all.push({ nodeId: String(i), role: { value: 'generic' }, ignored: false, childIds: [String(i - 1)] });
  }
  const { texts } = compact(new Map([['f', all]]), new Map([['f', boxesOf(snapshot({ f: { nodes: [{ id: 1 }] } }), 'f', PLACE, 1, new Set())]]), new Map([['f', VIEW]]), LIMITS);
  assert.deepEqual(names(texts), ['Bottom']);
});

const SECRET = 'hunter-one';
/** A field with this value, and what repeats it. */
const withField = (field, more) => {
  const nodes = [
    { id: 1, bounds: [0, 0, 9, 9], input: SECRET, ...field },
    { id: 2, bounds: [0, 0, 9, 9], text: SECRET }, { id: 3 }, { id: 4 }, { id: 5 }, { id: 6 },
  ];
  return short(nodes, tree(
    ['textbox', 'Field', 1, { value: SECRET, editable: 'plaintext' }, [
      ['generic', '', 90, {}, [['StaticText', SECRET, 2, {}, [['InlineTextBox', SECRET]]]]],
      ['StaticText', SECRET.slice(0, 5), 3],
    ]],
    ['StaticText', `You typed ${SECRET}.`, 4],
    ['textbox', 'Copy', 5, { value: SECRET }],
    ['region', `About ${SECRET}`, 6],
  ), more);
};

test('a secret field has no value, and nothing else repeats it', () => {
  const fields = [
    { attributes: { type: 'password' } }, { attributes: { type: 'PassWord' } },
    ...['current-password', 'new-password', 'one-time-code', 'cc-number', 'cc-csc', 'section-a billing cc-exp', 'username CURRENT-PASSWORD']
      .map(autocomplete => ({ attributes: { type: 'text', autocomplete } })),
    { security: 'disc' }, { security: 'circle' },
  ];
  for (const [field, more] of [...fields.map(field => [field]), [{ attributes: { type: 'text' } }, { marked: [1] }]]) {
    const page = withField(field, more);
    const what = JSON.stringify([field, more]);
    assert.deepEqual(page.controls[0], {
      ref: 'f:1', role: 'TextField', name: 'Field', value: null, rect: [0, 0, 9, 9], enabled: true, secret: true,
    }, what);
    assert.ok(!JSON.stringify(page).includes('hunte'), what);
    assert.deepEqual([page.texts.length, page.areas.length], [1, 1], what);
    assert.match(page.texts[0].name, /^You typed .+\.$/, what);
  }
  for (const attributes of [{}, { type: 'text', autocomplete: 'off' }, { autocomplete: 'username' }]) {
    const page = withField({ attributes });
    assert.deepEqual([page.controls[0].value, page.controls[0].secret], [SECRET, false]);
  }
});

test('every form of a secret is found', () => {
  const nodes = [
    { id: 1, attributes: { type: 'password', value: 'the default' }, input: 'two  words' },
    { id: 2, attributes: { autocomplete: 'current-password' }, area: 'first line\nsecond line' },
    // Text that is shown as dots, in an element that is no field.
    { id: 3, security: 'disc' }, { id: 4, security: 'disc', text: 'rich-value' },
    { id: 5, attributes: { autocomplete: 'cc-exp-year' } },
    { id: 8, security: 'disc', text: '\n      ' }, { id: 6 }, { id: 7, attributes: { type: 'password' }, input: 'abc' },
  ].map(node => ({ bounds: [0, 0, 9, 9], ...node }));
  const all = 'the default, two words, second line, rich-value, 2031,       abc';
  const page = short(nodes, tree(
    ['textbox', 'A', 1, { value: '•••' }], ['textbox', 'B', 2], ['textbox', 'C', 3, { value: '•••' }, [['StaticText', '•••', 4]]],
    ['combobox', 'D', 5, { value: '2031' }], ['StaticText', all, 6], ['textbox', 'E', 7, { value: '•••' }],
  ));
  assert.deepEqual(page.controls.map(c => [c.name, c.value, c.secret]), ['A', 'B', 'C', 'D', 'E'].map(n => [n, null, true]));
  // Less than four characters are in too many words.
  assert.match(page.texts[0].name, /^(\[hidden\], ){5} {6}abc$/);
  assert.equal(page.texts.length, 1);
});

test('secrets do not change what hides another one', () => {
  const values = ['hidden', '[hid', 'dden', 'den]', SECRET];
  const nodes = values.map((input, id) => ({ id, input, attributes: { type: 'password' } }));
  const page = short([...nodes, { id: 9 }], tree(['StaticText', `x ${SECRET} y`, 9]));
  assert.equal(page.texts[0].name, 'x [hidden] y');
  const many = Array.from({ length: 501 }, (_, id) => ({ id, attributes: { type: 'password' } }));
  assert.throws(() => short(many, []), /Too many/);
});

test('where the guard cannot tell, every text field is secret', () => {
  const tags = [['INPUT', {}], ['INPUT', { type: 'email' }], ['TEXTAREA', {}], ['INPUT', { type: 'checkbox' }], ['BUTTON', {}]];
  const nodes = tags.map(([tag, attributes], id) => ({ id, tag, attributes, bounds: [0, 0, 9, 9] }));
  const { controls } = short(nodes, tree(...nodes.map(({ id }) => ['textbox', 'F', id, { value: 'v' }])), { marked: null });
  assert.deepEqual(controls.map(c => c.secret), [true, true, true, false, false]);
});

test('taking out secrets does not take long', () => {
  const lines = Array.from({ length: 20_000 }, (_, i) => `secret line ${i}`).join('\n');
  const long = [{ id: 1, area: lines, attributes: { autocomplete: 'current-password' } }, { id: 2 }];
  const ax = tree(['StaticText', 'Text', 2]);
  let started = Date.now();
  assert.throws(() => short(long, ax), /Too many/);
  assert.throws(() => short([{ ...long[0], area: 'x'.repeat(1e6) }], ax), /Too many/);
  assert.ok(Date.now() - started < 300);
  // Few enough secrets, but endless names to look through. Those are left out.
  const nodes = Array.from({ length: 1000 }, (_, id) => ({ id, ...(id < 400 && { input: `aaaa ${id}`, attributes: { type: 'password' } }) }));
  const names = tree(...nodes.slice(400).map(({ id }) => ['button', id % 2 ? 'a'.repeat(20_000) : `Short ${id}`, id]));
  started = Date.now();
  const page = short(nodes, names);
  assert.ok(Date.now() - started < 1000, `${Date.now() - started} ms`);
  assert.ok(page.left_out > 0 && page.controls[0].name === 'Short 400');
  assert.equal(page.controls.length + page.left_out, 600);
});

// --- The command, with a Chrome that answers for three frames

const A = 'https://a.example';
const B = 'https://pay.example';
const C = 'https://x.a.example';
/** The page, a frame of its process and one with a session of its own. */
async function open({ marked = [], origins = {}, loaders = {} } = {}) {
  await start();
  const frameOf = (id, origin, parentId) =>
    ({ frame: { id, parentId, loaderId: loaders[id]?.() ?? `loader ${id}`, securityOrigin: origins[id] ?? origin, url: `${origin}/${id}` } });
  tabs[7] = { title: `Shop ${SECRET}`, url: `${A}/page?q=${SECRET}` };
  Object.assign(answers, {
    'Page.getFrameTree': (_, tab, session) => ({
      frameTree: session ? frameOf('far', B, 'main') : { ...frameOf('main', A), childFrames: [frameOf('near', C, 'main')] },
    }),
    'Accessibility.getFullAXTree': ({ frameId }) => ({
      nodes: tree(['RootWebArea', '', 1, {}, [['button', `In ${frameId}`, 2], ['textbox', 'Field', 3, { value: SECRET }]]]),
    }),
    'DOMSnapshot.captureSnapshot': (_, tab, session) => {
      const nodes = [{ id: 1 }, { id: 2, bounds: [20, 40, 40, 20] }, { id: 3, input: SECRET }];
      return snapshot(session ? { far: { nodes } } : { main: { nodes }, near: { nodes } });
    },
    'DOM.getFrameOwner': ({ frameId }) => ({ backendNodeId: frameId === 'near' ? 70 : 80 }),
    'DOM.getBoxModel': ({ backendNodeId }) => {
      const [x, y] = backendNodeId === 70 ? [100, 0] : [0, 300];
      const quad = [x, y, x + 200, y, x + 200, y + 100, x, y + 100];
      return { model: { width: 100, height: 50, content: quad, border: quad } };
    },
    'Page.createIsolatedWorld': () => ({ executionContextId: 5 }),
    'Runtime.evaluate': ({ expression, contextId }) => {
      if (contextId === 5) return { result: { value: [900, 600, 2] } };
      if (/secrets/.test(expression)) return { result: { objectId: 'list' } };
    },
    'Runtime.getProperties': () => ({
      result: [...marked.map((id, i) => ({ name: `${i}`, value: { subtype: 'node', objectId: `${id}` } })), { name: 'length', value: { value: 1 } }],
    }),
    'DOM.describeNode': ({ objectId }) => ({ node: { backendNodeId: Number(objectId) } }),
  });
  await ask('attach', { tab: 7 });
  happens(7, 'Target.attachedToTarget', { sessionId: 's', targetInfo: { type: 'iframe', targetId: 'far', url: `${B}/far` } });
  await until('the frame is prepared', () => calls.some(c => c.session === 's' && c.method === 'Target.setAutoAttach'));
  // The fake Chrome names the frames of its contexts otherwise.
  for (const [frameId, session] of [['main'], ['near'], ['far', 's']]) {
    const context = { id: 9, uniqueId: `of ${frameId}`, auxData: { isDefault: true, frameId } };
    happens(7, 'Runtime.executionContextCreated', { context }, session);
  }
  calls.length = 0;
}
const read = async (...sites) => (await ask('read', { tab: 7, sites })).ok;
const asked = method => calls.filter(c => c.method === method).map(c => c.params.frameId ?? c.session ?? 'page');

test('a frame is read only with a yes for its site', async () => {
  await open();
  const some = await read(A);
  assert.deepEqual([some.url, some.size], [`${A}/page?q=${SECRET}`, [900, 600]]);
  assert.deepEqual(some.controls.map(c => c.name), ['In main', 'Field']);
  assert.deepEqual(some.frames, [{ site: C, read: false }, { site: B, read: false }]);
  assert.deepEqual([asked('Accessibility.getFullAXTree'), asked('DOMSnapshot.captureSnapshot')], [['main'], ['page']]);
  const all = await read(A, B, C);
  assert.deepEqual(all.frames, [{ site: C, read: true }, { site: B, read: true }]);
  // Twice as large, at the place of the frame, and with two pixels for one.
  assert.deepEqual(all.controls.filter(c => c.name !== 'Field').map(c => [c.ref, c.name, c.rect]), [
    ['main:2', 'In main', [10, 20, 20, 10]], ['near:2', 'In near', [120, 40, 40, 20]], ['far:2', 'In far', [20, 340, 40, 20]],
  ]);
});

test('of a page that is not allowed only its address and title are given', async () => {
  await open();
  assert.deepEqual(await read(B, C, 'null'), {
    title: `Shop ${SECRET}`, url: `${A}/page?q=${SECRET}`, size: [0, 0],
    controls: [], texts: [], areas: [], frames: [{ site: A, read: false }], left_out: 0,
  });
  assert.deepEqual([asked('Accessibility.getFullAXTree'), asked('DOMSnapshot.captureSnapshot')], [[], []]);
});

test('sites are told apart by scheme, name and port', async () => {
  await open();
  for (const site of ['http://a.example', 'https://a.example:8443', 'https://example', 'https://b.a.example', 'a.example', '*', null]) {
    assert.deepEqual((await read(site)).controls, [], String(site));
  }
  assert.ok((await ask('read', { tab: 7 })).error);
});

test('a frame of unknown origin is not read', async () => {
  // A sandbox takes the origin away, but the server is known.
  await open({ origins: { near: '://', far: 'chrome-extension://abc' } });
  answers['Page.getFrameTree'] = (real => (...args) => {
    const answer = real(...args);
    if (args[2]) answer.frameTree.frame.url = 'data:text/html,x';
    return answer;
  })(answers['Page.getFrameTree']);
  assert.deepEqual((await read(A, B, C)).frames, [{ site: C, read: true }, { site: 'unknown', read: false }]);
});

test('a mark of the guard counts whatever the field is now', async () => {
  await open({ marked: [3] });
  const page = await read(A);
  assert.deepEqual([page.controls[1].secret, page.controls[1].value], [true, null]);
  assert.ok(!JSON.stringify(page).includes(SECRET));
  // Nothing from the page is ever part of what is evaluated.
  const run = calls.filter(c => c.method === 'Runtime.evaluate').map(c => c.params.expression);
  assert.ok(run.length && !run.some(e => e.includes(SECRET)));
});

test('a secret is taken out of an address in every form', async () => {
  for (const secret of ['pass!word', 'my pass word', "it's(me)", 'a+b&c=d', 'şifre~1*', '100%25 sure']) {
    await open({ marked: [3] });
    const { 'DOMSnapshot.captureSnapshot': real } = answers;
    answers['DOMSnapshot.captureSnapshot'] = (...args) =>
      JSON.parse(JSON.stringify(real(...args)).replaceAll(JSON.stringify(SECRET), JSON.stringify(secret)));
    const form = String(new URLSearchParams({ q: secret })).slice(2);
    const all = [...new TextEncoder().encode(secret)].map(b => `%${b.toString(16).padStart(2, '0')}`).join('');
    const forms = [
      form, encodeURIComponent(secret), encodeURI(secret), all, all.toUpperCase(),
      ...[form, encodeURIComponent(secret)].map(one => one.replace(/%../g, hex => hex.toLowerCase())),
    ];
    for (const one of forms) {
      tabs[7] = { title: `At ${one}.`, url: `${A}/x?q=${one}&r=1+1` };
      const { title, url } = await read(A);
      assert.deepEqual([title, url], ['At [hidden].', `${A}/x?q=[hidden]&r=1+1`], one);
    }
  }
});

test('nothing is cut in the middle of a character', async () => {
  await open();
  tabs[7] = { title: `${'x'.repeat(299)}😀`, url: `${A}/?${'x'.repeat(9000)}😀` };
  for (const sites of [[A], [B]]) {
    const { title, url } = await read(...sites);
    assert.ok(title.isWellFormed() && title.startsWith('xxx') && title.length <= 300);
    assert.equal(url, `${A}/`);
  }
  const { controls } = short([{ id: 1 }], tree(['textbox', `${'x'.repeat(299)}😀`, 1, { value: `${'x'.repeat(299)}😀` }]));
  assert.ok(controls[0].name.isWellFormed() && controls[0].value.isWellFormed());
});

test('without an answer about the marks nothing is read', async () => {
  await open();
  const { 'Runtime.evaluate': real } = answers;
  answers['Runtime.evaluate'] = (params, tab, session) =>
    session && /secrets/.test(params.expression) ? { exceptionDetails: {}, result: {} } : real(params);
  assert.deepEqual((await read(A, B)).frames, [{ site: C, read: false }, { site: B, read: false }]);
});

test('a frame with too many secrets is named, and the rest is read', async () => {
  // Each of these alone would do.
  for (const [frames, wanted] of [[['far'], [true, false]], [['near', 'far'], [true, false]]]) {
    await open();
    answers['DOMSnapshot.captureSnapshot'] = (_, tab, session) => {
      const nodes = [{ id: 1 }, { id: 2, bounds: [20, 40, 40, 20] }, { id: 3 }];
      const count = frames.length > 1 ? 600 : 1200;
      const lines = Array.from({ length: count }, (_, i) => `line ${i} of ${session ?? 'page'}`).join('\n');
      const full = [...nodes, { id: 4, area: lines, attributes: { autocomplete: 'one-time-code' } }];
      return snapshot(session ? { far: { nodes: full } } : { main: { nodes }, near: { nodes: frames.includes('near') ? full : nodes } });
    };
    const page = await read(A, B, C);
    assert.deepEqual(page.frames.map(f => f.read), wanted);
    assert.equal(page.controls[0].name, 'In main');
  }
});

test('a frame that does not answer is named, and the rest is read', async () => {
  for (const method of ['Page.getFrameTree', 'Accessibility.getFullAXTree', 'DOMSnapshot.captureSnapshot']) {
    await open();
    const { [method]: real } = answers;
    answers[method] = (params, tab, session) => (session ? new Promise(() => {}) : real(params, tab, session));
    const page = await read(A, B);
    assert.deepEqual(page.frames, [{ site: C, read: false }, { site: B, read: false }], method);
    assert.equal(page.controls[0].name, 'In main', method);
  }
});

test('a page that does not answer is named as well', async () => {
  await open();
  hold('Page.createIsolatedWorld');
  const started = Date.now();
  const page = await read(A);
  assert.ok(Date.now() - started < 2000);
  assert.deepEqual([page.frames, page.controls], [[{ site: A, read: false }], []]);
  // What is secret there is not known, and an address with a query may repeat it.
  assert.equal(page.url, `${A}/page`);
});

test('what has changed its page meanwhile is not given', async () => {
  let isNew = false;
  const loader = () => (isNew ? 'new' : 'old');
  for (const frame of ['near', 'main']) {
    isNew = false;
    await open({ loaders: { [frame]: loader } });
    const { 'DOMSnapshot.captureSnapshot': real } = answers;
    answers['DOMSnapshot.captureSnapshot'] = (...args) => {
      isNew = true;
      return real(...args);
    };
    const { ok, error } = await ask('read', { tab: 7, sites: [A, C] });
    if (frame === 'main') assert.match(error, /changed/);
    else assert.deepEqual([ok.frames[0], names(ok.controls)], [{ site: C, read: false }, ['In main', 'Field']]);
  }
});

test('a stop ends the reading', async () => {
  await open();
  const go = hold('Page.createIsolatedWorld');
  const reading = ask('read', { tab: 7, sites: [A] });
  await until('it reads', () => calls.some(c => c.method === 'Page.createIsolatedWorld'));
  await ask('stop', { stop: 1 });
  go();
  assert.ok((await reading).error);
});
