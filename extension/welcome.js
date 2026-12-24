// The page that asks for the yes, and where it is taken back.

/** The application usually answers sooner. Until then nobody is told to get it. */
const LOOKS = 2500;

const { body, documentElement } = document;
const byId = id => document.getElementById(id);
documentElement.lang = /^tr\b/i.test(chrome.i18n.getUILanguage()) ? 'tr' : 'en';

const now = { hasAgreed: false, isConnected: false, hasRefused: false, isLooking: false };
let timer = 0;

function show() {
  const state = !now.hasAgreed ? (now.hasRefused ? 'refused' : 'asking')
    : now.isConnected ? 'connected' : now.isLooking ? 'looking' : 'waiting';
  body.dataset.state = state;
  for (const part of document.querySelectorAll('[data-in]')) part.hidden = !part.dataset.in.split(' ').includes(state);
}
/** The answer to the question. background.js follows what is stored. */
function agreed(hasAgreed) {
  Object.assign(now, { hasAgreed, isLooking: hasAgreed });
  clearTimeout(timer);
  if (hasAgreed) {
    timer = setTimeout(() => {
      now.isLooking = false;
      show();
    }, LOOKS);
  }
  show();
}
/** The pressed button goes, so the focus moves to what has come of it. */
async function say(hasAgreed) {
  now.hasRefused = !hasAgreed;
  await chrome.storage.local.set({ agreed: hasAgreed });
  agreed(hasAgreed);
  byId('state').focus();
}
for (const id of ['agree', 'again']) byId(id).addEventListener('click', () => say(true));
for (const id of ['refuse', 'withdraw']) byId(id).addEventListener('click', () => say(false));

// Also from another copy of this page.
chrome.storage.onChanged.addListener(({ agreed: change }) => {
  if (change && (change.newValue === true) !== now.hasAgreed) agreed(change.newValue === true);
});
function hear({ isConnected }) {
  now.isConnected = isConnected === true;
  show();
}
chrome.runtime.onMessage.addListener(message => {
  if (typeof message?.isConnected === 'boolean') hear(message);
});

agreed((await chrome.storage.local.get('agreed')).agreed === true);
hear(await chrome.runtime.sendMessage('state').catch(() => ({})));
