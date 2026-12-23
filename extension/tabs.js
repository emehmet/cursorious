// The tabs of Chrome, and those the debugger is attached to.
import { AHEAD, BINDING, GUARD, OFF, ON, WOULD_ASK } from './guard.js';
import { check, send } from './link.js';

const DEBUGGER = '1.3';
/** This long after a press a new tab counts as its result. */
const SOON = 3000;
/** Longest wait for a page that may not answer, for example during a dialog. */
const PATIENCE = 300;
/** The same for all frames of a page together. */
const FRAMES = 1000;
const LONGEST_PAYLOAD = 64 * 1024;
const LONGEST_TEXT = 10_000;
const MOST_TOLD = 50;

/** What is attached or about to be, by the id of the tab. */
const attached = new Map();
/** The last attaching or letting go of a tab. The next one waits for its end. */
const turns = new Map();
/** For dialogs and held requests. Never used twice. */
let numbers = 0;

const wait = ms => new Promise(done => setTimeout(done, ms));
/** Ends in time and never fails. */
const briefly = work => Promise.race([Promise.allSettled([work].flat()), wait(PATIENCE)]);

const EMPTY = 'about:blank';
const web = address => {
  try {
    const url = new URL(address);
    return /^https?:$/.test(url.protocol) ? url.href : null;
  } catch {
    return null;
  }
};

// --- Talking to a tab

const newState = tab => ({
  tab,
  /** A call works in it. Otherwise it is idle, and nothing is held back. */
  isOn: false,
  isReady: false,
  isGone: false,
  /** The page itself is `null`, frames with a process of their own have an id. */
  sessions: new Map([[null, {}]]),
  /** Those of the page's own scripts, with their session, frame and number there. */
  contexts: new Map(),
  /** Frames that are being prepared. */
  preparing: new Set(),
  main: null,
  held: new Map(),
  dialog: null,
  dialogAt: 0,
  /** Dialogs answered between two calls, for the next one. */
  told: [],
  pressedAt: 0,
  /** When a guard has last spoken of unsaved text, by its frame. */
  unsaved: new Map(),
  timer: 0,
});

const tell = (state, session, method, params) =>
  chrome.debugger.sendCommand(session ? { tabId: state.tab, sessionId: session } : { tabId: state.tab }, method, params);

function working(tab) {
  const state = attached.get(tab);
  if (!state?.isOn || !state.isReady) throw new Error('The tab is not attached.');
  return state;
}

/** `frame` is one of `frames()`, or null for the page itself. */
export const command = async (tab, frame, method, params) =>
  tell(working(tab), frame?.session ?? null, method, params);

async function tree(state, session) {
  const all = [];
  const add = ({ frame, childFrames }) => {
    all.push({ frame: frame.id, parent: frame.parentId ?? null, session, url: frame.url });
    childFrames?.forEach(add);
  };
  add((await tell(state, session, 'Page.getFrameTree')).frameTree);
  return all;
}
/** The page first, then every frame in it. */
export const frames = async tab => allFrames(working(tab));
async function allFrames(state) {
  const [page, ...rest] = [...state.sessions.keys()].map(session => tree(state, session));
  // A frame may go at any time, but not the page.
  const others = await Promise.allSettled(rest);
  return [...(await page), ...others.flatMap(o => o.value ?? [])];
}

/** In every frame. `undefined` stands for one that did not answer in time. */
function everywhere(state, expression, session) {
  const contexts = [...state.contexts].filter(([, of]) => session === undefined || of.session === session);
  return Promise.all(contexts.map(async ([uniqueContextId, of]) => {
    const params = { expression, uniqueContextId, returnByValue: true };
    const run = tell(state, of.session, 'Runtime.evaluate', params).then(a => a.result?.value ?? null, () => null);
    return Promise.race([run, wait(PATIENCE)]);
  }));
}

// --- Attaching and letting go

const focus = (state, session, enabled) =>
  tell(state, session, 'Emulation.setFocusEmulationEnabled', { enabled });

