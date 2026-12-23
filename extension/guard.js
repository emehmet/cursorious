// Runs in the page itself and before its scripts, so it is handed over as text
// and uses nothing from outside. It catches what would bring Chrome to the
// front: new tabs and windows, and the question before unsaved text is lost.
//
// The page can see and change `__cursorious`. It gets nothing there it does not
// have already, and what comes out of here is only data for the extension.
export const BINDING = 'cursoriousAsk';

function guard() {
  // Added again with every attachment. The first one still works, by its name.
  const ask = window.cursoriousAsk;
  delete window.cursoriousAsk;
  if (window.__cursorious) return;

  /**
   * Works only until this time. After Cancel in Chrome's bar nobody can switch
   * it off any more, so the extension keeps moving it ahead instead.
   */
  const state = { until: 0 };
  const isOn = () => Date.now() < state.until;
  // A page can put its own in the place of these later. An older one may have an
  // `EventTarget` of its own already.
  const { apply } = Reflect;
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
      const started = Date.now();
      try {
        return real.apply(this, arguments);
      } finally {
        state.until += Date.now() - started;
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
    if (!/^(about|blob|data):/.test(event.destination.url)) return;
    if (wouldAsk()) event.preventDefault();
  });
  /** Whether Chrome itself would ask, as the page is older than the guard. */
  state.wouldAsk = () => {
    olderAsks = false;
    if (!isFirst) wouldAsk();
    return olderAsks;
  };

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
  const baseTarget = () => document.querySelector('base[target]')?.getAttribute('target');

  const guarded = open => function (address, target, features) {
    if (!isOn() || !opensTab(String(target ?? ''))) return apply(open, this, arguments);
    const isSized = /(^|[\s,])(popup(?!\s*=\s*(0|no|false))|(inner)?(width|height)|left|top|screen[xy])\b/i;
    const url = address ? full(address)?.href : 'about:blank';
    tell({ what: 'popup', url, sized: isSized.test(features ?? ''), post: false });
    return null;
  };
  window.open = guarded(window.open);

  /** What a link or a form would open in a new tab, if it does. */
  const ofLink = link => {
    const target = link.getAttribute('target') || baseTarget();
    const address = link.getAttribute('href') ?? link.getAttribute('xlink:href');
    if (address === null || !target || !opensTab(target)) return null;
    const url = full(address);
    if (link.hasAttribute('download') && (url?.origin === location.origin || url?.protocol === 'data:')) return null;
    return { url: url?.href, post: false };
  };
  // A form gives its fields in place of its own properties.
  const { getAttribute, querySelectorAll } = Element.prototype;
  const [parentOf, isIn, typeOf] = ['parentNode', 'isConnected', 'nodeType'].map(key => getter(Node.prototype, key));
  const ofForm = (form, button) => {
    const get = name => button?.getAttribute(`form${name}`) ?? getAttribute.call(form, name);
    const target = get('target') || baseTarget();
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
  const onClick = event => {
    if (!isOn() || event.button || event.metaKey || event.ctrlKey || event.shiftKey) return;
    const link = event.composedPath().find(e => e instanceof Element && /^(a|area)$/i.test(e.localName));
    if (link) afterPage(event, () => ofLink(link));
  };
  const onSubmit = event => {
    if (isOn()) afterPage(event, () => ofForm(event.target, event.submitter));
  };

  // These two send the window no event.
  const click = HTMLElement.prototype.click;
  HTMLElement.prototype.click = function () {
    const root = isOn() && !this.isConnected && this.getRootNode();
    if (root) root.addEventListener('click', onClick, true);
    try {
      click.call(this);
    } finally {
      if (root) root.removeEventListener('click', onClick, true);
    }
  };
  const submit = HTMLFormElement.prototype.submit;
  HTMLFormElement.prototype.submit = function () {
    const popup = isOn() && isIn(this) && ofForm(this);
    if (popup) tell({ what: 'popup', sized: false, ...popup });
    else submit.call(this);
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
  Object.defineProperties(state, {
    isSecret: { value: isMarked }, secrets: { value: marked }, aimed: { value: aimed },
  });

  /** Again whenever the page may have opened its document anew, as that takes all of these away. */
  const listen = () => {
    const hear = (type, f, isEarly = false) => apply(addEventListener, window, [type, f, isEarly]);
    hear('beforeunload', onLeave);
    hear('click', onClick, true);
    hear('submit', onSubmit, true);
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

  Object.defineProperty(window, '__cursorious', { value: state });
}

export const GUARD = `(${guard})()`;
/** Has to be sent again before this time is over. */
export const AHEAD = 3000;
export const ON = `if (window.__cursorious) __cursorious.until = Date.now() + ${AHEAD}`;
export const OFF = 'if (window.__cursorious) __cursorious.until = 0';
/** Null also where no guard runs or one from before an update of the extension. */
export const SECRETS = 'window.__cursorious?.secrets?.() ?? null';
export const WOULD_ASK = '!!window.__cursorious?.wouldAsk()';
