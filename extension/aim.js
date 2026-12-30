// What a step would reach: the innermost frame, the element there and what a
// press or a key would do to it. `act.js` acts, after the application has decided.
import { EXPECT, WORLD } from './gate.js';
import { askGuard, find, inPage, inspect, isReachedBy, isShown, places, reveal, topOf, widest } from './inspect.js';
import { Told, check, cut } from './link.js';
import { LONGEST_NAME, measure, placing, roleOf, siteOf, siteOfFrame } from './read.js';
import { command, following, frames, scriptsOf, shut } from './tabs.js';

/** Longest wait for a picture, and for an element to stand still. */
const PICTURE = 500;
const STILL = 1500;
/** `judge` asks for anything longer, whatever it says. */
const LONGEST = 100_000;
const LONGEST_AROUND = 1_000_000;
const LONGEST_ROW = 200;

const wait = ms => new Promise(done => setTimeout(done, ms));

/** Not what was read, or not what was looked at before. */
export const CHANGED = 'changed';
const COVERED = 'Something else lies over it, or it belongs to a part of the page that is closed, so it cannot be pressed. Close what is in front or open that part first, then look again.';
const NO_PLACE = 'It has no place on the page now, so it cannot be pressed. It may belong to a part of the page that is closed, such as a menu: open that part first, then look again.';
const OUTSIDE = 'This point is outside of what the page shows. Points are measured from its top left corner, and "size" is its size.';
const MOVES = 'It does not stand still. Look again.';

const texts = new Map([[askGuard, String(askGuard)]]);
/** A function of inspect.js as Chrome takes it. */
function textOf(work) {
  if (!texts.has(work)) texts.set(work, inPage(work));
  return texts.get(work);
}

/** What is needed to look at a tab once. Ends with `free`. */
let groups = 0;
async function view(tab) {
  const all = await frames(tab);
  const objectGroup = `${WORLD} aim ${++groups}`;
  const used = new Set();
  const say = (frame, method, params) => {
    used.add(frame);
    return command(tab, frame, method, params);
  };
  const run = async (frame, method, params) => {
    const { result, exceptionDetails } = await say(frame, method, { objectGroup, ...params });
    if (exceptionDetails) throw new Error(exceptionDetails.exception?.description ?? exceptionDetails.text);
    return result;
  };
  const at = {
    all, say,
    place: placing(tab, all, measure(tab, all[0])),
    world: async frame => (await say(frame, 'Page.createIsolatedWorld', { frameId: frame.frame, worldName: WORLD })).executionContextId,
    evaluate: (frame, contextId, expression) => run(frame, 'Runtime.evaluate', { expression, contextId }),
    /** Runs a function of inspect.js. Gives its result, or with `byValue` what is in it. */
    call: async (frame, work, { objectId }, args = [], byValue = true) => {
      const result = await run(frame, 'Runtime.callFunctionOn', {
        functionDeclaration: textOf(work), objectId, returnByValue: byValue,
        arguments: args.map(one => (one?.objectId ? { objectId: one.objectId } : { value: one })),
      });
      return byValue ? result.value : result;
    },
    resolve: async (frame, backendNodeId, executionContextId) =>
      (await say(frame, 'DOM.resolveNode', { backendNodeId, executionContextId, objectGroup })).object,
    describe: async (frame, { objectId }, more) => (await say(frame, 'DOM.describeNode', { objectId, ...more })).node,
    /** Lets the input of `input` through to this node, see gate.js. */
    expect: async (frame, world, input, { objectId }, inside) => {
      input.from(frame.session, world);
      const args = [{ value: input.number }, inside?.objectId ? { objectId: inside.objectId } : { value: null }];
      return (await run(frame, 'Runtime.callFunctionOn', { functionDeclaration: EXPECT, objectId, arguments: args, returnByValue: true })).value;
    },
    named: async (frame, { objectId }) =>
      (await say(frame, 'Accessibility.getPartialAXTree', { objectId, fetchRelatives: false })).nodes[0],
    free: () => used.forEach(frame => command(tab, frame, 'Runtime.releaseObjectGroup', { objectGroup }).catch(() => {})),
  };
  return at;
}

