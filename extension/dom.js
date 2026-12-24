// How our own functions in a page walk through it. A form gives its fields in
// place of its own properties, and a document the pictures and forms with a name,
// `parentNode` and `activeElement` too. So everything is asked for by the getters
// themselves, which nobody can change in a world of its own.

/**
 * `closed` are the closed shadow roots that Chrome has told of. Handed over as
 * text, so it uses nothing from outside.
 */
export function dom(closed = []) {
  const getter = (type, key) => {
    const { get } = Object.getOwnPropertyDescriptor(type.prototype, key);
    return of => get.call(of);
  };
  const method = (type, key) => {
    const real = type.prototype[key];
    return (of, ...args) => real.apply(of, args);
  };
  const [parentOf, childrenOf, typeOf, isConnected] = ['parentNode', 'childNodes', 'nodeType', 'isConnected'].map(key => getter(Node, key));
  const [openOf, slotOf, tagOf] = ['shadowRoot', 'assignedSlot', 'localName'].map(key => getter(Element, key));
  const [read, matches, rectsOf, all, scrollTo] =
    ['getAttribute', 'matches', 'getClientRects', 'querySelectorAll', 'scrollIntoView'].map(key => method(Element, key));
  const [rootOf, contains] = ['getRootNode', 'contains'].map(key => method(Node, key));
  const inRoot = make => {
    const [ofDocument, ofShadow] = [Document, ShadowRoot].map(make);
    return (root, ...args) => (root instanceof ShadowRoot ? ofShadow : ofDocument)(root, ...args);
  };
  const activeOf = inRoot(type => getter(type, 'activeElement'));
  const atPoint = inRoot(type => method(type, 'elementFromPoint'));
  const [bodyOf, topOf] = ['body', 'documentElement'].map(key => getter(Document, key));

  const isElement = node => typeOf(node) === 1;
  const is = (e, selector) => matches(e, selector);
  const isForm = e => e instanceof HTMLFormElement;
  const hosts = new Map(closed.map(root => [root.host, root]));
  const shadowOf = e => openOf(e) ?? hosts.get(e) ?? null;
  /** Slots of a shadow root that something of its host is shown in. */
  const slotsWith = (root, isIt) => [...method(DocumentFragment, 'querySelectorAll')(root, 'slot')]
    .filter(slot => HTMLSlotElement.prototype.assignedNodes.call(slot).some(isIt));
  /**
   * What an event at this point goes to in this root, if it goes through it. A
   * shadow root itself only names its host for a text that is shown in a slot.
   * Undefined if that cannot be told, as several slots are there.
   */
  const hitIn = (root, x, y) => {
    const found = atPoint(root, x, y);
    if (!found || rootOf(found) === root) return found;
    if (!(root instanceof ShadowRoot)) return null;
    // Then it is something of the host, or of what is around that.
    const { host } = root;
    const outside = hitIn(rootOf(host), x, y);
    if (!outside || !contains(host, outside)) return outside && null;
    const range = new Range();
    const isThere = node => {
      if (outside !== host) return contains(node, outside);
      if (typeOf(node) !== 3) return false;
      range.selectNode(node);
      return [...range.getClientRects()].some(r => x >= r.left && x < r.right && y >= r.top && y < r.bottom);
    };
    const slots = slotsWith(root, isThere);
    return slots.length > 1 ? undefined : slots[0] ?? null;
  };
  /** The slot an element is shown in. Closed roots do not tell. */
  const slotAround = node => {
    const inside = hosts.get(parentOf(node));
    return slotOf(node) ?? (inside && slotsWith(inside, one => one === node)[0]);
  };
  /** The element itself and everything around it, as an event goes. */
  const pathOf = from => {
    const path = [];
    for (let node = from; node;) {
      if (isElement(node)) path.push(node);
      node = (isElement(node) && slotAround(node)) || parentOf(node) || (node instanceof ShadowRoot ? node.host : null);
    }
    return path;
  };
  /** All that match, inside of shadow roots too. */
  const deep = (root, selector) => {
    const found = [];
    const every = root instanceof Element ? all : method(root instanceof ShadowRoot ? DocumentFragment : Document, 'querySelectorAll');
    if (root instanceof Element && shadowOf(root)) found.push(...deep(shadowOf(root), selector));
    found.push(...every(root, selector));
    for (const e of every(root, '*')) {
      const inside = shadowOf(e);
      if (inside) found.push(...deep(inside, selector));
    }
    return found;
  };
  return {
    parentOf, childrenOf, typeOf, isConnected, slotOf, tagOf, read, is, rectsOf, all, scrollTo, rootOf, contains,
    activeOf, hitIn, bodyOf, topOf, isElement, isForm, shadowOf, pathOf, deep,
    ownerOf: getter(Node, 'ownerDocument'), fieldsOf: getter(HTMLFormElement, 'elements'),
    editedOf: getter(HTMLElement, 'isContentEditable'),
    /** What a page that draws its text itself gets it with. */
    contextOf: getter(HTMLElement, 'editContext'),
  };
}
