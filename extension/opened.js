// New tabs that got past the guard of a page. Chrome names the active tab as their
// opener, whoever it was, so this goes by what the debugger tells of that page.
import { EMPTY } from './link.js';

/** The tab comes within this time. Longer, and one of the user could be taken for it. */
const SOON = 300;

/** What pages have asked Chrome for, and no tab has come of it yet. */
let expected = [];
/** By new tab the one whose page has opened it, or may have. */
const openers = new Map();
export const openerOf = tab => openers.get(tab) ?? null;

/** `closed` is called when the tab was closed again. Without it the tab is left alone. */
export function expect(tab, url, closed) {
  expected.push({ tab, url: url || EMPTY, closed, at: Date.now() });
}

/**
 * What a new tab has to do with these. `isSure` if its address says that it is one of
 * them. `closed` is there too if it may be one, as an empty tab can be anybody's. A
 * page that asks once can be told of in two ways.
 */
export async function claim({ id, pendingUrl, url }) {
  expected = expected.filter(one => Date.now() - one.at < SOON);
  const all = expected;
  if (!all.length) return {};
  openers.set(id, all[0].tab);
  let address = pendingUrl || url;
  const wasEmpty = !address || address === EMPTY;
  const isEmptyWanted = all.some(one => one.url === EMPTY);
  for (let tries = 0; tries < 10 && (!address || address === EMPTY); tries++) {
    await new Promise(done => setTimeout(done, 20));
    const now = await chrome.tabs.get(id).catch(() => ({}));
    address = now.pendingUrl || now.url;
  }
  const isKnown = address && address !== EMPTY;
  const mine = isKnown && expected.find(one => all.includes(one) && one.url === address);
  if (mine) {
    expected = expected.filter(one => one.tab !== mine.tab || one.url !== mine.url);
    openers.set(id, mine.tab);
    return { isSure: true, closed: mine.closed };
  }
  openers.delete(id);
  return wasEmpty && (!isKnown || isEmptyWanted) ? { isSure: false, closed: all[0].closed } : {};
}
