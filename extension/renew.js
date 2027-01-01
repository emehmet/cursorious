// Chrome goes on with the old code when the folder of the extension was replaced, also
// after it was started again and shows the new version. Measured with Chrome 159 and 160.

/** Of this code, not of the folder. The same as in manifest.json. */
export const VERSION = '1.3.2';
/** The version it has begun anew for. Kept until then, so that it tries only once. */
const TRIED = 'renewed';

/**
 * Begins anew if the folder holds another version than this code, and says whether it does.
 * To be called while the application is there, as it brings the folder: then it is complete.
 */
export async function renew() {
  const version = await inFolder();
  const tried = (await chrome.storage.local.get(TRIED))[TRIED];
  if (!version || version === VERSION) {
    if (version && tried) await chrome.storage.local.remove(TRIED);
    return false;
  }
  if (tried === version) return false;
  await chrome.storage.local.set({ [TRIED]: version });
  chrome.runtime.reload();
  return true;
}
/** What Chrome says about itself may be of either. */
async function inFolder() {
  try {
    return (await (await fetch(chrome.runtime.getURL('manifest.json'), { cache: 'no-store' })).json()).version;
  } catch {
    return undefined;
  }
}
