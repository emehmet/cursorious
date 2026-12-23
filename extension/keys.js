// Shortcuts such as `cmd+shift+z`, as Chrome wants them. Which of them may be
// used is decided by the application, see `stroke` in policy.rs.
const NAMED = {
  return: ['Enter', 13, '\r'], enter: ['Enter', 13, '\r'], tab: ['Tab', 9], escape: ['Escape', 27], esc: ['Escape', 27],
  space: [' ', 32, ' ', 'Space'], backspace: ['Backspace', 8],
  delete: ['Delete', 46], del: ['Delete', 46], forward_delete: ['Delete', 46],
  home: ['Home', 36], end: ['End', 35], pageup: ['PageUp', 33], pagedown: ['PageDown', 34],
  left: ['ArrowLeft', 37], up: ['ArrowUp', 38], right: ['ArrowRight', 39], down: ['ArrowDown', 40],
};
const MODIFIERS = {
  alt: 1, opt: 1, option: 1, ctrl: 2, control: 2, cmd: 4, command: 4, meta: 4, shift: 8,
};
const SIGNS = {
  '-': ['Minus', 189], '=': ['Equal', 187], '[': ['BracketLeft', 219], ']': ['BracketRight', 221],
  ';': ['Semicolon', 186], "'": ['Quote', 222], ',': ['Comma', 188], '.': ['Period', 190], '/': ['Slash', 191],
  '\\': ['Backslash', 220], '`': ['Backquote', 192],
};
/** On a Mac the system turns keys into these, and it does not see ours. Without them nothing is edited. */
const COMMANDS = {
  'cmd+a': 'selectAll', 'cmd+z': 'undo', 'cmd+shift+z': 'redo',
  'cmd+b': 'toggleBold', 'cmd+i': 'toggleItalic', 'cmd+u': 'toggleUnderline',
  backspace: 'deleteBackward', delete: 'deleteForward',
  'alt+backspace': 'deleteWordBackward', 'alt+delete': 'deleteWordForward',
  left: 'moveLeft', right: 'moveRight', up: 'moveUp', down: 'moveDown',
  'alt+left': 'moveWordLeft', 'alt+right': 'moveWordRight',
  'alt+up': 'moveToBeginningOfParagraph', 'alt+down': 'moveToEndOfParagraph',
  'cmd+left': 'moveToLeftEndOfLine', 'cmd+right': 'moveToRightEndOfLine',
  'cmd+up': 'moveToBeginningOfDocument', 'cmd+down': 'moveToEndOfDocument',
  home: 'scrollToBeginningOfDocument', end: 'scrollToEndOfDocument',
  'shift+home': 'moveToBeginningOfDocumentAndModifySelection', 'shift+end': 'moveToEndOfDocumentAndModifySelection',
};

/** The parameters of `Input.dispatchKeyEvent` for pressing it. */
export function keyOf(combo) {
  const parts = combo.toLowerCase().split('+').map(part => part.trim());
  const name = parts.pop();
  const modifiers = parts.reduce((all, part) => all | (MODIFIERS[part] ?? 0), 0);
  const has = part => (modifiers & MODIFIERS[part]) !== 0;
  let [key, code, text, place] = NAMED[name] ?? [];
  let plain = name;
  if (key) plain = { enter: 'return', esc: 'escape', del: 'delete', forward_delete: 'delete' }[name] ?? name;
  else if (name.length === 1) {
    key = text = has('shift') ? name.toUpperCase() : name;
    if (/[a-z]/.test(name)) [place, code] = [`Key${name.toUpperCase()}`, name.toUpperCase().charCodeAt(0)];
    else if (/\d/.test(name)) [place, code] = [`Digit${name}`, name.charCodeAt(0)];
    else [place, code] = SIGNS[name] ?? ['', 0];
  } else throw new Error(`Unknown key: ${combo}`);

  const held = ['ctrl', 'alt', 'cmd', 'shift'].filter(has);
  const commandFor = keys => COMMANDS[[...keys, plain].join('+')];
  let command = commandFor(held);
  if (!command && has('shift') && /^(left|right|up|down)$/.test(plain)) {
    command = `${commandFor(held.filter(one => one !== 'shift'))}AndModifySelection`;
  }
  // With cmd or ctrl nothing is typed.
  if (has('cmd') || has('ctrl')) text = undefined;
  return {
    modifiers, key, code: place ?? key, windowsVirtualKeyCode: code,
    ...(text && { text, unmodifiedText: text }), ...(command && { commands: [command] }),
  };
}
