// The tabs the debugger is attached to.
import { AHEAD, ASKS, BINDING, GUARD, LEAVE, ON, WOULD_ASK, leaveBy, off } from './guard.js';
import { ARRIVED, GATE, HOLD, STAY, WORLD } from './gate.js';
import { EMPTY, Told, check, send } from './link.js';
import { expect } from './opened.js';
import { CRASHED, say, tell, web } from './talk.js';
import {
  ACTIVE, SOON, answerDialog, catchAllFiles, catchFiles, dialogCloses, dialogOpens, downloadBegins, filesWanted, isMoving, originOf,
  settleAlone, tellKept, tellOpen, wantsMore, wantsTab,
} from './wants.js';
import { begun, isLeaving, isShown, isUntouched } from './windows.js';

const DEBUGGER = '1.3';
/** Longest wait for a page that may not answer, for example during a dialog. */
const PATIENCE = 300;
/** For one that is only busy, also as the whole Mac is. */
const SLOW = 1500;
/** The same for the frames that come with a page, all together. */
const FRAMES = 1000;
/** And before an input, for one that is only busy. The gates stay shut longer than this. */
const BUSY = 3000;
const busy = site => `A part of the page${site ? ` from ${site}` : ''} does not answer, so nothing was sent to the page. Look again.`;
/** Until a page that was about to be left is gone, or stays. */
const LEAVES = 1000;
const LONGEST_PAYLOAD = 64 * 1024;
const ASLEEP = 'This tab is asleep. Open its address in a new tab, or ask the user to open this one.';

/** What is attached or about to be, by the id of the tab. */
const attached = new Map();
/** The last attaching or letting go of a tab. The next one waits for its end. */
const turns = new Map();
/** How often a tab was told to go idle or was let go. An older attach gives up. */
const endings = new Map();
const raise = tab => endings.set(tab, (endings.get(tab) ?? 0) + 1);
/** For held requests and inputs. Never used twice. */
let numbers = 0;

const wait = ms => new Promise(done => setTimeout(done, ms));
/** Ends in time and never fails. */
const briefly = (work, ms = PATIENCE) => Promise.race([Promise.allSettled([work].flat()), wait(ms)]);

// --- Talking to a tab

const newState = tab => ({
  tab,
  /** A call works in it. Otherwise it is idle, and nothing is held back. */
  isOn: false,
  isReady: false,
  /** On the way to idle or to its end: page loads are still caught, nobody is asked. */
  isEnding: false,
  isGone: false,
  /** Changes whenever it is switched on or off. */
  turn: 0,
  /** The way to its end, once that has begun. */
  leaving: null,
  /** The page itself is `null`, frames with a process of their own have an id. */
  sessions: new Map([[null, { waiting: new Set() }]]),
  /** Those of the page's own scripts, with their session, frame and number there. */
  contexts: new Map(),
  /** The same of the gates, see gate.js. */
  worlds: new Map(),
  /** Frames that are being prepared. */
  preparing: new Set(),
  main: null,
  /** Of the document in it now, and its address. */
  loader: null,
  url: '',
  held: new Map(),
  /** The last request that was let through. */
  allowed: null,
  dialog: null,
  dialogAt: 0,
  /** The number of the last one, and how it was closed, once it is. */
  last: 0,
  accepted: null,
  /** What has come between two calls, for the next one, and how much more there was. */
  kept: [],
  leftOut: 0,
  catchesFiles: false,
  /** The field that a page has asked files for last. */
  wish: null,
  /** For a new tab that is wanted, and then 0. */
  pressedAt: 0,
  /** The last input of the agent. */
  inputAt: 0,
  /** How many new tabs and the like were only told in this call, or not even that. */
  refused: 0,
  /** Ends when the guards are off everywhere. */
  offs: null,
  /** The page is about to leave in a way that only Chrome can ask about. */
  isLeaving: false,
  /** What was secret in the document `page` when it was last looked at, see `hide` in read.js, and `common` as in `tellRows`. */
  memory: { page: null, frames: new Map(), common: new Set() },
  /** What the guards have said of pages that are left, by frame: `asks` and `at`. */
  reports: new Map(),
  /** Called with the next report. */
  onReport: [],
  /** Input that is on its way, by its number: from which frame its arrival counts, and what was said. */
  inputs: new Map(),
  /** Lets go of the button or key that is down for the page. */
  letUp: null,
  /** Until its end no new frame begins to run. */
  shut: null,
  /** What shuts a frame meanwhile. */
  shutting: null,
  timer: 0,
});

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
    all.push({
      frame: frame.id, parent: frame.parentId ?? null, session, url: frame.url,
      origin: frame.securityOrigin, loader: frame.loaderId,
    });
    childFrames?.forEach(add);
  };
  add((await tell(state, session, 'Page.getFrameTree')).frameTree);
  return all;
}
/** The page first, then every frame in it. */
export const frames = async tab => allFrames(working(tab));
async function allFrames(state) {
  const late = wait(PATIENCE).then(() => []);
  const [page, ...rest] = [...state.sessions].map(async ([session, { frame, url }]) => {
    if (!session) return tree(state, null);
    // A frame may go at any time, or be busy. Then only its last address is known.
    const all = await Promise.race([tree(state, session).catch(() => []), late]);
    return all.length || !state.sessions.has(session) ? all : [{ frame, parent: null, session, url }];
  });
  return [...(await page), ...(await Promise.all(rest)).flat()];
}
/** The unique number of the page's own scripts in this frame, if any can run. */
export const contextOf = (tab, { frame, session }) =>
  [...working(tab).contexts].find(([, of]) => of.session === session && of.frame === frame)?.[0];