/** Holds page loads back and catches new tabs from now on. */
async function watch(state, session) {
  const mine = state.sessions.get(session);
  const [on] = await Promise.all([
    tell(state, session, 'Page.addScriptToEvaluateOnNewDocument', { source: ON }),
    everywhere(state, ON, session),
    tell(state, session, 'Fetch.enable', { patterns: [{ resourceType: 'Document' }] }),
  ]);
  mine.on = on.identifier;
}
/** The opposite, in every session. A frozen page must not delay it. */
function unwatch(state) {
  const each = [...state.sessions].flatMap(([session, mine]) => [
    tell(state, session, 'Fetch.disable'),
    focus(state, session, false),
    mine.on && tell(state, session, 'Page.removeScriptToEvaluateOnNewDocument', { identifier: mine.on }),
  ]);
  return briefly([...each, everywhere(state, OFF)]);
}

/** `still` fails when this is no longer wanted, and is asked after every wait. */
async function prepare(state, session, still) {
  const say = async (method, params) => {
    const answer = await tell(state, session, method, params);
    still();
    return answer;
  };
  if (state.isOn) await focus(state, session, true);
  still();
  await say('Page.enable');
  await say('Runtime.enable');
  await say('Runtime.addBinding', { name: BINDING });
  await say('Page.addScriptToEvaluateOnNewDocument', { source: GUARD });
  await everywhere(state, GUARD, session);
  still();
  if (!session) state.main = (await tree(state, null))[0].frame;
  still();
  await say('Network.enable');
  // Measured: a page load answered by a service worker is never held.
  await say('Network.setBypassServiceWorker', { bypass: true });
  if (state.isOn) await watch(state, session);
  still();
  // Measured: in a frame of another site that does not wait the guard comes too
  // late, and unsaved text is not reported.
  await say('Target.setAutoAttach', { autoAttach: true, waitForDebuggerOnStart: true, flatten: true });
}

/** Frames and workers wait for this. After a `detach` they go on by themselves. */
const letRun = (state, session) => tell(state, session, 'Runtime.runIfWaitingForDebugger').catch(() => {});

function prepareFrame(state, session) {
  state.sessions.set(session, {});
  const still = () => {
    if (state.isGone || !state.sessions.has(session)) throw new Error('gone');
  };
  // It fails when the frame goes, and then there is nothing to hold.
  const work = prepare(state, session, still).catch(() => {}).then(() => letRun(state, session));
  state.preparing.add(work);
  work.then(() => state.preparing.delete(work));
}

/** After everything else that attaches this tab or lets it go. */
function inTurn(tab, work) {
  const mine = Promise.resolve(turns.get(tab)).then(work);
  const end = mine.catch(() => {}).then(() => turns.get(tab) === end && turns.delete(tab));
  turns.set(tab, end);
  return mine;
}

export const attach = (tab, stop) => inTurn(tab, async () => {
  check(stop);
  const before = attached.get(tab);
  if (before?.isOn) return;
  const state = before ?? newState(tab);
  attached.set(tab, state);
  state.isOn = true;
  // Until the end of this, an `idle` lets it go.
  state.isReady = false;
  tellOpen(state);
  const still = () => {
    check(stop);
    if (state.isGone) throw new Error('Chrome has let the tab go.');
  };
  try {
    if (before) {
      await Promise.all([...state.sessions.keys()].map(async session => {
        const work = Promise.all([focus(state, session, true), watch(state, session)]);
        await (session ? work.catch(() => {}) : work);
      }));
    } else {
      await chrome.debugger.attach({ tabId: tab }, DEBUGGER);
      still();
      await prepare(state, null, still);
      let isLate = false;
      const late = wait(FRAMES).then(() => (isLate = true));
      // Frames in frames come up only on the way.
      while (state.preparing.size && !isLate) await Promise.race([Promise.all(state.preparing), late]);
    }
    still();
  } catch (error) {
    await letGo(state);
    // The reason is the stop, not what came of it.
    check(stop);
    throw error;
  }
  state.isReady = true;
  state.timer = setInterval(() => everywhere(state, ON), AHEAD / 3);
});

/**
 * Whatever waits for an answer gets a no, as Chrome would send what is held and
 * the page would stay frozen. Also called for a tab whose attaching has not ended.
 */
