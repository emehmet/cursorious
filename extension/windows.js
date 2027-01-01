// The tabs and windows of the user, and the groups for the tabs of agents.
import { EMPTY, check, send } from './link.js';
import { claim, openerOf } from './opened.js';

/** The active tab of every window. */
const shown = new Map();
/** Whether the user would see it, were the window in front. */
export const isShown = tab => [...shown.values()].includes(tab);
/** The window with the focus. None while another application has it. */
let front = null;

const tellVisible = (window, before, focused) => {
  const tab = shown.get(window);
  if (tab !== undefined) send({ event: 'visible', tab, before, focused, opener: openerOf(tab) });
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
/** How many are being opened here right now. */
let opening = 0;
/**
 * One that a page has opened past its guard is closed again, if it is one for certain,
 * and the user is where they were, unless they have gone on themselves.
 */
chrome.tabs.onCreated.addListener(async tab => {
  if (opening && [undefined, '', EMPTY].includes(tab.pendingUrl || tab.url)) return;
  const before = shown.get(tab.windowId);
  const { isSure, closed } = await claim(tab);
  if (!closed) return;
  const isActive = async () => (await chrome.tabs.get(tab.id).catch(() => null))?.active;
  if (tab.active && before !== undefined && before !== tab.id && (await isActive())) await activate(before).catch(() => {});
  if (!isSure) return;
  await chrome.tabs.remove(tab.id).catch(() => {});
  closed();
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

/** Tabs opened here that still have the empty page they began with, and where the agent goes from there. */
export const begun = new Map();
const isBlank = url => !url || url === EMPTY;
/** The user has sent an empty tab somewhere, and that page has not come yet. */
export const isLeaving = ({ id, url, pendingUrl }) =>
  isBlank(url) && !isBlank(pendingUrl) && pendingUrl !== begun.get(id);
/** Nobody can have done anything there. */
export const isUntouched = tab => begun.has(tab.id) && isBlank(tab.url) && !isLeaving(tab);

export const list = async () =>
  (await chrome.tabs.query({})).map(tab => ({
    tab: tab.id, window: tab.windowId, url: tab.url ?? '', title: tab.title ?? '', active: tab.active, leaving: isLeaving(tab),
  }));

/** In its window. Neither the window nor Chrome comes to the front. */
export const activate = async tab => {
  await chrome.tabs.update(tab, { active: true });
};

/** For a user who wants to see it: its window comes to the front, also out of the Dock. */
export async function show(tab) {
  const { windowId } = await chrome.tabs.get(tab);
  const { state } = await chrome.windows.get(windowId);
  await chrome.windows.update(windowId, { focused: true, ...(state === 'minimized' && { state: 'normal' }) });
}

/** Our groups, by window and name. The user may have one with the same name. */
const groups = new Map();

export async function open(name, stop) {
  if (typeof name !== 'string' || !name) throw new Error('The group needs a name.');
  const { id: windowId } = await chrome.windows.getLastFocused({ windowTypes: ['normal'] });
  check(stop);
  opening++;
  const { id: tab } = await chrome.tabs.create({ windowId, url: EMPTY, active: false }).finally(() => opening--);
  try {
    check(stop);
    await group(tab, windowId, name);
    check(stop);
    begun.set(tab, EMPTY);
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
