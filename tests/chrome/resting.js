// A tab is let go some time after the last call for it, or at once with the last one.
export const isReal = true;

export default async ({ agent, inWorker, ok, page, site, sleep, until, user }) => {
  agent.say(['“Google Chrome” uygulamasını', true], ['use “Google Chrome”', true], [`“${site}”`, true]);
  const opened = await agent.call('do', { tab: 'new', url: `${site}/agent.html` });
  const tab = String(opened.tab);
  const mine = await inWorker('chrome.tabs.query({ active: false }).then(tabs => tabs[0].id)');
  const isAttached = one => inWorker(`chrome.debugger.sendCommand({ tabId: ${one} }, 'Page.getFrameTree').then(() => true, () => false)`);
  const isFree = one => until(`${one} is let go`, async () => !(await isAttached(one)), 12_000);
  const { tabs } = await agent.call('look', { tab: 'list' });
  const theirs = String(tabs.find(one => String(one[0]) !== tab)[0]);

  // The page of the agent asks something after the call, and that of the user was only read.
  await agent.call('look', { tab });
  await agent.call('look', { tab: theirs });
  const ended = Date.now();
  await page(mine, 'void setTimeout(() => alert("Saved"), 500)');
  ok('both tabs are attached after the calls', (await isAttached(mine)) && (await isAttached(user)));
  await Promise.all([isFree(mine), isFree(user)]);
  const after = Date.now() - ended;
  ok('and both are let go 8 seconds later, also the one that was only read', after > 7000 && after < 10_000, after);

  const next = await agent.call('look', { tab });
  ok('what came between the calls is told all the same', next.page_said?.some(said => /^Between two calls a page .* “Saved”\.$/.test(said)), next);
  await sleep(5000);
  const again = await agent.call('do', { tab, steps: [{ press: 'Press' }] });
  await sleep(4500);
  ok('a new call for it keeps the tab', !again.error && (await isAttached(mine)), again);
  const last = await agent.call('do', { tab, steps: [{ wait_ms: 1 }], last: true });
  await until('it is let go', async () => !(await isAttached(mine)), 1500);
  ok('the last call lets it go at once', !last.error, last);

  // But what comes of an input is still caught.
  await page(mine, `void document.getElementById('button').addEventListener('click', () => setTimeout(() => window.open('other.html?later'), 1500))`);
  const count = () => inWorker('chrome.tabs.query({}).then(all => all.length)');
  const before = await count();
  const pressed = await agent.call('do', { tab, steps: [{ press: 'Press' }], last: true });
  const at = Date.now();
  await sleep(2500);
  ok('after an input it is let go later, and no tab comes of it', !pressed.error && (await isAttached(mine)) && (await count()) === before, pressed);
  await until('it is let go then', async () => !(await isAttached(mine)), 4000);
  ok('5 seconds after the input', Date.now() - at > 3000 && Date.now() - at < 5500, Date.now() - at);
  const told = await agent.call('look', { tab });
  ok('and the next call tells of the tab', told.page_said?.some(said => said.includes('after the end of a call')), told);
};