async function letGo(state) {
  if (!state.isGone) {
    state.isGone = true;
    state.isOn = false;
    attached.delete(state.tab);
    clearInterval(state.timer);
    const { dialog } = state;
    await briefly([
      dialog && !dialog.isOfUser && answerDialog(state, dialog, false),
      ...failHeld(state),
    ]);
    await unwatch(state);
  }
  await chrome.debugger.detach({ tabId: state.tab }).catch(() => {});
}

export async function release(tab) {
  const state = attached.get(tab);
  if (!state) return;
  // Does not wait for its turn, but the next attach waits for this.
  const work = letGo(state);
  const before = turns.get(tab);
  const end = Promise.allSettled([before, work]).then(() => turns.get(tab) === end && turns.delete(tab));
  turns.set(tab, end);
  await work;
}
export const releaseAll = async () => {
  await Promise.all([...attached.keys()].map(release));
};

/** Between two calls: attached, but the page behaves as it always does. */
export async function idle(tab) {
  const state = attached.get(tab);
  if (!state?.isOn) return;
  if (!state.isReady) return release(tab);
  state.isOn = false;
  clearInterval(state.timer);
  const { dialog } = state;
  if (dialog) settleAlone(state, dialog);
  await briefly(failHeld(state));
  await unwatch(state);
}

// --- Dialogs of the page

const answerDialog = (state, dialog, accept) => {
  if (state.dialog === dialog) state.dialog = null;
  return tell(state, dialog.session, 'Page.handleJavaScriptDialog', { accept }).catch(() => {});
};
const tellDialog = (state, { number, kind, text }, answered) =>
  send({ event: 'dialog', tab: state.tab, dialog: number, kind, text, answered });

/**
 * One nobody has been asked about, or no longer. Chrome treats hidden tabs the
 * same way. In a tab the user looks at it is theirs, and so is leaving a page.
 */
function settleAlone(state, dialog) {
  dialog.isOfUser = dialog.kind === 'beforeunload' || [...shown.values()].includes(state.tab);
  if (!dialog.isOfUser) answerDialog(state, dialog, dialog.kind === 'alert');
  return !dialog.isOfUser;
}
/** Those answered since the last command. */
export function tellAnswered(tab) {
  const state = attached.get(tab);
  state?.told.splice(0).forEach(dialog => tellDialog(state, dialog, true));
}
/** One the user has not answered. From now on it belongs to the call. */
function tellOpen(state) {
  if (!state.dialog) return;
  state.dialog.isOfUser = false;
  tellDialog(state, state.dialog, false);
}

export async function answer(tab, number, accept) {
  const state = attached.get(tab);
  if (state?.dialog?.number === number) await answerDialog(state, state.dialog, accept);
}

// --- Page loads

const pass = (state, { session, request }) =>
  tell(state, session, 'Fetch.continueRequest', { requestId: request }).catch(() => {});
const fail = (state, { session, request }) =>
  tell(state, session, 'Fetch.failRequest', { requestId: request, errorReason: 'Aborted' }).catch(() => {});
function failHeld(state) {
  const all = [...state.held.values()];
  state.held.clear();
  return all.map(one => fail(state, one));
}

export async function decide(hold, isAllowed) {
  for (const state of attached.values()) {
    const one = state.held.get(hold);
    state.held.delete(hold);
    if (one) await (isAllowed ? pass : fail)(state, one);
  }
}

async function holdRequest(state, session, { requestId, frameId, request }) {
  const one = { session, request: requestId };
  const isPage = !session && frameId === state.main;
  // A frame without a document has nothing to lose yet.
  const isLeft = isPage || [...state.contexts.values()].some(c => c.frame === frameId);
  if (!state.isOn || !isLeft) return pass(state, one);
  const hold = ++numbers;
  if (isPage) state.held.set(hold, one);
  // What a guard has said before the request comes by another way. Answers of
  // its process come that way too, so then it is here. Measured: a page that is
  // held gives none until it is decided, and this waits its whole time.
  await briefly([...state.sessions.keys()].map(of => tell(state, of, 'Runtime.evaluate', { expression: '0' })));
  const unsaved = await takeUnsaved(state, frameId);
  if (isPage) {
    if (!state.held.has(hold)) return;
  } else {
    if (!unsaved || !state.isOn) return pass(state, one);
    state.held.set(hold, one);
  }
  send({ event: 'held', hold, tab: state.tab, url: request.url, unsaved });
}

