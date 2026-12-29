// What somebody who looks at an element can read there. A press is judged by it.

/** Handed over as text, with what `dom()` gives. `null` stands for something that cannot be read. */
export function shown(dom) {
  const { childrenOf, typeOf, isElement, is, read, shadowOf, pathOf, editedOf } = dom;
  /** More than anybody judges. */
  const LONGEST = 100_000;
  const MOST = 5000;
  /** As much as belongs to one press on something that is no control, such as a card in a list. */
  const AREA = 200;

  const isEdited = e => e instanceof HTMLElement && !dom.isForm(e) && editedOf(e);
  const isButton = e => is(e, 'input[type="button" i], input[type="submit" i], input[type="reset" i], input[type="image" i]');
  const isField = e => is(e, 'input, select, textarea') || (isEdited(e) && !(pathOf(e)[1] && isEdited(pathOf(e)[1])));
  /** On its face. Chrome writes something itself when there is nothing else. */
  const faceOf = e => {
    if (is(e, '[type="image" i]')) return read(e, 'alt') ?? e.value ?? '';
    return read(e, 'value') ?? (is(e, '[type="submit" i]') ? 'Submit' : is(e, '[type="reset" i]') ? 'Reset' : '');
  };

  /** The words in `content`. Pictures have none, and a counter shows a number. */
  const wordsOf = content => {
    let words = '';
    let rest = content.trim();
    const next = pattern => {
      const found = pattern.exec(rest);
      if (found) rest = rest.slice(found[0].length).trimStart();
      return found;
    };
    while (rest) {
      const string = next(/^"((?:[^"\\]|\\[^])*)"/);
      if (string) words += string[1].replace(/\\(?:([\da-f]{1,6})\s?|([^]))/gi, (_, code, one) => (code ? String.fromCodePoint(Math.min(parseInt(code, 16), 0x10ffff)) : one));
      else if (next(/^counters?\((?:"(?:[^"\\]|\\[^])*"|[^)",]|,(?=\s*"))*(?:,\s*(?:decimal(?:-leading-zero)?|(?:lower|upper)-roman|disc|circle|square)\s*)?\)/)) words += ' ';
      else if (next(/^(?:normal|none|\/|(?:no-)?(?:open|close)-quote)/)) words += ' ';
      else if (next(/^(?:url|(?:-webkit-)?image-set|(?:repeating-)?(?:linear|radial|conic)-gradient)\(/)) {
        // To its end, whatever is in it.
        for (let depth = 1; depth && rest;) {
          const part = next(/^(?:"(?:[^"\\]|\\[^])*"|[^"()]+|[()])/)?.[0];
          if (!part) return null;
          depth += part === '(' ? 1 : part === ')' ? -1 : 0;
        }
        words += ' ';
      } else return null;
    }
    return words;
  };

  /**
   * Without what somebody has typed, and for a press on something that is no
   * control without what has a purpose of its own. Null if something in it cannot
   * be read, undefined if it is too much. `isCut`: then only the beginning.
   */
  const textOf = (from, { isOwn = false, isLeftOut = () => false, longest = LONGEST, isCut = false } = {}) => {
    let [text, left, isReadable, isWhole] = ['', MOST, true, true];
    // The beginning of it without what is only the layout of the source, which can be long.
    const say = words => {
      if (!isCut) return void (text += words);
      const plain = words.replace(/\s+/g, ' ');
      text += /^$| $/.test(text) ? plain.trimStart() : plain;
    };
    const drawn = (e, part) => {
      const words = wordsOf(getComputedStyle(e, part).content);
      if (words === null) isReadable = false;
      return words ?? '';
    };
    const add = e => {
      if (--left < 0 || text.length > longest) return void (isWhole = false);
      if (e !== from && (is(e, 'script, style, template, noscript, datalist') || isLeftOut(e))) return;
      const { display, visibility } = getComputedStyle(e);
      if (display === 'none') return;
      const gap = /^(inline|contents)/.test(display) ? '' : ' ';
      if (isButton(e)) return void say(` ${faceOf(e)} `);
      if (e !== from && isField(e)) return;
      say(gap + drawn(e, '::before') + (is(e, 'img') ? ` ${read(e, 'alt') ?? ''} ` : ''));
      const slotted = is(e, 'slot') ? HTMLSlotElement.prototype.assignedNodes.call(e) : [];
      for (const child of slotted.length ? slotted : childrenOf(shadowOf(e) ?? e)) {
        if (typeOf(child) === 3) say(visibility === 'visible' ? child.data : '');
        else if (isElement(child) && !isOwn) add(child);
      }
      say(drawn(e, '::after') + gap);
    };
    if (!isField(from) || isButton(from)) add(from);
    if (!isReadable) return null;
    text = text.replace(/\s+/g, ' ').trim();
    return isWhole && text.length <= longest ? text : isCut ? text.slice(0, longest) : undefined;
  };

  /**
   * For something that is no control: all that seems to be pressed together with
   * it, from the innermost on. That is as far as the pointer is a hand or a
   * script hangs on it, and otherwise the block it stands in.
   */
  const areaOf = hit => {
    const path = pathOf(hit);
    const isHand = e => getComputedStyle(e).cursor === 'pointer';
    let end = path.findLastIndex(e => read(e, 'onclick') !== null);
    if (isHand(hit)) end = Math.max(end, path.findIndex(e => !isHand(e)) - 1);
    if (end < 0) end = path.findIndex(e => !/^(inline|contents)/.test(getComputedStyle(e).display));
    return path.slice(0, end + 1);
  };
  /** What stands right before and after a part of something longer may belong to it. */
  const withNeighbours = (text, around, part, isLeftOut) => {
    if (!part) return text;
    const all = [...childrenOf(around)].filter(node => (typeOf(node) === 3 ? node.data.trim() : isElement(node)));
    const at = all.indexOf(part);
    const [before, after] = [at - 1, at + 1].map((i, isAfter) => {
      const node = at < 0 ? null : all[i];
      if (!node) return '';
      const words = typeOf(node) === 3 ? node.data.trim().slice(...(isAfter ? [0, AREA] : [-AREA])) : isLeftOut(node) ? '' : textOf(node, { isLeftOut, longest: AREA });
      return words === undefined ? '' : words;
    });
    if (before === null || after === null) return null;
    return [before, text, after].filter(Boolean).join(' ');
  };
  /** The text of the largest part of an area that is not too long, so that a list of cards does not count as one. */
  const areaText = (area, isLeftOut) => {
    let text = textOf(area[0], { isOwn: true });
    for (const e of area) {
      const more = textOf(e, { isLeftOut, longest: AREA });
      if (more === null) return null;
      if (more === undefined) return withNeighbours(text, e, area[area.indexOf(e) - 1], isLeftOut);
      text = more;
    }
    return text;
  };
  return { isButton, isField, isEdited, wordsOf, textOf, areaOf, areaText };
}