/** The same as a number that counts only in its session. */
export const scriptsOf = (tab, { frame, session }) =>
  [...working(tab).contexts.values()].find(of => of.session === session && of.frame === frame)?.id;
export const memory = tab => working(tab).memory;
export const wishOf = tab => working(tab).wish;
/** Whether the page cannot answer: one of its dialogs is open or it is about to leave. */
export async function stuck(tab, ms) {
  const state = working(tab);
  const isHeld = () => [...state.held.values()].some(one => one.isPage);
  for (const end = Date.now() + ms; Date.now() < end; await wait(10)) if (state.dialog || isHeld()) return true;
  return false;
}
/** Gives a function that fails once the tab was let go or is no longer worked in. */
export function following(tab) {
  const state = working(tab);
  const { turn } = state;
  return () => {
    if (attached.get(tab) !== state || state.turn !== turn) throw new Error('The tab was let go meanwhile.');
  };
}

/** In every frame. `undefined` stands for one that did not answer in time. */
function everywhere(state, expression, session, ms = PATIENCE) {
  const contexts = [...state.contexts].filter(([, of]) => session === undefined || of.session === session);
  return Promise.all(contexts.map(async ([uniqueContextId, of]) => {
    const params = { expression, uniqueContextId, returnByValue: true };
    const run = tell(state, of.session, 'Runtime.evaluate', params).then(a => a.result?.value ?? null, () => null);
    return Promise.race([run, wait(ms)]);
  }));
}

// --- Attaching and letting go

const focus = (state, session, enabled) =>
  tell(state, session, 'Emulation.setFocusEmulationEnabled', { enabled });

/** While it is on, new frames wait for `letRun`, so that the guard is there first. */
const attachFrames = (state, session) =>
  tell(state, session, 'Target.setAutoAttach', {
    autoAttach: true, waitForDebuggerOnStart: state.isOn, flatten: true,
  });
/** Frames wait for this, and workers too. After a `detach` they go on by themselves. */
const letRun = (state, session) => tell(state, session, 'Runtime.runIfWaitingForDebugger').catch(() => {});

/**
 * With the guard itself, as a page can take over the switch while it is off. Never
 * while a page leaves, or Chrome would not ask about its text.
 */
const guardOn = (state, session) => state.isLeaving || everywhere(state, `${GUARD}; ${ON}`, session);

/** Holds page loads back and catches new tabs from now on. */
async function watch(state, session) {
  const { turn } = state;
  const [{ identifier }] = await Promise.all([
    tell(state, session, 'Page.addScriptToEvaluateOnNewDocument', { source: ON }),
    guardOn(state, session),
    tell(state, session, 'Fetch.enable', { patterns: [{ resourceType: 'Document' }] }),
  ]);
  if (state.turn === turn) state.sessions.get(session).on = identifier;
  // It was switched off meanwhile, and perhaps on again with a script of its own.
  else await removeScript(state, session, identifier);
}
/** Switches on again what `idle` has switched off. */
const resume = (state, session) =>
  Promise.all([focus(state, session, true), watch(state, session), attachFrames(state, session)]);
/**
 * A document that comes without a request, for example from the pages Chrome keeps
 * for going back. It may be older than the attachment. Whoever looks at it asks
 * for its site, as always.
 */
async function takeBack(state, session) {
  // Measured: its scripts are told of a little later.
  for (const ms of [0, 50, 200]) {
    await wait(ms);
    if (!state.sessions.has(session)) return;
    const all = await tree(state, session).catch(() => []);
    // Before the guard here too, see `prepare`.
    await Promise.allSettled(all.map(frame => inWorld(state, frame, state.shutting ?? STAY)));
    await (state.isOn ? guardOn(state, session) : everywhere(state, GUARD, session));
  }
}
const removeScript = (state, session, identifier) =>
  tell(state, session, 'Page.removeScriptToEvaluateOnNewDocument', { identifier }).catch(() => {});

/**
 * The guards are off before page loads are let through, or a page could be left
 * without a question from anybody. One that is busy hears of it late, but after
 * AHEAD they are off by themselves. New tabs are caught as long as they can come of
 * the last input.
 */
