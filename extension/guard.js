// Runs in the page itself and before its scripts, so it is handed over as text
// and uses nothing from outside. It catches what would bring Chrome to the
// front: new tabs and windows, and the question before unsaved text is lost.
//
// The page can see `__cursorious`, but only the extension can switch it. The page gets
// nothing there it does not have already, and what comes out of here is only data for
// the extension.
export const BINDING = 'cursoriousAsk';

function guard(secret) {
  // Added again with every attachment. The first one still works, by its name.
  const ask = window.cursoriousAsk;
  delete window.cursoriousAsk;
  if (window.__cursorious) return void window.__cursorious.renew?.(secret);

  // A page can put its own in the place of these later. An older one may have an
  // `EventTarget` of its own already.
  const { apply, defineProperty } = Reflect;
  const { now } = Date;
  /**
   * Works only until this time. After Cancel in Chrome's bar nobody can switch
   * it off any more, so the extension keeps moving it ahead instead.
   */
  let until = 0;
  const isOn = () => now() < until;
  /** New tabs and windows are caught longer, as Chrome lets them come for a while after an input. */
  let opensUntil = 0;
  const catchesTabs = () => isOn() || now() < opensUntil;
  let key = secret;
  const state = {
    set: (mine, ahead, opens) => {
      if (mine === key) [until, opensUntil] = [now() + ahead, now() + opens];
    },
    /** For another service worker. */
    renew: next => {
      if (!isOn()) key = next;
    },
  };
  const { Event, addEventListener, dispatchEvent } = window;
  const getter = (type, key) => {
    const { get } = Object.getOwnPropertyDescriptor(type, key);
    return of => apply(get, of, []);
  };
  const tell = what => ask?.(JSON.stringify(what));

  // While a question is open nothing can move the time ahead.
  for (const name of ['alert', 'confirm', 'prompt']) {
    const real = window[name];
    window[name] = function () {
      const started = now();
      try {
        return real.apply(this, arguments);
      } finally {
        until += now() - started;
      }
    };
  }

  // Leaving with unsaved text. The extension holds the request instead.
  let trial = null;
  let olderAsks = false;
  /** Some pages show that they are being left, so they are asked only if it is needed. */
  const isFirst = !document.documentElement?.hasChildNodes();
  const wouldAsk = () => {
    trial = document.createEvent('BeforeUnloadEvent');
    trial.initEvent('beforeunload', false, true);
    window.dispatchEvent(trial);
    return trial.defaultPrevented || !!trial.returnValue;
  };
  const onLeave = event => {
    const hasAsked = event.defaultPrevented || !!event.returnValue;
    if (event === trial) olderAsks = hasAsked;
    if (!event.isTrusted || !isOn()) return;
    // Handlers from before the guard run first, and Chrome asks for them.
    if (!hasAsked) event.stopImmediatePropagation();
    tell({ what: 'unload', asks: !hasAsked && wouldAsk() });
  };
  // These addresses are loaded without a request that could be held, so the page
  // stays. Measured: this comes before `beforeunload` and names the address.
  window.navigation?.addEventListener('navigate', event => {
    if (!isOn() || event.destination.sameDocument || event.downloadRequest != null) return;
    const { url } = event.destination;
    if (/^https?:/.test(url)) return;
    const isPage = /^(about|blob|data):/.test(url);
    if (isPage && !wouldAsk()) return;
    event.preventDefault();
    // Another application would come up, and Chrome would let go of the tab.
    if (!isPage) tell({ what: 'app', url });
  });
  /** Whether Chrome itself would ask, as the page is older than the guard. */
  state.wouldAsk = () => {
    olderAsks = false;
    if (!isFirst) wouldAsk();
    return olderAsks;
  };
  /** Before the tab is closed, whatever its age. */
  state.asks = wouldAsk;
  // Closing and going back may send no request that could be held. So Chrome asks
  // itself: the extension switches off all guards first and then calls `leave`.
  let pending = null;
  const lateOn = (object, name) => {
    const real = object[name];
    object[name] = function () {
      if (!isOn()) return apply(real, this, arguments);
      pending = () => apply(real, this, arguments);
      tell({ what: 'leaves' });
    };
  };
  lateOn(window, 'close');
  for (const name of ['back', 'forward', 'go']) lateOn(History.prototype, name);
  /** False if it is too late, as the guards may be on again. */
  state.leave = until => {
    if (now() > until) return false;
    const leave = pending;
    pending = null;
    leave?.();
  };

  // What only the user can do.
  const { print } = window;
  window.print = function () {
    if (isOn()) tell({ what: 'print' });
    else apply(print, this, arguments);
  };
  for (const [type, name] of [['DocumentPictureInPicture', 'requestWindow'], ['HTMLVideoElement', 'requestPictureInPicture']]) {
    const real = window[type]?.prototype[name];
    if (!real) continue;
    window[type].prototype[name] = async function () {
      if (!catchesTabs()) return apply(real, this, arguments);
      tell({ what: 'pip' });
      throw new DOMException('Picture-in-picture is not allowed now.', 'NotAllowedError');
    };
  }

  // New tabs and windows.
  const isFrame = (frame, name) => {
    try {
      if (frame.name === name) return true;
    } catch {
      // Of another site.
    }
    for (let i = 0; i < frame.length; i++) if (isFrame(frame[i], name)) return true;
    return false;
  };
  const opensTab = target =>
    !/^_(self|parent|top)$/i.test(target) && (/^(_blank)?$/i.test(target) || !isFrame(window.top, target));
  const full = address => {
    try {
      return new URL(address, document.baseURI);
    } catch {
      return null;
    }
  };
  // The first document of a new frame hears nothing of where it goes, so what gives
  // the frame its address is watched. Measured: with the address in `innerHTML` a
  // `MutationObserver` comes too late.
  const frames = HTMLIFrameElement.prototype;
  const isStopped = address => {
    const url = isOn() && full(address);
    if (!url || /^(https?|about|blob|data|javascript|chrome-extension):$/.test(url.protocol)) return false;
    tell({ what: 'app', url: url.href });
    return true;
  };
  const src = Object.getOwnPropertyDescriptor(frames, 'src');
  Object.defineProperty(frames, 'src', {
    ...src,
    set(address) {
      if (!isStopped(address)) apply(src.set, this, [address]);
    },
  });
  // Looked up each time, as a page may put its own there later.
  const inherited = Object.getPrototypeOf(frames);
  frames.setAttribute = function (name, value) {
    if (!/^src$/i.test(name) || !isStopped(value)) apply(inherited.setAttribute, this, arguments);
  };

  const baseTarget = () => document.querySelector('base[target]')?.getAttribute('target');

  const guarded = open => function (address, target, features) {
    if (!catchesTabs() || !opensTab(String(target ?? ''))) return apply(open, this, arguments);
    const isSized = /(^|[\s,])(popup(?!\s*=\s*(0|no|false))|(inner)?(width|height)|left|top|screen[xy])\b/i;
    const url = address ? full(address)?.href : 'about:blank';
    tell({ what: 'popup', url, sized: isSized.test(features ?? ''), post: false });
    return null;
  };
  window.open = guarded(window.open);

  /** What a link or a form would open in a new tab, if it does. A click can demand one. */
  const ofLink = (link, isForced) => {
    const target = isForced ? '_blank' : link.getAttribute('target') || baseTarget();
    const address = link.getAttribute('href') ?? link.getAttribute('xlink:href');
    if (address === null || !target || !opensTab(target)) return null;
    const url = full(address);
    if (link.hasAttribute('download') && (url?.origin === location.origin || url?.protocol === 'data:')) return null;
    return { url: url?.href, post: false };
  };
  // A form gives its fields in place of its own properties.
  const { getAttribute, querySelectorAll, getRootNode } = Element.prototype;
  const [parentOf, isIn, typeOf] = ['parentNode', 'isConnected', 'nodeType'].map(key => getter(Node.prototype, key));
  const ofForm = (form, button, isForced) => {
    const get = name => button?.getAttribute(`form${name}`) ?? getAttribute.call(form, name);
    const target = isForced ? '_blank' : get('target') || baseTarget();
    const method = (get('method') ?? '').toLowerCase();
    if (!target || method === 'dialog' || !opensTab(target)) return null;
    const url = full(get('action') || document.URL);
    if (method === 'post' || !url) return { url: url?.href, post: true };
    const fields = [...new FormData(form, button)].map(([name, value]) => [name, value.name ?? value]);
    url.search = new URLSearchParams(fields);
    return { url: url.href, post: false };
  };

  /**
   * Calls `find` when the page has finished with the event. If it gives what
   * would open and the page has not prevented it, that is told instead.
   */
  const afterPage = (event, find) => {
    const root = event.currentTarget;
    const { type } = event;
    const last = now => {
      root.removeEventListener(type, last);
      // An event that does not bubble leaves this behind for the next one.
      if (now !== event) return;
      const popup = !event.defaultPrevented && find();
      if (!popup) return;
      event.preventDefault();
      let isPrevented = false;
      event.preventDefault = () => (isPrevented = true);
      // A page often stops the event first and prevents it one line later.
      queueMicrotask(() => isPrevented || tell({ what: 'popup', sized: false, ...popup }));
    };
    // Added only now, so it comes after those of the page.
    root.addEventListener(type, last);
    for (const name of ['stopPropagation', 'stopImmediatePropagation']) {
      const stop = event[name];
      event[name] = () => {
        stop.call(event);
        last(event);
      };
    }
  };
  const hearIn = (root, type, f) => apply(addEventListener, root, [type, f, true]);
  /** A click in a closed shadow root is heard there and in the window. */
  const found = new WeakSet();
  const onClick = event => {
    const { isTrusted, button, metaKey, ctrlKey, shiftKey } = event;
    // The user may want a tab of their own. A script gets one in the same way.
    if (!catchesTabs() || found.has(event) || (isTrusted && (button || metaKey || ctrlKey || shiftKey))) return;
    const isForced = button === 1 || metaKey || shiftKey;
    const path = event.composedPath();
    const find = (names, isIt) => path.find(e => e instanceof Element && names.test(e.localName) && isIt(e));
    const link = find(/^(a|area)$/i, () => true);
    const sender = link ? null : find(/^(button|input)$/i, e => /^(submit|image)$/.test(e.type) && e.form);
    if (!link && !sender) return;
    found.add(event);
    if (link) return afterPage(event, () => ofLink(link, isForced));
    const root = apply(getRootNode, sender.form, []);
    if (root !== document) hearIn(root, 'submit', onSubmit);
    if (isForced) afterPage(event, () => ofForm(sender.form, sender, true));
  };
  const onSubmit = event => {
    if (catchesTabs()) afterPage(event, () => ofForm(event.target, event.submitter));
  };
  // What happens in here does not all reach the window.
  const { attachShadow } = Element.prototype;
  Element.prototype.attachShadow = function () {
    const root = apply(attachShadow, this, arguments);
    hearIn(root, 'submit', onSubmit);
    if (root.mode === 'closed') hearIn(root, 'click', onClick);
    return root;
  };

  /** Nor does what is not in the document. */
  const outside = (element, act) => {
    const root = catchesTabs() && !isIn(element) && apply(getRootNode, element, []);
    if (root) hearIn(root, 'click', onClick);
    try {
      return act();
    } finally {
      if (root) root.removeEventListener('click', onClick, true);
    }
  };
  const { click } = HTMLElement.prototype;
  HTMLElement.prototype.click = function () {
    outside(this, () => apply(click, this, []));
  };
  let events = Node.prototype;
  while (!Object.hasOwn(events, 'dispatchEvent')) events = Object.getPrototypeOf(events);
  events.dispatchEvent = function (event) {
    const act = () => apply(dispatchEvent, this, arguments);
    return event?.type === 'click' && this instanceof Element ? outside(this, act) : act();
  };
  const { submit } = HTMLFormElement.prototype;
  HTMLFormElement.prototype.submit = function () {
    const popup = catchesTabs() && isIn(this) && ofForm(this);
    if (popup) tell({ what: 'popup', sized: false, ...popup });
    else submit.call(this);
  };
  /**
   * The gate prevents the menu of Chrome and a tab of its own before the page hears of the
   * click. Many pages do nothing for one that is prevented, so they are told only what
   * they have done themselves.
   */
  const onEarly = event => {
    const { isTrusted, type, metaKey, shiftKey } = event;
    if (!isOn() || !isTrusted || (type === 'click' && !metaKey && !shiftKey)) return;
    const prevent = event.preventDefault;
    let isPrevented = false;
    const act = () => {
      isPrevented = true;
      apply(prevent, event, []);
    };
    defineProperty(event, 'preventDefault', { configurable: true, writable: true, value: act });
    defineProperty(event, 'defaultPrevented', { configurable: true, get: () => isPrevented });
    defineProperty(event, 'returnValue', { configurable: true, get: () => !isPrevented, set: value => value || act() });
  };
  /** Between two calls every input is of the user, and so is what comes of it. */
  const onUser = event => {
    if (!event.isTrusted || isOn() || !catchesTabs()) return;
    opensUntil = 0;
    tell({ what: 'user' });
  };

  // A field that was secret once stays so, also after "show" has made it plain.
  const secrets = new WeakSet();
  let all = [];
  const keep = field => {
    if (secrets.has(field)) return;
    secrets.add(field);
    all.push(new WeakRef(field));
  };
  const isSecret = field =>
    field.type === 'password' ||
    /(^|\s)(current-password|new-password|one-time-code|cc-\S+)(\s|$)/i.test(field.getAttribute('autocomplete')) ||
    !['none', '', undefined].includes(getComputedStyle(field).webkitTextSecurity);
  const mark = node => {
    if (/^(input|textarea)$/.test(node?.localName) && isSecret(node)) keep(node);
  };
  const markAll = root => {
    if (root instanceof Element) querySelectorAll.call(root, 'input, textarea').forEach(mark);
  };
  const observer = new MutationObserver(changes => {
    for (const { target, addedNodes, attributeName, oldValue } of changes) {
      if (target === document) listen();
      if (attributeName === 'type' && /^password$/i.test(oldValue)) keep(target);
      if (attributeName) mark(target);
      for (const node of addedNodes) {
        mark(node);
        markAll(node);
      }
    }
  });
  const look = () => {
    Document.prototype.querySelectorAll.call(document, 'input, textarea').forEach(mark);
    observer.observe(document, {
      subtree: true, childList: true, attributeOldValue: true,
      attributeFilter: ['type', 'autocomplete', 'class', 'style'],
    });
  };
  look();
  const onFocus = event => mark(event.composedPath()[0]);
  const isMarked = field => secrets.has(field);
  /**
   * Also those that have just been removed. Null where a sandbox lets no script
   * run: there nothing has told the guard what the page around it has changed.
   */
  const marked = () => {
    let isHeard = false;
    try {
      // Pages often have an `Event` of their own.
      const probe = document.createEvent('Event');
      probe.initEvent('cursorious', false, false);
      const target = document.createElement('i');
      target.addEventListener('cursorious', () => (isHeard = true));
      target.dispatchEvent(probe);
    } catch {
      // Then it cannot tell either.
    }
    if (!isHeard) return null;
    all = all.filter(field => field.deref());
    return all.map(field => field.deref()).filter(Boolean);
  };
  /** The form around a field, also when it is in the shadow root of a component. */
  const formOf = field => {
    if (field.form) return field.form;
    // A document gives a picture with the name of a property, and that would lead back.
    for (let node = field; node && typeOf(node) !== 9; node = node.assignedSlot ?? parentOf(node) ?? node.host) if (node instanceof HTMLFormElement) return node;
    return null;
  };
  /** Whether a field is or was secret, and whether there is such a one beside it. */
  const aimed = field => {
    const all = marked();
    if (!all) return null;
    const form = formOf(field);
    const isBeside = one =>
      one.isConnected && formOf(one) === form && (!!form || one.checkVisibility({ visibilityProperty: true }));
    return [isMarked(field), all.some(isBeside)];
  };
  Object.assign(state, { isSecret: isMarked, secrets: marked, aimed });

  /** Again whenever the page may have opened its document anew, as that takes all of these away. */
  const listen = () => {
    const hear = (type, f, isEarly = false) => apply(addEventListener, window, [type, f, isEarly]);
    hear('beforeunload', onLeave);
    hear('click', onEarly, true);
    hear('contextmenu', onEarly, true);
    hear('click', onClick, true);
    hear('submit', onSubmit, true);
    hear('pointerdown', onUser, true);
    hear('keydown', onUser, true);
    // The first document of a frame hands its window on to the next.
    hear('DOMContentLoaded', look, true);
    // The observer does not see into shadow roots, but whoever types goes there.
    hear('focusin', onFocus, true);
  };
  listen();
  // This stays, and the gate has heard of it before: it has to come before the guard
  // there too. Both have to be back before the page can put its own first.
  const [windowOf, viewOf] = [getter(Document.prototype, 'defaultView'), getter(window, 'visualViewport')];
  apply(addEventListener, viewOf(window), ['cursorious', listen]);
  const tellOpened = document => {
    try {
      // It may be that of another frame.
      const opened = windowOf(document);
      if (opened) apply(dispatchEvent, viewOf(opened), [new Event('cursorious')]);
    } catch {
      // Not a document.
    }
  };
  for (const name of ['open', 'write', 'writeln']) {
    const real = Document.prototype[name];
    // With three arguments it is `window.open`.
    const opens = guarded(real);
    Document.prototype[name] = function () {
      if (name === 'open' && arguments.length > 2) return apply(opens, this, arguments);
      try {
        return apply(real, this, arguments);
      } finally {
        tellOpened(this);
      }
    };
  }

  Object.defineProperty(window, '__cursorious', { value: Object.freeze(state) });
}

/** New with every service worker, and no page gets to see it. */
const KEY = JSON.stringify(crypto.randomUUID());
export const GUARD = `(${guard})(${KEY})`;
/** Has to be sent again before this time is over. */
export const AHEAD = 3000;
/** New tabs and windows are still caught for `opens` milliseconds. */
const set = (ahead, opens) => `window.__cursorious?.set?.(${KEY}, ${ahead}, ${opens})`;
export const ON = set(AHEAD, 0);
export const off = opens => set(0, opens);
/** What the page has called to leave, once the guards are off. */
export const LEAVE = 'window.__cursorious?.leave()';
/** The same until this time. */
export const leaveBy = until => `window.__cursorious?.leave(${until})`;
/** Null also where no guard runs or one from before an update of the extension. */
export const SECRETS = 'window.__cursorious?.secrets?.() ?? null';
export const WOULD_ASK = '!!window.__cursorious?.wouldAsk()';
export const ASKS = '!!window.__cursorious?.asks()';
