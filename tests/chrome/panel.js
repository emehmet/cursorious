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
  // More than one look can read, as in many a folder for downloads.
  fs.mkdirSync(path.join(folder, 'inner/many/deeper'), { recursive: true });
  const nth = i => `file-${String(i).padStart(4, '0')}.txt`;
  for (let i = 1; i <= 1200; i++) fs.writeFileSync(path.join(folder, 'inner/many', nth(i)), `text of inner/many/${nth(i)}`);
  fs.writeFileSync(path.join(folder, 'inner/many/deeper/four.txt'), 'text of inner/many/deeper/four.txt');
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
    return { error: result.error, question: result.question, texts, controls: result.controls ?? [], asked: agent.asked().slice(before), left: result.rows_left_out, ms: result.ms };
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
      // They do not reach it there, so the user is asked for the front, and says no here.
      const isRefused = /needs the window in front.*It was not sent/.test(result.error) && result.asked.length === 1;
      if (isRefused) refused++;
      ok(`${what} behind other windows needs a yes for the front`, isRefused, result);
    }
  }
  ok('that was seen at least once', refused);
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

  // In a folder with many files. The panel begins where the last file was.
  says();
  await again();
  await lists('many');
  const files = r => r.texts.filter(one => one.startsWith('file-'));
  const brief = r => ({ ...r, texts: r.texts.length, controls: r.controls.length, files: files(r).slice(0, 3) });
  const large = await call({ double_click: 'many' });
  const listed = await until('its files are listed', async () => files(await call()).length, 8000).catch(() => 0);
  let began = Date.now();
  const top = await call();
  const took = Date.now() - began;
  ok('of a large folder those in view are told, and how many more there are', quiet(large) && listed && files(top).length && files(top).length + top.left > 1190, brief(large), brief(top));
  ok('and that is quick', took < 2000, took, top.ms);
  const side = top.texts.find(one => /^(Applications|Uygulamalar)$/.test(one));
  const hasLeft = async isGone => until('the other folder', async () => !files(await call()).length === isGone, 8000).then(() => true, () => false);
  const beside = await call({ press: side });
  ok('a name at the side is pressed there', side && quiet(beside) && await hasLeft(true), side, brief(beside));
  const back = await call({ press: top.controls.find(one => /^back\b/i.test(one)) ?? 'back' });
  ok('and the way back', quiet(back) && await hasLeft(false), top.controls, brief(back));

  // One that is not in view, and stays chosen when it is out of view again.
  const middle = [600, 601, 602].map(nth).filter(name => !top.texts.includes(name));
  began = Date.now();
  const far = await call({ press: middle[0] });
  ok('a file out of view is chosen by its name', quiet(far) && far.texts.includes(middle[0]), Date.now() - began, brief(far));
  console.log('      ', `a look took ${took} ms, a file out of view ${Date.now() - began} ms`);
  const up = await call({ scroll: [600, 300, -2000] });
  ok('the list is scrolled', quiet(up) && !up.texts.includes(middle[0]) && files(up).length, brief(up));
  const open = up.controls.find(one => /^(Open|Aç)$/.test(one)) ?? 'Open';
  const hidden = await call({ press: open });
  ok('the question names the file that is out of view', names(hidden, middle[0]) && hidden.asked[0].includes('/inner/many/') && /not allow this file/.test(hidden.error), brief(hidden));
  ok('and with a no it does not arrive', (await got()) === null, await got());

  says([`“${middle[1]}”`, true]);
  const twice = await call({ double_click: middle[1] });
  ok('a double click gives a file out of view', twice.asked.length === 1 && twice.asked[0].includes(middle[1]) && !twice.error && await arrives(`inner/many/${middle[1]}`), brief(twice), await got());
  says();
  await again();
  await until('its files are listed', async () => files(await call()).length, 8000).catch(() => 0);
  const deeper = await call({ double_click: 'deeper' });
  ok('a folder in it is opened', quiet(deeper) && await lists('four.txt'), brief(deeper));

  // The question names the page of the window, so that has to be the one that gets the
  // file: with another tab in front there is no panel.
  says([`“${otherSite}”`, true]);
  const tab = await inWorker(`chrome.tabs.create({ url: '${otherSite}/other.html', active: true }).then(t => t.id)`);
  await sleep(500);
  const away = await call();
  ok('the panel is not shown over the page of another site', away.texts.includes('Another page') && !away.controls.some(one => /^(Open|Aç)/.test(one)), away);
  await inWorker(`chrome.tabs.remove(${tab}).then(() => true)`);
};