function guardOff(state) {
  const scripts = [...state.sessions].flatMap(([session, mine]) => {
    const { on } = mine;
    mine.on = undefined;
    return on ? removeScript(state, session, on) : [];
  });
  const opens = state.isGone ? 0 : Math.max(0, state.inputAt + ACTIVE - Date.now());
  state.offs = everywhere(state, off(opens), undefined, AHEAD);
  return Promise.all([state.offs, ...scripts]);
}
/** A guard has spoken of unsaved text, and the request that belongs to it is on its way. */
async function awaitRequests(state) {
  const end = Date.now() + PATIENCE;
  const isComing = () => [...state.reports.values()].some(r => r.asks && Date.now() - r.at < PATIENCE);
  // The page can speak again and again.
  while (isComing() && Date.now() < end) await wait(5);
}
async function unwatch(state) {
  await state.offs;
  await awaitRequests(state);
  // Some are still being checked. A little more than that can take.
  if (!state.isGone) await briefly([...state.held.values()].map(one => one.check), PATIENCE + 100);
  if (state.held.size) await briefly(failHeld(state));
  await briefly([...state.sessions].flatMap(([session, { isPrepared }]) => [
    tell(state, session, 'Fetch.disable'),
    focus(state, session, false),
    attachFrames(state, session),
    isPrepared || letRun(state, session),
  ]).concat(catchAllFiles(state, false)));
}

/** The page itself, once it is there. */
const shows = (state, { frame, loader, url }) => Object.assign(state, { main: frame, loader, url });

/** `still` fails when this is no longer wanted, and is asked after every wait. */
async function prepare(state, session, still) {
  const say = async (method, params) => {
    const answer = await tell(state, session, method, params);
    still();
    return answer;
  };
  const { turn } = state;
  if (state.isOn) await focus(state, session, true);
  still();
  // It tells of a crash.
  await say('Inspector.enable');
  await say('Page.enable');
  // A page that Chrome has loaded ahead would be there without a request.
  if (!session) await tell(state, null, 'Page.setPrerenderingAllowed', { isAllowed: false }).catch(() => {});
  still();
  await say('Runtime.enable');
  await say('Runtime.addBinding', { name: BINDING });
  await say('Runtime.addBinding', { name: ARRIVED, executionContextName: WORLD });
  // Before the guard, which keeps `beforeunload` from all who listen later.
  await say('Page.addScriptToEvaluateOnNewDocument', { source: GATE, worldName: WORLD });
  await say('Page.addScriptToEvaluateOnNewDocument', { source: GUARD });
  if (!session) shows(state, (await tree(state, null))[0]);
  still();
  // As early as possible, as whoever listens first hears of an event first. A frame
  // that waits has no document yet, and the script above comes first there.
  if (!state.sessions.get(session).isWaiting) {
    await briefly(tree(state, session).then(all => Promise.allSettled(all.map(frame => inWorld(state, frame, STAY)))));
  }
  still();
  await everywhere(state, GUARD, session);
  still();
  await say('Network.enable');
  // Measured: a page load answered by a service worker is never held.
  await say('Network.setBypassServiceWorker', { bypass: true });
  // Until here an attach leaves this session out, as the guard has to come first.
  state.sessions.get(session).isPrepared = true;
  if (state.catchesFiles) catchFiles(state, session);
  if (state.isOn) await Promise.all([state.turn !== turn && focus(state, session, true), watch(state, session)]);
  still();
  // Measured: in a frame of another site that does not wait the guard comes too
  // late, and unsaved text is not reported.
  await attachFrames(state, session);
  still();
}

function prepareFrame(state, session, { targetId, url }, isWaiting, around) {
  state.sessions.set(session, { frame: targetId, url, around, isWaiting, waiting: new Set() });
  const still = () => {
    if (state.isGone || !state.sessions.has(session)) throw new Error('gone');
  };
  // It fails when the frame goes, and then there is nothing to hold.
  const work = prepare(state, session, still).catch(() => {}).then(() => state.shut).then(() => letRun(state, session));
  state.preparing.add(work);
  work.then(() => state.preparing.delete(work));
}

/** Notes work on a tab, so that the next attach waits for it as well. */
function occupy(tab, work) {
  const end = Promise.allSettled([turns.get(tab), work]).then(() => turns.get(tab) === end && turns.delete(tab));
  turns.set(tab, end);
  return work;
}
const detach = tab => chrome.debugger.detach({ tabId: tab }).catch(() => {});

export function attach(tab, stop) {
  const ending = endings.get(tab);
  const still = state => {
    check(stop);
    if (endings.get(tab) !== ending) throw new Error('The tab was let go meanwhile.');
    if (state?.isGone) throw new Error('Chrome has let the tab go.');
  };
  // After everything else that attaches this tab or lets it go.
  return occupy(tab, Promise.all([turns.get(tab), cleanUp()]).then(async () => {
    still();
    const before = attached.get(tab);
    if (before?.isOn) return;
    const state = before ?? newState(tab);
    attached.set(tab, state);
    state.isOn = true;
    state.refused = 0;
    state.turn++;
    // Until the end of this, an `idle` lets it go.
    state.isReady = false;
    tellOpen(state);
    try {
      if (before) {
        await Promise.all([...state.sessions].map(async ([session, { isPrepared }]) => {
          if (isPrepared) await (session ? resume(state, session).catch(() => {}) : resume(state, session));
        }));
      } else {
        // One that saves memory, or was not loaded yet since Chrome has started.
        const { discarded, status } = await chrome.tabs.get(tab).catch(() => ({}));
        if (discarded || status === 'unloaded') throw new Told(ASLEEP);
        still(state);
        await chrome.debugger.attach({ tabId: tab }, DEBUGGER);
        still(state);
        await prepare(state, null, () => still(state));
      }
      let isLate = false;
      const late = wait(FRAMES).then(() => (isLate = true));
      // Frames in frames come up only on the way.
      while (state.preparing.size && !isLate) await Promise.race([Promise.all(state.preparing), late]);
      still(state);
    } catch (error) {
      await letGo(state);
      // That may have been over before Chrome had attached.
      await detach(tab);
      // The reason is the stop, not what came of it.
      still();
      throw error;
    }
    state.isReady = true;
    state.timer = setInterval(() => state.isLeaving || everywhere(state, ON), AHEAD / 3);
  }));
}

