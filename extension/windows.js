// The tabs and windows of the user, and the groups for the tabs of agents.
import { check, send } from './link.js';

/** The active tab of every window. */
const shown = new Map();
/** Whether the user would see it, were the window in front. */
export const isShown = tab => [...shown.values()].includes(tab);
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

/** Tabs opened here that still have the empty page they began with. */
export const begun = new Set();
/** Our groups, by window and name. The user may have one with the same name. */
const groups = new Map();

export async function open(name, stop) {
  if (typeof name !== 'string' || !name) throw new Error('The group needs a name.');
  const { id: windowId } = await chrome.windows.getLastFocused({ windowTypes: ['normal'] });
  check(stop);
  const { id: tab } = await chrome.tabs.create({ windowId, url: 'about:blank', active: false });
  try {
    check(stop);
    await group(tab, windowId, name);
    check(stop);
    begun.add(tab);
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