/** Whether the guard of this frame, or of one inside it, has just spoken. Once. */
async function takeUnsaved(state, frame) {
  for (const [of, at] of state.unsaved) if (Date.now() - at > SOON) state.unsaved.delete(of);
  const parents = new Map();
  if (frame !== state.main && [...state.unsaved.keys()].some(of => of !== frame)) {
    await briefly(allFrames(state).then(all => all.forEach(f => parents.set(f.frame, f.parent))));
  }
  // One whose place is not known counts as inside, or its text could be lost.
  const isInside = of =>
    of === frame || frame === state.main || (of !== state.main && isInside(parents.get(of) ?? frame));
  const mine = [...state.unsaved.keys()].filter(isInside);
  mine.forEach(of => state.unsaved.delete(of));
  return mine.length > 0;
}

export async function go(tab, address, stop) {
  const state = working(tab);
  const url = web(address);
  if (!url) throw new Error('Only http and https addresses can be opened.');
  // One that does not answer may have something to lose as well.
  const asks = await everywhere(state, WOULD_ASK);
  check(stop);
  if (asks.some(asks => asks === true || asks === undefined)) throw new Error('unsaved');
  const { errorText } = await command(tab, null, 'Page.navigate', { url });
  if (errorText) throw new Error(errorText);
}

// --- What the guard says

/** Notes a press, as a new tab right after it is wanted. */
export const pressing = tab => (working(tab).pressedAt = Date.now());

/** The page can say this too, so it is checked like any other input. */
function hear(state, session, payload, context) {
  if (!state.isOn || typeof payload !== 'string' || payload.length > LONGEST_PAYLOAD) return;
  let said;
  try {
    said = JSON.parse(payload);
  } catch {
    return;
  }
  if (said?.what === 'unload') {
    const of = [...state.contexts.values()].find(c => c.session === session && c.id === context);
    state.unsaved.set(of?.frame ?? null, Date.now());
  }
  // An empty one is often a window for signing in that gets its address later.
  const url = said?.what === 'popup' && (said.url === EMPTY ? EMPTY : typeof said.url === 'string' && web(said.url));
  if (!url || Date.now() - state.pressedAt > SOON) return;
  state.pressedAt = 0;
  send({ event: 'popup', tab: state.tab, url, sized: said.sized === true, post: said.post === true });
}

// --- Events of the debugger

const on = {
  'Runtime.executionContextCreated'(state, session, { context }) {
    const { isDefault, frameId } = context.auxData ?? {};
    if (isDefault) state.contexts.set(context.uniqueId, { session, frame: frameId, id: context.id });
  },
  'Runtime.executionContextDestroyed'(state, session, { executionContextUniqueId }) {
    state.contexts.delete(executionContextUniqueId);
  },
  'Runtime.executionContextsCleared'(state, session) {
    for (const [context, of] of state.contexts) if (of.session === session) state.contexts.delete(context);
  },
  'Runtime.bindingCalled'(state, session, { name, payload, executionContextId }) {
    if (name === BINDING) hear(state, session, payload, executionContextId);
  },
  'Page.frameNavigated'(state, session, { frame }) {
    if (!session && !frame.parentId) state.main = frame.id;
  },
  'Page.javascriptDialogOpening'(state, session, { type, message }) {
    const text = String(message).slice(0, LONGEST_TEXT);
    const dialog = { session, number: ++numbers, kind: type, text, isOfUser: false };
    state.dialog = dialog;
    state.dialogAt = Date.now();
    if (state.isOn) tellDialog(state, dialog, false);
    else if (settleAlone(state, dialog) && state.told.length < MOST_TOLD) state.told.push(dialog);
  },
  'Page.javascriptDialogClosed'(state) {
    state.dialog = null;
    // The page stood still, and so does the time after a press.
    state.pressedAt += Date.now() - state.dialogAt;
    if (state.isOn) everywhere(state, ON);
  },
  'Fetch.requestPaused': holdRequest,
  'Target.attachedToTarget'(state, session, { sessionId, targetInfo }) {
    if (targetInfo.type === 'iframe') prepareFrame(state, sessionId);
    else letRun(state, sessionId);
  },
  'Target.detachedFromTarget'(state, session, { sessionId }) {
    state.sessions.delete(sessionId);
    on['Runtime.executionContextsCleared'](state, sessionId);
  },
};
chrome.debugger.onEvent.addListener(({ tabId, sessionId }, method, params) => {
  const state = attached.get(tabId);
  if (state && Object.hasOwn(on, method)) on[method](state, sessionId ?? null, params);
});

