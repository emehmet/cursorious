// What runs in the page to find out what a step would reach. It runs in a world
// of its own, so nothing the page has changed is used, and is handed over as
// text. So a function uses nothing from outside but the parts named in `inPage`.
// Only `askGuard` runs among the page's own scripts. An argument that is null
// arrives as undefined.
import { dom } from './dom.js';
import { forms } from './forms.js';
import { shown } from './shown.js';

/** A function as text, together with the parts it uses. */
export const inPage = work => {
  const parts = Object.entries({ dom, shown, forms }).filter(([name]) => work === inspect || name === 'dom');
  return `function ${work.name}(...args) { ${parts.map(([name, part]) => `const ${name} = ${part};`).join(' ')} return (${work}).apply(this, args); }`;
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

/**
 * Whether a frame or a field can be in a picture. A transparent field for a code often has
 * its digits drawn beside it. And a dialog, a pop-up or what fills the screen is drawn
 * without what is around it, so then being transparent does not count at all.
 */
export function canBeSeen() {
  const { pathOf, is } = dom();
  const opacityProperty = is(this, 'iframe, frame, object, embed, input[type=password]')
    && !pathOf(this).some(e => is(e, ':modal, :popover-open, :fullscreen'));
  return Element.prototype.checkVisibility.call(this, { visibilityProperty: true, opacityProperty });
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
 * the field, a highlighted item, and all controls around. With them it gives the
 * rest, or null if something is not as it was.
 * `closed` are the closed shadow roots in the page.
 */
export function inspect(known, isKey, x, y, ...closed) {
  const tools = dom(closed);
  const { is, read, pathOf, tagOf, rootOf, activeOf, hitIn, bodyOf, topOf, isConnected, shadowOf, contextOf } = tools;
  const { isField, isEdited, textOf, areaOf, areaText } = shown(tools);
  const { formOf, isInput, isSecret, factsOf } = forms(tools);

  const roles = [
    'button', 'link', 'menuitem', 'menuitemcheckbox', 'menuitemradio', 'option', 'tab', 'checkbox', 'radio', 'switch',
    'treeitem', 'textbox', 'searchbox', 'combobox', 'slider', 'spinbutton', 'listbox',
  ].map(role => `[role~="${role}" i]`);
  /** What a list repeats, as in read.js. */
  const ROW = 'li, tr, article, [role~="row" i], [role~="listitem" i], [role~="article" i]';
  const CONTROL = `button, input, select, textarea, summary, option, label, ${roles}`;
  const resolved = address => {
    try {
      return new URL(address, document.baseURI).href;
    } catch {
      return address;
    }
  };
  const addressOf = e => {
    if (!is(e, 'a, area, *|a')) return null;
    const address = read(e, 'href') ?? e.getAttributeNS('http://www.w3.org/1999/xlink', 'href');
    return address === null ? null : resolved(address);
  };
  /** The root of an editor, also of one that draws its text itself. */
  const isEditor = e => (e instanceof HTMLElement && !!contextOf(e)) || (isEdited(e) && isField(e));
  const isControl = e => is(e, CONTROL) || addressOf(e) !== null || isEditor(e);

  const root = rootOf(this);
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
  const area = isKey || isControl(main) ? [main] : areaOf(main);

  const form = factsOf(way, isKey);
  const href = way.map(addressOf).find(address => address !== null) ?? null;
  const all = [target, main, own, item, ...around];
  if (!known) return all;

  // As it was a moment ago, and still what the input would reach.
  if (known.length !== all.length || !all.every((one, i) => one === known[i]) || !isConnected(this)) return null;
  if (x !== undefined && hitIn(root, x, y) !== this) return null;
  const isNobody = !activeOf(root) && this === (bodyOf(document) ?? topOf(document));
  if (isKey && activeOf(root) !== this && !isNobody) return null;

  const isDate = is(main, 'input') && /^(date|time|month|week|datetime-local)$/.test(main.type);
  /** Something of macOS that comes up when it is pressed. */
  const opens =
    is(main, 'select:not([multiple])') && main.size < 2 ? 'menu'
    : is(main, 'input[type="file" i]') ? 'files' : is(main, 'input[type="color" i]') ? 'colors'
    : isDate ? 'calendar' : null;
  // Of a component it is not known which part of it takes the press.
  const isLeftOut = e => !shadowOf(this) && isControl(e) && e !== this;
  const text = isKey || isControl(main) ? textOf(main) : areaText(area, isLeftOut);
  // By this the user knows which of several equal buttons it is.
  const rows = isKey ? [] : way.filter(e => e !== main && is(e, ROW));
  const isNotTold = e => e === main || (is(e, CONTROL) && !is(e, 'label, [role~="link" i]'));
  let row = null;
  for (let i = 0; i < rows.length && !row; i++) {
    // Of a row further out not what stands in the other rows in it, as one of them would be named.
    const say = isLeftOut => textOf(rows[i], { isLeftOut: e => (i > 0 && is(e, ROW)) || isLeftOut(e), longest: 200, isCut: true });
    // What it is about may be a button itself.
    row = say(isNotTold) || say(e => e === main);
  }
  // A sign of a font says nothing, but what comes up beside the pointer does.
  const title = typeof text !== 'string' || /[\p{L}\p{N}]/u.test(text) ? '' : read(main, 'title') ?? '';
  return {
    tag: tagOf(main),
    isEditor: isEditor(main), isLabel: is(main, 'label'), isInput: isInput(own),
    // It is named, but is not there.
    isLost: !!active && !item,
    opens,
    /** How it is filled in. */
    takes: is(main, 'select') ? 'option' : isDate ? 'value' : 'text',
    isDisabled: is(main, ':disabled'),
    editable: (isInput(own) && !own.readOnly && !is(own, ':disabled')) || isEditor(own),
    canvas: is(this, 'canvas'),
    href, submits: form.submits, search: form.search,
    action: form.action && resolved(form.action),
    download: way.some(e => addressOf(e) !== null && read(e, 'download') !== null),
    secret: isSecret(own), secretForm: form.secretForm, hasInputs: form.hasInputs,
    text: title ? `${text} ${title}`.trim() : text,
    row: row || null,
    around: around.map(e => textOf(e)),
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
/** Null where it has become a password. */
export function valueOf() {
  return this.type === 'password' ? null : (this.value ?? this.innerText).slice(0, 5000);
}
/** Kinds without a text that could be typed. */
export function setValue(text) {
  this.value = text;
  for (const type of ['input', 'change']) this.dispatchEvent(new Event(type, { bubbles: true, composed: true }));
}
/**
 * The option by its text, ignoring case. Never by its value, as the user is asked
 * about the text. Null if there is not exactly one, otherwise whether it stays chosen.
 */
export function choose(text) {
  const plain = one => one.trim().replace(/\s+/g, ' ').toLowerCase();
  const all = [...this.options].filter(o => !o.disabled && !o.parentElement.disabled);
  const found = all.filter(o => plain(o.label) === plain(text));
  if (found.length !== 1) return null;
  const isChosen = () => this.selectedOptions.length === 1 && this.selectedOptions[0] === found[0];
  if (isChosen()) return true;
  this.selectedIndex = found[0].index;
  for (const type of ['input', 'change']) this.dispatchEvent(new Event(type, { bubbles: true, composed: true }));
  return isChosen();
}
