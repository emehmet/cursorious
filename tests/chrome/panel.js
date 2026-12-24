// The panel in which files are chosen for a page, for calls without `tab`: the user is
// asked before the page gets one. The application only finds the Chrome of this run.
import fs from 'node:fs';
import os from 'node:os';
import path from 'node:path';

const folder = fs.realpathSync(fs.mkdtempSync(path.join(os.tmpdir(), 'cu-panel-')));
process.on('exit', () => fs.rmSync(folder, { recursive: true, force: true }));

export const isReal = true;
/** For this run only. */
export const settings = ['--windows'];
/** Where the panel begins. The folder of the user is nothing for a test. */
export const preferences = { selectfile: { last_directory: folder } };

export default async t => {
  const { agent, devtools, inWorker, isInFront, ok, otherSite, page, site, sleep, until, user } = t;
  fs.mkdirSync(path.join(folder, 'inner'));
  for (const name of ['one.txt', 'two.txt', 'inner/three.txt']) fs.writeFileSync(path.join(folder, name), `text of ${name}`);
  const says = (...all) => agent.say(...all, ['“Google Chrome” uygulamasını', true], ['use “Google Chrome”', true]);
  const session = await page(user);
  await devtools('Page.navigate', { url: `${site}/files.html` }, session);
  await until('the page is there', () => page(user, 'document.title === "Upload" && document.readyState === "complete"').catch(() => false));
  await sleep(300);
  /** One call for the window, and what the user was asked meanwhile. */
  const call = async step => {
    const before = agent.asked().length;
    const result = await agent.call(step ? 'do' : 'look', step ? { steps: [step] } : {});
    const texts = result.texts ?? [];
    return { error: result.error, question: result.question, texts, controls: result.controls ?? [], asked: agent.asked().slice(before) };
  };
  /** What the page has got. */
  const got = async () => (await page(user, 'window.got ?? null'))?.join() ?? null;
  const arrives = name => until('the file', got).then(all => all === `${path.basename(name)},text of ${name}`, () => false);
  const lists = name => until(`${name} is listed`, async () => (await call()).texts.includes(name), 8000).then(() => true, () => false);
  /** A question for a file: it names that one, its folder and the site. */
  const names = (r, name) => r.asked.length === 1 && [`“${name}”`, path.basename(folder), site].every(part => r.asked[0].includes(part));
  const quiet = r => !r.error && !r.question && !r.asked.length;

  says([`“${site}”`, true]);
  const field = (await call()).controls.find(one => one.startsWith('Paper:'));
  const opened = await call({ press: field });
  ok('the panel is read, and asks nothing', quiet(opened) && await lists('one.txt'), opened, await call());

  // Behind other windows a key would be lost, or go to the page. This Chrome may come to
  // the front for a moment, and there the panel takes keys, but gives no file without a yes.
  // No text with a slash: that opens the sheet for a folder. What the keys choose there is
  // replaced by the press after them.
  says();
  const watched = async step => {
    const seen = new Set([await isInFront()]);
    let isOver = false;
    const work = call(step).finally(() => (isOver = true));
    while (!isOver) seen.add((await Promise.all([isInFront(), sleep(50)]))[0]);
    const result = await work;
    seen.add(await isInFront());
    return { result, seen };
  };
  let refused = 0;
  for (const step of [{ key: 'down' }, { type: 'two' }, { key: 'return' }]) {
    const what = Object.entries(step)[0].join(' ');
    let { result, seen } = await watched(step);
    for (let i = 1; i < 3 && seen.size > 1; i++) ({ result, seen } = await watched(step));
    if (seen.size > 1) {
      console.log('NOT MEASURED', what, 'as this Chrome came to the front or left it each time');
    } else if (seen.has(true)) {
      await sleep(300);
      ok(`${what} in front gives no file without a yes`, (await got()) === null, result, await got());
    } else {
      const isRefused = /keys do not reach/.test(result.error) && !result.asked.length;
      if (isRefused) refused++;
      ok(`${what} behind other windows is told to do nothing`, isRefused, result);
    }
  }
  ok('keys were refused behind other windows at least once', refused);
  ok('and no file has arrived by them', (await got()) === null, await got());

  const chosen = await call({ press: 'one.txt' });
  const button = (await call()).controls.find(one => /^(Open|Aç)$/.test(one));
  ok('a file is chosen in the list, and asks nothing', quiet(chosen) && button, chosen, await call());
  for (const [what, step, name] of [['the button', { press: button ?? 'Open' }, 'one.txt'], ['a click on the button', { click: button ?? 'Open' }, 'one.txt'], ['a double click', { double_click: 'two.txt' }, 'two.txt']]) {
    const no = await call(step);
    ok(`${what} is asked about`, names(no, name) && /not allow this file/.test(no.error), no);
    await sleep(300);
    ok('with a no nothing arrives, and the panel stays', (await got()) === null && await lists('two.txt'), await got());
  }
  says(['“one.txt”', true]);
  const yes = await call({ press: button ?? 'Open' });
  ok('with a yes it arrives', names(yes, 'one.txt') && !yes.error && await arrives('one.txt'), yes, await got());

  // Two clicks give what they hit, whatever is chosen.
  says(['“two.txt”', true]);
  const again = async () => {
    await page(user, 'window.got = null');
    return call({ press: (await call()).controls.find(one => one.startsWith('Paper:')) });
  };
  await again();
  await lists('one.txt');
  await call({ press: 'one.txt' });
  const two = await call({ double_click: 'two.txt' });
  ok('a double click gives exactly the file it hits', names(two, 'two.txt') && !two.asked[0].includes('one.txt') && !two.error && await arrives('two.txt'), two, await got());

  // In a folder.
  says();
  await again();
  await lists('inner');
  const into = await call({ double_click: 'inner' });
  ok('a folder is opened, and asks nothing', quiet(into) && await lists('three.txt') && (await got()) === null, into);
  says(['“three.txt”', true]);
  const last = await call({ double_click: 'three.txt' });
  ok('with a yes a double click gives the file', names(last, 'three.txt') && !last.error && await arrives('inner/three.txt'), last, await got());

  // The question names the page of the window, so that has to be the one that gets the
  // file: with another tab in front there is no panel.
  says([`“${otherSite}”`, true]);
  await again();
  await lists('one.txt');
  const tab = await inWorker(`chrome.tabs.create({ url: '${otherSite}/other.html', active: true }).then(t => t.id)`);
  await sleep(500);
  const away = await call();
  ok('the panel is not shown over the page of another site', away.texts.includes('Another page') && !away.controls.some(one => /^(Open|Aç)/.test(one)), away);
  await inWorker(`chrome.tabs.remove(${tab}).then(() => true)`);
};
