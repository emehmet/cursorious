// Real input for a tab, also while it is not visible. What is aimed at is told
// first, see aim.js. After the application has decided, the input goes there only
// if nothing about it has changed.
import { CHANGED, again, look, redrawn } from './aim.js';
import { choose, hasKeyboard, setValue, takeKeyboard, valueOf } from './inspect.js';
import { keyOf } from './keys.js';
import { Told, check } from './link.js';
import { hiding, lookForSecrets, siteOfFrame, telling } from './read.js';
import { command, frames, holding, pressing, wishOf } from './tabs.js';

/** What Chrome scrolls for one line of a wheel. */
const LINE = 40;
/** Beside everything, so that nothing else is let go on. */
const BESIDE = [-1, -1];
/**
 * Where a button is let go, and with which modifiers a key, when the call ends while
 * it is down. By this the gate knows that nothing may come of it, see gate.js.
 */
const FAR = -30_000;
const ALL_MODIFIERS = 15;
const PLAIN = { button: 'left', down: 1, modifiers: 0 };
/** `down` is the button as the page sees it while it is held. */
const CLICKS = {
  right: { button: 'right', down: 2, modifiers: 0 },
  shift: { ...PLAIN, modifiers: 8 },
  cmd: { ...PLAIN, modifiers: 4 },
};
/** Until the gate has said that an input has arrived. */
const ARRIVES = 300;
/** Of a text, before the field is looked at again. */
const PART = 200;
/** What `valueOf` gives of one. */
const LONGEST_VALUE = 5000;
/** For the names in a question, as somebody has to decide by them. */
const PATIENT = 6000;
const TWICE = 'It changed after the first click, so there was no second one. Look again.';
const NO_FIELD = 'This is neither a text field nor a list with options. Press it instead.';
const NO_OPTION = 'There is not exactly one option with this text. Look again.';
const NO_FOCUS = 'It did not take the keyboard. Nothing was typed.';
const PARTLY = 'It changed while the text was typed, so only a part of it may be there. Look again.';

/** What was aimed at last in each tab. Its number is the token. */
const aims = new Map();
let numbers = 0;

function aimedAt(tab, number) {
  const aim = aims.get(tab);
  if (!aim || aim.number !== number) throw new Error(CHANGED);
  return aim;
}

const numbersOnly = (...all) => {
  if (!all.every(Number.isFinite)) throw new Error('A point needs numbers.');
};
const mouse = (tab, frame, type, [x, y], more) => command(tab, frame, 'Input.dispatchMouseEvent', { type, x, y, ...more });

/** `sites` are those that may be looked into. Without a token one of those named is missing. */
export async function aim({ tab, sites, stop, id, cmd, ...query }) {
  aims.delete(tab);
  if (!Array.isArray(sites)) throw new Error('The sites are missing.');
  if (query.x !== undefined) numbersOnly(query.x, query.y);
  // Those of what is aimed at by its name are known, as it was read before.
  if (query.focus || query.x !== undefined) await lookForSecrets(tab, sites);
  const found = await look(tab, { ...query, sites, stop }, (of, frame, at) => mouse(of, frame, 'mouseMoved', at, { button: 'none' }));
  if (!found.token) return found;
  const number = ++numbers;
  aims.set(tab, { number, query, sites, token: found.token });
  const { element, opens, takes, place, point } = found;
  return { ...found.sites, ...element, opens, takes, place, point, token: number };
}

/**
 * What was aimed at in words that may be told, with everything in them hidden that
 * `read` would hide. Empty if it cannot be found out what is secret.
 */
export async function named({ tab, aim: number }) {
  const aim = aimedAt(tab, number);
  const { token, sites } = aim;
  aim.isTold = true;
  const known = await hiding(tab, sites, PATIENT);
  if (!known) return {};
  const hide = text => (typeof text === 'string' ? known.hide(text, text.length) : text);
  try {
    const { name, text, row, around, href, action } = token;
    return {
      name: hide(name), text: hide(text), row: hide(row), around: around?.map(([role, what]) => [role, hide(what)]), href: hide(href), action: hide(action),
    };
  } catch {
    // Too much to look through.
    return {};
  }
}

/** Every part, so that nobody can say yes to one thing and get another. */
const isSame = (one, other) => JSON.stringify(one) === JSON.stringify(other);
/**
 * The row an element stands in may count or show a progress, so it only has to stay the
 * same once the user was asked about it.
 */
