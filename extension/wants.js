// What a page wants meanwhile: dialogs, new tabs, downloads and files. The
// application is told and decides. What comes between two calls is kept for the
// next one. `page` is the document it was said in, see `hide` in read.js.
import { cut, send } from './link.js';
import { tell, web } from './talk.js';
import { isShown } from './windows.js';

export const EMPTY = 'about:blank';
/** This long after a press a new tab counts as its result. */
export const SOON = 3000;
const LONGEST_TEXT = 10_000;
const LONGEST_NAME = 300;
/** Of what has come between two calls. The application takes no more than 50 events at once. */
const MOST_KEPT = 20;

/** Never used twice. */
let numbers = 0;

/** The site behind an address, also behind that of a blob, or null. */
export const originOf = address => {
  const { origin } = URL.canParse(address) ? new URL(address) : {};
  return web(origin) && origin;
};

/** The newest stay. */
function keep(state, message) {
  state.kept.push(message);
  if (state.kept.length <= MOST_KEPT) return;
  state.kept.shift();
  state.leftOut++;
}
export function tellKept(state) {
  state.kept.splice(0).forEach(send);
  if (state.leftOut) send({ event: 'more', tab: state.tab, count: state.leftOut });
  state.leftOut = 0;
}

// --- Dialogs

export const answerDialog = (state, dialog, accept) => {
  if (state.dialog === dialog) state.dialog = null;
  return tell(state, dialog.session, 'Page.handleJavaScriptDialog', { accept }).catch(() => {});
};
/**
 * One nobody has been asked about, or no longer. Chrome treats hidden tabs the
 * same way. In a tab the user looks at it is theirs, and so is leaving a page.
 */
export function settleAlone(state, dialog) {
  const { kind } = dialog.message;
  dialog.isOfUser = kind === 'beforeunload' || isShown(state.tab);
  if (!dialog.isOfUser) answerDialog(state, dialog, kind === 'alert');
  return !dialog.isOfUser;
}
/** One the user has not answered. From now on it belongs to the call. */
export function tellOpen({ dialog }) {
  if (!dialog) return;
  dialog.isOfUser = false;
  send({ ...dialog.message, answered: false });
}
export function dialogOpens(state, session, { type, message, url }) {
  const number = ++numbers;
  const dialog = {
    session, number, isOfUser: false,
    message: {
      event: 'dialog', tab: state.tab, dialog: number, kind: type, text: cut(String(message), LONGEST_TEXT),
      // Chrome shows none of a frame of another site, so one without an address is of the page.
      site: originOf(url) ?? originOf(state.url), page: state.loader,
    },
  };
  Object.assign(state, { dialog, dialogAt: Date.now() });
  if (state.isOn) tellOpen(state);
  else if (settleAlone(state, dialog)) keep(state, { ...dialog.message, answered: true });
}
export function dialogCloses(state, { result }) {
  const { dialog } = state;
  if (!dialog) return;
  state.dialog = null;
  // Not by us, so the user has answered it in the tab.
  if (state.isOn) send({ event: 'closed', tab: state.tab, dialog: dialog.number, accepted: result === true });
}

// --- New tabs

/** The page can say this too, so it is checked like any other input. */
export function wantsTab(state, { url, sized, post }) {
  if (typeof url !== 'string' || !state.isOn || Date.now() - state.pressedAt > SOON) return;
  // An empty one is often a window for signing in that gets its address later. Of
  // what is not of the web only the kind is told, as the rest may be all of a file.
  const told = url === EMPTY ? EMPTY : web(url) ?? (URL.canParse(url) && new URL(url).protocol);
  if (!told) return;
  state.pressedAt = 0;
  send({ event: 'popup', tab: state.tab, url: told, sized: sized === true, post: post === true, page: state.loader });
}

// --- Downloads and files

export function downloadBegins(state, { url, suggestedFilename, frameId }) {
  const site = originOf(url) ?? (frameId === state.main ? originOf(state.url) : null);
  const name = cut(String(suggestedFilename ?? ''), LONGEST_NAME);
  const message = { event: 'download', tab: state.tab, site, name, page: state.loader };
  if (state.isOn) send({ ...message, late: false });
  // An export may take longer than the call. What the user does in front of them is theirs.
  else if (!isShown(state.tab)) keep(state, { ...message, late: true });
}

/** No panel of macOS comes up in front of the user, and the page hears that nothing was chosen. */
export const catchFiles = (state, session) =>
  tell(state, session, 'Page.setInterceptFileChooserDialog', { enabled: state.catchesFiles, mode: 'cancel' }).catch(() => {});
/**
 * From just before an input of the agent until the call rests. At any other time
 * a click of the user opens the panel as always.
 */
export function catchAllFiles(state, isOn) {
  if (state.catchesFiles === isOn) return [];
  state.catchesFiles = isOn;
  return [...state.sessions.keys()].map(session => catchFiles(state, session));
}
export const filesWanted = state => state.isOn && send({ event: 'files', tab: state.tab });
