// A page and its frames as a short list: what can be used, what is written
// there and how it is divided. The full tree of a long page has many megabytes.
import { SECRETS } from './guard.js';
import { check } from './link.js';
import { command, contextOf, frames } from './tabs.js';

/** Longest wait for a sign of life, for the page, and after that for its frames. */
const ALIVE = 1500;
/** Measured: 80,000 nodes take Chrome 3.8 seconds, a very long article a good second. */
const PAGE = 6000;
const FRAMES = 700;
const LIMITS = { controls: 600, texts: 2000, characters: 30_000, areas: 40 };
/** The application shows less of a name and of a text, and cuts them itself. */
const LONGEST_NAME = 300;
const SHOWN_NAME = 160;
const LONGEST_TEXT = 4100;
const LONGEST_ADDRESS = 8000;
/** More secret fields than this in one frame, and it is not read. */
const MOST_SECRETS = 500;
const TOO_MANY = 'Too many secret fields.';
/** A shorter secret is part of too many words. */
const SHORTEST_SECRET = 4;
const MASK = '-webkit-text-security';
const WORLD = 'cursorious';

const wait = ms => new Promise(done => setTimeout(done, ms));

// --- What a page is made of

/** Named as in windows, see `role_name` in ax.rs. */
const ROLES = {
  button: 'Button', DisclosureTriangle: 'Button', ColorWell: 'Button', link: 'Link',
  textbox: 'TextField', searchbox: 'TextField', spinbutton: 'TextField',
  Date: 'TextField', DateTime: 'TextField', InputTime: 'TextField',
  combobox: 'PopUpButton', slider: 'Slider', checkbox: 'CheckBox', switch: 'CheckBox',
  radio: 'RadioButton', tab: 'RadioButton', option: 'Option', treeitem: 'TreeItem',
  menuitem: 'MenuItem', menuitemcheckbox: 'MenuItem', menuitemradio: 'MenuItem',
  image: 'Image', img: 'Image',
};
const HAS_VALUE = new Set(['TextField', 'TextArea', 'ComboBox', 'PopUpButton', 'Slider']);
const AREAS = new Set([
  'navigation', 'main', 'search', 'form', 'region', 'complementary', 'banner', 'contentinfo', 'dialog',
  'alertdialog', 'group', 'radiogroup', 'toolbar', 'table', 'grid', 'treegrid', 'tree', 'tablist', 'tabpanel',
  'list', 'listbox', 'menu', 'menubar', 'figure', 'article', 'Iframe',
]);

const property = (node, name) => node.properties?.find(p => p.name === name)?.value?.value;
const text = value => (value === undefined || value === null ? '' : String(value));

function roleOf(node) {
  const role = node.role?.value;
  if (!Object.hasOwn(ROLES, role)) return null;
  if (role === 'textbox' && property(node, 'multiline') === true) return 'TextArea';
  if (role === 'combobox' && property(node, 'editable')) return 'ComboBox';
  return ROLES[role];
}
function valueOf(node, role) {
  if (HAS_VALUE.has(role)) return text(node.value?.value);
  const state = property(node, 'checked') ?? property(node, 'pressed') ?? property(node, 'selected');
  if (state === undefined) return null;
  return { true: 'on', false: 'off' }[state] ?? String(state);
}

/** The guard knows these as well, but it runs in the page and can be hindered. */
const SECRET_KIND = /(^|\s)(current-password|new-password|one-time-code|cc-\S+)(\s|$)/i;

/**
 * What the snapshot knows of the nodes of one frame, by `backendNodeId`: the
 * place in the page's view, and whether it is secret and with which contents.
 * Measured: places and scrolling are in pixels of the screen, from the top of
 * the document, and `ratio` of them make one of the page.
 */
