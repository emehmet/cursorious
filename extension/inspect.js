// What runs in the page to find out what a step would reach. It runs in a world
// of its own, so nothing the page has changed is used, and is handed over as
// text. So a function uses nothing from outside but the parts named in `inPage`.
// Only `askGuard` runs among the page's own scripts. An argument that is null
// arrives as undefined.
import { dom } from './dom.js';

/** A function as text, together with the parts it uses. */
export const inPage = work => {
  return `function ${work.name}(...args) { const dom = ${dom}; return (${work}).apply(this, args); }`;
};

/** The innermost element at a point, or without one what has the keyboard. `this` is a document or a shadow root. */
export function find(x, y) {
  const { activeOf, hitIn, shadowOf } = dom();
  let found = null;
  for (let root = this; root; root = shadowOf(found)) {
    const next = x === undefined ? activeOf(root) : hitIn(root, x, y);
    if (next === undefined) throw new Error('unclear');
    if (!next) break;
    found = next;
  }
  return found;
}

/** The largest part of the page around it that is not too much to look for closed shadow roots in. */
export function widest() {
  const { pathOf, all } = dom();
  return pathOf(this).findLast(e => all(e, '*').length <= 5000) ?? null;
}

/** What a document has the keyboard in when nothing else has it. */
export function topOf() {
  const { bodyOf, topOf } = dom();
  return bodyOf(this) ?? topOf(this);
}

/** Whether an element that holds a frame can be seen at all. */
export function isShown() {
  return Element.prototype.checkVisibility.call(this, { visibilityProperty: true });
}

/** Where this node can be pressed: its own place, then those of its labels. */
export function places() {
  const { typeOf, rectsOf, is } = dom();
  const range = new Range();
  const labels = typeOf(this) === 1 && is(this, 'button, input, select, textarea, meter, output, progress') ? this.labels ?? [] : [];
  return [this, ...labels].flatMap(node => {
    const isText = typeOf(node) === 3;
    if (isText) range.selectNode(node);
    const all = [...(isText ? range.getClientRects() : rectsOf(node))];
    const { x, y, width, height } = all.find(r => r.width > 0 && r.height > 0) ?? {};
    return width ? [[x, y, width, height]] : [];
  });
}

/** Whether a press on `hit` is one on this node. */
export function isReachedBy(hit, ...closed) {
  const { typeOf, parentOf, is, pathOf } = dom(closed);
  const me = typeOf(this) === 3 ? parentOf(this) : this;
  return pathOf(hit).some(e => e === me || (is(e, 'label') && e.control === this));
}

export function reveal() {
  const { typeOf, parentOf, isElement, scrollTo } = dom();
  const element = typeOf(this) === 3 ? parentOf(this) : this;
  if (isElement(element)) scrollTo(element, { block: 'center', inline: 'nearest', behavior: 'instant' });
}

/**
 * Everything about `this`, the element reached. Without `known` it gives the
 * elements Chrome has to be asked about: what takes the input, what it is for,
 * the field, a highlighted item, whether it may leave the page, and all controls
 * around. With them it gives the rest, or null if something is not as it was.
 */
