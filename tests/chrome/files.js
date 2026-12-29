// Files of the disk and PDFs in a window, for calls without `tab`. The application only
// finds the Chrome of this run.
import fs from 'node:fs';
import os from 'node:os';
import path from 'node:path';
import { pathToFileURL } from 'node:url';

export const isReal = true;
/** For this run only. Nothing is written to the settings. With `--windows` its window is used as well. */
export const settings = ['-allowImages', 'YES', '--windows'];

const VIEWER = 'chrome-extension://mhjfbmdgcfjbbpaeojofohoefgiehjai/index.html';
const PAGES = {
  'one.html': `<title>One</title><p>text of one<p id="out">0<p><button onclick="out.textContent++">Weiter</button>
    <button onclick="out.textContent = 'gone'">Delete</button> <label>City <input id="city"></label> <a href="other.html">Next</a><p style="height: 3000px">`,
  'other.html': '<title>Other</title><p>text of other',
  'frame.html': '<title>Frame</title><p>text around<p><iframe src="other.html"></iframe>',
};

export default async t => {
  const { agent, devtools, ok, page, site, sleep, until, user } = t;
  const folder = fs.realpathSync(fs.mkdtempSync(path.join(os.tmpdir(), 'cu-files-')));
  try {
    for (const [name, text] of Object.entries(PAGES)) fs.writeFileSync(path.join(folder, name), text);
    fs.copyFileSync(path.join(import.meta.dirname, 'pages/paper.pdf'), path.join(folder, 'paper.pdf'));
    const file = name => pathToFileURL(path.join(folder, name)).href;
    const chromeToo = [['“Google Chrome” uygulamasını', true], ['use “Google Chrome”', true]];
    const says = (...all) => agent.say(...all, ...chromeToo);
    const session = await page(user);
    const show = async url => {
      await devtools('Page.navigate', { url }, session);
      await until(`${url} is there`, () => page(user, 'document.readyState === "complete"').catch(() => false));
      await sleep(300);
    };
    /** One call for the window, and what the user was asked meanwhile. */
    const call = async (steps, more = {}) => {
      const before = agent.asked().length;
      const result = await agent.call(steps ? 'do' : 'look', { ...(steps && { steps }), ...more });
      return { result, all: JSON.stringify(result), asked: agent.asked().slice(before) };
    };
    const look = more => call(null, more);
    const isClosed = r => /shows no page of the web, no file and no new tab/.test(r.result.error) && !r.asked.some(one => !one.includes('“Google Chrome”'));

    // A file.
    await show(`${file('one.html')}?q=1#part`);
    says();
    const no = await look();
    ok('a file is not read without a yes', no.result.error === 'The user did not allow this file.' && !no.all.includes('one.html'), no);
    ok('the question names it and its folder', no.asked.at(-1).includes('“one.html”') && no.asked.at(-1).includes(`\n${folder}/\n`), no.asked);
    says(['“one.html”', true]);
    const yes = await look();
    ok('with a yes it is read', yes.asked.length === 1 && yes.all.includes('text of one') && yes.result.url.startsWith('file:///'), yes);
    says();
    const steps = [{ press: 'Weiter' }, { fill: { City: 'Ada' } }, { scroll: [400, 400, 5] }];
    const done = await call(steps);
    const now = await page(user, '[out.textContent, city.value]');
    ok('it is pressed and filled, and asked for only once', !done.asked.length && !done.result.error && now.join() === '1,Ada', done, now);
    const isScrolled = await until('it is scrolled', () => page(user, 'scrollY > 0')).catch(() => false);
    ok('and scrolled', isScrolled, await page(user, '[scrollY, innerHeight, document.hidden]'));
    await page(user, 'scrollTo(0, 0)');
    const risky = await call([{ press: 'Delete' }]);
    ok('a risky press is still asked about', risky.asked.length === 1 && risky.asked[0].includes('“Google Chrome”') && /not allow/.test(risky.result.error)
      && (await page(user, 'out.textContent')) === '1', risky);
    const seen = await look({ image: true });
    ok('there is a picture of it', !!seen.result.picture, seen.result.image_error);

    // From there to another one.
    const next = await call([{ press: 'Next' }]);
    await until('the other one is there', () => page(user, 'document.title === "Other"'));
    ok('behind a link to another file nothing is told', !next.asked.length && !next.all.includes('text of other') && !next.all.includes('other.html'), next);
    const other = await look();
    ok('that one is a question of its own', other.asked.length === 1 && other.asked[0].includes('“other.html”') && /not allow this file/.test(other.result.error), other);
    await show(file('frame.html'));
    says(['“frame.html”', true]);
    const frame = await look();
    ok('a frame with another file is not read', frame.all.includes('text around') && !frame.all.includes('text of other') && frame.result.frames_not_read?.join() === 'file', frame);
    await show(file(''));
    says();
    const list = await look();
    ok('so is the folder', list.asked.length === 1 && list.asked[0].includes(`“${path.basename(folder)}”`) && /not allow this folder/.test(list.result.error) && !list.all.includes('paper'), list);

    // PDFs of the disk and of a site.
    const reads = async () => {
      let r;
      await until('the PDF is read', async () => (r = await look()).result.error || r.all.includes('Invoice 4711'), 10_000).catch(() => {});
      return r;
    };
    for (const [what, url, name] of [['disk', file('paper.pdf'), 'paper.pdf'], ['web', `${site}/paper.pdf`, site]]) {
      await show(url);
      says();
      const refused = await look();
      ok(`a PDF of the ${what} is asked for as “${name}”`, refused.asked.length === 1 && refused.asked[0].includes(`“${name}”`) && /not allow/.test(refused.result.error), refused);
      says([`“${name}”`, true]);
      const read = await reads();
      ok('and read then', read.all.includes('Invoice 4711') && !read.result.frames_not_read, read);
      says();
      const zoom = () => look().then(r => /Zoom level \[TextField\] = "(\d+)%/.exec(r.result.controls?.join('\n'))?.[1]);
      const before = Number(await zoom());
      const pressed = await call([{ press: 'Zoom in' }]);
      const after = await until('it is larger', async () => Number(await zoom()) > before).catch(() => false);
      ok('its viewer is used', !pressed.result.error && !pressed.asked.length && after, before, pressed);
      const picture = await look({ image: true });
      ok('there is a picture of it', !!picture.result.picture, picture.result.image_error);
    }
    await show(`${site}/user.html`);
    await page(user, `void fetch('/paper.pdf').then(r => r.blob()).then(made => (location.href = URL.createObjectURL(made)))`);
    await until('the page has gone on', () => page(user, 'location.protocol === "blob:"').catch(() => false));
    const made = await reads();
    ok('a PDF that a site has made counts as that site', !made.asked.length && made.result.url?.startsWith(`blob:${site}/`) && made.all.includes('Invoice 4711'), made);

    // Out of view none of its sheets has a place, and nothing more of it comes.
    await show(`${site}/user.html`);
    await page(user, `void (document.body.innerHTML = '<p>around<div id="above"></div><iframe src="/paper.pdf" style="width:800px;height:500px"></iframe>')`);
    const framed = await reads();
    ok('a PDF in a frame is read', framed.all.includes('Invoice 4711') && !framed.result.note, framed);
    await page(user, `void (above.style.height = '3000px')`);
    await sleep(700);
    await look();
    const below = await look();
    ok('and is not waited for once it is out of view', below.all.includes('Invoice 4711') && !below.result.note, below);

    for (const url of [VIEWER, `${VIEWER}?${file('paper.pdf')}`, `view-source:${file('one.html')}`, 'chrome://version/']) {
      await devtools('Page.navigate', { url }, session);
      await sleep(700);
      const closed = await look();
      ok(`closed as before: ${url.slice(0, 24)}`, isClosed(closed), closed);
    }
  } finally {
    fs.rmSync(folder, { recursive: true, force: true });
  }
};