/**
 * Whatever waits for an answer gets a no, as Chrome would send what is held and
 * the page would stay frozen. Also called for a tab whose attaching has not ended.
 */
const letGo = state => (state.leaving ??= leave(state));
async function leave(state) {
  const { tab, dialog } = state;
  Object.assign(state, { isGone: true, isOn: false, isEnding: true });
  state.turn++;
  clearInterval(state.timer);
  await briefly([
    state.letUp?.(),
    dialog && !dialog.isOfUser && answerDialog(state, dialog, false),
    ...failHeld(state),
    guardOff(state),
    state.main && inWorld(state, { session: null, frame: state.main }, `${GATE}.free()`).catch(() => {}),
  ]);
  await unwatch(state);
  tellKept(state);
  await detach(tab);
  if (attached.get(tab) === state) attached.delete(tab);
}

/** Waits for no other command, like `idle`. */
export async function release(tab) {
  raise(tab);
  const state = attached.get(tab);
  if (state) await occupy(tab, letGo(state));
}
export const releaseAll = async () => {
  await Promise.all([...attached.keys()].map(release));
};

/** Between two calls: attached, but the page behaves as it always does. */
export async function idle(tab) {
  raise(tab);
  const state = attached.get(tab);
  if (!state?.isOn) return;
  await (state.isReady ? occupy(tab, rest(state)) : release(tab));
}
async function rest(state) {
  Object.assign(state, { isOn: false, isEnding: true });
  state.turn++;
  clearInterval(state.timer);
  if (state.dialog) settleAlone(state, state.dialog);
  await briefly([state.letUp?.(), ...failHeld(state, one => one.isTold), guardOff(state)]);
  await unwatch(state);
  if (state.isGone) return;
  // What came too late for an answer Chrome has let go itself.
  state.held.clear();
  state.isEnding = false;
}

/**
 * A service worker that was ended leaves its tabs attached, together with what
 * it has held. Nobody can decide that any more, so the page stays.
 */
async function leftBehind() {
  for (const { tabId, attached } of await chrome.debugger.getTargets()) {
    if (!attached || tabId === undefined) continue;
    const say = (method, params) => chrome.debugger.sendCommand({ tabId }, method, params);
    say('Page.handleJavaScriptDialog', { accept: false }).catch(() => {});
    const stopLoading = () => say('Page.stopLoading').then(() => true, () => false);
    // Chrome refuses it for a tab that somebody else is attached to.
    if (!(await stopLoading())) continue;
    // Its guards listen only to that worker, and are off by themselves after this.
    await wait(AHEAD);
    await stopLoading();
    await detach(tabId);
  }
}
let cleaned = null;
/** Once, and not before the user has agreed, as Chrome names all tabs for it. */
export const cleanUp = () => (cleaned ??= leftBehind().catch(() => {}));

// --- Dialogs of the page

/** Before the next command. */
export function tellEarlier(tab) {
  const state = attached.get(tab);
  if (state) tellKept(state);
}
/** Gives how it was really closed, as the user may have been faster in the tab. */
export async function answer(tab, number, accept) {
  const state = attached.get(tab);
  if (state?.dialog?.number !== number) return { accepted: state?.last === number ? state.accepted : null };
  const isOurs = await answerDialog(state, state.dialog, accept);
  return { accepted: isOurs ? accept : state.accepted };
}

// --- Page loads

const pass = (state, { session, request }) =>
  tell(state, session, 'Fetch.continueRequest', { requestId: request }).catch(() => {});
const fail = (state, { session, request }) =>
  tell(state, session, 'Fetch.failRequest', { requestId: request, errorReason: 'Aborted' }).catch(() => {});
function failHeld(state, isMeant = () => true) {
  const all = [...state.held].filter(([, one]) => isMeant(one));
  return all.map(([hold, one]) => {
    state.held.delete(hold);
    return fail(state, one);
  });
}

export async function decide(hold, isAllowed) {
  for (const state of attached.values()) {
    const one = state.held.get(hold);
    if (!one?.isTold) continue;
    state.held.delete(hold);
    if (isAllowed) state.allowed = one.request;
    await (isAllowed ? pass : fail)(state, one);
  }
}

