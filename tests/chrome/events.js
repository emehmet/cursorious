// What a page wants while the agent works in it, and what the user sees of it.
import fs from 'node:fs';

export const isReal = true;

export default async t => {
  const { agent, devtools, downloads, giveBack, hits, inWorker, isUserShown, ok, otherSite, page, place, site, sleep, until, watching, windows } = t;
  const chromeToo = [['“Google Chrome” uygulamasını', true], ['use “Google Chrome”', true]];
  const shop = [`“${site}”`, true];
  /** A question of the page, whatever the language of this Mac. */
  const asks = [[`“${site}” asks`], [`“${site}” soruyor`]];
  const says = (...all) => agent.say(...all, ...chromeToo);
  const byPage = (answer, after) => asks.map(([part]) => [part, answer, after]);
  says(shop);
  const opened = await agent.call('do', { tab: 'new', url: `${site}/wants.html` });
  const tab = String(opened.tab);
  const ids = () => inWorker('chrome.tabs.query({}).then(all => all.map(t => t.id))');
  const mine = (await ids()).find(id => id !== t.user);
  const js = expression => page(mine, expression);
  const out = () => js('document.getElementById("out").textContent');
  const run = (...steps) => agent.call('do', { tab, steps });

  /** One call. Nothing of it may come in front of the user. */
  const quiet = async (what, steps, check) => {
    const before = { asked: agent.asked().length, tabs: await ids(), windows: (await windows()).length };
    const end = watching();
    const result = await run(...steps);
    await sleep(300);
    const seen = await end();
    const said = result.page_said?.join('\n') ?? '';
    const got = {
      result, said, asked: agent.asked().slice(before.asked), out: await out().catch(() => null),
      tabs: (await ids()).filter(id => !before.tabs.includes(id)), windows: (await windows()).length - before.windows,
    };
    ok(what, check(got) && !seen.inFront && !seen.notShown && got.windows <= 0, got, seen);
    return got;
  };
  const from = `A page from ${site} has`;

  await quiet('a message is closed and told', [{ press: 'Notice' }], r => r.out === 'notice undefined' && !r.asked.length &&
    r.said === `${from} shown a message, which was closed: “Saved 'now'”.`);
  await quiet('its secrets are not', [{ press: 'Told' }], r => r.out === 'told undefined' && r.said.endsWith('“It is [hidden]”.') &&
    !JSON.stringify(r.result).includes('hunter'));
  await quiet('a question for a text is cancelled', [{ press: 'Words' }], r => r.out === 'words null' && !r.asked.length && /cancelled/.test(r.said));
  says(...byPage(false), shop);
  await quiet('a question of the page with a no', [{ press: 'Query' }], r => r.out === 'query false' && r.asked.length === 1 &&
    r.asked[0].includes("“Sure 'now'?”") && r.said.includes('has not said yes'));
  says(...byPage(true, 1000), shop);
  await quiet('and with a yes, that comes a second later', [{ press: 'Query' }], r => r.out === 'query true' && r.asked.length === 1 && r.said.includes('the user has said yes'));
  // The user is faster in the tab itself.
  says(...byPage(false, 5000), shop);
  devtools('Page.enable', {}, await page(mine));
  const askedBefore = agent.asked().length;
  const faster = until('the dialog', () => agent.asked().at(-1)?.includes('Sure') && agent.asked().length > askedBefore).then(async () =>
    devtools('Page.handleJavaScriptDialog', { accept: true }, await page(mine)));
  await quiet('an answer in the tab counts', [{ press: 'Query' }], r => r.out === 'query true' && r.asked.length === 1 && r.said.includes('the user has said yes'));
  await faster;
  says(...byPage(false), shop);
  await quiet('thirty questions are asked once', [{ press: 'Storm' }], r => r.out === 'storm 0' && r.asked.length === 1 && /29 more questions/.test(r.said));
  says(shop);
  await quiet('no panel opens for a file', [{ press: 'Pick' }], r => /Only the user can choose files/.test(r.said));
  await quiet('nor for a script that asks for one', [{ press: 'Picker' }], r => r.out === 'picker AbortError' && /Only the user can choose files/.test(r.said));
  // Chrome tells the user of it in a bubble of its own.
  await quiet('a download is told', [{ press: 'Export' }, { wait_ms: 200 }], r => (r.windows = 0) || r.said === `A download from ${site} has started: “report.txt”.`);
  ok('and is there', fs.existsSync(`${downloads}/report.txt`));
  await quiet('a calendar stays closed', [{ press: 'Day' }], r => /Use fill/.test(r.result.error));

  // New tabs.
  const near = await quiet('a new tab of an allowed site opens behind', [{ press: 'Near' }], r => r.tabs.length === 1 && !r.asked.length &&
    r.said.startsWith(`The page has opened “${site}/other.html?near” in the new tab `));
  const number = /new tab (\d+)\./.exec(near.said)?.[1];
  // Without a number this would be about a window.
  if (!number) throw new Error('there is no new tab');
  const look = await agent.call('look', { tab: number });
  ok('and can be worked in', look.title === 'Other' && look.url === `${site}/other.html?near`, look);
  await quiet('one that document.open wants too', [{ press: 'Written tab' }], r => r.tabs.length === 1 && r.said.includes('/other.html?written” in the new tab'));
  const refused = await quiet('a new site is asked for with its whole address', [{ press: 'Far' }], r => !r.tabs.length && r.asked.length === 1 &&
    r.asked[0].includes(`${otherSite}/other.html?far=${'1234567890'.repeat(9)}&end`) && r.said.includes(`wanted to open ${otherSite} in a new tab`));
  ok('without a yes it hears nothing', !hits.some(hit => hit.startsWith('localhost/')) && !refused.said.includes('far='), hits);
  says(shop, [`“${otherSite}”`, true]);
  await quiet('with a yes it opens', [{ press: 'Far' }], r => r.tabs.length === 1 && r.said.includes('&end” in the new tab'));
  says(shop, ['press “Form”', true]);
  for (const [what, name, part] of [
    ['a form is only named', 'Form', 'It would send a form there.'], ['a window too', 'Window', 'Sign-in windows are left to the user.'],
    ['and an empty one', 'Empty', 'Sign-in windows are left to the user.'], ['and a letter', 'Letter', '“mailto:”'],
  ]) await quiet(what, [{ press: name }], r => !r.tabs.length && r.asked.length === (name === 'Form' ? 1 : 0) && r.said.includes(part) && !r.said.includes('ada@'));

  // The agent's tab comes up during a call.
  const waiting = run({ wait_ms: 1500 });
  await sleep(400);
  await inWorker(`chrome.tabs.update(${mine}, { active: true })`);
  await sleep(300);
  ok('a tab of the agent that comes up goes back', await isUserShown());
  await waiting;
  await giveBack();

  // Text that is not saved.
  await js('void (document.getElementById("text").value = "half")');
  const text = () => js('document.getElementById("text")?.value ?? null');
  says(...byPage(false), shop);
  const stays = await quiet('text that is not saved stays with a no', [{ press: 'Leave' }], r => r.asked.length === 1 &&
    r.asked[0].includes(`${site}/other.html?leave`) && /did not allow leaving it/.test(r.result.error));
  ok('and nothing is loaded', (await text()) === 'half' && !hits.some(hit => hit.includes('?leave')), stays);
  await quiet('go asks too', [{ go: `${site}/other.html?gone` }], r => r.asked.length === 1 && /did not allow leaving it/.test(r.result.error));
  says(...byPage(true), shop);
  await quiet('with a yes it is left', [{ press: 'Leave' }], r => r.asked.length === 1 && r.result.url === `${site}/other.html?leave`);
  // A tab of the user, whose page is older than the guard.
  const known = await ids();
  await devtools('Target.createTarget', { url: `${site}/wants.html?theirs`, background: true });
  const theirs = await until('their tab', async () => (await ids()).find(id => !known.includes(id)));
  const inTheirs = expression => page(theirs, expression);
  await until('it is loaded', () => inTheirs('document.title === "Wants" && document.readyState === "complete"').catch(() => false));
  await inTheirs('void (window.mark = 1, document.getElementById("text").value = "half")');
  const { tabs } = await agent.call('look', { tab: 'list' });
  const their = String(Math.max(...tabs.map(one => one[0])));
  const yes = [shop, ['in your tab', true], ['senin', true], ['leave “Wants” and open', true]];
  const inTab = async (...steps) => {
    const [asked, before] = [agent.asked().length, await ids()];
    const end = watching();
    const result = await agent.call('do', { tab: their, steps });
    await sleep(300);
    const seen = await end();
    return { result, asked: agent.asked().slice(asked), seen, isQuiet: !seen.inFront && !seen.notShown, tabs: (await ids()).filter(id => !before.includes(id)) };
  };
  says(...yes);
  const instead = await inTab({ go: `${site}/other.html?instead` });
  ok('from an older page go opens a new tab instead', instead.isQuiet && instead.tabs.length === 1 &&
    /opened in the new tab \d+ instead/.test(instead.result.error), instead);
  ok('and the text is still there', (await inTheirs('document.getElementById("text").value')) === 'half' && hits.includes('127.0.0.1/other.html?instead'));
  // A link there that the page handles itself, and then the same one as it is.
  await inTheirs(`void (window.left = 0, addEventListener('beforeunload', () => left++), document.getElementById('leave').onclick = event => event.preventDefault())`);
  says(...yes);
  const handled = await inTab({ press: 'Leave' });
  ok('a press tells no page that it is left when it is not', !handled.result.error && !handled.asked.length && handled.isQuiet && (await inTheirs('left')) === 0, handled, await inTheirs('left'));
  await inTheirs('void (document.getElementById("leave").onclick = null)');
  says(...byPage(false, 300), ...yes);
  const loaded = hits.length;
  const link = await inTab({ press: 'Leave' });
  ok('a link in an older page asks the user, and with a no the text stays', link.asked.length === 1 && /not saved|kaydedilmemiş/.test(link.asked[0]) &&
    /stays, as it holds text/.test(link.result.page_said?.join()) && (await inTheirs('window.mark')) === 1 && (await inTheirs('left')) === 1 &&
    (await inTheirs('document.getElementById("text").value')) === 'half' && hits.length === loaded, link, await inTheirs('left'), hits.slice(loaded));
  await giveBack();
  // Chrome asks itself only after an input.
  says(...byPage(false, 300), ...yes);
  const older = await inTab({ press: 'Text' }, { press: 'Again' });
  // Chrome brings that tab up, and itself. Here nothing puts the user's application
  // back, as the application does not watch the front in tests.
  ok('its own question before it is left goes to the user', older.asked.length === 1 && /not saved|kaydedilmemiş/.test(older.asked[0]) &&
    (await inTheirs('window.mark')) === 1 && (await inTheirs('document.getElementById("text").value')) === 'half', older);
  ok('and their tab is back at once', older.seen.notShown <= 2 && (await isUserShown()), older.seen);
  console.log(`       seen: ${JSON.stringify(older.seen)}`);
  await giveBack();

  // Between two calls.
  says(shop);
  await run({ go: `${site}/wants.html` }, { press: 'Late' });
  await until('the page goes on by itself', async () => (await out()) === 'late false');
  await until('the file is there', () => fs.existsSync(`${downloads}/late.txt`));
  const later = await agent.call('look', { tab });
  ok('what came between two calls is told by the next one', later.page_said?.length === 2 && /^Between two calls .*cancelled: “Later\?”/.test(later.page_said[0]) &&
    later.page_said[1].includes('“late.txt”'), later);
  ok('once', !(await agent.call('look', { tab })).page_said);

  // The user looks at the tab while the agent rests, and wants to choose a file.
  await inWorker(`chrome.tabs.update(${mine}, { active: true })`);
  await sleep(1000);
  // By their numbers, as another one, for example for the download, may close meanwhile.
  const there = (await windows()).map(([, , number]) => number);
  const isNew = async () => (await windows()).some(([, , number]) => !there.includes(number));
  const session = await page(mine);
  const at = await place(mine, '#own');
  for (const type of ['mousePressed', 'mouseReleased']) devtools('Input.dispatchMouseEvent', { type, ...at, button: 'left', clickCount: 1 }, session).catch(() => {});
  await until('the panel', isNew).then(
    () => ok('a click of the user opens the panel for files as always', true), e => ok(e.message, false));
  await inWorker(`chrome.tabs.remove(${mine})`).catch(() => {});
  await until('the panel is closed', async () => !(await isNew()));
  await giveBack();
};
