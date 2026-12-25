// An agent works in a tab through the real application and the real extension.
import fs from 'node:fs';
import os from 'node:os';
import path from 'node:path';

export const isReal = true;
const folder = fs.realpathSync(fs.mkdtempSync(path.join(os.tmpdir(), 'cu-steps-')));
process.on('exit', () => fs.rmSync(folder, { recursive: true, force: true }));

export default async t => {
  const { agent, ok, page, site, otherSite, sleep, until, hits, inWorker, watching } = t;
  const watched = watching();
  const list = () => agent.call('look', { tab: 'list' });

  // Without an answer everything is a no.
  const no = await agent.call('do', { tab: 'new', url: `${site}/steps.html` });
  ok('without a yes no tab opens', /did not allow/.test(no.error) && (await inWorker('chrome.tabs.query({}).then(t => t.length)')) === 1, no);
  const chromeToo = [['“Google Chrome” uygulamasını', true], ['use “Google Chrome”', true]];
  const shop = [`“${site}”`, true];
  agent.say(...chromeToo, shop);
  const opened = await agent.call('do', { tab: 'new', url: `${site}/steps.html` });
  ok('a new tab is told once it is loaded', opened.title === 'Steps' && opened.controls?.includes('Bold'), opened);
  const tab = String(opened.tab);
  const mine = await inWorker(`chrome.tabs.query({ active: false }).then(tabs => tabs[0].id)`);
  const run = (...steps) => agent.call('do', { tab, steps });
  const js = expression => page(mine, expression);
  const out = () => js('document.getElementById("out").textContent');
  const begins = agent.asked().length;

  const filled = await run({ fill: { Name: 'Ada Löwe 😀', Day: '2026-12-23', Country: 'peru', Note: 'Hello there' } });
  const values = await js('["name", "day", "country"].map(id => [at(id).value, at(id).dataset.input, at(id).dataset.change])');
  const wanted = ['Ada Löwe 😀', '2026-12-23', 'pe'].map(value => [value, value, value]);
  ok('fields are filled and an option is chosen, and the page hears of it', JSON.stringify(values) === JSON.stringify(wanted) &&
    (await js('at("note").innerText.trim()')) === 'Hello there', filled.error, values);
  // A button beside the area has the same name, and Return would be told there.
  await js(`void document.body.insertAdjacentHTML('afterbegin', '<div id="lines"><button>Lines</button><textarea aria-label="Lines">old</textarea></div>')`);
  await js(`void (window.returns = 0, addEventListener('keydown', () => returns++, true))`);
  const several = await run({ fill: { Lines: 'one\n\ntwo', Note: 'first\nsecond' } });
  const lines = await js(`[document.querySelector('#lines textarea').value, at('note').innerText.trim(), returns]`);
  ok('several lines are filled in without a key', JSON.stringify(lines) === JSON.stringify(['one\n\ntwo', 'first\nsecond', 0]), several.error, lines);
  const single = await run({ fill: { Name: 'one\ntwo' } });
  ok('but not into a field with one line', /takes one line/.test(single.error) && (await js('at("name").value')) === 'Ada Löwe 😀', single.error);
  await js(`void document.getElementById('lines').remove()`);
  const long = 'All of this goes there. '.repeat(20);
  const typed = await run({ fill: { Name: '' } }, { press: 'Name' }, { type: long }, { key: 'cmd+a' }, { key: 'backspace' }, { type: 'Eva' }, { key: 'shift+left' }, { type: 'e' });
  ok('text is typed and edited with keys', (await js('at("name").value')) === 'Eve', typed.error, await js('at("name").value'));

  const pressed = await run({ press: ['Bold', 'Low'] }, { double_click: 'Twice' }, { hover: 'Rest here' }, { wait_ms: 50 });
  ok('buttons are pressed, also far below', (await out()) === 'Did bold true, low true, twice true, hover', pressed.error, await out());
  // A list with a menu of its own, and one place that has none.
  await js(`void document.body.insertAdjacentHTML('afterbegin', '<div id="rows"><button id="row">Row</button><a id="link" href="/other.html">Elsewhere</a><p id="bare">Bare</p></div>')`);
  await js(`void (window.clicks = [], ['click', 'contextmenu'].forEach(type => at('row').addEventListener(type, e => clicks.push([type, e.button, e.metaKey, e.shiftKey, e.isTrusted].join()))))`);
  const clicked = await run({ cmd_click: 'Row' }, { shift_click: 'Row' }, { right_click: 'Row' }, { click: 'Row' });
  const clicks = await js('clicks');
  ok('a click with cmd, with shift and with the right button arrive as such', !clicked.error &&
    JSON.stringify(clicks) === JSON.stringify(['click,0,true,false,true', 'click,0,false,true,true', 'contextmenu,2,false,false,true', 'click,0,false,false,true']), clicked.error, clicks);
  const bare = await run({ right_click: 'Bare' }, { press: 'Bold' });
  ok('no menu of Chrome opens, and the next press arrives', !bare.error && (await out()).endsWith('bold true'), bare.error, await out());
  // Many pages open no menu of their own for a click that somebody has prevented.
  await js(`void (window.own = [], at('row').addEventListener('contextmenu', e => { own.push(e.defaultPrevented); e.preventDefault(); own.push(e.defaultPrevented); }))`);
  const own = await run({ right_click: 'Row' });
  ok('the page opens its own menu', !own.error && String(await js('own')) === 'false,true', own.error, await js('own'));
  // It becomes a link only under the pointer.
  await js(`void (at('rows').insertAdjacentHTML('beforeend', '<a id="late" role="button" tabindex="0">Late</a>'), window.lates = [],
    at('late').addEventListener('mousedown', e => { e.currentTarget.href = '/other.html'; }), at('late').addEventListener('click', e => lates.push(e.defaultPrevented)))`);
  const tabsBefore = (await agent.call('look', { tab: 'list' })).tabs?.length;
  const linked = await run({ cmd_click: 'Late' }, { shift_click: 'Late' }, { wait_ms: 300 });
  ok('what becomes a link under the pointer opens no tab either', String(await js('lates')).startsWith('false') &&
    (await agent.call('look', { tab: 'list' })).tabs?.length === tabsBefore, linked.error, await js("lates"));
  await js(`at('late').remove()`);
  const leads = await run({ cmd_click: 'Elsewhere' });
  ok('a link is not opened in another tab', /leads to another page/.test(leads.error), leads);
  await js(`void (at('rows').remove(), log.length = 0)`);
  const box = await js('(() => { at("box").scrollIntoView({ block: "center" }); const r = at("box").getBoundingClientRect(); return [r.x + 20, r.y + 20, 5]; })()');
  const scrolled = await run({ scroll: box }, { wait_ms: 200 });
  ok('scrolling works at a point', (await js('at("box").scrollTop')) > 0, scrolled.error);
  const waited = await run({ press: 'Later' }, { wait_text: 'all is there' });
  ok('a text that comes later is waited for', waited.title === 'Came later', waited);
  ok('nothing of this was asked', agent.asked().length === begins, agent.asked().slice(begins));

  // What a user may refuse, and what changes meanwhile.
  await js('void (log.length = 0, at("out").textContent = "")');
  const refused = await run({ press: 'Bold' }, { press: 'Sil#1' }, { press: 'Low' });
  ok('a refused press does not happen, and what comes after it neither', /^Step 2 of 3 failed: The user did not allow this action\. Step 1 ran\./.test(refused.error) &&
    (await out()) === 'Did bold true' && agent.asked().at(-1).includes('press “Sil”'), refused, await out());
  agent.say(...chromeToo, shop, ['press “Sil”', true, 700], ['press “Remove draft”', true, 700]);
  const changing = async (what, name, change) => {
    const count = agent.asked().length;
    const acting = run({ press: name });
    await until('the question', () => agent.asked().length > count);
    await js(`void ${change}`);
    const { error } = await acting;
    ok(what, /changed meanwhile/.test(error) && (await out()) === 'Did bold true' && agent.asked().length === count + 1, error, await out());
  };
  await changing('one that renames itself during the question is not pressed', 'Sil#2', '(at("renamed").textContent = "Delete everything")');
  await changing('nor one that is replaced', 'Remove draft', '(at("swapped").outerHTML = at("swapped").outerHTML)');
  await js('void (at("swapped").onclick = () => say("swapped"))');
  await changing('nor one that something is laid over', 'Remove draft', '(document.body.append(Object.assign(document.createElement("div"), { id: "cover", style: "position:fixed;inset:0" })))');
  await js('void at("cover").remove()');
  const allowed = await run({ press: 'Sil' });
  ok('with a yes it is pressed', (await out()) === 'Did bold true, delete true', allowed.error, await out());

  const secret = await run({ fill: { Password: 'geheim' } });
  ok('a password is left to the user', /left to the user/.test(secret.error) && !secret.error.includes('geheim') && (await js('at("password").value')) === '', secret);
  for (const [name, says] of [['Country', /Use fill/], ['Day', /Use fill/]]) {
    const { error } = await run({ press: name });
    ok(`nothing of macOS opens for ${name}`, says.test(error), error);
  }

  // Files, for a field and for a button that asks with a hidden one.
  fs.writeFileSync(path.join(folder, 'one.txt'), 'text of one');
  fs.writeFileSync(path.join(folder, 'two.txt'), 'text of two');
  const paths = ['one.txt', 'two.txt'].map(name => path.join(folder, name));
  await js(`void document.body.insertAdjacentHTML('afterbegin', '<div id="up"><button id="add">Add</button></div>')`);
  await js(`void (at('add').onclick = () => { const i = Object.assign(document.createElement('input'), { type: 'file', multiple: true }); i.onchange = () => take(i); i.click(); })`);
  await js(`void (window.take = async i => (window.got = (await Promise.all([...i.files].map(f => f.text()))).join()), at('file').onchange = () => take(at('file')))`);
  const got = () => until('the files', () => js('window.got ?? null'), 2000).catch(() => null);
  agent.say(['one.txt', false], ...chromeToo, shop);
  const kept0 = await run({ press: 'File' }, { files: [paths[0]] });
  ok('without a yes a page gets no file', /did not allow this file/.test(kept0.error) && agent.asked().at(-1).includes('“one.txt”') && (await js('at("file").files.length')) === 0, kept0);
  agent.say(['one.txt', true], ...chromeToo, shop);
  const gave = await run({ press: 'File' }, { files: [paths[0]] });
  ok('with it the field has the file', (await got()) === 'text of one' && !gave.error && !gave.page_said, gave, await js('window.got ?? null'));
  await js('void delete window.got');
  const asks = await run({ press: 'Add' });
  ok('a page that asks for files is told', /Give them with/.test(asks.page_said?.join()), asks);
  const both = await run({ files: paths });
  ok('and gets them also in the next call', (await got()) === 'text of one,text of two' && !both.error, both);
  await js(`void at('up').remove()`);
  agent.say(...chromeToo, shop);

  // A frame of another site.
  const paid = () => agent.call('look', { tab });
  const before = await paid();
  ok('a frame of another site is only named', !JSON.stringify(before).includes('Öde') && before.frames_not_read?.[0] === otherSite, before);
  await js('void at("shop").scrollIntoView({ block: "center" })');
  await sleep(100);
  const place = await js('(() => { const r = at("shop").getBoundingClientRect(); return [r.x + 60, r.y + 60]; })()');
  const kept = await run({ click: place });
  ok('nothing is pressed there without a yes for its site', kept.error?.includes(`did not allow ${otherSite}`), kept);
  agent.say(...chromeToo, shop, [`“${otherSite}”`, true]);
  const pay = await run({ click: place });
  ok('nor a payment without its own', /did not allow this action/.test(pay.error) && agent.asked().at(-1).includes('press “Öde”') &&
    pay.error.includes('Total 12.50') && !pay.error.includes('paid localhost'), pay);
  agent.say(...chromeToo, shop, ['press “Öde”', true]);
  const done = await run({ press: 'Öde' });
  ok('with both it is paid', done.texts?.includes('paid localhost true'), done);

  // Other pages.
  const searched = await run({ fill: { Search: 'ada' } }, { key: 'return' }, { wait_ms: 100 });
  ok('return in a search is not asked', searched.url === `${site}/steps.html?q=ada`, searched);
  const late = await run({ press: 'Away soon' });
  ok('a page that comes a little later belongs to the call', late.title === 'Other' && late.url === `${otherSite}/other.html`, late);
  const count = agent.asked().length;
  const went = await run({ go: `${site}/steps.html?go` }, { press: 'Bold' });
  ok('go opens another page in a tab of its own', went.texts?.includes('Did bold true') && agent.asked().length === count, went);
  const logout = await run({ go: `${site}/logout` });
  ok('an address that signs out is asked for', /did not allow/.test(logout.error) && !hits.some(hit => hit.includes('logout')), logout);

  // Its own tab goes, unless something would be lost or the user looks at it.
  await js(`void (window.onbeforeunload = e => e.preventDefault())`);
  await run({ press: 'Bold' });
  const close = { close_tab: true };
  const isOpen = () => inWorker(`chrome.tabs.get(${mine}).then(() => true, () => false)`);
  const unsaved = await run(close);
  ok('a tab with something unsaved is not closed', /not saved/.test(unsaved.error) && (await isOpen()), unsaved);
  await js(`void (window.onbeforeunload = null)`);
  const second = String((await agent.call('do', { tab: 'new', url: `${site}/steps.html?second` })).tab);
  const closed = await agent.call('do', { tab: second, steps: [close] });
  ok('a tab of its own is closed', closed.closed_tab === Number(second) && !(await list()).tabs.some(one => String(one[0]) === second), closed);

  // The user's own tab.
  const all = await list();
  const theirs = String(all.tabs.find(one => String(one[0]) !== tab)[0]);
  const user = steps => agent.call('do', { tab: theirs, steps });
  const wait = await user([{ wait_ms: 1 }]);
  ok('a tab of the user needs a yes', /did not allow work/.test(wait.error), wait);
  agent.say(...chromeToo, shop, ['in your tab', true], ['senin', true]);
  const stays = await user([close]);
  ok('a tab of the user is never closed', /Leave it to the user/.test(stays.error), stays);
  const left = await user([{ go: `${site}/other.html` }]);
  ok('and leaving it another one', /did not allow this action/.test(left.error) && /leave “The user's tab” and open/.test(agent.asked().at(-1)), left);
  const seen = await watched();
  ok('the tab of the user was shown all the time, and Chrome did not come to the front', seen.looks > 20 && !seen.inFront && !seen.notShown, seen);
};
