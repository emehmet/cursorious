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
  const { agent, devtools, ok, page, site, sleep, until, user } = t;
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

  // A key would be lost there, or go to the page.
  says();
  for (const step of [{ key: 'cmd+shift+g' }, { type: folder }, { key: 'return' }]) {
    const lost = await call(step);
    ok(`${Object.keys(step)[0]} behind other windows is told to do nothing`, /keys do not reach/.test(lost.error) && !lost.asked.length, lost);
  }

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

  // In a folder.
  says();
  await page(user, 'window.got = null');
  await call({ press: (await call()).controls.find(one => one.startsWith('Paper:')) });
  await lists('inner');
  const into = await call({ double_click: 'inner' });
  ok('a folder is opened, and asks nothing', quiet(into) && await lists('three.txt') && (await got()) === null, into);
  says(['“three.txt”', true]);
  const last = await call({ double_click: 'three.txt' });
  ok('with a yes a double click gives the file', names(last, 'three.txt') && !last.error && await arrives('inner/three.txt'), last, await got());
};