export function inspect(known, isKey, x, y) {
  // A form gives its fields in place of its own properties, `parentNode` too.
  const getter = (type, key) => {
    const { get } = Object.getOwnPropertyDescriptor(type.prototype, key);
    return of => get.call(of);
  };
  const [parentOf, childrenOf, typeOf] = ['parentNode', 'childNodes', 'nodeType'].map(key => getter(Node, key));
  const [slotOf, elementsOf] = [getter(Element, 'assignedSlot'), getter(HTMLFormElement, 'elements')];
  const is = (e, selector) => Element.prototype.matches.call(e, selector);
  const read = (e, name) => Element.prototype.getAttribute.call(e, name);
  const isElement = node => typeOf(node) === 1;
  const pathOf = from => {
    const all = [];
    for (let node = from; node;) {
      if (isElement(node)) all.push(node);
      node = (isElement(node) && slotOf(node)) || parentOf(node) || (node instanceof ShadowRoot ? node.host : null);
    }
    return all;
  };

  const roles = [
    'button', 'link', 'menuitem', 'menuitemcheckbox', 'menuitemradio', 'option', 'tab', 'checkbox', 'radio', 'switch',
    'treeitem', 'textbox', 'searchbox', 'combobox', 'slider', 'spinbutton', 'listbox',
  ].map(role => `[role~="${role}" i]`);
  const CONTROL = `button, input, select, textarea, summary, option, label, ${roles}`;
  const addressOf = e => {
    if (!is(e, 'a, area, *|a')) return null;
    const address = read(e, 'href') ?? e.getAttributeNS('http://www.w3.org/1999/xlink', 'href');
    if (address === null) return null;
    try {
      return new URL(address, e.baseURI).href;
    } catch {
      return address;
    }
  };
  const isEdited = e => !is(e, 'form') && e.isContentEditable === true;
  /** The root of an editor. */
  const isEditor = e => isEdited(e) && !(pathOf(e)[1] && isEdited(pathOf(e)[1]));
  const isInput = e =>
    is(e, 'textarea') ||
    (is(e, 'input') && !/^(checkbox|radio|button|submit|reset|image|file|range|color|hidden)$/.test(e.type));
  const isControl = e => is(e, CONTROL) || addressOf(e) !== null || isEditor(e);

  const root = this.getRootNode();
  const active = isKey ? read(this, 'aria-activedescendant') : null;
  const item = active ? (this.ariaActiveDescendantElement ?? root.getElementById?.(active) ?? null) : null;
  const path = pathOf(this);
  const target = isKey ? this : path.find(isControl) ?? this;
  // A label passes the press on.
  const main = item ?? ((!isKey && is(target, 'label') && target.control) || target);
  const own = isKey ? this : main;
  const way = [...new Set([...path, ...pathOf(main)])];
  // With more than a hundred `judge` asks anyway.
  const around = way.filter(e => e !== main && isControl(e)).slice(0, 101);

  const form = way.find(e => e.form instanceof HTMLFormElement && !is(e, 'form'))?.form ?? way.find(e => is(e, 'form')) ?? null;
  const isSubmit = e => is(e, 'button, input') && /^(submit|image)$/.test(e.type) && !!e.form;
  const submits = way.some(isSubmit);
  const href = way.map(addressOf).find(address => address !== null) ?? null;
  const isPart = !!href?.includes('#') && href.split('#')[0] === document.URL.split('#')[0];
  const leaves = (href !== null && !isPart) || submits || (isKey && !!form);
  const all = [target, main, own, item, leaves, ...around];
  if (!known) return all;

  // As it was a moment ago, and still what the input would reach.
  if (known.length !== all.length || !all.every((one, i) => one === known[i]) || !this.isConnected) return null;
  if (x !== undefined && root.elementFromPoint(x, y) !== this) return null;
  const isNobody = !root.activeElement && this === (document.body ?? document.documentElement);
  if (isKey && root.activeElement !== this && !isNobody) return null;

  const isField = e => is(e, 'input, select, textarea') || isEditor(e);
  /** What is to be seen of it, without what somebody has typed. Undefined if that is too much. */
  const LONGEST = 100_001;
  const textOf = (from, isAlone) => {
    let [text, left] = ['', 5000];
    const drawn = (e, part) => /^"(.*)"/s.exec(getComputedStyle(e, part).content)?.[1].replace(/\\(.)/gs, '$1') ?? '';
    const add = e => {
      if (--left < 0 || text.length > LONGEST) return;
      if (e !== from && (isField(e) || is(e, 'script, style, template, noscript, datalist'))) return;
      const { display, visibility } = getComputedStyle(e);
      if (display === 'none') return;
      const gap = /^(inline|contents)/.test(display) ? '' : ' ';
      text += gap + drawn(e, '::before') + (is(e, 'img') ? ` ${e.alt} ` : '');
      const slotted = is(e, 'slot') ? e.assignedNodes() : [];
      for (const child of slotted.length ? slotted : childrenOf((!is(e, 'form') && e.shadowRoot) || e)) {
        if (typeOf(child) === 3) text += visibility === 'visible' ? child.data : '';
        else if (isElement(child) && !isAlone) add(child);
      }
      text += drawn(e, '::after') + gap;
    };
    add(from);
    return left < 0 ? undefined : text.replace(/\s+/g, ' ').trim().slice(0, LONGEST);
  };

  // The guard knows more of them, but it can be hindered.
  const isSecret = e =>
    isInput(e) &&
    (/^\s*password\s*$/i.test(read(e, 'type')) ||
      /(^|\s)(current-password|new-password|one-time-code|cc-\S+)(\s|$)/i.test(read(e, 'autocomplete')) ||
      !['none', '', undefined].includes(getComputedStyle(e).webkitTextSecurity));
  const fields = form
    ? [...elementsOf(form)]
    : [...root.querySelectorAll('input, textarea')].filter(e => !e.form && e.checkVisibility({ visibilityProperty: true }));

  const button = way.find(isSubmit) ?? (form && [...elementsOf(form)].find(isSubmit));
  const method = (button && read(button, 'formmethod')) ?? (form && read(form, 'method')) ?? 'get';
  const isSearch = e => is(e, 'input[type="search" i], search, [role~="searchbox" i], [role~="search" i]');
  const search = !!form && !/^\s*(post|dialog)\s*$/i.test(method) && [...way, ...elementsOf(form)].some(isSearch);

  /** Something of macOS that comes up when it is pressed. */
  const opens =
    is(main, 'select:not([multiple])') && main.size < 2 ? 'menu'
    : is(main, 'input[type="file" i]') ? 'files' : is(main, 'input[type="color" i]') ? 'colors' : null;
  return {
    tag: is(this, 'form') ? 'form' : main.localName,
    isEditor: isEditor(main), isLabel: is(main, 'label'), isInput: isInput(own),
    // It is named, but is not there.
    isLost: !!active && !item,
    opens,
    /** How it is filled in. */
    takes: is(main, 'select') ? 'option' : is(main, 'input') && /^(date|time|month|week|datetime-local)$/.test(main.type) ? 'value' : 'text',
    editable: (isInput(own) && !own.readOnly && !is(own, ':disabled')) || isEditor(own),
    canvas: is(this, 'canvas'),
    href, submits, search,
    download: way.some(e => addressOf(e) !== null && e.hasAttribute('download')),
    secret: isSecret(own),
    secretForm: fields.some(isSecret),
    hasInputs: fields.some(isInput),
    text: isField(main) || isEdited(main) ? '' : textOf(main, !isControl(main)),
    around: around.map(e => (isField(e) || isEdited(e) ? '' : textOf(e, false) ?? null)),
    labels: around.map(e => is(e, 'label')),
  };
}