/** Not after a `detach` of our own. */
chrome.debugger.onDetach.addListener(({ tabId }, reason) => {
  const state = attached.get(tabId);
  if (!state) return;
  tellAnswered(tabId);
  state.isGone = true;
  state.isOn = false;
  attached.delete(tabId);
  clearInterval(state.timer);
  send({ event: 'detached', tab: tabId, reason });
});

// --- The tabs the user has

/** The active tab of every window. */
const shown = new Map();
/** The window with the focus. None while another application has it. */
let front = null;

let lastTold = Promise.resolve();
/** One after the other, as the application goes by the last one. */
const tellVisible = (window, before, focused) => {
  const tab = shown.get(window);
  if (tab === undefined) return;
  lastTold = lastTold.then(async () => {
    // Measured: `onCreated` does not always name it yet.
    const opener = (await chrome.tabs.get(tab).catch(() => null))?.openerTabId ?? null;
    send({ event: 'visible', tab, before, focused, opener });
  });
};
/** At the beginning, once for every window. */
export async function tellShown() {
  for (const window of await chrome.windows.getAll({ populate: true })) {
    if (window.focused) front = window.id;
    const tab = window.tabs.find(tab => tab.active);
    if (tab) shown.set(window.id, tab.id);
    tellVisible(window.id, null, window.focused);
  }
}
chrome.tabs.onActivated.addListener(({ tabId, windowId }) => {
  const before = shown.get(windowId) ?? null;
  shown.set(windowId, tabId);
  tellVisible(windowId, before, windowId === front);
});
chrome.windows.onFocusChanged.addListener(window => {
  const last = front;
  front = window === chrome.windows.WINDOW_ID_NONE ? null : window;
  if (last === front) return;
  tellVisible(last, null, false);
  tellVisible(front, null, true);
});
chrome.windows.onRemoved.addListener(window => {
  shown.delete(window);
  if (front === window) front = null;
});

export const list = async () =>
  (await chrome.tabs.query({})).map(({ id, windowId, url, title, active }) => ({
    tab: id, window: windowId, url: url ?? '', title: title ?? '', active,
  }));

/** In its window. Neither the window nor Chrome comes to the front. */
export const activate = async tab => {
  await chrome.tabs.update(tab, { active: true });
};

/** Our groups, by window and name. The user may have one with the same name. */
const groups = new Map();

export async function open(name, stop) {
  if (typeof name !== 'string' || !name) throw new Error('The group needs a name.');
  const { id: windowId } = await chrome.windows.getLastFocused({ windowTypes: ['normal'] });
  check(stop);
  const { id: tab } = await chrome.tabs.create({ windowId, url: EMPTY, active: false });
  try {
    check(stop);
    await group(tab, windowId, name);
    check(stop);
  } catch (error) {
    // Nobody will hear of it, so it must not stay behind.
    await chrome.tabs.remove(tab).catch(() => {});
    throw error;
  }
  return { tab };
}
async function group(tab, windowId, name) {
  const key = `${windowId} ${name}`;
  const known = groups.has(key) && (await chrome.tabGroups.get(groups.get(key)).catch(() => null));
  // The user may have closed it or taken it to another window.
  if (known && known.windowId === windowId) return chrome.tabs.group({ tabIds: [tab], groupId: known.id });
  const id = await chrome.tabs.group({ tabIds: [tab], createProperties: { windowId } });
  groups.set(key, id);
  await chrome.tabGroups.update(id, { title: name });
}
