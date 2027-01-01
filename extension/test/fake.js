// A Chrome that remembers what it was asked for, with the extension loaded.
import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';

const listeners = () => {
  const all = [];
  return { addListener: f => all.push(f), fire: (...args) => all.forEach(f => f(...args)) };
};
const events = names => Object.fromEntries(names.map(name => [name, listeners()]));

export const USER = 1;
const WINDOW = 10;

/** What the extension asked Chrome for, in order: method, params, tab and session. */
export const calls = [];
/** Answers in place of `{}`, by method. */
export const answers = {};
export const alarms = [];
/** What Chrome knows of a tab besides its id. */
export const tabs = {};
/** Of windows that are not `normal`, by their id. */
export const windowStates = {};
/** Tabs the debugger is attached to. */
export const attached = new Set();
/** Everything sent to the application since the last port was opened. */
export let sent = [];
export let port = null;
/** Whether it runs, so that the bridge finds it. And what is in the folder of the extension. */
export const application = { isThere: true };
export const folder = { version: JSON.parse(readFileSync(new URL('../manifest.json', import.meta.url))).version };
/** What the extension keeps. With the yes from before, unless a test has begun without. */
export const stored = globalThis.stored ?? { agreed: true };
/** Whatever tells of tabs that nobody has named. */
export const looks = [];
/** What the page of the extension was told. */
export const told = [];
let shown = USER;
let ids = 0;

const note = async (method, params, tab, session) => {
  calls.push({ method, params, tab, session });
  return (await answers[method]?.(params, tab, session)) ?? {};
};

// A tab that is still attached must not keep the tests from ending.
const { setInterval } = globalThis;
globalThis.setInterval = (...args) => setInterval(...args).unref();

/** Left attached by an earlier service worker, and by somebody else. */
attached.add(77);
const targets = [{ tabId: 77, attached: true }, { tabId: 78, attached: true }, { tabId: 79, attached: false }, { attached: true }];

const look = (what, answer) => async () => (looks.push(what), answer());

globalThis.fetch = async url => {
  assert.equal(url, 'chrome-extension://ours/manifest.json');
  if (!folder.version) throw new TypeError('Failed to fetch');
  return { json: async () => ({ version: folder.version }) };
};
globalThis.chrome = {
  storage: {
    ...events(['onChanged']),
    local: {
      get: async () => ({ ...stored }),
      async set(values) {
        const changes = Object.fromEntries(Object.entries(values).filter(([key, value]) => stored[key] !== value)
          .map(([key, newValue]) => [key, { oldValue: stored[key], newValue }]));
        Object.assign(stored, values);
        if (Object.keys(changes).length) chrome.storage.onChanged.fire(changes, 'local');
      },
      remove: async key => void delete stored[key],
    },
  },
  action: events(['onClicked']),
  extension: { isAllowedFileSchemeAccess: async () => answers.isAllowedFileSchemeAccess ?? true },
  runtime: {
    ...events(['onInstalled', 'onStartup', 'onMessage']),
    openOptionsPage: () => note('openOptionsPage'),
    sendMessage: async message => void told.push(message),
    getURL: path => `chrome-extension://ours/${path}`,
    reload: () => note('reload'),
    connectNative(host) {
      assert.equal(host, 'io.github.emehmet.cursorious');
      sent = [];
      const mine = { ...events(['onMessage', 'onDisconnect']), isOpen: true };
      mine.postMessage = message => {
        if (!mine.isOpen) throw new Error('Attempting to use a disconnected port object');
        if (port === mine) sent.push(structuredClone(message));
      };
      // The one who ends it hears nothing of it.
      mine.disconnect = () => (mine.isOpen = false);
      if (application.isThere) queueMicrotask(() => mine.onMessage.fire({ event: 'connected' }));
      return (port = mine);
    },
  },
  alarms: { ...events(['onAlarm']), create: (name, when) => alarms.push({ name, ...when }) },
  debugger: {
    ...events(['onEvent', 'onDetach']),
    getTargets: look('getTargets', () => targets),
    async attach({ tabId }) {
      await note('attach', undefined, tabId);
      if (attached.has(tabId)) throw new Error('Another debugger is already attached');
      attached.add(tabId);
    },
    async detach({ tabId }) {
      await note('detach', undefined, tabId);
      if (!attached.delete(tabId)) throw new Error('Debugger is not attached');
    },
    async sendCommand({ tabId, sessionId }, method, params) {
      if (!attached.has(tabId)) throw new Error('Debugger is not attached');
      if (method === 'Runtime.enable') {
        const auxData = { isDefault: true, frameId: sessionId ?? `main ${tabId}` };
        const context = { id: 1, uniqueId: `${tabId} ${sessionId}`, auxData };
        happens(tabId, 'Runtime.executionContextCreated', { context }, sessionId);
      }
      const answer = await note(method, params, tabId, sessionId);
      if (method === 'Page.getFrameTree' && !answer.frameTree) {
        return { frameTree: { frame: { id: sessionId ?? `main ${tabId}`, url: 'https://a.example/', loaderId: 'first' } } };
      }
      return method === 'Page.addScriptToEvaluateOnNewDocument'
        ? { identifier: `script ${++ids}` }
        : answer;
    },
  },
  tabs: {
    ...events(['onActivated', 'onCreated']),
    query: look('tabs', () => [
      { id: USER, windowId: WINDOW, url: 'https://user.example/', title: 'User', active: true, index: 0 },
    ]),
    create: async params => (await note('tabs.create', params), { id: 100 + ++ids }),
    get: async id => ({ id, ...tabs[id] }),
    group: async params => (await note('tabs.group', params), params.groupId ?? 500 + ++ids),
    update: (tab, params) => note('tabs.update', params, tab),
    remove: tab => note('tabs.remove', undefined, tab),
  },
  tabGroups: {
    get: async id => ({ id, windowId: WINDOW }),
    update: (id, params) => note('tabGroups.update', { id, ...params }),
  },
  windows: {
    WINDOW_ID_NONE: -1,
    ...events(['onCreated', 'onFocusChanged', 'onRemoved']),
    getLastFocused: async () => ({ id: WINDOW }),
    get: async id => ({ id, state: windowStates[id] ?? 'normal' }),
    update: (id, params) => note('windows.update', { id, ...params }),
    getAll: look('windows', () => [{ id: WINDOW, focused: true, tabs: [{ id: shown, active: true }] }]),
  },
};

