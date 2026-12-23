// A page of one element, as far as `aim` asks Chrome about it.
import { answers, ask, happens } from './fake.js';

export const SITE = 'https://a.example';
const NODE = 5;

/**
 * What Chrome says of it. A test changes this, also between two commands. `hit`
 * is the node on top, `facts` what `inspect` finds and `arrives` where the guard
 * sees the input: true, false or null for nowhere.
 */
export const page = {};
export function begin(tab = 7) {
  Object.assign(page, {
    hit: NODE, loader: 'L1', role: 'button', name: 'Save', item: null, leaves: false, around: [], marks: [false, false],
    arrives: true, rect: [10, 20, 100, 40], isReached: true, url: `${SITE}/`, frame: null, keyboard: true, value: '',
    facts: {
      tag: 'button', isEditor: false, isLabel: false, isInput: false, isLost: false, opens: null, takes: 'text',
      editable: false, canvas: false, href: null, submits: false, search: false, download: false, secret: false,
      secretForm: false, hasInputs: false, text: 'Save', around: [], labels: [],
    },
  });
  let armed = null;
  const object = node => (node === null ? { type: 'object', subtype: 'null', value: null } : { objectId: `node ${node}` });
  const nodeOf = id => Number(/\d+/.exec(id)?.[0]);
  const parts = () => [page.hit, page.hit, page.hit, page.item, null, ...page.around.map((_, i) => 100 + i)];
  const functions = {
    find: () => ({ result: object(page.hit) }),
    findFrame: () => ({ result: object(null) }),
    places: () => ({ result: { value: page.rect ? [page.rect] : [] } }),
    isReachedBy: () => ({ result: { value: page.isReached } }),
    inspect: ([known]) => ({ result: known.objectId ? { value: page.facts } : { objectId: 'list' } }),
    askGuard: ([, number]) => {
      if (number.value !== null && page.marks) armed = number.value;
      return { result: { value: page.marks } };
    },
    choose: ([text]) => ({ result: text.value === page.option ? { value: true } : {} }),
    hasKeyboard: () => ({ result: { value: page.keyboard ? { isEmpty: !page.value } : null } }),
    valueOf: () => ({ result: { value: page.value } }),
  };
  const arrives = () => {
    if (armed === null || page.arrives === null) return;
    const payload = JSON.stringify({ what: 'input', number: armed, isRight: page.arrives });
    armed = null;
    happens(tab, 'Runtime.bindingCalled', { name: 'cursoriousAsk', executionContextId: 1, payload });
  };
  Object.assign(answers, {
    'Page.getFrameTree': () => ({
      frameTree: { frame: { id: `main ${tab}`, url: page.url, securityOrigin: new URL(page.url).origin, loaderId: page.loader } },
    }),
    'Page.createIsolatedWorld': () => ({ executionContextId: 9 }),
    'Runtime.evaluate': ({ expression }) => {
      if (expression.startsWith('[innerWidth')) return { result: { value: [900, 600, 2] } };
      return expression === 'document' ? { result: { objectId: 'document' } } : { result: { value: false } };
    },
    'Runtime.callFunctionOn': ({ functionDeclaration, arguments: args }) => {
      const name = /^function (\w+)/.exec(functionDeclaration)[1];
      page.asked?.(name);
      return functions[name]?.(args) ?? { result: {} };
    },
    'Runtime.getProperties': () => ({
      result: parts().map((node, i) => ({ name: String(i), value: i === 4 ? { value: page.leaves } : object(node) })),
    }),
    'DOM.describeNode': ({ objectId }) => ({ node: { backendNodeId: nodeOf(objectId) } }),
    'DOM.resolveNode': ({ backendNodeId }) => ({ object: object(backendNodeId) }),
    'Accessibility.getPartialAXTree': ({ objectId }) => {
      const [role, name] = page.around[nodeOf(objectId) - 100] ?? [page.role, page.name];
      return { nodes: [{ role: { value: role }, name: { value: name } }] };
    },
    'Input.dispatchMouseEvent': ({ type }) => type === 'mousePressed' && arrives(),
    'Input.dispatchKeyEvent': ({ type }) => type !== 'keyUp' && arrives(),
    'Input.insertText': ({ text }) => void (page.value += text),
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