const isSameBut = isTold => (one, other) => isSame(...[one, other].map(it => (isTold ? it : { ...it, row: null })));
/** While something is typed a list of suggestions may open, and the name may count. */
const isSameField = (one, other) =>
  ['document', 'frame', 'node', 'page', 'site', 'secret', 'editable', 'canvas'].every(key => one[key] === other[key]);

/**
 * Sends an input. From the first message on nobody can say that nothing has
 * happened, so whatever goes wrong then only leaves it open whether it arrived.
 */
async function sending(tab, stop, work) {
  check(stop);
  pressing(tab);
  try {
    return (await work()) === true;
  } catch {
    check(stop);
    return false;
  }
}

/** The answer says whether the input has arrived. */
export const press = ({ tab, aim, count, stop }) => pressed(tab, aim, count, stop, PLAIN);
/** A command of its own, as an older extension would take it for a plain press. */
export async function click({ tab, aim, how, stop }) {
  if (!Object.hasOwn(CLICKS, how)) throw new Error('There is no such click.');
  return pressed(tab, aim, 1, stop, CLICKS[how]);
}
async function pressed(tab, number, count, stop, { button, down, modifiers }) {
  if (![1, 2].includes(count)) throw new Error('A press has 1 or 2 clicks.');
  const aim = aimedAt(tab, number);
  let sure = true;
  for (let clickCount = 1; sure && clickCount <= count; clickCount++) {
    const click = ({ frame, local, input }) => sending(tab, stop, async () => {
      const send = (of, type, buttons, at) => {
        check(stop);
        return mouse(tab, of, type, at, { button, buttons, clickCount, modifiers });
      };
      const release = { type: 'mouseReleased', x: FAR, y: FAR, button, buttons: 0, clickCount };
      const forget = holding(tab, frame, 'Input.dispatchMouseEvent', release);
      let isRight;
      try {
        await send(frame, 'mousePressed', down, local);
        isRight = await input.arrived(ARRIVES);
        forget();
        await send(frame, 'mouseReleased', 0, isRight ? local : BESIDE);
      } catch (error) {
        forget();
        // The frame may have gone with the button still down.
        await send(null, 'mouseReleased', 0, BESIDE);
        throw error;
      }
      return isRight;
    });
    sure = await again(tab, stop, aim, 'press', isSameBut(aim.isTold), click).catch(error => {
      check(stop);
      throw clickCount > 1 ? new Told(TWICE) : error;
    });
  }
  return { sure };
}

export async function key({ tab, aim: number, key: combo, stop }) {
  const params = keyOf(combo);
  const sure = await again(tab, stop, aimedAt(tab, number), 'key', isSameBut(false), found => strike(tab, stop, found, params));
  return { sure };
}
const strike = (tab, stop, { frame, input }, params) =>
  sending(tab, stop, async () => {
    await stroke(tab, frame, params, stop);
    return input.ended(ARRIVES);
  });
async function stroke(tab, frame, params, stop) {
  const { text, unmodifiedText, commands, ...up } = params;
  const forget = holding(tab, frame, 'Input.dispatchKeyEvent', { type: 'keyUp', ...up, modifiers: ALL_MODIFIERS });
  try {
    await command(tab, frame, 'Input.dispatchKeyEvent', { type: params.text ? 'keyDown' : 'rawKeyDown', ...params });
  } finally {
    forget();
  }
  check(stop);
  await command(tab, frame, 'Input.dispatchKeyEvent', { type: 'keyUp', ...up });
}

/** Text without what an editor or a field for numbers adds between the characters. */
const plain = text => text.replace(/\s+/g, '');
/**
 * Types where the keyboard is, without line breaks. Many fields change what is
 * typed. Then `changed` is true, and the answer brings what the field holds if that
 * may be told.
 */