async function holdRequest(state, session, { requestId, redirectedRequestId, frameId, request }) {
  const isPage = !session && frameId === state.main;
  const one = { session, request: requestId, isPage, isTold: false, check: null };
  // A frame without a document has nothing to lose yet.
  const isLeft = isPage || [...state.contexts.values()].some(c => c.frame === frameId);
  if (!isLeft || !(state.isOn || state.isEnding)) return pass(state, one);
  if (isPage && state.isGone) {
    state.reports.clear();
    return fail(state, one);
  }
  const { isOn } = state;
  const hold = ++numbers;
  state.held.set(hold, one);
  // The page was asked before the first request, not before a redirect.
  const isRedirect = redirectedRequestId && redirectedRequestId === state.allowed;
  one.check = isRedirect ? Promise.resolve(false) : isUnsaved(state, frameId, isPage);
  const unsaved = await one.check;
  if (!state.held.has(hold)) return;
  if (state.isOn && (isPage || unsaved)) {
    one.isTold = true;
    return send({ event: 'held', hold, tab: state.tab, url: request.url, unsaved, from: originOf(state.url) });
  }
  // Nobody can be asked any more, so a page that needs it stays.
  state.held.delete(hold);
  return (unsaved || (isPage && isOn) ? fail : pass)(state, one);
}

/**
 * Whether text would be lost. The guards have said so before the request, but by
 * another way, so it may still be coming.
 */
async function isUnsaved(state, frame, isPage) {
  const now = Date.now();
  if (isPage) {
    const isMissing = () =>
      [...state.contexts.values()].some(c => !(state.reports.get(c.frame)?.at >= now - PATIENCE));
    const late = wait(PATIENCE).then(() => true);
    while (isMissing() && !(await Promise.race([late, new Promise(done => state.onReport.push(done))])));
  } else {
    // Answers of its process come the same way. Measured: a page that is held
    // itself gives none until it is decided.
    await briefly([...state.sessions.keys()].map(of => tell(state, of, 'Runtime.evaluate', { expression: '0' })));
  }
  return takeReports(state, frame);
}

/** What the guard of this frame, and those of frames inside it, have said. Once. */
async function takeReports(state, frame) {
  const { reports } = state;
  for (const [of, { at }] of reports) if (Date.now() - at > SOON) reports.delete(of);
  const parents = new Map();
  if (frame !== state.main && [...reports.keys()].some(of => of !== frame)) {
    await briefly(allFrames(state).then(all => all.forEach(f => parents.set(f.frame, f.parent))));
  }
  // One whose place is not known counts as inside, or its text could be lost.
  const isInside = of =>
    of === frame || frame === state.main || (of !== state.main && isInside(parents.get(of) ?? frame));
  const mine = [...reports].filter(([of]) => isInside(of));
  mine.forEach(([of]) => reports.delete(of));
  return mine.some(([, { asks }]) => asks);
}

export async function go(tab, address, stop) {
  const state = working(tab);
  const url = web(address);
  if (!url) throw new Error('Only http and https addresses can be opened.');
  // What the user can go back to stays, also in a tab opened here.
  const isNew = begun.has(tab) && (await history(tab))?.isEmpty;
  check(stop);
  // The empty page has nothing to lose, and on a busy Mac it may take long to say so.
  if (isNew) begun.set(tab, url);
  else {
    // Whether Chrome itself would ask, for every frame. A press is not looked at like
    // this: a page that then stays would have heard for nothing that it is left.
    const asks = await everywhere(state, WOULD_ASK, undefined, SLOW);
    check(stop);
    if (asks.includes(true)) throw new Error('unsaved');
    // It may have something to lose as well.
    if (asks.includes(undefined)) throw new Error('The page does not answer.');
  }
  const { errorText } = await command(tab, null, 'Page.navigate', { url });
  // A page that could not be loaded is in the history as well.
  if (isNew) await forgetEmpty(tab);
  if (errorText) throw new Error(errorText);
}

/**
 * For a tab that was opened here, which only the application knows. It stays attached
 * meanwhile, so whatever the page still asks does not come up in front of the user.
 * One that has never shown a page needs neither, as nobody can have done anything there.
 */
export async function close(tab, stop) {
  const now = await chrome.tabs.get(tab);
  if (isLeaving(now)) throw new Error('leaving');
  if (!isUntouched(now)) {
    const asks = await everywhere(working(tab), ASKS, undefined, SLOW);
    check(stop);
    if (asks.includes(true)) throw new Error('unsaved');
    if (asks.some(one => one !== false)) throw new Error('The page does not answer.');
  }
  check(stop);
  // The user has gone there, or has nothing else open in that window.
  if (isShown(tab)) throw new Error('shown');
  await chrome.tabs.remove(tab);
  begun.delete(tab);
}

/** Null while Chrome changes from one page to the next. */
async function history(tab) {
  const answer = await command(tab, null, 'Page.getNavigationHistory').catch(() => null);
  if (!answer) return null;
  const beginsEmpty = answer.entries?.[0]?.url === EMPTY;
  return { beginsEmpty, isEmpty: beginsEmpty && answer.entries.length === 1, at: answer.currentIndex };
}
/**
 * Measured: going back to the empty page a tab begins with needs no request, so
 * text would be lost without a question. And `go` ends a little before Chrome
 * has noted the new page, when forgetting does nothing yet.
 */