export function boxesOf({ documents, strings }, frame, place, ratio, marked) {
  const boxes = new Map();
  const mine = documents.find(d => strings[d.frameId] === frame);
  if (!mine) throw new Error('The frame is not in the snapshot.');
  const { nodes, layout } = mine;
  const all = nodes.backendNodeId.map((id, i) => {
    const attributes = {};
    const list = nodes.attributes[i] ?? [];
    for (let at = 0; at < list.length; at += 2) attributes[strings[list[at]].toLowerCase()] = strings[list[at + 1]];
    const box = {
      rect: [0, 0, 0, 0],
      secret: marked.has(id) || /^\s*password\s*$/i.test(attributes.type) || SECRET_KIND.test(attributes.autocomplete),
      contents: [attributes.value, strings[nodes.nodeValue[i]]],
    };
    boxes.set(id, box);
    return box;
  });
  for (const { index, value } of [nodes.inputValue, nodes.textValue]) {
    index.forEach((i, at) => all[i].contents.push(strings[value[at]]));
  }
  layout.nodeIndex.forEach((i, at) => {
    const [x, y, width, height] = layout.bounds[at];
    const mask = strings[layout.styles[at]?.[0]];
    if (mask && mask !== 'none') all[i].secret = true;
    if (!place) return;
    const [across, down] = place.scale.map(scale => scale / ratio);
    all[i].rect = [
      place.x + (x - mine.scrollOffsetX) * across, place.y + (y - mine.scrollOffsetY) * down, width * across, height * down,
    ];
  });
  if (all.filter(box => box.secret).length > MOST_SECRETS) throw new Error(TOO_MANY);
  return boxes;
}

/** Takes what the secret fields contain out of any other text. */
function hiding(ax, boxes) {
  const secrets = new Set();
  const add = content => {
    const whole = text(content).toWellFormed();
    for (const part of [whole, ...whole.split('\n')]) {
      const plain = part.trim().replace(/\s+/g, ' ');
      if ([...plain].length < SHORTEST_SECRET) continue;
      for (const form of [part, plain, encodeURIComponent(part)]) secrets.add(form);
    }
  };
  for (const [frame, nodes] of ax) {
    const known = boxes.get(frame);
    for (const { secret, contents } of known.values()) if (secret) contents.forEach(add);
    // It may have been typed since the snapshot.
    for (const node of nodes) if (known.get(node.backendDOMNodeId)?.secret) add(node.value?.value);
  }
  // One may contain another.
  const all = [...secrets].sort((a, b) => b.length - a.length);
  // A single character at first, or the word itself could be taken for a secret.
  return string => all.reduce((left, secret) => left.replaceAll(secret, '\0'), string).replaceAll('\0', '[hidden]');
}

const isIn = ([x, y, width, height], [left, top, w, h]) =>
  width > 0 && height > 0 && x < left + w && y < top + h && x + width > left && y + height > top;

/**
 * `ax` has the nodes of the accessibility tree, `boxes` the answers of
 * `boxesOf` and `view` what can be seen in the page's view, each by frame.
 * What is in view comes first.
 */
export function compact(ax, boxes, view, limits) {
  const found = { controls: [], texts: [], areas: [] };
  for (const [frame, nodes] of ax) {
    const known = boxes.get(frame);
    const seen = view.get(frame);
    const byId = new Map(nodes.map(node => [node.nodeId, node]));
    // Not recursive, as a page may be nested deeply. `inside` is the control around.
    const rest = nodes.filter(node => !byId.has(node.parentId)).map(node => ({ node, inside: null })).reverse();
    while (rest.length) {
      const { node, inside } = rest.pop();
      byId.delete(node.nodeId);
      // Unknown is what Chrome draws itself, such as the inside of a field, what
      // has come since the snapshot and what belongs to another frame.
      const box = known.get(node.backendDOMNodeId);
      const role = roleOf(node);
      const name = text(node.name?.value).trim();
      let around = inside;
      if (box && !node.ignored) {
        const item = {
          ref: `${frame}:${node.backendDOMNodeId}`, role: role ?? node.role?.value ?? '', name, value: null,
          rect: box.rect, enabled: property(node, 'disabled') !== true, secret: box.secret,
        };
        const isSeen = !!seen && isIn(box.rect, seen);
        const add = list => list.push({ item, isSeen });
        if (role) {
          if (!box.secret) item.value = valueOf(node, role);
          if (role !== 'Image' || name) add(found.controls);
          around = item;
        } else if (!box.secret && name) {
          if (item.role === 'StaticText') {
            const said = [inside?.name.slice(0, SHOWN_NAME), inside?.value];
            if (!said.some(one => one?.includes(name))) add(found.texts);
          } else if (AREAS.has(item.role)) add(found.areas);
        }
      }
      // What is in a secret field is its value. The choices of a closed list are not on the page.
      if (box?.secret || node.role?.value === 'MenuListPopup') continue;
      for (const id of (node.childIds ?? []).toReversed()) {
        const child = byId.get(id);
        if (child) rest.push({ node: child, inside: around });
      }
    }
  }

  const hide = hiding(ax, boxes);
  const cut = (string, longest) => hide(string).slice(0, longest).toWellFormed();
  let leftOut = 0;
  const take = (list, most, characters = Infinity) => {
    const taken = [];
    let room = characters;
    for (const { item } of [...list.filter(one => one.isSeen), ...list.filter(one => !one.isSeen)]) {
      if (taken.length >= most) break;
      const name = cut(item.name, item.role === 'StaticText' ? LONGEST_TEXT : LONGEST_NAME);
      room -= name.length;
      if (room < 0) break;
      taken.push({ ...item, name, value: item.value === null ? null : cut(item.value, LONGEST_NAME) });
    }
    leftOut += list.length - taken.length;
    return taken;
  };
  const controls = take(found.controls, limits.controls);
  const texts = take(found.texts, limits.texts, limits.characters);
  const areas = take(found.areas, limits.areas);
  return { controls, texts, areas, left_out: leftOut };
}

