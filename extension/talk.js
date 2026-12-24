// Commands for one tab, once it is attached.

export const CRASHED = 'This part of the page has crashed.';

export const say = (tab, session, method, params) =>
  chrome.debugger.sendCommand(session ? { tabId: tab, sessionId: session } : { tabId: tab }, method, params);
/**
 * Measured: what was sent to a frame that goes or crashes meanwhile is never
 * answered. So it fails with the frame.
 */
export async function tell({ tab, sessions }, session, method, params) {
  const { waiting, isCrashed } = sessions.get(session) ?? {};
  if (!waiting) throw new Error('The frame is gone.');
  if (isCrashed) throw new Error(CRASHED);
  return new Promise((done, fail) => {
    waiting.add(fail);
    say(tab, session, method, params).then(done, fail).finally(() => waiting.delete(fail));
  });
}

/** An address of the web, or null. */
export const web = address => {
  try {
    const url = new URL(address);
    return /^https?:$/.test(url.protocol) ? url.href : null;
  } catch {
    return null;
  }
};
