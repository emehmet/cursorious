// A page that goes on right after it has said something, or leaves without a request.
export const isReal = true;

export default async t => {
  const { agent, giveBack, hits, inWorker, isUserShown, ok, page, site, sleep, until, watching, windows } = t;
  const chromeToo = [['“Google Chrome” uygulamasını', true], ['use “Google Chrome”', true]];
  const shop = [`“${site}”`, true];
  const asks = (answer, after = 0) => [[`“${site}” asks`, answer, after], [`“${site}” soruyor`, answer, after]];
  const says = (...all) => agent.say(...all, ...chromeToo);
  const ids = () => inWorker('chrome.tabs.query({}).then(all => all.map(t => t.id))');
  let mine, tab;
  const js = expression => page(mine, expression);
  const open = async (path = 'past.html') => {
    says(shop);
    const before = await ids();
    const opened = await agent.call('do', { tab: 'new', url: `${site}/${path}` });
    if (opened.error) throw new Error(opened.error);
    tab = String(opened.tab);
    mine = (await ids()).find(id => !before.includes(id));
  };
  const act = code => js(`void (window.act = () => { ${code} })`);
  const press = [{ press: 'Weiter' }];
  /** One call, and what the user has seen of it. */
  const call = async (steps, more = 0) => {
    const [asked, before, count] = [agent.asked().length, await ids(), (await windows()).length];
    hits.length = 0;
    const end = watching();
    const started = Date.now();
    const result = await agent.call('do', { tab, steps });
    const ms = Date.now() - started;
    await sleep(300 + more);
    const seen = await end();
    return {
      result, ms, seen, said: result.page_said?.join('\n') ?? '', asked: agent.asked().slice(asked), hits: [...hits],
      out: await Promise.race([js('document.getElementById("out").textContent').catch(() => null), sleep(1000)]),
      tabs: (await ids()).filter(id => !before.includes(id)), windows: (await windows()).length - count, isShown: await isUserShown(),
    };
  };

  await open();
  // What was said right before the page goes on.
  says(...asks(true, 300), shop);
  for (const [what, code, ...parts] of [
    ['two messages in a row', "alert('One'); alert('It is hunter22secret')", '“One”', '“It is [hidden]”'],
    ['a message before the page leaves', "alert('Saved'); location.href = '/past.html?a'", '“Saved”'],
    ['a question before it leaves', "if (confirm('Sure?')) location.href = '/past.html?b'", 'said yes: “Sure?”'],
  ]) {
    await act(code);
    const r = await call(press);
    ok(`${what}: the text is told`, parts.every(part => r.said.includes(part)) && !r.said.includes('hunter') && r.ms < 2500, r);
  }
  await act("for (let i = 0; i < 200; i++) alert(`${i}`); say('over')");
  const endless = await call(press);
  ok('messages without end end the call', /does not come to rest/.test(endless.result.error) && endless.ms < 10_000, endless.ms, endless.result.error);
  await until('the page goes on', async () => (await Promise.race([js('document.getElementById("out").textContent'), sleep(500)])) === 'over', 10_000);

  // The page goes on while its new tab is put to rest.
  const lost = [];
  for (const delay of [0, 10, 20, 40]) {
    await agent.call('do', { tab, steps: [{ go: `${site}/past.html` }] });
    await js(`void (onstorage = () => setTimeout(() => { location.href = '/other.html?next${delay}' }, ${delay}))`);
    await act("window.open('/past.html?ready')");
    const r = await call(press);
    if (!r.hits.includes(`127.0.0.1/other.html?next${delay}`)) lost.push([delay, r]);
  }
  ok('the page goes on beside its new tab', !lost.length, lost);

  // Leaving without a request, with text that is not saved.
  const text = () => Promise.race([js('document.getElementById("text")?.value ?? null').catch(() => 'gone'), sleep(1000).then(() => 'frozen')]);
  for (const [what, code, inFrame] of [
    ['close', 'window.close()'], ['close with the text in a frame', 'window.close()', true], ['back', 'history.back()'], ['go', 'history.go(-1)'],
  ]) {
    await open('past.html?1');
    // A page with something before it cannot close itself.
    if (!/close/.test(what)) await agent.call('do', { tab, steps: [{ go: `${site}/past.html?2` }] });
    await js(inFrame ? `new Promise(done => document.body.append(Object.assign(document.createElement('iframe'), { src: '/unsaved.html', onload: done })))`
      : 'void (window.mark = 1, document.getElementById("text").value = "half")');
    if (inFrame) {
      await agent.call('do', { tab, steps: [{ fill: { Text: 'x' } }, { fill: { Text: '' } }] });
      await js('void (window.mark = 1, frames[0].document.getElementById("text").value = "half")');
    }
    await act(code);
    says(...asks(false, 300), shop);
    const r = await call(press);
    const isThere = (await js('window.mark').catch(() => null)) === 1;
    ok(`${what}: the user is asked, and the page stays with a no`, isThere && r.asked.length === 1 && (inFrame || (await text()) === 'half') && r.isShown, r, await text());
    await giveBack();
    if (what !== 'close') continue;
    says(...asks(true, 300), shop);
    const gone = await call(press);
    ok('and with a yes it is closed', !(await ids()).includes(mine) && /also by the page itself/.test(gone.result.error), gone);
  }
};
