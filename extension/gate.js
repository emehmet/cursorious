// Runs in every frame before the page's scripts, in a world of its own. While the
// agent's input is on its way it lets that input reach nothing but what was looked
// at. The page can neither see nor change anything of this.
import { dom } from './dom.js';

export const WORLD = 'cursorious';
/** Only there in that world. */
export const ARRIVED = 'cursoriousArrived';
/** A page that is being left stands still for so long while an input is on its way. */
export const HOLD = 300;

/** Gives the gate of this frame, and makes it if there is none. Every use of it says this again. */
export function gate(dom, hold) {
  // An element with this name would be found without `hasOwn`.
  if (Object.hasOwn(globalThis, 'gate')) {
    globalThis.gate.listen();
    return globalThis.gate;
  }
  const { rootOf, activeOf, hitIn, contains, shadowOf, editedOf, contextOf, bodyOf, topOf } = dom();

  const POINTER = ['pointerdown', 'mousedown', 'pointerup', 'mouseup', 'click', 'dblclick', 'auxclick', 'contextmenu'];
  /** Right after these, something is written where the keyboard is then. */
  const WRITES = ['beforeinput', 'textInput'];
  const KEYBOARD = ['keydown', 'keypress', ...WRITES, 'keyup'];
  const MOVES = ['pointermove', 'mousemove', 'pointerover', 'mouseover', 'pointerout', 'mouseout', 'pointerenter', 'mouseenter', 'pointerleave', 'mouseleave'];
  /** What the input begins with. */
  const FIRST = { press: 'pointerdown', key: 'keydown', text: 'beforeinput' };
  /** Should nobody open it again. It counts only while scripts can run, so a page cannot sit it out. */
  const LONGEST = 5000;
  /** Said by the guard when a document has been opened anew, see there. */
  const OPENED = 'cursorious';
  /** Let go by act.js because the call has ended meanwhile: far outside, or with every modifier. */
  const isLetGo = event => (event.type === 'keyup' ? event.ctrlKey && event.altKey && event.metaKey && event.shiftKey
    : /^(pointer|mouse)up$/.test(event.type) && event.clientX < -1000);
  /** The last few, as an event can come long after it was sent. */
  const inputs = [];
  /** What the page was given to hear and Chrome has not written yet, with its input. */
  let writing = [];

  const isPassword = node => node instanceof HTMLInputElement && node.type === 'password';
  const isField = node => [HTMLInputElement, HTMLTextAreaElement, HTMLSelectElement].some(type => node instanceof type);
  // A document gives an element with this name.
  const hostOf = root => (root instanceof ShadowRoot ? root.host : null);
  const { get: parent } = Object.getOwnPropertyDescriptor(Node.prototype, 'parentNode');
  const parentOf = node => Reflect.apply(parent, node, []);
  /** What of a node an event can name. Of a closed shadow root it only tells what that belongs to. */
  const pathTo = (event, node) => {
    const path = event.composedPath();
    let seen = node;
    while (seen && !path.includes(seen)) seen = hostOf(rootOf(seen));
    return seen ? path.slice(0, path.indexOf(seen) + 1) : null;
  };

  /** Whether a press goes to the node an input is meant for. */
  const isPressed = (event, { node, inside }) => {
    const hit = root => hitIn(root, event.clientX, event.clientY);
    const path = pathTo(event, node);
    if (!path) return false;
    if (path.at(-1) === node) return path[0] !== node || !inside || hit(inside) === null;
    const found = hit(rootOf(node));
    return !!found && contains(node, found);
  };
  /** Whether the node itself has the keyboard, and not a field in it. */
  const hasKeyboard = ({ node, inside }) => {
    const root = rootOf(node);
    const active = activeOf(root) ?? (root === document ? bodyOf(document) ?? topOf(document) : null);
    // The keyboard of the whole page goes to its body as soon as something is written.
    const isWhole = root === document && node === topOf(document) && active === bodyOf(document);
    if (active !== node && !isWhole) return false;
    const own = shadowOf(node) ?? inside;
    return !own || !activeOf(own);
  };
  /** Whether a text would be written into it. A shadow root it has got since then is not known, but the selection is in there. */
  const isWritten = node => {
    if (isField(node) || contextOf(node)) return true;
    const root = rootOf(node);
    const at = editedOf(node) && (root === document ? window : root).getSelection()?.anchorNode;
    return !!at && contains(node, at);
  };
  const isTyped = (event, input) => {
    const { node } = input;
    const path = pathTo(event, node);
    if (!path || !hasKeyboard(input) || isPassword(node) !== input.isPassword) return false;
    return !path.slice(0, -1).some(isField) && (!WRITES.includes(event.type) || isWritten(node));
  };
  /** A click that a key causes: on the node, on the button of its form or on the next one of its group. */
  const isCaused = (event, { node }) => {
    const path = pathTo(event, node);
    const target = event.composedPath()[0];
    return !!path || (isField(node) && ((!!node.form && target.form === node.form) || (node.type === 'radio' && target.type === 'radio' && target.name === node.name)));
  };

  const isMeant = (input, event) => {
    const { kind, node } = input;
    const { type } = event;
    const isFirst = type === FIRST[kind];
    // No pointer causes these, and no key the others. So they are the user's.
    const isOfKey = KEYBOARD.includes(type) || (type === 'click' && !event.detail);
    if ((kind === 'press') === isOfKey) return true;
    if (!node || input.isOld) {
      if (isFirst || (kind !== 'press' && type === 'click')) tell(input, false);
      return false;
    }
    if (kind === 'press') {
      if (MOVES.includes(type)) return true;
      // The page has to hear that the button is up, but not of a click that comes of it.
      input.isLetGo ||= isLetGo(event);
      if (input.isLetGo && /click$/.test(type)) return false;
      return isFirst ? tell(input, isPressed(event, input)) : input.isRight !== false;
    }
    // A button of the page would be pressed by it.
    if (isLetGo(event)) return false;
    if (type === 'click') return (input.isRight !== false && isCaused(event, input)) || tell(input, false);
    const isRight = isTyped(event, input);
    if (isFirst) input.isReturn = event.key === 'Enter';
    // After Tab the key is let go elsewhere. Return may send the keyboard on, and has
    // done what it should then.
    if (isFirst || (!isRight && type !== 'keyup' && !input.isReturn)) tell(input, isRight);
    // Return has nothing to write in a field, but sends its form.
    if (isRight && (WRITES.includes(type) || (type === 'keypress' && !input.isReturn))) writing = [...writing.filter(one => one.event.eventPhase), { event, input }];
    return isRight;
  };
  const tell = (input, isRight) => {
    // A no stays.
    input.isRight = input.isRight !== false && isRight;
    globalThis.cursoriousArrived(JSON.stringify({ number: input.number, isRight, isWritten: !!input.isWritten }));
    return isRight;
  };
  const inputAt = ({ timeStamp }) => inputs.findLast(({ from, to }) => timeStamp >= from && timeStamp <= to);
  /** The page may only just have made a link or a button for sending of it. */
  const opensMore = (event, { node }) => {
    if (event.type === 'contextmenu') return true;
    if (event.type !== 'click' || !(event.metaKey || event.shiftKey)) return false;
    const path = [...event.composedPath()];
    // Of a closed shadow root the path tells nothing.
    for (let one = node; one; one = parentOf(one) ?? hostOf(one)) path.push(one);
    return path.some(one => one instanceof Element && (/^(a|area|button)$/i.test(one.localName) || (one instanceof HTMLInputElement && /^(submit|image)$/.test(one.type))));
  };
  const receive = event => {
    if (!event.isTrusted) return;
    const input = inputAt(event);
    let isOpen = !input;
    try {
      isOpen ||= isMeant(input, event);
    } catch {
      // What cannot be told is not let through.
    }
    // The page does what it does, but Chrome opens no menu and no other tab in front of
    // the user. The guard hides that this has been prevented already.
    if (isOpen && input && opensMore(event, input)) event.preventDefault();
    if (isOpen) return;
    event.stopImmediatePropagation();
    event.preventDefault();
  };
  /** The keyboard goes elsewhere while the page hears of a text, and Chrome would write it there. */
  const move = event => {
    if (!event.isTrusted || event.target === window) return;
    for (const { event: one, input } of writing) {
      if (!one.eventPhase) continue;
      // The page writes it itself, and then goes on as it likes.
      if (one.defaultPrevented) input.isWritten = true;
      else one.preventDefault();
      // A listener that has promised not to prevent anything cannot. Then the keyboard comes back.
      if (!one.defaultPrevented) HTMLElement.prototype.focus.call(input.node);
      tell(input, !!input.isWritten);
    }
  };
  /**
   * One that draws its text itself hears of it only when it has got it, and
   * nothing can stop that. So it does not get the keyboard while a text for
   * something else is on its way.
   */
  const enter = event => {
    const input = event.isTrusted && inputs.at(-1);
    if (!input || input.kind !== 'text' || input.to !== Infinity || event.target === window) return;
    const target = event.composedPath()[0];
    if (target === input.node || !(target instanceof HTMLElement) || !contextOf(target)) return;
    HTMLElement.prototype.blur.call(target);
    tell(input, false);
  };
  const draw = () => {
    const input = inputs.at(-1);
    if (input?.kind !== 'text' || input.to !== Infinity) return;
    input.isWritten = true;
    tell(input, true);
  };
  /** It has been written. Where the keyboard goes now does not matter any more. */
  const note = event => {
    // Others are changed by the pointer of the user.
    const input = event.isTrusted && event instanceof InputEvent && inputAt(event);
    if (!input?.node || input.kind === 'press') return;
    input.isWritten = !!pathTo(event, input.node) && hasKeyboard(input);
    tell(input, input.isWritten);
  };

  /**
   * Going back may bring another page without a request, and then what is sent goes
   * there. So the page is not left before an input that was already sent is here.
   */
  let left = -Infinity;
  const leave = event => {
    // The guard asks the page with one of its own, and stops the one of Chrome after this.
    if (!event.isTrusted) return;
    left = null;
    // After all others that listen. A timer would take a second in a hidden tab.
    const { port1, port2 } = new MessageChannel();
    port1.onmessage = () => {
      left = performance.now();
      port1.close();
    };
    port2.postMessage(null);
    const input = inputs.at(-1);
    if (!input || input.to !== Infinity || input.isRight !== undefined) return;
    input.isLeft = true;
    for (const end = performance.now() + hold; performance.now() < end;);
  };

  /**
   * Chrome keeps no page for going back while it has one of these with an address
   * to talk to. It never talks to anybody. Asked for again with every attachment, as
   * `free` closes it.
   */
  let anchor = null;
  const stay = () => {
    if (window !== window.top || anchor) return;
    try {
      anchor = new RTCPeerConnection();
      anchor.addIceCandidate({ candidate: 'candidate:1 1 udp 1 127.0.0.1 9 typ host', sdpMid: '0' }).catch(() => {});
    } catch {
      // Then `leave` has to do.
    }
  };

  // Chrome tells of what the guard cannot know, for example another tab of the same
  // site, only a little later.
  const observer = new MutationObserver(() => state.listen());
  let isHeard = false;
  const hear = () => (isHeard = true);
  const state = {
    /**
     * Does nothing where it still listens. `document.open` takes all listeners away,
     * and what was looked at before that does not count any more.
     */
    listen() {
      // The first document of a frame hands its window on to the next.
      observer.observe(document, { childList: true });
      isHeard = false;
      window.dispatchEvent(new Event(OPENED));
      if (isHeard) return;
      for (const input of inputs) if (input.to === Infinity) input.isOld = true;
      window.addEventListener(OPENED, hear, true);
      for (const type of [...POINTER, ...KEYBOARD, ...MOVES]) window.addEventListener(type, receive, { capture: true, passive: false });
      window.addEventListener('blur', move, true);
      window.addEventListener('focus', enter, true);
      window.addEventListener('input', note, true);
      window.addEventListener('beforeunload', leave, true);
      stay();
    },
    /** Nothing gets through from now on. Gives how long ago the page was about to be left. */
    shut(number, kind) {
      const input = { number, kind, node: null, from: performance.now(), to: Infinity };
      inputs.push(input);
      if (inputs.length > 10) inputs.shift();
      setTimeout(() => state.open(number), LONGEST);
      return left === null ? 0 : Math.min(performance.now() - left, 1e6);
    },
    /** Only what is for this node. `inside` is its closed shadow root, if it has one. */
    expect(number, node, inside) {
      const input = inputs.find(one => one.number === number);
      if (!input || input.to !== Infinity || input.isOld) return false;
      Object.assign(input, { node, inside, isPassword: isPassword(node) });
      // Inside of a shadow root the keyboard moves without a word to anybody around it.
      for (let root = rootOf(node); hostOf(root); root = rootOf(hostOf(root))) root.addEventListener('blur', move, true);
      (shadowOf(node) ?? inside)?.addEventListener('focus', move, true);
      if (node instanceof HTMLElement) contextOf(node)?.addEventListener('textupdate', draw);
      return true;
    },
    /** Whether the page has not been left since it was shut. For its main frame. */
    stays: number => inputs.some(one => one.number === number && one.to === Infinity && !one.isLeft && !one.isOld),
    /** Whether the keyboard is still where the input went. */
    isThere(number) {
      const input = inputs.find(one => one.number === number);
      return !!input?.node && input.isRight === true && hasKeyboard(input);
    },
    /** What was sent until now still counts, whenever it comes. */
    open(number) {
      const input = inputs.find(one => one.number === number);
      if (input) input.to = Math.min(input.to, performance.now());
    },
    stay,
    /** The tab is let go, and Chrome may keep the page again. */
    free() {
      anchor?.close();
      anchor = null;
    },
  };
  Object.defineProperty(globalThis, 'gate', { value: state });
  state.listen();
  // At once, or a page could put its own before all this. `document.open` leaves this one.
  window.visualViewport.addEventListener(OPENED, state.listen);
  return state;
}

export const GATE = `(${gate})(${dom}, ${HOLD})`;
/** The same when a tab is attached, see `stay`. */
export const STAY = `${GATE}.stay()`;
/** For one node of the frame. `this` is the node. */
export const EXPECT = `function expect(number, inside) { return ${GATE}.expect(number, this, inside); }`;