const paint = 'new Promise(done => requestAnimationFrame(() => requestAnimationFrame(() => done(true))))';
/**
 * Measured: until a frame and all around it have been drawn where they are now,
 * Chrome leads a press to where it was, and says nothing.
 */
async function painted(at, frame) {
  const chain = [];
  for (let one = frame; one; one = at.all.find(f => f.frame === one.parent)) chain.push(one);
  await drawn(at, chain);
}
async function drawn(at, all) {
  const work = all.map(async one =>
    at.say(one, 'Runtime.evaluate', { expression: paint, contextId: await at.world(one), awaitPromise: true }));
  await Promise.race([Promise.allSettled(work), wait(PICTURE)]);
}
/** The same for everything in a tab. */
export async function redrawn(tab) {
  const at = await view(tab);
  await drawn(at, at.all);
}

/** From the page's view into that of a frame. */
const into = ({ x, y, scale }, [px, py]) => [(px - x) / scale[0], (py - y) / scale[1]];

/** The frame an element holds. The root of a document names its own. */
const frameIn = (at, around, { frameId }) =>
  (frameId && frameId !== around.frame && at.all.find(f => f.frame === frameId)) || null;

/** Down through all frames to the element at a point, or without one to what has the keyboard. */
async function innermost(at, point, from = at.all[0]) {
  for (let frame = from; ;) {
    const world = await at.world(frame);
    const [x, y] = point ? into(await at.place(frame), point) : [null, null];
    let root = await at.evaluate(frame, world, 'document');
    // `inside` is a closed shadow root of what is hit, when nothing in it is.
    let [hit, node, inside] = [null, null, null];
    while (root) {
      const found = await at.call(frame, find, root, [x, y], false);
      if (!found.objectId) break;
      [hit, node, inside] = [found, await at.describe(frame, found), null];
      const closed = node.shadowRoots?.find(one => one.shadowRootType === 'closed');
      root = inside = closed ? await at.resolve(frame, closed.backendNodeId, world) : null;
    }
    if (!hit) {
      hit = await at.call(frame, topOf, await at.evaluate(frame, world, 'document'), [], false);
      node = await at.describe(frame, hit);
    }
    const next = frameIn(at, frame, node);
    if (!next) return { frame, world, hit, node, inside, x, y, point };
    frame = next;
  }
}

/**
 * Whether a frame lies on top at a point and lets presses through to what is below.
 * `outer` is the frame itself or one around it, in a frame of the way to the press.
 */
async function isOnTop(at, outer, parent, point) {
  const base = at.all.find(f => f.session === parent.session);
  const { cssLayoutViewport: seen } = await at.say(base, 'Page.getLayoutMetrics');
  const [x, y] = into(await at.place(base), point);
  // Measured from the top of the document.
  const place = { x: Math.floor(x + seen.pageX), y: Math.floor(y + seen.pageY) };
  const [top, owner] = await Promise.all([
    at.say(parent, 'DOM.getNodeForLocation', { ...place, ignorePointerEventsNone: true }),
    at.say(parent, 'DOM.getFrameOwner', { frameId: outer.frame }),
  ]);
  for (let one = at.all.find(f => f.frame === top.frameId); one; one = at.all.find(f => f.frame === one.parent)) if (one === outer) return true;
  // Of one with a process of its own only the element that holds it is known here.
  return top.backendNodeId === owner.backendNodeId;
}

/**
 * The sites of all other frames that lie under a point, whatever the page has laid
 * over them or done to them. They are found by their places, as nothing in the
 * page can be asked: a closed shadow root hides a frame, and `pointer-events` too.
 * One on top gets nothing of the press, as the gate keeps it out of there.
 */
