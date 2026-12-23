// Real input for a tab, also while it is not visible.
import { check } from './link.js';
import { command, pressing } from './tabs.js';

/** What Chrome scrolls for one line of a wheel. */
const LINE = 40;

function numbers(...all) {
  if (!all.every(Number.isFinite)) throw new Error('A point needs numbers.');
}
const mouse = (tab, params) => command(tab, null, 'Input.dispatchMouseEvent', params);

export async function press({ tab, x, y, count, stop }) {
  numbers(x, y);
  if (![1, 2, 3].includes(count)) throw new Error('A press has 1 to 3 clicks.');
  pressing(tab);
  for (let clickCount = 1; clickCount <= count; clickCount++) {
    for (const [type, buttons] of [['mousePressed', 1], ['mouseReleased', 0]]) {
      check(stop);
      await mouse(tab, { type, x, y, button: 'left', buttons, clickCount });
    }
  }
}

export async function scroll({ tab, x, y, lines, stop }) {
  numbers(x, y, lines);
  check(stop);
  await mouse(tab, { type: 'mouseWheel', x, y, deltaX: 0, deltaY: lines * LINE });
}
