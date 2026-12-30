// What nothing can bring into view is told so, and only that. And what the agent has
// already been told of a large page is not told again.
export const isReal = true;

export default async t => {
  const { agent, inWorker, ok, page, site } = t;
  agent.say(['“Google Chrome” uygulamasını', true], ['use “Google Chrome”', true], [`“${site}”`, true]);
  const opened = await agent.call('do', { tab: 'new', url: `${site}/closed.html` });
  const tab = String(opened.tab);
  const mine = await inWorker('chrome.tabs.query({ active: false }).then(tabs => tabs[0].id)');
  const js = expression => page(mine, expression);
  const run = (...steps) => agent.call('do', { tab, steps });

  const all = opened.controls ?? [];
  const isAway = name => all.some(one => one.startsWith(name) && one.includes('(out of reach)'));
  const open = ['Plain', 'Block link', 'Drawn link', 'Inside label', 'Label for', 'Far right', 'Scrolled past', 'Cut off below', 'Placed outside', 'In the corner', 'Cut to the side', 'Far below'];
  const closed = ['Slid out [', 'Slid out in a list', 'Moved out', 'Folded up', 'Narrow', 'Skip to content'];
  ok('all are told', [...open, ...closed].every(name => all.some(one => one.startsWith(name))), all, opened.error);
  ok('what can be reached has no mark', !open.some(isAway), open.filter(isAway));
  ok('and what cannot has one', closed.every(isAway), closed.filter(name => !isAway(name)));

  // The mark has to agree with what a press does.
  const wrong = [];
  for (const name of [...open, ...closed]) {
    const whole = all.find(one => one.startsWith(name));
    await js('void (at("out").textContent = "")');
    const { error } = await run({ press: whole });
    const arrived = (await js('at("out").textContent')) === whole.split(' [')[0];
    if (arrived === isAway(name) || !!error === arrived) wrong.push([whole, arrived, error?.slice(0, 160)]);
  }
  ok('a press reaches exactly those without it', !wrong.length, wrong);
  const no = await run({ press: 'Folded up' });
  ok('and says what to do', /part of the page that is closed/.test(no.error), no.error);
  await js('void (document.querySelector("nav div:nth-of-type(4)").style.height = "auto")');
  const now = await run({ press: 'Folded up' });
  ok('once it is open it can be pressed', !now.error && now.controls.includes('Folded up'), now.error, now.controls);

  const all40 = opened.controls.filter(one => one.startsWith('Show the way'));
  ok('equal buttons are one entry', JSON.stringify(all40) === '["Show the way#1 to #40"]', all40);
  const seen = [];
  for (const n of [40, 1, 20]) seen.push((await run({ press: `Show the way#${n}` }, { press: `Show the way#${n + (n < 40)}` })).title);
  ok('and a number stays the same one while the page scrolls', JSON.stringify(seen) === '["Way 40","Way 2","Way 21"]', seen);
  ok('a state is no part of the number', opened.controls.includes('Choose [CheckBox]#1 to #5 = "off"'), opened.controls);
  const two = await run({ press: 'Choose#1' }, { press: 'Choose [CheckBox]#2' });
  ok('so the next one is the next one', (await js('[...document.querySelectorAll("#boxes input")].map(e => +e.checked).join("")')) === '11000', two.error);
  const whole = await agent.call('look', { tab });
  ok('a look tells everything', whole.texts.length > 240 && !whole.texts_left_out, whole.texts.length);
  await js('void (document.querySelector("#table td").textContent = "Trip cancelled")');
  const some = await run({ press: 'Plain' });
  // The line at the top and the first cell of the table follow each other.
  ok('a step then only tells what is new, and where', JSON.stringify(some.texts_changed) === '[{"after":[],"new":["Plain","Trip cancelled"],"gone":["Show the way","Trip 0 at stop 0"]}]' &&
    !some.texts && /^239 texts/.test(some.texts_left_out), some.texts_changed, some.texts_left_out, some.texts?.length, some.error);
  await js('void (at("table").rows[70].cells[1].textContent = "late")');
  const row = await run({ press: 'Plain' });
  ok('with the row it is in', JSON.stringify(row.texts_changed) === '[{"after":["Trip 70 at stop 490"],"new":["late"],"gone":["22:15"]}]', row.texts_changed, row.texts?.length);
  const failed = await run({ press: 'Nowhere' });
  ok('so does a step that fails', failed.error.includes('texts_left_out') && !failed.error.includes('Trip 5 '), failed.error.length);
  await js('void at("table").tBodies[0].append(...[...at("table").rows].reverse())');
  const sorted = await run({ press: 'Plain' });
  ok('a table in another order is told as a whole', sorted.texts.length > 240 && !sorted.texts_left_out, sorted.texts?.length);
  // Pages that scroll otherwise. What was scrolled past is not out of reach.
  const lateOne = whole.controls.find(one => one.startsWith('Drawn late'));
  ok('what Chrome has not drawn yet has no mark', !lateOne || lateOne === 'Drawn late', lateOne);
  const plain = async () => (await agent.call('look', { tab })).controls.find(one => one.startsWith('Plain'));
  await js('void (document.documentElement.style.cssText = "height:100%;overflow:hidden", document.body.style.cssText = "height:100%;overflow:auto", document.body.scrollTop = 900)');
  ok('nor what a body of its own has scrolled past', (await js('document.body.scrollTop')) === 900 && (await plain()) === 'Plain', await plain());
  await js('void (document.body.scrollTop = 0, document.body.style.cssText = "", document.documentElement.style.cssText = "writing-mode:vertical-rl", document.querySelector("nav").remove())');
  const left = (await agent.call('look', { tab })).controls.filter(one => one.includes('(out of reach)'));
  ok('nor what is left of a page written from the right', (await js('document.documentElement.scrollWidth > innerWidth')) && !left.length, left);
  await agent.call('do', { tab, steps: [{ close_tab: true }], last: true });
};