async function forgetEmpty(tab) {
  for (let tries = 0; tries < 10; tries++) {
    const now = await history(tab);
    if (now && !now.beginsEmpty) return begun.delete(tab);
    if (now?.at) await command(tab, null, 'Page.resetNavigationHistory').catch(() => {});
    else await wait(20);
  }
}

// --- What the guard says

/**
 * An input is about to be sent. A new tab right after it is wanted. What is sent
 * here gets there first.
 */
export function pressing(tab) {
  const state = working(tab);
  state.pressedAt = state.inputAt = Date.now();
  catchAllFiles(state, true);
}

/**
 * A button or key is about to go down. Should the tab be let go or rest before it is
 * up again, `params` are sent at once, as nothing else can be after that. The page may
 * be busy with the first one, so nobody waits for its end. Gives what to call before
 * it goes up in the usual way.
 */
export function holding(tab, frame, method, params) {
  const state = working(tab);
  const letUp = () => {
    state.letUp = null;
    return tell(state, frame.session, method, params).catch(() => {});
  };
  state.letUp = letUp;
  return () => {
    if (state.letUp === letUp) state.letUp = null;
  };
}

/** Runs in the world of its own that a frame has. */
const inWorld = async (state, frame, expression) => (await runIn(state, frame, expression)).value;
/** The same, and also gives the number of that world. The next document has another one. */
async function runIn(state, { session, frame }, expression) {
  // A busy frame takes its time for every single answer.
  const known = [...state.worlds.values()].findLast(of => of.session === session && of.frame === frame);
  if (known) {
    const work = inContext(state, { session, context: known.id }, expression);
    const done = await work.then(value => ({ value, context: known.id }), () => null);
    if (done) return done;
  }
  const { executionContextId } = await tell(state, session, 'Page.createIsolatedWorld', { frameId: frame, worldName: WORLD });
  const value = await inContext(state, { session, context: executionContextId }, expression);
  return { value, context: executionContextId };
}
async function inContext(state, { session, context }, expression) {
  const params = { expression, contextId: context, returnByValue: true };
  const { result, exceptionDetails } = await tell(state, session, 'Runtime.evaluate', params);
  if (exceptionDetails) throw new Error('The gate does not answer.');
  return result?.value;
}

/** One that waits for its guard cannot get any input yet, and one that has crashed never does. */
const isRunning = (state, session) => {
  const { isPrepared, isWaiting, isCrashed } = state.sessions.get(session) ?? { isWaiting: true };
  return !isCrashed && (isPrepared || !isWaiting);
};
/** All these sessions, the page first. */
const running = state =>
  [...state.sessions].filter(([session]) => isRunning(state, session)).map(([session, { url }]) => ({ session, url }));
/** Fails with the site of a frame that does not answer in time. */
async function inTime(state, late, frames, work) {
  const missing = new Set(frames);
  const all = Promise.all(frames.map(async frame => {
    const answer = await work(frame).catch(() => null);
    missing.delete(frame);
    return answer;
  }));
  const answers = await Promise.race([all, late]);
  if (answers) return answers;
  const url = web([...missing].find(({ session }) => session)?.url ?? '');
  throw new Told(busy(url && new URL(url).origin));
}

/**
 * From now on no frame of the tab lets any input through, see gate.js. Then one
 * node is named with `expect`, and at the end, whatever has happened, `open` is
 * called. `kind` is press, key or text.
 */