async function under(at, { frame, point }) {
  if (!point) return [];
  const parentOf = one => at.all.find(f => f.frame === one.parent);
  const chain = new Set();
  for (let one = frame; one; one = parentOf(one)) chain.add(one);
  const sites = await Promise.all(at.all.filter(one => !chain.has(one)).map(async one => {
    // One without a place is not drawn.
    const place = await at.place(one).catch(() => null);
    const [left, top, width, height] = place?.seen ?? [0, 0, 0, 0];
    const [x, y] = point;
    if (!(x >= left && y >= top && x < left + width && y < top + height)) return null;
    const parent = parentOf(one);
    const { backendNodeId } = await at.say(parent, 'DOM.getFrameOwner', { frameId: one.frame });
    const owner = await at.resolve(parent, backendNodeId, await at.world(parent));
    if (!(await at.call(parent, isShown, owner))) return null;
    let outer = one;
    while (!chain.has(parentOf(outer))) outer = parentOf(outer);
    if (await isOnTop(at, outer, parentOf(outer), point).catch(() => false)) return null;
    return siteOfFrame(one) ?? 'unknown';
  }));
  return [...new Set(sites.filter(Boolean))].sort();
}

/** The node that was read, if it still is what it was. */
async function known(at, { ref, role, name }) {
  const [id, loader, node] = String(ref).split(':');
  const frame = at.all.find(f => f.frame === id && f.loader === loader);
  if (!frame) throw new Error(CHANGED);
  const world = await at.world(frame);
  const object = await at.resolve(frame, Number(node), world);
  const now = await at.named(frame, object);
  // What was secret in the name is not known here.
  const isNamed = String(name).includes('[hidden]') || cut(String(now?.name?.value ?? '').trim(), LONGEST_NAME) === name;
  if (!now || !isNamed || (roleOf(now) ?? now.role?.value ?? '') !== role) throw new Error(CHANGED);
  return { frame, world, object };
}

/** Where a node can be pressed, as points of the page's view. */
async function pointsOf(at, { frame, object }) {
  const { x, y, scale, seen: [left, top, width, height] } = await at.place(frame);
  return (await at.call(frame, places, object)).flatMap(([px, py, w, h]) => {
    const [l, t] = [Math.max(x + px * scale[0], left), Math.max(y + py * scale[1], top)];
    const [r, b] = [Math.min(x + (px + w) * scale[0], left + width), Math.min(y + (py + h) * scale[1], top + height)];
    return r - l > 1 && b - t > 1 ? [[(l + r) / 2, (t + b) / 2]] : [];
  });
}

/**
 * What a query leads to: `ref` with `role` and `name` as they were read, a point
 * `x`, `y`, or `focus`. With `fill` it is the node itself, wherever it is.
 */
async function reach(at, query) {
  if (query.focus) return innermost(at, null);
  if (query.ref === undefined) {
    const [width, height] = (await at.place(at.all[0])).seen.slice(2);
    if (!(query.x >= 0 && query.y >= 0 && query.x < width && query.y < height)) throw new Told(OUTSIDE);
    return innermost(at, [query.x, query.y]);
  }
  const read = await known(at, query);
  if (query.fill) {
    const node = await at.describe(read.frame, read.object);
    return { ...read, hit: read.object, node, inside: null, x: null, y: null, point: null };
  }
  const points = await pointsOf(at, read);
  for (const point of points) {
    const found = await innermost(at, point);
    if (found.frame !== read.frame) continue;
    const closed = await closedAround(at, found);
    if (await at.call(read.frame, isReachedBy, read.object, [found.hit, ...closed])) return found;
  }
  throw new Told(points.length ? COVERED : NO_PLACE);
}

/** All sites that have to be allowed. Of those `under` it the first that is not. */
const sitesOf = (at, frame, covers, allowed) => ({
  page: siteOfFrame(at.all[0]) ?? 'unknown', site: siteOfFrame(frame) ?? 'unknown',
  under: covers.find(site => !allowed?.has(site)) ?? null,
});

/** The closed shadow roots around an element and beside it. Nothing in the page can find them. */
async function closedAround(at, { frame, world, hit }) {
  const element = await at.call(frame, widest, hit, [], false);
  if (!element.objectId) return [];
  const all = [];
  const look = ({ shadowRoots = [], children = [] }) => {
    all.push(...shadowRoots.filter(root => root.shadowRootType === 'closed'));
    [...shadowRoots, ...children].forEach(look);
  };
  look(await at.describe(frame, element, { depth: -1, pierce: true }));
  return Promise.all(all.map(root => at.resolve(frame, root.backendNodeId, world)));
}

