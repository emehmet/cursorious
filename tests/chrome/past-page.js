// What the tests with pages/past.html share: a tab of the agent, and calls in it.
export function acting({ agent, hits, inWorker, isUserShown, page, site, sleep, watching, windows }) {
  const chromeToo = [['“Google Chrome” uygulamasını', true], ['use “Google Chrome”', true]];
  const ids = () => inWorker('chrome.tabs.query({}).then(all => all.map(t => t.id))');
  /** The tab as Chrome and as the agent know it. */
  const at = { mine: null, tab: null };
  const js = expression => page(at.mine, expression);
  const shop = [`“${site}”`, true];
  const says = (...all) => agent.say(...all, ...chromeToo);
  const open = async (path = 'past.html') => {
    says(shop);
    const before = await ids();
    const opened = await agent.call('do', { tab: 'new', url: `${site}/${path}` });
    if (opened.error) throw new Error(opened.error);
    at.tab = String(opened.tab);
    at.mine = (await ids()).find(id => !before.includes(id));
  };
  const act = code => js(`void (window.act = () => { ${code} })`);
  const press = [{ press: 'Weiter' }];
  /** One call, and what the user has seen of it. */
  const call = async (steps, more = 0) => {
    const [asked, before, count] = [agent.asked().length, await ids(), (await windows()).length];
    hits.length = 0;
    const end = watching();
    const started = Date.now();
    const result = await agent.call('do', { tab: at.tab, steps });
    const ms = Date.now() - started;
    await sleep(300 + more);
    const seen = await end();
    return {
      result, ms, seen, said: result.page_said?.join('\n') ?? '', asked: agent.asked().slice(asked), hits: [...hits],
      out: await Promise.race([js('document.getElementById("out").textContent').catch(() => null), sleep(1000)]),
      tabs: (await ids()).filter(id => !before.includes(id)), windows: (await windows()).length - count, isShown: await isUserShown(),
    };
  };
  /** To a question of the page itself. */
  const asks = (answer, after = 0) => [[`“${site}” asks`, answer, after], [`“${site}” soruyor`, answer, after]];
  return { act, asks, at, call, ids, js, open, press, says, shop };
}