export async function shut(tab, kind) {
  const state = working(tab);
  const late = wait(BUSY).then(() => null);
  for (let tries = 0; ; tries++) {
    // Only when all answer they are shut, as the user cannot press anything there meanwhile.
    await inTime(state, late, running(state), ({ session }) => tree(state, session));
    const input = await shutOnce(state, kind, late);
    // The next page may be there at any moment, and what is sent would go to it.
    if (input.left >= LEAVES) return input;
    await input.open();
    if (tries === 2) throw new Error('changed');
    await wait(LEAVES - input.left);
  }
}
async function shutOnce(state, kind, late) {
  const number = ++numbers;
  const input = { from: null, isRight: undefined, isWritten: false, isSaid: null };
  const isSaid = new Promise(done => (input.isSaid = done));
  state.inputs.set(number, input);
  let goOn;
  state.shut = new Promise(done => (goOn = done));
  const shutting = (state.shutting = `${GATE}.shut(${number}, ${JSON.stringify(kind)})`);
  const scripts = [];
  let all = [];
  let left = 0;
  let main = null;
  let isOver = false;

  const open = async () => {
    isOver = true;
    state.inputs.delete(number);
    if (state.shutting === shutting) state.shutting = null;
    goOn();
    const openIn = frames => Promise.allSettled(frames.map(frame => inWorld(state, frame, `${GATE}.open(${number})`)));
    const removed = scripts.map(({ session, script }) => script.then(({ identifier }) => removeScript(state, session, identifier)));
    // Documents that came meanwhile have shut themselves.
    const isNew = ({ loader }) => !all.some(one => one.loader === loader);
    const late = Promise.allSettled(removed).then(() => allFrames(state)).then(now => openIn(now.filter(isNew)));
    await briefly([openIn(all), late]);
  };
  /** Frames come and go, so one that fails is looked for once more. */
  const shutAll = async mayFail => {
    const sessions = running(state);
    const trees = await inTime(state, late, sessions, ({ session }) => tree(state, session));
    all = trees.flatMap(one => one ?? []);
    const isMissing = sessions.some(({ session }, i) => !trees[i] && isRunning(state, session));
    // Each gives how long ago its document was about to be left.
    const done = await inTime(state, late, all, frame => runIn(state, frame, shutting));
    ({ value: left, context: main } = done[0] ?? {});
    if (isOver || (!isMissing && done.every(one => typeof one?.value === 'number'))) return;
    if (!mayFail) throw new Error('changed');
    await shutAll(false);
  };
  /** Whether the page stays until what is sent now is there, and since when that is known. */
  let since = 0;
  const stays = async () => {
    since = Date.now();
    // Not in the next page, which has shut itself as well.
    return (await inContext(state, { session: null, context: main }, `${GATE}.stays(${number})`)) === true;
  };
  try {
    // First for the documents that are still to come, so that none is left out.
    for (const [session, { url, isCrashed }] of state.sessions) {
      if (isCrashed) continue;
      const script = tell(state, session, 'Page.addScriptToEvaluateOnNewDocument', { source: shutting, worldName: WORLD });
      scripts.push({ session, url, script });
    }
    // What is sent to a frame after that also comes there after that.
    await shutAll(true);
    await inTime(state, late, scripts, one => one.script);
  } catch (error) {
    await open();
    throw error;
  }
  const arrived = async ms => {
    await Promise.race([isSaid, wait(ms)]);
    return input.isRight;
  };
  return {
    number, open, left, stays,
    /** Half of that time is for the way to the page. */
    isCertain: () => Date.now() - since < HOLD / 2,
    /** Only what this context says of its own counts as a yes. */
    from: (session, context) => (input.from = { session, context }),
    /** True or false, or undefined if nothing came in time. */
    arrived,
    /** The same after all of a key or a text. The page may have sent the keyboard on before it was written. */
    async ended(ms) {
      if (!(await arrived(ms))) return input.isRight;
      // What was said until now is here before the answer to this. The page may be gone by then.
      const isThere = await Promise.race([inContext(state, input.from, `${GATE}.isThere(${number})`).catch(() => null), wait(ms)]);
      return input.isRight && (kind !== 'text' || input.isWritten || isThere === true);
    },
  };
}
/** A no counts from anywhere, and stays. */
function hearArrival(state, session, payload, context) {
  const { number, isRight, isWritten } = JSON.parse(payload);
  const input = state.inputs.get(number);
  if (!input) return;
  const { from } = input;
  const isItsOwn = from?.session === session && from.context === context;
  input.isRight = input.isRight !== false && isRight === true && isItsOwn;
  input.isWritten ||= isWritten === true && isItsOwn;
  input.isSaid();
}

/**
 * Until the page has heard that it may leave. While the page itself is busy nothing
 * runs in it, but a frame of another site must not keep the guards off by that. The
 * time of a dialog is that of the user, so after one the frame gets its time anew.
 */
async function mayLeave(state, session, context) {
  const run = expression =>
    tell(state, session, 'Runtime.evaluate', { expression, contextId: context, returnByValue: true }).then(a => a.result?.value, () => null);
  if (!session) return void (await run(LEAVE));
  for (let hadDialog = true; hadDialog;) {
    hadDialog = false;
    let [isOver, isTooLate] = [false, false];
    let end = Date.now() + AHEAD;
    run(leaveBy(end)).then(value => ([isOver, isTooLate] = [true, value === false]));
    while (!isOver && Date.now() < end + PATIENCE) {
      await wait(10);
      if (!state.dialog) continue;
      hadDialog = true;
      end = Date.now() + AHEAD;
    }
    if (!isTooLate) return;
  }
}
/**
 * Closing a page and going back may send no request that could be held. So Chrome
 * has to ask itself, and until then the guards of all frames are off.
 */
async function leaves(state, session, context) {
  if (!state.isOn || state.isLeaving) return;
  state.isLeaving = true;
  await everywhere(state, off(AHEAD), undefined, AHEAD);
  await mayLeave(state, session, context);
  await wait(PATIENCE);
  state.isLeaving = false;
  // With the end of a dialog they are on again too.
  if (state.isOn && !state.dialog) guardOn(state);
}
/** A page has opened a tab without its guard. Where the user looks at the page, it may have been them. */
function getsPast(state, url, sized, post) {
  if (!state.isOn && !isMoving(state)) return;
  expect(state.tab, url, isShown(state.tab) ? null : () => wantsTab(state, { what: 'popup', url: url || EMPTY, sized, post }));
}

