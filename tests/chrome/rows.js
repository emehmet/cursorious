// Equal buttons in a list and a table are told apart by their rows, in the answer, in a
// step and in the question. And the agent hears when nothing has come of a press, and
// when a part of the page is not there yet.
export const isReal = true;

export default async t => {
  const { agent, inWorker, ok, page, site } = t;
  agent.say(['“Google Chrome” uygulamasını', true], ['use “Google Chrome”', true], [`“${site}”`, true]);
  const opened = await agent.call('do', { tab: 'new', url: `${site}/rows.html` });
  const tab = String(opened.tab);
  const mine = await inWorker('chrome.tabs.query({ active: false }).then(tabs => tabs[0].id)');
  const js = expression => page(mine, expression);
  const out = () => js('document.getElementById("out").textContent');
  const run = (...steps) => agent.call('do', { tab, steps });
  const last = () => agent.asked().at(-1);

  const { controls } = opened;
  const wanted = ['[CheckBox] = "off" (in "Task 1")', 'Edit (in "Task 1")', 'Sil (in "Task 1")', 'Sil (in "Task 10")', 'Seats [TextField] = "4" (in "Eva")', 'Open (in "Eva")'];
  ok('every row is named', wanted.every(one => controls?.includes(one)), controls, opened.error);

  // Scrolling changes which of them comes first.
  await js('scrollTo(0, 700)');
  const third = await run({ press: 'Edit (in "Task 3")' });
  ok('a press goes to the row it names, wherever that is', (await out()) === 'Edit Task 3', third.error, await out());
  // What has no name is asked for.
  agent.say(['Task 9', true]);
  const box = await run({ press: '[CheckBox] (in "Task 9")' }, { fill: { 'Seats (in "Eva")': '7' } });
  ok('so do a box without a name and a field', (await out()) === 'box Task 9' &&
    (await js('[...document.querySelectorAll("[aria-label=Seats]")].map(e => e.value).join()')) === '4,7', box.error, await out());

  agent.say();
  const no = await run({ press: 'Sil (in "Task 7")' });
  ok('the question names the row', /did not allow/.test(no.error) && /press “Sil” on .* \(in the row “Task 7”\)/.test(JSON.stringify(last())), last(), no.error);
  agent.say(['Task 7', true]);
  const yes = await run({ press: 'Sil (in "Task 7")' });
  ok('and a yes presses that one', (await out()) === 'Sil Task 7', yes.error, await out());
  // Another task has come into the same row while the user was asked.
  agent.say(['Task 6', true, 1500]);
  const asked = agent.asked().length;
  const running = run({ press: 'Sil (in "Task 6")' });
  await t.until('the question', () => agent.asked().length > asked);
  await js('void (document.querySelectorAll("#list li span")[5].textContent = "Task 66")');
  const other = await running;
  ok('but not when the row has changed meanwhile', /changed meanwhile/.test(other.error) && (await out()) === 'Sil Task 7', other.error, await out());

  // The answer and the question name the same, however the row is made.
  agent.say(['in the row “Bread”', true], ['in the row “Lou”', true]);
  const bread = await run({ press: 'Remove (in "Bread")' });
  ok('a title that is a button names the row too', (await out()) === 'Remove Bread', bread.error, last());
  const lou = await run({ press: 'Remove (in "Lou")' });
  ok('and so does one far behind in the source', (await out()) === 'Remove Lou', lou.error, last());
  agent.say(['in the row “', true]);
  const rest = await run({ press: ['Remove (in "Milk")', 'Remove (in "Eggs")'] }, { press: 'Remove (in "Kim")' });
  ok('all of them can go in one call', (await out()) === 'Remove Kim' && (await js('at("todo").children.length')) === 0, rest.error, await out());
  const queue = await run({ press: ['Finish (in "One")', 'Finish (in "Two")', 'Finish (in "Three")'] });
  ok('also when the page writes the next ones into the same elements', (await out()) === 'Finish One,Two,Three', queue.error, await out());
  const mail = await run({ press: 'Archive (in "Eva wrote 12:30")' });
  ok('what the pointer brings into a row does not matter', (await out()) === 'Archive Eva', mail.error, await out());
  await js('void document.body.insertAdjacentHTML("beforeend", "<a href=/other.html>Edit (in &quot;Task 4&quot;)</a>")');
  const link = await run({ press: 'Edit (in "Task 4")' });
  ok('a link cannot pass for the button of a row', /also means another one/.test(link.error) && (await out()) === 'Archive Eva', link.error);

  // The pointer leaves that row, which counts as a change too.
  await run({ press: 'Open (in "Eva")' });
  const dead = await run({ press: 'Dead (in "Ada")' });
  const alive = await run({ press: 'Open (in "Ada")' });
  ok('a press that changes nothing is told', !!dead.unchanged && !alive.error && !alive.unchanged, dead, alive.unchanged);

  await js('void (document.getElementById("part").ariaBusy = "true")');
  const above = await agent.call('look', { tab });
  await js('document.getElementById("part").scrollIntoView()');
  const busy = await agent.call('look', { tab });
  await js('void (document.getElementById("part").ariaBusy = "false")');
  const done = await agent.call('look', { tab });
  ok('a busy part is told while it is in view', !above.still_loading && !!busy.still_loading && !done.still_loading,
    above.still_loading, busy.still_loading, done.still_loading);
};
