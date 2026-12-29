// Tests of the steps in a long list of files, in the real Finder:
//   cargo build && node tests/finder/run.js
// makes a folder of its own with 1,100 small files, opens it in a window of its own behind
// the others, and works only there. A menu needs the front, so that part runs only once
// nobody has used this Mac for half a minute. The Finder has to open folders as lists and
// show the path bar. Prints `ok` and `FAILED` lines. The exit code is 0 when all passed, 1
// for a failure and 2 when something was left out.
import { execFileSync, spawn } from 'node:child_process';
import fs from 'node:fs';
import net from 'node:net';
import os from 'node:os';
import path from 'node:path';

const root = path.resolve(import.meta.dirname, '../..');
const run = (program, ...args) => execFileSync(program, args, { encoding: 'utf8' }).trim();
const script = text => run('/usr/bin/osascript', '-l', 'JavaScript', '-e', `ObjC.import("CoreGraphics"); ${text}`);
const sleep = ms => new Promise(done => setTimeout(done, ms));
/** Since the last key, click or movement by hand. */
const idle = () => Number(script('$.CGEventSourceSecondsSinceLastEventType(1, 4294967295)'));

const own = fs.mkdtempSync(path.join(os.tmpdir(), 'cursorious-finder-'));
const [title, other] = ['long', 'short'].map(kind => `${path.basename(own)}-${kind}`);
const files = path.join(own, title);
fs.mkdirSync(files);
for (let i = 1; i <= 1100; i++) fs.writeFileSync(path.join(files, `row-${String(i).padStart(4, '0')}.txt`), `${i}\n`);
// Names twice, once this folder is open in the list.
fs.mkdirSync(path.join(files, 'inner'));
fs.writeFileSync(path.join(files, 'inner', 'row-0900.txt'), 'another\n');
fs.mkdirSync(path.join(own, other));
fs.writeFileSync(path.join(own, other, 'alone.txt'), 'alone\n');

const answers = path.join(own, 'answers');
fs.writeFileSync(answers, JSON.stringify([['', true, 0]]));
const app = spawn(path.join(root, 'target/debug/cursorious'), ['--windows'], {
  stdio: 'ignore',
  env: { ...process.env, CURSORIOUS_FOLDER: own, CURSORIOUS_ANSWERS: answers, CURSORIOUS_CHROME: run('/usr/bin/pgrep', '-x', 'Finder').split('\n')[0] },
});
/** Or the process would end at once and leave everything behind. */
let broken = null;
app.on('error', error => { broken = error; });
app.on('exit', code => { broken ??= new Error(`the application has ended (${code})`); });
const lines = [];
let [rest, id, failures] = ['', 0, 0];
let socket;
async function call(name, args) {
  const mine = ++id;
  socket.write(`${JSON.stringify({ jsonrpc: '2.0', id: mine, method: 'tools/call', params: { name, arguments: { app: 'Finder', window: title, ...args } } })}\n`);
  for (let i = 0; i < 1500; i++) {
    if (broken) throw broken;
    const answer = lines.find(line => line.id === mine);
    if (answer) {
      const { isError, content: [{ text }] } = answer.result;
      return isError ? { error: text, controls: [] } : JSON.parse(text);
    }
    await sleep(20);
  }
  throw new Error(`${name} was not answered`);
}
const act = (...steps) => call('do', { steps });
const ok = (what, is, seen) => {
  failures += !is;
  console.log(is ? `ok ${what}` : `FAILED ${what}: ${JSON.stringify(seen)?.slice(0, 700)}`);
};
const rows = ({ controls }) => controls.filter(one => /"row-\d+\.txt"/.test(one));
const menu = ({ controls }) => controls.filter(one => one.endsWith('[MenuItem]'));
const has = (result, name) => rows(result).some(one => one.includes(`"${name}"`));

