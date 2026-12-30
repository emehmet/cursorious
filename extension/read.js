// A page and its frames as a short list: what can be used, what is written
// there and how it is divided. The full tree of a long page has many megabytes.
import { WORLD } from './gate.js';
import { SECRETS } from './guard.js';
import { canBeSeen, inPage } from './inspect.js';
import { check, cut } from './link.js';
import { command, contextOf, frames, memory, stuck } from './tabs.js';

/** Longest wait for a sign of life, for the page, and after that for its frames. */
const ALIVE = 1500;
/** Measured: 80,000 nodes take Chrome 3.8 seconds, a very long article a good second. */
const PAGE = 6000;
const FRAMES = 700;
const LIMITS = { controls: 600, texts: 2000, characters: 30_000, areas: 40 };
/** Of the row a control stands in: what is shown of one, of all, and how much is looked through for that. */
const LONGEST_ROW = 60;
const ROWS_SHOWN = 10_000;
const ROWS_READ = 100_000;
const MOST_IN_ROW = 200;
const MOST_COMMON = 2000;
/** The application shows less of a name and of a text, and cuts them itself. */
export const LONGEST_NAME = 300;
const SHOWN_NAME = 160;
const LONGEST_TEXT = 4100;
const LONGEST_ADDRESS = 8000;
/** More secret fields than this in one frame, and nothing is read. */
const MOST_SECRETS = 500;
const TOO_MANY = 'Too many secret fields.';
const PAGE_CHANGED = 'The page changed while it was read. Look again.';
/**
 * Nothing else runs while secrets are taken out of all texts, not even a stop.
 * So there is a limit for what the secrets hold together and for what is looked
 * through, and above it nothing is read. The time depends on these two only.
 * Measured just below both: 0.3 seconds at worst, also for what cannot be decoded.
 */
const MOST_CHARACTERS = 50_000;
const MOST_WORK = 2_000_000;
/** So much more of a text is looked through than can be shown. */
const SPARE = 1000;
/** A shorter secret is part of too many words. */
const SHORTEST_SECRET = 4;
const MASK = '-webkit-text-security';
/** What the snapshot tells of every element that is drawn, in this order. */
const STYLES = [MASK, 'position', 'overflow-x', 'overflow-y', 'direction', 'writing-mode', 'content-visibility'];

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

/** What a list repeats. By its text one of several equal buttons is told from the others. */
const LISTS = new Set([...AREAS, 'LayoutTable', 'feed']);
const ROWS = new Set(['row', 'LayoutTableRow', 'listitem', 'article']);

const property = (node, name) => node.properties?.find(p => p.name === name)?.value?.value;
const text = value => (value === undefined || value === null ? '' : String(value));

