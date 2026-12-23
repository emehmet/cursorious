// Runs in every frame before the page's scripts, in a world of its own. While the
// agent's input is on its way it lets that input reach nothing but what was looked
// at. The page can neither see nor change anything of this.
import { dom } from './dom.js';

export const WORLD = 'cursorious';
/** Only there in that world. */
export const ARRIVED = 'cursoriousArrived';

/** Gives the gate of this frame, and makes it if there is none. Every use of it says this again. */
function gate(dom) {
  // An element with this name would be found without `hasOwn`.
  if (Object.hasOwn(globalThis, 'gate')) {
    globalThis.gate.listen();
    return globalThis.gate;
  }
  const { rootOf, activeOf, hitIn, contains } = dom();

  const POINTER = ['pointerdown', 'mousedown', 'pointerup', 'mouseup', 'click', 'dblclick', 'auxclick', 'contextmenu'];
  const KEYBOARD = ['keydown', 'keypress', 'beforeinput', 'textInput', 'keyup'];
  const MOVES = ['pointermove', 'mousemove', 'pointerover', 'mouseover', 'pointerout', 'mouseout', 'pointerenter', 'mouseenter', 'pointerleave', 'mouseleave'];
  /** What the input begins with. */
  const FIRST = { press: 'pointerdown', key: 'keydown', text: 'beforeinput' };
  /** Should nobody open it again. It counts only while scripts can run, so a page cannot sit it out. */
  const LONGEST = 3000;
  /** The last few, as an event can come long after it was sent. */
  const inputs = [];

  /** Whether an event is for the node an input is meant for. */
  const isAt = (event, { node, inside }) => {
    const path = event.composedPath();
    const isPointer = POINTER.includes(event.type);
    const holds = (root, one) => {
      const found = isPointer ? hitIn(root, event.clientX, event.clientY) : activeOf(root);
      return one ? !!found && contains(one, found) : found === null;
    };
    // Of a closed shadow root events only tell what it belongs to.
    if (path.includes(node)) return path[0] !== node || !inside || holds(inside, null);
    let host = rootOf(node).host;
    while (host && !path.includes(host)) ({ host } = rootOf(host));
    return !!host && holds(rootOf(node), node);
  };
  const isMeant = (input, event) => {
    const { kind, node } = input;
    const { type } = event;
    const isFirst = type === FIRST[kind];
    if (!node) {
      if (isFirst) tell(input, false);
      return false;
    }
    if (MOVES.includes(type)) return true;
    if (kind === 'press') {
      // Meanwhile the user may type here.
      if (KEYBOARD.includes(type)) return true;
      return isFirst ? tell(input, isAt(event, input)) : input.isRight !== false;
    }
    // Return in a field presses the button of the form.
    if (POINTER.includes(type)) return input.isRight !== false;
    const isRight = isAt(event, input);
    // After Tab the key is let go elsewhere.
    if (isFirst || (!isRight && type !== 'keyup')) tell(input, isRight);
    return isRight;
  };
  const tell = (input, isRight) => {
    input.isRight = isRight;
    globalThis.cursoriousArrived(JSON.stringify({ number: input.number, isRight }));
    return isRight;
  };
  const receive = event => {
    if (!event.isTrusted) return;
    const input = inputs.findLast(({ from, to }) => event.timeStamp >= from && event.timeStamp <= to);
    let isOpen = !input;
    try {
      isOpen ||= isMeant(input, event);
    } catch {
      // What cannot be told is not let through.
    }
    if (isOpen) return;
    event.stopImmediatePropagation();
    event.preventDefault();
  };

  const state = {
    /** Does nothing where it still listens. `document.open` takes all listeners away. */
    listen() {
      for (const type of [...POINTER, ...KEYBOARD, ...MOVES]) window.addEventListener(type, receive, { capture: true, passive: false });
    },
    /** Nothing gets through from now on. */
    shut(number, kind) {
      const input = { number, kind, node: null, from: performance.now(), to: Infinity };
      inputs.push(input);
      if (inputs.length > 10) inputs.shift();
      setTimeout(() => state.open(number), LONGEST);
      return true;
    },
    /** Only what is for this node. `inside` is its closed shadow root, if it has one. */
    expect(number, node, inside) {
      const input = inputs.find(one => one.number === number);
      if (input) Object.assign(input, { node, inside });
      return !!input;
    },
    /** What was sent until now still counts, whenever it comes. */
    open(number) {
      const input = inputs.find(one => one.number === number);
      if (input) input.to = Math.min(input.to, performance.now());
    },
  };
  Object.defineProperty(globalThis, 'gate', { value: state });
  state.listen();
  return state;
}

export const GATE = `(${gate})(${dom})`;
/** For one node of the frame. `this` is the node. */
export const EXPECT = `function expect(number, inside) { return ${GATE}.expect(number, this, inside); }`;