let isPartly = false;
// The steps below count as well.
const isCalm = idle() >= 30;
try {
  for (let i = 0; i < 100 && !fs.existsSync(path.join(own, 'mcp.sock')); i++) await sleep(50);
  socket = net.connect(path.join(own, 'mcp.sock')).setEncoding('utf8').on('error', error => { broken ??= error; }).on('data', data => {
    const parts = (rest + data).split('\n');
    rest = parts.pop();
    lines.push(...parts.map(part => JSON.parse(part)));
  });
  for (const folder of [files, path.join(own, other)]) run('/usr/bin/open', '-g', folder);
  // The Finder may need seconds for so many files.
  let seen;
  for (const window of [other, title]) {
    for (let i = 0; i < 40 && (!seen?.controls.length || seen.title !== window); i++) {
      await sleep(250);
      seen = await call('look', { window });
    }
  }
  seen = await call('look');
  if (!seen.rows_left_out) throw new Error('The Finder does not show this folder as a list. Nothing was tested.');
  ok('the rows in view are read and the others counted', has(seen, 'row-0001.txt') && rows(seen).length + 1 + seen.rows_left_out === 1101, { rows: rows(seen).length, left: seen.rows_left_out, error: seen.error });
  ok('in time', seen.ms < 1200 && !seen.cut, { ms: seen.ms, cut: seen.cut });
  const far = await act({ press: 'row-0900.txt' });
  ok('a file that is not in view is scrolled to', has(far, 'row-0900.txt') && !has(far, 'row-0001.txt'), far);
  const waited = await act({ wait_text: 'row-0900' });
  ok('the name of a file can be waited for', !waited.error, waited);
  const inPath = (await call('look')).texts.includes('row-0900.txt');
  if (!inPath) {
    isPartly = true;
    console.log('left out: the path bar is not shown, which has the same name');
  }
  if (!isCalm) {
    isPartly = true;
    console.log('left out: the menu of a row, as somebody is using this Mac');
  } else {
    // That of the path names the file only once.
    const point = await act({ right_click: 'row-0900.txt' });
    ok('the menu of a row is read, and not that of the path below', menu(point).filter(one => one.includes('row-0900.txt')).length > 1, { error: point.error, menu: menu(point) });
    const closed = await act({ key: 'escape' });
    ok('and is gone once it has closed', !closed.error && !menu(closed).length, { error: closed.error, menu: menu(closed) });
    const apart = await act({ drag: ['row-0001.txt', 'row-0900.txt'] });
    ok('nothing is dragged between two files that are not in view together', apart.error?.includes('too far apart'), apart);
  }

  await act({ press: 'row-0900.txt' });
  await call('do', { window: other, steps: [{ press: 'alone.txt' }] });
  // Finder, File, Edit, in any language.
  const edit = await act({ menu: [seen.menus[2]] });
  ok('a menu is told for the window it was asked of', edit.error?.includes('row-0900.txt') && !edit.error.includes('alone.txt”'), edit);
  const none = await act({ menu: [seen.menus[2], 'No such item'] });
  ok('also when an item is not in it', none.error?.includes('row-0900.txt') && !none.error.includes('alone.txt'), none);

  const opened = await act({ press: 'inner' }, { key: 'right' }, { wait_ms: 700 });
  ok('a folder in the list is open', opened.rows_left_out + rows(opened).length === 1101, { left: opened.rows_left_out, rows: rows(opened).length, error: opened.error });
  const twice = await act({ press: 'row-0900.txt' });
  ok('two files with one name are told, although one is in view', twice.error?.includes('2 controls are named "row-0900.txt"'), twice);
  const second = await act({ press: 'row-0900.txt#2' });
  ok('the second is found by its number', !second.error && has(second, 'row-0901.txt') && !has(second, 'row-0001.txt'), { error: second.error, rows: rows(second) });
  const first = await act({ press: 'row-0900.txt#1' });
  ok('and the first', !first.error && has(first, 'row-0001.txt'), { error: first.error, rows: rows(first) });
} catch (error) {
  ok('all steps', false, String(error));
} finally {
  // The Finder closes windows of a folder that is gone itself.
  if (socket && !broken) for (const window of [title, other]) await call('do', { window, last: true, steps: [{ key: 'cmd+w' }] }).catch(() => {});
  socket?.destroy();
  app.kill();
  await sleep(300);
  fs.rmSync(own, { recursive: true, force: true });
}
process.exit(failures ? 1 : isPartly ? 2 : 0);