export async function insert({ tab, aim: number, text, stop }) {
  if (typeof text !== 'string' || text.length > PART) throw new Error(`Text comes in parts of ${PART} characters.`);
  const { token, sites } = aimedAt(tab, number);
  const { sure, held } = await put(tab, stop, token, text);
  const isChanged = held && held.value.length < LONGEST_VALUE && !plain(held.value).includes(plain(text));
  return { sure, value: isChanged ? await telling(tab, sites, held) : null, changed: !!isChanged };
}
/** What this field holds, for `telling`. Null if it is a secret one. */
async function heldBy({ frame, node, hit, element, call }) {
  const value = element.secret === false ? await call(frame, valueOf, hit) : null;
  return typeof value === 'string' ? { frame, node: node.backendNodeId, name: element.name ?? '', value } : null;
}
/**
 * One part of a text, for the field of this token and only while it has the
 * keyboard. That is looked for from the page down through all frames.
 */
const put = (tab, stop, token, text) =>
  again(tab, stop, { query: { focus: true }, token }, 'text', isSameField, async found => {
    const { frame, input } = found;
    const sure = await sending(tab, stop, async () => {
      await command(tab, frame, 'Input.insertText', { text });
      return input.ended(ARRIVES);
    });
    return { sure, held: sure ? await heldBy(found).catch(() => null) : null };
  });

/** Replaces what a field holds, or chooses an option. Gives what it holds then, or null if that is not to be told. */
export async function set({ tab, aim: number, text, stop }) {
  if (typeof text !== 'string') throw new Error('The text is missing.');
  const { query, token, sites } = aimedAt(tab, number);
  const { held, ...answer } = await again(tab, stop, { query, token }, null, isSameBut(false), async found => {
    const { frame, hit, takes, element, call } = found;
    check(stop);
    if (takes === 'option') {
      const isChosen = await call(frame, choose, hit, [text]);
      if (typeof isChosen !== 'boolean') throw new Told(NO_OPTION);
      return { value: isChosen ? text : '' };
    }
    if (takes === 'value') {
      await call(frame, setValue, hit, [text]);
      return { held: await heldBy(found) };
    }
    if (!element.editable) throw new Told(NO_FIELD);
    await call(frame, takeKeyboard, hit);
    const first = await call(frame, hasKeyboard, hit);
    check(stop);
    if (!first) throw new Told(NO_FOCUS);
    if (!text && !first.isEmpty) {
      const clear = found => strike(tab, stop, found, keyOf('backspace'));
      await again(tab, stop, { query: { focus: true }, token }, 'key', isSameField, clear);
    }
    for (const [i, part] of partsOf(text).entries()) {
      const { sure } = await put(tab, stop, token, part).catch(error => {
        check(stop);
        throw i ? new Told(PARTLY) : error;
      });
      if (!sure) return { value: '', sure };
    }
    return { held: await heldBy(found) };
  });
  if (held === undefined) return answer;
  // An editor writes some spaces as others.
  const isAsGiven = held && held.value.replaceAll('\u00a0', ' ').trim() === text.trim();
  return { value: isAsGiven ? text : held && (await telling(tab, sites, held)) };
}
/** Never cuts a character in two. */
function partsOf(text) {
  const parts = [];
  let part = '';
  for (const one of text) {
    if (part.length + one.length > PART) {
      parts.push(part);
      part = '';
    }
    part += one;
  }
  return part ? [...parts, part] : parts;
}

/** For which sites the files are that the page has asked for last. Empty if it wants none. */
export async function wanted({ tab }) {
  const wish = wishOf(tab);
  if (!(await wish?.object)) return {};
  // Chrome gives none without this, which the user has to switch on.
  if (!(await chrome.extension.isAllowedFileSchemeAccess())) throw new Error('no access');
  const all = await frames(tab);
  const frame = all.find(one => one.frame === wish.frame);
  return frame ? { number: wish.number, several: wish.several, page: siteOfFrame(all[0]), site: siteOfFrame(frame) } : {};
}
/** The page hears of it as if the user had chosen them. */
export async function give({ tab, number, files, stop }) {
  const wish = wishOf(tab);
  if (!Array.isArray(files) || wish?.number !== number) throw new Error(CHANGED);
  const objectId = await wish.object;
  check(stop);
  pressing(tab);
  await command(tab, { session: wish.session }, 'DOM.setFileInputFiles', { files, objectId }).catch(cause => {
    throw new Error(CHANGED, { cause });
  });
}

export async function scroll({ tab, x, y, lines, stop }) {
  numbersOnly(x, y, lines);
  await redrawn(tab);
  check(stop);
  await mouse(tab, null, 'mouseWheel', [x, y], { deltaX: 0, deltaY: lines * LINE });
}
