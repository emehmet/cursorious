import assert from 'node:assert/strict';
import { test } from 'node:test';
import { answers, ask, calls, happens, hold, start, tabs, until } from './fake.js';
import { canBeSeen } from '../inspect.js';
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
        parentIndex: nodes.map(n => (n.in === undefined ? -1 : nodes.findIndex(one => one.id === n.in))),
      },
      layout: {
        nodeIndex: shown.map(([i]) => i),
        bounds: shown.map(([, n]) => n.bounds),
        styles: shown.map(([, n]) => [n.security ?? 'none', n.position ?? 'static', n.overflow ?? 'visible', n.down ?? n.overflow ?? 'visible', n.direction ?? 'ltr', n.writing ?? 'horizontal-tb', n.content ?? 'visible'].map(at)),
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
    controls: [{ ref: 'f:2', role: 'Button', name: 'Save', value: null, rect: [110, 120, 50, 20], enabled: false, secret: false, place: 0 }],
    texts: [{ ref: 'f:3', role: 'StaticText', name: 'Total', value: null, rect: [10, 20, 10, 10], enabled: true, secret: false, place: 0 }],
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

test('what nothing can bring into view is told so', () => {
  const [here, left, above, thin] = [[10, 10, 90, 20], [-300, 10, 90, 20], [10, -40, 90, 20], [10, 10, 1, 1]];
  const box = (id, bounds, more) => ({ id, bounds, ...more });
  const isAway = (...nodes) => !!short(nodes, tree(['button', 'Go', nodes[0].id])).controls[0].away;
  for (const [what, isIt, ...nodes] of [
    ['in view', false, box(1, here)],
    ['far below', false, box(1, [10, 9000, 90, 20])],
    ['not drawn', true, { id: 1 }],
    ['without a size', true, box(1, thin)],
    ['left of the page', true, box(1, left)],
    ['above the page', true, box(1, above)],
    ['left of a page from the right', false, box(1, left, { in: 2 }), box(2, here, { tag: 'BODY', direction: 'rtl' })],
    ['in a list that was scrolled', false, box(1, left, { in: 2 }), box(2, here, { overflow: 'auto' })],
    ['in a list that is out of the page itself', true, box(1, here, { in: 2 }), box(2, left, { overflow: 'auto', position: 'fixed' })],
    ['folded up', true, box(1, here, { in: 2 }), box(2, [10, 10, 300, 0], { overflow: 'hidden' })],
    ['placed by what is around that', false, box(1, here, { in: 2, position: 'absolute' }), box(2, [10, 10, 300, 0], { overflow: 'hidden' })],
    ['placed by what is folded up', true, box(1, here, { in: 2, position: 'absolute' }), box(2, [10, 10, 300, 0], { overflow: 'hidden', position: 'relative' })],
    ['in a page without a height', false, box(1, here, { in: 2 }), box(2, [0, 0, 900, 0], { tag: 'BODY', overflow: 'hidden' })],
    ['in a body that scrolls by itself', false, box(1, above, { in: 2 }), box(2, here, { tag: 'BODY', overflow: 'auto', in: 3 }), box(3, here, { tag: 'HTML', overflow: 'hidden' })],
    ['above a body that scrolls with the window', true, box(1, above, { in: 2 }), box(2, here, { tag: 'BODY', overflow: 'auto', in: 3 }), box(3, here, { tag: 'HTML' })],
    ['cut off only to the side', false, box(1, here, { in: 2 }), box(2, [0, 10, 900, 0], { overflow: 'clip', down: 'visible' })],
    ['in a page written from the right', false, box(1, left, { in: 2 }), box(2, here, { tag: 'HTML', writing: 'vertical-rl' })],
    ['not drawn yet', false, { id: 1, in: 2 }, box(2, [10, 5000, 300, 500], { content: 'auto' })],
    ['with a label around it', false, box(1, thin, { in: 2 }), box(2, here, { tag: 'LABEL' })],
    ['with a label elsewhere', false, box(1, left, { attributes: { id: 'a' } }), box(2, here, { tag: 'LABEL', attributes: { for: 'a' } })],
  ]) assert.equal(isAway(...nodes), isIt, what);
  // A field is filled in all the same.
  assert.equal(short([box(1, left)], tree(['textbox', 'Name', 1])).controls[0].away, undefined);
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

test('of several with the same name each tells its row', () => {
  let id = 0;
  const nodes = [];
  const make = (role, name, more, ...children) => {
    nodes.push({ id: ++id, bounds: [0, 0, 9, 9] });
    return [role, name, id, more ?? {}, children];
  };
  const words = name => make('StaticText', name);
  const button = name => make('button', name, null, words(name));
  const item = (...children) => make('listitem', '', null, ...children);
  const rows = (...roots) => short(nodes, tree(...roots)).controls.map(c => [c.name || c.role, c.several ? c.row : c.row && [c.row]]);
  assert.deepEqual(rows(
    item(words('Buy milk'), button('Edit'), button('Delete')),
    item(make('link', 'Call Ada', null, words('Call Ada')), button('Edit'), button('delete')),
    // Only a row around it says something.
    item(words('Garden'), make('list', '', null, item(button('Delete')))),
    button('Delete'), button('Save'),
  ), [
    ['Edit', 'Buy milk'], ['Delete', 'Buy milk'], ['Call Ada', undefined], ['Edit', 'Call Ada'], ['delete', 'Call Ada'],
    ['Delete', 'Garden'], ['Delete', undefined], ['Save', undefined],
  ]);
  // One without a name goes by its role, and what a field holds says nothing of the row.
  const box = checked => make('checkbox', '', { checked });
  assert.deepEqual(rows(
    make('row', '', null, box('true'), make('cell', 'Ada', null, words('Ada')), make('textbox', 'Seats', { value: '4' }, words('4'))),
    make('row', '', null, box('false'), make('cell', 'Eva', null, words('Eva')), make('textbox', 'Seats', { value: '9' }, words('9'))),
  ), [['CheckBox', 'Ada'], ['Seats', 'Ada'], ['CheckBox', 'Eva'], ['Seats', 'Eva']]);
  // The same link twice in one row is what it is about, but not one that stands in every row.
  const shirt = name => item(make('link', name, null, words(name)), make('link', name, null, words(name)), words('$20'), make('link', 'More', null, words('More')), button('Add'));
  assert.deepEqual(rows(shirt('Blue'), shirt('Red')).filter(([name]) => name === 'Add'), [['Add', 'Blue $20'], ['Add', 'Red $20']]);
  // A button can be what a row is about, but only without another text.
  assert.deepEqual(rows(item(button('Buy milk'), button('Delete')), item(words('Eggs'), button('Undo'), button('Delete'))).filter(([name]) => name === 'Delete'),
    [['Delete', 'Buy milk'], ['Delete', 'Eggs']]);
});

test('only what stands in most rows of a list is left out', () => {
  let id = 0;
  const nodes = [];
  const make = (role, name, ...children) => {
    nodes.push({ id: ++id });
    return [role, name, id, {}, children];
  };
  const link = name => make('link', name, make('StaticText', name));
  const row = (role, ...children) => make(role, '', ...children, make('button', 'Delete'));
  const { controls } = short(nodes, tree(
    make('navigation', '', make('listitem', '', link('Apollo')), make('listitem', '', link('Gemini'))),
    make('table', '', ...['Apollo', 'Gemini'].map(name => row('row', link(name), link('Open')))),
    // Two of five are by the same person.
    make('feed', '', ...['Ada', 'Ada', 'Eva', 'Ben', 'Kim'].map((name, i) => row('article', link(name), make('StaticText', `No ${i}`), link('Share')))),
  ));
  assert.deepEqual(controls.filter(c => c.name === 'Delete').map(c => c.row), ['Apollo', 'Gemini', 'Ada No 0', 'Ada No 1', 'Eva No 2', 'Ben No 3', 'Kim No 4']);
});

test('the last row is called as before', () => {
  const common = new Set();
  const read = all => {
    const nodes = [];
    const list = all.map((name, i) => {
      for (const n of [1, 2, 3, 4, 5, 6]) nodes.push({ id: 10 * i + n });
      const link = (what, id) => ['link', what, id, {}, [['StaticText', what, id + 1]]];
      return ['listitem', '', 10 * i + 1, {}, [['StaticText', name, 10 * i + 2], link('Edit', 10 * i + 3), link('Delete', 10 * i + 5)]];
    });
    const boxes = boxesOf(snapshot({ f: { nodes } }), 'f', PLACE, 1, new Set());
    const { controls } = compact(new Map([['f', tree(...list)]]), new Map([['f', boxes]]), new Map([['f', VIEW]]), LIMITS, undefined, common);
    return controls.map(c => [c.name, c.row, c.several]);
  };
  assert.deepEqual(read(['Milk', 'Bread']).at(-1), ['Delete', 'Bread', true]);
  assert.deepEqual(read(['Bread']), [['Edit', 'Bread', undefined], ['Delete', 'Bread', undefined]]);
});

test('a row tells no secret and is not endless', () => {
  const list = [];
  const nodes = [{ id: 1, tag: 'INPUT', input: 'hunter22', attributes: { type: 'password' } }];
  for (let id = 2; id < 1802; id += 3) {
    nodes.push({ id }, { id: id + 1 }, { id: id + 2 });
    list.push(['article', '', id, {}, [['StaticText', `Of hunter22 ${'long '.repeat(400)}`, id + 1], ['button', 'Delete', id + 2]]]);
  }
  const started = Date.now();
  const { controls } = short(nodes, tree(...list));
  assert.ok(Date.now() - started < 1500);
  assert.equal(controls.length, 600);
  assert.ok(!JSON.stringify(controls).includes('hunter22'));
  const told = controls.map(c => c.row).filter(Boolean);
  assert.match(told[0], /^Of \[hidden\] long/);
  assert.ok(told.length > 50 && told.join('').length < 11_000 && told.every(row => row.length <= 60));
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
  // Only without some of the controls their numbers change with scrolling.
  assert.deepEqual([page.controls_cut, many.controls_cut], [true, undefined]);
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
      ref: 'f:1', role: 'TextField', name: 'Field', value: null, rect: [0, 0, 9, 9], enabled: true, secret: true, place: 0,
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
  const tags = [['INPUT', {}], ['INPUT', { type: 'email' }], ['TEXTAREA', {}], ['INPUT', { type: 'checkbox' }], ['BUTTON', {}], ['INPUT', { type: 'hidden' }]];
  const nodes = tags.map(([tag, attributes], id) => ({ id, tag, attributes, bounds: [0, 0, 9, 9] }));
  const { controls } = short(nodes, tree(...nodes.map(({ id }) => ['textbox', 'F', id, { value: 'v' }])), { marked: null });
  assert.deepEqual(controls.map(c => c.secret), [true, true, true, false, false, false]);
});

/** What becomes of these texts beside fields with these contents. */
const beside = (secrets, texts, role = 'button') => {
  const nodes = [
    ...secrets.map((area, id) => ({ id, area, attributes: { autocomplete: 'one-time-code' } })),
    ...texts.map((_, i) => ({ id: 1000 + i })),
  ];
  return short(nodes, tree(...texts.map((name, i) => [role, name, 1000 + i])));
};

test('no part of a secret that contains another one is left', () => {
  const left = (secrets, ...texts) => names(beside(secrets, texts).controls);
  assert.deepEqual(left(['1234 5678', '1234'], '?q=1234%205678&r', '?q=1234+5678', '1234 5678.'), ['?q=[hidden]&r', '?q=[hidden]', '[hidden].']);
  assert.deepEqual(left(['pass!word', 'pass'], 'a pass%21word b', 'pass%2'), ['a [hidden] b', '[hidden]%2']);
  assert.deepEqual(left(['pässword', 'sswo'], 'p%C3%A4ssword', 'p%c3%a4ssword', 'pässword'), ['[hidden]', '[hidden]', '[hidden]']);
  assert.deepEqual(left(['abcd\nef\ngh!'], 'abcd ef gh!', 'abcd%0Aef%0Agh%21', 'abcd%0D%0Aef%0D%0Agh!'), ['[hidden]', '[hidden]', '[hidden]']);
  // Those that overlap or touch are one.
  assert.deepEqual(left(['abcdef', 'defghi', 'jklm'], 'xabcdefghijklmx', 'abcd'), ['x[hidden]x', 'abcd']);
});

test('spaces count for the length of a secret', () => {
  const left = (secret, ...texts) => names(beside([secret], texts).controls);
  // The page shows several spaces as one.
  assert.deepEqual(left('a    b', 'x a    b', 'x a b', 'a%20%20%20%20b', 'ab'), ['x [hidden]', 'x [hidden]', '[hidden]', 'ab']);
  // But not a single letter for the spaces around it.
  assert.deepEqual(left('a    ', 'a cat', 'q=a++++&r'), ['a cat', 'q=[hidden]&r']);
  assert.deepEqual(left('a b', 'x a b'), ['x a b']);
  assert.deepEqual(left('     ', 'a      b'), ['a      b']);
});

test('only what is valid is decoded, and all of it', () => {
  const left = (secret, ...texts) => names(beside([secret], texts).controls);
  const edges = '\u007f\u0080\u07ff\u0800\u0fff\u1000\ucfff\ud000\ud7ff\ue000\uffff\u{10000}\u{3ffff}\u{40000}\u{fffff}\u{100000}\u{10ffff}';
  for (const one of edges) {
    const secret = `ab${one}cd`;
    const written = encodeURIComponent(secret);
    assert.deepEqual(left(secret, `x${written}x`, `x${written.toLowerCase()}x`), ['x[hidden]x', 'x[hidden]x'], written);
  }
  for (const one of ['%C0%80', '%C1%BF', '%E0%9F%BF', '%ED%A0%80', '%F0%8F%BF%BF', '%F4%90%80%80', '%F5%80%80%80', '%80', '%E2%82', '%C3', '%']) {
    assert.deepEqual(left('hunter', `${one}%68unter${one}`), [`${one}[hidden]${one}`]);
  }
});

test('no secret is left in any encoding', () => {
  let seed = 7;
  const random = n => (seed = (seed * 1103515245 + 12345) % 2147483648) % n;
  const units = ['a', 'b', '1', ' ', '+', '%', '&', '!', 'ä', 'ş', '😀', "'", '\n', '%41', '\\'];
  const word = length => Array.from({ length }, () => units[random(units.length)]).join('');
  const encode = [
    s => s, encodeURIComponent, s => String(new URLSearchParams({ q: s })).slice(2),
    s => encodeURIComponent(s).toLowerCase().replace(/%[\da-f]{2}/g, hex => hex.toLowerCase()),
    s => String(new URLSearchParams({ q: s })).replace(/%../g, hex => hex.toLowerCase()).slice(2),
  ];
  const decoded = s => [s, ...[s, s.replaceAll('+', ' ')].map(one => {
    try {
      return decodeURIComponent(one);
    } catch {
      return '';
    }
  })];
  let checked = 0;
  for (let round = 0; round < 3000; round++) {
    const long = word(4 + random(8));
    const from = random(4);
    // A part of it, one that overlaps its end, or another one.
    const other = [long.slice(from, from + 5), long.slice(-3) + word(3), word(5)][round % 3].toWellFormed();
    const secrets = [long, other].filter(s => s.trim() && [...s].length >= 4);
    const whole = long + (round % 3 === 1 ? other.slice(3) : '');
    for (const way of encode) {
      for (const text of [`x=${way(long)}#y`, way(whole), `${way(other)}${way(long)}`]) {
        const [item] = beside(secrets, [text]).controls;
        // Nor any part of the longer one.
        if (text.endsWith('#y') && secrets.includes(long)) assert.equal(item.name, 'x=[hidden]#y', JSON.stringify({ secrets, text }));
        for (const one of decoded(item.name)) {
          for (const secret of secrets) {
            assert.ok(!one.includes(secret), JSON.stringify({ secrets, text, left: item.name }));
            checked++;
          }
        }
      }
    }
  }
  assert.ok(checked > 50_000);
});

test('a secret at the place where a text is cut leaves no part', () => {
  for (const secret of ['hunter-one', 'pass wörd 1', 'z'.repeat(5000)]) {
    for (const written of [secret, encodeURIComponent(secret), secret.repeat(3)]) {
      for (let before = 0; before < 1400; before += before > 280 && before < 1310 ? 1 : 97) {
        const [{ name }] = beside([secret], [`${'-'.repeat(before)}${written} end`]).controls;
        assert.ok(/^-*(\[hidden\]?|\[?h?i?d?d?e?n?)( e?n?d?)?$/.test(name), `${before}: ${name}`);
      }
    }
  }
});

test('taking out secrets does not take long', () => {
  const within = (ms, secrets, texts, role) => {
    const started = Date.now();
    try {
      return beside(secrets, texts, role);
    } catch (error) {
      assert.equal(error.message, 'Too many secret fields.');
      return null;
    } finally {
      assert.ok(Date.now() - started < ms, `${Date.now() - started} ms for ${secrets[0].slice(0, 20)}`);
    }
  };
  const lines = count => Array.from({ length: count }, (_, i) => `secret line ${i}`).join('\n');
  assert.equal(within(100, [lines(20_000)], ['Text']), null);
  assert.equal(within(100, ['x'.repeat(1e6)], ['Text']), null);
  // Many lines are no more than what they hold.
  assert.ok(within(500, [lines(2500)], ['Text']));
  const a = count => 'a'.repeat(count);
  for (const secret of [a(40_000), `b${a(40_000)}`, `${a(40_000)}b`, `${a(20_000)}b${a(20_000)}`]) {
    for (const one of [a(1e6), '%61'.repeat(3e5), `${a(299)}b`.repeat(3000)]) {
      within(1000, [secret, 'aaaa'], [one]);
      within(1000, [secret, 'aaaa'], Array(600).fill(one));
      within(1000, [secret, 'aaaa'], Array(2000).fill(one), 'StaticText');
    }
  }
  assert.equal(within(1000, ['aaaa'], Array(2000).fill(a(1e6)), 'StaticText'), null);
  // Many different beginnings of secrets, in a text that has to be decoded as well.
  let seed = 7;
  const letters = count => Array.from({ length: count }, () =>
    String.fromCharCode(97 + ((seed = (seed * 1103515245 + 12345) % 2147483648) % 26))).join('');
  const many = Array.from({ length: 8300 }, () => letters(5)).join('\n');
  assert.ok(within(1000, [many], Array.from({ length: 500 }, () => `${letters(1298)}+%`)));
  // What cannot be decoded is no more work than the rest.
  for (const one of ['%C0%80', '%ED%A0%80', '%F5%80%80%80', '%F4%90%80%80', '%E2%82', '%80', '%']) {
    assert.ok(within(700, ['aaaa'], Array(600).fill(one.repeat(1296 / one.length))), one);
    assert.ok(within(700, ['aaaa'], Array(150).fill(one.repeat(5000 / one.length)), 'StaticText'), one);
  }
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
    ['main:loader main:2', 'In main', [10, 20, 20, 10]], ['near:loader near:2', 'In near', [120, 40, 40, 20]], ['far:loader far:2', 'In far', [20, 340, 40, 20]],
  ]);
});

test('of a page that is not allowed only its address and title are given', async () => {
  await open();
  assert.deepEqual(await read(B, C, 'null'), {
    title: `Shop ${SECRET}`, url: `${A}/page?q=${SECRET}`, size: [0, 0],
    controls: [], texts: [], areas: [], busy: false, frames: [{ site: A, read: false }], left_out: 0, loading: false,
  });
  assert.deepEqual([asked('Accessibility.getFullAXTree'), asked('DOMSnapshot.captureSnapshot')], [[], []]);
});

test('the secrets of a frame that was read count for what the page says', async () => {
  await open({ marked: [3] });
  const nodes = [{ id: 1 }, { id: 3, input: 'nearcode77' }];
  answers['DOMSnapshot.captureSnapshot'] = (_, tab, session) => snapshot(session ? {} : { main: { nodes: [{ id: 1 }] }, near: { nodes } });
  const said = async () => (await ask('hide', { tab: 7, sites: [A], page: 'loader main', texts: ['It is nearcode77'] })).ok[0];
  await read(A, C);
  // Also after a look at less.
  await read(A);
  assert.ok(!(await said()).includes('nearcode77'));
  const { 'Page.getFrameTree': tree } = answers;
  answers['Page.getFrameTree'] = () => new Promise(() => {});
  happens(7, 'Page.javascriptDialogOpening', { type: 'alert', message: '', url: A });
  assert.ok(!(await said()).includes('nearcode77'), 'nor while it is stuck');
  // An input that nobody could look before. After it the frame still counts.
  ask('aim', { tab: 7, sites: [A], focus: true }).catch(() => {});
  await new Promise(done => setTimeout(done, 1600));
  assert.equal(await said(), null);
  happens(7, 'Page.javascriptDialogClosed', { result: true });
  answers['Page.getFrameTree'] = tree;
  assert.ok(!(await said()).includes('nearcode77'));
});
test('a frame that is gone does not keep a page unknown', async () => {
  const said = async () => {
    happens(7, 'Page.javascriptDialogOpening', { type: 'alert', message: '', url: A });
    const { ok } = await ask('hide', { tab: 7, sites: [A], page: 'loader main', texts: ['Saved'] });
    happens(7, 'Page.javascriptDialogClosed', { result: true });
    return ok[0];
  };
  await open();
  const { 'Page.getFrameTree': tree, 'Accessibility.getFullAXTree': nodes } = answers;
  const never = () => new Promise(() => {});
  answers['Accessibility.getFullAXTree'] = params => (params.frameId === 'near' ? never() : nodes(params));
  await read(A, C);
  // The page takes it out.
  answers['Page.getFrameTree'] = (...args) => {
    const { frameTree } = tree(...args);
    return { frameTree: { ...frameTree, childFrames: frameTree.childFrames?.filter(one => one.frame.id !== 'near') } };
  };
  await read(A);
  answers['Accessibility.getFullAXTree'] = never;
  assert.equal(await said(), 'Saved');
});
test('nothing is told of a page while a frame has not said what is secret in it', async () => {
  await open();
  const nodes = answers['Accessibility.getFullAXTree'];
  answers['Accessibility.getFullAXTree'] = params => (params.frameId === 'near' ? new Promise(() => {}) : nodes(params));
  await read(A, C);
  happens(7, 'Page.javascriptDialogOpening', { type: 'alert', message: '', url: A });
  assert.deepEqual((await ask('hide', { tab: 7, sites: [A], page: 'loader main', texts: ['It is nearcode77'] })).ok, [null]);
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

test('too many secrets fail the whole read, in one frame or in all together', async () => {
  const full = (count, what) => Array.from({ length: count }, (_, i) => `${what} secret ${i}`).join('\n');
  for (const [main, near, far] of [[0, 0, 9000], [0, 9000, 0], [9000, 0, 0], [2000, 1500, 1500]]) {
    await open();
    answers['DOMSnapshot.captureSnapshot'] = (_, tab, session) => {
      const nodes = count => ({
        nodes: [{ id: 1 }, { id: 2 }, { id: 3 }, { id: 4, area: full(count, 'some'), attributes: { autocomplete: 'one-time-code' } }],
      });
      return snapshot(session ? { far: nodes(far) } : { main: nodes(main), near: nodes(near) });
    };
    tabs[7] = { title: 'some secret 5', url: `${A}/x?q=some+secret+7` };
    assert.deepEqual(await ask('read', { tab: 7, sites: [A, B, C] }), { error: 'Too many secret fields.' });
  }
  await open();
  answers['DOMSnapshot.captureSnapshot'] = (_, tab, session) => {
    const fields = Array.from({ length: session ? 501 : 0 }, (_, i) => ({ id: 10 + i, attributes: { type: 'password' } }));
    const nodes = [{ id: 1 }, { id: 2 }, { id: 3 }, ...fields];
    return snapshot(session ? { far: { nodes } } : { main: { nodes }, near: { nodes } });
  };
  assert.deepEqual(await ask('read', { tab: 7, sites: [A, B] }), { error: 'Too many secret fields.' });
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
  // Chrome also takes the address for a title.
  assert.deepEqual([page.url, page.title], [`${A}/page`, A]);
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

test('what fails because the page has gone is told as a change', async () => {
  for (const method of ['DOMSnapshot.captureSnapshot', 'Page.createIsolatedWorld']) {
    let isNew = false;
    await open({ loaders: { main: () => (isNew ? 'new' : 'old') } });
    answers[method] = () => {
      isNew = true;
      throw new Error('Cannot find context with specified id');
    };
    assert.match((await ask('read', { tab: 7, sites: [A] })).error, /^The page changed while it was read/, method);
    // On the same page it is what it is.
    await open();
    answers[method] = () => {
      throw new Error('It broke.');
    };
    assert.match((await ask('read', { tab: 7, sites: [A] })).error, /It broke/, method);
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

// --- Pictures

const PNG = 'cGljdHVyZQ==';
/** `field` and `text` are what the page itself has, as `[left, top, width, height]` in pixels of the screen. */
async function openToSee({ field = [0, 0, 100, 40], input = '', said = 'Total', frames = {}, png = PNG } = {}) {
  await open();
  /** `hidden` are the nodes that Chrome does not draw, or null if it does not say. */
  const see = { field, input, said, hidden: [], frames: { near: null, far: null, ...frames } };
  const snap = nodes => [{ id: 1 }, ...nodes];
  answers['DOMSnapshot.captureSnapshot'] = (_, tab, session) => (session ? snapshot({ far: { nodes: snap([]) } }) : snapshot({
    main: { nodes: snap([
      { id: 3, bounds: see.field, input: see.input, attributes: { type: 'password' } }, { id: 4, bounds: [0, 200, 100, 20], text: see.said },
    ]) },
    near: { nodes: snap([]) },
  }));
  answers['Accessibility.getFullAXTree'] = ({ frameId }) => ({
    nodes: tree(['RootWebArea', '', 1, {}, frameId === 'main' ? [['textbox', 'Field', 3], ['StaticText', see.said, 4]] : []]),
  });
  answers['DOM.getBoxModel'] = ({ backendNodeId }) => {
    const box = see.frames[backendNodeId === 70 ? 'near' : 'far'];
    // As Chrome says it, wrapped in JSON.
    if (!box) throw new Error('{"code":-32000,"message":"Could not compute box model."}');
    const [x, y, w, h] = box;
    const quad = [x, y, x + w, y, x + w, y + h, x, y + h];
    return { model: { width: w, height: h, content: quad, border: quad } };
  };
  answers['DOM.resolveNode'] = ({ backendNodeId }) => ({ object: { objectId: `${backendNodeId}` } });
  answers['Runtime.callFunctionOn'] = ({ functionDeclaration, objectId }) => {
    assert.match(functionDeclaration, /^function canBeSeen\(.*checkVisibility.*opacityProperty/s);
    if (!see.hidden) throw new Error('It broke.');
    return { result: { value: !see.hidden.includes(Number(objectId)) } };
  };
  answers['Page.captureScreenshot'] = () => ({ data: png });
  return see;
}
const shot = (...sites) => ask('shot', { tab: 7, sites });
const pictures = () => calls.filter(c => c.method === 'Page.captureScreenshot').length;

test('an ordinary page in a hidden tab gives a picture', async () => {
  await openToSee();
  assert.deepEqual(await shot(A), { ok: { png: PNG } });
  // Nothing brings the tab or Chrome to the front.
  assert.ok(!calls.some(c => ['Page.bringToFront', 'tabs.update', 'Target.activateTarget'].includes(c.method)));
});

test('no picture while a filled secret field is in view', async () => {
  const see = await openToSee({ input: 'x' });
  assert.deepEqual([await shot(A), pictures()], [{ error: 'secret' }, 0]);
  // The view is 900 by 600, with two pixels of the screen for one.
  see.field = [0, 1300, 100, 40];
  assert.deepEqual(await shot(A), { ok: { png: PNG } });
  // What an editor holds is known from the other tree only.
  Object.assign(see, { field: [0, 0, 100, 40], input: '' });
  const { 'Accessibility.getFullAXTree': real } = answers;
  answers['Accessibility.getFullAXTree'] = () => ({ nodes: tree(['textbox', 'Field', 3, { value: 'hunter-one' }]) });
  assert.deepEqual(await shot(A), { error: 'secret' });
  answers['Accessibility.getFullAXTree'] = real;
  assert.deepEqual(await shot(A), { ok: { png: PNG } });
});

test('no picture when the field is filled only between the two checks', async () => {
  const see = await openToSee();
  answers['Page.captureScreenshot'] = () => {
    see.input = 'hunter-one';
    return { data: PNG };
  };
  assert.deepEqual([await shot(A), pictures()], [{ error: 'secret' }, 1]);
});

test('no picture while the page repeats a secret, wherever its field is', async () => {
  const see = await openToSee({ field: [0, 9000, 100, 40], input: 'hunter-one', said: 'You typed hunter-one' });
  assert.deepEqual(await shot(A), { error: 'secret' });
  see.said = 'You typed something';
  assert.deepEqual(await shot(A), { ok: { png: PNG } });
});

test('no picture with a frame in view that is not allowed', async () => {
  const see = await openToSee({ frames: { far: [0, 300, 200, 100] } });
  assert.deepEqual([await shot(A), await shot(A, C), pictures()], [{ error: 'site' }, { error: 'site' }, 0]);
  assert.deepEqual(await shot(A, B), { ok: { png: PNG } });
  assert.deepEqual(await shot(B), { error: 'site' }, 'nor of a page that is not allowed');
  // Below the view nothing of it can be seen.
  see.frames.far = [0, 700, 200, 100];
  assert.deepEqual(await shot(A), { ok: { png: PNG } });
  // It comes while the picture is taken.
  answers['Page.captureScreenshot'] = () => {
    see.frames.near = [0, 0, 10, 10];
    return { data: PNG };
  };
  assert.deepEqual(await shot(A), { error: 'site' });
  // Where it is cannot be found out.
  see.frames.near = null;
  answers['DOM.getFrameOwner'] = () => {
    throw new Error('It broke.');
  };
  assert.deepEqual(await shot(A), { error: 'site' });
});

test('what nobody can see does not refuse a picture', async () => {
  // Frames that only count or pay are often like this.
  for (const size of [[1, 1], [1, 400], [400, 1]]) {
    await openToSee({ frames: { far: [0, 300, ...size] } });
    assert.deepEqual(await shot(A), { ok: { png: PNG } }, `${size}`);
  }
  const see = await openToSee({ frames: { far: [0, 300, 2, 2] } });
  assert.deepEqual(await shot(A), { error: 'site' });
  see.frames.far = [0, 300, 200, 100];
  see.hidden = [80];
  assert.deepEqual(await shot(A), { ok: { png: PNG } });
  see.hidden = [70];
  assert.deepEqual(await shot(A), { error: 'site' }, 'it is another one');
  see.hidden = null;
  assert.deepEqual(await shot(A), { error: 'site' }, 'it is not known');

  // With what is in it.
  const { 'Page.getFrameTree': tree } = answers;
  answers['Page.getFrameTree'] = (...args) => {
    const answer = tree(...args);
    if (args[2]) answer.frameTree.frame.parentId = 'near';
    return answer;
  };
  Object.assign(see, { hidden: [70], frames: { near: [0, 0, 300, 300], far: [0, 0, 200, 100] } });
  assert.deepEqual(await shot(A), { ok: { png: PNG } });
  see.hidden = [];
  assert.deepEqual(await shot(A, C), { error: 'site' });

  // A closed box for signing in, which Chrome has filled.
  const filled = await openToSee({ input: 'hunter-one' });
  filled.hidden = [3];
  assert.deepEqual(await shot(A), { ok: { png: PNG } });
  filled.said = 'You typed hunter-one';
  assert.deepEqual(await shot(A), { error: 'secret' });
  Object.assign(filled, { said: 'Total', hidden: null });
  assert.deepEqual(await shot(A), { error: 'secret' }, 'it is not known');
});

test('that something is transparent counts only where nothing of it can be drawn', () => {
  const [TOP, OPAQUE] = [':modal, :popover-open, :fullscreen', 'iframe, frame, object, embed, input[type=password]'];
  /** Whether it counts for an element that these match, with what is around it. */
  const counts = (...path) => {
    const dom = () => ({ pathOf: () => path, is: (one, selector) => one === selector });
    globalThis.Element = class { checkVisibility(asked) { return asked; } };
    const { visibilityProperty, opacityProperty } = Function('dom', `'use strict'; return ${canBeSeen}`)(dom).call(path[0]);
    assert.equal(visibilityProperty, true);
    return opacityProperty;
  };
  assert.equal(counts(OPAQUE, 'div'), true);
  // A code is often drawn in boxes of its own, behind a field that nobody can see.
  assert.equal(counts('input', 'div'), false);
  // These are drawn without what is around them.
  assert.equal(counts(OPAQUE, TOP, 'div'), false);
});

test('no picture of two pages, after a stop, or longer than the application takes', async () => {
  await openToSee({ png: 'A'.repeat(8 * 1024 * 1024) });
  assert.match((await shot(A)).error, /too large/);

  await openToSee();
  const { 'Page.getFrameTree': tree } = answers;
  answers['Page.captureScreenshot'] = () => {
    answers['Page.getFrameTree'] = (...args) => {
      const answer = tree(...args);
      if (!args[2]) answer.frameTree.frame.loaderId = 'new';
      return answer;
    };
    return { data: PNG };
  };
  assert.match((await shot(A)).error, /changed/);

  await openToSee();
  const go = hold('Page.captureScreenshot');
  const taking = shot(A);
  await until('it is taken', pictures);
  await ask('stop', { stop: 1 });
  go();
  assert.ok((await taking).error);
});