// --- Asking Chrome for it

/** Scheme, host and port, or null for what is no site. */
function siteOf(address) {
  try {
    const { protocol, origin } = new URL(address);
    return /^https?:$/.test(protocol) ? origin : null;
  } catch {
    return null;
  }
}
/**
 * Where a frame comes from. An empty one has the origin of whoever made it. A
 * sandbox takes the origin away, and then the server it came from counts.
 */
const siteOfFrame = ({ origin, url }) => siteOf(origin) ?? siteOf(url);

/** Frames share a session, and releasing a group must not take another frame's objects. */
let groups = 0;
/** Fields the guard has seen as secret, whatever they are now. */
async function marksOf(tab, frame) {
  const uniqueContextId = contextOf(tab, frame);
  // No script runs in it, so nothing has been marked or changed.
  if (!uniqueContextId) return new Set();
  const objectGroup = `${WORLD} ${++groups}`;
  const params = { expression: SECRETS, uniqueContextId, objectGroup };
  const { result, exceptionDetails } = await command(tab, frame, 'Runtime.evaluate', params);
  if (exceptionDetails || !result?.objectId) throw new Error('The guard does not answer.');
  try {
    const list = await command(tab, frame, 'Runtime.getProperties', { objectId: result.objectId, ownProperties: true });
    const fields = list.result.filter(one => one.value?.subtype === 'node');
    if (fields.length > MOST_SECRETS) throw new Error(TOO_MANY);
    const nodes = await Promise.all(
      fields.map(({ value }) => command(tab, frame, 'DOM.describeNode', { objectId: value.objectId })));
    return new Set(nodes.map(({ node }) => node.backendNodeId));
  } finally {
    command(tab, frame, 'Runtime.releaseObjectGroup', { objectGroup }).catch(() => {});
  }
}

/** Size of the view and pixels for one of the page. Not from the page, which can change them. */
async function measure(tab, main) {
  const { executionContextId } = await command(tab, main, 'Page.createIsolatedWorld', { frameId: main.frame, worldName: WORLD });
  const params = { expression: '[innerWidth, innerHeight, devicePixelRatio]', contextId: executionContextId, returnByValue: true };
  const [width, height, ratio] = (await command(tab, main, 'Runtime.evaluate', params)).result.value;
  return { size: [width, height], ratio };
}

/** Asks every session and every frame only once. */
const once = get => {
  const known = new Map();
  return key => {
    if (!known.has(key)) known.set(key, get(key));
    return known.get(key);
  };
};

