// Nothing begins before the user has said yes on the page of this extension, and
// everything ends when they take it back.
import { connect, disconnect, isConnected } from './link.js';

/** Also opened by "Options" in Chrome's menu for the extension, see manifest.json. */
const PAGE = 'welcome.html';

/**
 * `agreed` is all that is kept, besides what renew.js needs. It is missing until the page was opened once, then
 * false until the yes. Its changes come from the page.
 */
const answer = async () => (await chrome.storage.local.get('agreed')).agreed;

/** Whenever something may have changed. */
export async function follow(handle) {
  if ((await answer()) === true) connect(handle);
  else disconnect(handle);
}

let [isAsking, isWanted] = [false, false];
/**
 * Opens the page, but never twice by itself. Who calls during an attempt may be the
 * window that it lacks, so then there is another one, which does nothing if the page is open.
 */
export async function askOnce() {
  isWanted = true;
  if (isAsking) return;
  isAsking = true;
  try {
    while (isWanted) {
      isWanted = false;
      await ask();
    }
  } finally {
    isAsking = false;
  }
}
async function ask() {
  if ((await answer()) !== undefined) return;
  await chrome.storage.local.set({ agreed: false });
  // Without a window there is no place for it. The next one asks.
  await chrome.tabs.create({ url: PAGE }).catch(() => chrome.storage.local.remove('agreed'));
}

chrome.action.onClicked.addListener(() => chrome.runtime.openOptionsPage());
/** Only our own page can ask this. It is told of changes too, see link.js. */
chrome.runtime.onMessage.addListener((message, sender, reply) => {
  if (message === 'state') reply({ isConnected: isConnected() });
});
