// End-to-end tests of the extension in a Chrome of its own:
//   cargo build && node tests/chrome/run.js NAME…
// runs NAME.js from this folder and prints `ok` and `FAILED` lines. All names run in
// one Chrome, as somebody may be working on this Mac: every start shows a window.
// Each gets a new extension, a new application and a new tab of the user. The exit
// code is 0 only when everything was measured and passed, 1 for a failure and 2 when
// the screen was locked, so that nothing could come to the front, or when it did
// not start because the user is working in Chrome. It plays the application: Chrome
// starts the real bridge, which connects to a socket here. A test with `isReal` plays
// the agent instead, and the application is the real one with answers from a file.
import { execFile, execFileSync, spawn } from 'node:child_process';
import fs from 'node:fs';
import http from 'node:http';
import net from 'node:net';
import os from 'node:os';
import path from 'node:path';
import { promisify } from 'node:util';

const CHROME = '/Applications/Google Chrome.app/Contents/MacOS/Google Chrome';
const HOST = 'io.github.emehmet.cursorious';
const EXTENSION = 'micgjhnmnjmbghcgalblmeeekkdnbklf';
const WELCOME = `chrome-extension://${EXTENSION}/welcome.html`;
/** For one test. */
const LIMIT = 90_000;
/** This long after each act nothing may have come to the front. */
const WATCHED = 900;

const here = import.meta.dirname;
const root = path.resolve(here, '../..');
const names = process.argv.slice(2);
if (!names.length || !names.every(name => /^[a-z]+$/.test(name) && fs.existsSync(path.join(here, `${name}.js`)))) {
  console.log('Usage: node tests/chrome/run.js NAME…');
  process.exit(2);
}

/** `flags` and `preferences` are for Chrome, and so for all that run with it, `settings` for the real application. */
const tests = await Promise.all(names.map(async name => {
  const { default: test, flags = [], preferences = {}, isReal = false, settings = [] } = await import(`./${name}.js`);
  return { name, test, flags, preferences, isReal, settings };
}));
const started = Date.now();
const sleep = ms => new Promise(done => setTimeout(done, ms));
async function until(what, get, ms = 5000) {
  const end = Date.now() + ms;
  for (;;) {
    const value = await get();
    if (value) return value;
    if (Date.now() > end) throw new Error(`never happened: ${what}`);
    await sleep(20);
  }
}

let failed = 0;
function ok(what, isTrue, ...detail) {
  if (!isTrue) failed++;
  console.log(isTrue ? 'ok    ' : 'FAILED', what, ...(isTrue ? [] : detail.map(d => JSON.stringify(d))));
}

// --- Which application is in front

