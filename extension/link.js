// The port to Cursorious. Chrome starts the bridge for it, which waits until
// the application runs and ends together with it.
const HOST = 'io.github.emehmet.cursorious';
/** What the application has to speak, see channel.rs. */
const PROTOCOL = 1;
const RECONNECT = 'reconnect';

let port = null;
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

/** The page a new tab begins with. */
export const EMPTY = 'about:blank';

/** An event for the application. Without a port nobody wants to know. */
export const send = message => post(port, message);
function post(to, message) {
  try {
    to?.postMessage(message);
  } catch {
    // It has just been closed, and `onDisconnect` follows.
  }
}

/**
 * `handle` has `opened()`, `closed()` and `run(command)`. Commands run side by
 * side. Does nothing while there is a port.
 */
export function connect(handle) {
  if (port) return;
  const mine = (port = chrome.runtime.connectNative(HOST));
  const base = ++highest;
  mine.onDisconnect.addListener(() => {
    // Chrome complains if nobody reads why, for example that no host is there.
    void chrome.runtime.lastError;
    port = null;
    highest++;
    // The service worker may sleep until then. 30 seconds are the shortest.
    chrome.alarms.create(RECONNECT, { delayInMinutes: 0.5 });
    handle.closed();
  });
  mine.onMessage.addListener(async message => {
    const stop = base + (Number(message.stop) || 0);
    highest = Math.max(highest, stop);
    // An answer belongs to its own port, as every port counts its ids anew.
    post(mine, { id: message.id, ...(await answer(handle, { ...message, stop })) });
  });
  send({ event: 'hello', protocol: PROTOCOL, version: chrome.runtime.getManifest().version });
  handle.opened();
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