await import('../background.js');
/** What the start of the service worker has done. It waits until old guards are off. */
await new Promise(done => setTimeout(done, 2500));
export const tooEarly = calls.some(c => c.method === 'detach');
await new Promise(done => setTimeout(done, 800));
export const atStart = calls.splice(0);
export const leftAtStart = [...attached];
// Only its own test is about that.
attached.clear();

/** Lets everything run that does not wait for a timer. */
export const settle = () => new Promise(done => setImmediate(() => setImmediate(done)));
export async function until(what, isThere, ms = 2500) {
  const end = Date.now() + ms;
  while (!isThere()) {
    assert.ok(Date.now() < end, `never happened: ${what}`);
    await new Promise(done => setTimeout(done, 5));
  }
}

/** Chrome ends the port, and everything is let go. */
export function closePort() {
  port.isOpen = false;
  port.onDisconnect.fire();
}
/** A new port, as if Cursorious had been started again. */
export async function start() {
  for (const method of Object.keys(answers)) delete answers[method];
  if (port.isOpen) closePort();
  await until('every tab is let go', () => attached.size === 0);
  show(USER);
  chrome.alarms.onAlarm.fire({ name: alarms.at(-1).name });
  await settle();
  calls.length = 0;
  alarms.length = 0;
}

/** One command. Its answer without the id, once it is there. */
export async function ask(cmd, fields = {}, ms) {
  const id = ++ids;
  const from = port;
  from.onMessage.fire({ id, stop: 0, cmd, ...fields });
  let answer;
  await until(`an answer to ${cmd}`, () => (answer = sent.find(m => m.id === id)), ms);
  const { id: _, ...rest } = answer;
  return rest;
}

/** An event of the debugger. */
export const happens = (tabId, method, params, sessionId) =>
  chrome.debugger.onEvent.fire({ tabId, sessionId }, method, params);
/** Another tab becomes the active one of the only window. */
export function show(tab) {
  if (tab === shown) return;
  shown = tab;
  chrome.tabs.onActivated.fire({ tabId: tab, windowId: WINDOW });
}
export const methods = tab => calls.filter(c => c.tab === tab).map(c => c.method);
export const eventsSent = name => sent.filter(m => m.event === name);
/** Holds back every answer to a method until the returned function is called. */
export function hold(method) {
  let go;
  const gate = new Promise(done => (go = done));
  answers[method] = () => gate;
  return go;
}
