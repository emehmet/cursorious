// Real input for a tab, also while it is not visible. What is aimed at is told
// first, see aim.js. After the application has decided, the input goes there only
// if nothing about it has changed.
import { CHANGED, Told, again, look, redrawn } from './aim.js';
import { choose, hasKeyboard, setValue, takeKeyboard, valueOf } from './inspect.js';
import { keyOf } from './keys.js';
import { check } from './link.js';
import { awaiting, command, pressing } from './tabs.js';

/** What Chrome scrolls for one line of a wheel. */
const LINE = 40;
/** Until the guard has said that a press or a key has arrived. */
const ARRIVES = 300;
/** Of a text, before the field is looked at again. */
const PART = 200;
const TWICE = 'It changed after the first click, so there was no second one. Look again.';
const NO_FIELD = 'This is neither a text field nor a list with options. Press it instead.';
const NO_OPTION = 'There is not exactly one option with this text. Look again.';
const NO_FOCUS = 'It did not take the keyboard. Nothing was typed.';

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
  const found = await look(tab, { ...query, sites, stop }, (of, frame, at) => mouse(of, frame, 'mouseMoved', at, { button: 'none' }));
  if (!found.token) return found;
  const number = ++numbers;
  aims.set(tab, { number, query, token: found.token });
  return { ...found.sites, ...found.element, opens: found.opens, takes: found.takes, point: found.point, token: number };
}

/** Every part, so that nobody can say yes to one thing and get another. */
const isSame = (one, other) => JSON.stringify(one) === JSON.stringify(other);
/** While something is typed a list of suggestions may open, and the name may count. */
const isSameField = (one, other) =>
  ['document', 'frame', 'node', 'page', 'site', 'secret', 'editable', 'canvas'].every(key => one[key] === other[key]);

/** The answer says whether the input has arrived. Where no guard runs nobody knows. */
export async function press({ tab, aim: number, count, stop }) {
  if (![1, 2].includes(count)) throw new Error('A press has 1 or 2 clicks.');
  const aim = aimedAt(tab, number);
  let sure = true;
  for (let clickCount = 1; sure && clickCount <= count; clickCount++) {
    const input = awaiting(tab);
    const click = async ({ frame, local, isGuarded }) => {
      const send = (type, buttons, at = local) => {
        check(stop);
        return mouse(tab, frame, type, at, { button: 'left', buttons, clickCount });
      };
      check(stop);
      pressing(tab);
      await send('mousePressed', 1);
      sure = isGuarded && (await input.arrived(ARRIVES)) === true;
      // Let go beside everything, so that nothing else is pressed.
      await send('mouseReleased', 0, sure || !isGuarded ? local : [-1, -1]);
    };
    await again(tab, stop, aim, { number: input.number, kind: 'press' }, isSame, click).catch(error => {
      throw clickCount > 1 && error.message === CHANGED ? new Error(TWICE) : error;
    });
  }
  return { sure };
}

export async function key({ tab, aim: number, key: combo, stop }) {
  const params = keyOf(combo);
  const input = awaiting(tab);
  let sure = false;
  await again(tab, stop, aimedAt(tab, number), { number: input.number, kind: 'key' }, isSame, async ({ frame, isGuarded }) => {
    check(stop);
    pressing(tab);
    await stroke(tab, frame, params, stop);
    sure = isGuarded && (await input.arrived(ARRIVES)) === true;
  });
  return { sure };
}
async function stroke(tab, frame, params, stop) {
  await command(tab, frame, 'Input.dispatchKeyEvent', { type: params.text ? 'keyDown' : 'rawKeyDown', ...params });
  check(stop);
  const { text, unmodifiedText, commands, ...up } = params;
  await command(tab, frame, 'Input.dispatchKeyEvent', { type: 'keyUp', ...up });
}

/** Types where the keyboard is, without line breaks. */
export async function insert({ tab, aim: number, text, stop }) {
  if (typeof text !== 'string' || text.length > PART) throw new Error(`Text comes in parts of ${PART} characters.`);
  await again(tab, stop, aimedAt(tab, number), null, isSameField, ({ frame }) => {
    check(stop);
    return command(tab, frame, 'Input.insertText', { text });
  });
}

/** Replaces what a field holds, or chooses an option. Gives what it holds then. */
export async function set({ tab, aim: number, text, stop }) {
  if (typeof text !== 'string') throw new Error('The text is missing.');
  return again(tab, stop, aimedAt(tab, number), null, isSame, async ({ frame, hit, takes, element, call }) => {
    check(stop);
    if (takes === 'option') {
      const isChosen = await call(frame, choose, hit, [text]);
      if (typeof isChosen !== 'boolean') throw new Told(NO_OPTION);
      return { value: isChosen ? text : '' };
    }
    if (takes === 'value') {
      await call(frame, setValue, hit, [text]);
      return { value: await call(frame, valueOf, hit) };
    }
    if (!element.editable) throw new Told(NO_FIELD);
    await call(frame, takeKeyboard, hit);
    const holder = async () => {
      const now = await call(frame, hasKeyboard, hit);
      check(stop);
      return now;
    };
    const first = await holder();
    if (!first) throw new Told(NO_FOCUS);
    if (!text && !first.isEmpty) await stroke(tab, frame, keyOf('backspace'), stop);
    for (const part of partsOf(text)) {
      if (!(await holder())) throw new Error(CHANGED);
      await command(tab, frame, 'Input.insertText', { text: part });
    }
    return { value: await call(frame, valueOf, hit) };
  });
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

export async function scroll({ tab, x, y, lines, stop }) {
  numbersOnly(x, y, lines);
  await redrawn(tab);
  check(stop);
  await mouse(tab, null, 'mouseWheel', [x, y], { deltaX: 0, deltaY: lines * LINE });
}
