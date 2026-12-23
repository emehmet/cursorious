// A page of one element, as far as `aim` asks Chrome about it.
import { answers, ask, happens } from './fake.js';

export const SITE = 'https://a.example';
const NODE = 5;

/**
 * What Chrome says of it. A test changes this, also between two commands. `hit`
 * is the node on top, `facts` what `inspect` finds and `arrives` where the gate
 * sees the input: true, false or null for nowhere. `from` is the context that says so,
 * and `isWritten` whether a text has been written. `left` is how long ago the page was
 * about to be left. Then the gate gives null, or false for `stays`, if it is not shut.
 * `secrets` is what is in other fields, or null if that cannot be found out.
 */
export const page = {};
export function begin(tab = 7) {
  Object.assign(page, {
    hit: NODE, loader: 'L1', role: 'button', name: 'Save', item: null, leaves: false, around: [], marks: [false, false],
    arrives: true, from: 9, left: 1e6, stays: true, isWritten: true, rect: [10, 20, 100, 40], isReached: true, url: `${SITE}/`, frame: null, keyboard: true, value: '', secrets: [], isSecretNow: false,
    facts: {
      tag: 'button', isEditor: false, isLabel: false, isInput: false, isLost: false, opens: null, takes: 'text', isDisabled: false,
      editable: false, canvas: false, href: null, action: null, submits: false, search: false, download: false, secret: false,
      secretForm: false, hasInputs: false, text: 'Save', around: [], labels: [],
    },
  });
  let [shut, expected] = [null, null];
  const object = node => (node === null ? { type: 'object', subtype: 'null', value: null } : { objectId: `node ${node}` });
  const nodeOf = id => Number(/\d+/.exec(id)?.[0]);
  const parts = () => [page.hit, page.hit, page.hit, page.item, null, ...page.around.map((_, i) => 100 + i)];
  const functions = {
    find: () => ({ result: object(page.hit) }),
    places: () => ({ result: { value: page.rect ? [page.rect] : [] } }),
    isReachedBy: () => ({ result: { value: page.isReached } }),
    inspect: ([known]) => ({ result: known.objectId ? { value: page.facts } : { objectId: 'list' } }),
    askGuard: () => ({ result: { value: page.marks } }),
    expect: ([number]) => ({ result: { value: number.value === shut && !!(expected = shut) } }),
    choose: ([text]) => ({ result: text.value === page.option ? { value: true } : {} }),
    hasKeyboard: () => ({ result: { value: page.keyboard ? { isEmpty: !page.value } : null } }),
    valueOf: () => ({ result: { value: page.value } }),
  };
  const arrives = () => {
    if (expected === null || page.arrives === null) return;
    const payload = JSON.stringify({ number: expected, isRight: page.arrives, isWritten: page.isWritten });
    expected = null;
    happens(tab, 'Runtime.bindingCalled', { name: 'cursoriousArrived', executionContextId: page.from, payload });
  };
  Object.assign(answers, {
    'Page.getFrameTree': () => ({
      frameTree: { frame: { id: `main ${tab}`, url: page.url, securityOrigin: new URL(page.url).origin, loaderId: page.loader } },
    }),
    'Page.createIsolatedWorld': () => ({ executionContextId: 9 }),
    'Runtime.evaluate': ({ expression }) => {
      if (expression.startsWith('[innerWidth')) return { result: { value: [900, 600, 2] } };
      const number = /\.shut\((\d+), /.exec(expression)?.[1];
      if (number) {
        shut = Number(number);
        return { result: { value: page.left } };
      }
      if (/\.stays\(/.test(expression)) return { result: { value: page.stays } };
      if (/\.isThere\(/.test(expression)) return { result: { value: page.keyboard } };
      if (/secrets\?/.test(expression)) return { result: page.secrets ? { objectId: 'marks' } : { value: null } };
      return expression === 'document' ? { result: { objectId: 'document' } } : { result: { value: false } };
    },
    'Runtime.callFunctionOn': ({ functionDeclaration, arguments: args }) => {
      const name = /^function (\w+)/.exec(functionDeclaration)[1];
      page.asked?.(name);
      return functions[name]?.(args) ?? { result: {} };
    },
    'Runtime.getProperties': ({ objectId }) => ({
      result: objectId === 'marks' ? [] : parts().map((node, i) => ({ name: String(i), value: i === 4 ? { value: page.leaves } : object(node) })),
    }),
    'DOM.describeNode': ({ objectId }) => ({ node: { backendNodeId: nodeOf(objectId) } }),
    'DOM.resolveNode': ({ backendNodeId }) => ({ object: object(backendNodeId) }),
    'Accessibility.getPartialAXTree': ({ objectId }) => {
      const [role, name] = page.around[nodeOf(objectId) - 100] ?? [page.role, page.name];
      return { nodes: [{ role: { value: role }, name: { value: name } }] };
    },
    'Accessibility.getFullAXTree': () => ({ nodes: [] }),
    'DOMSnapshot.captureSnapshot': () => {
      if (!page.secrets) throw new Error('It cannot be found out.');
      const strings = [`main ${tab}`, 'INPUT', 'type', 'password', 'text', ...page.secrets];
      const all = [NODE, ...page.secrets.map((_, i) => 200 + i)];
      return { strings, documents: [{
        frameId: 0, scrollOffsetX: 0, scrollOffsetY: 0, layout: { nodeIndex: [], bounds: [], styles: [] },
        nodes: {
          backendNodeId: all, nodeName: all.map(() => 1), nodeValue: all.map(() => -1),
          attributes: all.map((_, i) => [2, i || page.isSecretNow ? 3 : 4]),
          inputValue: { index: page.secrets.map((_, i) => i + 1), value: page.secrets.map((_, i) => i + 5) }, textValue: { index: [], value: [] },
        },
      }] };
    },
    'Input.dispatchMouseEvent': ({ type }) => type === 'mousePressed' && arrives(),
    'Input.dispatchKeyEvent': ({ type }) => type !== 'keyUp' && arrives(),
    'Input.insertText': ({ text }) => {
      if (page.arrives) page.value += text;
      arrives();
    },
  });
}

export const aim = async (query = { x: 50, y: 40 }, tab = 7) => ask('aim', { tab, sites: [SITE], ...query });
/** Aims at a point and presses there. */
export async function press(tab = 7, fields = {}) {
  if (!page.facts || !answers['Runtime.callFunctionOn']) begin(tab);
  const { ok, error } = await aim(undefined, tab);
  return error ? { error } : ask('press', { tab, aim: ok.token, count: 1, ...fields });
}
/** Holds the answer to every press back until the returned function is called. */
export function holdPress() {
  const answer = answers['Input.dispatchMouseEvent'];
  let go;
  const gate = new Promise(done => (go = done));
  answers['Input.dispatchMouseEvent'] = async params => {
    await gate;
    return answer(params);
  };
  return go;
}
