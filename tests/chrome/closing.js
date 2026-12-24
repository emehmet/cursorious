// A page that leaves without a request that could be held, with text that is not saved.
import { acting } from './past-page.js';

export const isReal = true;

export default async t => {
  const { agent, giveBack, ok, site, sleep } = t;
  const { act, asks, at, call, ids, js, open, press, says, shop } = acting(t);
  const text = () => Promise.race([js('document.getElementById("text")?.value ?? null').catch(() => 'gone'), sleep(1000).then(() => 'frozen')]);
  for (const [what, code, inFrame] of [
    ['close', 'window.close()'], ['close with the text in a frame', 'window.close()', true], ['back', 'history.back()'], ['go', 'history.go(-1)'],
    ['close with a message after it', "window.close(); alert('Bye')"], ['back with a message after it', "history.back(); alert('Bye')"],
  ]) {
    await open('past.html?1');
    // A page with something before it cannot close itself.
    if (!/close/.test(what)) await agent.call('do', { tab: at.tab, steps: [{ go: `${site}/past.html?2` }] });
    await js(inFrame ? `new Promise(done => document.body.append(Object.assign(document.createElement('iframe'), { src: '/unsaved.html', onload: done })))`
      : 'void (window.mark = 1, document.getElementById("text").value = "half")');
    if (inFrame) {
      await agent.call('do', { tab: at.tab, steps: [{ fill: { Text: 'x' } }, { fill: { Text: '' } }] });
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
    ok('and with a yes it is closed', !(await ids()).includes(at.mine) && /also by the page itself/.test(gone.result.error), gone);
  }
};