/** The page can say this too, so it is checked like any other input. */
function hear(state, session, payload, context) {
  if (typeof payload !== 'string' || payload.length > LONGEST_PAYLOAD) return;
  let said;
  try {
    said = JSON.parse(payload);
  } catch {
    return;
  }
  if (said?.what === 'unload') {
    const of = [...state.contexts.values()].find(c => c.session === session && c.id === context);
    state.reports.set(of?.frame ?? null, { asks: said.asks === true, at: Date.now() });
    state.onReport.splice(0).forEach(done => done());
  }
  if (/^(popup|app)$/.test(said?.what)) wantsTab(state, said);
  if (/^(pip|print)$/.test(said?.what)) wantsMore(state, { what: said.what });
  if (said?.what === 'leaves') leaves(state, session, context);
  // From now on it is all of the user.
  if (said?.what === 'user' && !state.isOn && isShown(state.tab)) {
    state.inputAt = 0;
    everywhere(state, off(0));
  }
}

// --- Events of the debugger

const on = {
  'Runtime.executionContextCreated'(state, session, { context }) {
    const { isDefault, frameId } = context.auxData ?? {};
    const of = isDefault ? state.contexts : context.name === WORLD ? state.worlds : null;
    of?.set(context.uniqueId, { session, frame: frameId, id: context.id });
    // The guard of a new document is switched on by its own script.
    if (isDefault && state.isLeaving) tell(state, session, 'Runtime.evaluate', { expression: off(AHEAD), uniqueContextId: context.uniqueId }).catch(() => {});
  },
  'Runtime.executionContextDestroyed'(state, session, { executionContextUniqueId }) {
    for (const all of [state.contexts, state.worlds]) all.delete(executionContextUniqueId);
  },
  'Runtime.executionContextsCleared'(state, session) {
    for (const all of [state.contexts, state.worlds]) for (const [context, of] of all) if (of.session === session) all.delete(context);
  },
  'Runtime.bindingCalled'(state, session, { name, payload, executionContextId }) {
    if (name === BINDING) hear(state, session, payload, executionContextId);
    if (name === ARRIVED) hearArrival(state, session, payload, executionContextId);
  },
  'Page.frameNavigated'(state, session, { frame, type }) {
    if (!session && !frame.parentId) shows(state, { frame: frame.id, loader: frame.loaderId, url: frame.url });
    const mine = state.sessions.get(session);
    if (session && mine?.frame === frame.id) mine.url = frame.url;
    if (type === 'BackForwardCacheRestore') takeBack(state, session);
  },
  'Inspector.targetCrashed'(state, session) {
    const mine = state.sessions.get(session);
    if (!mine) return;
    mine.isCrashed = true;
    for (const fail of mine.waiting) fail(new Error(CRASHED));
    on['Runtime.executionContextsCleared'](state, session);
  },
  'Inspector.targetReloadedAfterCrash'(state, session) {
    const mine = state.sessions.get(session);
    if (!mine) return;
    mine.isCrashed = false;
    // It has missed what was switched meanwhile.
    if (state.isOn && mine.isPrepared) resume(state, session).catch(() => {});
    takeBack(state, session);
  },
  'Page.javascriptDialogOpening': dialogOpens,
  'Page.javascriptDialogClosed'(state, session, params) {
    // The page stood still, and so does the time after a press.
    state.pressedAt += Date.now() - state.dialogAt;
    dialogCloses(state, params);
    state.inputAt += Date.now() - state.dialogAt;
    if (state.isOn) guardOn(state);
  },
  'Page.windowOpen': (state, session, { url, windowFeatures = [] }) =>
    getsPast(state, url, windowFeatures.some(one => /^(left|top|width|height)=/.test(one)), false),
  'Page.frameRequestedNavigation'(state, session, { url, disposition, reason }) {
    if (/^new(Tab|Window)$/.test(disposition)) getsPast(state, url, false, reason === 'formSubmissionPost');
  },
  'Page.downloadWillBegin': (state, session, params) => downloadBegins(state, params),
  'Page.fileChooserOpened': filesWanted,
  'Fetch.requestPaused': holdRequest,
  'Target.attachedToTarget'(state, session, { sessionId, targetInfo, waitingForDebugger }) {
    if (targetInfo.type === 'iframe') prepareFrame(state, sessionId, targetInfo, waitingForDebugger, session);
    else say(state.tab, sessionId, 'Runtime.runIfWaitingForDebugger').catch(() => {});
  },
  'Target.detachedFromTarget'(state, session, { sessionId }) {
    const waiting = state.sessions.get(sessionId)?.waiting ?? [];
    state.sessions.delete(sessionId);
    for (const fail of waiting) fail(new Error('The frame is gone.'));
    on['Runtime.executionContextsCleared'](state, sessionId);
    // Measured: of the frames inside it Chrome says nothing.
    for (const [inside, { around }] of state.sessions) {
      if (around === sessionId) this['Target.detachedFromTarget'](state, sessionId, { sessionId: inside });
    }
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
  tellKept(state);
  state.isGone = true;
  state.isOn = false;
  state.held.clear();
  attached.delete(tabId);
  clearInterval(state.timer);
  send({ event: 'detached', tab: tabId, reason });
});