/** Whole or not at all, as the rest could be what matters. */
const whole = text => (typeof text === 'string' && text.length <= LONGEST ? text.toWellFormed() : undefined);

/**
 * The element as `judge` knows it, see policy.rs. What cannot be found out is
 * left out, and then the most careful value counts. Names and state are asked for
 * in one go and last of all, so that the input can follow at once. `input` is one
 * of `shut`, and from then on only this node gets it.
 */
async function describe(tab, at, found, isKey, allowed, input) {
  const { frame, world, hit, node, inside, x, y, point } = found;
  const closed = await closedAround(at, found);
  const list = await at.call(frame, inspect, hit, [null, isKey, x, y, ...closed], false);
  const { result } = await at.say(frame, 'Runtime.getProperties', { objectId: list.objectId, ownProperties: true });
  const [target, main, own, item, ...around] = result.filter(p => /^\d+$/.test(p.name)).map(p => p.value);
  const nodes = await Promise.all([target, main, own, item].map(one => one.objectId && at.describe(frame, one)));
  const [targetId, mainId, ownId, itemId] = nodes.map(one => one?.backendNodeId ?? null);
  const covers = await under(at, found);
  const page = scriptsOf(tab, frame);
  const field = page && (await at.resolve(frame, ownId, page));

  const isStaying = input && input.stays();
  const isExpected = input && at.expect(frame, world, input, isKey ? own : target, inside);
  const guard = field && at.call(frame, askGuard, field);
  const names = [main, ...around].map(one => at.named(frame, one));
  // The last one, so nothing is older than this.
  const rest = at.call(frame, inspect, hit, [list, isKey, x, y, ...closed]);
  const [stays, isOpen, said, facts, mainNow, ...aroundNow] = await Promise.all([isStaying, isExpected, guard, rest, ...names]);
  if (!facts || (input && !(isOpen === true && stays))) throw new Error(CHANGED);
  // It comes from the world of the page, which can answer anything.
  const marks = Array.isArray(said) && said.length === 2 && said.every(one => typeof one === 'boolean') ? said : null;

  const roleFor = (one, tag) => roleOf(one) ?? (one.ignored ? tag : one.role?.value || tag);
  const nameOf = one => whole(String(one?.name?.value ?? '').trim());
  const texts = facts.around.flatMap((text, i) => {
    const role = facts.labels[i] ? 'Label' : roleFor(aroundNow[i], 'Button');
    const name = nameOf(aroundNow[i]);
    return [[role, name], ...(text === '' || text === name ? [] : [[role, whole(text)]])];
  });
  const length = texts.reduce((sum, [, text]) => sum + (text?.length ?? Infinity), 0);
  const element = {
    role: facts.isEditor ? 'TextArea' : facts.isLabel ? 'Label' : facts.isLost ? 'Option' : roleFor(mainNow, facts.tag),
    // Of an active item that is named but not there nothing is known.
    name: facts.isLost ? undefined : nameOf(mainNow),
    text: whole(facts.text),
    row: facts.row == null ? null : cut(String(facts.row), LONGEST_ROW),
    around: length <= LONGEST_AROUND ? texts : undefined,
    submits: facts.submits,
    search: facts.search,
    // Where the guard cannot tell, any field with text may be secret.
    secret: facts.secret || (marks ? marks[0] : facts.isInput),
    secret_form: facts.secretForm || (marks ? marks[1] : facts.hasInputs),
    editable: facts.editable,
    canvas: facts.canvas,
    href: facts.href === null ? null : whole(facts.href),
    download: facts.download,
    action: facts.action === null ? null : whole(facts.action),
    disabled: facts.isDisabled,
  };
  // Input for a session is measured from the frame it begins with.
  const base = at.all.find(f => f.session === frame.session);
  return {
    ...found, element, target, sites: sitesOf(at, frame, covers, allowed), opens: facts.opens, takes: facts.takes, call: at.call,
    /** The same as long as it is the same element. */
    place: `${frame.loader}:${frame.frame}:${node.backendNodeId}`,
    local: point && into(await at.place(base), point),
    /** What must be the same between a question and the input. */
    token: {
      document: frame.loader, frame: frame.frame, node: node.backendNodeId, target: targetId, main: mainId, item: itemId,
      center: point?.map(Math.round) ?? null, ...sitesOf(at, frame, []), under: covers, opens: facts.opens, takes: facts.takes, ...element,
    },
  };
}