export function roleOf(node) {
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

const isTyped = (tag, type) =>
  /^textarea$/i.test(tag) ||
  (/^input$/i.test(tag) && !/^(checkbox|radio|button|submit|reset|image|file|range|color|hidden)$/i.test(type));

/** The guard knows these as well, but it runs in the page and can be hindered. */
const SECRET_KIND = /(^|\s)(current-password|new-password|one-time-code|cc-\S+)(\s|$)/i;

/**
 * What the snapshot knows of the nodes of one frame, by `backendNodeId`: the
 * place in the page's view, and whether it is secret and with which contents.
 * Measured: places and scrolling are in pixels of the screen, from the top of
 * the document, and `ratio` of them make one of the page. `marked` is null when
 * the guard cannot tell, and then every field with text counts as secret.
 */
export function boxesOf({ documents, strings }, frame, place, ratio, marked) {
  const boxes = new Map();
  const mine = documents.find(d => strings[d.frameId] === frame);
  if (!mine) throw new Error('The frame is not in the snapshot.');
  const { nodes, layout } = mine;
  const isAway = reaching(mine, strings, ratio);
  const all = nodes.backendNodeId.map((id, i) => {
    const attributes = {};
    const list = nodes.attributes[i] ?? [];
    for (let at = 0; at < list.length; at += 2) attributes[strings[list[at]].toLowerCase()] = strings[list[at + 1]];
    const isBusy = /^\s*true\s*$/i.test(attributes['aria-busy']);
    const box = {
      rect: [0, 0, 0, 0],
      secret: (marked ? marked.has(id) : isTyped(strings[nodes.nodeName[i]], attributes.type)) || /^\s*password\s*$/i.test(attributes.type) || SECRET_KIND.test(attributes.autocomplete),
      contents: [attributes.value, strings[nodes.nodeValue[i]]],
      ...(isBusy && { isBusy }),
      isAway: () => isAway(i),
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

/**
 * Tells of a node, by its place in the snapshot, whether nothing could bring it into view:
 * it has no size, it is in a part that is folded up, or it lies before the left or the top
 * edge of the document, where nothing scrolls to. A menu that is closed is often kept so.
 * In doubt it says no, as with a label, which can be pressed instead.
 */
function reaching({ nodes, layout }, strings, ratio) {
  const drawn = new Map(layout.nodeIndex.map((i, at) => [i, at]));
  const styleOf = (i, which) => strings[layout.styles[drawn.get(i)]?.[which]] ?? '';
  const tagOf = i => strings[nodes.nodeName[i]]?.toUpperCase();
  const attribute = (i, name) => {
    const list = nodes.attributes[i] ?? [];
    for (let at = 0; at < list.length; at += 2) if (strings[list[at]].toLowerCase() === name) return strings[list[at + 1]];
    return null;
  };
  const labelled = new Set();
  // An axis that is `visible` beside one that is not has `clip` there, which cuts only one way.
  const cutsOff = i => ![2, 3].some(which => /^(visible)?$/.test(styleOf(i, which)));
  let isFromRight = false;
  /** Whether the body scrolls by itself and not with the window. */
  let isBodyOwn = false;
  nodes.nodeName.forEach((_, i) => {
    const tag = tagOf(i);
    if (tag === 'LABEL') labelled.add(attribute(i, 'for'));
    if (tag !== 'HTML' && tag !== 'BODY') return;
    isFromRight ||= styleOf(i, 4) === 'rtl' || /-rl$/.test(styleOf(i, 5));
    if (tag === 'HTML') isBodyOwn = cutsOff(i);
  });
  labelled.delete(null);
  const parents = nodes.parentIndex ?? [];
  /** As much as a press needs, see `pointsOf` in aim.js. */
  const isLarge = ([, , width, height]) => width > ratio && height > ratio;
  return start => {
    if (labelled.has(attribute(start, 'id'))) return false;
    let box = layout.bounds[drawn.get(start)] ?? [0, 0, 0, 0];
    let isGone = !isLarge(box);
    // Chrome gives what it has not drawn yet no size, and draws it once it comes near.
    const isLate = isGone;
    let position = styleOf(start, 1);
    for (let i = parents[start]; i >= 0; i = parents[i]) {
      const tag = tagOf(i);
      if (tag === 'LABEL' || tag === 'SVG' || (isLate && styleOf(i, 6) === 'auto')) return false;
      // What they cut off is cut off by the window.
      if (isGone || !drawn.has(i) || tag === 'HTML' || (tag === 'BODY' && !isBodyOwn)) continue;
      // Such an element is placed, and cut off, by one further out.
      const own = styleOf(i, 1);
      if (position === 'fixed' || (position === 'absolute' && own === 'static')) continue;
      position = own;
      if (!cutsOff(i)) continue;
      // Scrolling can bring it to any place in there, but not out of it.
      box = layout.bounds[drawn.get(i)];
      isGone = !isLarge(box);
    }
    const [x, y, width, height] = box;
    return isGone || y + height <= ratio || (!isFromRight && x + width <= ratio);
  };
}

/** What the secret fields of one frame contain. */
function secretsOf(nodes, boxes) {
  const secrets = new Set();
  const add = content => secrets.add(text(content).toWellFormed());
  for (const { secret, contents } of boxes.values()) if (secret) contents.forEach(add);
  // It may have been typed since the snapshot.
  for (const node of nodes) if (boxes.get(node.backendDOMNodeId)?.secret) add(node.value?.value);
  return secrets;
}
const allSecrets = (ax, boxes) =>
  [...ax].reduce((all, [frame, nodes]) => all.union(secretsOf(nodes, boxes.get(frame))), new Set());

const isLong = string => [...string].length >= SHORTEST_SECRET;
/** How a secret may be written elsewhere, apart from the encodings of an address. */
function formsOf(secret) {
  const forms = [];
  for (const part of new Set([secret, secret.replaceAll('\n', '\r\n'), ...secret.split('\n')])) {
    const inner = part.trim();
    if (inner && isLong(part)) forms.push(part);
    // The page shows several spaces as one.
    if (isLong(inner)) forms.push(inner.replace(/\s+/g, ' '));
  }
  return forms;
}

/**
 * Finds all of many words in one pass (Aho and Corasick), so that neither their
 * number nor their length nor what they have in common makes it slower.
 */
function finder(words) {
  // Every node stands for the beginning of a word, by its length in `depth`.
  const [depth, longest, back] = [[0], [0], [0]];
  const next = new Map();
  const key = (node, unit) => node * 65536 + unit;
  const levels = [];
  for (const word of words) {
    let node = 0;
    for (let i = 0; i < word.length; i++) {
      const unit = word.charCodeAt(i);
      let to = next.get(key(node, unit));
      if (to === undefined) {
        to = depth.push(i + 1) - 1;
        longest.push(0);
        back.push(0);
        next.set(key(node, unit), to);
        (levels[i] ??= []).push([node, unit, to]);
      }
      node = to;
    }
    longest[node] = word.length;
  }
  const step = (from, unit) => {
    for (let node = from; ; node = back[node]) {
      const to = next.get(key(node, unit));
      if (to !== undefined) return to;
      if (!node) return 0;
    }
  };
  // `back` leads to the longest other beginning a node ends with.
  for (const [node, unit, to] of levels.slice(1).flat()) {
    back[to] = step(back[node], unit);
    longest[to] ||= longest[back[to]];
  }
  /** Calls `found` with every place that is part of a word. `isCut`: one may go on behind the end. */
  return (string, isCut, found) => {
    const starts = new Array(string.length);
    let node = 0;
    for (let i = 0; i < string.length; i++) {
      node = step(node, string.charCodeAt(i));
      starts[i] = i + 1 - longest[node];
    }
    if (isCut && string.length) starts[string.length - 1] = string.length - Math.max(depth[node], longest[node]);
    // From the end, so that every place is looked at once, however long the words are.
    let from = Infinity;
    for (let i = string.length - 1; i >= 0; i--) {
      from = Math.min(from, starts[i]);
      if (from <= i) found(i);
    }
  };
}

/**
 * One character of an address, however it is written, or any single one. Only
 * what is valid UTF-8, as an error for each that is not takes very long.
 */
const WRITTEN = new RegExp([
  '%[0-7]H', '%(?:c[2-9a-f]|dH)T', '%e0%[ab]HT', '%e[1-9a-cef]TT', '%ed%[89]HT',
  '%f0%[9ab]HTT', '%f[1-3]TTT', '%f4%8HTT', '[^]',
].join('|').replaceAll('T', '%[89ab]H').replaceAll('H', '[\\da-f]'), 'gi');
const LONGEST_WRITTEN = 12;
const decode = written => (written.length > 1 ? decodeURIComponent(written) : written);
/** The first characters of an address, and where each of them is written. `plus` is what a plus stands for. */
function readAddress(string, length, plus) {
  const [begins, ends] = [[], []];
  let plain = '';
  let at = 0;
  for (const part of string.slice(0, length + LONGEST_WRITTEN).match(WRITTEN) ?? []) {
    if (at >= length) break;
    const one = part === '+' ? plus : decode(part);
    for (let unit = 0; unit < one.length; unit++) {
      begins.push(at);
      ends.push(at + part.length);
    }
    plain += one;
    at += part.length;
  }
  return { plain, begins, ends };
}

/**
 * Gives `hide(string, longest)`, which takes the secrets out and then cuts. All
 * places are found in the text as it is before any is replaced, or the rest of a
 * secret that contains another one would stay.
 */
function hidingAll(secrets) {
  let sum = 0;
  for (const secret of secrets) sum += secret.length;
  if (sum > MOST_CHARACTERS) throw new Error(TOO_MANY);
  const words = [...secrets].flatMap(formsOf);
  if (!words.length) return cut;
  const find = finder(words);
  let work = 0;
  return (string, longest) => {
    // What is hidden makes room for what follows, but not without end.
    const length = Math.min(string.length, longest + SPARE);
    const isCut = length < string.length;
    const isHidden = new Uint8Array(length + LONGEST_WRITTEN);
    const seen = string.slice(0, length);
    const spend = () => {
      work += length;
      if (work > MOST_WORK) throw new Error(TOO_MANY);
    };
    spend();
    find(seen, isCut, i => (isHidden[i] = 1));
    // Without a plus both ways are the same.
    for (const plus of seen.includes('+') ? [' ', '+'] : seen.includes('%') ? ['+'] : []) {
      spend();
      const { plain, begins, ends } = readAddress(string, length, plus);
      find(plain, isCut, i => isHidden.fill(1, begins[i], ends[i]));
    }
    let left = '';
    for (let from = 0, to; from < length; from = to) {
      for (to = from; to < length && isHidden[to] === isHidden[from]; to++);
      left += isHidden[from] ? '[hidden]' : seen.slice(from, to);
    }
    return cut(left, longest);
  };
}

const isIn = ([x, y, width, height], [left, top, w, h]) =>
  width > 0 && height > 0 && x < left + w && y < top + h && x + width > left && y + height > top;

/**
 * Adds to every control the text of the row it stands in, and `several` where others have
 * the same name, as then it is told by its row. What a button says only counts in a row
 * without any other text, and what a control says in most rows of its list never does. Such
 * names stay in `common`, or a row would be called otherwise once it is the last one. A
 * row without any text says nothing, and then the one around it counts.
 */
function tellRows(controls, rows, hide, common) {
  const keyOf = item => item.name.toLowerCase() || `[${item.role}]`;
  /** How many controls have a name, and for every list its rows and those with this name. */
  const [counts, lists] = [new Map(), new Map()];
  const inList = (list, key) => `${list} ${key}`;
  for (const item of controls) {
    const [key, row] = [keyOf(item), rows.get(item.ref)];
    counts.set(key, (counts.get(key) ?? 0) + 1);
    if (!row) continue;
    if (!lists.has(row.list)) lists.set(row.list, { all: new Set(), by: new Map() });
    const list = lists.get(row.list);
    list.all.add(row);
    list.by.set(key, (list.by.get(key) ?? new Set()).add(row));
  }
  for (const [list, { all, by }] of lists) {
    for (const [key, { size }] of by) if (size > 1 && size * 2 > all.size && common.size < MOST_COMMON) common.add(inList(list, key));
  }
  const wordsOf = (row, item, isButton) => {
    let words = '';
    const said = new Set();
    for (const { name, inside } of row.texts) {
      if (words.length > LONGEST_ROW + SPARE) break;
      if ((inside?.role === 'Button') !== isButton || inside?.ref === item.ref || said.has(name)) continue;
      if (inside && common.has(inList(row.list, keyOf(inside)))) continue;
      said.add(name);
      words += `${words && ' '}${name}`;
    }
    return words;
  };
  const isOne = item => counts.get(keyOf(item)) === 1;
  let [shown, read] = [0, 0];
  for (const item of [...controls.filter(one => !isOne(one)), ...controls.filter(isOne)]) {
    let words = '';
    for (let row = rows.get(item.ref); row && !words; row = row.around) words = wordsOf(row, item, false) || wordsOf(row, item, true);
    read += Math.min(words.length, LONGEST_ROW + SPARE);
    if (read > ROWS_READ) return;
    if (!words) continue;
    item.row = hide(words, LONGEST_ROW);
    if (isOne(item) || shown > ROWS_SHOWN) continue;
    item.several = true;
    shown += item.row.length;
  }
}

/**
 * `ax` has the nodes of the accessibility tree, `boxes` the answers of
 * `boxesOf` and `view` what can be seen in the page's view, each by frame.
 * What is in view comes first. `common`: see `tellRows`.
 */
export function compact(ax, boxes, view, limits, hide = hidingAll(allSecrets(ax, boxes)), common = new Set()) {
  const found = { controls: [], texts: [], areas: [] };
  /** The row around every control, by its `ref`. */
  const rows = new Map();
  for (const [frame, nodes] of ax) {
    const known = boxes.get(frame);
    const seen = view.get(frame);
    const byId = new Map(nodes.map(node => [node.nodeId, node]));
    // Not recursive, as a page may be nested deeply. `inside` is the control around, `row` the row.
    const rest = nodes.filter(node => !byId.has(node.parentId)).map(node => ({ node, inside: null, row: null, list: null })).reverse();
    while (rest.length) {
      const { node, inside, row, list } = rest.pop();
      byId.delete(node.nodeId);
      // Unknown is what Chrome draws itself, such as the inside of a field, what
      // has come since the snapshot and what belongs to another frame.
      const box = known.get(node.backendDOMNodeId);
      const role = roleOf(node);
      const name = text(node.name?.value).trim();
      let around = inside;
      const within = !node.ignored && ROWS.has(node.role?.value) ? { texts: [], around: row, list } : row;
      const listed = !node.ignored && LISTS.has(node.role?.value) ? `${frame}:${node.backendDOMNodeId}` : list;
      if (box && !node.ignored) {
        const item = {
          ref: `${frame}:${node.backendDOMNodeId}`, role: role ?? node.role?.value ?? '', name, value: null,
          rect: box.rect, enabled: property(node, 'disabled') !== true, secret: box.secret,
        };
        // A field is filled in wherever it is.
        if (role && role !== 'Image' && !HAS_VALUE.has(role) && box.isAway()) item.away = true;
        const isSeen = !item.away && !!seen && isIn(box.rect, seen);
        const add = list => {
          // Its number in the document, as what is in view is taken first.
          item.place = list.length;
          list.push({ item, isSeen });
        };
        if (role) {
          if (!box.secret) item.value = valueOf(node, role);
          if (role !== 'Image' || name) add(found.controls);
          rows.set(item.ref, row);
          around = item;
        } else if (!box.secret && name) {
          if (item.role === 'StaticText') {
            // What a field holds changes, and is not what the row is about.
            if (row && row.texts.length < MOST_IN_ROW && !HAS_VALUE.has(inside?.role)) row.texts.push({ name, inside });
            const said = [inside?.name, inside?.value].map(one => one?.slice(0, SHOWN_NAME));
            if (!said.some(one => one?.includes(name))) add(found.texts);
          } else if (AREAS.has(item.role)) add(found.areas);
        }
      }
      // What is in a secret field is its value. The choices of a closed list are not on the page.
      if (box?.secret || node.role?.value === 'MenuListPopup') continue;
      for (const id of (node.childIds ?? []).toReversed()) {
        const child = byId.get(id);
        if (child) rest.push({ node: child, inside: around, row: within, list: listed });
      }
    }
  }

  let leftOut = 0;
  const take = (list, most, characters = Infinity) => {
    const taken = [];
    let room = characters;
    for (const { item } of [...list.filter(one => one.isSeen), ...list.filter(one => !one.isSeen)]) {
      if (taken.length >= most) break;
      const name = hide(item.name, item.role === 'StaticText' ? LONGEST_TEXT : LONGEST_NAME);
      room -= name.length;
      if (room < 0) break;
      taken.push({ ...item, name, value: item.value === null ? null : hide(item.value, LONGEST_NAME) });
    }
    leftOut += list.length - taken.length;
    return taken;
  };
  const controls = take(found.controls, limits.controls);
  // Then which are kept changes with scrolling, and so does the number of each.
  const isCut = leftOut > 0;
  tellRows(controls, rows, hide, common);
  const texts = take(found.texts, limits.texts, limits.characters);
  const areas = take(found.areas, limits.areas);
  return { controls, texts, areas, left_out: leftOut, ...(isCut && { controls_cut: true }) };
}

// --- Asking Chrome for it

/** Scheme, host and port, or null for what is no site. */
export function siteOf(address) {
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
export const siteOfFrame = ({ origin, url }) => siteOf(origin) ?? siteOf(url);

/** Frames share a session, and releasing a group must not take another frame's objects. */
let groups = 0;
/** Fields the guard has seen as secret, whatever they are now. Null if it cannot tell. */
async function marksOf(tab, frame) {
  const uniqueContextId = contextOf(tab, frame);
  if (!uniqueContextId) return null;
  const objectGroup = `${WORLD} ${++groups}`;
  const params = { expression: SECRETS, uniqueContextId, objectGroup };
  const { result, exceptionDetails } = await command(tab, frame, 'Runtime.evaluate', params);
  if (exceptionDetails || !result) throw new Error('The guard does not answer.');
  if (!result.objectId) return null;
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
export async function measure(tab, main) {
  const { executionContextId } = await command(tab, main, 'Page.createIsolatedWorld', { frameId: main.frame, worldName: WORLD });
  const params = { expression: '[innerWidth, innerHeight, devicePixelRatio]', contextId: executionContextId, returnByValue: true };
  const [width, height, ratio] = (await command(tab, main, 'Runtime.evaluate', params)).result.value;
  return { size: [width, height], ratio };
}

const withoutQuery = url => url.split(/[?#]/)[0];
/** An endless one loses its end as a whole. Cut inside, a part of a secret could stay. */
const addressOf = url =>
  cut([url, withoutQuery(url), siteOf(url) ?? ''].find(one => one.length <= LONGEST_ADDRESS) ?? '', LONGEST_ADDRESS);

/** Asks every session and every frame only once. */
const once = get => {
  const known = new Map();
  return key => {
    if (!known.has(key)) known.set(key, get(key));
    return known.get(key);
  };
};

/** Where the content of every frame is in the page's view, and what can be seen of it. */
export function placing(tab, all, view) {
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
 * Whether a part that is in view says itself that it is still being loaded. Measured: the
 * accessibility tree of Chrome does not tell it.
 */
const isBusy = ({ nodes, boxes, seen }) => !!seen && nodes.some(node => {
  const box = boxes.get(node.backendDOMNodeId);
  return !node.ignored && !!box?.isBusy && isIn(box.rect, seen);
});

/** Whether a frame is one of these sites. */
function allowing(sites) {
  const allowed = new Set(sites.map(siteOf));
  allowed.delete(null);
  return frame => !!frame.origin && allowed.has(siteOfFrame(frame));
}

/** Gives what asks for all of one frame. */
function reading(tab, all, view) {
  const place = placing(tab, all, view);
  const snapshot = once(session =>
    command(tab, { session }, 'DOMSnapshot.captureSnapshot', { computedStyles: STYLES }));
  return async frame => {
    const [{ ratio }, { nodes }, shot, at] = await Promise.all([
      view,
      command(tab, frame, 'Accessibility.getFullAXTree', { frameId: frame.frame }),
      snapshot(frame.session),
      // One that is not shown has no place.
      place(frame).catch(() => null),
    ]);
    // After the rest, so that a field that was shown in between is marked.
    const boxes = boxesOf(shot, frame.frame, at, ratio, await marksOf(tab, frame));
    return { frame, nodes, boxes, seen: at?.seen, secrets: secretsOf(nodes, boxes) };
  };
}
const secretsIn = parts => parts.reduce((all, part) => all.union(part.secrets), new Set());
/**
 * Keeps those of the document `page` for the time when it cannot answer. Frames that
 * were not looked at this time keep theirs. Null for one that did not answer, which
 * counts only as long as it is among `all`.
 */
function remember(tab, page, all, found) {
  const known = memory(tab);
  if (known.page !== page) Object.assign(known, { page, frames: new Map(), common: new Set() });
  for (const [frame, secrets] of found) known.frames.set(frame, secrets ?? null);
  for (const [frame, secrets] of known.frames) if (!secrets && !all.some(one => one.frame === frame)) known.frames.delete(frame);
}
/** Null if it is another document, or one of the frames has not answered. */
function remembered(tab, page) {
  const known = memory(tab);
  const all = [...known.frames.values()];
  return known.page !== page || all.includes(null) ? null : all.reduce((some, one) => some.union(one), new Set());
}

/**
 * What `read` would hide in these frames, for a text that is told without it. The page
 * itself and what was read before count too, whoever asks. Gives `hide(text, longest)`,
 * these frames and the document, or null if it cannot be found out in `ms`.
 */
export async function hiding(tab, sites, ms) {
  const work = async () => {
    const all = await frames(tab);
    const [{ frame: main, loader: page }] = all;
    const isAllowed = allowing(sites);
    const known = memory(tab);
    const isWanted = one => isAllowed(one) || one.frame === main || (known.page === page && known.frames.has(one.frame));
    const parts = await Promise.all(all.filter(isWanted).map(reading(tab, all, measure(tab, all[0]))));
    // These may already be of the next page.
    if ((await frames(tab))[0].loader !== page) return null;
    remember(tab, page, all, parts.map(part => [part.frame.frame, part.secrets]));
    const secrets = secretsIn(parts);
    return { parts, hide: hidingAll(secrets), page, secrets };
  };
  return Promise.race([work().catch(() => null), wait(ms).then(() => null)]);
}
/**
 * Looks for what has become secret since the last look, before an input that may make
 * the page say it. If that fails, nobody knows any more.
 */
export async function lookForSecrets(tab, sites) {
  if (await hiding(tab, sites, ALIVE)) return;
  const { frames: known } = memory(tab);
  for (const frame of known.keys()) known.set(frame, null);
}
/**
 * What a field holds, told as `read` would do it. Null if it is secret, if its
 * name repeats a secret, as both are told together, and if that cannot be found
 * out in time. `node` is its number in this frame.
 */
export async function telling(tab, sites, { frame, node, name, value }) {
  const { parts, hide } = (await hiding(tab, sites, ALIVE)) ?? {};
  const mine = parts?.find(part => part.frame.frame === frame.frame && part.frame.loader === frame.loader);
  if (mine?.boxes.get(node)?.secret !== false) return null;
  try {
    return hide(name, name.length) === name ? hide(value, LONGEST_NAME) : null;
  } catch {
    // Too much to look through.
    return null;
  }
}

/** Chrome writes these in the name of a download as `_`. */
const UNFIT = /["*/:<>?\\|\p{Cc}\p{Cf}]/gu;
/**
 * What a page has said, see wants.js, as `read` would tell it. A page that shows its
 * next dialog or is about to leave cannot be asked. Only then what was found secret in
 * it before counts. Null in doubt, and if `page` is gone, as the secrets of the next
 * one say nothing of it.
 */
export async function hide({ tab, sites, page, texts }) {
  const ask = hiding(tab, sites, ALIVE).then(known => (known?.page === page ? known.secrets : null));
  const orKnown = stuck(tab, ALIVE).then(isStuck => (isStuck ? remembered(tab, page) : null));
  const secrets = await Promise.race([ask, orKnown]);
  const hideAll = secrets && hidingAll(secrets.union(new Set([...secrets].map(one => one.replace(UNFIT, '_')))));
  return texts.map(text => {
    try {
      return hideAll ? hideAll(text, LONGEST_TEXT) : null;
    } catch {
      // Too much to look through.
      return null;
    }
  });
}

/**
 * The page as the application knows it, see page.rs. Only frames of `sites` are
 * read. The others are named, and so is one that does not answer in time.
 */
export async function read({ tab, sites, stop }) {
  if (!Array.isArray(sites)) throw new Error('The sites are missing.');
  const isAllowed = allowing(sites);

  const [silent, late] = [wait(ALIVE), wait(PAGE)];
  const all = await Promise.race([frames(tab), silent]);
  const { title = '', url = '', status } = await chrome.tabs.get(tab);
  check(stop);
  const [main, ...others] = all ?? [];
  const notRead = {
    title: cut(title, LONGEST_NAME), url: addressOf(url), size: [0, 0], controls: [], texts: [],
    areas: [], busy: false, frames: [{ site: (main ? siteOfFrame(main) : siteOf(url)) ?? 'unknown', read: false }], left_out: 0,
    loading: status === 'loading',
  };
  // What is secret there is not known, and the title may repeat it or be the address.
  const noAnswer = { ...notRead, title: siteOf(url) ?? '', url: addressOf(withoutQuery(url)) };
  if (!main) return noAnswer;
  if (!isAllowed(main)) return notRead;

  const view = measure(tab, main);
  const readFrame = reading(tab, all, view);
  const working = new Map([main, ...others.filter(isAllowed)].map(frame => [frame, readFrame(frame)]));
  for (const work of working.values()) work.catch(() => {});

  // Chrome only says that it cannot find something.
  const orChanged = async error => {
    const now = await Promise.race([frames(tab).catch(() => null), wait(FRAMES)]);
    check(stop);
    throw now?.[0]?.frame === main.frame && now[0].loader === main.loader ? error : new Error(PAGE_CHANGED);
  };
  const isAlive = await Promise.race([view, silent]).catch(orChanged);
  const page = isAlive && (await Promise.race([working.get(main), late]).catch(orChanged));
  if (!page) return noAnswer;
  const soon = wait(FRAMES);
  // Without what is secret in a frame it could stay readable elsewhere.
  const orNull = error => {
    if (error.message === TOO_MANY) throw error;
    return null;
  };
  const rest = await Promise.all(others.map(frame => Promise.race([working.get(frame)?.catch(orNull), soon])));

  // Another page may have come into a frame meanwhile, from another site too.
  const after = await Promise.race([frames(tab), wait(FRAMES)]);
  check(stop);
  if (!after) return noAnswer;
  const isSame = ({ frame, loader, origin }) =>
    after.some(now => now.frame === frame && now.loader === loader && now.origin === origin);
  if (!isSame(main)) throw new Error(PAGE_CHANGED);
  const known = [page, ...rest.filter(Boolean)];
  remember(tab, main.loader, all, [main, ...others].filter(frame => working.has(frame)).map(frame =>
    [frame.frame, known.find(part => part.frame === frame)?.secrets]));
  const hide = hidingAll(secretsIn(known));
  const parts = known.filter(part => isSame(part.frame));

  // The numbers of nodes begin anew in every document.
  const by = key => new Map(parts.map(part => [`${part.frame.frame}:${part.frame.loader}`, part[key]]));
  return {
    ...notRead,
    title: hide(title, LONGEST_NAME),
    url: hide(addressOf(url), LONGEST_ADDRESS),
    size: (await view).size,
    ...compact(by('nodes'), by('boxes'), by('seen'), LIMITS, hide, memory(tab).common),
    busy: parts.some(isBusy),
    frames: others.map(frame => ({
      site: siteOfFrame(frame) ?? 'unknown', read: parts.some(part => part.frame === frame),
    })),
  };
}

// --- A picture of it

/** The application takes no longer line, see bridge.rs. This leaves room for what is around the picture. */
const LONGEST_PICTURE = 8 * 1024 * 1024 - 1024;
/** What Chrome says of the place of something that is not shown. */
const NOT_SHOWN = /Could not compute box model/;

/** Whether Chrome draws this element of a frame. One it says nothing of counts as drawn. */
async function isDrawn(tab, frame, backendNodeId) {
  const objectGroup = `${WORLD} ${++groups}`;
  try {
    // The page can change nothing of that world.
    const { executionContextId } = await command(tab, frame, 'Page.createIsolatedWorld', { frameId: frame.frame, worldName: WORLD });
    const { object } = await command(tab, frame, 'DOM.resolveNode', { backendNodeId, executionContextId, objectGroup });
    const params = { functionDeclaration: inPage(canBeSeen), objectId: object.objectId, returnByValue: true };
    return (await command(tab, frame, 'Runtime.callFunctionOn', params)).result.value !== false;
  } catch {
    return true;
  } finally {
    command(tab, frame, 'Runtime.releaseObjectGroup', { objectGroup }).catch(() => {});
  }
}

/**
 * Whether a secret field with something in it can be seen, or a secret elsewhere in what
 * is seen. Where the frame is may be unknown, and then all of it counts as seen.
 */
async function showsSecret(tab, { frame, nodes, boxes, seen }, hide) {
  const isSeen = ({ rect }) => !seen || isIn(rect, seen);
  const filled = new Set(nodes.filter(node => text(node.value?.value)).map(node => node.backendDOMNodeId));
  const isFilled = ([id, box]) => box.secret && isSeen(box) && (filled.has(id) || box.contents.some(text));
  // A closed box for signing in may be filled all the same.
  const areDrawn = await Promise.all([...boxes].filter(isFilled).map(([id]) => isDrawn(tab, frame, id)));
  if (areDrawn.includes(true)) return true;
  const of = part => new Map([[null, part]]);
  const { controls, texts, areas } = compact(of(nodes), of(boxes), of(seen), LIMITS, hide);
  return [...controls, ...texts, ...areas].some(item => isSeen(item) && /\[hidden\]/.test(`${item.name} ${item.value}`));
}

/** Fails if the view shows what `read` would not give. Otherwise it tells the documents in it. */
async function sight(tab, sites) {
  const all = await frames(tab);
  const isAllowed = allowing(sites);
  if (!isAllowed(all[0])) throw new Error('site');
  const view = measure(tab, all[0]);
  const place = placing(tab, all, view);
  // Frames that only count or pay often have a single pixel. One whose place cannot be
  // found out counts as shown.
  const hasPlace = frame => place(frame).then(({ seen: [, , w, h] }) => w > 1 && h > 1, error => !NOT_SHOWN.test(error.message));
  const hasOwner = async (frame, parent) => {
    const owner = await command(tab, parent, 'DOM.getFrameOwner', { frameId: frame.frame }).catch(() => null);
    return !owner || isDrawn(tab, parent, owner.backendNodeId);
  };
  // With one that is not drawn nothing in it is.
  const isShown = once(async frame => {
    const parent = all.find(one => one.frame === frame.parent);
    const said = await Promise.all([hasPlace(frame), !parent || hasOwner(frame, parent), !parent || isShown(parent)]);
    return !said.includes(false);
  });
  const areShown = await Promise.all(all.map(isShown));
  const shown = all.filter((_, i) => areShown[i]);
  if (!shown.every(isAllowed)) throw new Error('site');
  const parts = await Promise.all(shown.map(reading(tab, all, view)));
  // Also those of frames that are not shown, as far as the last look has found them.
  const hide = hidingAll(secretsIn(parts).union(remembered(tab, all[0].loader) ?? new Set()));
  const areSecret = await Promise.all(parts.map(part => showsSecret(tab, part, hide)));
  if (areSecret.includes(true)) throw new Error('secret');
  return shown.map(({ frame, loader }) => `${frame} ${loader}`).join();
}

/**
 * The part of the page that can be seen, as a PNG. Only the error tells why there is
 * none: `site` for a frame that is not allowed, `secret` for a filled secret field.
 */
export async function shot({ tab, sites, stop }) {
  if (!Array.isArray(sites)) throw new Error('The sites are missing.');
  const inTime = async work => {
    const late = wait(PAGE).then(() => {
      throw new Error('The page does not answer, so there is no picture.');
    });
    const result = await Promise.race([work, late]);
    check(stop);
    return result;
  };
  const before = await inTime(sight(tab, sites));
  const { data } = await inTime(command(tab, null, 'Page.captureScreenshot', { format: 'png' }));
  // Something may have come into view before it was taken.
  if ((await inTime(sight(tab, sites))) !== before) throw new Error(PAGE_CHANGED);
  if (data.length > LONGEST_PICTURE) throw new Error('The picture is too large.');
  return { png: data };
}