/** What only the guard knows, see guard.js. */
export function askGuard() {
  return window.__cursorious?.aimed?.(this) ?? null;
}

// --- Filling in

/** Gives a field the keyboard and selects what it holds. */
export function takeKeyboard() {
  this.focus();
  if (this.isContentEditable) getSelection().selectAllChildren(this);
  else this.select?.();
}
/** Whether it still has the keyboard, and whether it holds anything. */
export function hasKeyboard() {
  const { rootOf, activeOf } = dom();
  return activeOf(rootOf(this)) === this ? { isEmpty: !(this.value ?? this.innerText).length } : null;
}
export function valueOf() {
  return (this.value ?? this.innerText).slice(0, 5000);
}
/** Whether a text is in it. Spaces do not count, as an editor writes some of them as others. */
export function holds(text) {
  const plain = one => one.replace(/\s+/g, '');
  return plain(this.value ?? this.innerText).includes(plain(text));
}
/** Kinds without a text that could be typed. */
export function setValue(text) {
  this.value = text;
  for (const type of ['input', 'change']) this.dispatchEvent(new Event(type, { bubbles: true, composed: true }));
}
/** The option by its text, ignoring case, or by its value. Null if there is not exactly one, otherwise whether it stays chosen. */
export function choose(text) {
  const plain = one => one.trim().replace(/\s+/g, ' ').toLowerCase();
  const all = [...this.options].filter(o => !o.disabled && !o.parentElement.disabled);
  const named = all.filter(o => plain(o.label) === plain(text));
  const found = named.length ? named : all.filter(o => o.value === text);
  if (found.length !== 1) return null;
  const isChosen = () => this.selectedOptions.length === 1 && this.selectedOptions[0] === found[0];
  if (isChosen()) return true;
  this.selectedIndex = found[0].index;
  for (const type of ['input', 'change']) this.dispatchEvent(new Event(type, { bubbles: true, composed: true }));
  return isChosen();
}