/** Whatever Chrome says of a node or a document that has gone means the same. */
async function sure(tab, stop, work) {
  const still = following(tab);
  let at = null;
  try {
    at = await view(tab);
    const result = await work(at);
    still();
    check(stop);
    return [result, at.free];
  } catch (error) {
    at?.free();
    check(stop);
    still();
    if (error instanceof Told) throw error;
    throw new Error(CHANGED, { cause: error });
  }
}

/**
 * Before a question. Only frames of `sites` are looked into, and otherwise the
 * sites are all that is given. A press begins like one with a mouse: the element
 * comes into view and the pointer goes there, so that all this does is there
 * before anybody decides.
 */
export async function look(tab, { sites, stop, ...query }, point) {
  const allowed = new Set(sites.map(siteOf));
  const missing = (at, { frame }, covers) => {
    const all = sitesOf(at, frame, covers, allowed);
    return Object.values(all).every(site => site === null || allowed.has(site)) ? null : all;
  };
  const once = async work => {
    const [result, free] = await sure(tab, stop, work);
    free();
    return result;
  };

  if (!query.focus && !query.fill) {
    const first = await once(async at => {
      const found = await reach(at, query).catch(async error => {
        if (!(error instanceof Told) || query.ref === undefined) throw error;
        const read = await known(at, query);
        if (missing(at, read, [])) return missing(at, read, []);
        await at.call(read.frame, reveal, read.object);
        await painted(at, read.frame);
        return null;
      });
      return found?.hit ? missing(at, found, await under(at, found)) : found;
    });
    if (first) return first;
  }
  let last = null;
  for (const end = Date.now() + STILL; ;) {
    const [found, isMissing] = await once(async at => {
      const found = await reach(at, query);
      const covers = await under(at, found);
      const isMissing = missing(at, found, covers);
      if (isMissing || !found.point) return [found, isMissing];
      const base = at.all.find(f => f.session === found.frame.session);
      check(stop);
      await point(tab, found.frame, into(await at.place(base), found.point));
      await painted(at, found.frame);
      return [found, null];
    });
    if (isMissing) return isMissing;
    if (!found.point) break;
    const now = JSON.stringify([found.frame.frame, found.node.backendNodeId, found.point.map(Math.round)]);
    if (now === last) break;
    if (Date.now() > end) throw new Told(MOVES);
    last = now;
  }
  return once(async at => {
    const found = await reach(at, query);
    const covers = await under(at, found);
    return missing(at, found, covers) ?? describe(tab, at, found, !!query.focus, allowed);
  });
}

/**
 * The same again right before the input. `act` is called with it when it is what
 * the token says, and nothing is awaited in between. Until `act` has ended no
 * other part of the tab gets any input. `kind` is press, key, text or null for
 * something that needs no input.
 */
export async function again(tab, stop, { query, token }, kind, isSame, act) {
  let input = null;
  const [found, free] = await sure(tab, stop, async at => {
    const isAtPoint = !query.fill && !query.focus;
    if (isAtPoint) {
      const frame = at.all.find(f => f.frame === token.frame && f.loader === token.document);
      if (!frame) throw new Error(CHANGED);
      await painted(at, frame);
      check(stop);
    }
    if (kind) input = await shut(tab, kind);
    const reached = reach(at, query);
    return describe(tab, at, await (isAtPoint ? reached.catch(error => {
      throw new Error(CHANGED, { cause: error });
    }) : reached), !!query.focus, null, input);
  }).catch(async error => {
    await input?.open();
    throw error;
  });
  try {
    if (!isSame(token, found.token)) throw new Error(CHANGED);
    // The page was slow, and may be left before the input is there.
    while (input && !input.isCertain()) if (!(await input.stays().catch(() => false))) throw new Error(CHANGED);
    return await act({ ...found, input });
  } finally {
    await input?.open();
    free();
  }
}