/** Where the content of every frame is in the page's view, and what can be seen of it. */
function placing(tab, all, view) {
  const [main] = all;
  const place = once(async frame => {
    if (frame === main) return { x: 0, y: 0, scale: [1, 1], seen: [0, 0, ...(await view).size] };
    const parent = all.find(f => f.frame === frame.parent);
    if (!parent) throw new Error('The frame has no known place.');
    // Measured from the frame its session begins with.
    const [around, base] = await Promise.all([place(parent), place(all.find(f => f.session === parent.session))]);
    const { backendNodeId } = await command(tab, parent, 'DOM.getFrameOwner', { frameId: frame.frame });
    const { model } = await command(tab, parent, 'DOM.getBoxModel', { backendNodeId });
    const span = (quad, from) => {
      const all = quad.filter((_, i) => i % 2 === from);
      return [Math.min(...all), Math.max(...all) - Math.min(...all)];
    };
    const [[x, width], [y, height]] = [span(model.content, 0), span(model.content, 1)];
    const [across, down] = base.scale;
    const [left, top] = [base.x + x * across, base.y + y * down];
    const [l, t, w, h] = around.seen;
    const seen = [Math.max(left, l), Math.max(top, t)];
    return {
      x: left, y: top,
      // The page may show the frame larger or smaller than it is.
      scale: [
        (across * span(model.border, 0)[1]) / (model.width || 1), (down * span(model.border, 1)[1]) / (model.height || 1),
      ],
      seen: [...seen, Math.min(left + width * across, l + w) - seen[0], Math.min(top + height * down, t + h) - seen[1]],
    };
  });
  return place;
}

/**
 * The page as the application knows it, see page.rs. Only frames of `sites` are
 * read. The others are named, and so is one that does not answer in time.
 */
export async function read({ tab, sites, stop }) {
  if (!Array.isArray(sites)) throw new Error('The sites are missing.');
  const allowed = new Set(sites.map(siteOf));
  allowed.delete(null);
  const isAllowed = frame => !!frame.origin && allowed.has(siteOfFrame(frame));

  const [silent, late] = [wait(ALIVE), wait(PAGE)];
  const all = await Promise.race([frames(tab), silent]);
  const { title = '', url = '' } = await chrome.tabs.get(tab);
  check(stop);
  const [main, ...others] = all ?? [];
  const notRead = {
    title: title.slice(0, LONGEST_NAME), url: url.slice(0, LONGEST_ADDRESS), size: [0, 0], controls: [], texts: [],
    areas: [], frames: [{ site: (main ? siteOfFrame(main) : siteOf(url)) ?? 'unknown', read: false }], left_out: 0,
  };
  if (!main || !isAllowed(main)) return notRead;

  const view = measure(tab, main);
  const place = placing(tab, all, view);
  const snapshot = once(session =>
    command(tab, { session }, 'DOMSnapshot.captureSnapshot', { computedStyles: [MASK] }));
  const readFrame = async frame => {
    const [{ ratio }, { nodes }, shot, at] = await Promise.all([
      view,
      command(tab, frame, 'Accessibility.getFullAXTree', { frameId: frame.frame }),
      snapshot(frame.session),
      // One that is not shown has no place.
      place(frame).catch(() => null),
    ]);
    // After the rest, so that a field that was shown in between is marked.
    const boxes = boxesOf(shot, frame.frame, at, ratio, await marksOf(tab, frame));
    return { frame, nodes, boxes, seen: at?.seen };
  };
  const reading = new Map([main, ...others.filter(isAllowed)].map(frame => [frame, readFrame(frame)]));
  for (const work of reading.values()) work.catch(() => {});

  const isAlive = await Promise.race([view, silent]);
  const page = isAlive && (await Promise.race([reading.get(main), late]));
  if (!page) return notRead;
  const soon = wait(FRAMES);
  const rest = await Promise.all(others.map(frame => Promise.race([reading.get(frame)?.catch(() => null), soon])));

  // Another page may have come into a frame meanwhile, from another site too.
  const after = await Promise.race([frames(tab), wait(FRAMES)]);
  check(stop);
  if (!after) return notRead;
  const isSame = ({ frame, loader, origin }) =>
    after.some(now => now.frame === frame && now.loader === loader && now.origin === origin);
  if (!isSame(main)) throw new Error('The page changed while it was read. Look again.');
  const parts = [page, ...rest.filter(part => part && isSame(part.frame))];

  const by = key => new Map(parts.map(part => [part.frame.frame, part[key]]));
  const [ax, boxes] = [by('nodes'), by('boxes')];
  const hide = hiding(ax, boxes);
  return {
    ...notRead,
    title: hide(title).slice(0, LONGEST_NAME),
    url: hide(url).slice(0, LONGEST_ADDRESS),
    size: (await view).size,
    ...compact(ax, boxes, by('seen'), LIMITS),
    frames: others.map(frame => ({
      site: siteOfFrame(frame) ?? 'unknown', read: parts.some(part => part.frame === frame),
    })),
  };
}
