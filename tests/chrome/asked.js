// A question is open and something ends it: Stop, Cancel in Chrome's bar or the end
// of the bridge. Nothing the page wanted happens through us.
export const isReal = true;

export default async t => {
  const { agent, endBridge, hits, inWorker, ok, otherSite, page, site, sleep, until } = t;
  const chromeToo = [['“Google Chrome” uygulamasını', true], ['use “Google Chrome”', true]];
  const shop = [`“${site}”`, true];
  const LONG = 20_000;
  const waits = [[`“${site}” asks`, true, LONG], [`“${site}” soruyor`, true, LONG], [`“${otherSite}”`, true, LONG]];
  const count = () => inWorker('chrome.tabs.query({}).then(all => all.length)');
  let mine, tab;
  const js = expression => page(mine, expression);
  const text = () => Promise.race([js('document.getElementById("text")?.value ?? null').catch(() => null), sleep(800).then(() => 'frozen')]);
  const run = (...steps) => agent.call('do', { tab, steps });
  const open = async () => {
    agent.say(...waits, shop, ...chromeToo);
    const before = await inWorker('chrome.tabs.query({}).then(all => all.map(t => t.id))');
    const opened = await agent.call('do', { tab: 'new', url: `${site}/wants.html` });
    if (opened.error) throw new Error(opened.error);
    tab = String(opened.tab);
    mine = (await inWorker('chrome.tabs.query({}).then(all => all.map(t => t.id))')).find(id => !before.includes(id));
    return mine;
  };
  /** Whether the extension still is. The test is attached to it as well. */
  const isAttached = () => inWorker(`chrome.debugger.sendCommand({ tabId: ${mine} }, 'Runtime.evaluate', { expression: '1' }).then(() => true, () => false)`);
  // The event Chrome sends. A test cannot press what is outside the pages.
  const cancel = id => inWorker(`chrome.debugger.onDetach.dispatch({ tabId: ${id} }, 'canceled_by_user')`);

  const questions = [
    ['a question of the page', 'Query', async () => (await js('document.getElementById("out").textContent')) === 'query false'],
    ['leaving text that is not saved', 'Leave', async () => (await text()) === 'half', 'half'],
    ['a new site in the tab', 'Away', async () => (await text()) === ''],
    ['a new tab', 'Far', async () => (await text()) === ''],
  ];
  const during = async (name, value, act) => {
    await js(`void (document.getElementById("text").value = "${value}")`);
    const [asked, tabs] = [agent.asked().length, await count()];
    hits.length = 0;
    const acting = run({ press: name }, { press: 'Notice' });
    await until('the question', () => agent.asked().length > asked);
    const at = Date.now();
    await act();
    const result = await acting;
    return { result, ms: Date.now() - at, asked: agent.asked().length - asked, tabs: (await count()) - tabs };
  };

  for (const [what, name, isAsBefore, value = ''] of questions) {
    // A second tab, as Cancel in the first would let that go before the stop.
    const other = await open();
    await open();
    const stopped = await during(name, value, () => cancel(other));
    await until('the tab is let go', async () => !(await isAttached())).catch(() => {});
    ok(`Stop during ${what}`, /^Stopped by the user/.test(stopped.result.error) && stopped.ms < 1000 && stopped.asked === 1 && !stopped.tabs &&
      (await isAsBefore()) && !hits.length && !(await isAttached()), stopped, hits, await text());
  }
  for (const [what, name, , value = ''] of questions) {
    await open();
    const cancelled = await during(name, value, () => inWorker(`chrome.debugger.detach({ tabId: ${mine} })`).then(() => cancel(mine)));
    // What was held Chrome sends itself then, as nobody can hold it any more, and a
    // dialog of the page is the user's.
    ok(`Cancel during ${what}`, /^Stopped by the user/.test(cancelled.result.error) && cancelled.ms < 1000 && cancelled.asked === 1 && !cancelled.tabs, cancelled, hits);
    await inWorker(`chrome.tabs.remove(${mine})`);
  }

  // The bridge ends.
  await open();
  const status = () => inWorker(`chrome.tabs.get(${mine}).then(t => t.status)`);
  let failedAfter = null, was;
  const ended = await during('Leave', 'half', async () => {
    was = await status();
    await endBridge();
    const at = Date.now();
    await until('the request fails', async () => (await status()) === 'complete', 3000).catch(() => {});
    failedAfter = Date.now() - at;
  });
  ok('a held page load fails within a second of the bridge', was === 'loading' && failedAfter < 1000 && (await text()) === 'half' && !hits.length, was, failedAfter, hits);
  ok('and the call says so', /connection to Chrome has ended/.test(ended.result.error) && ended.asked === 1, ended);
};