const run = promisify(execFile);
async function inFront() {
  const { stdout: asn } = await run('lsappinfo', ['front']);
  const { stdout } = await run('lsappinfo', ['info', '-only', 'pid,bundlepath', asn.trim()]);
  return {
    pid: Number(/pid"?\s*=\s*(\d+)/.exec(stdout)?.[1]),
    bundle: /bundle ?path"?\s*=\s*"([^"]+)"/i.exec(stdout)?.[1],
  };
}
const before = await inFront();
/** Behind the lock screen nothing comes to the front, so nothing can be seen. */
const { stdout: session } = await run('ioreg', ['-n', 'Root', '-d1']);
const isLocked = /"CGSSessionScreenIsLocked"\s*=\s*Yes/.test(session) || /\/loginwindow\.app$/.test(before.bundle);
// The front could not go back to it without sending something to that Chrome.
if (/\/Google Chrome[^/]*\.app$/.test(before.bundle)) {
  console.log('NOT STARTED: Google Chrome is in front, and the tests must not touch it');
  process.exit(2);
}
async function giveBack() {
  // Perhaps the user has gone on elsewhere meanwhile.
  if (isLocked || !before.bundle || (await inFront()).pid !== chrome.pid) return;
  await run('open', ['-a', before.bundle]);
  await until('the front goes back', async () => (await inFront()).pid !== chrome.pid);
}

// --- Folders, pages and the socket

// Short, as the path of a socket may have only 104 bytes.
const temporary = fs.mkdtempSync(path.join(os.tmpdir(), 'cu-'));
let chrome = null;
/** The real one. */
let application = null;
let isEnding = false;
// Whatever happens to this process, nothing stays behind.
process.on('exit', () => {
  if (!isEnding) family().forEach(pid => end(pid, 'SIGKILL'));
  remove();
});
for (const signal of ['SIGINT', 'SIGTERM', 'SIGHUP']) process.on(signal, () => finish(new Error(signal)));
process.on('uncaughtException', finish);
process.on('unhandledRejection', finish);

const profile = path.join(temporary, 'p');
const folder = path.join(temporary, 'c');
const downloads = path.join(temporary, 'd');
fs.mkdirSync(path.join(profile, 'NativeMessagingHosts'), { recursive: true });
fs.mkdirSync(folder, { mode: 0o700 });
const preferences = Object.assign({}, ...tests.map(one => one.preferences));
if (Object.keys(preferences).length) {
  fs.mkdirSync(path.join(profile, 'Default'));
  fs.writeFileSync(path.join(profile, 'Default/Preferences'), JSON.stringify(preferences));
}
fs.writeFileSync(path.join(profile, 'NativeMessagingHosts', `${HOST}.json`), JSON.stringify({
  name: HOST,
  description: 'Cursorious',
  path: path.join(root, 'target/debug/cursorious'),
  type: 'stdio',
  allowed_origins: [`chrome-extension://${EXTENSION}/`],
}));

/** Every page load and what it was asked of, as `host/path`. */
const hits = [];
const pages = http.createServer((request, response) => {
  const url = new URL(request.url, `http://${request.headers.host}`);
  hits.push(url.hostname + url.pathname + url.search);
  if (url.pathname === '/redirect') {
    return response.writeHead(302, { location: `http://localhost:${url.port}/other.html` }).end();
  }
  const file = path.join(here, 'pages', path.basename(url.pathname));
  if (!fs.existsSync(file) || url.pathname === '/') return response.writeHead(404).end();
  const type = { '.js': 'text/javascript', '.pdf': 'application/pdf' }[path.extname(file)] ?? 'text/html; charset=utf-8';
  response.writeHead(200, { 'content-type': type }).end(fs.readFileSync(file));
});
await new Promise(done => pages.listen(0, '127.0.0.1', done));
const { port } = pages.address();
const site = `http://127.0.0.1:${port}`;
const otherSite = `http://localhost:${port}`;

/** The application. `lines` is everything the extension has said on this connection. */
const app = {
  socket: null, lines: [], stop: 0, id: 0, connections: 0,
  send(cmd, fields = {}) {
    const id = ++app.id;
    app.socket.write(`${JSON.stringify({ id, stop: app.stop, cmd, ...fields })}\n`);
    return id;
  },
  async ask(cmd, fields) {
    const id = app.send(cmd, fields);
    const { lines } = app;
    const answer = await until(`an answer to ${cmd}`, () => lines.find(line => line.id === id));
    if (!('ok' in answer)) throw new Error(answer.error);
    return answer.ok;
  },
  events: event => app.lines.filter(line => line.event === event),
  /** Takes the next one out. */
  async next(event, ms) {
    const found = await until(event, () => app.events(event)[0], ms);
    app.lines.splice(app.lines.indexOf(found), 1);
    return found;
  },
};
const server = net.createServer(socket => {
  Object.assign(app, { socket, lines: [], id: 0, connections: app.connections + 1 });
  const { lines } = app;
  let rest = '';
  socket.setEncoding('utf8').on('error', () => {}).on('data', data => {
    const parts = (rest + data).split('\n');
    rest = parts.pop();
    lines.push(...parts.map(part => JSON.parse(part)));
  });
});

/** The agent, in a test with the real application. */
const answers = path.join(folder, 'answers.json');
const agent = {
  socket: null, lines: [], id: 0,
  /** Gives the answer, or `{ error }`. */
  async call(name, args) {
    const id = ++agent.id;
    agent.socket.write(`${JSON.stringify({ jsonrpc: '2.0', id, method: 'tools/call', params: { name, arguments: { app: 'Google Chrome', ...args } } })}\n`);
    const { result } = await until(`an answer to ${name}`, () => agent.lines.find(line => line.id === id), 30_000);
    const [{ text }, picture] = result.content;
    return result.isError ? { error: text } : { ...JSON.parse(text), ...(picture && { picture: picture.data }) };
  },
  /** What the user says, as `[part of the question, answer, milliseconds]`. */
  say: (...all) => fs.writeFileSync(answers, JSON.stringify(all.map(([part, says, after = 0]) => [part, says, after]))),
  /** Every question so far, without one that is just being written. */
  asked: () => (fs.existsSync(`${folder}/answers.asked`) ? fs.readFileSync(`${folder}/answers.asked`, 'utf8') : '')
    .split('\n').slice(0, -1).map(line => JSON.parse(line)),
};
const sockets = ['mcp', 'chrome'].map(one => path.join(folder, `${one}.sock`));
/** The application of one test, before the extension looks for it. */
async function beginApplication({ isReal, settings }) {
  Object.assign(app, { socket: null, lines: [], stop: 0, id: 0, connections: 0 });
  if (!isReal) return new Promise(done => server.listen(sockets[1], done));
  fs.rmSync(`${folder}/answers.asked`, { force: true });
  agent.say();
  application = spawn(path.join(root, 'target/debug/cursorious'), settings, {
    stdio: ['ignore', 'ignore', 'inherit'], env: { ...process.env, CURSORIOUS_FOLDER: folder, CURSORIOUS_ANSWERS: answers, CURSORIOUS_CHROME: String(chrome.pid) },
  });
  await until('the application listens', () => sockets.every(one => fs.existsSync(one)));
  let rest = '';
  Object.assign(agent, { lines: [], id: 0 });
  const { lines } = agent;
  agent.socket = net.connect(sockets[0]).setEncoding('utf8').on('error', () => {}).on('data', data => {
    const parts = (rest + data).split('\n');
    rest = parts.pop();
    lines.push(...parts.map(part => JSON.parse(part)));
  });
}
async function endApplication() {
  agent.socket?.destroy();
  app.socket?.destroy();
  await new Promise(done => server.close(done));
  if (application) {
    const { pid } = application;
    end(pid, 'SIGTERM');
    await until('the application ends', () => !isAlive(pid)).catch(() => end(pid, 'SIGKILL'));
    application = null;
  }
  sockets.forEach(one => fs.rmSync(one, { force: true }));
}

// --- Chrome

// Without a window it stays behind. The first one is opened by the extension, which
// can do so without taking the front.
chrome = spawn(CHROME, [
  `--user-data-dir=${profile}`, '--no-first-run', '--no-default-browser-check', '--use-mock-keychain', '--no-startup-window',
  '--remote-debugging-pipe', '--enable-unsafe-extension-debugging', ...new Set(tests.flatMap(one => one.flags)),
], {
  stdio: ['ignore', 'ignore', 'ignore', 'pipe', 'pipe'],
  env: { ...process.env, CURSORIOUS_FOLDER: folder },
});

/** Everything this run has started, helpers that have left their parent included. */
function family() {
  if (!chrome?.pid) return application?.pid ? [application.pid] : [];
  const rows = execFileSync('ps', ['-axwwo', 'pid=,ppid=,command='], { encoding: 'utf8', maxBuffer: 1 << 26 })
    .split('\n').map(row => /^\s*(\d+)\s+(\d+)\s+(.*)$/.exec(row)).filter(Boolean);
  const all = new Set([chrome.pid, application?.pid].filter(Boolean));
  for (let size = 0; size !== all.size;) {
    size = all.size;
    for (const [, pid, parent, command] of rows) {
      if (all.has(Number(parent)) || command.includes(temporary)) all.add(Number(pid));
    }
  }
  return [...all];
}
function isAlive(pid) {
  try {
    return process.kill(pid, 0);
  } catch {
    return false;
  }
}
function end(pid, signal) {
  try {
    process.kill(pid, signal);
  } catch {
    // Already gone.
  }
}

/** What this Chrome shows on the screen, menus and panels too, as `[width, height]`. */
const WINDOWS = `ObjC.import('CoreGraphics'); run = ([pid]) => JSON.stringify(
  ObjC.deepUnwrap(ObjC.castRefToObject($.CGWindowListCopyWindowInfo(1, 0)))
    .filter(w => w.kCGWindowOwnerPID == pid).map(w => [w.kCGWindowBounds.Width, w.kCGWindowBounds.Height, w.kCGWindowNumber]))`;
const windows = async () => JSON.parse((await run('osascript', ['-l', 'JavaScript', '-e', WINDOWS, String(chrome.pid)])).stdout);
/** The one this Chrome has started. */
async function bridge() {
  const { stdout } = await run('ps', ['-axwwo', 'pid=,ppid=,command=']);
  const rows = stdout.split('\n').map(row => row.trim().split(/\s+/));
  return Number(rows.find(([, parent, command, first]) => Number(parent) === chrome.pid && /\/cursorious$/.test(command) && /^chrome-extension:/.test(first))?.[0]);
}
const endBridge = async () => end(await until('the bridge', bridge), 'SIGKILL');

async function finish(error) {
  if (isEnding) return;
  isEnding = true;
  if (error) ok(error.message ?? String(error), false);
  const all = family();
  if (chrome) end(chrome.pid, 'SIGTERM');
  if (application?.pid) end(application.pid, 'SIGTERM');
  const isOver = () => !all.some(isAlive);
  await until('Chrome ends', isOver, 3000).catch(() => {
    all.forEach(pid => end(pid, 'SIGKILL'));
    return until('Chrome is killed', isOver, 1000);
  }).catch(() => {});
  ok('no process and no folder is left', isOver() && remove(), all.filter(isAlive));
  if (names.length > 1) console.log(`all: ${failed} failed, ${((Date.now() - started) / 1000).toFixed(1)} s`);
  if (isLocked) console.log('NOT MEASURED: whether Chrome comes to the front, as the screen is locked');
  process.exit(failed ? 1 : isLocked ? 2 : 0);
}
function remove() {
  fs.rmSync(temporary, { recursive: true, force: true, maxRetries: 10, retryDelay: 50 });
  return !fs.existsSync(temporary);
}
/** Chrome's own protocol, for what neither the application nor a page can do. */
const waiting = new Map();
let calls = 0;
let input = '';
chrome.stdio[3].on('error', () => {});
chrome.stdio[4].setEncoding('utf8').on('data', data => {
  const parts = (input + data).split('\0');
  input = parts.pop();
  for (const message of parts.map(part => JSON.parse(part))) {
    waiting.get(message.id)?.(message);
    waiting.delete(message.id);
    if (message.method === 'Page.javascriptDialogOpening') dialogs.push(message.params.type);
  }
});
/** Those a session of `page()` with `Page.enable` has seen. */
const dialogs = [];
async function devtools(method, params = {}, sessionId) {
  const id = ++calls;
  const answer = new Promise(done => waiting.set(id, Object.assign(done, { what: [method, params.expression?.slice(0, 200)] })));
  chrome.stdio[3].write(`${JSON.stringify({ id, method, params, sessionId })}\0`);
  const { result, error } = await answer;
  if (error) throw new Error(`${method}: ${error.message}`);
  return result;
}
async function evaluate(expression, session) {
  const params = { expression, awaitPromise: true, returnByValue: true };
  const { result, exceptionDetails } = await devtools('Runtime.evaluate', params, session);
  if (exceptionDetails) throw new Error(exceptionDetails.exception?.description ?? exceptionDetails.text);
  return result.value;
}
const connectTo = async targetId => (await devtools('Target.attachToTarget', { targetId, flatten: true })).sessionId;

/** Chrome and its window stay. */
async function endTest() {
  await devtools('Extensions.uninstall', { id: EXTENSION });
  await endApplication();
  for (const one of [hits, dialogs]) one.length = 0;
  fs.rmSync(downloads, { recursive: true, force: true });
}
async function begin({ isReal, settings }) {
  await beginApplication({ isReal, settings });
  const { id } = await devtools('Extensions.loadUnpacked', { path: path.join(root, 'extension') });
  if (id !== EXTENSION) throw new Error(`the extension has the id ${id}`);
  // At first there is no `chrome` in it.
  const session = await until('the service worker', async () => {
    const { targetInfos } = await devtools('Target.getTargets');
    const worker = targetInfos.find(t => t.type === 'service_worker' && t.url.includes(id));
    const one = worker && (await connectTo(worker.targetId).catch(() => null));
    const runs = one && evaluate('chrome.tabs.query({}).then(() => true)', one).catch(() => false);
    return (await Promise.race([runs, sleep(3000)])) && one;
  }, 15_000);
  /** In the service worker, past the application. */
  const inWorker = expression => evaluate(expression, session);
  // The tabs of the last test go, and the window stays. Not so when something of Chrome is
  // still open over it, such as the bubble after a download. Measured: that only closes
  // with its window or when the user closes it, and the application leaves it to them.
  const url = `${site}/user.html`;
  const pagesNow = async () => (await devtools('Target.getTargets')).targetInfos.filter(one => one.type === 'page').map(one => one.targetId);
  const old = await pagesNow();
  const all = await inWorker('chrome.windows.getAll({ windowTypes: ["normal"] }).then(all => all.map(w => w.id))');
  const [window] = (await windows()).length > all.length ? [] : all;
  const user = {
    tab: await inWorker(window ? `chrome.tabs.create({ windowId: ${window}, url: '${url}', active: true }).then(t => t.id)`
      : `chrome.windows.create({ url: '${url}', focused: false, width: 900, height: 650 }).then(w => w.tabs[0].id)`),
  };
  // The extension opens its question by itself, and the yes is given there, as the user gives it.
  const welcome = await connectTo(await until('the page that asks', async () =>
    (await devtools('Target.getTargets')).targetInfos.find(one => one.url === WELCOME)?.targetId));
  await until('the button', () => evaluate('document.body?.dataset.state === "asking" && !!document.documentElement.lang', welcome));
  if (await inWorker('chrome.storage.local.get().then(all => all.agreed)') !== false || app.connections) throw new Error('it did not wait for the yes');
  await evaluate('document.getElementById("agree").click()', welcome);
  await inWorker(`chrome.tabs.update(${user.tab}, { active: true }).then(() => true)`);
  old.push(...(await devtools('Target.getTargets')).targetInfos.filter(one => one.url === WELCOME).map(one => one.targetId));
  // This way Chrome does not ask about text that is not saved.
  for (const targetId of old) await devtools('Target.closeTarget', { targetId }).catch(() => {});
  await until('the old tabs are closed', async () => (await pagesNow()).every(one => !old.includes(one)), 10_000);
  await until('the page of the user', () => hits.length, 15_000);
  if (isReal) {
    agent.say(['“Google Chrome”', true]);
    await until('the application knows the tabs', async () => (await agent.call('look', { tab: 'list' })).tabs?.length);
    agent.say();
  } else await until('hello', () => app.events('hello').length);
  // Never into the folder of the user.
  await devtools('Browser.setDownloadBehavior', { behavior: 'allow', downloadPath: downloads });
  await giveBack();

  /** A page as its own scripts see it, also while nothing of ours is attached. */
  const sessions = new Map();
  const page = async (tab, expression) => {
    if (!sessions.has(tab)) {
      const target = `chrome.debugger.getTargets().then(all => all.find(t => t.tabId === ${tab}).id)`;
      sessions.set(tab, await connectTo(await inWorker(target)));
    }
    return expression === undefined ? sessions.get(tab) : evaluate(expression, sessions.get(tab));
  };
  const place = (tab, selector) => page(tab, `(() => {
    const e = document.querySelector(${JSON.stringify(selector)});
    e.scrollIntoView({ block: 'center' });
    const r = e.getBoundingClientRect();
    return { x: r.x + r.width / 2, y: r.y + r.height / 2 };
  })()`);
  /** At a point, as the application does it. */
  const pressAt = async (tab, at) => {
    const sites = ['127.0.0.1', 'localhost', 'x.localhost', 'a.localhost', 'x.a.localhost'].map(host => `http://${host}:${port}`);
    const { token } = await app.ask('aim', { tab, sites, ...at });
    const { sure } = await app.ask('press', { tab, aim: token, count: 1 });
    if (!sure) throw new Error('it is not sure that the press arrived');
  };
  const isInFront = async () => (await inFront()).pid === chrome.pid;
  const isUserShown = () => inWorker(`chrome.tabs.get(${user.tab}).then(t => t.active)`);

  /** Looks all the time until the function it gives is called: the tab of the user is shown and Chrome is not in front. */
  const watching = () => {
    const seen = { inFront: 0, notShown: 0, looks: 0 };
    let isOver = false;
    const work = (async () => {
      while (!isOver) {
        const [{ pid }, isShown] = await Promise.all([inFront(), isUserShown(), sleep(50)]);
        seen.looks++;
        if (pid === chrome.pid) seen.inFront++;
        if (!isShown) seen.notShown++;
      }
    })();
    return async () => {
      isOver = true;
      await work;
      return seen;
    };
  };

  return {
    WELCOME, agent, app, connectTo, endBridge, evaluate, watching, windows, devtools, dialogs, downloads, giveBack, hits, inWorker, isInFront, isUserShown, ok, otherSite, page, place, pressAt, sessions, site, sleep, until,
    user: user.tab,
    press: async (tab, selector) => pressAt(tab, await place(tab, selector)),
    /** Loads a page through the application and allows what is held for it. */
    async load(tab, url) {
      const id = app.send('go', { tab, url });
      const { lines } = app;
      const answer = await until(`${url} is loaded`, () => {
        for (const { hold } of app.events('held')) app.send('held', { hold, allow: true });
        app.lines.splice(0, Infinity, ...app.lines.filter(line => line.event !== 'held'));
        return lines.find(line => line.id === id);
      });
      if (answer.error) throw new Error(answer.error);
      await until('it is ready', () => page(tab, 'document.readyState === "complete"'));
    },
    /**
     * Does something, then watches for a while: the user's tab stays the active
     * one and Chrome does not come to the front.
     */
    async quiet(what, act, check) {
      const result = await act();
      const end = watching();
      await sleep(WATCHED);
      const seen = await end();
      const checked = await check(result);
      ok(what, checked === true && !seen.inFront && !seen.notShown, checked, seen);
    },
  };
}

// Is it in front while it starts?
let isStarting = true;
const starting = (async () => {
  const seen = { inFront: 0, looks: 0 };
  while (isStarting) {
    seen.looks++;
    if ((await inFront()).pid === chrome.pid) seen.inFront++;
  }
  return seen;
})();
for (const { name, test, isReal, settings } of tests) {
  const [began, before] = [Date.now(), failed];
  if (names.length > 1) console.log(`--- ${name}`);
  let late;
  const tooLate = new Promise((_, fail) => (late = setTimeout(() => {
    fail(new Error(`${name} is not done after ${LIMIT / 1000} s. Waiting for ${JSON.stringify([...waiting.values()].map(one => one.what))}`));
  }, LIMIT)));
  try {
    const t = await Promise.race([begin({ isReal, settings }), tooLate]);
    if (isStarting) {
      isStarting = false;
      console.log(`       while it started: ${JSON.stringify(await starting)}`);
    }
    await Promise.race([test(t).catch(error => ok(error.message ?? String(error), false)), tooLate]);
    await Promise.race([endTest(), tooLate]);
  } catch (error) {
    // One that is still running would disturb the next one.
    ok(error.message ?? String(error), false);
    if (name !== names.at(-1)) console.log(`NOT RUN: what comes after ${name}`);
    break;
  } finally {
    clearTimeout(late);
    console.log(`${name}: ${failed - before} failed, ${((Date.now() - began) / 1000).toFixed(1)} s`);
  }
}
await finish();
