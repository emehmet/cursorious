// A service worker of its own that starts before the user has said anything.
import { parentPort } from 'node:worker_threads';

globalThis.stored = {};
const { alarms, atStart, leftAtStart, looks, port: early, settle, stored } = await import('./fake.js');
const fake = await import('./fake.js');

const seen = { early: early !== null, atStart, leftAtStart, alarms };
const { create } = chrome.tabs;
const opened = [];
let hasWindow = false;
let wait = null;
chrome.tabs.create = async params => {
  // What there is when it is asked for counts, however long the answer takes.
  const isThere = hasWindow;
  await wait;
  if (!isThere) throw new Error('No current window');
  opened.push(params);
  return create(params);
};
chrome.runtime.onInstalled.fire({ reason: 'install' });
await settle();
seen.withoutWindow = { ...stored };
// The window comes while the attempt without one has no answer yet.
let answer;
wait = new Promise(done => (answer = done));
chrome.runtime.onStartup.fire();
await settle();
hasWindow = true;
chrome.windows.onCreated.fire({ id: 10 });
chrome.windows.onCreated.fire({ id: 11 });
await settle();
seen.openedTooEarly = opened.length;
answer();
await settle();
seen.openedMeanwhile = [...opened];
chrome.windows.onCreated.fire({ id: 10 });
chrome.runtime.onStartup.fire();
await settle();
chrome.windows.onCreated.fire({ id: 11 });
chrome.runtime.onStartup.fire();
chrome.alarms.onAlarm.fire({ name: 'reconnect' });
chrome.tabs.onActivated.fire({ tabId: 5, windowId: 10 });
await settle();
Object.assign(seen, { opened, stored: { ...stored }, looks: [...looks], undecided: fake.port !== null });
await chrome.storage.local.set({ agreed: true });
await settle();
seen.isConnected = fake.port !== null;
seen.hello = fake.sent[0];
parentPort.postMessage(structuredClone(seen));
