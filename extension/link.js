// The port to Cursorious. Chrome starts the bridge for it, which waits until
// the application runs and ends together with it.
import { renew, VERSION } from './renew.js';

const HOST = 'io.github.emehmet.cursorious';
/** What the application has to speak, see channel.rs. */
const PROTOCOL = 1;
const RECONNECT = 'reconnect';
/** Milliseconds. Soon after the application was there it usually comes back, as after an update. */
const SOON = 1000;

let port = null;
/** Whether the application is at the other end, not only the bridge. */
let isAnswered = false;
/** Whether the application knows of this port. The greeting has to come first. */
let isGreeted = false;
export const isConnected = () => isAnswered;
/**
 * The highest `stop` seen. Every port counts on from here, so what an earlier
 * one has asked for is old at once, although the application counts from 0.
 */
let highest = 0;

/** Whether the user has stopped, or the port has ended, since a command came. */
export const isStale = stop => stop < highest;
export function check(stop) {
  if (isStale(stop)) throw new Error('stopped');
}

/** What the agent is told, unlike what Chrome says when a document has gone meanwhile. */
export class Told extends Error {}

/**
 * For every text of a page that is shortened. The application refuses a line
 * with half a character, and then nobody gets an answer.
 */
export const cut = (text, longest) => text.slice(0, longest).toWellFormed();

/** For the page of the extension, if it is open. */
function tellPage(isNow) {
  if (isAnswered === isNow) return;
  isAnswered = isNow;
  chrome.runtime.sendMessage({ isConnected: isNow }).catch(() => {});
}

/** The page a new tab begins with. */
export const EMPTY = 'about:blank';

/** An event for the application. Before it is greeted nobody wants to know. */
export const send = message => isGreeted && post(port, message);
function post(to, message) {
  try {
    to?.postMessage(message);
  } catch {
    // It has just been closed, and `onDisconnect` follows.
  }
}

/**
 * `handle` has `begun()`, `opened()` once the application is there, `closed()`, `again()`
 * and `run(command)`. Commands run side by side. Does nothing while there is a port.
 * `again` connects if that is still wanted.
 */
export function connect(handle) {
  if (port) return;
  const mine = (port = chrome.runtime.connectNative(HOST));
  const base = ++highest;
  mine.onDisconnect.addListener(() => {
    // Chrome complains if nobody reads why, for example that no host is there.
    void chrome.runtime.lastError;
    if (port !== mine) return;
    // Only once, as a port that nobody has answered may end at once again.
    if (isAnswered) setTimeout(handle.again, SOON);
    ended(handle);
    // The service worker may sleep until then. 30 seconds are the shortest.
    chrome.alarms.create(RECONNECT, { delayInMinutes: 0.5 });
  });
  mine.onMessage.addListener(async message => {
    if (port !== mine) return;
    // From the bridge, see bridge.rs.
    if (message.event === 'connected') {
      // Not greeted before, or a call that has waited for us would be interrupted.
      // If that fails, as with a full disk, the code it has is better than none.
      if ((await renew().catch(() => false)) || port !== mine) return;
      isGreeted = true;
      send({ event: 'hello', protocol: PROTOCOL, version: VERSION });
      handle.opened();
      return tellPage(true);
    }
    const stop = base + (Number(message.stop) || 0);
    highest = Math.max(highest, stop);
    // An answer belongs to its own port, as every port counts its ids anew.
    post(mine, { id: message.id, ...(await answer(handle, { ...message, stop })) });
  });
  handle.begun();
}

/** At once, and not tried again. */
export function disconnect(handle) {
  if (!port) return;
  // Or it would wait for us to come back.
  send({ event: 'bye' });
  port.disconnect();
  ended(handle);
}
function ended(handle) {
  port = null;
  isGreeted = false;
  highest++;
  tellPage(false);
  handle.closed();
}

async function answer(handle, command) {
  try {
    check(command.stop);
    return { ok: (await handle.run(command)) ?? {} };
  } catch (error) {
    return { error: reason(error) };
  }
}

/** Never empty. What the debugger says comes wrapped in JSON. */
function reason(error) {
  const text = String(error?.message ?? error ?? '');
  try {
    return String(JSON.parse(text).message || text);
  } catch {
    return text || 'Chrome gave no reason.';
  }
}
